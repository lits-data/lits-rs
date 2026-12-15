// SPDX-License-Identifier: MIT OR Apache-2.0

//! Benchmark of the LiTS compression compared to other methods

mod synth;

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::thread;

use lits_codec::{read_file, write_file, Config, Value, ValueFormat, Writer};
use lits_convert::Dataset;

const USAGE: &str = "\
Usage:
  lits-bench generate <dir> [--samples <n>]
  lits-bench run [--max-rows <n>] [--no-external] [--csv <results.csv>] <file.csv | dir> ...

`generate` creates synthetic datasets, `run` compares the compression of the given datasets
(CSV files in the common benchmark format, see benchmark/README.md) with the values converted
to floats and prints the results as Markdown tables in bytes per value (and optionally as CSV
file).";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("generate") => generate(&args[1..]),
        Some("run") => run(&args[1..]),
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn generate(args: &[String]) -> Result<(), String> {
    let mut dir = None;
    let mut samples = 100_000;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--samples" => samples = parse_arg(it.next(), arg)?,
            _ if dir.is_none() => dir = Some(PathBuf::from(arg)),
            _ => return Err(USAGE.into()),
        }
    }
    synth::generate(&dir.ok_or(USAGE)?, samples)
}

fn parse_arg(value: Option<&String>, name: &str) -> Result<usize, String> {
    value
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("missing or invalid value for {name}"))
}

/// Result of one dataset in bytes per value
struct Row {
    name: String,
    irregular: bool,
    samples: usize,
    channels: usize,
    vector: bool,
    raw: f64,
    deflate: Option<f64>,
    xz: Option<f64>,
    lits: f64,
    lits_256: f64,
    lits_4k: f64,
    lits_f32: f64,
    /// all channels as one vector / as separate time series (only for multiple channels)
    lits_vector: Option<f64>,
    lits_separate: Option<f64>,
}

impl Row {
    /// Size of LiTS compared to the raw floats in percent
    fn lits_percent(&self) -> f64 {
        100.0 * self.lits / self.raw
    }
}

/// Datasets from other benchmarks (compression of floating point values and anomaly
/// detection) are shown separately from the sensor and meter data
fn other_benchmark(name: &str) -> bool {
    name.starts_with("elf-") || name.starts_with("nab-")
}

/// Datasets with more decimal places than the resolution of the measurement (calculated,
/// averaged or calibrated values). They are used as published, but marked in the results,
/// because rounding to the actual resolution would reduce the size of LiTS considerably.
const EXCESS_DIGITS: &[&str] = &[
    // model data with 6-10 decimal places, e.g. 1.9005287 °C
    "elf-basel-temp",
    "elf-basel-wind",
    // values converted from raw sensor readings with 4-7 decimal places, e.g. temperature
    // steps of 0.0098 °C
    "intel-lab-mote31",
    // averages with up to 8 decimal places
    "nab-ambient-temperature",
    "nab-machine-temperature",
    // calibrated accelerations with 5 decimal places, the resolution of the sensor is about
    // 0.04 m/s^2
    "uci-pamap2-101-acc-hand",
];

fn excess_digits(name: &str) -> bool {
    EXCESS_DIGITS.contains(&name)
}

fn run(args: &[String]) -> Result<(), String> {
    let mut max_rows = 500_000;
    let mut external = true;
    let mut csv_path = None;
    let mut files = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--max-rows" => max_rows = parse_arg(it.next(), arg)?,
            "--no-external" => external = false,
            "--csv" => csv_path = Some(PathBuf::from(it.next().ok_or(USAGE)?)),
            _ => files.extend(csv_files(Path::new(arg))?),
        }
    }
    if files.is_empty() {
        return Err(USAGE.into());
    }

    let mut rows = Vec::new();
    let mut failed = false;
    for path in files {
        eprintln!("{} ...", path.display());
        let ds = Dataset::load(&path, max_rows)?;
        if ds.duplicates > 0 {
            eprintln!("  {} rows with duplicate timestamps dropped", ds.duplicates);
        }
        // the same values (as floats) and timestamps (irregular ones with at most millisecond
        // resolution) are used for all methods
        let ds = ds.to_f32();
        let ds = if ds.irregular {
            ds.with_ms_timestamps()
        } else {
            ds
        };
        match measure(&ds, external) {
            Ok(row) => rows.push(row),
            Err(e) => {
                eprintln!("  {e}");
                failed = true;
            }
        }
    }

    print!("{}", markdown(&rows));
    if let Some(path) = csv_path {
        fs::write(&path, csv(&rows)).map_err(|e| format!("{}: {e}", path.display()))?;
        eprintln!("results written to {}", path.display());
    }
    if failed {
        return Err("LiTS encoding or verification failed for some datasets".into());
    }
    Ok(())
}

