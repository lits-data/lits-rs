// SPDX-License-Identifier: MIT OR Apache-2.0

//! Benchmark of the LiTS compression compared to other methods

mod gorilla;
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
(CSV files in the common benchmark format, see benchmark/README.md) and prints the results
as Markdown table in bytes per value (and optionally as CSV file).";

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

/// Compression methods in the order of the result columns
const METHODS: [&str; 13] = [
    "CSV gz",
    "CSV xz",
    "bin zst",
    "bin xz",
    "Gorilla f64",
    "Gorilla f32",
    "LiTS f64",
    "LiTS f32",
    "LiTS int 256",
    "LiTS int 1k",
    "LiTS int 4k",
    "LiTS int vector",
    "LiTS int separate",
];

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

    let mut csv = format!("dataset,samples,channels,vector,Raw,{}\n", METHODS.join(","));
    println!("| Dataset | Samples | Ch. | Vector | Raw | {} |", METHODS.join(" | "));
    println!("|---|--:|--:|:-:|--:|{}", "--:|".repeat(METHODS.len()));
    let mut failed = false;
    for path in files {
        eprintln!("{} ...", path.display());
        let ds = Dataset::load(&path, max_rows)?;
        if ds.duplicates > 0 {
            eprintln!("  {} rows with duplicate timestamps dropped", ds.duplicates);
        }
        let values = (ds.len() * ds.channels.len()).max(1) as f64;
        let raw = ds.len() * (8 + 8 * ds.channels.len());

        let mut sizes: Vec<Result<usize, String>> = Vec::new();
        let bin = ds.raw_binary();
        for (data, tool, level) in [
            (&ds.csv, "gzip", "-9"),
            (&ds.csv, "xz", "-9"),
            (&bin, "zstd", "-19"),
            (&bin, "xz", "-9"),
        ] {
            sizes.push(if external {
                compress_external(data, tool, level)
            } else {
                Err("skipped".into())
            });
        }
        let fits_f32 = ds.fits_f32();
        let not_f32 = || Err::<usize, String>("skipped".into());
        let gorilla = |single| -> Result<usize, String> {
            Ok(ds
                .channels
                .iter()
                .map(|c| gorilla::encoded_bytes(&ds.times, &c.values, single))
                .sum())
        };
        sizes.push(gorilla(false));
        sizes.push(if fits_f32 { gorilla(true) } else { not_f32() });
        sizes.push(lits_double(&ds));
        sizes.push(if fits_f32 { lits_float(&ds) } else { not_f32() });
        for block_size in [256, 1024, 4096] {
            sizes.push(lits_int(&ds, ds.vector, block_size));
        }
        sizes.push(lits_int(&ds, true, 1024));
        sizes.push(lits_int(&ds, false, 1024));

        let cells: Vec<String> = sizes
            .iter()
            .zip(METHODS)
            .map(|(size, method)| match size {
                Ok(bytes) => format!("{:.3}", *bytes as f64 / values),
                Err(e) => {
                    if e != "skipped" {
                        eprintln!("  {method}: {e}");
                        failed |= method.starts_with("LiTS");
                    }
                    "-".into()
                }
            })
            .collect();
        println!(
            "| {} | {} | {} | {} | {:.1} | {} |",
            ds.name,
            ds.len(),
            ds.channels.len(),
            if ds.vector { "yes" } else { "" },
            raw as f64 / values,
            cells.join(" | ")
        );
        let _ = writeln!(
            csv,
            "{},{},{},{},{:.3},{}",
            ds.name,
            ds.len(),
            ds.channels.len(),
            ds.vector as u8,
            raw as f64 / values,
            cells.join(",").replace('-', "")
        );
    }
    if let Some(path) = csv_path {
        fs::write(&path, csv).map_err(|e| format!("{}: {e}", path.display()))?;
        eprintln!("results written to {}", path.display());
    }
    if failed {
        return Err("LiTS encoding or verification failed for some datasets".into());
    }
    Ok(())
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
    let samples: Vec<_> = contents.blocks.iter().flat_map(|b| &b.block.samples).collect();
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
        let config = Config::new(ds.time_unit, ds.time_zone, format(0))
            .with_channels(ds.channels.len());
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
    lits(
        ds,
        vector,
        block_size,
        |ch| ValueFormat::IntBase10(-(decimals(ch) as i8)),
        |i, ch| {
            ds.channels[ch]
                .scaled(i, decimals(ch))
                .map_or(Value::Missing, Value::Int)
        },
    )
}

fn lits_float(ds: &Dataset) -> Result<usize, String> {
    lits(ds, ds.vector, 1024, |_| ValueFormat::Float, |i, ch| {
        ds.channels[ch].values[i].map_or(Value::Missing, |v| Value::Float(v as f32))
    })
}

fn lits_double(ds: &Dataset) -> Result<usize, String> {
    lits(ds, ds.vector, 1024, |_| ValueFormat::Double, |i, ch| {
        ds.channels[ch].values[i].map_or(Value::Missing, Value::Double)
    })
}
