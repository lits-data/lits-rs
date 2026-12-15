// SPDX-License-Identifier: MIT OR Apache-2.0

use lits_codec::{
    decode_block, ext, read_file, read_message, write_file, write_message, BlockEncoder, Config,
    Error, TimeUnit, TimeZone, Value, ValueFormat, Writer,
};

/// Simple deterministic pseudo-random number generator
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    fn range(&mut self, n: u64) -> i64 {
        (self.next() % n) as i64
    }
}

fn config(format: ValueFormat) -> Config {
    Config::new(TimeUnit::Seconds(0), TimeZone::Offset(4), format)
}

/// Encodes the samples into a single block and decodes them again
fn roundtrip(config: &Config, samples: &[(u64, Vec<Value>)]) -> Vec<u8> {
    let mut enc = BlockEncoder::new(config, true).unwrap();
    for (t, values) in samples {
        assert!(enc.push(*t, values).unwrap());
    }
    let block = enc.finish().unwrap();
    let decoded = decode_block(&block).unwrap();
    assert_eq!(decoded.header.channels, config.channels);
    assert_eq!(decoded.samples.len(), samples.len());
    for (s, (t, values)) in decoded.samples.iter().zip(samples) {
        assert_eq!(s.time, *t);
        assert_eq!(&s.values, values);
    }
    block
}

#[test]
fn spec_example_packed_group() {
    let block = [
        0x20,
        0x80,
        0x07,
        0x00, // header: seconds, relative, i64, StartTime 0
        0x01, // t = 0: value 0
        0x42, // t = 1: interval changed by +1, value unchanged
        0b1100_0010,
        0b0000_1100,
        0b0011_1100,
        0b1001_0101, // packed group
    ];
    let decoded = decode_block(&block).unwrap();
    let values: Vec<_> = decoded
        .samples
        .iter()
        .map(|s| s.values[0].clone())
        .collect();
    let expected: Vec<_> = [0, 0, 2, 1, 1, 4, 2, 3, 0, 2]
        .into_iter()
        .map(Value::Int)
        .collect();
    assert_eq!(values, expected);
    assert_eq!(decoded.samples.last().unwrap().time, 9);
}

#[test]
fn spec_example_vectors() {
    let block = [
        0x20, 0x81, 0x07, 0x00, // header with extensions
        0x01, 0x01, 0x03, 0x00, // 3 channels, end of extensions
        0x03, // t = 0: x, y, z unchanged (0)
        0x42, 0x02, // t = 1: interval +1, x, y, z unchanged
        0x86, 0x81, 0x03, 0x82, 0x03, 0x62, 0x84, // example from the specification
        0x02, // y, z of the last vector unchanged
    ];
    let decoded = decode_block(&block).unwrap();
    let expected = [
        (0, [0, 0, 0]),
        (1, [0, 0, 0]),
        (2, [3, -1, 0]),
        (3, [3, -1, 1]),
        (4, [3, -1, 1]),
        (6, [5, -1, 1]),
    ];
    assert_eq!(decoded.samples.len(), expected.len());
    for (s, (t, v)) in decoded.samples.iter().zip(expected) {
        assert_eq!(s.time, t);
        assert_eq!(s.values, v.map(Value::Int));
    }
}

#[test]
fn noisy_integers_use_packed_groups() {
    let mut rng = Lcg(1);
    let samples: Vec<_> = (0..1000)
        .map(|i| {
            (
                1_700_000_000 + i * 10,
                vec![Value::Int(1000 + rng.range(7) - 3)],
            )
        })
        .collect();
    let block = roundtrip(&config(ValueFormat::IntBase10(-1)), &samples);
    // packed with 3 bits per delta, individually at least 1 byte per sample
    assert!(block.len() < 700, "block size {}", block.len());
}

#[test]
fn integers_with_irregular_time_and_missing_values() {
    let mut rng = Lcg(2);
    let mut t = 0;
    let mut v = 0i64;
    let mut samples = Vec::new();
    for _ in 0..2000 {
        t += 1 + rng.range(3) as u64;
        let value = match rng.range(10) {
            0 => Value::Missing,
            1..=4 => Value::Int(v),
            5 => {
                v = v.wrapping_add(rng.next() as i64 * 1_000_000_000);
                Value::Int(v)
            }
            _ => {
                v += rng.range(41) - 20;
                Value::Int(v)
            }
        };
        samples.push((t, vec![value]));
    }
    roundtrip(&config(ValueFormat::IntBase2(-4)), &samples);
}

