use lits::{LitsDatabase, LitsTimeUnit, LitsValueFormat};
use std::env;
use std::fs;

mod lits;

fn main() {
    let args: Vec<String> = env::args().collect();

    let input_path = &args[1];
    let output_path = &args[2];

    let input = fs::read(input_path).unwrap();

    let mut db = LitsDatabase::new(LitsTimeUnit::Second(0), LitsValueFormat::Integer(-1));

    let mut data_points = 0;
    for chunk in input.chunks_exact(8) {
        let timestamp = u32::from_be_bytes(chunk[0..4].try_into().unwrap()) as i64;
        let value = f32::from_be_bytes(chunk[4..8].try_into().unwrap());
        db.add(timestamp, value);
        data_points += 1;
    }

    db.to_file(output_path).unwrap();

    println!("Encoded {} data points.", data_points);

    // iterate over all points in the database and decode them again
    for (ts, val) in &db {
        println!("{},{}", ts, val);
    }

    println!("Finished decoding.");
}
