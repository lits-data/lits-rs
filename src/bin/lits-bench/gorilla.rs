//! Size of a time series encoded with the Gorilla algorithm
//!
//! Only the number of bits is calculated, following the encoding described in the Gorilla
//! paper (section 4.1): delta-of-delta timestamps with variable-length prefixes and XOR'ed
//! floating point values with leading/trailing zero bits.

pub fn encoded_bytes(times: &[u64], values: &[Option<f64>]) -> usize {
    if times.is_empty() {
        return 0;
    }
    // first timestamp and value are stored uncompressed
    let mut bits: u64 = 64 + 64;

    let mut prev_t = times[0] as i64;
    let mut prev_d: i64 = 0;
    for &t in &times[1..] {
        let d = (t as i64).wrapping_sub(prev_t);
        let dd = d.wrapping_sub(prev_d);
        bits += match dd {
            0 => 1,
            -63..=64 => 2 + 7,
            -255..=256 => 3 + 9,
            -2047..=2048 => 4 + 12,
            // the paper uses 32 bits, 64 bits are needed for timestamps with high resolution
            _ if i32::try_from(dd).is_ok() => 4 + 32,
            _ => 4 + 64,
        };
        prev_t = t as i64;
        prev_d = d;
    }

    let bits_of = |v: &Option<f64>| v.unwrap_or(f64::NAN).to_bits();
    let mut prev = bits_of(&values[0]);
    // meaningful bit window of the previous value (leading and trailing zeros)
    let mut window: Option<(u32, u32)> = None;
    for v in &values[1..] {
        let cur = bits_of(v);
        let xor = cur ^ prev;
        prev = cur;
        if xor == 0 {
            bits += 1;
            continue;
        }
        let leading = xor.leading_zeros().min(31);
        let trailing = xor.trailing_zeros();
        match window {
            Some((l, t)) if leading >= l && trailing >= t => {
                bits += 2 + (64 - l - t) as u64;
            }
            _ => {
                bits += 2 + 5 + 6 + (64 - leading - trailing) as u64;
                window = Some((leading, trailing));
            }
        }
    }
    bits.div_ceil(8) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_series() {
        let times: Vec<u64> = (0..1000).map(|i| i * 60).collect();
        let values = vec![Some(12.0); 1000];
        // header + first delta (60 needs 9 bits) + 1 bit per timestamp and value
        let bits = 128 + 9 + 998 + 999;
        assert_eq!(encoded_bytes(&times, &values), (bits as usize).div_ceil(8));
    }
}