#[test]
fn missing_value_followed_by_same_value() {
    let samples = vec![
        (0, vec![Value::Int(5)]),
        (1, vec![Value::Missing]),
        (2, vec![Value::Missing]),
        (3, vec![Value::Int(5)]),
        (4, vec![Value::Int(5)]),
    ];
    let block = roundtrip(&config(ValueFormat::SInt(8)), &samples);
    // value 5, interval +1 with missing value, still missing, delta 0 (valid again), unchanged
    assert_eq!(&block[4..], [0x8A, 0x62, 0xFF, 0x01, 0x80, 0x01]);
}

#[test]
fn delta_zero_for_valid_value_is_accepted() {
    // value 5, interval +1, delta 0 (equivalent to RLE 1), RLE 1
    let block = [0x20, 0x80, 0x07, 0x00, 0x8A, 0x42, 0x80, 0x01];
    let decoded = decode_block(&block).unwrap();
    let values: Vec<_> = decoded
        .samples
        .iter()
        .map(|s| s.values[0].clone())
        .collect();
    assert_eq!(values, [5, 5, 5, 5].map(Value::Int));
}

#[test]
fn extreme_integers() {
    let values = [0, i64::MAX, i64::MIN, -1, 1, i64::MIN, i64::MAX, 0, 42, -42];
    let samples: Vec<_> = values
        .iter()
        .enumerate()
        .map(|(i, v)| (i as u64, vec![Value::Int(*v)]))
        .collect();
    roundtrip(&config(ValueFormat::SInt(8)), &samples);
}

#[test]
fn booleans() {
    let mut rng = Lcg(3);
    let samples: Vec<_> = (0..500)
        .map(|i| {
            let value = match rng.range(8) {
                0 => Value::Missing,
                1 => Value::Bool(true),
                _ => Value::Bool(false),
            };
            (i * 60, vec![value])
        })
        .collect();
    roundtrip(&config(ValueFormat::Bool), &samples);
}

#[test]
fn invalid_boolean_is_rejected() {
    let block = [0x20, 0x80, 0x0C, 0x00, 0x84];
    assert_eq!(decode_block(&block), Err(Error::InvalidBool));
}

#[test]
fn floats_and_doubles() {
    let mut rng = Lcg(4);
    let floats: Vec<_> = (0..500)
        .map(|i| {
            let value = match rng.range(10) {
                0 => Value::Missing,
                1..=3 => Value::Float(20.5),
                _ => Value::Float(20.0 + rng.range(100) as f32 / 10.0),
            };
            (i, vec![value])
        })
        .collect();
    roundtrip(&config(ValueFormat::Float), &floats);

    let doubles: Vec<_> = (0..500)
        .map(|i| {
            let value = match rng.range(10) {
                0 => Value::Missing,
                1 => Value::Double(0.0),
                2 => Value::Double(-1e300),
                _ => Value::Double((i as f64).sin()),
            };
            (i, vec![value])
        })
        .collect();
    roundtrip(&config(ValueFormat::Double), &doubles);
}

#[test]
fn fixed_width_integers() {
    let mut rng = Lcg(7);
    for size in [1u8, 2, 4, 8] {
        let bits = 8 * size as u32;
        let mask = if size == 8 { u64::MAX } else { (1 << bits) - 1 };
        // counter which wraps around at its maximum value
        let mut counter = mask - 50;
        let samples: Vec<_> = (0..300)
            .map(|i| {
                counter = counter.wrapping_add(rng.range(5) as u64) & mask;
                let value = if rng.range(10) == 0 {
                    Value::Missing
                } else {
                    Value::UInt(counter)
                };
                (i, vec![value])
            })
            .collect();
        roundtrip(&config(ValueFormat::UInt(size)), &samples);
    }
    for size in [1u8, 2, 4] {
        let bits = 8 * size as u32;
        let (min, max) = (-(1i64 << (bits - 1)), (1i64 << (bits - 1)) - 1);
        let samples: Vec<_> = (0..300)
            .map(|i| {
                let value = match rng.range(10) {
                    0 => Value::Missing,
                    1 => Value::Int(min),
                    2 => Value::Int(max),
                    _ => Value::Int(rng.range(201) - 100),
                };
                (i, vec![value])
            })
            .collect();
        roundtrip(&config(ValueFormat::SInt(size)), &samples);
    }
}

#[test]
fn wrapping_counter_has_small_delta() {
    let samples = vec![(0, vec![Value::UInt(65534)]), (1, vec![Value::UInt(2)])];
    let block = roundtrip(&config(ValueFormat::UInt(2)), &samples);
    // interval changed by +1, and the wrap from 65534 to 2 is stored as delta +4 (zig-zag 8)
    assert_eq!(block[block.len() - 2..], [0x62, 0x88]);
}

