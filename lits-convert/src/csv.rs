// SPDX-License-Identifier: MIT OR Apache-2.0

//! Reading of CSV files in the common format
//!
//! The first line contains the column names. The first column contains the timestamps as
//! integers with the unit given by the column name: `time_<unit>` for absolute time (since the
//! Unix epoch) or `time_rel_<unit>` for relative time (since the beginning of the measurement),
//! where the unit is `s`, `ms`, `us`, `ns`, `min`, `h`, `d`, `week`, `month` or `year` (calendar
//! units as index of the period, as in the LiTS specification). All other columns contain decimal
//! numbers, where empty cells or `NaN` are missing values. Lines starting with `#` are comments.
//!
//! For the conversion to scaled integers, the values are rounded to 15 significant digits (the
//! precision of a double), which removes artifacts of binary floating point in the CSV text
//! (e.g. `74.93588199999998` is read as `74.935882`).
//!
//! By default, each value column is a separate time series. If the file contains the comment
//! line `# vector`, all value columns are stored as one vector (only for similar data, e.g. the
//! axes of an accelerometer). The comment line `# irregular` marks time series without a fixed
//! sampling interval.

use std::fs;
use std::path::Path;

use lits_codec::{TimeUnit, TimeZone};

pub struct Channel {
    pub name: String,
    /// Maximum number of decimal places of the values (rounded to 15 significant digits)
    pub decimals: u32,
    pub values: Vec<Option<f64>>,
    /// Values as plain decimal numbers rounded to 15 significant digits, used for exact
    /// conversion to scaled integers
    text: Vec<Option<String>>,
}

pub struct Dataset {
    pub name: String,
    pub time_unit: TimeUnit,
    pub time_zone: TimeZone,
    pub times: Vec<u64>,
    pub channels: Vec<Channel>,
    /// CSV text (after limiting the number of rows and removing duplicates)
    pub csv: Vec<u8>,
    /// Number of rows dropped because of duplicate timestamps
    pub duplicates: usize,
    /// All channels are stored as one vector
    pub vector: bool,
    /// The time series has no fixed sampling interval
    pub irregular: bool,
}

