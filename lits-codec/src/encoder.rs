// SPDX-License-Identifier: MIT OR Apache-2.0

//! Encoder

use std::collections::VecDeque;
use std::mem;

use crate::header::{ext, sign_extend, Extension, Header, TimeUnit, TimeZone, ValueFormat};
use crate::varint::{tagged_len, write_tagged, zigzag, INT_BITS, RLE_BITS, STR_BITS, TIME_BITS};
use crate::{Error, Result, Value, MAX_CHANNELS};

const TAG_RLE: u8 = 0x00;
const TAG_TIME: u8 = 0x40;
const TAG_TIME_VALUE: u8 = 0x60;
const TAG_INT: u8 = 0x80;
const TAG_PACKED: u8 = 0xC0;
const TAG_STR: u8 = 0x80;
const TAG_STR_REF: u8 = 0xC0;
/// Missing value marker for integers and booleans
const MISSING: u8 = 0xFF;
/// Empty string (length 0), also used for missing strings
const EMPTY_STR: u8 = 0x80;
/// Maximum bit width of packed groups (64 is reserved for the missing value marker)
const MAX_PACKED_WIDTH: u32 = 63;

const GROUP_SIZE: usize = 8;

const NAN_F32: u32 = 0x7FC0_0000;
const NAN_F64: u64 = 0x7FF8_0000_0000_0000;

/// Configuration of a time series
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub time_unit: TimeUnit,
    pub time_zone: TimeZone,
    pub value_format: ValueFormat,
    /// Number of channels (values per sample)
    pub channels: usize,
    /// Ancillary header extensions (name, unit, ...)
    pub metadata: Vec<Extension>,
}

impl Config {
    pub fn new(time_unit: TimeUnit, time_zone: TimeZone, value_format: ValueFormat) -> Config {
        Config {
            time_unit,
            time_zone,
            value_format,
            channels: 1,
            metadata: Vec::new(),
        }
    }

    pub fn with_channels(mut self, channels: usize) -> Config {
        self.channels = channels;
        self
    }

    pub fn with_metadata(mut self, kind: u8, value: impl Into<Vec<u8>>) -> Config {
        self.metadata.push(Extension::new(kind, value));
        self
    }

    fn validate(&self) -> Result<()> {
        if let TimeUnit::Seconds(n) = self.time_unit {
            if n > 24 {
                return Err(Error::InvalidConfig("time unit below 10^-24 s"));
            }
        }
        if let TimeZone::Offset(n) = self.time_zone {
            if !(-62..=63).contains(&n) {
                return Err(Error::InvalidConfig("UTC offset out of range"));
            }
        }
        match self.value_format {
            ValueFormat::IntBase2(exp) if !(-64..=63).contains(&exp) || exp == 0 => {
                return Err(Error::InvalidConfig("base-2 exponent out of range or 0"));
            }
            ValueFormat::IntBase10(exp) if !(-32..=31).contains(&exp) || exp == 0 => {
                return Err(Error::InvalidConfig("base-10 exponent out of range or 0"));
            }
            ValueFormat::Bits(size) | ValueFormat::UInt(size) | ValueFormat::SInt(size)
                if ![1, 2, 4, 8].contains(&size) =>
            {
                return Err(Error::InvalidConfig("size must be 1, 2, 4 or 8 bytes"));
            }
            _ => {}
        }
        if self.channels == 0 || self.channels > MAX_CHANNELS {
            return Err(Error::InvalidConfig("invalid number of channels"));
        }
        for e in &self.metadata {
            if e.kind == ext::END || ext::is_critical(e.kind) {
                return Err(Error::InvalidConfig(
                    "metadata must be ancillary extensions",
                ));
            }
        }
        Ok(())
    }
}

/// Encoding of a single value
#[derive(Clone)]
enum Kind {
    /// Value unchanged (stored with RLE or timestamp tag only)
    Unchanged,
    /// Encoded value incl. its tag
    Changed(Vec<u8>),
}