#[test]
fn fixed_width_integer_out_of_range_is_rejected() {
    let mut enc = BlockEncoder::new(&config(ValueFormat::UInt(1)), false).unwrap();
    assert_eq!(enc.push(0, &[Value::UInt(256)]), Err(Error::TypeMismatch));
    let mut enc = BlockEncoder::new(&config(ValueFormat::SInt(1)), false).unwrap();
    assert_eq!(enc.push(0, &[Value::Int(128)]), Err(Error::TypeMismatch));
    assert_eq!(enc.push(0, &[Value::Int(-129)]), Err(Error::TypeMismatch));
}

#[test]
fn bit_fields() {
    for size in [1u8, 2, 4, 8] {
        let mask = if size == 8 {
            u64::MAX
        } else {
            (1 << (8 * size)) - 1
        };
        let mut rng = Lcg(size.into());
        let mut flags = 0u64;
        let samples: Vec<_> = (0..300)
            .map(|i| {
                let value = match rng.range(10) {
                    0 => Value::Missing,
                    1..=2 => {
                        // toggle a single flag
                        flags ^= 1 << rng.range(8 * size as u64);
                        Value::Bits(flags)
                    }
                    3 => Value::Bits(rng.next() & mask),
                    _ => Value::Bits(flags),
                };
                (i, vec![value])
            })
            .collect();
        roundtrip(&config(ValueFormat::Bits(size)), &samples);
    }
}

#[test]
fn bit_field_after_missing_value() {
    let samples: Vec<_> = [
        Value::Bits(5),
        Value::Missing,
        Value::Bits(5),
        Value::Bits(5),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, v)| (i as u64, vec![v]))
    .collect();
    let block = roundtrip(&config(ValueFormat::Bits(2)), &samples);
    // value 5, interval changed and missing, XOR of 0 (no remaining bytes), repetition 1
    assert_eq!(
        block[block.len() - 6..],
        [0x90, 0x05, 0x62, 0xFF, 0x82, 0x01]
    );
}

#[test]
fn bit_field_out_of_range_is_rejected() {
    let mut enc = BlockEncoder::new(&config(ValueFormat::Bits(1)), false).unwrap();
    assert_eq!(enc.push(0, &[Value::Bits(0x100)]), Err(Error::TypeMismatch));
}

#[test]
fn invalid_xor_encoding_is_rejected() {
    // 16-bit field: 1 leading and 1 trailing zero byte leave no remaining byte
    let block = [0x20, 0x80, 0x09, 0x00, 0x91];
    assert_eq!(decode_block(&block), Err(Error::InvalidFloat));
    // 8-bit field: 2 trailing zero bytes are more than the size
    let block = [0x20, 0x80, 0x08, 0x00, 0x82];
    assert_eq!(decode_block(&block), Err(Error::InvalidFloat));
}

#[test]
fn strings() {
    let words = ["v1.0.0", "v1.0.1", "", "abc", "äöü €"];
    let mut rng = Lcg(5);
    let samples: Vec<_> = (0..300)
        .map(|i| {
            let w = words[rng.range(words.len() as u64) as usize];
            let value = if w.is_empty() {
                Value::Missing
            } else {
                Value::Str(w.into())
            };
            (i * 3600, vec![value])
        })
        .collect();
    let block = roundtrip(&config(ValueFormat::Utf8String), &samples);
    // every string literal is stored only once
    let count = |w: &str| {
        block
            .windows(w.len())
            .filter(|x| *x == w.as_bytes())
            .count()
    };
    assert_eq!(count("v1.0.1"), 1);
}

#[test]
fn binary_data() {
    // incl. zero bytes and invalid UTF-8
    let values: [&[u8]; 5] = [
        &[0x00],
        &[0xFF, 0xFE, 0x00, 0x01],
        &[],
        &[0xC3, 0x28],
        &[0xAB; 40],
    ];
    let mut rng = Lcg(6);
    let samples: Vec<_> = (0..300)
        .map(|i| {
            let b = values[rng.range(values.len() as u64) as usize];
            let value = if b.is_empty() {
                Value::Missing
            } else {
                Value::Bytes(b.to_vec())
            };
            (i * 60, vec![value])
        })
        .collect();
    roundtrip(&config(ValueFormat::Binary), &samples);
}

