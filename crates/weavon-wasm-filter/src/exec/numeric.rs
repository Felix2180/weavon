//! The numeric instructions of the interpreter.

use super::{Instance, trap};
use crate::decode::Res;

impl Instance<'_> {
    #[inline]
    pub(super) fn numeric(&mut self, op: u8) -> Res<()> {
        match op {
            0x45 => {
                let a = self.pop32();
                self.push_bool(a == 0);
            }
            0x46..=0x4F => {
                let b = self.pop32();
                let a = self.pop32();
                self.push_bool(compare_int(op - 0x46, u64::from(a), u64::from(b), 32));
            }
            0x50 => {
                let a = self.pop();
                self.push_bool(a == 0);
            }
            0x51..=0x5A => {
                let b = self.pop();
                let a = self.pop();
                self.push_bool(compare_int(op - 0x51, a, b, 64));
            }
            0x5B..=0x66 => {
                let b = self.pop();
                let a = self.pop();
                let (a, b) = if op <= 0x60 {
                    (f64::from(f32_of(a)), f64::from(f32_of(b)))
                } else {
                    (f64::from_bits(a), f64::from_bits(b))
                };
                let kind = if op <= 0x60 { op - 0x5B } else { op - 0x61 };
                self.push_bool(match kind {
                    0 => a == b,
                    1 => a != b,
                    2 => a < b,
                    3 => a > b,
                    4 => a <= b,
                    _ => a >= b,
                });
            }
            0x67..=0x69 => {
                let a = self.pop32();
                self.push(u64::from(match op {
                    0x67 => a.leading_zeros(),
                    0x68 => a.trailing_zeros(),
                    _ => a.count_ones(),
                }));
            }
            0x6A..=0x78 => {
                let b = self.pop32();
                let a = self.pop32();
                let value = int_binary(op - 0x6A, u64::from(a), u64::from(b), 32)?;
                self.push(value);
            }
            0x79..=0x7B => {
                let a = self.pop();
                self.push(u64::from(match op {
                    0x79 => a.leading_zeros(),
                    0x7A => a.trailing_zeros(),
                    _ => a.count_ones(),
                }));
            }
            0x7C..=0x8A => {
                let b = self.pop();
                let a = self.pop();
                let value = int_binary(op - 0x7C, a, b, 64)?;
                self.push(value);
            }
            0x8B..=0xA6 => {
                let single = op <= 0x98;
                let kind = if single { op - 0x8B } else { op - 0x99 };
                let sign = if single { 1u64 << 31 } else { 1u64 << 63 };
                let as_f64 = |bits: u64| {
                    if single {
                        f64::from(f32_of(bits))
                    } else {
                        f64::from_bits(bits)
                    }
                };
                let value = if kind < 7 {
                    let a = self.pop();
                    match kind {
                        0 => a & !sign,
                        1 => a ^ sign,
                        _ => float_unary(kind, as_f64(a)),
                    }
                } else {
                    let b = self.pop();
                    let a = self.pop();
                    match kind {
                        13 => (a & !sign) | (b & sign),
                        _ => float_binary(kind, as_f64(a), as_f64(b)),
                    }
                };
                // An `f64` result of an `f32` operation rounds back to `f32`.
                let value = if single && !matches!(kind, 0 | 1 | 13) {
                    u64::from((f64::from_bits(value) as f32).to_bits())
                } else {
                    value
                };
                self.push(value);
            }
            0xA7 => {
                let a = self.pop();
                self.push(a & 0xFFFF_FFFF);
            }
            0xA8..=0xB1 => {
                let a = self.pop();
                let index = op - 0xA8;
                // The order: i32 from f32 (s, u), i32 from f64, i64 from i32
                // (extend s, u), i64 from f32, i64 from f64.
                let value = match index {
                    4 => a as u32 as i32 as i64 as u64,
                    5 => a & 0xFFFF_FFFF,
                    _ => {
                        let from_f32 = matches!(index, 0 | 1 | 6 | 7);
                        let x = if from_f32 {
                            f64::from(f32_of(a))
                        } else {
                            f64::from_bits(a)
                        };
                        trunc(x, index.is_multiple_of(2), index >= 6)?
                    }
                };
                self.push(value);
            }
            0xB2..=0xBB => {
                let a = self.pop();
                let value = match op {
                    0xB2 => u64::from((a as u32 as i32 as f32).to_bits()),
                    0xB3 => u64::from((a as u32 as f32).to_bits()),
                    0xB4 => u64::from((a as i64 as f32).to_bits()),
                    0xB5 => u64::from((a as f32).to_bits()),
                    0xB6 => u64::from((f64::from_bits(a) as f32).to_bits()),
                    0xB7 => f64::from(a as u32 as i32).to_bits(),
                    0xB8 => f64::from(a as u32).to_bits(),
                    0xB9 => (a as i64 as f64).to_bits(),
                    0xBA => (a as f64).to_bits(),
                    _ => f64::from(f32_of(a)).to_bits(),
                };
                self.push(value);
            }
            // The reinterpret operations keep the bits.
            0xBC..=0xBF => {}
            0xC0 => {
                let a = self.pop();
                self.push(u64::from(a as i8 as i32 as u32));
            }
            0xC1 => {
                let a = self.pop();
                self.push(u64::from(a as i16 as i32 as u32));
            }
            0xC2 => {
                let a = self.pop();
                self.push(a as i8 as i64 as u64);
            }
            0xC3 => {
                let a = self.pop();
                self.push(a as i16 as i64 as u64);
            }
            0xC4 => {
                let a = self.pop();
                self.push(a as i32 as i64 as u64);
            }
            0xD1 => {
                let a = self.pop();
                self.push_bool(a == 0);
            }
            _ => return Err(trap("unknown operation")),
        }
        Ok(())
    }

    #[inline]
    pub(super) fn trunc_sat(&mut self, sub: u8) {
        let a = self.pop();
        let x = if matches!(sub, 0 | 1 | 4 | 5) {
            f64::from(f32_of(a))
        } else {
            f64::from_bits(a)
        };
        // `as` saturates and gives 0 for NaN.
        self.push(match sub {
            0 | 2 => u64::from(x as i32 as u32),
            1 | 3 => u64::from(x as u32),
            4 | 6 => x as i64 as u64,
            _ => x as u64,
        });
    }
}

