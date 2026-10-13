// SPDX-License-Identifier: MIT OR Apache-2.0

//! Block header

use crate::varint::{read_plain, write_plain};
use crate::{Error, Result, MAX_CHANNELS, VERSION};

/// Unit of the timestamps
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeUnit {
    /// 10^-n seconds (n = 0 to 24)
    Seconds(u8),
    Minute,
    Hour,
    Day,
    Week,
    Month,
    Year,
}

impl TimeUnit {
    pub fn code(self) -> u8 {
        match self {
            TimeUnit::Seconds(n) => n,
            TimeUnit::Minute => 0x19,
            TimeUnit::Hour => 0x1A,
            TimeUnit::Day => 0x1B,
            TimeUnit::Week => 0x1C,
            TimeUnit::Month => 0x1D,
            TimeUnit::Year => 0x1E,
        }
    }

    pub fn from_code(code: u8) -> Result<TimeUnit> {
        Ok(match code & 0x1F {
            0x19 => TimeUnit::Minute,
            0x1A => TimeUnit::Hour,
            0x1B => TimeUnit::Day,
            0x1C => TimeUnit::Week,
            0x1D => TimeUnit::Month,
            0x1E => TimeUnit::Year,
            0x1F => return Err(Error::InvalidTimeUnit(0x1F)),
            n => TimeUnit::Seconds(n),
        })
    }
}

/// Relative or absolute time with local UTC offset
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeZone {
    /// Relative time, counted from the beginning of the measurement
    Relative,
    /// Absolute time, local offset unknown (`-00:00`)
    Unknown,
    /// Absolute time with UTC offset in steps of 15 minutes (-62 to 63)
    Offset(i8),
}

impl TimeZone {
    /// 7-bit field value: sign (bit 6), hours (bits 5-2), quarter hours (bits 1-0)
    pub fn code(self) -> u8 {
        match self {
            TimeZone::Relative => 0x7F,
            TimeZone::Unknown => 0x40,
            TimeZone::Offset(n) if n < 0 => 0x40 | n.unsigned_abs(),
            TimeZone::Offset(n) => n as u8,
        }
    }

    pub fn from_code(code: u8) -> TimeZone {
        match code & 0x7F {
            0x7F => TimeZone::Relative,
            0x40 => TimeZone::Unknown,
            n if n & 0x40 != 0 => TimeZone::Offset(-((n & 0x3F) as i8)),
            n => TimeZone::Offset(n as i8),
        }
    }

    pub fn is_absolute(self) -> bool {
        self != TimeZone::Relative
    }
}

/// Value format incl. scaling factor for integers
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueFormat {
    /// Scaled integer with scaling factor 2^exp (exp = -64 to 63, but not 0)
    IntBase2(i8),
    /// Scaled integer with scaling factor 10^exp (exp = -32 to 31, but not 0)
    IntBase10(i8),
    /// Unsigned integer with the given size in bytes (1, 2, 4 or 8), without scaling
    UInt(u8),
    /// Signed integer with the given size in bytes (1, 2, 4 or 8), without scaling
    SInt(u8),
    Bool,
    Utf8String,
    /// Opaque binary data, encoded like strings
    Binary,
    Float,
    Double,
    /// Bit field with the given size in bytes (1, 2, 4 or 8), encoded with XOR
    Bits(u8),
}

impl ValueFormat {
    pub fn code(self) -> u8 {
        match self {
            ValueFormat::IntBase2(exp) => 0x80 | (exp as u8 & 0x7F),
            ValueFormat::IntBase10(exp) => 0x40 | (exp as u8 & 0x3F),
            ValueFormat::UInt(size) => size.trailing_zeros() as u8,
            ValueFormat::SInt(size) => 0x04 + size.trailing_zeros() as u8,
            ValueFormat::Bits(size) => 0x08 + size.trailing_zeros() as u8,
            ValueFormat::Bool => 0x0C,
            ValueFormat::Float => 0x0E,
            ValueFormat::Double => 0x0F,
            ValueFormat::Utf8String => 0x10,
            ValueFormat::Binary => 0x11,
        }
    }

    pub fn from_code(code: u8) -> Result<ValueFormat> {
        if code == 0x40 || code == 0x80 {
            // exponent 0 (integers without scaling are stored as fixed-width integers)
            Err(Error::InvalidValueFormat(code))
        } else if code & 0x80 != 0 {
            Ok(ValueFormat::IntBase2(((code << 1) as i8) >> 1))
        } else if code & 0x40 != 0 {
            Ok(ValueFormat::IntBase10(((code << 2) as i8) >> 2))
        } else {
            match code {
                0x00..=0x03 => Ok(ValueFormat::UInt(1 << code)),
                0x04..=0x07 => Ok(ValueFormat::SInt(1 << (code - 0x04))),
                0x08..=0x0B => Ok(ValueFormat::Bits(1 << (code - 0x08))),
                0x0C => Ok(ValueFormat::Bool),
                0x0E => Ok(ValueFormat::Float),
                0x0F => Ok(ValueFormat::Double),
                0x10 => Ok(ValueFormat::Utf8String),
                0x11 => Ok(ValueFormat::Binary),
                _ => Err(Error::InvalidValueFormat(code)),
            }
        }
    }

