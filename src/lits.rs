/// Lightweight Time-Series Database (LiTS)
///
/// Delta-delta encoding:
///
/// e: encoded value
/// v: actual value
///
/// Encoding: e[k] = (v[k] - v[k-1]) - (v[k-1] - v[k-2])
///
/// Decoding: v[k] = e[k] + v[k-1] + (v[k-1] - v[k-2]) = e[k] + 2*v[k-1] - v[k-2]
///
use bytes::{BufMut, BytesMut};
use std::fs;
use zende::Zigzag;

pub struct LitsTime {
    exponent: i8,
}

impl LitsTime {
    pub fn seconds(exponent: i8) -> LitsTime {
        LitsTime { exponent }
    }
}

pub struct LitsValue {
    exponent: i8,
}

impl LitsValue {
    pub fn integer(exponent: i8) -> LitsValue {
        LitsValue { exponent }
    }
}

#[derive(Default)]
pub struct LitsDatabaseDecoder {
    /// Position in the buffer of the next time/value pair to be decoded
    pos_next: usize,
    prev_ts: [i64; 2],
    prev_val: [i64; 2],
    same_count: u64,
}

enum Scaler {
    Factor(i64),
    Divisor(i64),
}

pub struct LitsDatabase {
    bytes: BytesMut,
    same_val_dd_count: u32,
    ts_scaler: Scaler,
    val_factor: f32,
    /// scaled previous timestamps
    prev_ts: [i64; 2],
    /// scaled previous values
    prev_val: [i64; 2],
}

pub struct LitsDatabaseIter<'a> {
    data: &'a LitsDatabase,
    decoder: LitsDatabaseDecoder,
}

impl Iterator for LitsDatabaseIter<'_> {
    type Item = (i64, f32);

    fn next(&mut self) -> Option<Self::Item> {
        self.data.decode_next(&mut self.decoder)
    }
}

impl<'a> IntoIterator for &'a LitsDatabase {
    type Item = (i64, f32);
    type IntoIter = LitsDatabaseIter<'a>;
    fn into_iter(self) -> Self::IntoIter {
        LitsDatabaseIter {
            data: &self,
            decoder: LitsDatabaseDecoder {
                pos_next: 3, // skip header
                prev_ts: [0, 0],
                prev_val: [0, 0],
                same_count: 0,
            },
        }
    }
}
impl LitsDatabase {
    pub fn new(time_format: LitsTime, value_format: LitsValue) -> LitsDatabase {
        let bytes: BytesMut = vec![
            0x01, // version byte
            time_format.exponent.zigzag().try_into().unwrap(),
            value_format.exponent.zigzag().try_into().unwrap(),
        ]
        .as_slice()
        .into();
        let ts_scaler_value =
            (10 as i32).pow(time_format.exponent.abs().try_into().unwrap()) as i64;
        let ts_scaler = match time_format.exponent < 0 {
            true => Scaler::Factor(ts_scaler_value),
            false => Scaler::Divisor(ts_scaler_value),
        };
        let val_factor = (10 as f32).powi((-value_format.exponent).into());
        LitsDatabase {
            bytes,
            same_val_dd_count: 0,
            ts_scaler,
            val_factor,
            prev_ts: [0, 0],
            prev_val: [0, 0],
        }
    }

    pub fn get_data(&mut self) -> &BytesMut {
        self.finish();
        return &self.bytes;
    }