/// One value of the stream, waiting to be written
#[derive(Clone)]
struct Slot {
    /// Delta-of-delta of the timestamp (only non-zero for the first channel of a vector)
    dd: i64,
    kind: Kind,
    /// Delta of a valid integer value (`None` for missing values or non-integer formats)
    delta: Option<i64>,
}

/// Encoding state of a channel
#[derive(Clone, Default)]
struct Channel {
    int: i64,
    missing: bool,
    bits: u64,
    string: Vec<u8>,
}

/// Encodes samples into a single block
#[derive(Clone)]
pub struct BlockEncoder {
    header: Header,
    /// Encoded header, available after the first sample
    header_bytes: Vec<u8>,
    data: Vec<u8>,
    started: bool,
    last_time: u64,
    prev_t: i64,
    prev_d: i64,
    channels: Vec<Channel>,
    strings: Vec<Vec<u8>>,
    rle: u64,
    packing: bool,
    queue: VecDeque<Slot>,
}

impl BlockEncoder {
    /// Creates an encoder for a block. Ancillary extensions are only written if
    /// `include_metadata` is set.
    pub fn new(config: &Config, include_metadata: bool) -> Result<BlockEncoder> {
        config.validate()?;
        Ok(BlockEncoder {
            header: Header {
                time_unit: config.time_unit,
                time_zone: config.time_zone,
                value_format: config.value_format,
                start_time: 0,
                channels: config.channels,
                metadata: if include_metadata {
                    config.metadata.clone()
                } else {
                    Vec::new()
                },
            },
            header_bytes: Vec::new(),
            data: Vec::new(),
            started: false,
            last_time: 0,
            prev_t: 0,
            prev_d: 0,
            channels: vec![Channel::default(); config.channels],
            strings: Vec::new(),
            rle: 0,
            packing: true,
            queue: VecDeque::new(),
        })
    }

    /// Enables or disables bit-packed groups (enabled by default), has to be called before the
    /// first sample is added
    pub fn packing(mut self, packing: bool) -> BlockEncoder {
        self.packing = packing;
        self
    }

    /// Adds a sample with timestamp `time` (in the unit of the series) and one value per channel.
    ///
    /// The `StartTime` of the block is the timestamp of the first sample. Returns `false` if
    /// the sample was discarded because it has the same timestamp as the previous one.
    pub fn push(&mut self, time: u64, values: &[Value]) -> Result<bool> {
        if values.len() != self.channels.len() {
            return Err(Error::WrongChannelCount);
        }
        let format = self.header.value_format;
        if !values.iter().all(|v| matches_format(format, v)) {
            return Err(Error::TypeMismatch);
        }
        if !self.started {
            self.started = true;
            self.header.start_time = time;
            self.header.write(&mut self.header_bytes);
        } else if time == self.last_time {
            return Ok(false);
        } else if time < self.last_time {
            return Err(Error::TimeNotIncreasing);
        } else if !self.fits(time) {
            return Err(Error::TimeOutOfRange);
        }
        self.last_time = time;

        let t = time.wrapping_sub(self.header.start_time) as i64;
        let d = t.wrapping_sub(self.prev_t);
        let dd = d.wrapping_sub(self.prev_d);
        self.prev_t = t;
        self.prev_d = d;

        for (i, value) in values.iter().enumerate() {
            let slot = self.make_slot(i, value, if i == 0 { dd } else { 0 });
            self.emit(slot);
        }
        Ok(true)
    }

    /// Returns true if the timestamp can be stored relative to the `StartTime` of the block
    /// (as signed 64-bit integer)
    pub fn fits(&self, time: u64) -> bool {
        !self.started || time.wrapping_sub(self.header.start_time) <= i64::MAX as u64
    }

    /// Returns true if no sample was added yet
    pub fn is_empty(&self) -> bool {
        !self.started
    }

