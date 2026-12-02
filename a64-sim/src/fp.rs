//! Scalar floating point (Arm ARM DDI 0487, C4.1.96 "Data Processing --
//! Scalar Floating-Point and Advanced SIMD"): single and double precision
//! only, no half precision, no vector (Advanced SIMD) forms and no FP loads
//! or stores. Every other word in this space stops with
//! [`Trap::Unsupported`].
//!
//! Arithmetic follows the Arm ARM pseudocode with FPCR at its Linux reset
//! value (round to nearest even, no flush to zero, no default-NaN mode):
//! NaN operands propagate (a signaling NaN quieted, the first operand
//! first), an invalid operation gives the default NaN, and float -> integer
//! conversions round toward zero and saturate, NaN giving 0. Exception
//! flags (FPSR) are not modeled. The host computes the IEEE result of each
//! operation (Rust's `f32`/`f64` round to nearest even); the NaN rules
//! above are applied here, so a host's own NaN choice never shows.

use crate::Machine;
use crate::exec::Trap;

type R<T = ()> = Result<T, Trap>;

#[inline]
fn bits(w: u32, hi: u32, lo: u32) -> u32 {
    (w >> lo) & ((1u32 << (hi - lo + 1)) - 1)
}

/// Single or double precision, from the `ftype` field.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ty {
    S,
    D,
}

fn ftype(w: u32) -> R<Ty> {
    match bits(w, 23, 22) {
        0 => Ok(Ty::S),
        1 => Ok(Ty::D),
        _ => Err(Trap::Unsupported), // half precision, reserved
    }
}

fn is_nan(t: Ty, v: u64) -> bool {
    match t {
        Ty::S => f32::from_bits(v as u32).is_nan(),
        Ty::D => f64::from_bits(v).is_nan(),
    }
}

/// A signaling NaN: the top fraction bit clear.
fn is_snan(t: Ty, v: u64) -> bool {
    is_nan(t, v)
        && match t {
            Ty::S => v & (1 << 22) == 0,
            Ty::D => v & (1 << 51) == 0,
        }
}

fn quiet(t: Ty, v: u64) -> u64 {
    match t {
        Ty::S => v | 1 << 22,
        Ty::D => v | 1 << 51,
    }
}

fn default_nan(t: Ty) -> u64 {
    match t {
        Ty::S => 0x7FC0_0000,
        Ty::D => 0x7FF8_0000_0000_0000,
    }
}

/// FPProcessNaNs: the NaN result when an operand is a NaN.
fn process_nans(t: Ty, ops: &[u64]) -> Option<u64> {
    if let Some(&s) = ops.iter().find(|&&v| is_snan(t, v)) {
        return Some(quiet(t, s));
    }
    ops.iter().find(|&&v| is_nan(t, v)).copied()
}

/// The host's result, with a NaN result replaced by the default NaN (no
/// operand was a NaN, so it came from an invalid operation).
fn fix(t: Ty, v: u64) -> u64 {
    if is_nan(t, v) { default_nan(t) } else { v }
}

fn binop(t: Ty, opcode: u32, a: u64, b: u64) -> R<u64> {
    if opcode > 3 && opcode != 8 {
        return Err(Trap::Unsupported); // FMAX, FMIN, FMAXNM, FMINNM
    }
    if let Some(n) = process_nans(t, &[a, b]) {
        return Ok(n);
    }
    macro_rules! op {
        ($ty:ty, $a:expr, $b:expr) => {{
            let (x, y) = (<$ty>::from_bits($a as _), <$ty>::from_bits($b as _));
            let r = match opcode {
                0 => x * y,
                1 => x / y,
                2 => x + y,
                3 => x - y,
                8 => x * y, // FNMUL: negated below
                _ => x * y,
            };
            r.to_bits() as u64
        }};
    }
    let r = match t {
        Ty::S => op!(f32, a, b),
        Ty::D => op!(f64, a, b),
    };
    Ok(fix(t, r))
}

fn sign_bit(t: Ty) -> u64 {
    match t {
        Ty::S => 1 << 31,
        Ty::D => 1 << 63,
    }
}

