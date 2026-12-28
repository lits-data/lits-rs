// SPDX-License-Identifier: MIT OR Apache-2.0

//! Conversion between CSV files and LiTS files
//!
//! The CSV format is described in `benchmark/README.md` of the LiTS repository: the first
//! column contains integer timestamps (e.g. `time_s` or `time_ms` for absolute time,
//! `time_rel_s` or `time_rel_ms` for relative time, see [`csv`]), all other columns contain
//! decimal numbers (empty cells are missing values). Each value column is a separate time series, unless the file contains the
//! comment line `# vector`.

pub mod csv;

use std::collections::HashMap;

pub use csv::{parse_time_column, time_column_name, Channel, Dataset};
use lits_codec::{
    ext, read_file, read_message, write_file, Config, FileBlock, FileContents, Value, ValueFormat,
    Writer, MAGIC,
};

/// Value format used for encoding
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Scaled integers with the number of decimal places of the CSV values
    Auto,
    IntBase10(i8),
    IntBase2(i8),
    Float,
    Double,
}

/// LiTS file created from a CSV file
pub struct Output {
    /// Name of the time series (column name or name of the dataset for vectors)
    pub name: String,
    pub file: Vec<u8>,
}

/// Encodes the dataset into LiTS files: one file for vectors or datasets with a single value
/// column, otherwise one file per column (as a file contains a single time series).
pub fn encode(ds: &Dataset, format: Format, max_block_size: usize) -> Result<Vec<Output>, String> {
    if ds.vector || ds.channels.len() == 1 {
        let channels: Vec<usize> = (0..ds.channels.len()).collect();
        let name = if ds.vector {
            ds.name.clone()
        } else {
            ds.channels[0].name.clone()
        };
        let file = encode_series(ds, &channels, &name, format, max_block_size)?;
        Ok(vec![Output { name, file }])
    } else {
        ds.channels
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let file = encode_series(ds, &[i], &c.name, format, max_block_size)?;
                Ok(Output {
                    name: c.name.clone(),
                    file,
                })
            })
            .collect()
    }
}

fn encode_series(
    ds: &Dataset,
    channels: &[usize],
    name: &str,
    format: Format,
    max_block_size: usize,
) -> Result<Vec<u8>, String> {
    let decimals = channels
        .iter()
        .map(|&c| ds.channels[c].decimals)
        .max()
        .unwrap_or(0);
    let value_format = match format {
        Format::Auto => {
            if decimals > 32 {
                return Err(format!("{name}: too many decimal places"));
            }
            int_format(decimals)
        }
        Format::IntBase10(0) | Format::IntBase2(0) => ValueFormat::SInt(8),
        Format::IntBase10(exp) => ValueFormat::IntBase10(exp),
        Format::IntBase2(exp) => ValueFormat::IntBase2(exp),
        Format::Float => ValueFormat::Float,
        Format::Double => ValueFormat::Double,
    };
    let mut config = Config::new(ds.time_unit, ds.time_zone, value_format)
        .with_channels(channels.len())
        .with_metadata(ext::NAME, name);
    if channels.len() > 1 {
        let names: Vec<&str> = channels
            .iter()
            .map(|&c| ds.channels[c].name.as_str())
            .collect();
        config = config.with_metadata(ext::CHANNEL_NAMES, names.join(","));
    }
    let mut writer = Writer::new(config, max_block_size).map_err(|e| e.to_string())?;

    let value = |i: usize, ch: &Channel| -> Value {
        let Some(v) = ch.values[i] else {
            return Value::Missing;
        };
        match value_format {
            ValueFormat::IntBase10(exp) if exp <= 0 => {
                Value::Int(ch.scaled(i, (-exp) as u32).unwrap_or(0))
            }
            ValueFormat::SInt(_) => Value::Int(ch.scaled(i, 0).unwrap_or(0)),
            ValueFormat::IntBase10(_) | ValueFormat::IntBase2(_) => {
                Value::Int((v / value_format.scale()).round() as i64)
            }
            ValueFormat::Float => Value::Float(v as f32),
            _ => Value::Double(v),
        }
    };
    for (i, &time) in ds.times.iter().enumerate() {
        let values: Vec<Value> = channels
            .iter()
            .map(|&c| value(i, &ds.channels[c]))
            .collect();
        writer.push(time, &values).map_err(|e| e.to_string())?;
    }
    Ok(write_file(&writer.finish()))
}