/// Compresses the dataset (with values as floats) with all methods
fn measure(ds: &Dataset, external: bool) -> Result<Row, String> {
    let values = (ds.len() * ds.channels.len()).max(1) as f64;
    let per_value = |bytes: usize| bytes as f64 / values;
    let raw = raw_floats(ds);
    let deflate: usize = raw
        .chunks(4096)
        .map(|chunk| miniz_oxide::deflate::compress_to_vec(chunk, 9).len())
        .sum();
    let xz = if external {
        match compress_external(&raw, "xz", "-9") {
            Ok(bytes) => Some(per_value(bytes)),
            Err(e) => {
                eprintln!("  xz: {e}");
                None
            }
        }
    } else {
        None
    };
    let multiple = ds.channels.len() > 1;
    Ok(Row {
        name: ds.name.clone(),
        irregular: ds.irregular,
        samples: ds.len(),
        channels: ds.channels.len(),
        vector: ds.vector,
        raw: per_value(raw.len()),
        deflate: Some(per_value(deflate)),
        xz,
        lits: per_value(lits_int(ds, ds.vector, 1024)?),
        lits_256: per_value(lits_int(ds, ds.vector, 256)?),
        lits_4k: per_value(lits_int(ds, ds.vector, 4096)?),
        lits_f32: per_value(lits_float(ds)?),
        lits_vector: multiple
            .then(|| lits_int(ds, true, 1024))
            .transpose()?
            .map(per_value),
        lits_separate: multiple
            .then(|| lits_int(ds, false, 1024))
            .transpose()?
            .map(per_value),
    })
}

