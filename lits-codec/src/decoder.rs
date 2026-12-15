// SPDX-License-Identifier: MIT OR Apache-2.0

//! Decoder

use std::mem;

use crate::header::{sign_extend, Header, ValueFormat};
use crate::varint::{read_tagged, unzigzag, INT_BITS, RLE_BITS, STR_BITS, TIME_BITS};
use crate::{Error, Result, Value};

/// Missing value marker for integers and booleans
const MISSING: u8 = 0xFF;

/// Decoded sample (vector) with one value per channel
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    /// Timestamp in the unit of the series (incl. `StartTime`)
    pub time: u64,
    pub values: Vec<Value>,
}

/// Decoded block
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub header: Header,
    pub samples: Vec<Sample>,
}

/// Decodes a single block, where the data ends with the end of the block (without `0x00` byte
/// and CRC). Use [`read_message`](crate::read_message) for messages with multiple blocks.
pub fn decode_block(data: &[u8]) -> Result<Block> {
    let end = scan(data, false)?;
    decode(&data[..end], false)
}

/// Checks the structure of a block without decoding the values and returns the end of the
/// block data, i.e. the position of the `0x00` byte for `terminated` blocks.
///
/// The runtime only depends on the size of the data (not on the number of samples), so this
/// can be used to find the end of a block for the CRC check before the block is decoded.
pub(crate) fn scan(data: &[u8], terminated: bool) -> Result<usize> {
    let mut pos = 0;
    let header = Header::read(data, &mut pos)?;
    let n = header.channels as u64;
    let format = header.value_format;
    let mut ch = 0u64;
    loop {
        let Some(&b) = data.get(pos) else {
            if terminated {
                return Err(Error::MissingTerminator);
            }
            break;
        };
        if b == 0 {
            if terminated {
                return Ok(pos);
            }
            return Err(Error::InvalidTag(b));
        }
        let slots = match b >> 5 {
            0b000 | 0b001 => read_tagged(data, &mut pos, RLE_BITS)? % n,
            0b010 | 0b011 => {
                if ch != 0 {
                    return Err(Error::MisplacedTimeTag);
                }
                read_tagged(data, &mut pos, TIME_BITS)?;
                if b & 0x20 != 0 {
                    skip_value(data, &mut pos, format)?
                } else {
                    1
                }
            }
            _ => skip_value(data, &mut pos, format)?,
        };
        ch = (ch + slots) % n;
    }
    if ch != 0 {
        return Err(Error::IncompleteVector);
    }
    Ok(pos)
}

/// Skips the value at `pos` and returns the number of values (1 or 8 for packed groups)
fn skip_value(data: &[u8], pos: &mut usize, format: ValueFormat) -> Result<u64> {
    let b = *data.get(*pos).ok_or(Error::UnexpectedEnd)?;
    if b & 0x80 == 0 {
        return Err(Error::InvalidTag(b));
    }
    let slots = match format {
        ValueFormat::IntBase2(_)
        | ValueFormat::IntBase10(_)
        | ValueFormat::UInt(_)
        | ValueFormat::SInt(_)
        | ValueFormat::Bool => {
            if b == MISSING {
                *pos += 1;
                1
            } else if b & 0xC0 == 0xC0 {
                *pos += 2 + (b & 0x3F) as usize;
                8
            } else {
                read_tagged(data, pos, INT_BITS)?;
                1
            }
        }
        ValueFormat::Bits(_) if b == MISSING => {
            *pos += 1;
            1
        }
        ValueFormat::Float | ValueFormat::Double | ValueFormat::Bits(_) => {
            let (leading, trailing) = xor_lengths(b, xor_size(format))?;
            *pos += 1 + (xor_size(format) - leading - trailing) as usize;
            1
        }
        ValueFormat::Utf8String | ValueFormat::Binary => {
            let len = read_tagged(data, pos, STR_BITS)?;
            if b & 0xC0 == 0x80 {
                *pos = pos.saturating_add(usize::try_from(len).unwrap_or(usize::MAX));
            }
            1
        }
    };
    if *pos > data.len() {
        return Err(Error::UnexpectedEnd);
    }
    Ok(slots)
}

/// Size in bytes of a value with XOR encoding
fn xor_size(format: ValueFormat) -> u8 {
    match format {
        ValueFormat::Float => 4,
        ValueFormat::Bits(size) => size,
        _ => 8,
    }
}

/// Returns the number of leading and trailing zero bytes from the first byte of an XOR'ed value
/// with `size` bytes
fn xor_lengths(b: u8, size: u8) -> Result<(u8, u8)> {
    let (leading, trailing) = ((b >> 4) & 0x07, b & 0x0F);
    // no remaining bytes are only allowed as `leading = 0, trailing = size` (XOR of 0)
    if leading + trailing > size || (leading + trailing == size && leading != 0) {
        return Err(Error::InvalidFloat);
    }
    Ok((leading, trailing))
}