/// Result of decoding LiTS files to CSV
pub struct Decoded {
    pub csv: String,
    /// Number of blocks without CRC (incomplete last block of a file)
    pub unverified_blocks: usize,
    /// Number of bytes skipped because of corrupted blocks
    pub skipped_bytes: usize,
}

/// Decodes one or more LiTS files into a single CSV text. Data without magic bytes is read as a
/// message in plain framing (blocks separated by `0x00`, e.g. the payload of a network message),
/// where any corrupted block is an error. The time series are joined by their
/// timestamps (missing values for timestamps which only exist in some of the series). The rows
/// are in the order of their first appearance in the files. If a timestamp occurs several
/// times in a file (e.g. because the clock went backwards), the n-th occurrences are joined.
///
/// A file whose series has the same column names and unit as an earlier file continues that
/// series in the same columns (e.g. consecutive messages with one block each), unless `separate`
/// is set. A series with a unit doesn't continue a series without unit and vice versa.
/// Series without a name are named by file and therefore never continued.
///
/// The column names consist of the name and unit of the series (e.g. `temp_Cel`). Names which
/// already exist get a suffix `_2`, `_3`, etc.
pub fn decode(files: &[Vec<u8>], separate: bool) -> Result<Decoded, String> {
    let mut columns: Vec<String> = Vec::new();
    // column names with unit, offset and timestamp occurrences of each series in the output
    type SeriesKey = (Vec<String>, Option<String>);
    let mut series: Vec<(SeriesKey, usize, HashMap<u64, usize>)> = Vec::new();
    let mut rows: Vec<(u64, Vec<String>)> = Vec::new();
    // row index for timestamp and its number of occurrences before
    let mut index: HashMap<(u64, usize), usize> = HashMap::new();
    let mut time_column = None;
    let mut vector = false;
    let mut decoded = Decoded {
        csv: String::new(),
        unverified_blocks: 0,
        skipped_bytes: 0,
    };

    for (n, file) in files.iter().enumerate() {
        let contents = read_input(file).map_err(|e| format!("file {}: {e}", n + 1))?;
        decoded.skipped_bytes += contents.skipped_bytes;
        let Some(first) = contents.blocks.first() else {
            continue;
        };
        let header = &first.block.header;
        let names = channel_names(header, n);
        vector |= names.len() > 1;
        let unit = header.metadata_str(ext::UNIT).map(str::to_string);
        let key = (names, unit);
        let existing = series.iter().position(|(k, ..)| !separate && *k == key);
        let s = existing.unwrap_or_else(|| {
            let offset = columns.len();
            for name in &key.0 {
                let unique = unique_name(&columns, column_name(name, key.1.as_deref()));
                columns.push(unique);
            }
            series.push((key, offset, HashMap::new()));
            series.len() - 1
        });
        let (_, offset, occurrences) = &mut series[s];
        let offset = *offset;

        for file_block in &contents.blocks {
            decoded.unverified_blocks += !file_block.verified as usize;
            let header = &file_block.block.header;
            let column = time_column_name(header.time_unit, header.time_zone)
                .ok_or_else(|| format!("file {}: time unit not supported in CSV", n + 1))?;
            if *time_column.get_or_insert_with(|| column.clone()) != column {
                return Err("files with different time units can't be joined".into());
            }
            for sample in &file_block.block.samples {
                let count = occurrences.entry(sample.time).or_default();
                let key = (sample.time, *count);
                *count += 1;
                let i = *index.entry(key).or_insert_with(|| {
                    rows.push((sample.time, Vec::new()));
                    rows.len() - 1
                });
                let row = &mut rows[i].1;
                let end = offset + sample.values.len();
                if row.len() < end {
                    row.resize(end, String::new());
                }
                for (cell, v) in row[offset..end].iter_mut().zip(&sample.values) {
                    *cell = format_value(v, header.value_format)?;
                }
            }
        }
    }

    let Some(time_column) = time_column else {
        return Err("no samples found".into());
    };
    if vector && series.len() == 1 {
        decoded.csv.push_str("# vector\n");
    }
    decoded.csv.push_str(&time_column);
    for c in &columns {
        decoded.csv.push(',');
        decoded.csv.push_str(c);
    }
    decoded.csv.push('\n');
    for (time, mut values) in rows {
        values.resize(columns.len(), String::new());
        decoded.csv.push_str(&time.to_string());
        for v in values {
            decoded.csv.push(',');
            decoded.csv.push_str(&v);
        }
        decoded.csv.push('\n');
    }
    Ok(decoded)
}