    /// Exact size of the block (without file framing) if it was finished now
    pub fn finish_len(&self) -> usize {
        if !self.started {
            return 0;
        }
        let rle_len = |rle: u64| {
            if rle > 0 {
                tagged_len(RLE_BITS, rle)
            } else {
                0
            }
        };
        let mut len = self.header_bytes.len() + self.data.len();
        // pending values are written individually when the block is finished
        let mut rle = self.rle;
        for s in &self.queue {
            match (&s.kind, s.dd != 0) {
                (Kind::Unchanged, false) => rle += 1,
                (kind, time_changed) => {
                    len += rle_len(rle);
                    rle = 0;
                    if time_changed {
                        len += tagged_len(TIME_BITS, zigzag(s.dd));
                    }
                    if let Kind::Changed(b) = kind {
                        len += b.len();
                    }
                }
            }
        }
        len + rle_len(rle)
    }

    /// Returns true if the sample is guaranteed to fit into a block with `max_size` bytes
    ///
    /// The block size after adding the sample is estimated with the exact current size plus
    /// an upper bound for the sample (see [`BlockEncoder::sample_len_bound`]).
    pub fn has_room(&self, time: u64, values: &[Value], max_size: usize) -> bool {
        let current = if self.started {
            self.finish_len()
        } else {
            let mut header = self.header.clone();
            header.start_time = time;
            let mut bytes = Vec::new();
            header.write(&mut bytes);
            bytes.len()
        };
        current + self.sample_len_bound(time, values) <= max_size
    }

    /// Upper bound for the number of bytes the sample adds to the size of the finished block
    ///
    /// Sum of the timestamp tag (if the interval changes) and the length of each value stored
    /// individually, but at least 1 byte per value (for a new or longer RLE count). Packed
    /// groups are only used if they need less space than the individual values.
    fn sample_len_bound(&self, time: u64, values: &[Value]) -> usize {
        let dd = if self.started {
            let t = time.wrapping_sub(self.header.start_time) as i64;
            t.wrapping_sub(self.prev_t).wrapping_sub(self.prev_d)
        } else {
            0
        };
        let mut len = if dd != 0 {
            tagged_len(TIME_BITS, zigzag(dd))
        } else {
            0
        };
        for (ch, value) in self.channels.iter().zip(values) {
            let format = self.header.value_format;
            let (kind, _, _) = encode_value(format, &mut ch.clone(), &self.strings, value);
            len += match kind {
                Kind::Changed(b) => b.len(),
                Kind::Unchanged => 1,
            };
        }
        len
    }

    /// Finishes the block and returns its bytes (without file framing), or `None` if the
    /// block is empty.
    pub fn finish(mut self) -> Option<Vec<u8>> {
        if !self.started {
            return None;
        }
        self.flush_queue();
        self.flush_rle();
        let mut block = self.header_bytes;
        block.extend_from_slice(&self.data);
        Some(block)
    }

    fn make_slot(&mut self, channel: usize, value: &Value, dd: i64) -> Slot {
        let format = self.header.value_format;
        let (kind, delta, new_string) =
            encode_value(format, &mut self.channels[channel], &self.strings, value);
        if let Some(string) = new_string {
            self.strings.push(string);
        }
        Slot { dd, kind, delta }
    }

    fn emit(&mut self, slot: Slot) {
        if slot.delta.is_none() || slot.dd != 0 {
            // a group can only start with a timestamp change and can't contain missing values
            self.flush_queue();
        }
        if slot.delta.is_none() || !self.packing {
            self.write_single(slot);
            return;
        }
        self.queue.push_back(slot);
        if self.queue.len() == GROUP_SIZE {
            if let Some(width) = self.packing_width() {
                self.write_packed(width);
            } else if let Some(slot) = self.queue.pop_front() {
                self.write_single(slot);
            }
        }
    }