/// Decoding state of a channel
#[derive(Clone, Default)]
struct Channel {
    int: i64,
    missing: bool,
    bits: u64,
    string: Vec<u8>,
}

struct Decoder {
    format: ValueFormat,
    start_time: u64,
    t: i64,
    d: i64,
    ch: usize,
    channels: Vec<Channel>,
    strings: Vec<Vec<u8>>,
    current: Vec<Value>,
    samples: Vec<Sample>,
}

/// Decodes the block data up to the end of `data` (excluding the `0x00` byte and CRC).
///
/// If `lenient` is set, decoding stops at the first error and returns the samples decoded so
/// far (used for incomplete blocks).
pub(crate) fn decode(data: &[u8], lenient: bool) -> Result<Block> {
    let mut pos = 0;
    let header = Header::read(data, &mut pos)?;
    let mut dec = Decoder {
        format: header.value_format,
        start_time: header.start_time,
        t: 0,
        d: 0,
        ch: 0,
        channels: vec![Channel::default(); header.channels],
        strings: Vec::new(),
        current: Vec::with_capacity(header.channels),
        samples: Vec::new(),
    };
    while pos < data.len() {
        if let Err(e) = dec.decode_tag(data, &mut pos) {
            if lenient {
                break;
            }
            return Err(e);
        }
    }
    if dec.ch != 0 && !lenient {
        return Err(Error::IncompleteVector);
    }
    Ok(Block {
        header,
        samples: dec.samples,
    })
}

impl Decoder {
    fn decode_tag(&mut self, data: &[u8], pos: &mut usize) -> Result<()> {
        let b = data[*pos];
        match b >> 5 {
            0b000 | 0b001 => {
                let n = read_tagged(data, pos, RLE_BITS)?;
                if n == 0 {
                    return Err(Error::InvalidTag(b));
                }
                for _ in 0..n {
                    let value = self.unchanged();
                    self.slot(0, value)?;
                }
                Ok(())
            }
            0b010 | 0b011 => {
                if self.ch != 0 {
                    return Err(Error::MisplacedTimeTag);
                }
                let dd = unzigzag(read_tagged(data, pos, TIME_BITS)?);
                if b & 0x20 != 0 {
                    self.value(data, pos, dd)
                } else {
                    let value = self.unchanged();
                    self.slot(dd, value)
                }
            }
            _ => self.value(data, pos, 0),
        }
    }

    /// Decodes the value(s) at `pos`, where the first value gets the timestamp delta-of-delta `dd`
    fn value(&mut self, data: &[u8], pos: &mut usize, dd: i64) -> Result<()> {
        let b = *data.get(*pos).ok_or(Error::UnexpectedEnd)?;
        if b & 0x80 == 0 {
            return Err(Error::InvalidTag(b));
        }
        match self.format {
            ValueFormat::IntBase2(_)
            | ValueFormat::IntBase10(_)
            | ValueFormat::UInt(_)
            | ValueFormat::SInt(_)
            | ValueFormat::Bool => {
                if b == MISSING {
                    *pos += 1;
                    self.channels[self.ch].missing = true;
                    self.slot(dd, Value::Missing)
                } else if b & 0xC0 == 0xC0 {
                    self.packed(data, pos, dd)
                } else {
                    let delta = unzigzag(read_tagged(data, pos, INT_BITS)?);
                    let value = self.int(delta)?;
                    self.slot(dd, value)
                }
            }
            ValueFormat::Bits(_) if b == MISSING => {
                *pos += 1;
                self.channels[self.ch].missing = true;
                self.slot(dd, Value::Missing)
            }
            ValueFormat::Float | ValueFormat::Double | ValueFormat::Bits(_) => {
                let size = xor_size(self.format);
                let (leading, trailing) = xor_lengths(b, size)?;
                let n = (size - leading - trailing) as usize;
                let bytes = data
                    .get(*pos + 1..*pos + 1 + n)
                    .ok_or(Error::UnexpectedEnd)?;
                *pos += 1 + n;
                let mut xor = 0u64;
                for (i, &byte) in bytes.iter().enumerate() {
                    xor |= (byte as u64) << (8 * i);
                }
                let ch = &mut self.channels[self.ch];
                if trailing < 8 {
                    ch.bits ^= xor << (8 * trailing);
                }
                ch.missing = false;
                let value = self.unchanged();
                self.slot(dd, value)
            }
            ValueFormat::Utf8String | ValueFormat::Binary => {
                let n = read_tagged(data, pos, STR_BITS)?;
                let s = if b & 0xC0 == 0x80 {
                    let len = usize::try_from(n).map_err(|_| Error::UnexpectedEnd)?;
                    let bytes = data
                        .get(*pos..pos.saturating_add(len))
                        .ok_or(Error::UnexpectedEnd)?;
                    *pos += len;
                    if !bytes.is_empty() {
                        if self.format == ValueFormat::Utf8String {
                            std::str::from_utf8(bytes).map_err(|_| Error::InvalidUtf8)?;
                        }
                        self.strings.push(bytes.to_vec());
                    }
                    bytes.to_vec()
                } else {
                    let idx = usize::try_from(n).map_err(|_| Error::InvalidStringRef)?;
                    self.strings
                        .get(idx)
                        .ok_or(Error::InvalidStringRef)?
                        .clone()
                };
                self.channels[self.ch].string = s;
                let value = self.unchanged();
                self.slot(dd, value)
            }
        }
    }

