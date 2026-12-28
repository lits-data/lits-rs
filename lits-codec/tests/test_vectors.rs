// SPDX-License-Identifier: MIT OR Apache-2.0

//! Test vectors for other implementations
//!
//! Each test vector contains the configuration of a time series, the input samples and the
//! blocks and file created by the `Writer`. Other encoders with the same block splitting and
//! packing decisions must create identical bytes. The test checks that the files in the
//! `test-vectors` directory of the repository match the current encoder. They are regenerated
//! with `LITS_UPDATE_TEST_VECTORS=1 cargo test`.
//!
//! The subdirectory `no-packing` contains the output for the same samples without bit-packed
//! groups, for all test vectors where it is different.
//!
//! The format is line-based text:
//!
//! ```text
//! # comment
//! time_unit <code>
//! time_zone 0x<code>
//! value_format 0x<code>
//! channels <n>
//! max_block_size <bytes>
//! repeat_metadata <0|1>
//! metadata <type (hex)> <value (hex)>
//! sample <time> <value> ...
//! block <hex>
//! message <hex>
//! file <hex>
//! ```
//!
//! Values are decimal integers (integers, booleans as 0/1), hexadecimal bit patterns with
//! `0x` prefix (floats, doubles) or `-` for missing values.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use lits_codec::{
    decode_block, ext, read_message, write_file, write_message, Config, Error, Result, Sample,
    TimeUnit, TimeZone, Value, ValueFormat, Writer,
};

struct TestVector {
    name: &'static str,
    description: &'static str,
    config: Config,
    max_block_size: usize,
    repeat_metadata: bool,
    samples: Vec<(u64, Vec<Value>)>,
}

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

const START: u64 = 1_700_000_000;