    /// Returns the bit width if packing the queued values needs less space than writing them
    /// individually
    fn packing_width(&self) -> Option<u32> {
        let max = self
            .queue
            .iter()
            .map(|s| zigzag(s.delta.unwrap_or(0)))
            .max()
            .unwrap_or(0);
        let width = (64 - max.leading_zeros()).max(1);
        if width > MAX_PACKED_WIDTH {
            return None;
        }
        let packed = 1 + width as usize;

        // The timestamp tag has the same size in both cases, so it is not considered.
        let mut single = 0;
        let mut in_run = self.rle > 0;
        for s in &self.queue {
            match (&s.kind, s.dd != 0) {
                (Kind::Unchanged, false) => {
                    if !in_run {
                        single += 1;
                        in_run = true;
                    }
                }
                (Kind::Unchanged, true) => in_run = false,
                (Kind::Changed(b), _) => {
                    single += b.len();
                    in_run = false;
                }
            }
        }
        (packed < single).then_some(width)
    }

    fn write_packed(&mut self, width: u32) {
        self.flush_rle();
        let slots: Vec<Slot> = self.queue.drain(..).collect();
        if slots[0].dd != 0 {
            write_tagged(
                &mut self.data,
                TAG_TIME_VALUE,
                TIME_BITS,
                zigzag(slots[0].dd),
            );
        }
        self.data.push(TAG_PACKED | (width - 1) as u8);
        let mut acc: u128 = 0;
        let mut bits = 0;
        for s in &slots {
            acc |= (zigzag(s.delta.unwrap_or(0)) as u128) << bits;
            bits += width;
            while bits >= 8 {
                self.data.push(acc as u8);
                acc >>= 8;
                bits -= 8;
            }
        }
    }

    fn write_single(&mut self, slot: Slot) {
        match (slot.kind, slot.dd != 0) {
            (Kind::Unchanged, false) => self.rle += 1,
            (Kind::Unchanged, true) => {
                self.flush_rle();
                write_tagged(&mut self.data, TAG_TIME, TIME_BITS, zigzag(slot.dd));
            }
            (Kind::Changed(b), time_changed) => {
                self.flush_rle();
                if time_changed {
                    write_tagged(&mut self.data, TAG_TIME_VALUE, TIME_BITS, zigzag(slot.dd));
                }
                self.data.extend_from_slice(&b);
            }
        }
    }

    fn flush_queue(&mut self) {
        while let Some(slot) = self.queue.pop_front() {
            self.write_single(slot);
        }
    }

    fn flush_rle(&mut self) {
        if self.rle > 0 {
            write_tagged(&mut self.data, TAG_RLE, RLE_BITS, self.rle);
            self.rle = 0;
        }
    }
}

