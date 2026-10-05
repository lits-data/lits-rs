use std::env;
use std::fs;
use std::process::ExitCode;

use lits::{
    read_file, write_file, Config, TimeUnit, TimeZone, Value, ValueFormat, Writer,
};

const USAGE: &str = "\
Usage:
  lits-rs encode <in.bin> <out.lits> [--float | --exp10 <n> | --exp2 <n>] [--block-size <bytes>]
  lits-rs decode <in.lits>
  lits-rs test-vectors <dir>

Input files for encoding contain samples of 8 bytes: timestamp (big-endian i32) and value
(big-endian f32), as created by data/csv2bin.py. Values are stored as scaled integers with
exponent 10^-1 by default.";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("encode") if args.len() >= 3 => encode(&args[1], &args[2], &args[3..]),
        Some("decode") if args.len() == 2 => decode(&args[1]),
        Some("test-vectors") if args.len() == 2 => test_vectors(&args[1]),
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

fn encode(input_path: &str, output_path: &str, options: &[String]) -> Result<(), String> {
    let mut format = ValueFormat::IntBase10(-1);
    let mut block_size = 1024;
    let mut opts = options.iter();
    while let Some(opt) = opts.next() {
        let mut arg = || -> Result<i64, String> {
            opts.next()
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| format!("missing or invalid value for {opt}"))
        };
        match opt.as_str() {
            "--float" => format = ValueFormat::Float,
            "--exp10" => format = ValueFormat::IntBase10(arg()? as i8),
            "--exp2" => format = ValueFormat::IntBase2(arg()? as i8),
            "--block-size" => block_size = arg()? as usize,
            _ => return Err(format!("unknown option {opt}\n\n{USAGE}")),
        }
    }

    let input = fs::read(input_path).map_err(|e| format!("{input_path}: {e}"))?;
    let config = Config::new(TimeUnit::Seconds(0), TimeZone::Relative, format);
    let mut writer = Writer::new(config, block_size).map_err(|e| e.to_string())?;
    let scale = format.scale();

    let mut samples = 0;
    for chunk in input.as_chunks::<8>().0 {
        let time = i32::from_be_bytes(chunk[0..4].try_into().unwrap()) as u64;
        let raw = f32::from_be_bytes(chunk[4..8].try_into().unwrap());
        let value = if raw.is_nan() {
            Value::Missing
        } else if format == ValueFormat::Float {
            Value::Float(raw)
        } else {
            Value::Int((raw as f64 / scale).round() as i64)
        };
        if writer.push(time, &[value]).map_err(|e| e.to_string())? {
            samples += 1;
        }
    }

    let blocks = writer.finish();
    let output = write_file(&blocks);
    fs::write(output_path, &output).map_err(|e| format!("{output_path}: {e}"))?;

    println!(
        "Encoded {samples} samples in {} blocks: {} bytes -> {} bytes ({:.2} bytes/sample, ratio {:.1})",
        blocks.len(),
        input.len(),
        output.len(),
        output.len() as f64 / samples.max(1) as f64,
        input.len() as f64 / output.len() as f64,
    );
    Ok(())
}

fn decode(input_path: &str) -> Result<(), String> {
    let input = fs::read(input_path).map_err(|e| format!("{input_path}: {e}"))?;
    let contents = read_file(&input).map_err(|e| e.to_string())?;
    for file_block in &contents.blocks {
        let format = file_block.block.header.value_format;
        for sample in &file_block.block.samples {
            let values: Vec<String> = sample.values.iter().map(|v| format_value(v, format)).collect();
            println!("{},{}", sample.time, values.join(","));
        }
    }
    let unverified = contents.blocks.iter().filter(|b| !b.verified).count();
    eprintln!(
        "Decoded {} blocks ({unverified} unverified), {} bytes skipped",
        contents.blocks.len(),
        contents.skipped_bytes
    );
    Ok(())
}

/// Writes the test vectors for other implementations
fn test_vectors(dir: &str) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("{dir}: {e}"))?;
    for tv in lits::test_vectors::test_vectors() {
        let path = format!("{dir}/{}.txt", tv.name);
        let text = lits::test_vectors::render(&tv).map_err(|e| format!("{}: {e}", tv.name))?;
        fs::write(&path, text).map_err(|e| format!("{path}: {e}"))?;
        println!("wrote {path}");
    }
    Ok(())
}

fn format_value(value: &Value, format: ValueFormat) -> String {
    match (value, format) {
        (Value::Int(v), ValueFormat::IntBase10(exp)) => format_decimal(*v, exp),
        (Value::Int(v), _) => (*v as f64 * format.scale()).to_string(),
        (Value::Bool(b), _) => (*b as u8).to_string(),
        (Value::Float(f), _) => f.to_string(),
        (Value::Double(f), _) => f.to_string(),
        (Value::Str(s), _) => s.clone(),
        (Value::Missing, _) => String::new(),
    }
}

/// Formats `v * 10^exp` exactly
fn format_decimal(v: i64, exp: i8) -> String {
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