    fn packed(&mut self, data: &[u8], pos: &mut usize, dd: i64) -> Result<()> {
        let width = (data[*pos] & 0x3F) as u32 + 1;
        let bytes = data
            .get(*pos + 1..*pos + 1 + width as usize)
            .ok_or(Error::UnexpectedEnd)?;
        *pos += 1 + width as usize;
        let mask = if width == 64 {
            u64::MAX as u128
        } else {
            (1u128 << width) - 1
        };
        let mut acc: u128 = 0;
        let mut bits = 0;
        let mut next = bytes.iter();
        for i in 0..8 {
            while bits < width {
                acc |= (*next.next().ok_or(Error::UnexpectedEnd)? as u128) << bits;
                bits += 8;
            }
            let delta = unzigzag((acc & mask) as u64);
            acc >>= width;
            bits -= width;
            let value = self.int(delta)?;
            self.slot(if i == 0 { dd } else { 0 }, value)?;
        }
        Ok(())
    }

    /// Applies an integer delta to the current channel and returns the new value
    fn int(&mut self, delta: i64) -> Result<Value> {
        let ch = &mut self.channels[self.ch];
        ch.int = ch.int.wrapping_add(delta);
        // fixed-width integers are calculated modulo 2^bits
        match self.format {
            ValueFormat::UInt(size) if size < 8 => ch.int &= (1 << (8 * size)) - 1,
            ValueFormat::SInt(size) => ch.int = sign_extend(ch.int, 8 * size as u32),
            _ => {}
        }
        ch.missing = false;
        if self.format == ValueFormat::Bool && !(0..=1).contains(&ch.int) {
            return Err(Error::InvalidBool);
        }
        Ok(self.unchanged())
    }

    /// Returns the value of the current channel according to its state
    fn unchanged(&self) -> Value {
        let ch = &self.channels[self.ch];
        match self.format {
            ValueFormat::IntBase2(_)
            | ValueFormat::IntBase10(_)
            | ValueFormat::UInt(_)
            | ValueFormat::SInt(_)
            | ValueFormat::Bool
            | ValueFormat::Bits(_)
                if ch.missing =>
            {
                Value::Missing
            }
            ValueFormat::Bits(_) => Value::Bits(ch.bits),
            ValueFormat::IntBase2(_) | ValueFormat::IntBase10(_) | ValueFormat::SInt(_) => {
                Value::Int(ch.int)
            }
            ValueFormat::UInt(_) => Value::UInt(ch.int as u64),
            ValueFormat::Bool => Value::Bool(ch.int == 1),
            ValueFormat::Float => {
                let f = f32::from_bits(ch.bits as u32);
                if f.is_nan() {
                    Value::Missing
                } else {
                    Value::Float(f)
                }
            }
            ValueFormat::Double => {
                let f = f64::from_bits(ch.bits);
                if f.is_nan() {
                    Value::Missing
                } else {
                    Value::Double(f)
                }
            }
            ValueFormat::Utf8String | ValueFormat::Binary if ch.string.is_empty() => Value::Missing,
            ValueFormat::Binary => Value::Bytes(ch.string.clone()),
            // strings are validated when they are added to the string table
            ValueFormat::Utf8String => Value::Str(String::from_utf8_lossy(&ch.string).into()),
        }
    }

    /// Adds a value to the current vector. For the first channel, the timestamp is advanced.
    fn slot(&mut self, dd: i64, value: Value) -> Result<()> {
        if self.ch == 0 {
            self.d = self.d.wrapping_add(dd);
            self.t = self.t.wrapping_add(self.d);
            if !self.samples.is_empty() && self.d <= 0 {
                return Err(Error::TimeNotIncreasing);
            }
        }
        self.current.push(value);
        self.ch += 1;
        if self.ch == self.channels.len() {
            self.ch = 0;
            self.samples.push(Sample {
                time: self.start_time.wrapping_add(self.t as u64),
                values: mem::take(&mut self.current),
            });
        }
        Ok(())
    }
}