/// Encodes a value relative to the previous value of the channel and updates the channel state
///
/// Returns the encoding, the delta of a valid integer value and a new string, which has to be
/// added to the string table.
fn encode_value(
    format: ValueFormat,
    ch: &mut Channel,
    strings: &[Vec<u8>],
    value: &Value,
) -> (Kind, Option<i64>, Option<Vec<u8>>) {
    let mut new_string = None;
    let (kind, delta) = match format {
        ValueFormat::IntBase2(_)
        | ValueFormat::IntBase10(_)
        | ValueFormat::UInt(_)
        | ValueFormat::SInt(_)
        | ValueFormat::Bool => {
            let v = match value {
                Value::Int(v) => Some(*v),
                Value::UInt(v) => Some(*v as i64),
                Value::Bool(b) => Some(*b as i64),
                _ => None,
            };
            match v {
                None if ch.missing => (Kind::Unchanged, None),
                None => {
                    ch.missing = true;
                    (Kind::Changed(vec![MISSING]), None)
                }
                Some(v) => {
                    // modulo 2^bits, so that wrapping fixed-width integers give small deltas
                    let delta = sign_extend(v.wrapping_sub(ch.int), format.int_bits());
                    let kind = if delta == 0 && !ch.missing {
                        Kind::Unchanged
                    } else {
                        // delta 0 after a missing value is stored explicitly (0x80)
                        let mut b = Vec::new();
                        write_tagged(&mut b, TAG_INT, INT_BITS, zigzag(delta));
                        Kind::Changed(b)
                    };
                    ch.int = v;
                    ch.missing = false;
                    (kind, Some(delta))
                }
            }
        }
        ValueFormat::Float | ValueFormat::Double => {
            let (bits, size) = match value {
                Value::Float(f) if f.is_nan() => (NAN_F32 as u64, 4),
                Value::Float(f) => (f.to_bits() as u64, 4),
                Value::Double(f) if f.is_nan() => (NAN_F64, 8),
                Value::Double(f) => (f.to_bits(), 8),
                _ if format == ValueFormat::Float => (NAN_F32 as u64, 4),
                _ => (NAN_F64, 8),
            };
            let xor = bits ^ ch.bits;
            ch.bits = bits;
            if xor == 0 {
                (Kind::Unchanged, None)
            } else {
                (Kind::Changed(encode_xor(xor, size)), None)
            }
        }
        ValueFormat::Bits(size) => match value {
            Value::Bits(bits) => {
                let xor = bits ^ ch.bits;
                // an XOR of 0 after a missing value is stored explicitly
                let kind = if xor == 0 && !ch.missing {
                    Kind::Unchanged
                } else {
                    Kind::Changed(encode_xor(xor, size.into()))
                };
                ch.bits = *bits;
                ch.missing = false;
                (kind, None)
            }
            _ if ch.missing => (Kind::Unchanged, None),
            _ => {
                ch.missing = true;
                (Kind::Changed(vec![MISSING]), None)
            }
        },
        ValueFormat::Utf8String | ValueFormat::Binary => {
            let s = match value {
                Value::Str(s) => s.as_bytes(),
                Value::Bytes(b) => b.as_slice(),
                _ => &[],
            };
            let kind = if s == ch.string.as_slice() {
                Kind::Unchanged
            } else if s.is_empty() {
                Kind::Changed(vec![EMPTY_STR])
            } else {
                let mut b = Vec::new();
                if let Some(idx) = strings.iter().position(|x| x == s) {
                    write_tagged(&mut b, TAG_STR_REF, STR_BITS, idx as u64);
                } else {
                    write_tagged(&mut b, TAG_STR, STR_BITS, s.len() as u64);
                    b.extend_from_slice(s);
                    new_string = Some(s.to_vec());
                }
                Kind::Changed(b)
            };
            ch.string = s.to_vec();
            (kind, None)
        }
    };
    (kind, delta, new_string)
}

fn matches_format(format: ValueFormat, value: &Value) -> bool {
    matches!(
        (format, value),
        (_, Value::Missing)
            | (
                ValueFormat::IntBase2(_) | ValueFormat::IntBase10(_),
                Value::Int(_)
            )
            | (ValueFormat::Bool, Value::Bool(_))
            | (ValueFormat::Float, Value::Float(_))
            | (ValueFormat::Double, Value::Double(_))
            | (ValueFormat::Utf8String, Value::Str(_))
            | (ValueFormat::Binary, Value::Bytes(_))
    ) || match (format, value) {
        (ValueFormat::Bits(size), Value::Bits(v)) | (ValueFormat::UInt(size), Value::UInt(v)) => {
            size >= 8 || v >> (8 * size) == 0
        }
        (ValueFormat::SInt(size), Value::Int(v)) => sign_extend(*v, 8 * size as u32) == *v,
        _ => false,
    }
}

/// Encodes the XOR of two values with `size` bytes (floats or bit fields)
fn encode_xor(xor: u64, size: u32) -> Vec<u8> {
    if xor == 0 {
        // no remaining bytes, only used for bit fields after a missing value
        return vec![0x80 | size as u8];
    }
    let leading = (xor.leading_zeros() - (64 - 8 * size)) / 8;
    let trailing = xor.trailing_zeros() / 8;
    let mut b = vec![0x80 | (leading << 4) as u8 | trailing as u8];
    let mut x = xor >> (8 * trailing);
    for _ in 0..size - leading - trailing {
        b.push(x as u8);
        x >>= 8;
    }
    b
}