impl Dataset {
    /// Loads a CSV file, using the file name (without extension) as name of the dataset
    pub fn load(path: &Path, max_rows: usize) -> Result<Dataset, String> {
        let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        Dataset::parse(&name, &text, max_rows).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Parses CSV text with at most `max_rows` rows
    pub fn parse(name: &str, text: &str, max_rows: usize) -> Result<Dataset, String> {
        let mut lines = text
            .lines()
            .map(|l| l.trim_start_matches('\u{feff}'))
            .filter(|l| !l.is_empty() && !l.starts_with('#'));
        let header = lines.next().ok_or("empty file")?;
        let names: Vec<&str> = header.split(',').map(str::trim).collect();
        let (time_unit, time_zone) = parse_time_column(names[0])
            .ok_or_else(|| format!("unknown time column '{}'", names[0]))?;
        if names.len() < 2 {
            return Err("no value columns".into());
        }

        let mut ds = Dataset {
            name: name.to_string(),
            time_unit,
            time_zone,
            times: Vec::new(),
            channels: names[1..]
                .iter()
                .map(|n| Channel {
                    name: n.to_string(),
                    decimals: 0,
                    values: Vec::new(),
                    text: Vec::new(),
                })
                .collect(),
            csv: Vec::new(),
            duplicates: 0,
            vector: text.lines().any(|l| l.trim() == "# vector"),
            irregular: text.lines().any(|l| l.trim() == "# irregular"),
        };
        ds.csv.extend_from_slice(header.as_bytes());
        ds.csv.push(b'\n');

        for (n, line) in lines.enumerate() {
            if ds.times.len() >= max_rows {
                break;
            }
            let cells: Vec<&str> = line.split(',').map(str::trim).collect();
            if cells.len() != names.len() {
                return Err(format!("line {}: expected {} columns", n + 2, names.len()));
            }
            let time: u64 = cells[0]
                .parse()
                .map_err(|_| format!("line {}: invalid timestamp", n + 2))?;
            if ds.times.last() == Some(&time) {
                // same rule as the encoder: keep the first value
                ds.duplicates += 1;
                continue;
            }
            ds.times.push(time);
            ds.csv.extend_from_slice(line.as_bytes());
            ds.csv.push(b'\n');
            for (ch, cell) in ds.channels.iter_mut().zip(&cells[1..]) {
                let value = cell.parse::<f64>().ok().filter(|v| v.is_finite());
                let text = value.map(round_decimal);
                if let Some(text) = &text {
                    ch.decimals = ch.decimals.max(decimals(text));
                }
                ch.values.push(value);
                ch.text.push(text);
            }
        }
        Ok(ds)
    }

    pub fn len(&self) -> usize {
        self.times.len()
    }

    pub fn is_empty(&self) -> bool {
        self.times.is_empty()
    }

    /// Maximum number of decimal places over all channels
    pub fn decimals(&self) -> u32 {
        self.channels.iter().map(|c| c.decimals).max().unwrap_or(0)
    }

    /// Copy of the dataset with all values converted to float (f32), e.g. as stored by a
    /// microcontroller. The values for the conversion to scaled integers are the shortest
    /// decimal numbers which are converted to the same float.
    pub fn to_f32(&self) -> Dataset {
        let channels = self
            .channels
            .iter()
            .map(|ch| {
                let values: Vec<Option<f64>> = ch
                    .values
                    .iter()
                    .map(|v| v.map(|v| v as f32 as f64))
                    .collect();
                // Display of f32 is the shortest representation without exponent
                let text: Vec<Option<String>> = values
                    .iter()
                    .map(|v| {
                        v.map(|v| format!("{}", v as f32))
                            .map(|t| match t.as_str() {
                                "-0" => "0".into(),
                                _ => t,
                            })
                    })
                    .collect();
                let decimals = text
                    .iter()
                    .flatten()
                    .map(|t| decimals(t))
                    .max()
                    .unwrap_or(0);
                Channel {
                    name: ch.name.clone(),
                    decimals,
                    values,
                    text,
                }
            })
            .collect();
        Dataset {
            name: self.name.clone(),
            time_unit: self.time_unit,
            time_zone: self.time_zone,
            times: self.times.clone(),
            channels,
            csv: self.csv.clone(),
            duplicates: self.duplicates,
            vector: self.vector,
            irregular: self.irregular,
        }
    }

    /// Reduces timestamps with a resolution finer than 1 ms to milliseconds (e.g. as stored by
    /// a microcontroller with a 32-bit millisecond timestamp). Rows which get the same
    /// timestamp as the previous row are dropped.
    pub fn with_ms_timestamps(mut self) -> Dataset {
        let TimeUnit::Seconds(n @ 4..) = self.time_unit else {
            return self;
        };
        let divisor = 10u64.pow(u32::from(n) - 3);
        let mut keep = Vec::with_capacity(self.len());
        let mut times = Vec::with_capacity(self.len());
        for (i, t) in self.times.iter().enumerate() {
            let t = t / divisor;
            if times.last() != Some(&t) {
                times.push(t);
                keep.push(i);
            }
        }
        self.duplicates += self.len() - times.len();
        self.times = times;
        self.time_unit = TimeUnit::Seconds(3);
        for ch in &mut self.channels {
            ch.values = keep.iter().map(|&i| ch.values[i]).collect();
            ch.text = keep.iter().map(|&i| ch.text[i].clone()).collect();
        }
        self
    }

    /// Sampling interval of a periodic time series: the most frequent difference between
    /// subsequent timestamps
    pub fn interval(&self) -> u64 {
        let mut counts = std::collections::HashMap::new();
        for w in self.times.windows(2) {
            *counts.entry(w[1] - w[0]).or_insert(0usize) += 1;
        }
        counts
            .into_iter()
            .max_by_key(|&(interval, count)| (count, std::cmp::Reverse(interval)))
            .map_or(1, |(interval, _)| interval)
    }
}

impl Channel {
    /// Value `i` as integer scaled with 10^decimals
    pub fn scaled(&self, i: usize, decimals: u32) -> Option<i64> {
        self.text[i].as_deref().map(|s| {
            parse_scaled(s, decimals).unwrap_or_else(|| {
                (self.values[i].unwrap() * 10f64.powi(decimals as i32)).round() as i64
            })
        })
    }
}

/// Shortest plain decimal number (without exponent and trailing zeros) which is equal to `v`
/// rounded to 15 significant digits. Every decimal number with up to 15 significant digits is
/// restored exactly from its nearest double, while more digits are mostly artifacts of binary
/// floating point (e.g. `0.1 + 0.2 = 0.30000000000000004`).
fn round_decimal(v: f64) -> String {
    // 15 significant digits, e.g. "7.49358820000000e1"
    let s = format!("{v:.14e}");
    let (mantissa, exp) = s.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let (sign, mantissa) = match mantissa.strip_prefix('-') {
        Some(m) => ("-", m),
        None => ("", mantissa),
    };
    let digits = mantissa.replace('.', "");
    let digits = digits.trim_end_matches('0');
    if digits.is_empty() {
        return "0".into();
    }
    // number of digits before the decimal point
    let point = exp + 1;
    if point <= 0 {
        format!(
            "{sign}0.{}{digits}",
            "0".repeat(point.unsigned_abs() as usize)
        )
    } else if point as usize >= digits.len() {
        format!(
            "{sign}{digits}{}",
            "0".repeat(point as usize - digits.len())
        )
    } else {
        let (int, frac) = digits.split_at(point as usize);
        format!("{sign}{int}.{frac}")
    }
}

/// Number of decimal places of a number in plain decimal notation
fn decimals(s: &str) -> u32 {
    s.split_once('.').map_or(0, |(_, frac)| frac.len() as u32)
}

/// Exact conversion of a decimal number to an integer scaled with 10^decimals
fn parse_scaled(s: &str, decimals: u32) -> Option<i64> {
    let (neg, s) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    if frac.len() > decimals as usize
        || !int.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let digits = format!("{int}{frac:0<width$}", width = decimals as usize);
    let v: i64 = digits.parse().ok()?;
    Some(if neg { -v } else { v })
}

/// Time units supported in CSV with the suffix of the time column name
const TIME_UNITS: [(TimeUnit, &str); 10] = [
    (TimeUnit::Seconds(0), "s"),
    (TimeUnit::Seconds(3), "ms"),
    (TimeUnit::Seconds(6), "us"),
    (TimeUnit::Seconds(9), "ns"),
    (TimeUnit::Minute, "min"),
    (TimeUnit::Hour, "h"),
    (TimeUnit::Day, "d"),
    (TimeUnit::Week, "week"),
    (TimeUnit::Month, "month"),
    (TimeUnit::Year, "year"),
];

/// Name of the time column for the time unit, e.g. `time_ms` for absolute time or `time_rel_ms`
/// for relative time. The time zone of absolute time is not stored in CSV.
pub fn time_column_name(unit: TimeUnit, zone: TimeZone) -> Option<String> {
    let (_, suffix) = TIME_UNITS.iter().find(|(u, _)| *u == unit)?;
    let rel = if zone.is_absolute() { "" } else { "rel_" };
    Some(format!("time_{rel}{suffix}"))
}

/// Time unit and time zone (unknown offset for absolute time) of a time column name
pub fn parse_time_column(name: &str) -> Option<(TimeUnit, TimeZone)> {
    let name = name.strip_prefix("time_")?;
    let (zone, suffix) = match name.strip_prefix("rel_") {
        Some(suffix) => (TimeZone::Relative, suffix),
        None => (TimeZone::Unknown, name),
    };
    let (unit, _) = TIME_UNITS.iter().find(|(_, s)| *s == suffix)?;
    Some((*unit, zone))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_columns() {
        for (unit, _) in TIME_UNITS {
            for zone in [TimeZone::Unknown, TimeZone::Relative] {
                let name = time_column_name(unit, zone).unwrap();
                assert_eq!(parse_time_column(&name), Some((unit, zone)));
            }
        }
        let name = |unit, zone| time_column_name(unit, zone).unwrap();
        assert_eq!(name(TimeUnit::Seconds(3), TimeZone::Offset(4)), "time_ms");
        assert_eq!(
            name(TimeUnit::Seconds(3), TimeZone::Relative),
            "time_rel_ms"
        );
        assert_eq!(name(TimeUnit::Minute, TimeZone::Unknown), "time_min");
        assert_eq!(
            time_column_name(TimeUnit::Seconds(2), TimeZone::Unknown),
            None
        );
        assert_eq!(parse_time_column("time_n"), None);
        assert_eq!(parse_time_column("time_rel_"), None);
    }

    #[test]
    fn scaled_values() {
        assert_eq!(parse_scaled("23.1", 2), Some(2310));
        assert_eq!(parse_scaled("-0.05", 2), Some(-5));
        assert_eq!(parse_scaled("7", 1), Some(70));
        assert_eq!(parse_scaled("1e3", 0), None);
        assert_eq!(decimals("1022.95"), 2);
        assert_eq!(decimals("12"), 0);
    }

    #[test]
    fn rounded_decimals() {
        let round = |s: &str| round_decimal(s.parse().unwrap());
        assert_eq!(round("23.1"), "23.1");
        assert_eq!(round("-0.05"), "-0.05");
        assert_eq!(round("1.500"), "1.5");
        assert_eq!(round("1.0"), "1");
        assert_eq!(round("-0"), "0");
        assert_eq!(round("1700"), "1700");
        assert_eq!(round("1e3"), "1000");
        assert_eq!(round("-3.48389e-05"), "-0.0000348389");
        assert_eq!(round("74.93588199999998"), "74.935882");
        assert_eq!(round("0.30000000000000004"), "0.3");
        assert_eq!(round("0.48458270302813783"), "0.484582703028138");
        assert_eq!(round("123456789012345"), "123456789012345");
        assert_eq!(round("1234567890123456789"), "1234567890123460000");
    }

    #[test]
    fn decimals_of_rounded_values() {
        let csv = "time_rel_s,a,b,c\n0,74.93588199999998,1.50,-3.48389e-05\n1,73.96732207,2,1\n";
        let ds = Dataset::parse("test", csv, usize::MAX).unwrap();
        let decimals: Vec<u32> = ds.channels.iter().map(|c| c.decimals).collect();
        assert_eq!(decimals, [8, 1, 10]);
        assert_eq!(ds.channels[0].scaled(0, 8), Some(7493588200));
        assert_eq!(ds.channels[2].scaled(0, 10), Some(-348389));
    }

    #[test]
    fn float_values() {
        let csv = "# irregular\ntime_rel_s,a\n0,23.1\n1,45287.526\n3,-0.0\n4,\n";
        let ds = Dataset::parse("test", csv, usize::MAX).unwrap();
        assert!(ds.irregular && !ds.vector);
        let f = ds.to_f32();
        // 45287.526 is not representable as float, the nearest float is 45287.527...
        assert_eq!(f.channels[0].decimals, 3);
        assert_eq!(f.channels[0].scaled(0, 3), Some(23100));
        assert_eq!(f.channels[0].scaled(1, 3), Some(45287527));
        assert_eq!(f.channels[0].scaled(2, 3), Some(0));
        assert_eq!(f.channels[0].scaled(3, 3), None);
        assert_eq!(f.interval(), 1);
    }
}