fn test_vectors() -> Vec<TestVector> {
    let mut rng = Lcg(2026);
    let mut vectors = Vec::new();

    // slowly changing value with rare steps
    let mut v = 215;
    vectors.push(TestVector {
        name: "int-steps",
        description: "integers with rare steps at constant interval",
        config: Config::new(
            TimeUnit::Seconds(0),
            TimeZone::Offset(4),
            ValueFormat::IntBase10(-1),
        ),
        max_block_size: 1024,
        repeat_metadata: false,
        samples: (0..300)
            .map(|i| {
                if rng.range(40) == 0 {
                    v += rng.range(11) - 5;
                }
                (START + 60 * i, vec![Value::Int(v)])
            })
            .collect(),
    });

    // noisy signal, mostly stored in packed groups
    let mut v = 1000;
    vectors.push(TestVector {
        name: "int-noise",
        description: "noisy integers (packed groups) with millisecond timestamps",
        config: Config::new(
            TimeUnit::Seconds(3),
            TimeZone::Unknown,
            ValueFormat::SInt(8),
        ),
        max_block_size: 1024,
        repeat_metadata: false,
        samples: (0..500)
            .map(|i| {
                v += rng.range(41) - 20;
                (START * 1000 + 10 * i, vec![Value::Int(v)])
            })
            .collect(),
    });

    // irregular timestamps and missing values, incl. the same value after missing values
    let mut t = 0;
    let mut v = 0;
    vectors.push(TestVector {
        name: "int-missing-irregular",
        description: "integers with irregular timestamps, missing values and relative time",
        config: Config::new(
            TimeUnit::Seconds(0),
            TimeZone::Relative,
            ValueFormat::IntBase2(-4),
        ),
        max_block_size: 1024,
        repeat_metadata: false,
        samples: (0..400)
            .map(|_| {
                t += if rng.range(5) == 0 {
                    1 + rng.range(30) as u64
                } else {
                    10
                };
                let value = match rng.range(10) {
                    0..=1 => Value::Missing,
                    2..=5 => Value::Int(v),
                    _ => {
                        v += rng.range(7) - 3;
                        Value::Int(v)
                    }
                };
                (t, vec![value])
            })
            .collect(),
    });

    // extreme values, duplicate timestamps, clock going backwards and huge time jumps
    let mut samples = Vec::new();
    let extremes = [
        0,
        i64::MAX,
        i64::MIN,
        -1,
        1,
        i64::MIN,
        i64::MAX,
        0,
        1 << 62,
        -(1 << 62),
    ];
    for (i, x) in extremes.iter().enumerate() {
        samples.push((100 + i as u64, vec![Value::Int(*x)]));
    }
    for i in 0..20 {
        samples.push((200 + i, vec![Value::Int(rng.range(1 << 40) - (1 << 39))]));
    }
    samples.push((219, vec![Value::Int(5)])); // duplicate timestamp: discarded
    samples.push((150, vec![Value::Int(6)])); // clock went backwards: new block
    samples.push((151, vec![Value::Int(6)]));
    samples.push((150 + (1 << 63), vec![Value::Int(7)])); // too far after StartTime: new block
    samples.push((u64::MAX, vec![Value::Missing]));
    vectors.push(TestVector {
        name: "int-extreme",
        description: "extreme integers, duplicate timestamps, time going backwards and time jumps",
        config: Config::new(
            TimeUnit::Seconds(9),
            TimeZone::Unknown,
            ValueFormat::SInt(8),
        ),
        max_block_size: 1024,
        repeat_metadata: false,
        samples,
    });

    let mut state = false;
    vectors.push(TestVector {
        name: "bool",
        description: "booleans with missing values",
        config: Config::new(TimeUnit::Minute, TimeZone::Offset(-20), ValueFormat::Bool),
        max_block_size: 1024,
        repeat_metadata: false,
        samples: (0..300)
            .map(|i| {
                let value = match rng.range(20) {
                    0 => Value::Missing,
                    1..=3 => {
                        state = !state;
                        Value::Bool(state)
                    }
                    _ => Value::Bool(state),
                };
                (START / 60 + i, vec![value])
            })
            .collect(),
    });

    let mut v = 20.0f32;
    vectors.push(TestVector {
        name: "float",
        description: "floats with missing values and a non-canonical NaN",
        config: Config::new(
            TimeUnit::Seconds(0),
            TimeZone::Offset(23),
            ValueFormat::Float,
        ),
        max_block_size: 1024,
        repeat_metadata: false,
        samples: (0..300)
            .map(|i| {
                let value = match rng.range(20) {
                    0 => Value::Missing,
                    1 => Value::Float(f32::from_bits(0x7FC0_0001)),
                    2..=9 => Value::Float(v),
                    _ => {
                        v += (rng.range(11) - 5) as f32 / 10.0;
                        Value::Float(v)
                    }
                };
                (START + 10 * i, vec![value])
            })
            .collect(),
    });

    vectors.push(TestVector {
        name: "double",
        description: "doubles with missing values",
        config: Config::new(
            TimeUnit::Seconds(6),
            TimeZone::Relative,
            ValueFormat::Double,
        ),
        max_block_size: 1024,
        repeat_metadata: false,
        samples: (0..300)
            .map(|i| {
                let value = match rng.range(20) {
                    0 => Value::Missing,
                    1..=4 => Value::Double(1.5),
                    _ => {
                        // only basic arithmetic, as the last digit of functions like sin()
                        // depends on the platform
                        let x = i as f64 / 10.0;
                        Value::Double(x * (30.0 - x) / 7.0)
                    }
                };
                (1000 * i, vec![value])
            })
            .collect(),
    });

    let mut t = START * 1000;
    vectors.push(TestVector {
        name: "vector",
        description: "vector with 3 channels, metadata, missing values and multiple blocks",
        config: Config::new(
            TimeUnit::Seconds(3),
            TimeZone::Offset(4),
            ValueFormat::IntBase10(-3),
        )
        .with_channels(3)
        .with_metadata(ext::NAME, "Acceleration")
        .with_metadata(ext::UNIT, "m/s2")
        .with_metadata(ext::CHANNEL_NAMES, "x,y,z"),
        max_block_size: 256,
        repeat_metadata: false,
        samples: (0..400)
            .map(|_| {
                t += if rng.range(10) == 0 { 7 } else { 10 };
                let values = (0..3)
                    .map(|ch| match rng.range(20) {
                        0 => Value::Missing,
                        1..=9 => Value::Int(ch * 1000),
                        _ => Value::Int(ch * 1000 + rng.range(17) - 8),
                    })
                    .collect();
                (t, values)
            })
            .collect(),
    });

    let mut v = 0;
    vectors.push(TestVector {
        name: "small-blocks",
        description: "small blocks with metadata repeated in every block",
        config: Config::new(
            TimeUnit::Seconds(0),
            TimeZone::Unknown,
            ValueFormat::IntBase10(-1),
        )
        .with_metadata(ext::NAME, "Temperature"),
        max_block_size: 64,
        repeat_metadata: true,
        samples: (0..300)
            .map(|i| {
                v += rng.range(5) - 2;
                (START + 15 * i, vec![Value::Int(v)])
            })
            .collect(),
    });

    let mut energy = 0;
    vectors.push(TestVector {
        name: "month",
        description: "monthly aggregates (calendar unit)",
        config: Config::new(TimeUnit::Month, TimeZone::Offset(4), ValueFormat::SInt(8)),
        max_block_size: 1024,
        repeat_metadata: false,
        samples: (0..120)
            .map(|i| {
                energy += 200 + rng.range(300);
                (600 + i, vec![Value::Int(energy)])
            })
            .collect(),
    });

    // separate generator, so that the previous vectors are not affected
    let mut rng = Lcg(16);
    let mut flags = 0u64;
    vectors.push(TestVector {
        name: "bits",
        description: "16-bit error flags with single and multiple bit changes and missing values",
        config: Config::new(
            TimeUnit::Seconds(0),
            TimeZone::Unknown,
            ValueFormat::Bits(2),
        ),
        max_block_size: 1024,
        repeat_metadata: false,
        samples: (0..300)
            .map(|i| {
                let value = match rng.range(20) {
                    0 => Value::Missing,
                    1..=2 => {
                        flags ^= 1 << rng.range(16);
                        Value::Bits(flags)
                    }
                    3 => {
                        flags = rng.next() & 0xFFFF;
                        Value::Bits(flags)
                    }
                    _ => Value::Bits(flags),
                };
                (START + 60 * i, vec![value])
            })
            .collect(),
    });

    let mut rng = Lcg(32);
    let mut counter = 0xFF00u64;
    vectors.push(TestVector {
        name: "uint",
        description: "16-bit counter wrapping around at its maximum, with missing values",
        config: Config::new(
            TimeUnit::Seconds(0),
            TimeZone::Unknown,
            ValueFormat::UInt(2),
        ),
        max_block_size: 1024,
        repeat_metadata: false,
        samples: (0..300)
            .map(|i| {
                counter = (counter + rng.range(20) as u64) & 0xFFFF;
                let value = if rng.range(20) == 0 {
                    Value::Missing
                } else {
                    Value::UInt(counter)
                };
                (START + 10 * i, vec![value])
            })
            .collect(),
    });

    let mut rng = Lcg(8);
    let mut v = 100i64;
    vectors.push(TestVector {
        name: "sint",
        description:
            "8-bit signed values wrapping between minimum and maximum, with missing values",
        config: Config::new(
            TimeUnit::Seconds(0),
            TimeZone::Unknown,
            ValueFormat::SInt(1),
        ),
        max_block_size: 1024,
        repeat_metadata: false,
        samples: (0..300)
            .map(|i| {
                v = ((v + rng.range(21) - 5 + 128) & 0xFF) - 128;
                let value = if rng.range(20) == 0 {
                    Value::Missing
                } else {
                    Value::Int(v)
                };
                (START + 10 * i, vec![value])
            })
            .collect(),
    });

    let mut rng = Lcg(10);
    let versions = ["v1.0.0", "v1.0.1", "v1.1.0-rc1", "äöü"];
    let mut version = 0;
    vectors.push(TestVector {
        name: "string",
        description: "firmware versions as UTF-8 strings with references and missing values",
        config: Config::new(TimeUnit::Hour, TimeZone::Unknown, ValueFormat::Utf8String),
        max_block_size: 1024,
        repeat_metadata: false,
        samples: (0..200)
            .map(|i| {
                let value = match rng.range(20) {
                    0 => Value::Missing,
                    1..=2 => {
                        version = rng.range(versions.len() as u64) as usize;
                        Value::Str(versions[version].into())
                    }
                    _ => Value::Str(versions[version].into()),
                };
                (START / 3600 + i, vec![value])
            })
            .collect(),
    });

    let mut rng = Lcg(11);
    let payloads: [&[u8]; 4] = [
        &[0x00],
        &[0x01, 0x00, 0xFF],
        &[0xC3, 0x28],
        &[0xDE, 0xAD, 0xBE, 0xEF],
    ];
    let mut payload = 0;
    vectors.push(TestVector {
        name: "binary",
        description: "binary data incl. zero bytes and invalid UTF-8, with missing values",
        config: Config::new(TimeUnit::Seconds(0), TimeZone::Unknown, ValueFormat::Binary),
        max_block_size: 1024,
        repeat_metadata: false,
        samples: (0..200)
            .map(|i| {
                let value = match rng.range(20) {
                    0 => Value::Missing,
                    1..=4 => {
                        payload = rng.range(payloads.len() as u64) as usize;
                        Value::Bytes(payloads[payload].to_vec())
                    }
                    _ => Value::Bytes(payloads[payload].to_vec()),
                };
                (START + 60 * i, vec![value])
            })
            .collect(),
    });

    vectors
}

