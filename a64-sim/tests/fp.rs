//! Scalar floating point: hand-encoded words (C4.1.96), with expected
//! results worked out from IEEE 754 and the Arm ARM pseudocode
//! (FPProcessNaNs, FPConvertNaN, FPCompare, FPToFixed) by hand.

mod common;
use a64_sim::Stop;
use common::*;

// Encoders, from the encoding diagrams; `t` is ftype (0 single, 1 double).
/// opcode: 0 FMUL, 1 FDIV, 2 FADD, 3 FSUB, 4 FMAX, 8 FNMUL.
fn fdp2(t: u32, opcode: u32, rd: u32, rn: u32, rm: u32) -> u32 {
    0x1E20_0800 | t << 22 | rm << 16 | opcode << 12 | rn << 5 | rd
}
/// opcode: 0 FMOV, 1 FABS, 2 FNEG, 3 FSQRT, 4 FCVT to single, 5 to double.
fn fdp1(t: u32, opcode: u32, rd: u32, rn: u32) -> u32 {
    0x1E20_4000 | t << 22 | opcode << 15 | rn << 5 | rd
}
fn fcmp(t: u32, rn: u32, rm: u32, zero: bool, e: bool) -> u32 {
    0x1E20_2000 | t << 22 | rm << 16 | rn << 5 | b(e) << 4 | b(zero) << 3
}
fn fcsel(t: u32, rd: u32, rn: u32, rm: u32, cond: u32) -> u32 {
    0x1E20_0C00 | t << 22 | rm << 16 | cond << 12 | rn << 5 | rd
}
/// (rmode, opcode): (0, 2) SCVTF, (0, 3) UCVTF, (3, 0) FCVTZS, (3, 1)
/// FCVTZU, (0, 6) FMOV to general, (0, 7) FMOV from general.
fn fint(sf: bool, t: u32, rmode: u32, opcode: u32, rd: u32, rn: u32) -> u32 {
    b(sf) << 31 | 0x1E20_0000 | t << 22 | rmode << 19 | opcode << 16 | rn << 5 | rd
}

const T: bool = true;
const F: bool = false;
const S: u32 = 0;
const D: u32 = 1;

/// Runs `words` with general and FP registers preset.
fn run(words: &[u32], xs: &[(usize, u64)], vs: &[(usize, u64)]) -> a64_sim::Machine {
    let mut m = machine(words);
    for &(r, v) in xs {
        m.x[r] = v;
    }
    for &(r, v) in vs {
        m.vreg[r] = v;
    }
    let stop = m.run(1000);
    let end = CODE + 4 * words.len() as u64;
    assert_eq!(stop, Stop::Breakpoint { pc: end, imm: 0 }, "{stop}");
    m
}

fn d(x: f64) -> u64 {
    x.to_bits()
}
fn s(x: f32) -> u64 {
    x.to_bits() as u64
}

/// The encoders against words from a GNU assembler.
#[test]
fn encoders_match_known_words() {
    let known: &[(u32, u32, &str)] = &[
        (fdp2(D, 2, 0, 1, 2), 0x1E62_2820, "fadd d0, d1, d2"),
        (fdp2(S, 0, 0, 1, 2), 0x1E22_0820, "fmul s0, s1, s2"),
        (fdp1(D, 2, 0, 1), 0x1E61_4020, "fneg d0, d1"),
        (fdp1(D, 3, 0, 1), 0x1E61_C020, "fsqrt d0, d1"),
        (fdp1(S, 5, 0, 0), 0x1E22_C000, "fcvt d0, s0"),
        (fcmp(D, 0, 1, F, F), 0x1E61_2000, "fcmp d0, d1"),
        (fcmp(S, 0, 0, T, F), 0x1E20_2008, "fcmp s0, #0.0"),
        (fcsel(D, 0, 1, 2, 0), 0x1E62_0C20, "fcsel d0, d1, d2, eq"),
        (fint(T, D, 0, 2, 0, 0), 0x9E62_0000, "scvtf d0, x0"),
        (fint(F, S, 0, 3, 0, 0), 0x1E23_0000, "ucvtf s0, w0"),
        (fint(T, D, 3, 0, 0, 0), 0x9E78_0000, "fcvtzs x0, d0"),
        (fint(F, S, 3, 1, 0, 0), 0x1E39_0000, "fcvtzu w0, s0"),
        (fint(T, D, 0, 7, 0, 0), 0x9E67_0000, "fmov d0, x0"),
        (fint(T, D, 0, 6, 0, 0), 0x9E66_0000, "fmov x0, d0"),
    ];
    for &(got, want, asm) in known {
        assert_eq!(got, want, "{asm}: {got:#010x} != {want:#010x}");
    }
}

