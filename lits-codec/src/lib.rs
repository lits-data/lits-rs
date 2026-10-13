// SPDX-License-Identifier: MIT OR Apache-2.0

//! LiTS - Lightweight Time Series Format
//!
//! Reference implementation of the LiTS format.
//!
//! - [`Writer`] and [`BlockEncoder`] encode samples into blocks.
//! - [`decode_block`] decodes a single block without framing.
//! - [`write_message`] and [`read_message`] create and read plain data (blocks separated by
//!   `0x00`, e.g. for network messages). [`read_message`] also accepts checked framing.
//! - [`write_file`] and [`read_file`] add and remove the checked framing of files (magic bytes,
//!   end of block marker and CRC) incl. recovery of corrupted files.

mod crc32;
mod decoder;
mod encoder;
mod file;
mod header;
mod varint;

use std::fmt;

pub use crc32::crc32;
pub use decoder::{decode_block, Block, Sample};
pub use encoder::{BlockEncoder, Config, Writer};
pub use file::{read_file, read_message, write_file, write_message, FileBlock, FileContents};
pub use header::{ext, Extension, Header, TimeUnit, TimeZone, ValueFormat};

/// Version of the format specification implemented by this crate
pub const VERSION: u8 = 1;

/// Magic bytes at the beginning of checked data (files)
pub const MAGIC: &[u8; 4] = b"LiTS";

/// Maximum number of channels accepted by the decoder
pub const MAX_CHANNELS: usize = 1 << 16;

/// Value of one channel of a sample
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// Scaled integer (multiply with the scaling factor of the value format to get the actual
    /// value)
    Int(i64),
    /// Unsigned integer (`UInt` value formats)
    UInt(u64),
    Bool(bool),
    Float(f32),
    Double(f64),
    /// Bit field (only the bits of the size of the value format may be set)
    Bits(u64),
    Str(String),
    /// Binary data (`Binary` value format)
    Bytes(Vec<u8>),
    /// Missing value (NaN for floats, empty string for strings)
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Data ended in the middle of a header or sample
    UnexpectedEnd,
    /// Varint is too long or not encoded with the minimum number of bytes
    InvalidVarint,
    UnsupportedVersion(u8),
    InvalidTimeUnit(u8),
    InvalidValueFormat(u8),
    UnknownCriticalExtension(u8),
    InvalidExtension,
    InvalidChannelCount,
    InvalidTag(u8),
    /// Timestamp tag at a position other than the first channel of a vector
    MisplacedTimeTag,
    TimeNotIncreasing,
    /// Timestamp too far after the `StartTime` of the block (more than 2^63 - 1)
    TimeOutOfRange,
    InvalidBool,
    InvalidFloat,
    InvalidUtf8,
    InvalidStringRef,
    /// Block does not end after a complete vector
    IncompleteVector,
    /// End of data reached without `0x00` byte at a tag position
    MissingTerminator,
    CrcMismatch,
    BadMagic,
    /// Value does not match the value format of the series
    TypeMismatch,
    /// Number of values does not match the number of channels
    WrongChannelCount,
    InvalidConfig(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnexpectedEnd => write!(f, "unexpected end of data"),
            Error::InvalidVarint => write!(f, "invalid varint"),
            Error::UnsupportedVersion(v) => write!(f, "unsupported format version {v}"),
            Error::InvalidTimeUnit(v) => write!(f, "invalid time unit 0x{v:02x}"),
            Error::InvalidValueFormat(v) => write!(f, "invalid value format 0x{v:02x}"),
            Error::UnknownCriticalExtension(t) => {
                write!(f, "unknown critical header extension 0x{t:02x}")
            }
            Error::InvalidExtension => write!(f, "invalid header extension"),
            Error::InvalidChannelCount => write!(f, "invalid number of channels"),
            Error::InvalidTag(b) => write!(f, "invalid tag 0x{b:02x}"),
            Error::MisplacedTimeTag => write!(f, "timestamp tag not at first channel"),
            Error::TimeNotIncreasing => write!(f, "timestamps not strictly increasing"),
            Error::TimeOutOfRange => write!(f, "timestamp too far after start of block"),
            Error::InvalidBool => write!(f, "boolean value other than 0 or 1"),
            Error::InvalidFloat => write!(f, "invalid floating point encoding"),
            Error::InvalidUtf8 => write!(f, "invalid UTF-8 string"),
            Error::InvalidStringRef => write!(f, "invalid string reference"),
            Error::IncompleteVector => write!(f, "block ends with incomplete vector"),
            Error::MissingTerminator => write!(f, "missing end of block marker"),
            Error::CrcMismatch => write!(f, "CRC mismatch"),
            Error::BadMagic => write!(f, "missing magic bytes"),
            Error::TypeMismatch => write!(f, "value does not match value format"),
            Error::WrongChannelCount => write!(f, "wrong number of values"),
            Error::InvalidConfig(msg) => write!(f, "invalid configuration: {msg}"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;