#[test]
fn invalid_utf8_is_only_rejected_for_strings() {
    // string with length 2 and the invalid UTF-8 sequence 0xC3 0x28
    let mut block = [0x20, 0x80, 0x10, 0x00, 0x82, 0xC3, 0x28];
    assert_eq!(decode_block(&block), Err(Error::InvalidUtf8));
    block[2] = 0x11;
    let decoded = decode_block(&block).unwrap();
    assert_eq!(decoded.samples[0].values, [Value::Bytes(vec![0xC3, 0x28])]);
}

#[test]
fn vectors() {
    let config = config(ValueFormat::IntBase10(-3))
        .with_channels(3)
        .with_metadata(ext::NAME, "Acceleration")
        .with_metadata(ext::CHANNEL_NAMES, "x,y,z")
        .with_metadata(ext::UNIT, "m/s2");
    let mut rng = Lcg(6);
    let mut t = 1000;
    let samples: Vec<_> = (0..1000)
        .map(|i| {
            t += if i % 50 == 0 { 7 } else { 5 };
            let values = (0..3)
                .map(|ch| match rng.range(20) {
                    0 => Value::Missing,
                    1..=9 => Value::Int(ch * 100),
                    _ => Value::Int(ch * 100 + rng.range(9) - 4),
                })
                .collect();
            (t, values)
        })
        .collect();
    let block = roundtrip(&config, &samples);
    let header = decode_block(&block).unwrap().header;
    assert_eq!(header.metadata_str(ext::CHANNEL_NAMES), Some("x,y,z"));
}

#[test]
fn duplicate_and_decreasing_timestamps() {
    let config = config(ValueFormat::SInt(8));
    let mut enc = BlockEncoder::new(&config, false).unwrap();
    assert!(enc.push(10, &[Value::Int(1)]).unwrap());
    assert!(!enc.push(10, &[Value::Int(2)]).unwrap());
    assert_eq!(enc.push(9, &[Value::Int(3)]), Err(Error::TimeNotIncreasing));

    // the writer starts a new block if the clock goes backwards
    let mut writer = Writer::new(config, 1024).unwrap();
    for t in [100, 110, 120, 50, 60] {
        writer.push(t, &[Value::Int(t as i64)]).unwrap();
    }
    let blocks = writer.finish();
    assert_eq!(blocks.len(), 2);
    assert_eq!(decode_block(&blocks[1]).unwrap().header.start_time, 50);
}

#[test]
fn timestamps_too_far_after_start() {
    let config = config(ValueFormat::SInt(8));
    let far = 1 << 63;
    let mut enc = BlockEncoder::new(&config, false).unwrap();
    enc.push(0, &[Value::Int(0)]).unwrap();
    assert_eq!(enc.push(far, &[Value::Int(1)]), Err(Error::TimeOutOfRange));

    let mut writer = Writer::new(config, 1024).unwrap();
    for t in [0, far - 1, far, u64::MAX] {
        writer.push(t, &[Value::Int(1)]).unwrap();
    }
    let blocks = writer.finish();
    assert_eq!(blocks.len(), 2);
    let times: Vec<u64> = blocks
        .iter()
        .flat_map(|b| decode_block(b).unwrap().samples)
        .map(|s| s.time)
        .collect();
    assert_eq!(times, [0, far - 1, far, u64::MAX]);
}

fn test_blocks() -> (Vec<Vec<u8>>, usize) {
    let config = config(ValueFormat::IntBase10(-1)).with_metadata(ext::NAME, "Temperature");
    let mut writer = Writer::new(config, 200).unwrap();
    let mut rng = Lcg(7);
    let mut v = 200;
    let n = 2000;
    for i in 0..n {
        v += rng.range(5) - 2;
        writer.push(i * 900, &[Value::Int(v)]).unwrap();
    }
    let blocks = writer.finish();
    assert!(blocks.len() > 5);
    (blocks, n as usize)
}

fn test_file() -> (Vec<u8>, usize) {
    let (blocks, n) = test_blocks();
    (write_file(&blocks), n)
}

fn sample_count(contents: &lits_codec::FileContents) -> usize {
    contents.blocks.iter().map(|b| b.block.samples.len()).sum()
}

#[test]
fn file_roundtrip() {
    let (file, n) = test_file();
    let contents = read_file(&file).unwrap();
    assert_eq!(sample_count(&contents), n);
    assert_eq!(contents.skipped_bytes, 0);
    assert!(contents.blocks.iter().all(|b| b.verified));
    // metadata only in the first block
    assert_eq!(
        contents.blocks[0].block.header.metadata_str(ext::NAME),
        Some("Temperature")
    );
    assert!(contents.blocks[1].block.header.metadata.is_empty());
    // timestamps are continuous across blocks
    let times: Vec<u64> = contents
        .blocks
        .iter()
        .flat_map(|b| b.block.samples.iter().map(|s| s.time))
        .collect();
    assert!(times.windows(2).all(|w| w[1] == w[0] + 900));
}

