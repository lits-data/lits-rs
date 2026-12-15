// SPDX-License-Identifier: MIT OR Apache-2.0

//! Generator for synthetic datasets in the common benchmark CSV format

use std::f64::consts::PI;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

/// Deterministic pseudo-random number generator
struct Rng(u64);

impl Rng {
    fn uniform(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Normal distribution (Box-Muller)
    fn normal(&mut self, sigma: f64) -> f64 {
        let u1 = self.uniform().max(1e-12);
        let u2 = self.uniform();
        sigma * (-2.0 * u1.ln()).sqrt() * (2.0 * PI * u2).cos()
    }

    fn chance(&mut self, p: f64) -> bool {
        self.uniform() < p
    }
}

const START: u64 = 1_700_000_000;

struct Csv(String);

impl Csv {
    fn new(header: &str) -> Csv {
        Csv(format!("{header}\n"))
    }

    fn row(&mut self, time: u64, values: &[String]) {
        let _ = writeln!(self.0, "{time},{}", values.join(","));
    }

    fn save(self, dir: &Path, name: &str) -> Result<(), String> {
        let path = dir.join(format!("{name}.csv"));
        fs::write(&path, self.0).map_err(|e| format!("{}: {e}", path.display()))?;
        eprintln!("generated {}", path.display());
        Ok(())
    }
}

pub fn generate(dir: &Path, n: usize) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut rng = Rng(42);

    // state-like value with rare steps (e.g. a setpoint), every 60 s
    let mut csv = Csv::new("time_s,setpoint");
    let mut v = 20.0;
    for i in 0..n {
        if rng.chance(0.002) {
            v += (rng.uniform() * 5.0 - 2.5).round() / 2.0;
        }
        csv.row(START + 60 * i as u64, &[format!("{v:.1}")]);
    }
    csv.save(dir, "synth-steps")?;

    // 12-bit ADC readings of a slowly changing analog signal (e.g. a thermistor) with noise of
    // about 1.5 LSB, every 1 s
    let mut csv = Csv::new("time_s,adc");
    let mut drift = 0.0;
    for i in 0..n {
        let t = i as f64;
        drift = (drift + rng.normal(0.2)) * 0.999;
        let v = 2048.0 + 300.0 * (2.0 * PI * t / 86400.0).sin() + drift + rng.normal(1.5);
        csv.row(
            START + i as u64,
            &[format!("{}", v.round().clamp(0.0, 4095.0))],
        );
    }
    csv.save(dir, "synth-adc-noise")?;

    // energy meter in Wh every 15 minutes, no consumption at night
    let mut csv = Csv::new("time_s,energy");
    let mut energy = 1_234_567u64;
    for i in 0..n {
        let hour = (i / 4) % 24;
        if (7..23).contains(&hour) {
            energy += (rng.uniform() * 400.0) as u64;
        } else if rng.chance(0.3) {
            energy += 1;
        }
        csv.row(START + 900 * i as u64, &[energy.to_string()]);
    }
    csv.save(dir, "synth-energy-counter")?;

    // binary state (e.g. window contact), reported every 60 s
    let mut csv = Csv::new("time_s,open");
    let mut state = 0;
    for i in 0..n {
        if rng.chance(0.01) {
            state = 1 - state;
        }
        csv.row(START + 60 * i as u64, &[state.to_string()]);
    }
    csv.save(dir, "synth-switch")?;

    // AC current: 50 Hz sine sampled with 1600 Hz (ADC counts), amplitude changes with load
    let mut csv = Csv::new("time_us,current");
    let mut amplitude = 2000.0;
    for i in 0..n {
        if i % 1600 == 0 {
            amplitude = (amplitude + rng.normal(100.0)).clamp(200.0, 2047.0);
        }
        let t = i as f64 / 1600.0;
        let v = amplitude * (2.0 * PI * 50.0 * t).sin() + rng.normal(2.0);
        csv.row(
            START * 1_000_000 + 625 * i as u64,
            &[format!("{}", v.round())],
        );
    }
    csv.save(dir, "synth-ac-current")?;

    // sensor with jitter of the timestamps (marked as irregular) and 5 % missing values,
    // about every 1 s
    let mut csv = Csv::new("# irregular\ntime_ms,pressure");
    let mut v = 1013.25;
    for i in 0..n {
        let time = START * 1000 + 1000 * i as u64 + (rng.uniform() * 50.0) as u64;
        v += rng.normal(0.02);
        let cell = if rng.chance(0.05) {
            String::new()
        } else {
            format!("{v:.2}")
        };
        csv.row(time, &[cell]);
    }
    csv.save(dir, "synth-irregular-missing")?;

    // 3-axis accelerometer in mg at 100 Hz with noise and phases of motion
    let mut csv = Csv::new("# vector\ntime_ms,x,y,z");
    let mut motion = false;
    for i in 0..n {
        if i % 500 == 0 {
            motion = rng.chance(0.3);
        }
        let t = i as f64 / 100.0;
        let m = if motion { 300.0 } else { 0.0 };
        let x = m * (2.0 * PI * 2.0 * t).sin() + rng.normal(8.0);
        let y = m * 0.5 * (2.0 * PI * 2.0 * t).cos() + rng.normal(8.0);
        let z = 1000.0 + m * 0.3 * (2.0 * PI * 4.0 * t).sin() + rng.normal(8.0);
        let values = [x, y, z].map(|v| format!("{}", v.round()));
        csv.row(START * 1000 + 10 * i as u64, &values);
    }
    csv.save(dir, "synth-accelerometer")?;

    Ok(())
}