/// Reads a file, or a message in plain framing (e.g. the payload of a network message) if the
/// data doesn't start with the magic bytes
fn read_input(data: &[u8]) -> lits_codec::Result<FileContents> {
    if data.starts_with(MAGIC) {
        return read_file(data);
    }
    let blocks = read_message(data)?
        .into_iter()
        .map(|block| FileBlock {
            block,
            verified: true,
        })
        .collect();
    Ok(FileContents {
        blocks,
        skipped_bytes: 0,
    })
}

/// Column name with the unit as suffix (if available), e.g. `temp_Cel`
fn column_name(name: &str, unit: Option<&str>) -> String {
    match unit {
        // the unit can be an arbitrary string, but must not break the CSV header
        Some(unit) if !unit.is_empty() => {
            format!("{name}_{}", unit.replace([',', '\n', '\r'], "_"))
        }
        _ => name.to_string(),
    }
}

/// Name which doesn't exist in `columns` yet, by adding a suffix `_2`, `_3`, etc. if necessary
fn unique_name(columns: &[String], name: String) -> String {
    if !columns.contains(&name) {
        return name;
    }
    (2..)
        .map(|i| format!("{name}_{i}"))
        .find(|n| !columns.contains(n))
        .unwrap()
}

/// Column names of a time series from its metadata
fn channel_names(header: &lits_codec::Header, file_index: usize) -> Vec<String> {
    let name = header
        .metadata_str(ext::NAME)
        .map(str::to_string)
        .unwrap_or_else(|| format!("value{}", file_index + 1));
    if header.channels == 1 {
        return vec![name];
    }
    let names: Vec<String> = header
        .metadata_str(ext::CHANNEL_NAMES)
        .map(|s| s.split(',').map(str::to_string).collect())
        .unwrap_or_default();
    if names.len() == header.channels {
        names
    } else {
        (0..header.channels)
            .map(|i| format!("{name}_{i}"))
            .collect()
    }
}

fn format_value(value: &Value, format: ValueFormat) -> Result<String, String> {
    Ok(match (value, format) {
        (Value::Int(v), ValueFormat::IntBase10(exp)) => format_decimal(*v, exp),
        (Value::Int(v), ValueFormat::SInt(_)) => v.to_string(),
        (Value::Int(v), _) => (*v as f64 * format.scale()).to_string(),
        (Value::UInt(v), _) => v.to_string(),
        (Value::Bool(b), _) => (*b as u8).to_string(),
        (Value::Float(f), _) => f.to_string(),
        (Value::Double(f), _) => f.to_string(),
        (Value::Bits(v), _) => v.to_string(),
        (Value::Str(s), _) if s.contains([',', '\n', '\r']) => {
            return Err("strings with commas or line breaks are not supported in CSV".into())
        }
        (Value::Str(s), _) => s.clone(),
        (Value::Bytes(b), _) => b.iter().map(|x| format!("{x:02x}")).collect(),
        (Value::Missing, _) => String::new(),
    })
}

/// Formats `v * 10^exp` exactly
pub fn format_decimal(v: i64, exp: i8) -> String {
    let sign = if v < 0 { "-" } else { "" };
    let digits = v.unsigned_abs().to_string();
    if exp >= 0 {
        if v == 0 {
            return digits;
        }
        return format!("{sign}{digits}{}", "0".repeat(exp as usize));
    }
    let decimals = exp.unsigned_abs() as usize;
    let digits = format!("{digits:0>width$}", width = decimals + 1);
    let (int, frac) = digits.split_at(digits.len() - decimals);
    format!("{sign}{int}.{frac}")
}