/// Encodes the test vector and returns it in the text format described above
fn encode(tv: &TestVector, packing: bool) -> Result<Vec<Vec<u8>>> {
    let mut writer = Writer::new(tv.config.clone(), tv.max_block_size)?
        .repeat_metadata(tv.repeat_metadata)
        .packing(packing);
    for (time, values) in &tv.samples {
        writer.push(*time, values)?;
    }
    Ok(writer.finish())
}

fn decode(blocks: &[Vec<u8>]) -> Result<Vec<Sample>> {
    let mut samples = Vec::new();
    for block in blocks {
        samples.extend(decode_block(block)?.samples);
    }
    Ok(samples)
}

fn render(tv: &TestVector, packing: bool) -> Result<String> {
    let blocks = encode(tv, packing)?;

    // check that the blocks can be decoded again
    let decoded = decode(&blocks)?.len();
    if decoded == 0 {
        return Err(Error::InvalidConfig("test vector without samples"));
    }
    let message = write_message(&blocks);
    let from_message: usize = read_message(&message)?
        .iter()
        .map(|b| b.samples.len())
        .sum();
    assert_eq!(from_message, decoded);

    let c = &tv.config;
    let mut s = String::new();
    let variant = if packing {
        ""
    } else {
        " (without packed groups)"
    };
    let _ = writeln!(s, "# LiTS test vector: {}{variant}", tv.description);
    let _ = writeln!(s, "# generated by the tests of lits-codec, do not edit");
    let _ = writeln!(s, "time_unit {}", c.time_unit.code());
    let _ = writeln!(s, "time_zone 0x{:02x}", c.time_zone.code());
    let _ = writeln!(s, "value_format 0x{:02x}", c.value_format.code());
    let _ = writeln!(s, "channels {}", c.channels);
    let _ = writeln!(s, "max_block_size {}", tv.max_block_size);
    let _ = writeln!(s, "repeat_metadata {}", tv.repeat_metadata as u8);
    for m in &c.metadata {
        let _ = writeln!(s, "metadata {:02x} {}", m.kind, hex(&m.value));
    }
    for (time, values) in &tv.samples {
        let values: Vec<String> = values.iter().map(format_value).collect();
        let _ = writeln!(s, "sample {time} {}", values.join(" "));
    }
    for block in &blocks {
        let _ = writeln!(s, "block {}", hex(block));
    }
    let _ = writeln!(s, "message {}", hex(&message));
    let _ = writeln!(s, "file {}", hex(&write_file(&blocks)));
    Ok(s)
}