fn f32_of(bits: u64) -> f32 {
    f32::from_bits(bits as u32)
}

/// The integer comparisons in opcode order: eq, ne, lt_s, lt_u, gt_s, gt_u,
/// le_s, le_u, ge_s, ge_u.
fn compare_int(kind: u8, a: u64, b: u64, bits: u32) -> bool {
    let shift = 64 - bits;
    let (sa, sb) = (
        ((a << shift) as i64) >> shift,
        ((b << shift) as i64) >> shift,
    );
    match kind {
        0 => a == b,
        1 => a != b,
        2 => sa < sb,
        3 => a < b,
        4 => sa > sb,
        5 => a > b,
        6 => sa <= sb,
        7 => a <= b,
        8 => sa >= sb,
        _ => a >= b,
    }
}

/// The integer binary operations in opcode order: add, sub, mul, div_s,
/// div_u, rem_s, rem_u, and, or, xor, shl, shr_s, shr_u, rotl, rotr. The
/// operands of a 32-bit operation have zero upper bits.
fn int_binary(kind: u8, a: u64, b: u64, bits: u32) -> Res<u64> {
    let mask = if bits == 32 { 0xFFFF_FFFF } else { u64::MAX };
    let shift = 64 - bits;
    let sa = ((a << shift) as i64) >> shift;
    let sb = ((b << shift) as i64) >> shift;
    let amount = (b as u32) & (bits - 1);
    if matches!(kind, 3..=6) && b == 0 {
        return Err(trap("integer divide by zero"));
    }
    let value = match kind {
        0 => a.wrapping_add(b),
        1 => a.wrapping_sub(b),
        2 => a.wrapping_mul(b),
        3 => {
            if sb == -1 && sa == i64::MIN >> shift {
                return Err(trap("integer overflow"));
            }
            (sa / sb) as u64
        }
        4 => a / b,
        5 => sa.wrapping_rem(sb) as u64,
        6 => a % b,
        7 => a & b,
        8 => a | b,
        9 => a ^ b,
        10 => a << amount,
        11 => (sa >> amount) as u64,
        12 => a >> amount,
        13 | 14 => {
            let amount = if kind == 13 {
                amount
            } else {
                (bits - amount) % bits
            };
            if bits == 32 {
                u64::from((a as u32).rotate_left(amount))
            } else {
                a.rotate_left(amount)
            }
        }
        _ => return Err(trap("unknown operation")),
    };
    Ok(value & mask)
}

/// The float unary operations after abs and neg: ceil, floor, trunc,
/// nearest, sqrt. The result is `f64` bits.
fn float_unary(kind: u8, x: f64) -> u64 {
    match kind {
        2 => x.ceil(),
        3 => x.floor(),
        4 => x.trunc(),
        5 => x.round_ties_even(),
        _ => x.sqrt(),
    }
    .to_bits()
}

/// The float binary operations: add, sub, mul, div, min, max. The result is
/// `f64` bits. Both operations are exact for `f32` operands rounded back.
fn float_binary(kind: u8, a: f64, b: f64) -> u64 {
    match kind {
        7 => a + b,
        8 => a - b,
        9 => a * b,
        10 => a / b,
        _ if a.is_nan() || b.is_nan() => f64::NAN,
        11 if a == b => {
            if a.is_sign_negative() {
                a
            } else {
                b
            }
        }
        11 => a.min(b),
        _ if a == b => {
            if a.is_sign_positive() {
                a
            } else {
                b
            }
        }
        _ => a.max(b),
    }
    .to_bits()
}

/// The trapping float-to-integer conversion.
fn trunc(x: f64, signed: bool, wide: bool) -> Res<u64> {
    if x.is_nan() {
        return Err(trap("invalid conversion to integer"));
    }
    let t = x.trunc();
    let in_range = match (signed, wide) {
        (true, false) => (-2_147_483_648.0..=2_147_483_647.0).contains(&t),
        (false, false) => (0.0..=4_294_967_295.0).contains(&t),
        (true, true) => (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&t),
        (false, true) => (0.0..18_446_744_073_709_551_616.0).contains(&t),
    };
    if !in_range {
        return Err(trap("integer overflow"));
    }
    Ok(match (signed, wide) {
        (true, false) => u64::from(t as i32 as u32),
        (false, false) => u64::from(t as u32),
        (true, true) => t as i64 as u64,
        (false, true) => t as u64,
    })
}