/// Encodes samples into blocks with a maximum size
pub struct Writer {
    config: Config,
    max_block_size: usize,
    repeat_metadata: bool,
    packing: bool,
    current: BlockEncoder,
    blocks: Vec<Vec<u8>>,
    last_time: Option<u64>,
}

impl Writer {
    /// Creates a writer for blocks with at most `max_block_size` bytes (without file framing).
    /// The metadata is only stored in the first block.
    ///
    /// A block is finished as soon as the next sample is not guaranteed to fit into it (see
    /// [`BlockEncoder::has_room`]), so blocks can be a few bytes smaller than the maximum.
    pub fn new(config: Config, max_block_size: usize) -> Result<Writer> {
        let current = BlockEncoder::new(&config, true)?;
        Ok(Writer {
            config,
            max_block_size,
            repeat_metadata: false,
            packing: true,
            current,
            blocks: Vec::new(),
            last_time: None,
        })
    }

    /// Store the metadata in every block instead of the first block only
    pub fn repeat_metadata(mut self, repeat: bool) -> Writer {
        self.repeat_metadata = repeat;
        self
    }

    /// Enables or disables bit-packed groups (enabled by default), has to be called before the
    /// first sample is added. Without packing, noisy integers need more space, but the output
    /// is the same as that of simple encoders which don't support packing.
    pub fn packing(mut self, packing: bool) -> Writer {
        self.packing = packing;
        self.current = self.current.packing(packing);
        self
    }

    /// Adds a sample. Returns `false` if the sample was discarded because it has the same
    /// timestamp as the previous one. If the timestamp is before the previous one (e.g. the
    /// clock went backwards) or too far after the start of the block, a new block is started.
    pub fn push(&mut self, time: u64, values: &[Value]) -> Result<bool> {
        if let Some(last) = self.last_time {
            if time == last {
                return Ok(false);
            }
            if time < last || !self.current.fits(time) {
                self.finish_block()?;
            }
        }
        if !self.current.has_room(time, values, self.max_block_size) {
            if !self.current.is_empty() {
                self.finish_block()?;
            }
            if !self.current.has_room(time, values, self.max_block_size) {
                return Err(Error::InvalidConfig(
                    "maximum block size too small for a sample",
                ));
            }
        }
        self.current.push(time, values)?;
        self.last_time = Some(time);
        Ok(true)
    }

    /// Takes the blocks finished so far (e.g. to send them over the network)
    pub fn take_blocks(&mut self) -> Vec<Vec<u8>> {
        mem::take(&mut self.blocks)
    }

    /// Finishes the current block and returns all remaining blocks
    pub fn finish(mut self) -> Vec<Vec<u8>> {
        if let Some(block) = self.current.finish() {
            self.blocks.push(block);
        }
        self.blocks
    }