/// FP data-processing (2 source); FNMUL negates the product, a NaN too.
fn dp2(t: Ty, opcode: u32, a: u64, b: u64) -> R<u64> {
    if opcode == 8 {
        return Ok(binop(t, 0, a, b)? ^ sign_bit(t));
    }
    binop(t, opcode, a, b)
}

/// FPCompare: NZCV.
fn compare(t: Ty, a: u64, b: u64) -> [bool; 4] {
    let ord = match t {
        Ty::S => f32::from_bits(a as u32).partial_cmp(&f32::from_bits(b as u32)),
        Ty::D => f64::from_bits(a).partial_cmp(&f64::from_bits(b)),
    };
    match ord {
        Some(std::cmp::Ordering::Equal) => [false, true, true, false],
        Some(std::cmp::Ordering::Less) => [true, false, false, false],
        Some(std::cmp::Ordering::Greater) => [false, false, true, false],
        None => [false, false, true, true],
    }
}

/// FCVT between single and double precision.
fn convert(from: Ty, v: u64) -> u64 {
    match from {
        Ty::S => {
            let x = v as u32;
            if f32::from_bits(x).is_nan() {
                // Sign, quiet, and the fraction moved to the top.
                let sign = ((x >> 31) as u64) << 63;
                sign | 0x7FF8_0000_0000_0000 | ((x as u64 & 0x3F_FFFF) << 29)
            } else {
                (f32::from_bits(x) as f64).to_bits()
            }
        }
        Ty::D => {
            if f64::from_bits(v).is_nan() {
                let sign = ((v >> 63) as u32) << 31;
                (sign | 0x7FC0_0000 | ((v >> 29) as u32 & 0x3F_FFFF)) as u64
            } else {
                (f64::from_bits(v) as f32).to_bits() as u64
            }
        }
    }
}

impl Machine {
    /// S or D register `n` (the low bits of V`n`).
    fn rv(&self, t: Ty, n: u32) -> u64 {
        let v = self.vreg[n as usize];
        match t {
            Ty::S => v & 0xFFFF_FFFF,
            Ty::D => v,
        }
    }

    /// Writes S or D register `n`; the rest of V`n` is zeroed.
    fn wv(&mut self, t: Ty, n: u32, v: u64) {
        self.vreg[n as usize] = match t {
            Ty::S => v & 0xFFFF_FFFF,
            Ty::D => v,
        };
    }

    /// The scalar FP group: `w` has bits 28..25 = x111.
    pub(crate) fn fp(&mut self, w: u32) -> R {
        // Scalar FP: M = 0, S = 0, bits 28..24 = 11110, bit 21 = 1.
        if bits(w, 30, 29) != 0 || bits(w, 28, 24) != 0b11110 || bits(w, 21, 21) != 1 {
            return Err(Trap::Unsupported);
        }
        let rd = bits(w, 4, 0);
        let rn = bits(w, 9, 5);
        let rm = bits(w, 20, 16);
        let sf = bits(w, 31, 31) == 1;
        match bits(w, 11, 10) {
            // Data-processing (2 source)
            0b10 => {
                if sf {
                    return Err(Trap::Unsupported);
                }
                let t = ftype(w)?;
                let r = dp2(t, bits(w, 15, 12), self.rv(t, rn), self.rv(t, rm))?;
                self.wv(t, rd, r);
            }
            // Conditional select
            0b11 => {
                if sf {
                    return Err(Trap::Unsupported);
                }
                let t = ftype(w)?;
                let v = if self.cond(bits(w, 15, 12)) {
                    self.rv(t, rn)
                } else {
                    self.rv(t, rm)
                };
                self.wv(t, rd, v);
            }
            // Conditional compare (bits 11..10 = 01): not supported.
            0b01 => return Err(Trap::Unsupported),
            _ => match bits(w, 15, 10) {
                // Compare: op 00, opcode2 bits 2..0 zero.
                0b001000 => {
                    if sf || bits(w, 2, 0) != 0 {
                        return Err(Trap::Unsupported);
                    }
                    let t = ftype(w)?;
                    let a = self.rv(t, rn);
                    // opcode2 bit 3: compare with +0.0 (Rm must be 0);
                    // bit 4 (FCMPE) only changes the exception flags.
                    let b = if bits(w, 3, 3) == 1 {
                        if rm != 0 {
                            return Err(Trap::Unsupported);
                        }
                        0
                    } else {
                        self.rv(t, rm)
                    };
                    let [n, z, c, v] = compare(t, a, b);
                    self.n = n;
                    self.z = z;
                    self.c = c;
                    self.v = v;
                }
                // Data-processing (1 source): bits 14..10 = 10000.
                0b010000 | 0b110000 => {
                    if sf || bits(w, 20, 20) != 0 {
                        return Err(Trap::Unsupported);
                    }
                    let t = ftype(w)?;
                    let a = self.rv(t, rn);
                    match bits(w, 20, 15) {
                        0 => self.wv(t, rd, a), // FMOV
                        1 => {
                            // FABS
                            self.wv(t, rd, a & !sign_bit(t));
                        }
                        2 => {
                            // FNEG
                            self.wv(t, rd, a ^ sign_bit(t));
                        }
                        3 => {
                            // FSQRT
                            let r = match process_nans(t, &[a]) {
                                Some(n) => n,
                                None => fix(
                                    t,
                                    match t {
                                        Ty::S => f32::from_bits(a as u32).sqrt().to_bits() as u64,
                                        Ty::D => f64::from_bits(a).sqrt().to_bits(),
                                    },
                                ),
                            };
                            self.wv(t, rd, r);
                        }
                        // FCVT to single (4) or double (5) from the other.
                        4 if t == Ty::D => self.wv(Ty::S, rd, convert(Ty::D, a)),
                        5 if t == Ty::S => self.wv(Ty::D, rd, convert(Ty::S, a)),
                        _ => return Err(Trap::Unsupported),
                    }
                }
                // Conversion between FP and integer: bits 15..10 = 000000.
                0b000000 => self.fp_int(w, sf, rd, rn)?,
                _ => return Err(Trap::Unsupported),
            },
        }
        Ok(())
    }