#[test]
fn arithmetic_rounds_to_nearest_even() {
    let m = run(
        &[
            fdp2(D, 2, 0, 1, 2), // d0 = 1.5 + 2.25
            fdp2(S, 1, 3, 4, 5), // s3 = 1 / 3
            fdp2(D, 3, 6, 1, 2), // d6 = 1.5 - 2.25
            fdp2(S, 0, 7, 4, 5), // s7 = 1 * 3
            fdp2(D, 8, 8, 1, 2), // d8 = -(1.5 * 2.25)
        ],
        &[],
        &[(1, d(1.5)), (2, d(2.25)), (4, s(1.0)), (5, s(3.0))],
    );
    assert_eq!(m.vreg[0], d(3.75));
    assert_eq!(m.vreg[3], 0x3EAA_AAAB); // 0.333... rounded up in the last place
    assert_eq!(m.vreg[6], d(-0.75));
    assert_eq!(m.vreg[7], s(3.0));
    assert_eq!(m.vreg[8], d(-3.375));
}

#[test]
fn nans_propagate_as_the_arm_arm_says() {
    let q1 = 0x7FF8_0000_0000_0001; // quiet
    let q2 = 0xFFF8_0000_0000_0002; // quiet, negative
    let sn = 0x7FF0_0000_0000_0007; // signaling
    let m = run(
        &[
            fdp2(D, 2, 0, 1, 3),    // qNaN + 1: the qNaN
            fdp2(D, 2, 4, 3, 1),    // 1 + qNaN: the qNaN
            fdp2(D, 2, 5, 1, 2),    // two qNaNs: the first
            fdp2(D, 2, 6, 1, 7),    // qNaN + sNaN: the sNaN, quieted
            fdp2(D, 3, 8, 9, 9),    // inf - inf: the default NaN
            fdp2(S, 1, 10, 11, 11), // 0 / 0: the default NaN
            fdp2(D, 8, 12, 1, 3),   // FNMUL of a qNaN: negated
            fdp1(D, 3, 13, 14),     // sqrt(-1): the default NaN
            fdp1(D, 2, 15, 1),      // FNEG of a NaN: only the sign
        ],
        &[],
        &[
            (1, q1),
            (2, q2),
            (3, d(1.0)),
            (7, sn),
            (9, d(f64::INFINITY)),
            (11, s(0.0)),
            (14, d(-1.0)),
        ],
    );
    assert_eq!(m.vreg[0], q1);
    assert_eq!(m.vreg[4], q1);
    assert_eq!(m.vreg[5], q1);
    assert_eq!(m.vreg[6], 0x7FF8_0000_0000_0007);
    assert_eq!(m.vreg[8], 0x7FF8_0000_0000_0000);
    assert_eq!(m.vreg[10], 0x7FC0_0000);
    assert_eq!(m.vreg[12], 0xFFF8_0000_0000_0001);
    assert_eq!(m.vreg[13], 0x7FF8_0000_0000_0000);
    assert_eq!(m.vreg[15], 0xFFF8_0000_0000_0001);
}

