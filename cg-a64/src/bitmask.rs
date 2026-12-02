//! Logical (bitmask) immediates (C4.1, "DecodeBitMasks" in the Arm ARM
//! pseudocode, J1).
//!
//! A bitmask immediate is an element of 2, 4, 8, 16, 32 or 64 bits holding
//! a run of 1..e-1 ones rotated right by 0..e-1, replicated to the register
//! width. It is encoded as `N:immr:imms`: `N:imms` gives the element size
//! (the position of the highest zero in `N:NOT(imms)`) and the run length
//! minus one; `immr` gives the rotation.

use crate::reg::Width;

fn mask(e: u32) -> u64 {
    if e == 64 { u64::MAX } else { (1 << e) - 1 }
}

/// Rotate the low `e` bits of `x` right by `r`.
fn ror(x: u64, r: u32, e: u32) -> u64 {
    if r == 0 {
        x
    } else {
        ((x >> r) | (x << (e - r))) & mask(e)
    }
}

/// `(N, immr, imms)` for `value` as a logical immediate of width `w`, or
/// `None` if it has no encoding. For `Width::W` the value must fit in 32
/// bits and `N` is always 0.
pub fn encode_bitmask(value: u64, w: Width) -> Option<(u32, u32, u32)> {
    let v = match w {
        Width::W => {
            if value >> 32 != 0 {
                return None;
            }
            value | (value << 32)
        }
        Width::X => value,
    };
    if v == 0 || v == u64::MAX {
        return None;
    }
    // The smallest element size the value repeats with.
    let mut e = 64;
    while e > 2 && v.rotate_right(e / 2) == v {
        e /= 2;
    }
    let elem = v & mask(e);
    let ones = elem.count_ones();
    let run = (1u64 << ones) - 1;
    let r = (0..e).find(|&r| ror(run, r, e) == elem)?;
    let n = (e == 64) as u32;
    let imms = ((!(e - 1) << 1) & 0x3f) | (ones - 1);
    Some((n, r, imms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_cases() {
        assert_eq!(encode_bitmask(1, Width::X), Some((1, 0, 0)));
        assert_eq!(encode_bitmask(0xff, Width::X), Some((1, 0, 7)));
        assert_eq!(encode_bitmask(1, Width::W), Some((0, 0, 0)));
        assert_eq!(encode_bitmask(0x8000_0000, Width::W), Some((0, 1, 0)));
        assert_eq!(
            encode_bitmask(0x5555_5555_5555_5555, Width::X),
            Some((0, 0, 0x3c))
        );
        assert_eq!(encode_bitmask(0xaaaa_aaaa, Width::W), Some((0, 1, 0x3c)));
        assert_eq!(encode_bitmask(0, Width::X), None);
        assert_eq!(encode_bitmask(u64::MAX, Width::X), None);
        assert_eq!(encode_bitmask(0xffff_ffff, Width::W), None);
        assert_eq!(encode_bitmask(0x1_0000_0000, Width::W), None);
        assert_eq!(encode_bitmask(5, Width::X), None);
    }
}