    /// SCVTF, UCVTF, FCVTZS, FCVTZU and FMOV (general).
    fn fp_int(&mut self, w: u32, sf: bool, rd: u32, rn: u32) -> R {
        let t = ftype(w)?;
        let rmode = bits(w, 20, 19);
        let opcode = bits(w, 18, 16);
        match (rmode, opcode) {
            // SCVTF, UCVTF
            (0, 2) | (0, 3) => {
                let x = if sf {
                    self.x_or_zr(rn)
                } else {
                    self.x_or_zr(rn) & 0xFFFF_FFFF
                };
                // The exact integer, rounded once (Rust's int -> float casts
                // round to nearest even).
                let i: i128 = match (sf, opcode == 2) {
                    (true, true) => x as i64 as i128,
                    (false, true) => x as u32 as i32 as i128,
                    _ => x as i128,
                };
                let r = match t {
                    Ty::D => (i as f64).to_bits(),
                    Ty::S => (i as f32).to_bits() as u64,
                };
                self.wv(t, rd, r);
            }
            // FCVTZS, FCVTZU: Rust's float -> int casts truncate, saturate and map NaN to 0.
            (3, 0) | (3, 1) => {
                let a = self.rv(t, rn);
                let f = match t {
                    Ty::S => f32::from_bits(a as u32) as f64,
                    Ty::D => f64::from_bits(a),
                };
                let r = match (sf, opcode == 0) {
                    (true, true) => f as i64 as u64,
                    (true, false) => f as u64,
                    (false, true) => f as i32 as u32 as u64,
                    (false, false) => f as u32 as u64,
                };
                self.set_x(rd, r);
            }
            // FMOV wd, sn / xd, dn
            (0, 6) if sf == (t == Ty::D) => {
                let v = self.rv(t, rn);
                self.set_x(rd, v);
            }
            // FMOV sd, wn / dd, xn
            (0, 7) if sf == (t == Ty::D) => {
                let v = self.x_or_zr(rn);
                self.wv(t, rd, v);
            }
            _ => return Err(Trap::Unsupported),
        }
        Ok(())
    }

    fn x_or_zr(&self, r: u32) -> u64 {
        if r == 31 { 0 } else { self.x[r as usize] }
    }

    fn set_x(&mut self, r: u32, v: u64) {
        if r != 31 {
            self.x[r as usize] = v;
        }
    }
}