    fn decode_next(&self, decoder: &mut LitsDatabaseDecoder) -> Option<(i64, f32)> {
        if self.bytes.len() > decoder.pos_next {
            let b = self.bytes[decoder.pos_next];
            let mut ts_dd = 0;
            let mut val_dd = 0;

            if decoder.same_count > 0 {
                decoder.same_count -= 1;
            } else {
                let mut len;
                if b & 0x80 == 0b1000_0000 {
                    // only value changed
                    (val_dd, len) = self.decode_varint(decoder.pos_next, 6);
                    decoder.pos_next += len;
                } else if b & 0xC0 == 0b0000_0000 {
                    // same count
                    (decoder.same_count, len) = self.decode_varint(decoder.pos_next, 5);
                    decoder.same_count -= 1;
                    decoder.pos_next += len;
                } else if b & 0xE0 == 0b0100_0000 {
                    // only timestamp changed
                    (ts_dd, len) = self.decode_varint(decoder.pos_next, 4);
                    decoder.pos_next += len;
                } else if b & 0xE0 == 0b0110_0000 {
                    // timestamp and value changed
                    (ts_dd, len) = self.decode_varint(decoder.pos_next, 4);
                    decoder.pos_next += len;
                    (val_dd, len) = self.decode_varint(decoder.pos_next, 6);
                    decoder.pos_next += len;
                }
            }
            let ts_scaled = ts_dd.zigzag() + 2 * decoder.prev_ts[0] - decoder.prev_ts[1];
            let val_scaled = val_dd.zigzag() + 2 * decoder.prev_val[0] - decoder.prev_val[1];

            let ts = match self.ts_scaler {
                Scaler::Factor(factor) => ts_scaled / factor,
                Scaler::Divisor(divisor) => ts_scaled * divisor,
            };
            let val = val_scaled as f32 / self.val_factor;

            decoder.prev_ts[1] = decoder.prev_ts[0];
            decoder.prev_ts[0] = ts_scaled;
            decoder.prev_val[1] = decoder.prev_val[0];
            decoder.prev_val[0] = val_scaled;

            Some((ts, val))
        } else {
            None
        }
    }

    /// Decode varint from buffer at position pos
    ///
    /// * `start_bit` - First bit of the varint data in the type_byte
    fn decode_varint(&self, pos: usize, start_bit: usize) -> (u64, usize) {
        // first byte excluding type information and continuation bits
        let mask: u8 = (1 << start_bit) - 1;
        let mut varint: u64 = (self.bytes[pos] & mask) as u64;

        if (self.bytes[pos] & (1 << start_bit)) == 0 {
            (varint, 1)
        } else {
            let mut continuation_bit = true;
            let mut consumed_bytes = 1;

            while continuation_bit {
                varint |= ((self.bytes[pos + consumed_bytes] & 0x7F) as u64)
                    << (start_bit + (consumed_bytes - 1) * 7);
                // continuation bits in following bytes are always at pos 7
                continuation_bit = (self.bytes[pos + consumed_bytes] & (1 << 7)) != 0;
                consumed_bytes += 1;
            }
            (varint, consumed_bytes)
        }
    }

    /// Write variable-size integer (zigzag-encoded or unsigned) into the buffer
    ///
    /// * `start_bit` - First bit of the varint data in the type_byte
    fn encode_varint(&mut self, value: u64, type_byte: Option<u8>, start_bit: Option<u8>) {
        let mut remainder = value;

        if let Some(type_byte) = type_byte {
            let start_bit = start_bit
                .expect("start_bit must be set if type_byte is set")
                .min(6);
            let mask: u8 = (1 << start_bit) - 1;
            // write first byte
            let mut b = type_byte | ((remainder as u8) & mask);
            remainder >>= start_bit;
            if remainder > 0 {
                b |= 1 << start_bit; // set continuation bit
            }
            self.bytes.put_u8(b);
        }

        // write potential further bytes (7 bits payload)
        while remainder > 0 {
            let mut b = (remainder as u8) & 0x7F;
            remainder >>= 7;
            if remainder > 0 {
                b |= 1 << 7;
            }
            self.bytes.put_u8(b);
        }
    }

    // fn encode_float(xor: u32)
    // {
    //     uint8_t buf[5];
    //     int pos = 1;

    //     uint8_t leading = 0;
    //     uint8_t trailing = 0;

    //     while (xor > 0) {
    //         if (xor & 0xFF == 0) {
    //             leading++;
    //         }
    //         else {
    //             buf[pos] = xor;
    //             pos++;
    //         }
    //         xor >>= 8;
    //     }

    //     trailing = sizeof(float) - leading - (pos - 1);
    //     buf[0] = 0x40 | leading << 3 | trailing;

    //     write(1, buf, pos);
    // }

    #[inline]
    fn finish_same_count(&mut self) {
        if self.same_val_dd_count > 0 {
            self.encode_varint(self.same_val_dd_count.into(), Some(0b0000_0000), Some(5));
            self.same_val_dd_count = 0;
        }
    }

    #[inline(always)]
    fn add_ts_only(&mut self, ts_dd: i64) {
        self.encode_varint(ts_dd.zigzag(), Some(0b0100_0000), Some(4));
    }