    /// Scaling factor for integer formats
    pub fn scale(self) -> f64 {
        match self {
            ValueFormat::IntBase2(exp) => 2f64.powi(exp.into()),
            ValueFormat::IntBase10(exp) => 10f64.powi(exp.into()),
            _ => 1.0,
        }
    }

    /// Number of bits of fixed-width integers (64 for all other integer formats)
    pub(crate) fn int_bits(self) -> u32 {
        match self {
            ValueFormat::UInt(size) | ValueFormat::SInt(size) => 8 * size as u32,
            _ => 64,
        }
    }
}

/// Sign-extends the lower `bits` bits of `x`
pub(crate) fn sign_extend(x: i64, bits: u32) -> i64 {
    let shift = 64 - bits;
    (x << shift) >> shift
}

/// Header extension types
pub mod ext {
    pub const END: u8 = 0x00;
    pub const CHANNELS: u8 = 0x01;
    pub const DEVICE_ID: u8 = 0x40;
    pub const NAME: u8 = 0x41;
    pub const CHANNEL_NAMES: u8 = 0x42;
    pub const UNIT: u8 = 0x43;
    pub const TIME_ZONE_NAME: u8 = 0x44;

    pub fn is_critical(kind: u8) -> bool {
        kind != END && kind & 0x40 == 0
    }
}

/// Header extension (type-length-value record)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extension {
    pub kind: u8,
    pub value: Vec<u8>,
}

