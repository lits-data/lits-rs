// SPDX-License-Identifier: MIT OR Apache-2.0

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use lits_convert::{decode, encode, Dataset, Format};

const USAGE: &str = "\
Usage:
  lits-convert encode <in.csv> <out.lits> [--float | --double | --exp10 <n> | --exp2 <n>]
                      [--block-size <bytes>]
  lits-convert decode <in.lits> ... [--separate] [-o <out.csv>]

`encode` converts a CSV file (see benchmark/README.md for the format) into LiTS. Values are
stored as scaled integers with the number of decimal places of the CSV values (rounded to 15
significant digits) by default.
Vectors (marked with `# vector`) and files with a single value column are stored in one LiTS
file, otherwise each column is stored in a separate file `<out>-<column>.lits`.

`decode` converts one or more LiTS files into CSV (joined by timestamp), written to stdout by
default. Inputs without magic bytes are read as plain data (blocks separated by 0x00, e.g. the
payload of a network message). Files of a series with the same name and unit (e.g. consecutive
messages) continue the series in the same columns, unless `--separate` is given to add new columns
for each file. The unit is added to the column names (e.g. `temp_Cel`). Duplicate column names get
a suffix `_2`, `_3`, etc.";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("encode") if args.len() >= 3 => run_encode(&args[1], &args[2], &args[3..]),
        Some("decode") if args.len() >= 2 => run_decode(&args[1..]),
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

fn run_encode(input: &str, output: &str, options: &[String]) -> Result<(), String> {
    let mut format = Format::Auto;
    let mut block_size = 1024;
    let mut opts = options.iter();
    while let Some(opt) = opts.next() {
        let mut arg = || -> Result<i64, String> {
            opts.next()
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| format!("missing or invalid value for {opt}"))
        };
        match opt.as_str() {
            "--float" => format = Format::Float,
            "--double" => format = Format::Double,
            "--exp10" => format = Format::IntBase10(arg()? as i8),
            "--exp2" => format = Format::IntBase2(arg()? as i8),
            "--block-size" => block_size = arg()? as usize,
            _ => return Err(format!("unknown option {opt}\n\n{USAGE}")),
        }
    }

    let ds = Dataset::load(Path::new(input), usize::MAX)?;
    let outputs = encode(&ds, format, block_size)?;
    let output = PathBuf::from(output);
    let mut total = 0;
    for out in &outputs {
        let path = if outputs.len() == 1 {
            output.clone()
        } else {
            let stem = output.file_stem().unwrap_or_default().to_string_lossy();
            output.with_file_name(format!("{stem}-{}.lits", out.name))
        };
        fs::write(&path, &out.file).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("wrote {} ({} bytes)", path.display(), out.file.len());
        total += out.file.len();
    }

    let values = (ds.len() * ds.channels.len()).max(1);
    println!(
        "Encoded {} samples with {} values: {} bytes CSV -> {total} bytes LiTS ({:.3} bytes/value)",
        ds.len(),
        ds.channels.len(),
        ds.csv.len(),
        total as f64 / values as f64,
    );
    if ds.duplicates > 0 {
        println!(
            "{} rows with duplicate timestamps were dropped",
            ds.duplicates
        );
    }
    Ok(())
}

fn run_decode(args: &[String]) -> Result<(), String> {
    let mut inputs = Vec::new();
    let mut output = None;
    let mut separate = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if arg == "-o" {
            output = Some(it.next().ok_or(USAGE)?);
        } else if arg == "--separate" {
            separate = true;
        } else {
            inputs.push(arg);
        }
    }
    let files = inputs
        .iter()
        .map(|path| fs::read(path).map_err(|e| format!("{path}: {e}")))
        .collect::<Result<Vec<_>, _>>()?;
    let decoded = decode(&files, separate)?;
    match output {
        Some(path) => fs::write(path, &decoded.csv).map_err(|e| format!("{path}: {e}"))?,
        None => match io::stdout().write_all(decoded.csv.as_bytes()) {
            // e.g. output piped to `head`
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => {}
            result => result.map_err(|e| e.to_string())?,
        },
    }
    if decoded.unverified_blocks > 0 || decoded.skipped_bytes > 0 {
        eprintln!(
            "warning: {} incomplete blocks without CRC, {} bytes of corrupted blocks skipped",
            decoded.unverified_blocks, decoded.skipped_bytes
        );
    }
    Ok(())
}