    #[inline(always)]
    fn add_ts_int(&mut self, ts_dd: i64, val_dd: i64) {
        self.encode_varint(ts_dd.zigzag(), Some(0b0110_0000), Some(4));
        self.add_int(val_dd);
    }

    #[inline(always)]
    fn add_int(&mut self, val_dd: i64) {
        self.encode_varint(val_dd.zigzag(), Some(0b1000_0000), Some(6));
    }

    pub fn insert(&mut self, timestamp: i64, value: f32) {
        let ts_scaled = match self.ts_scaler {
            Scaler::Factor(factor) => timestamp * factor,
            Scaler::Divisor(divisor) => timestamp / divisor,
        };
        let val_scaled = (value * self.val_factor) as i64;

        if ts_scaled == self.prev_ts[0] {
            // additional values with the same timestamp are discarded
            return;
        }

        let ts_dd = (ts_scaled - self.prev_ts[0]) - (self.prev_ts[0] - self.prev_ts[1]);
        let val_dd = (val_scaled - self.prev_val[0]) - (self.prev_val[0] - self.prev_val[1]);

        if ts_dd == 0 {
            if val_dd == 0 {
                // neither timestamp nor value changed
                self.same_val_dd_count += 1;
            } else {
                self.finish_same_count();
                self.add_int(val_dd);
            }
        } else {
            // timestamp delta-of-delta changed
            self.finish_same_count();
            if val_dd == 0 {
                self.add_ts_only(ts_dd);
            } else {
                self.add_ts_int(ts_dd, val_dd);
            }
        }

        self.prev_ts[1] = self.prev_ts[0];
        self.prev_ts[0] = ts_scaled;
        self.prev_val[1] = self.prev_val[0];
        self.prev_val[0] = val_scaled;
    }

    pub fn finish(&mut self) {
        self.finish_same_count();
    }

    pub fn to_file(&mut self, path: &str) -> std::io::Result<()> {
        self.finish();
        fs::write(path, "LiTS")?; // magic bytes
        fs::write(path, self.get_data())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_same_values() {
        let mut db = LitsDatabase::new(LitsTime::seconds(0), LitsValue::integer(-1));
        db.insert(1, 3.1);
        db.insert(2, 3.1);
        db.insert(3, 3.1);
        db.insert(4, 3.1);
        db.insert(5, 3.1);
        db.finish();
        println!("{:x?}", &db.bytes);
        assert_eq!(
            db.bytes,
            vec![
                0x01,                        // version 1
                0x00,                        // 1 second interval
                0x01,                        // int with factor 10^-1
                0b0110_0000 + (1 << 1),      // time interval changed
                0b1000_0000 + (31 << 1),     // varint: 31
                0b1000_0000 + (31 << 1) - 1, // varint: -31
                0x03,                        // 3 times the same value
            ]
        );
    }

    #[test]
    fn large_values() {
        let mut db = LitsDatabase::new(LitsTime::seconds(0), LitsValue::integer(0));
        db.insert(1, 75.0);
        db.insert(2, 2.0 * 75.0 + 32.0);
        db.finish();
        println!("{:x?}", &db.bytes);
        assert_eq!(
            db.bytes,
            vec![
                0x01,                             // version 1
                0x00,                             // 1 second interval
                0x00,                             // int with factor 10^0
                0b0110_0000 + (1 << 1),           // time interval changed
                0b1101_0110,                      // varint: 150 (part 1)
                0b0000_0010,                      // varint: 150 (part 2)
                0b1100_0000 + ((32 << 1) & 0x3F), // varint: 32 (part 1)
                0b0000_0000 + ((32 << 1) >> 6),   // varint: 32 (part 2)
            ]
        );
    }

    #[test]
    fn encode_decode() {
        let mut db = LitsDatabase::new(LitsTime::seconds(0), LitsValue::integer(-1));
        let data = vec![(1, 3.1), (2, 3.5), (3, 2.9), (7, 138723423424.1)];
        for (ts, val) in &data {
            db.insert(*ts, *val);
        }
        db.finish();

        println!("{:x?}", &db.bytes);

        let mut data_decoded: Vec<(i64, f32)> = Default::default();
        for (ts, val) in &db {
            data_decoded.push((ts, val));
        }
        assert_eq!(data, data_decoded);
    }
}