/// Simple storage of the values as floats (f32, NaN for missing values), e.g. in the flash
/// memory of a microcontroller. A periodic time series only stores the values on its time
/// grid (start time and interval are known), so gaps are stored as NaN. A time series with
/// irregular timestamps stores a 32-bit timestamp per row (shared by all channels), relative
/// to the first sample in its time unit (at most millisecond resolution, see `run`).
fn raw_floats(ds: &Dataset) -> Vec<u8> {
    let channels = ds.channels.len();
    let value = |i: usize, ch: usize| ds.channels[ch].values[i].map_or(f32::NAN, |v| v as f32);
    let t0 = ds.times.first().copied().unwrap_or(0);
    let mut out = Vec::new();
    if ds.irregular {
        for (i, t) in ds.times.iter().enumerate() {
            out.extend_from_slice(&((t - t0) as u32).to_le_bytes());
            for ch in 0..channels {
                out.extend_from_slice(&value(i, ch).to_le_bytes());
            }
        }
    } else {
        let interval = ds.interval();
        // nearest slot of the time grid for each sample
        let slots: Vec<usize> = ds
            .times
            .iter()
            .map(|t| ((t - t0 + interval / 2) / interval) as usize)
            .collect();
        let len = slots.last().map_or(0, |s| s + 1).max(ds.len());
        let mut grid = vec![f32::NAN; len * channels];
        for (i, slot) in slots.iter().enumerate() {
            for ch in 0..channels {
                grid[slot * channels + ch] = value(i, ch);
            }
        }
        for v in grid {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    out
}

fn percent(value: f64) -> String {
    format!("{value:.1}%")
}

fn bytes(value: Option<f64>) -> String {
    value.map_or("-".into(), |v| format!("{v:.3}"))
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    match values.len() {
        0 => f64::NAN,
        n if n % 2 == 1 => values[n / 2],
        n => (values[n / 2 - 1] + values[n / 2]) / 2.0,
    }
}

fn markdown(rows: &[Row]) -> String {
    let mut md = String::new();
    for (title, other) in [
        ("Sensor and meter data", false),
        ("Other benchmark datasets (Elf, NAB)", true),
    ] {
        let _ = writeln!(md, "## {title}\n");
        md.push_str(
            "| Dataset | Ch. | Timestamps | Samples | Raw f32 | deflate 4 KiB | xz | LiTS | LiTS vs. raw |\n\
             |---|--:|---|--:|--:|--:|--:|--:|--:|\n",
        );
        for r in rows.iter().filter(|r| other_benchmark(&r.name) == other) {
            let _ = writeln!(
                md,
                "| {}{} | {}{} | {} | {} | {:.2} | {} | {} | {:.3} | {} |",
                r.name,
                if excess_digits(&r.name) { " *" } else { "" },
                r.channels,
                if r.vector { " (vector)" } else { "" },
                if r.irregular { "irregular" } else { "periodic" },
                r.samples,
                r.raw,
                bytes(r.deflate),
                bytes(r.xz),
                r.lits,
                percent(r.lits_percent()),
            );
        }
        let lits = median(
            rows.iter()
                .filter(|r| other_benchmark(&r.name) == other)
                .map(Row::lits_percent)
                .collect(),
        );
        let _ = writeln!(
            md,
            "\nMedian size of LiTS compared to raw: {}\n",
            percent(lits)
        );
        if rows
            .iter()
            .any(|r| other_benchmark(&r.name) == other && excess_digits(&r.name))
        {
            md.push_str(
                "\\* Values with more decimal places than the resolution of the measurement \
                 (used as published, rounding to the actual resolution would reduce the size \
                 of LiTS)\n\n",
            );
        }
    }

    let relative =
        |f: fn(&Row) -> f64| percent(median(rows.iter().map(|r| 100.0 * f(r) / r.lits).collect()));
    let _ = writeln!(
        md,
        "## Block size and value format\n\n\
         Size of LiTS compared to scaled integers with 1 KiB blocks (median of all datasets): \
         256 B blocks {}, 4 KiB blocks {}, floats instead of scaled integers {}.\n",
        relative(|r| r.lits_256),
        relative(|r| r.lits_4k),
        relative(|r| r.lits_f32),
    );
    md.push_str("| Dataset | 256 B | 1 KiB | 4 KiB | f32 (1 KiB) |\n|---|--:|--:|--:|--:|\n");
    for r in rows {
        let _ = writeln!(
            md,
            "| {} | {:.3} | {:.3} | {:.3} | {:.3} |",
            r.name, r.lits_256, r.lits, r.lits_4k, r.lits_f32
        );
    }

    md.push_str(
        "\n## Vector vs. separate time series\n\n\
         | Dataset | Ch. | Vector | Separate |\n|---|--:|--:|--:|\n",
    );
    for r in rows.iter().filter(|r| r.channels > 1) {
        let _ = writeln!(
            md,
            "| {} | {} | {} | {} |",
            r.name,
            r.channels,
            bytes(r.lits_vector),
            bytes(r.lits_separate)
        );
    }
    md
}

fn csv(rows: &[Row]) -> String {
    let mut csv = String::from(
        "dataset,group,excess_digits,timestamps,samples,channels,vector,raw_f32,deflate_4k,xz,lits,\
         lits_256,lits_4k,lits_f32,lits_vector,lits_separate,lits_vs_raw_percent\n",
    );
    let opt = |v: Option<f64>| v.map_or(String::new(), |v| format!("{v:.4}"));
    for r in rows {
        let _ = writeln!(
            csv,
            "{},{},{},{},{},{},{},{:.4},{},{},{:.4},{:.4},{:.4},{:.4},{},{},{:.2}",
            r.name,
            if other_benchmark(&r.name) {
                "other"
            } else {
                "sensor"
            },
            excess_digits(&r.name) as u8,
            if r.irregular { "irregular" } else { "periodic" },
            r.samples,
            r.channels,
            r.vector as u8,
            r.raw,
            opt(r.deflate),
            opt(r.xz),
            r.lits,
            r.lits_256,
            r.lits_4k,
            r.lits_f32,
            opt(r.lits_vector),
            opt(r.lits_separate),
            r.lits_percent(),
        );
    }
    csv
}

fn csv_files(path: &Path) -> Result<Vec<PathBuf>, String> {
    if !path.is_dir() {
        return Ok(vec![path.to_path_buf()]);
    }
    let mut files: Vec<PathBuf> = fs::read_dir(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "csv"))
        .collect();
    files.sort();
    Ok(files)
}

fn compress_external(data: &[u8], tool: &str, level: &str) -> Result<usize, String> {
    let mut child = Command::new(tool)
        .args([level, "-c"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{tool}: {e}"))?;
    let mut stdin = child.stdin.take().unwrap();
    let input = data.to_vec();
    let writer = thread::spawn(move || stdin.write_all(&input));
    let mut out = Vec::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_end(&mut out)
        .map_err(|e| e.to_string())?;
    writer.join().unwrap().map_err(|e| e.to_string())?;
    child.wait().map_err(|e| e.to_string())?;
    Ok(out.len())
}

/// Encodes the samples into a LiTS file, decodes it again and compares the values
fn lits_file(
    ds: &Dataset,
    config: Config,
    block_size: usize,
    value: impl Fn(usize, usize) -> Value,
) -> Result<usize, String> {
    let channels = config.channels;
    let mut writer = Writer::new(config, block_size).map_err(|e| e.to_string())?;
    for (i, t) in ds.times.iter().enumerate() {
        let values: Vec<Value> = (0..channels).map(|ch| value(i, ch)).collect();
        writer.push(*t, &values).map_err(|e| e.to_string())?;
    }
    let file = write_file(&writer.finish());

    let contents = read_file(&file).map_err(|e| e.to_string())?;
    let samples: Vec<_> = contents
        .blocks
        .iter()
        .flat_map(|b| &b.block.samples)
        .collect();
    if samples.len() != ds.len() || contents.skipped_bytes > 0 {
        return Err(format!("decoded {} of {} samples", samples.len(), ds.len()));
    }
    for (i, s) in samples.iter().enumerate() {
        let expected: Vec<Value> = (0..channels).map(|ch| value(i, ch)).collect();
        if s.time != ds.times[i] || s.values != expected {
            return Err(format!("sample {i} differs after decoding"));
        }
    }
    Ok(file.len())
}

/// Encodes the dataset as one vector or as separate time series (one file per channel) and
/// returns the total size
fn lits(
    ds: &Dataset,
    vector: bool,
    block_size: usize,
    format: impl Fn(usize) -> ValueFormat,
    value: impl Fn(usize, usize) -> Value,
) -> Result<usize, String> {
    if vector {
        let config =
            Config::new(ds.time_unit, ds.time_zone, format(0)).with_channels(ds.channels.len());
        lits_file(ds, config, block_size, value)
    } else {
        (0..ds.channels.len())
            .map(|ch| {
                let config = Config::new(ds.time_unit, ds.time_zone, format(ch));
                lits_file(ds, config, block_size, |i, _| value(i, ch))
            })
            .sum()
    }
}

/// Scaled integers. In a vector, all channels share the scaling factor, separate time series
/// have their own scaling factor.
fn lits_int(ds: &Dataset, vector: bool, block_size: usize) -> Result<usize, String> {
    let decimals = |ch: usize| {
        if vector {
            ds.decimals()
        } else {
            ds.channels[ch].decimals
        }
    };
    // the scaled integers must represent exactly the same floats as the raw data
    for (ch, channel) in ds.channels.iter().enumerate() {
        for (i, v) in channel.values.iter().enumerate() {
            let scaled = channel.scaled(i, decimals(ch));
            let restored = scaled.map(|s| decimal(s, decimals(ch)).parse::<f32>());
            if restored != v.map(|v| Ok(v as f32)) {
                return Err(format!(
                    "{}, sample {i}: {v:?} not exactly represented by scaled integer {scaled:?} \
                     with {} decimal places",
                    channel.name,
                    decimals(ch)
                ));
            }
        }
    }
    lits(
        ds,
        vector,
        block_size,
        |ch| lits_convert::int_format(decimals(ch)),
        |i, ch| {
            ds.channels[ch]
                .scaled(i, decimals(ch))
                .map_or(Value::Missing, Value::Int)
        },
    )
}

/// Integer scaled with 10^decimals as decimal number, e.g. `-5` with 2 decimal places as
/// `-0.05`
fn decimal(scaled: i64, decimals: u32) -> String {
    let digits = format!(
        "{:0>width$}",
        scaled.unsigned_abs(),
        width = decimals as usize + 1
    );
    let (int, frac) = digits.split_at(digits.len() - decimals as usize);
    let sign = if scaled < 0 { "-" } else { "" };
    format!("{sign}{int}.{frac}")
}

fn lits_float(ds: &Dataset) -> Result<usize, String> {
    lits(
        ds,
        ds.vector,
        1024,
        |_| ValueFormat::Float,
        |i, ch| ds.channels[ch].values[i].map_or(Value::Missing, |v| Value::Float(v as f32)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_numbers() {
        assert_eq!(decimal(2310, 2), "23.10");
        assert_eq!(decimal(-5, 2), "-0.05");
        assert_eq!(decimal(7, 0), "7.");
        assert_eq!(decimal(0, 3), "0.000");
        assert_eq!("7.".parse::<f32>(), Ok(7.0));
    }
}