impl Extension {
    pub fn new(kind: u8, value: impl Into<Vec<u8>>) -> Extension {
        Extension {
            kind,
            value: value.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub time_unit: TimeUnit,
    pub time_zone: TimeZone,
    pub value_format: ValueFormat,
    pub start_time: u64,
    /// Number of channels (from the critical extension `0x01`, 1 if not present)
    pub channels: usize,
    /// Ancillary extensions
    pub metadata: Vec<Extension>,
}

impl Header {
    pub fn write(&self, out: &mut Vec<u8>) {
        let has_ext = self.channels != 1 || !self.metadata.is_empty();
        out.push(VERSION << 5 | self.time_unit.code());
        out.push(self.time_zone.code() << 1 | has_ext as u8);
        out.push(self.value_format.code());
        write_plain(out, self.start_time);
        if has_ext {
            if self.channels != 1 {
                let mut value = Vec::new();
                write_plain(&mut value, self.channels as u64);
                write_extension(out, ext::CHANNELS, &value);
            }
            for e in &self.metadata {
                write_extension(out, e.kind, &e.value);
            }
            out.push(ext::END);
        }
    }

    pub fn read(data: &[u8], pos: &mut usize) -> Result<Header> {
        if data.len() < *pos + 3 {
            return Err(Error::UnexpectedEnd);
        }
        let b = &data[*pos..*pos + 3];
        *pos += 3;
        let version = b[0] >> 5;
        if version != VERSION {
            return Err(Error::UnsupportedVersion(version));
        }
        let mut header = Header {
            time_unit: TimeUnit::from_code(b[0])?,
            time_zone: TimeZone::from_code(b[1] >> 1),
            value_format: ValueFormat::from_code(b[2])?,
            start_time: read_plain(data, pos)?,
            channels: 1,
            metadata: Vec::new(),
        };
        if b[1] & 1 != 0 {
            loop {
                let kind = *data.get(*pos).ok_or(Error::UnexpectedEnd)?;
                *pos += 1;
                if kind == ext::END {
                    break;
                }
                let len = read_plain(data, pos)? as usize;
                let value = data
                    .get(*pos..pos.saturating_add(len))
                    .ok_or(Error::UnexpectedEnd)?;
                *pos += len;
                if kind == ext::CHANNELS {
                    let mut p = 0;
                    let channels = read_plain(value, &mut p)?;
                    if p != value.len() {
                        return Err(Error::InvalidExtension);
                    }
                    // a single channel is specified by omitting the extension
                    if channels < 2 || channels > MAX_CHANNELS as u64 {
                        return Err(Error::InvalidChannelCount);
                    }
                    header.channels = channels as usize;
                } else if ext::is_critical(kind) {
                    return Err(Error::UnknownCriticalExtension(kind));
                } else {
                    header.metadata.push(Extension::new(kind, value));
                }
            }
        }
        Ok(header)
    }

    /// Returns the value of an ancillary extension as string
    pub fn metadata_str(&self, kind: u8) -> Option<&str> {
        self.metadata
            .iter()
            .find(|e| e.kind == kind)
            .and_then(|e| std::str::from_utf8(&e.value).ok())
    }
}

fn write_extension(out: &mut Vec<u8>, kind: u8, value: &[u8]) {
    out.push(kind);
    write_plain(out, value.len() as u64);
    out.extend_from_slice(value);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_unit_codes() {
        for n in 0..=24 {
            assert_eq!(TimeUnit::from_code(n), Ok(TimeUnit::Seconds(n)));
        }
        assert_eq!(TimeUnit::Minute.code(), 0x19);
        assert_eq!(TimeUnit::Year.code(), 0x1E);
        for unit in [
            TimeUnit::Minute,
            TimeUnit::Hour,
            TimeUnit::Day,
            TimeUnit::Week,
            TimeUnit::Month,
            TimeUnit::Year,
        ] {
            assert_eq!(TimeUnit::from_code(unit.code()), Ok(unit));
        }
        assert!(TimeUnit::from_code(0x1F).is_err());
    }

    #[test]
    fn value_format_codes() {
        assert_eq!(ValueFormat::IntBase10(-1).code(), 0x7F);
        assert_eq!(ValueFormat::IntBase2(-4).code(), 0xFC);
        assert!(ValueFormat::from_code(0x40).is_err());
        assert!(ValueFormat::from_code(0x80).is_err());
        for fmt in [
            ValueFormat::IntBase2(-64),
            ValueFormat::IntBase2(63),
            ValueFormat::IntBase10(-32),
            ValueFormat::IntBase10(31),
            ValueFormat::Bool,
            ValueFormat::Utf8String,
            ValueFormat::Binary,
            ValueFormat::Float,
            ValueFormat::Double,
            ValueFormat::Bits(1),
            ValueFormat::Bits(2),
            ValueFormat::Bits(4),
            ValueFormat::Bits(8),
            ValueFormat::UInt(1),
            ValueFormat::UInt(8),
            ValueFormat::SInt(1),
            ValueFormat::SInt(4),
            ValueFormat::SInt(8),
        ] {
            assert_eq!(ValueFormat::from_code(fmt.code()), Ok(fmt));
        }
        assert_eq!(ValueFormat::UInt(1).code(), 0x00);
        assert_eq!(ValueFormat::SInt(8).code(), 0x07);
        assert_eq!(ValueFormat::Bits(8).code(), 0x0B);
        assert_eq!(ValueFormat::Utf8String.code(), 0x10);
        for code in [0x0D, 0x12, 0x3F] {
            assert!(ValueFormat::from_code(code).is_err());
        }
    }

    #[test]
    fn header_roundtrip() {
        let header = Header {
            time_unit: TimeUnit::Seconds(3),
            time_zone: TimeZone::Offset(4),
            value_format: ValueFormat::IntBase2(-4),
            start_time: 1_700_000_000_000,
            channels: 3,
            metadata: vec![
                Extension::new(ext::NAME, "Acceleration"),
                Extension::new(ext::CHANNEL_NAMES, "x,y,z"),
            ],
        };
        let mut out = Vec::new();
        header.write(&mut out);
        assert_eq!(out[0], 0x23);
        assert_eq!(out[1], 4 << 1 | 1);
        let mut pos = 0;
        assert_eq!(Header::read(&out, &mut pos).unwrap(), header);
        assert_eq!(pos, out.len());
    }

    #[test]
    fn time_zone_special_values() {
        assert_eq!(TimeZone::Relative.code(), 0b1111111);
        assert_eq!(TimeZone::Unknown.code(), 0b1000000);
        assert_eq!(TimeZone::Offset(0).code(), 0b0000000);
        assert_eq!(TimeZone::Offset(4).code(), 0b0000100); // +01:00
        assert_eq!(TimeZone::Offset(23).code(), 0b0010111); // +05:45
        assert_eq!(TimeZone::Offset(-20).code(), 0b1010100); // -05:00
        for tz in [
            TimeZone::Relative,
            TimeZone::Unknown,
            TimeZone::Offset(-62),
            TimeZone::Offset(-48),
            TimeZone::Offset(-1),
            TimeZone::Offset(0),
            TimeZone::Offset(56),
            TimeZone::Offset(63),
        ] {
            let b = tz.code() << 1 | 1;
            assert_eq!(TimeZone::from_code(b >> 1), tz);
        }
    }

    #[test]
    fn reject_unknown_critical_extension() {
        let data = [0x20, 0x01, 0x07, 0x00, 0x02, 0x00, 0x00];
        assert_eq!(
            Header::read(&data, &mut 0),
            Err(Error::UnknownCriticalExtension(0x02))
        );
    }

    #[test]
    fn reject_invalid_channel_count() {
        for n in [0, 1] {
            let data = [0x20, 0x01, 0x07, 0x00, 0x01, 0x01, n, 0x00];
            assert_eq!(Header::read(&data, &mut 0), Err(Error::InvalidChannelCount));
        }
        let data = [0x20, 0x01, 0x07, 0x00, 0x01, 0x01, 2, 0x00];
        assert_eq!(Header::read(&data, &mut 0).unwrap().channels, 2);
    }
}
