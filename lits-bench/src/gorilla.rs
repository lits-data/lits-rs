// SPDX-License-Identifier: MIT OR Apache-2.0

//! Size of a time series encoded with the Gorilla algorithm
//!
//! Only the number of bits is calculated, following the encoding described in the Gorilla
//! paper (section 4.1): delta-of-delta timestamps with variable-length prefixes and XOR'ed
//! floating point values with leading/trailing zero bits.
//!
//! The paper only uses doubles. For floats (`single` set), the same encoding is applied to the
//! 32-bit values.

pub fn encoded_bytes(times: &[u64], values: &[Option<f64>], single: bool) -> usize {
    if times.is_empty() {
        return 0;
    }
    let width: u32 = if single { 32 } else { 64 };
    // first timestamp and value are stored uncompressed
    let mut bits: u64 = 64 + width as u64;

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

    // value bits in the upper bits of a u64, so that the zero counts work for both widths
    let bits_of = |v: &Option<f64>| {
        let v = v.unwrap_or(f64::NAN);
        if single {
            ((v as f32).to_bits() as u64) << 32
        } else {
            v.to_bits()
        }
    };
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
        // trailing zeros within the value width
        let trailing = xor.trailing_zeros() - (64 - width);
        match window {
            Some((l, t)) if leading >= l && trailing >= t => {
                bits += 2 + (width - l - t) as u64;
            }
            _ => {
                bits += 2 + 5 + 6 + (width - leading - trailing) as u64;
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
        assert_eq!(encoded_bytes(&times, &values, false), (bits as usize).div_ceil(8));
        assert_eq!(encoded_bytes(&times, &values, true), (bits as usize - 32).div_ceil(8));
    }

    #[test]
    fn decimal_values() {
        // 23.1 -> 23.2: 46 meaningful bits as double, 17 as float
        let times = [0, 60];
        let values = [Some(23.1), Some(23.2)];
        assert_eq!(encoded_bytes(&times, &values, false), (128 + 9 + 2 + 11 + 46usize).div_ceil(8));
        assert_eq!(encoded_bytes(&times, &values, true), (96 + 9 + 2 + 11 + 17usize).div_ceil(8));
    }
}
