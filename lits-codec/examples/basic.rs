// SPDX-License-Identifier: MIT OR Apache-2.0

//! Encodes a few samples into blocks, decodes a block and reads them from a file
//!
//!     cargo run --example basic

use lits_codec::{
    decode_block, ext, read_file, write_file, Config, TimeUnit, TimeZone, Value, ValueFormat,
    Writer,
};

fn main() -> Result<(), lits_codec::Error> {
    // temperature in 0.1 °C, timestamps in seconds since the Unix epoch, local time UTC+01:00
    let config = Config::new(
        TimeUnit::Seconds(0),
        TimeZone::Offset(4),
        ValueFormat::IntBase10(-1),
    )
    .with_metadata(ext::NAME, "Temperature")
    .with_metadata(ext::UNIT, "Cel");

    // blocks of at most 1024 bytes
    let mut writer = Writer::new(config, 1024)?;
    writer.push(1_700_000_000, &[Value::Int(231)])?; // 23.1 °C
    writer.push(1_700_000_060, &[Value::Int(232)])?;
    writer.push(1_700_000_120, &[Value::Missing])?;
    let blocks = writer.finish();

    // each block can be sent as a network message ...
    let block = decode_block(&blocks[0])?;
    assert_eq!(block.samples.len(), 3);

    // ... or stored in a file
    let file = write_file(&blocks);
    for file_block in read_file(&file)?.blocks {
        for sample in file_block.block.samples {
            println!("{}: {:?}", sample.time, sample.values);
        }
    }
    Ok(())
}
