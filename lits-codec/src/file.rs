// SPDX-License-Identifier: MIT OR Apache-2.0

//! File framing

use crate::crc32::crc32;
use crate::decoder::{decode, scan, Block};
use crate::{Error, Result, MAGIC};

/// Block read from a file
#[derive(Debug, Clone, PartialEq)]
pub struct FileBlock {
    pub block: Block,
    /// `false` for an incomplete last block without CRC
    pub verified: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct FileContents {
    pub blocks: Vec<FileBlock>,
    /// Number of bytes skipped because of corrupted blocks
    pub skipped_bytes: usize,
}

/// Creates plain data (e.g. for a network message) from blocks created by the encoder: the
/// blocks separated by `0x00`, without magic bytes and CRCs
pub fn write_message<B: AsRef<[u8]>>(blocks: &[B]) -> Vec<u8> {
    let mut out = Vec::new();
    for (i, block) in blocks.iter().enumerate() {
        if i > 0 {
            out.push(0x00);
        }
        out.extend_from_slice(block.as_ref());
    }
    out
}

/// Reads the blocks of a message, which can be in plain framing (blocks separated by `0x00`) or
/// in checked framing (magic bytes and CRCs, like a file). In contrast to [`read_file`], any
/// corrupted or incomplete block is an error.
pub fn read_message(data: &[u8]) -> Result<Vec<Block>> {
    let mut blocks = Vec::new();
    if data.starts_with(MAGIC) {
        let mut pos = MAGIC.len();
        while pos < data.len() {
            let (block, next) = read_block(data, pos)?;
            blocks.push(block);
            pos = next;
        }
        if blocks.is_empty() {
            return Err(Error::UnexpectedEnd);
        }
        return Ok(blocks);
    }
    let mut pos = 0;
    loop {
        let rest = &data[pos..];
        // the block ends with 0x00 or with the end of the data
        let (end, next) = match scan(rest, true) {
            Ok(end) => (end, pos + end + 1),
            Err(Error::MissingTerminator) => (scan(rest, false)?, data.len()),
            Err(e) => return Err(e),
        };
        blocks.push(decode(&rest[..end], false)?);
        if next >= data.len() {
            return Ok(blocks);
        }
        pos = next;
    }
}

/// Creates a file from blocks created by the encoder
pub fn write_file<B: AsRef<[u8]>>(blocks: &[B]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    for block in blocks {
        append_block(&mut out, block.as_ref());
    }
    out
}

/// Appends a block incl. end of block marker and CRC to a file
pub fn append_block(out: &mut Vec<u8>, block: &[u8]) {
    out.extend_from_slice(block);
    out.push(0x00);
    out.extend_from_slice(&crc32(block).to_le_bytes());
}

/// Reads all blocks of a file. Corrupted blocks are skipped.
pub fn read_file(data: &[u8]) -> Result<FileContents> {
    if !data.starts_with(MAGIC) {
        return Err(Error::BadMagic);
    }
    let mut contents = FileContents::default();
    let mut pos = MAGIC.len();
    // 0xFF at the position of a block header marks the end of the written data (erased flash)
    while pos < data.len() && data[pos] != 0xFF {
        match read_block(data, pos) {
            Ok((block, next)) => {
                contents.blocks.push(FileBlock {
                    block,
                    verified: true,
                });
                pos = next;
            }
            Err(e) => {
                if let Some(next) = find_next_block(data, pos + 1) {
                    contents.skipped_bytes += next - pos;
                    pos = next;
                    continue;
                }
                if matches!(e, Error::MissingTerminator | Error::UnexpectedEnd) {
                    // incomplete last block, possibly followed by erased flash
                    let mut end = data.len();
                    while end > pos && data[end - 1] == 0xFF {
                        end -= 1;
                    }
                    if let Ok(block) = decode(&data[pos..end], true) {
                        contents.blocks.push(FileBlock {
                            block,
                            verified: false,
                        });
                        break;
                    }
                }
                contents.skipped_bytes += data.len() - pos;
                break;
            }
        }
    }
    Ok(contents)
}

/// Reads the block at `pos` and returns it together with the position of the next block
fn read_block(data: &[u8], pos: usize) -> Result<(Block, usize)> {
    let block = &data[pos..];
    let end = scan(block, true)?;
    let crc = block.get(end + 1..end + 5).ok_or(Error::UnexpectedEnd)?;
    if crc32(&block[..end]).to_le_bytes() != crc {
        return Err(Error::CrcMismatch);
    }
    Ok((decode(&block[..end], false)?, pos + end + 5))
}

/// Searches for the next valid block, starting at `from`
fn find_next_block(data: &[u8], from: usize) -> Option<usize> {
    (from..data.len()).find(|&pos| {
        // quick plausibility check of the format version before parsing the block
        data[pos] >> 5 == crate::VERSION && read_block(data, pos).is_ok()
    })
}