#[test]
fn compare_sets_nzcv() {
    // (a, b, NZCV): equal 0110, less 1000, greater 0010, unordered 0011.
    let cases: &[(f64, f64, [bool; 4])] = &[
        (1.0, 1.0, [F, T, T, F]),
        (-0.0, 0.0, [F, T, T, F]),
        (1.0, 2.0, [T, F, F, F]),
        (2.0, 1.0, [F, F, T, F]),
        (f64::NAN, 1.0, [F, F, T, T]),
        (f64::NEG_INFINITY, f64::INFINITY, [T, F, F, F]),
    ];
    for &(a, bv, want) in cases {
        for e in [F, T] {
            let m = run(&[fcmp(D, 0, 1, F, e)], &[], &[(0, d(a)), (1, d(bv))]);
            assert_eq!(m.nzcv(), want, "fcmp{} {a} {bv}", if e { "e" } else { "" });
        }
        let m = run(
            &[fcmp(S, 0, 1, F, F)],
            &[],
            &[(0, s(a as f32)), (1, s(bv as f32))],
        );
        assert_eq!(m.nzcv(), want, "fcmp s {a} {bv}");
    }
    // With #0.0: -0.0 equals it.
    let m = run(&[fcmp(D, 0, 0, T, F)], &[], &[(0, d(-0.0))]);
    assert_eq!(m.nzcv(), [F, T, T, F]);
    // FCSEL picks by the flags: 1 < 2 is MI (cond 4).
    let m = run(
        &[
            fcmp(D, 1, 2, F, F),
            fcsel(D, 0, 1, 2, 4),
            fcsel(D, 3, 1, 2, 0),
        ],
        &[],
        &[(1, d(1.0)), (2, d(2.0))],
    );
    assert_eq!(m.vreg[0], d(1.0));
    assert_eq!(m.vreg[3], d(2.0));
}

#[test]
fn precision_conversion() {
    let m = run(
        &[
            fdp1(D, 4, 0, 1), // fcvt s0, d1: 0.1
            fdp1(D, 4, 2, 3), // fcvt s2, d3: a signaling NaN, quieted
            fdp1(S, 5, 4, 5), // fcvt d4, s5: 1.5
            fdp1(S, 5, 6, 7), // fcvt d6, s7: signaling NaN, payload moves up
            fdp1(D, 4, 8, 9), // fcvt s8, d9: overflows to infinity
        ],
        &[],
        &[
            (1, d(0.1)),
            (3, 0xFFF0_0000_0000_0001),
            (5, s(1.5)),
            (7, 0x7F80_0001),
            (9, d(1e300)),
        ],
    );
    assert_eq!(m.vreg[0], 0x3DCC_CCCD);
    assert_eq!(m.vreg[2], 0xFFC0_0000);
    assert_eq!(m.vreg[4], d(1.5));
    assert_eq!(m.vreg[6], 0x7FF8_0000_2000_0000);
    assert_eq!(m.vreg[8], s(f32::INFINITY));
}

#[test]
fn integer_to_float_rounds_once() {
    let m = run(
        &[
            fint(T, D, 0, 2, 0, 0), // scvtf d0, x0 (-1)
            fint(T, D, 0, 3, 1, 1), // ucvtf d1, x1 (u64::MAX)
            fint(F, S, 0, 3, 2, 2), // ucvtf s2, w2 (u32::MAX; the upper half ignored)
            fint(T, S, 0, 2, 3, 3), // scvtf s3, x3 (2^24 + 1: a tie, to even)
            fint(T, S, 0, 2, 4, 4), // scvtf s4, x4 (2^24 + 3: a tie, to even)
            fint(F, D, 0, 2, 5, 5), // scvtf d5, w5 (-2^31)
        ],
        &[
            (0, u64::MAX),
            (1, u64::MAX),
            (2, 0x1234_5678_FFFF_FFFF),
            (3, 0x100_0001),
            (4, 0x100_0003),
            (5, 0x8000_0000),
        ],
        &[],
    );
    assert_eq!(m.vreg[0], d(-1.0));
    assert_eq!(m.vreg[1], 0x43F0_0000_0000_0000); // 2^64
    assert_eq!(m.vreg[2], 0x4F80_0000); // 2^32
    assert_eq!(m.vreg[3], 0x4B80_0000); // 2^24
    assert_eq!(m.vreg[4], 0x4B80_0002); // 2^24 + 4
    assert_eq!(m.vreg[5], d(-2147483648.0));
}