fn format_value(value: &Value) -> String {
    match value {
        Value::Int(v) => v.to_string(),
        Value::UInt(v) => v.to_string(),
        Value::Bool(b) => (*b as u8).to_string(),
        Value::Float(f) => format!("0x{:08x}", f.to_bits()),
        Value::Double(f) => format!("0x{:016x}", f.to_bits()),
        Value::Bits(v) => format!("0x{v:x}"),
        Value::Str(s) => hex(s.as_bytes()),
        Value::Bytes(b) => hex(b),
        Value::Missing => "-".into(),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn test_vectors_are_up_to_date() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../test-vectors");
    let update = std::env::var_os("LITS_UPDATE_TEST_VECTORS").is_some();
    let check = |path: &Path, text: String| {
        if update {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, &text).unwrap();
            return;
        }
        let expected = fs::read_to_string(path).unwrap_or_default();
        assert!(
            text == expected,
            "{} is outdated, regenerate the test vectors with `LITS_UPDATE_TEST_VECTORS=1 cargo test`",
            path.display()
        );
    };
    for tv in test_vectors() {
        let file = format!("{}.txt", tv.name);
        check(&dir.join(&file), render(&tv, true).unwrap());
        if encode(&tv, true).unwrap() != encode(&tv, false).unwrap() {
            check(
                &dir.join("no-packing").join(&file),
                render(&tv, false).unwrap(),
            );
        }
    }
}

#[test]
fn same_samples_without_packing() {
    for tv in test_vectors() {
        let packed = decode(&encode(&tv, true).unwrap()).unwrap();
        let unpacked = decode(&encode(&tv, false).unwrap()).unwrap();
        // NaN (missing floats) is not equal to itself, so compare the debug output
        assert_eq!(
            format!("{packed:?}"),
            format!("{unpacked:?}"),
            "{}",
            tv.name
        );
    }
}
