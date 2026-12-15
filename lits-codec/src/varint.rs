// SPDX-License-Identifier: MIT OR Apache-2.0

//! Varint and zig-zag encoding

use crate::{Error, Result};

/// Number of varint payload bits in the tag byte for the different tags
pub const RLE_BITS: u32 = 5;
pub const TIME_BITS: u32 = 4;
pub const INT_BITS: u32 = 5;
pub const STR_BITS: u32 = 5;
/// Plain varint without tag (standard ProtoBuf encoding)
pub const PLAIN_BITS: u32 = 7;

pub fn zigzag(n: i64) -> u64 {
    ((n << 1) ^ (n >> 63)) as u64
}

pub fn unzigzag(z: u64) -> i64 {
    ((z >> 1) as i64) ^ -((z & 1) as i64)
}

/// Writes a varint, where the first `bits` bits are stored in the lower bits of the tag byte
/// and the continuation bit is the next higher bit.
pub fn write_tagged(out: &mut Vec<u8>, tag: u8, bits: u32, value: u64) {
    let mask = (1u64 << bits) - 1;
    let mut rest = value >> bits;
    let mut b = tag | (value & mask) as u8;
    if rest != 0 {
        b |= 1 << bits;
    }
    out.push(b);
    while rest != 0 {
        let mut b = (rest & 0x7F) as u8;
        rest >>= 7;
        if rest != 0 {
            b |= 0x80;
        }
        out.push(b);
    }
}

/// Number of bytes of a varint written with [`write_tagged`]
pub fn tagged_len(bits: u32, value: u64) -> usize {
    let mut len = 1;
    let mut rest = value >> bits;
    while rest != 0 {
        len += 1;
        rest >>= 7;
    }
    len
}

pub fn write_plain(out: &mut Vec<u8>, value: u64) {
    write_tagged(out, 0, PLAIN_BITS, value);
}

/// Reads a varint written with [`write_tagged`], ignoring the tag bits of the first byte
pub fn read_tagged(data: &[u8], pos: &mut usize, bits: u32) -> Result<u64> {
    let first = *data.get(*pos).ok_or(Error::UnexpectedEnd)?;
    *pos += 1;
    let mut value = (first & ((1u8 << bits) - 1)) as u64;
    if first & (1 << bits) == 0 {
        return Ok(value);
    }
    let mut shift = bits;
    loop {
        let b = *data.get(*pos).ok_or(Error::UnexpectedEnd)?;
        *pos += 1;
        let payload = (b & 0x7F) as u64;
        if shift >= 64 || (shift > 57 && payload >> (64 - shift) != 0) {
            return Err(Error::InvalidVarint);
        }
        value |= payload << shift;
        shift += 7;
        if b & 0x80 == 0 {
            // minimum number of bytes: last byte must not be zero
            if payload == 0 {
                return Err(Error::InvalidVarint);
            }
            return Ok(value);
        }
    }
}

pub fn read_plain(data: &[u8], pos: &mut usize) -> Result<u64> {
    read_tagged(data, pos, PLAIN_BITS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zigzag_values() {
        let pairs = [(0, 0), (-1, 1), (1, 2), (-2, 3), (2, 4)];
        for (n, z) in pairs {
            assert_eq!(zigzag(n), z);
            assert_eq!(unzigzag(z), n);
        }
        assert_eq!(zigzag(i64::MIN), u64::MAX);
        assert_eq!(unzigzag(u64::MAX), i64::MIN);
    }

    #[test]
    fn spec_example() {
        // integer delta of 32 (zig-zag 64)
        let mut out = Vec::new();
        write_tagged(&mut out, 0x80, INT_BITS, zigzag(32));
        assert_eq!(out, [0b1010_0000, 0b0000_0010]);
        let mut pos = 0;
        assert_eq!(unzigzag(read_tagged(&out, &mut pos, INT_BITS).unwrap()), 32);
        assert_eq!(pos, 2);
    }

    #[test]
    fn roundtrip() {
        for bits in [4, 5, 7] {
            for value in [
                0,
                1,
                15,
                16,
                31,
                32,
                127,
                128,
                300,
                u32::MAX as u64,
                u64::MAX,
            ] {
                let mut out = Vec::new();
                write_tagged(&mut out, 0, bits, value);
                assert_eq!(out.len(), tagged_len(bits, value));
                let mut pos = 0;
                assert_eq!(read_tagged(&out, &mut pos, bits).unwrap(), value);
                assert_eq!(pos, out.len());
            }
        }
    }

    #[test]
    fn reject_invalid() {
        // not minimal
        assert_eq!(
            read_tagged(&[0xA0, 0x00], &mut 0, INT_BITS),
            Err(Error::InvalidVarint)
        );
        // too long
        let data = [0xFF; 12];
        assert_eq!(read_plain(&data, &mut 0), Err(Error::InvalidVarint));
        // truncated
        assert_eq!(read_plain(&[0x80], &mut 0), Err(Error::UnexpectedEnd));
    }
}
