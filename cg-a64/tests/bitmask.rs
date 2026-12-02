//! Logical immediates against the Arm ARM's DecodeBitMasks pseudocode, and
//! constant materialization against a model of MOVZ/MOVN/MOVK/ORR.

use cg_a64::alias::mov_imm;
use cg_a64::*;

/// DecodeBitMasks(N, imms, immr, immediate = TRUE) returning `wmask`,
/// written from the pseudocode (Arm ARM J1, aarch64/instrs/integer/bitmasks).
fn decode_bit_masks(n: u32, imms: u32, immr: u32, datasize: u32) -> Option<u64> {
    // len = HighestSetBit(N:NOT(imms)).
    let combined = (n << 6) | (!imms & 0x3f);
    if combined == 0 {
        return None;
    }
    let len = 31 - combined.leading_zeros();
    if len < 1 || (1 << len) > datasize {
        return None;
    }
    let levels = (1u32 << len) - 1;
    // immediate: all ones in the element is reserved.
    if imms & levels == levels {
        return None;
    }
    let s = imms & levels;
    let r = immr & levels;
    let esize = 1u32 << len;
    let emask = if esize == 64 {
        u64::MAX
    } else {
        (1u64 << esize) - 1
    };
    let welem = (1u64 << (s + 1)) - 1;
    let rot = if r == 0 {
        welem
    } else {
        ((welem >> r) | (welem << (esize - r))) & emask
    };
    let mut out = 0u64;
    let mut i = 0;
    while i < datasize {
        out |= rot << i;
        i += esize;
    }
    Some(out)
}

#[test]
fn every_bitmask_immediate_round_trips() {
    for (w, datasize, n_values, expect) in [
        (Width::X, 64, 0..=1u32, 5334),
        (Width::W, 32, 0..=0u32, 1302),
    ] {
        let mut count = 0;
        for n in n_values {
            for imms in 0..64 {
                for immr in 0..64 {
                    let Some(v) = decode_bit_masks(n, imms, immr, datasize) else {
                        continue;
                    };
                    let combined = (n << 6) | (!imms & 0x3f);
                    let esize = 1 << (31 - combined.leading_zeros());
                    if immr >= esize {
                        continue; // Same value as immr % esize.
                    }
                    count += 1;
                    assert_eq!(
                        encode_bitmask(v, w),
                        Some((n, immr, imms)),
                        "{v:#x} ({w:?})"
                    );
                    let i = Inst::LogicalImm {
                        op: LogicOp::Orr,
                        w,
                        rd: Reg::X0,
                        rn: Reg::ZR,
                        imm: v,
                    };
                    let word = encode(&i).unwrap();
                    assert_eq!((word >> 22) & 1, n);
                    assert_eq!((word >> 16) & 0x3f, immr);
                    assert_eq!((word >> 10) & 0x3f, imms);
                }
            }
        }
        assert_eq!(count, expect, "number of {datasize}-bit bitmask immediates");
    }
}

#[test]
fn non_bitmasks_are_rejected() {
    // Pseudo-random values: whatever the encoder accepts must decode back.
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    let mut accepted = 0;
    for _ in 0..200_000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        // Half random words, half replicated rotated runs with one bit
        // possibly flipped, so that both outcomes are common.
        let v = if x & 1 == 0 {
            x
        } else {
            let esize = 2u32 << ((x >> 1) % 6);
            let ones = 1 + ((x >> 4) as u32 % (esize - 1));
            let rot = (x >> 10) as u32 % esize;
            let run = (1u64 << ones) - 1;
            let elem = if rot == 0 {
                run
            } else {
                (run >> rot) | (run << (esize - rot))
            };
            let mut v = 0;
            for i in (0..64).step_by(esize as usize) {
                v |= (elem & (u64::MAX >> (64 - esize))) << i;
            }
            if (x >> 20) & 1 == 1 {
                v ^ 1 << ((x >> 24) & 63)
            } else {
                v
            }
        };
        if let Some((n, immr, imms)) = encode_bitmask(v, Width::X) {
            accepted += 1;
            assert_eq!(decode_bit_masks(n, imms, immr, 64), Some(v));
        }
        let v32 = v & 0xffff_ffff;
        if let Some((n, immr, imms)) = encode_bitmask(v32, Width::W) {
            assert_eq!(n, 0);
            assert_eq!(decode_bit_masks(n, imms, immr, 32), Some(v32));
        }
    }
    assert!(accepted > 20_000, "{accepted}");
}

/// Runs a mov_imm sequence on a model register.
fn run(seq: &[Inst], w: Width) -> u64 {
    let mask = if w == Width::W { 0xffff_ffff } else { u64::MAX };
    let mut r = 0xdead_beef_dead_beefu64;
    for i in seq {
        r = match *i {
            Inst::MoveWide { op, imm, shift, .. } => {
                let v = (imm as u64) << shift;
                match op {
                    MovOp::Movz => v,
                    MovOp::Movn => !v,
                    MovOp::Movk => (r & !(0xffff << shift)) | v,
                }
            }
            Inst::LogicalImm {
                op: LogicOp::Orr,
                rn: Reg::ZR,
                imm,
                ..
            } => imm,
            ref other => panic!("unexpected {other:?}"),
        } & mask;
        encode(i).unwrap();
    }
    r
}

#[test]
fn mov_imm_materializes_every_value() {
    let mut values = vec![
        0u64,
        1,
        0xffff,
        0x1_0000,
        0xffff_ffff,
        0xffff_0000,
        0x1234_5678,
        0x8000_0000_0000_0000,
        u64::MAX,
        u64::MAX - 1,
        0xffff_ffff_ffff_0000,
        0x1234_5678_9abc_def0,
        0xffff_1234_ffff_5678,
        0x5555_5555_5555_5555,
        0x0000_ffff_0000_ffff,
        0xfedc_ffff_ffff_ffff,
    ];
    let mut x = 0x2545_f491_4f6c_dd1du64;
    for _ in 0..20_000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        // Zero or fill some halfwords so MOVN and short sequences are tested.
        let mut v = x;
        for h in 0..4 {
            match (x >> (60 - 2 * h)) & 3 {
                0 => v &= !(0xffff << (16 * h)),
                1 => v |= 0xffff << (16 * h),
                _ => {}
            }
        }
        values.push(v);
    }
    for &v in &values {
        let seq = mov_imm(Width::X, Reg::X3, v).unwrap();
        assert!((1..=4).contains(&seq.len()), "{v:#x}: {seq:?}");
        assert_eq!(run(&seq, Width::X), v, "{v:#x}: {seq:?}");
        let v32 = v & 0xffff_ffff;
        let seq = mov_imm(Width::W, Reg::X3, v32).unwrap();
        assert!((1..=2).contains(&seq.len()), "{v32:#x}: {seq:?}");
        assert_eq!(run(&seq, Width::W), v32, "{v32:#x}: {seq:?}");
    }
    // Lengths of the shortest sequences.
    let len = |v| mov_imm(Width::X, Reg::X0, v).unwrap().len();
    assert_eq!(len(0), 1);
    assert_eq!(len(u64::MAX), 1);
    assert_eq!(len(0xffff_ffff_ffff_1234), 1);
    assert_eq!(len(0x5555_5555_5555_5555), 1);
    assert_eq!(len(0x1234_5678_9abc_def0), 4);
    assert_eq!(len(0xffff_1234_ffff_5678), 2);
}