/// Value format for decimal numbers with the given number of decimal places (scaled integer,
/// or i64 without decimal places)
pub fn int_format(decimals: u32) -> ValueFormat {
    if decimals == 0 {
        ValueFormat::SInt(8)
    } else {
        ValueFormat::IntBase10(-(decimals as i8))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(csv: &str, format: Format, expected_files: usize) -> String {
        let ds = Dataset::parse("test", csv, usize::MAX).unwrap();
        let outputs = encode(&ds, format, 256).unwrap();
        assert_eq!(outputs.len(), expected_files);
        let files: Vec<Vec<u8>> = outputs.into_iter().map(|o| o.file).collect();
        let decoded = decode(&files, false).unwrap();
        assert_eq!(decoded.unverified_blocks, 0);
        assert_eq!(decoded.skipped_bytes, 0);
        decoded.csv
    }

    fn files(csv: &str) -> Vec<Vec<u8>> {
        let ds = Dataset::parse("test", csv, usize::MAX).unwrap();
        let outputs = encode(&ds, Format::Auto, 256).unwrap();
        outputs.into_iter().map(|o| o.file).collect()
    }

    #[test]
    fn append() {
        // consecutive messages of two series, one block per file
        let m1 = files("time_s,temp,hum\n10,20.5,40\n20,20.6,41\n");
        let m2 = files("time_s,temp,hum\n30,20.7,42\n");
        let all = [m1[0].clone(), m1[1].clone(), m2[0].clone(), m2[1].clone()];
        let expected = "time_s,temp,hum\n10,20.5,40\n20,20.6,41\n30,20.7,42\n";
        assert_eq!(decode(&all, false).unwrap().csv, expected);
        // only a single series in a later file
        let all = [m1[0].clone(), m1[1].clone(), m2[0].clone()];
        let expected = "time_s,temp,hum\n10,20.5,40\n20,20.6,41\n30,20.7,\n";
        assert_eq!(decode(&all, false).unwrap().csv, expected);
        // separate series, each file gets its own columns with unique names
        let all = [m1[0].clone(), m2[0].clone(), m2[0].clone()];
        let expected = "time_s,temp,temp_2,temp_3\n10,20.5,,\n20,20.6,,\n30,,20.7,20.7\n";
        assert_eq!(decode(&all, true).unwrap().csv, expected);
        // a different series with the same name as a column of a vector
        let v = files("# vector\ntime_s,temp,hum\n10,1,2\n");
        let all = [v[0].clone(), m1[0].clone()];
        let expected = "time_s,temp,hum,temp_2\n10,1,2,20.5\n20,,,20.6\n";
        assert_eq!(decode(&all, false).unwrap().csv, expected);
        // a repeated timestamp in a later message is a new row
        let m3 = files("time_s,temp\n20,21\n");
        let all = [m1[0].clone(), m3[0].clone()];
        let expected = "time_s,temp\n10,20.5\n20,20.6\n20,21\n";
        assert_eq!(decode(&all, false).unwrap().csv, expected);
    }

    #[test]
    fn append_only_same_unit() {
        let file = |time: u64, value: i64, unit: Option<&str>| {
            let mut config = Config::new(
                lits_codec::TimeUnit::Seconds(0),
                lits_codec::TimeZone::Unknown,
                ValueFormat::IntBase10(-1),
            )
            .with_metadata(ext::NAME, "temp");
            if let Some(unit) = unit {
                config = config.with_metadata(ext::UNIT, unit);
            }
            let mut writer = Writer::new(config, 256).unwrap();
            writer.push(time, &[Value::Int(value)]).unwrap();
            write_file(&writer.finish())
        };
        let all = [
            file(10, 215, Some("Cel")),
            file(20, 2950, Some("K")),
            file(30, 216, Some("Cel")),
            file(40, 217, None),
            file(50, 2951, Some("K")),
        ];
        let expected = "time_s,temp_Cel,temp_K,temp\n\
                        10,21.5,,\n\
                        20,,295.0,\n\
                        30,21.6,,\n\
                        40,,,21.7\n\
                        50,,295.1,\n";
        assert_eq!(decode(&all, false).unwrap().csv, expected);
    }

    #[test]
    fn unit_suffix() {
        assert_eq!(column_name("temp", Some("Cel")), "temp_Cel");
        assert_eq!(column_name("temp", Some("")), "temp");
        assert_eq!(column_name("temp", None), "temp");
        assert_eq!(column_name("x", Some("a,b\nc")), "x_a_b_c");

        // the unit applies to all channels of a vector
        let config = Config::new(
            lits_codec::TimeUnit::Seconds(0),
            lits_codec::TimeZone::Unknown,
            ValueFormat::SInt(8),
        )
        .with_channels(2)
        .with_metadata(ext::CHANNEL_NAMES, "x,y")
        .with_metadata(ext::UNIT, "m/s2");
        let mut writer = Writer::new(config, 256).unwrap();
        writer.push(10, &[Value::Int(1), Value::Int(2)]).unwrap();
        let file = write_file(&writer.finish());
        // same name and unit, but separate columns
        let decoded = decode(&[file.clone(), file.clone()], true).unwrap();
        assert_eq!(
            decoded.csv,
            "time_s,x_m/s2,y_m/s2,x_m/s2_2,y_m/s2_2\n10,1,2,1,2\n"
        );
        let csv = decode(&[file], false).unwrap().csv;
        assert_eq!(csv, "# vector\ntime_s,x_m/s2,y_m/s2\n10,1,2\n");
    }

    #[test]
    fn append_vector() {
        let m1 = files("# vector\ntime_ms,x,y\n0,1,2\n");
        let m2 = files("# vector\ntime_ms,x,y\n10,3,4\n");
        let expected = "# vector\ntime_ms,x,y\n0,1,2\n10,3,4\n";
        assert_eq!(
            decode(&[m1[0].clone(), m2[0].clone()], false).unwrap().csv,
            expected
        );
    }

    #[test]
    fn separate_series() {
        let csv = "time_s,temperature,humidity\n\
                   1700000000,23.1,45\n\
                   1700000060,23.2,\n\
                   1700000120,-0.5,46\n";
        assert_eq!(roundtrip(csv, Format::Auto, 2), csv);
    }

    #[test]
    fn vector() {
        let csv = "# vector\ntime_ms,x,y,z\n\
                   1700000000000,1,-8,991\n\
                   1700000000010,,-7,990\n";
        assert_eq!(roundtrip(csv, Format::Auto, 1), csv);
    }

    #[test]
    fn decimals_are_normalized() {
        let csv = "time_rel_s,value\n0,1.5\n1,2.25\n2,3\n";
        let expected = "time_rel_s,value\n0,1.50\n1,2.25\n2,3.00\n";
        assert_eq!(roundtrip(csv, Format::Auto, 1), expected);
    }

    #[test]
    fn time_units() {
        // e.g. uptime of a microcontroller without real-time clock
        let csv = "time_rel_ms,value\n0,1\n1000,2\n2000,3\n";
        assert_eq!(roundtrip(csv, Format::Auto, 1), csv);
        let csv = "time_min,value\n28333333,1\n28333334,2\n";
        assert_eq!(roundtrip(csv, Format::Auto, 1), csv);
        let csv = "time_rel_d,value\n0,1\n1,2\n";
        assert_eq!(roundtrip(csv, Format::Auto, 1), csv);
    }

    #[test]
    fn plain_message() {
        let csv = "time_s,value\n10,1.5\n20,-0.25\n30,\n";
        let ds = Dataset::parse("test", csv, usize::MAX).unwrap();
        let file = encode(&ds, Format::Auto, 256).unwrap().remove(0).file;
        assert_eq!(read_file(&file).unwrap().blocks.len(), 1);
        // strip magic bytes, end of block marker and CRC
        let message = &file[MAGIC.len()..file.len() - 5];
        let decoded = decode(&[message.to_vec()], false).unwrap();
        assert_eq!(decoded.csv, "time_s,value\n10,1.50\n20,-0.25\n30,\n");
        assert_eq!(decoded.unverified_blocks, 0);
        // two blocks separated by 0x00
        let two = lits_codec::write_message(&[message, message]);
        let decoded = decode(&[two], false).unwrap();
        assert_eq!(decoded.csv.lines().count(), 7);
        // two messages of the same series continue it in the same column
        let decoded = decode(&[message.to_vec(), message.to_vec()], false).unwrap();
        assert_eq!(decoded.csv.lines().next(), Some("time_s,value"));
        assert_eq!(decoded.csv.lines().count(), 7);
    }

    #[test]
    fn floats() {
        let csv = "time_s,value\n10,1.5\n20,-0.25\n30,\n";
        assert_eq!(roundtrip(csv, Format::Float, 1), csv);
        assert_eq!(roundtrip(csv, Format::Double, 1), csv);
    }

    #[test]
    fn clock_going_backwards() {
        // e.g. local time at the end of daylight saving time
        let csv = "time_s,a,b\n100,1,2\n200,3,4\n150,5,6\n200,7,8\n";
        assert_eq!(roundtrip(csv, Format::Auto, 2), csv);
    }

    #[test]
    fn decimal_formatting() {
        assert_eq!(format_decimal(231, -1), "23.1");
        assert_eq!(format_decimal(-5, -2), "-0.05");
        assert_eq!(format_decimal(7, 2), "700");
        assert_eq!(format_decimal(0, 3), "0");
    }
}