#[test]
fn file_with_corrupted_block() {
    let (mut file, n) = test_file();
    let total_blocks = read_file(&file).unwrap().blocks.len();
    file[400] ^= 0x10;
    let contents = read_file(&file).unwrap();
    assert_eq!(contents.blocks.len(), total_blocks - 1);
    assert!(contents.skipped_bytes > 0);
    assert!(sample_count(&contents) < n);
}

#[test]
fn file_with_incomplete_last_block_in_erased_flash() {
    let (file, _) = test_file();
    let total_blocks = read_file(&file).unwrap().blocks.len();
    // remove CRC, end of block marker and a few bytes of data of the last block
    let mut flash = file[..file.len() - 8].to_vec();
    flash.resize(flash.len() + 4096, 0xFF);
    let contents = read_file(&flash).unwrap();
    assert_eq!(contents.blocks.len(), total_blocks);
    assert!(!contents.blocks.last().unwrap().verified);
    assert!(!contents.blocks.last().unwrap().block.samples.is_empty());

    // erased flash after complete blocks
    let mut flash = file.clone();
    flash.resize(flash.len() + 4096, 0xFF);
    let contents = read_file(&flash).unwrap();
    assert_eq!(contents.blocks.len(), total_blocks);
    assert!(contents.blocks.iter().all(|b| b.verified));
    assert_eq!(contents.skipped_bytes, 0);
}

#[test]
fn maximum_block_size() {
    let mut rng = Lcg(8);
    for max in [64, 100, 256] {
        let config = config(ValueFormat::SInt(8)).with_channels(3);
        let mut writer = Writer::new(config, max).unwrap();
        let mut samples = Vec::new();
        let mut t = 0;
        for _ in 0..3000 {
            t += 1 + rng.range(2) as u64;
            let values: Vec<Value> = (0..3)
                .map(|_| match rng.range(10) {
                    0 => Value::Missing,
                    1..=4 => Value::Int(7),
                    _ => Value::Int(rng.range(2001) - 1000),
                })
                .collect();
            writer.push(t, &values).unwrap();
            samples.push((t, values));
        }
        let blocks = writer.finish();
        assert!(
            blocks.iter().all(|b| b.len() <= max),
            "block larger than {max} bytes"
        );
        let decoded: Vec<_> = blocks
            .iter()
            .flat_map(|b| decode_block(b).unwrap().samples)
            .collect();
        assert_eq!(decoded.len(), samples.len());
        for (d, (t, v)) in decoded.iter().zip(&samples) {
            assert_eq!((d.time, &d.values), (*t, v));
        }
    }
    // a sample that can't fit into an empty block is rejected (header >= 4 bytes, value 7 bytes)
    let mut writer = Writer::new(config(ValueFormat::SInt(8)), 10).unwrap();
    assert!(writer.push(0, &[Value::Int(1 << 40)]).is_err());
    let mut writer = Writer::new(config(ValueFormat::SInt(8)), 20).unwrap();
    assert!(writer.push(0, &[Value::Int(1)]).is_ok());
}

#[test]
fn bad_magic() {
    assert_eq!(read_file(b"LiTX"), Err(Error::BadMagic));
}

#[test]
fn message_roundtrip() {
    let (blocks, n) = test_blocks();
    let count =
        |blocks: &[lits_codec::Block]| blocks.iter().map(|b| b.samples.len()).sum::<usize>();

    // plain framing: single block without any framing overhead, multiple blocks separated by 0x00
    let single = write_message(&blocks[..1]);
    assert_eq!(single, blocks[0]);
    assert_eq!(read_message(&single).unwrap().len(), 1);
    let mut message = write_message(&blocks);
    let decoded = read_message(&message).unwrap();
    assert_eq!((decoded.len(), count(&decoded)), (blocks.len(), n));

    // optional 0x00 after the last block, but no empty block
    message.push(0x00);
    assert_eq!(read_message(&message).unwrap().len(), blocks.len());
    message.push(0x00);
    assert!(read_message(&message).is_err());
    assert!(read_message(&[]).is_err());

    // checked framing is accepted as well, but corrupted blocks are an error
    let mut file = write_file(&blocks);
    let decoded = read_message(&file).unwrap();
    assert_eq!((decoded.len(), count(&decoded)), (blocks.len(), n));
    file[400] ^= 0x10;
    assert!(read_message(&file).is_err());
}