#[test]
fn float_to_integer_truncates_and_saturates() {
    let cases: &[(bool, u32, u32, u64, u64)] = &[
        // (sf, ftype, opcode (0 signed, 1 unsigned), input bits, result)
        (T, D, 0, d(-3.9), (-3i64) as u64),
        (T, D, 0, d(1e300), i64::MAX as u64),
        (T, D, 0, d(-1e300), i64::MIN as u64),
        (T, D, 0, d(f64::NAN), 0),
        (T, D, 1, d(-1.0), 0),
        (T, D, 1, d(18446744073709551616.0), u64::MAX),
        (T, D, 1, d(9007199254740993.0), 9007199254740992),
        (F, S, 0, s(3e9), 0x7FFF_FFFF),
        (F, S, 0, s(-3e9), 0x8000_0000),
        (F, D, 1, d(-0.5), 0),
        (F, D, 1, d(4294967295.9), 0xFFFF_FFFF),
        (T, S, 0, s(-2.5), (-2i64) as u64),
    ];
    for &(sf, t, op, input, want) in cases {
        let m = run(
            &[fint(sf, t, 3, op, 0, 1)],
            &[(0, 0xFFFF_FFFF_FFFF_FFFF)],
            &[(1, input)],
        );
        assert_eq!(m.x[0], want, "sf {sf} ftype {t} op {op} input {input:#x}");
    }
}

#[test]
fn moves_between_register_files() {
    let m = run(
        &[
            fint(F, S, 0, 6, 0, 1),  // fmov w0, s1
            fint(T, D, 0, 6, 2, 3),  // fmov x2, d3
            fint(F, S, 0, 7, 4, 5),  // fmov s4, w5: the rest of v4 is zeroed
            fint(T, D, 0, 7, 6, 31), // fmov d6, xzr
            fdp1(S, 0, 7, 1),        // fmov s7, s1
            fdp1(D, 1, 8, 3),        // fabs d8, d3
        ],
        &[(0, u64::MAX), (5, 0xAAAA_AAAA_1234_5678)],
        &[
            (1, 0x9999_9999_3F80_0000),
            (3, d(-2.5)),
            (4, u64::MAX),
            (6, 7),
        ],
    );
    assert_eq!(m.x[0], 0x3F80_0000);
    assert_eq!(m.x[2], d(-2.5));
    assert_eq!(m.vreg[4], 0x1234_5678);
    assert_eq!(m.vreg[6], 0);
    assert_eq!(m.vreg[7], 0x3F80_0000);
    assert_eq!(m.vreg[8], d(2.5));
}

#[test]
fn unsupported_fp_and_simd_words_stop() {
    for w in [
        fdp2(D, 4, 0, 1, 2),    // FMAX
        fdp2(3, 2, 0, 1, 2),    // half precision
        0x0E20_8400,            // add v0.8b, v0.8b, v0.8b (Advanced SIMD)
        0xBD40_0000,            // ldr s0, [x0] (FP load)
        fint(T, S, 0, 6, 0, 0), // fmov x0, s0 (no such pairing)
        fint(T, D, 1, 0, 0, 0), // fcvtps x0, d0 (other rounding modes)
        fcmp(D, 0, 1, T, F),    // fcmp with #0.0 needs Rm = 0
    ] {
        let (_, stop) = stop_of(&[w], &[]);
        assert_eq!(stop, Stop::Unsupported { pc: CODE, word: w }, "{w:#010x}");
    }
}

/// FP runs only under FPCR's reset value: writing 0 is fine, any mode or
/// trap-enable bit (here RMode = toward zero, DN, and IOE) stops.
#[test]
fn fpcr_modes_other_than_the_reset_value_stop() {
    const FPCR: (u32, u32, u32, u32, u32) = (3, 3, 4, 4, 0);
    let m = run(&[msr(FPCR, XZR), mrs(1, FPCR)], &[(1, 7)], &[]);
    assert_eq!(m.x[1], 0);
    for v in [3u64 << 22, 1 << 25, 1 << 8] {
        let w = msr(FPCR, 0);
        let (_, stop) = stop_of(&[w], &[(0, v)]);
        assert_eq!(stop, Stop::Unsupported { pc: CODE, word: w }, "{v:#x}");
    }
}