    fn finish_block(&mut self) -> Result<()> {
        let next = BlockEncoder::new(&self.config, self.repeat_metadata)?.packing(self.packing);
        if let Some(block) = mem::replace(&mut self.current, next).finish() {
            self.blocks.push(block);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finish_len_is_exact() {
        let config = Config::new(
            TimeUnit::Seconds(0),
            TimeZone::Unknown,
            ValueFormat::SInt(8),
        )
        .with_channels(2);
        let mut enc = BlockEncoder::new(&config, true).unwrap();
        let mut state = 1u64;
        let mut t = 1000;
        for i in 0..2000 {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let r = state >> 33;
            t += if r.is_multiple_of(13) { 1 + r % 5 } else { 3 };
            let value = |shift: u64| match (r >> shift) % 10 {
                0 => Value::Missing,
                1..=5 => Value::Int(i / 50),
                _ => Value::Int(((r >> (shift + 4)) % 9) as i64 - 4 + i / 50),
            };
            enc.push(t, &[value(0), value(8)]).unwrap();
            assert_eq!(
                enc.clone().finish().unwrap().len(),
                enc.finish_len(),
                "sample {i}"
            );
        }
    }

    #[test]
    fn sample_len_bound_holds() {
        let formats = [
            ValueFormat::SInt(8),
            ValueFormat::IntBase10(-2),
            ValueFormat::Bool,
            ValueFormat::Float,
            ValueFormat::Bits(2),
            ValueFormat::Utf8String,
        ];
        for format in formats {
            let config =
                Config::new(TimeUnit::Seconds(0), TimeZone::Relative, format).with_channels(2);
            let mut enc = BlockEncoder::new(&config, true).unwrap();
            let mut state = 1u64;
            let mut t = 1000;
            for i in 0..3000i64 {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let r = state >> 33;
                t += if r.is_multiple_of(17) {
                    1 + r % 100
                } else {
                    10
                };
                let value = |shift: u64| {
                    let x = (r >> shift) % 16;
                    let step = if x > 13 {
                        1 << (r % 40)
                    } else {
                        (x % 5) as i64 - 2
                    };
                    match (x, format) {
                        (0, _) => Value::Missing,
                        (1..=6, ValueFormat::Utf8String) => Value::Str("idle".into()),
                        (_, ValueFormat::Utf8String) => Value::Str(format!("s{}", step & 7)),
                        (1..=6, ValueFormat::Bool) => Value::Bool(false),
                        (_, ValueFormat::Bool) => Value::Bool(step > 0),
                        (1..=6, ValueFormat::Float) => Value::Float(1.5),
                        (_, ValueFormat::Float) => Value::Float((i + step) as f32 * 0.1),
                        (1..=6, ValueFormat::Bits(_)) => Value::Bits(0x0100),
                        (_, ValueFormat::Bits(_)) => Value::Bits((step & 0xFFFF) as u64),
                        (1..=6, _) => Value::Int(i / 50),
                        _ => Value::Int(i / 50 + step),
                    }
                };
                let values = [value(0), value(8)];
                let started = !enc.is_empty();
                let before = enc.finish_len();
                let bound = enc.sample_len_bound(t, &values);
                enc.push(t, &values).unwrap();
                // the header added with the first sample is considered separately in has_room()
                let after = enc.finish_len();
                assert!(
                    !started || after <= before + bound,
                    "{format:?}, sample {i}"
                );
            }
        }
    }

    #[test]
    fn xor_encoding() {
        assert_eq!(encode_xor(0x0012_3400, 4), [0b1001_0001, 0x34, 0x12]);
        assert_eq!(encode_xor(0x8000_0000_0000_0001, 8)[0], 0x80);
        // single bit of a 16-bit field
        assert_eq!(encode_xor(0x1000, 2), [0b1000_0001, 0x10]);
        // XOR of 0 (no remaining bytes)
        assert_eq!(encode_xor(0, 2), [0x82]);
    }

    #[test]
    fn rle_and_time_tags() {
        let config = Config::new(
            TimeUnit::Seconds(0),
            TimeZone::Relative,
            ValueFormat::SInt(8),
        );
        let mut enc = BlockEncoder::new(&config, false).unwrap();
        for t in 0..5 {
            enc.push(100 + t * 10, &[Value::Int(0)]).unwrap();
        }
        enc.push(200, &[Value::Int(1)]).unwrap();
        let block = enc.finish().unwrap();
        assert_eq!(
            block,
            [
                0x20, // version 1, seconds
                0xFE, // relative time, no extensions
                0x07, // i64
                100,  // StartTime
                0x01, // first sample unchanged
                0x54, 0x01, // interval changed by +10
                0x03, // 3 times unchanged
                0x74, 0x06, // interval changed by +50 ...
                0x82, // ... value +1
            ]
        );
    }
}
