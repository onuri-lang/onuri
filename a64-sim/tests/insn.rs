//! Instruction-level tests: hand-encoded words, expected results worked out
//! from the Arm ARM by hand (not by running another implementation).

mod common;
use a64_sim::{Signal, Stop};
use common::*;

const T: bool = true;
const F: bool = false;
const MIN: u64 = 0x8000_0000_0000_0000;
const MAX: u64 = 0x7FFF_FFFF_FFFF_FFFF;
const ONES: u64 = u64::MAX;

/// Encoders against words from a GNU assembler (`as` + `objdump -d`).
#[test]
fn encoders_match_known_words() {
    let known: &[(u32, u32, &str)] = &[
        (movz(T, 0, 1, 0), 0xD280_0020, "mov x0, #1"),
        (movz(F, 0, 0, 0), 0x5280_0000, "mov w0, #0"),
        (br(2, 30), 0xD65F_03C0, "ret"),
        (br(1, 1), 0xD63F_0020, "blr x1"),
        (br(0, 16), 0xD61F_0200, "br x16"),
        (
            ldstp(2, F, 3, 29, 30, SP, -2),
            0xA9BF_7BFD,
            "stp x29, x30, [sp, #-16]!",
        ),
        (
            ldstp(2, T, 1, 29, 30, SP, 2),
            0xA8C1_7BFD,
            "ldp x29, x30, [sp], #16",
        ),
        (add_imm(T, F, F, 29, SP, 0, F), 0x9100_03FD, "mov x29, sp"),
        (
            add_imm(T, T, F, SP, SP, 16, F),
            0xD100_43FF,
            "sub sp, sp, #16",
        ),
        (
            log_sreg(T, 1, F, 0, XZR, 1, 0, 0),
            0xAA01_03E0,
            "mov x0, x1",
        ),
        (ldst_uimm(3, 1, 0, 0, 0), 0xF940_0000, "ldr x0, [x0]"),
        (ldst_uimm(3, 0, 0, SP, 1), 0xF900_07E0, "str x0, [sp, #8]"),
        (
            add_sreg(T, T, T, XZR, 0, 1, 0, 0),
            0xEB01_001F,
            "cmp x0, x1",
        ),
        (add_imm(T, T, T, XZR, 0, 0, F), 0xF100_001F, "cmp x0, #0"),
        (bcond(0, 2), 0x5400_0040, "b.eq .+8"),
        (b_imm(F, 0), 0x1400_0000, "b ."),
        (b_imm(T, 0), 0x9400_0000, "bl ."),
        (SVC0, 0xD400_0001, "svc #0"),
        (dp2(T, 3, 0, 0, 1), 0x9AC1_0C00, "sdiv x0, x0, x1"),
        (dp3(T, 0, F, 0, 1, 2, XZR), 0x9B02_7C20, "mul x0, x1, x2"),
        (dp3(F, 0, F, 0, 1, 2, XZR), 0x1B02_7C20, "mul w0, w1, w2"),
        (dp3(T, 6, F, 0, 0, 1, XZR), 0x9BC1_7C00, "umulh x0, x0, x1"),
        (dp1(T, 4, 0, 0), 0xDAC0_1000, "clz x0, x0"),
        (dp1(T, 3, 0, 0), 0xDAC0_0C00, "rev x0, x0"),
        (
            log_imm(T, 0, 0, 0, 1, 0, 3),
            0x9240_0C00,
            "and x0, x0, #0xf",
        ),
        (csel(T, 0, 1, 0, XZR, XZR, 1), 0x9A9F_17E0, "cset x0, eq"),
        (bfm(T, 0, 0, 0, 0, 31), 0x9340_7C00, "sxtw x0, w0"),
        (bfm(T, 2, 0, 0, 1, 63), 0xD341_FC00, "lsr x0, x0, #1"),
        (bfm(F, 2, 0, 0, 0, 7), 0x5300_1C00, "uxtb w0, w0"),
        (ldxr(3, 0, 1), 0xC85F_7C20, "ldxr x0, [x1]"),
        (stxr(3, 2, 0, 1), 0xC802_7C20, "stxr w2, x0, [x1]"),
        (mrs(0, TPIDR_EL0), 0xD53B_D040, "mrs x0, tpidr_el0"),
        (msr(TPIDR_EL0, 0), 0xD51B_D040, "msr tpidr_el0, x0"),
        (adr(T, 0, 0), 0x9000_0000, "adrp x0, ."),
        (cbz(T, F, 0, 2), 0xB400_0040, "cbz x0, .+8"),
    ];
    for &(got, want, text) in known {
        assert_eq!(got, want, "{text}: {got:#010x} != {want:#010x}");
    }
}

// ---- add/sub and flags ------------------------------------------------

/// `op` with x1 = a, x2 = b; returns (x0, NZCV).
fn run2(op: u32, a: u64, b: u64) -> (u64, [bool; 4]) {
    let m = exec(&[op], &[(1, a), (2, b)]);
    (m.x[0], m.nzcv())
}

#[test]
fn adds_flags_64() {
    let adds = add_sreg(T, F, T, 0, 1, 2, 0, 0);
    assert_eq!(run2(adds, 1, 2), (3, [F, F, F, F]));
    assert_eq!(run2(adds, ONES, 1), (0, [F, T, T, F]));
    assert_eq!(run2(adds, MAX, 1), (MIN, [T, F, F, T]));
    assert_eq!(run2(adds, MIN, MIN), (0, [F, T, T, T]));
    assert_eq!(run2(adds, ONES, ONES), (ONES - 1, [T, F, T, F]));
    assert_eq!(run2(adds, MIN, ONES), (MAX, [F, F, T, T]));
}

#[test]
fn subs_flags_64() {
    let subs = add_sreg(T, T, T, 0, 1, 2, 0, 0);
    assert_eq!(run2(subs, 0, 1), (ONES, [T, F, F, F]));
    assert_eq!(run2(subs, 5, 5), (0, [F, T, T, F]));
    assert_eq!(run2(subs, MIN, 1), (MAX, [F, F, T, T]));
    assert_eq!(run2(subs, MAX, ONES), (MIN, [T, F, F, T]));
    assert_eq!(run2(subs, 0, MIN), (MIN, [T, F, F, T]));
    assert_eq!(run2(subs, ONES, 0), (ONES, [T, F, T, F]));
    assert_eq!(run2(subs, 0, 0), (0, [F, T, T, F]));
    assert_eq!(run2(subs, 1, 2), (ONES, [T, F, F, F]));
}

#[test]
fn adds_subs_flags_32_ignore_upper_halves() {
    let adds = add_sreg(F, F, T, 0, 1, 2, 0, 0);
    let subs = add_sreg(F, T, T, 0, 1, 2, 0, 0);
    assert_eq!(
        run2(adds, 0xDEAD_0000_FFFF_FFFF, 0xBEEF_0000_0000_0001),
        (0, [F, T, T, F])
    );
    assert_eq!(run2(adds, 0x7FFF_FFFF, 1), (0x8000_0000, [T, F, F, T]));
    assert_eq!(run2(adds, 0x8000_0000, 0x8000_0000), (0, [F, T, T, T]));
    assert_eq!(run2(subs, 0x8000_0000, 1), (0x7FFF_FFFF, [F, F, T, T]));
    assert_eq!(run2(subs, 0, 1), (0xFFFF_FFFF, [T, F, F, F]));
    assert_eq!(run2(subs, 0xFFFF_FFFF_0000_0000, 0), (0, [F, T, T, F]));
}

#[test]
fn add_sub_immediate() {
    // adds x0, x1, #1
    assert_eq!(
        run2(add_imm(T, F, T, 0, 1, 1, F), ONES, 0),
        (0, [F, T, T, F])
    );
    // subs w0, w1, #1, lsl #12
    assert_eq!(
        run2(add_imm(F, T, T, 0, 1, 1, T), 0x1000, 0),
        (0, [F, T, T, F])
    );
    assert_eq!(
        run2(add_imm(F, T, T, 0, 1, 1, T), 0xFFF, 0),
        (0xFFFF_FFFF, [T, F, F, F])
    );
    // add x0, x1, #4095 does not touch the flags
    let m = exec(
        &[
            add_imm(T, T, T, XZR, 1, 0, F),
            add_imm(T, F, F, 0, 1, 4095, F),
        ],
        &[(1, 1)],
    );
    assert_eq!((m.x[0], m.nzcv()), (4096, [F, F, T, F]));
    // add sp, sp, #16 and sub x0, sp, #8: Rd and Rn 31 are SP
    let m = exec(
        &[
            add_imm(T, F, F, SP, SP, 16, F),
            add_imm(T, T, F, 0, SP, 8, F),
        ],
        &[],
    );
    let sp = DATA + DATA_LEN / 2 + 16;
    assert_eq!((m.sp, m.x[0]), (sp, sp - 8));
    // adds xzr, sp, #0 (cmn sp, #0): Rd 31 is XZR when setting flags
    let m = exec(&[add_imm(T, F, T, XZR, SP, 0, F)], &[]);
    assert_eq!(m.sp, DATA + DATA_LEN / 2);
}

#[test]
fn add_sub_shifted_register() {
    assert_eq!(run2(add_sreg(T, F, F, 0, 1, 2, 0, 63), 1, 1).0, MIN | 1);
    assert_eq!(run2(add_sreg(T, F, F, 0, 1, 2, 1, 63), 1, MIN).0, 2);
    assert_eq!(run2(add_sreg(T, F, F, 0, 1, 2, 2, 63), 1, MIN).0, 0);
    assert_eq!(
        run2(add_sreg(T, T, F, 0, 1, 2, 2, 4), 0, 0xF0).0,
        ONES - 0xE
    );
    assert_eq!(run2(add_sreg(F, F, F, 0, 1, 2, 0, 31), 0, 3).0, 0x8000_0000);
    assert_eq!(run2(add_sreg(F, F, F, 0, 1, 2, 2, 31), 5, 0x8000_0000).0, 4);
    // Rn 31 is XZR here: neg x0, x2
    assert_eq!(run2(add_sreg(T, T, F, 0, XZR, 2, 0, 0), 0, 1).0, ONES);
    // shift 3 (ROR) is reserved for add/sub; amount >= 32 is reserved for W
    assert!(matches!(
        stop_of(&[add_sreg(T, F, F, 0, 1, 2, 3, 0)], &[]).1,
        Stop::Unsupported { .. }
    ));
    assert!(matches!(
        stop_of(&[add_sreg(F, F, F, 0, 1, 2, 0, 32)], &[]).1,
        Stop::Unsupported { .. }
    ));
}

#[test]
fn add_sub_extended_register() {
    // add x0, x1, w2, sxtw #2 with w2 = -1
    assert_eq!(
        run2(add_ereg(T, F, F, 0, 1, 2, 6, 2), 100, 0xFFFF_FFFF).0,
        96
    );
    // add x0, x1, w2, uxtw
    assert_eq!(
        run2(add_ereg(T, F, F, 0, 1, 2, 2, 0), 1, 0xAAAA_FFFF_FFFF).0,
        0x1_0000_0000
    );
    // sub x0, x1, w2, uxtb #4
    assert_eq!(
        run2(add_ereg(T, T, F, 0, 1, 2, 0, 4), 0x1000, 0x1FF).0,
        0x1000 - 0xFF0
    );
    // adds w0, w1, w2, sxth: 0x7FFF + sxth(0x8000) = -1
    assert_eq!(
        run2(add_ereg(F, F, T, 0, 1, 2, 5, 0), 0x7FFF, 0x8000),
        (0xFFFF_FFFF, [T, F, F, F])
    );
    // sxtb of 0x80, uxth, sxtx #4
    assert_eq!(
        run2(add_ereg(T, F, F, 0, 1, 2, 4, 0), 0, 0x80).0,
        ONES - 0x7F
    );
    assert_eq!(
        run2(add_ereg(T, F, F, 0, 1, 2, 1, 1), 0, 0x1_8001).0,
        0x1_0002
    );
    assert_eq!(
        run2(add_ereg(T, F, F, 0, 1, 2, 7, 4), 0, ONES).0,
        ONES - 0xF
    );
    // sub sp, sp, x2 (uxtx): Rn and Rd 31 are SP
    let m = exec(&[add_ereg(T, T, F, SP, SP, 2, 3, 0)], &[(2, 32)]);
    assert_eq!(m.sp, DATA + DATA_LEN / 2 - 32);
    assert!(matches!(
        stop_of(&[add_ereg(T, F, F, 0, 1, 2, 3, 5)], &[]).1,
        Stop::Unsupported { .. }
    ));
}

#[test]
fn adc_sbc_use_carry() {
    let set_c = add_sreg(T, T, T, XZR, 3, 3, 0, 0); // cmp x3, x3: C = 1
    let clear_c = add_sreg(T, F, T, XZR, XZR, XZR, 0, 0); // cmn xzr, xzr: C = 0
    let adcs = adc(T, F, T, 0, 1, 2);
    let sbcs = adc(T, T, T, 0, 1, 2);
    let m = exec(&[set_c, adcs], &[(1, ONES), (2, 0)]);
    assert_eq!((m.x[0], m.nzcv()), (0, [F, T, T, F]));
    let m = exec(&[clear_c, adcs], &[(1, MAX), (2, 0)]);
    assert_eq!((m.x[0], m.nzcv()), (MAX, [F, F, F, F]));
    let m = exec(&[set_c, adcs], &[(1, MAX), (2, 0)]);
    assert_eq!((m.x[0], m.nzcv()), (MIN, [T, F, F, T]));
    let m = exec(&[clear_c, sbcs], &[(1, 0), (2, 0)]);
    assert_eq!((m.x[0], m.nzcv()), (ONES, [T, F, F, F]));
    let m = exec(&[set_c, sbcs], &[(1, 0), (2, 0)]);
    assert_eq!((m.x[0], m.nzcv()), (0, [F, T, T, F]));
    // adc w0 (no flags): 0xFFFFFFFF + 0 + 1 wraps to 0, flags unchanged
    let m = exec(&[set_c, adc(F, F, F, 0, 1, 2)], &[(1, 0xFFFF_FFFF), (2, 0)]);
    assert_eq!((m.x[0], m.nzcv()), (0, [F, T, T, F]));
    // sbc w0 with C = 0: 5 - 3 - 1
    let m = exec(&[clear_c, adc(F, T, F, 0, 1, 2)], &[(1, 5), (2, 3)]);
    assert_eq!(m.x[0], 1);
}

// ---- logical ----------------------------------------------------------

#[test]
fn logical_immediates_decode() {
    let orr = |sf, n, immr, imms| run2(log_imm(sf, 1, 0, XZR, n, immr, imms), 0, 0).0;
    assert_eq!(orr(T, 1, 0, 3), 0xF);
    assert_eq!(orr(T, 0, 0, 0b111100), 0x5555_5555_5555_5555);
    assert_eq!(orr(T, 0, 1, 0b111100), 0xAAAA_AAAA_AAAA_AAAA);
    assert_eq!(orr(T, 0, 0, 0b110000), 0x0101_0101_0101_0101);
    assert_eq!(orr(T, 0, 16, 0b001111), 0xFFFF_0000_FFFF_0000);
    assert_eq!(orr(T, 1, 1, 0), MIN);
    assert_eq!(orr(T, 1, 0, 62), MAX);
    assert_eq!(orr(T, 1, 63, 62), ONES - 1); // 63 ones rotated left by one
    assert_eq!(orr(F, 0, 1, 1), 0x8000_0001);
    assert_eq!(orr(F, 0, 0, 0b100111), 0x00FF_00FF);
    // and x0, x1, #0xf; eor x0, x1, #0xff00ff00ff00ff00
    assert_eq!(run2(log_imm(T, 0, 0, 1, 1, 0, 3), 0x1234, 0).0, 4);
    assert_eq!(
        run2(log_imm(T, 2, 0, 1, 0, 8, 0b100111), ONES, 0).0,
        0x00FF_00FF_00FF_00FF
    );
    // ands sets N and Z and clears C and V
    let set_cv = add_sreg(T, F, T, XZR, 3, 3, 0, 0);
    let m = exec(
        &[set_cv, log_imm(T, 3, 0, 1, 1, 1, 0)],
        &[(1, MIN), (3, MIN)],
    );
    assert_eq!((m.x[0], m.nzcv()), (MIN, [T, F, F, F]));
    let m = exec(&[set_cv, log_imm(F, 3, 0, 1, 0, 0, 0)], &[(1, 2), (3, MIN)]);
    assert_eq!((m.x[0], m.nzcv()), (0, [F, T, F, F]));
    // orr sp, xzr, #0x10000: Rd 31 is SP for AND/ORR/EOR
    let m = exec(&[log_imm(T, 1, SP, XZR, 1, 48, 0)], &[]);
    assert_eq!(m.sp, 0x1_0000);
    // reserved: all-ones element; N = 1 with sf = 0
    for w in [
        log_imm(T, 1, 0, XZR, 1, 0, 63),
        log_imm(T, 1, 0, XZR, 0, 0, 0b111101),
        log_imm(F, 1, 0, XZR, 1, 0, 0),
    ] {
        let (_, stop) = stop_of(&[w], &[]);
        assert_eq!(stop, Stop::Unsupported { pc: CODE, word: w });
    }
}

#[test]
fn logical_shifted_register() {
    // orr x0, xzr, x2, ror #1 / #63
    assert_eq!(run2(log_sreg(T, 1, F, 0, XZR, 2, 3, 1), 0, 1).0, MIN);
    assert_eq!(run2(log_sreg(T, 1, F, 0, XZR, 2, 3, 63), 0, 1).0, 2);
    // orr w0, wzr, w2, ror #4
    assert_eq!(
        run2(log_sreg(F, 1, F, 0, XZR, 2, 3, 4), 0, 0xFFFF_FFFF_0000_0001).0,
        0x1000_0000
    );
    // bic, orn, eon
    assert_eq!(run2(log_sreg(T, 0, T, 0, 1, 2, 0, 0), 0xFF, 0x0F).0, 0xF0);
    assert_eq!(run2(log_sreg(T, 1, T, 0, 1, 2, 0, 0), 0, 0).0, ONES);
    assert_eq!(run2(log_sreg(F, 1, T, 0, 1, 2, 0, 0), 0, 0).0, 0xFFFF_FFFF);
    assert_eq!(
        run2(log_sreg(T, 2, T, 0, 1, 2, 0, 0), 0xF0, 0x0F).0,
        !0xFFu64
    );
    // eor with asr #63
    assert_eq!(run2(log_sreg(T, 2, F, 0, 1, 2, 2, 63), 0x5, MIN).0, !0x5u64);
    // tst x1, x2 (ands xzr): flags only
    let m = exec(
        &[log_sreg(T, 3, F, XZR, 1, 2, 0, 0)],
        &[(1, 0xF0), (2, 0x0F)],
    );
    assert_eq!(m.nzcv(), [F, T, F, F]);
    // bics w0
    assert_eq!(
        run2(log_sreg(F, 3, T, 0, 1, 2, 0, 0), 0x8000_0001, 1),
        (0x8000_0000, [T, F, F, F])
    );
}

// ---- moves, bitfields, extract ------------------------------------------

#[test]
fn move_wide() {
    let m = exec(
        &[
            movz(T, 0, 0xBEEF, 3),
            movk(T, 0, 0x1234, 1),
            movn(T, 1, 0, 0),
            movn(F, 2, 0, 0),
            movn(T, 3, 0x1234, 2),
            movz(F, 4, 0xFFFF, 1),
            movk(F, 5, 0xAAAA, 0),
        ],
        &[(5, 0xFFFF_FFFF_FFFF_FFFF), (2, 7)],
    );
    assert_eq!(m.x[0], 0xBEEF_0000_1234_0000);
    assert_eq!(m.x[1], ONES);
    assert_eq!(m.x[2], 0xFFFF_FFFF);
    assert_eq!(m.x[3], 0xFFFF_EDCB_FFFF_FFFF);
    assert_eq!(m.x[4], 0xFFFF_0000);
    assert_eq!(m.x[5], 0xFFFF_AAAA);
    for w in [movz(F, 0, 1, 2), 0b01 << 29 | 0b100101 << 23] {
        assert_eq!(
            stop_of(&[w], &[]).1,
            Stop::Unsupported { pc: CODE, word: w }
        );
    }
}

#[test]
fn bitfield_moves() {
    let ubfm = |sf, r, s, x| run2(bfm(sf, 2, 0, 1, r, s), x, 0).0;
    let sbfm = |sf, r, s, x| run2(bfm(sf, 0, 0, 1, r, s), x, 0).0;
    // ubfx x0, x1, #8, #8
    assert_eq!(ubfm(T, 8, 15, 0x12_3456), 0x34);
    // sbfx x0, x1, #4, #4 of 0xF0 = -1
    assert_eq!(sbfm(T, 4, 7, 0xF0), ONES);
    assert_eq!(sbfm(T, 4, 7, 0x70), 7);
    // lsl x0, x1, #1; lsl #63; lsr #63; asr #63
    assert_eq!(
        ubfm(T, 63, 62, 0xC000_0000_0000_0001),
        0x8000_0000_0000_0002
    );
    assert_eq!(ubfm(T, 1, 0, 3), MIN);
    assert_eq!(ubfm(T, 63, 63, MIN), 1);
    assert_eq!(sbfm(T, 63, 63, MIN), ONES);
    // sxtw, sxth, sxtb (X), uxth (W)
    assert_eq!(sbfm(T, 0, 31, 0x8000_0000), 0xFFFF_FFFF_8000_0000);
    assert_eq!(sbfm(T, 0, 15, 0x1_7FFF), 0x7FFF);
    assert_eq!(sbfm(T, 0, 7, 0x80), ONES - 0x7F);
    assert_eq!(ubfm(F, 0, 15, 0xFFFF_FFFF_FFFF_8001), 0x8001);
    // sxtb w0 keeps the upper half zero; lsl w0, w1, #31; asr w0, w1, #31
    assert_eq!(sbfm(F, 0, 7, 0x80), 0xFFFF_FF80);
    assert_eq!(ubfm(F, 1, 0, 3), 0x8000_0000);
    assert_eq!(sbfm(F, 31, 31, 0x8000_0000), 0xFFFF_FFFF);
    // sbfiz x0, x1, #60, #4: field 0b1000 at bit 60 = sign
    assert_eq!(sbfm(T, 4, 3, 0x8), MIN);
    // bfi x0, x1, #8, #4 into all ones; bfxil x0, x1, #4, #8
    let m = exec(&[bfm(T, 1, 0, 1, 56, 3)], &[(0, ONES), (1, 0x5)]);
    assert_eq!(m.x[0], 0xFFFF_FFFF_FFFF_F5FF);
    let m = exec(&[bfm(T, 1, 0, 1, 4, 11)], &[(0, ONES), (1, 0xABCD)]);
    assert_eq!(m.x[0], 0xFFFF_FFFF_FFFF_FFBC);
    // bfi w0: the upper half of X0 is cleared
    let m = exec(&[bfm(F, 1, 0, 1, 0, 3)], &[(0, ONES), (1, 0)]);
    assert_eq!(m.x[0], 0xFFFF_FFF0);
    // N != sf, and W with immr >= 32, are reserved
    for w in [
        bfm(F, 2, 0, 1, 0, 32),
        bfm(T, 2, 0, 1, 0, 3) & !(1 << 22),
        0b11 << 29 | 0b100110 << 23,
    ] {
        assert_eq!(
            stop_of(&[w], &[]).1,
            Stop::Unsupported { pc: CODE, word: w }
        );
    }
}

#[test]
fn extract() {
    assert_eq!(
        run2(extr(T, 0, 1, 2, 8), 0x11, 0x2233_4455_6677_8899).0,
        0x1122_3344_5566_7788
    );
    assert_eq!(run2(extr(T, 0, 1, 1, 0), 0x1234, 0).0, 0x1234);
    // ror x0, x1, #63
    assert_eq!(run2(extr(T, 0, 1, 1, 63), MIN | 1, 0).0, 3);
    // extr w0, w1, w2, #31
    assert_eq!(run2(extr(F, 0, 1, 2, 31), 1, 0x8000_0000).0, 3);
    let w = extr(F, 0, 1, 2, 32);
    assert_eq!(
        stop_of(&[w], &[]).1,
        Stop::Unsupported { pc: CODE, word: w }
    );
}

// ---- multiply, divide, shifts by register, 1-source ---------------------

#[test]
fn multiply() {
    assert_eq!(run2(dp3(T, 0, F, 0, 1, 2, XZR), 1 << 32, 1 << 32).0, 0);
    assert_eq!(
        run2(dp3(F, 0, F, 0, 1, 2, XZR), 0x1_0001, 0x1_0001).0,
        0x0002_0001
    );
    let m = exec(
        &[dp3(T, 0, F, 0, 1, 2, 3), dp3(T, 0, T, 4, 1, 2, 3)],
        &[(1, 6), (2, 7), (3, 100)],
    );
    assert_eq!((m.x[0], m.x[4]), (142, 58));
    // smaddl x0, w1, w2, x3 with w1 = -2: 3 + (-2 * 5)
    let m = exec(
        &[dp3(T, 1, F, 0, 1, 2, 3)],
        &[(1, 0xFFFF_FFFE), (2, 5), (3, 3)],
    );
    assert_eq!(m.x[0], (-7i64) as u64);
    // smsubl, umaddl, umsubl
    let m = exec(
        &[dp3(T, 1, T, 0, 1, 2, 3)],
        &[(1, 0xFFFF_FFFE), (2, 5), (3, 3)],
    );
    assert_eq!(m.x[0], 13);
    let m = exec(
        &[dp3(T, 5, F, 0, 1, 2, XZR)],
        &[(1, 0xFFFF_FFFF), (2, 0xFFFF_FFFF)],
    );
    assert_eq!(m.x[0], 0xFFFF_FFFE_0000_0001);
    let m = exec(
        &[dp3(T, 5, T, 0, 1, 2, 3)],
        &[(1, 0x1_0000_0002), (2, 3), (3, 10)],
    );
    assert_eq!(m.x[0], 4);
    // umulh, smulh
    let umulh = dp3(T, 6, F, 0, 1, 2, XZR);
    let smulh = dp3(T, 2, F, 0, 1, 2, XZR);
    assert_eq!(run2(umulh, ONES, ONES).0, ONES - 1);
    assert_eq!(run2(umulh, 1 << 32, 1 << 32).0, 1);
    assert_eq!(run2(smulh, ONES, ONES).0, 0);
    assert_eq!(run2(smulh, ONES, 1).0, ONES);
    assert_eq!(run2(smulh, MIN, MIN).0, 0x4000_0000_0000_0000);
    assert_eq!(run2(smulh, MIN, MAX).0, 0xC000_0000_0000_0000);
    // SMULH/UMULH with Ra != 31 are constrained unpredictable
    for w in [dp3(T, 2, F, 0, 1, 2, 3), dp3(T, 6, F, 0, 1, 2, 0)] {
        assert_eq!(
            stop_of(&[w], &[]).1,
            Stop::Unpredictable { pc: CODE, word: w }
        );
    }
    // SMULH with sf = 0 is unallocated
    let w = dp3(F, 2, F, 0, 1, 2, XZR);
    assert_eq!(
        stop_of(&[w], &[]).1,
        Stop::Unsupported { pc: CODE, word: w }
    );
}

#[test]
fn divide() {
    let sdiv = dp2(T, 3, 0, 1, 2);
    let udiv = dp2(T, 2, 0, 1, 2);
    let sdivw = dp2(F, 3, 0, 1, 2);
    let udivw = dp2(F, 2, 0, 1, 2);
    assert_eq!(run2(sdiv, MIN, ONES).0, MIN);
    assert_eq!(run2(sdivw, 0x8000_0000, 0xFFFF_FFFF).0, 0x8000_0000);
    assert_eq!(run2(sdiv, 5, 0).0, 0);
    assert_eq!(run2(udiv, 5, 0).0, 0);
    assert_eq!(run2(sdivw, 5, 0xFFFF_FFFF_0000_0000).0, 0);
    assert_eq!(run2(sdiv, (-7i64) as u64, 2).0, (-3i64) as u64);
    assert_eq!(run2(sdiv, 7, (-2i64) as u64).0, (-3i64) as u64);
    assert_eq!(run2(udiv, ONES, 2).0, MAX);
    assert_eq!(run2(sdivw, 0xFFFF_FFF9, 2).0, 0xFFFF_FFFD);
    assert_eq!(run2(udivw, 0xAAAA_FFFF_FFFF, 0x1_0000_0002).0, 0x7FFF_FFFF);
    // the flags are untouched
    assert_eq!(run2(sdiv, 1, 1), (1, [F, F, F, F]));
}

#[test]
fn shifts_by_register() {
    let lslv = dp2(T, 8, 0, 1, 2);
    let lsrv = dp2(T, 9, 0, 1, 2);
    let asrv = dp2(T, 10, 0, 1, 2);
    let rorv = dp2(T, 11, 0, 1, 2);
    assert_eq!(run2(lslv, 3, 0).0, 3);
    assert_eq!(run2(lslv, 3, 63).0, MIN);
    assert_eq!(run2(lslv, 3, 64).0, 3);
    assert_eq!(run2(lslv, 3, 65).0, 6);
    assert_eq!(run2(lsrv, MIN, 63).0, 1);
    assert_eq!(run2(asrv, MIN, 63).0, ONES);
    assert_eq!(run2(asrv, MIN, 127).0, ONES);
    assert_eq!(run2(rorv, 1, 1).0, MIN);
    assert_eq!(run2(rorv, 1, 64).0, 1);
    // W forms: amount mod 32
    assert_eq!(run2(dp2(F, 8, 0, 1, 2), 1, 31).0, 0x8000_0000);
    assert_eq!(run2(dp2(F, 8, 0, 1, 2), 1, 32).0, 1);
    assert_eq!(run2(dp2(F, 10, 0, 1, 2), 0x8000_0000, 31).0, 0xFFFF_FFFF);
    assert_eq!(run2(dp2(F, 9, 0, 1, 2), 0xFFFF_FFFF_8000_0000, 31).0, 1);
    assert_eq!(run2(dp2(F, 11, 0, 1, 2), 1, 33).0, 0x8000_0000);
}

#[test]
fn count_reverse() {
    let one = |sf, op, x| run2(dp1(sf, op, 0, 1), x, 0).0;
    assert_eq!(one(T, 4, 0), 64);
    assert_eq!(one(T, 4, 1), 63);
    assert_eq!(one(T, 4, MIN), 0);
    assert_eq!(one(F, 4, 0xFFFF_FFFF_0000_0000), 32);
    assert_eq!(one(F, 4, 0x8000), 16);
    assert_eq!(one(T, 5, 0), 63);
    assert_eq!(one(T, 5, ONES), 63);
    assert_eq!(one(T, 5, MIN), 0);
    assert_eq!(one(T, 5, 1), 62);
    assert_eq!(one(F, 5, 0x4000_0000), 0);
    assert_eq!(one(F, 5, 0xFFFF_FFFF), 31);
    assert_eq!(one(F, 5, 0xC000_0000), 1);
    assert_eq!(one(T, 0, 1), MIN);
    assert_eq!(one(T, 0, 0x0000_0000_0000_00F0), 0x0F00_0000_0000_0000);
    assert_eq!(one(F, 0, 1), 0x8000_0000);
    assert_eq!(one(T, 3, 0x0102_0304_0506_0708), 0x0807_0605_0403_0201);
    assert_eq!(one(T, 2, 0x0102_0304_0506_0708), 0x0403_0201_0807_0605);
    assert_eq!(one(T, 1, 0x0102_0304_0506_0708), 0x0201_0403_0605_0807);
    assert_eq!(one(F, 2, 0xAAAA_0102_0304), 0x0403_0201);
    assert_eq!(one(F, 1, 0xAAAA_0102_0304), 0x0201_0403);
    let w = dp1(F, 3, 0, 1);
    assert_eq!(
        stop_of(&[w], &[]).1,
        Stop::Unsupported { pc: CODE, word: w }
    );
}

// ---- conditions -------------------------------------------------------------

/// ConditionHolds, written out from the Arm ARM condition table.
fn holds(cond: u32, [n, z, c, v]: [bool; 4]) -> bool {
    match cond {
        0 => z,
        1 => !z,
        2 => c,
        3 => !c,
        4 => n,
        5 => !n,
        6 => v,
        7 => !v,
        8 => c && !z,
        9 => !c || z,
        10 => n == v,
        11 => n != v,
        12 => !z && n == v,
        13 => z || n != v,
        _ => true,
    }
}

#[test]
fn every_condition_on_every_flag_value() {
    for flags in 0..16u64 {
        let nzcv = [
            flags & 8 != 0,
            flags & 4 != 0,
            flags & 2 != 0,
            flags & 1 != 0,
        ];
        for cond in 0..16 {
            // msr nzcv, x1; csinc x0, x2, x3, cond (x2 = 10, x3 = 20)
            let m = exec(
                &[msr(NZCV, 1), csel(T, 0, 1, 0, 2, 3, cond)],
                &[(1, flags << 28), (2, 10), (3, 20)],
            );
            let want = if holds(cond, nzcv) { 10 } else { 21 };
            assert_eq!(m.x[0], want, "cond {cond} flags {flags:04b}");
            assert_eq!(m.nzcv(), nzcv);
            // b.cond agrees
            let m = exec(
                &[msr(NZCV, 1), bcond(cond, 2), movz(T, 0, 1, 0)],
                &[(1, flags << 28)],
            );
            assert_eq!(
                m.x[0],
                if holds(cond, nzcv) { 0 } else { 1 },
                "b.{cond} flags {flags:04b}"
            );
        }
    }
}

#[test]
fn conditional_select() {
    let cmp = add_sreg(T, T, T, XZR, 1, 2, 0, 0);
    let run = |w: u32, a: u64, b: u64| exec(&[cmp, w], &[(1, a), (2, b), (3, 5), (4, 9)]).x[0];
    // csel x0, x3, x4, lt
    assert_eq!(run(csel(T, 0, 0, 0, 3, 4, 11), 1, 2), 5);
    assert_eq!(run(csel(T, 0, 0, 0, 3, 4, 11), 2, 1), 9);
    // csinv x0, x3, x4, eq; csneg x0, x3, x4, eq
    assert_eq!(run(csel(T, 1, 0, 0, 3, 4, 0), 1, 2), !9);
    assert_eq!(run(csel(T, 1, 1, 0, 3, 4, 0), 1, 2), (-9i64) as u64);
    // csetm w0, ne = csinv w0, wzr, wzr, eq
    assert_eq!(run(csel(F, 1, 0, 0, XZR, XZR, 0), 1, 2), 0xFFFF_FFFF);
    // csneg w0 of 0x8000_0000 stays 0x8000_0000
    let m = exec(
        &[cmp, csel(F, 1, 1, 0, 3, 4, 0)],
        &[(1, 1), (2, 2), (4, 0x8000_0000)],
    );
    assert_eq!(m.x[0], 0x8000_0000);
}

#[test]
fn conditional_compare() {
    // ccmp x1, x2, #0b0010, eq after cmp x3, x4
    let cmp = add_sreg(T, T, T, XZR, 3, 4, 0, 0);
    let w = ccmp(T, T, 1, 2, F, 0b0010, 0);
    let m = exec(&[cmp, w], &[(3, 1), (4, 1), (1, 1), (2, 2)]);
    assert_eq!(m.nzcv(), [T, F, F, F]); // eq held: compares 1 - 2
    let m = exec(&[cmp, w], &[(3, 1), (4, 0), (1, 1), (2, 2)]);
    assert_eq!(m.nzcv(), [F, F, T, F]); // eq failed: the immediate flags
    // ccmp x1, #31, #0, al; ccmn w1, #1, #0, al
    let m = exec(&[ccmp(T, T, 1, 31, T, 0, 14)], &[(1, 31)]);
    assert_eq!(m.nzcv(), [F, T, T, F]);
    let m = exec(&[ccmp(F, F, 1, 1, T, 0, 14)], &[(1, 0x7FFF_FFFF)]);
    assert_eq!(m.nzcv(), [T, F, F, T]);
}

// ---- branches -------------------------------------------------------------

#[test]
fn branches() {
    // b over one instruction; bl sets x30; backward b.
    let m = exec(&[b_imm(F, 2), movz(T, 0, 1, 0), movz(T, 1, 1, 0)], &[]);
    assert_eq!((m.x[0], m.x[1]), (0, 1));
    // 0: bl 3; 1: movz x2; 2: b 5; 3: movz x3; 4: ret; 5: brk
    let m = exec(
        &[
            b_imm(T, 3),
            movz(T, 2, 7, 0),
            b_imm(F, 3),
            movz(T, 3, 9, 0),
            br(2, 30),
        ],
        &[],
    );
    assert_eq!((m.x[2], m.x[3], m.x[30]), (7, 9, CODE + 4));
    // backward: count x0 down from 3 with cbnz
    let m = exec(&[add_imm(T, T, F, 0, 0, 1, F), cbz(T, T, 0, -1)], &[(0, 3)]);
    assert_eq!((m.x[0], m.steps), (0, 6));
    // blr x1 to the brk, ret via x30 is not taken; br x1
    let m = exec(&[br(1, 1), movz(T, 0, 1, 0)], &[(1, CODE + 8)]);
    assert_eq!((m.x[0], m.x[30]), (0, CODE + 4));
    // blr x30: the target is read before x30 is written
    let m = exec(&[br(1, 30), movz(T, 0, 1, 0)], &[(30, CODE + 8)]);
    assert_eq!(m.x[30], CODE + 4);
    // ret x5
    let m = exec(&[br(2, 5), movz(T, 0, 1, 0)], &[(5, CODE + 8)]);
    assert_eq!(m.x[0], 0);
}

#[test]
fn compare_and_test_branches() {
    let skip = |w: u32, regs: &[(usize, u64)]| exec(&[w, movz(T, 0, 1, 0)], regs).x[0] == 0;
    assert!(skip(cbz(F, F, 1, 2), &[(1, 0xFFFF_FFFF_0000_0000)]));
    assert!(!skip(cbz(T, F, 1, 2), &[(1, 0xFFFF_FFFF_0000_0000)]));
    assert!(skip(cbz(T, T, 1, 2), &[(1, MIN)]));
    assert!(!skip(cbz(F, T, 1, 2), &[(1, MIN)]));
    assert!(skip(tbz(63, T, 1, 2), &[(1, MIN)]));
    assert!(!skip(tbz(63, F, 1, 2), &[(1, MIN)]));
    assert!(skip(tbz(0, F, 1, 2), &[(1, 2)]));
    assert!(skip(tbz(33, T, 1, 2), &[(1, 1 << 33)]));
    assert!(!skip(tbz(5, T, 1, 2), &[(1, !(1 << 5))]));
    // negative offsets
    let m = exec(
        &[b_imm(F, 3), movz(T, 0, 5, 0), b_imm(F, 2), tbz(1, F, 1, -2)],
        &[(1, 1)],
    );
    assert_eq!(m.x[0], 5);
}

#[test]
fn adr_adrp() {
    let m = exec(
        &[
            movz(T, 0, 0, 0),
            adr(F, 1, -4),
            adr(F, 2, 0xFFFFF),
            adr(T, 3, 1),
            adr(T, 4, -1),
        ],
        &[],
    );
    assert_eq!(m.x[1], CODE);
    assert_eq!(m.x[2], CODE + 8 + 0xFFFFF);
    assert_eq!(m.x[3], CODE + 0x1000);
    assert_eq!(m.x[4], CODE - 0x1000);
}

// ---- loads and stores ------------------------------------------------------

#[test]
fn load_store_widths_and_extension() {
    let a = DATA + 0x100;
    let mut m = machine(&[
        ldst_uimm(0, 1, 2, 1, 0),   // ldrb w2, [x1]
        ldst_uimm(0, 2, 3, 1, 0),   // ldrsb x3, [x1]
        ldst_uimm(0, 3, 4, 1, 0),   // ldrsb w4, [x1]
        ldst_uimm(1, 1, 5, 1, 1),   // ldrh w5, [x1, #2]
        ldst_uimm(1, 2, 6, 1, 1),   // ldrsh x6, [x1, #2]
        ldst_uimm(1, 3, 7, 1, 1),   // ldrsh w7, [x1, #2]
        ldst_uimm(2, 1, 8, 1, 1),   // ldr w8, [x1, #4]
        ldst_uimm(2, 2, 9, 1, 1),   // ldrsw x9, [x1, #4]
        ldst_uimm(3, 1, 10, 1, 1),  // ldr x10, [x1, #8]
        ldst_uimm(0, 0, 11, 1, 16), // strb w11, [x1, #16]
        ldst_uimm(1, 0, 11, 1, 9),  // strh w11, [x1, #18]
        ldst_uimm(2, 0, 11, 1, 5),  // str w11, [x1, #20]
        ldst_uimm(3, 0, 11, 1, 3),  // str x11, [x1, #24]
        ldst_uimm(3, 0, XZR, 1, 4), // str xzr, [x1, #32]
        ldst_uimm(3, 1, XZR, 1, 0), // ldr xzr, [x1] (discarded)
    ]);
    poke(&mut m, a, &[0x80, 0, 0x01, 0x80, 0xFE, 0xFF, 0xFF, 0xFF]);
    poke(&mut m, a + 8, &0x1122_3344_5566_7788u64.to_le_bytes());
    poke(&mut m, a + 32, &[0xAA; 8]);
    m.x[1] = a;
    m.x[11] = 0x0102_0304_0506_0708;
    assert!(matches!(m.run(100), Stop::Breakpoint { .. }));
    assert_eq!(m.x[2], 0x80);
    assert_eq!(m.x[3], 0xFFFF_FFFF_FFFF_FF80);
    assert_eq!(m.x[4], 0xFFFF_FF80);
    assert_eq!(m.x[5], 0x8001);
    assert_eq!(m.x[6], 0xFFFF_FFFF_FFFF_8001);
    assert_eq!(m.x[7], 0xFFFF_8001);
    assert_eq!(m.x[8], 0xFFFF_FFFE);
    assert_eq!(m.x[9], (-2i64) as u64);
    assert_eq!(m.x[10], 0x1122_3344_5566_7788);
    assert_eq!(peek(&m, a + 16, 8), 0x0506_0708_0708_0008);
    assert_eq!(peek(&m, a + 20, 4), 0x0506_0708);
    assert_eq!(peek(&m, a + 24, 8), 0x0102_0304_0506_0708);
    assert_eq!(peek(&m, a + 32, 8), 0);
}

#[test]
fn load_store_index_modes() {
    let a = DATA + 0x200;
    let mut m = machine(&[
        ldst_imm9(3, 1, 2, 1, 8, 3),    // ldr x2, [x1, #8]!
        ldst_imm9(3, 1, 3, 1, -8, 1),   // ldr x3, [x1], #-8
        ldst_imm9(3, 1, 4, 1, -1, 0),   // ldur x4, [x1, #-1]
        ldst_imm9(2, 0, 5, 6, 255, 1),  // str w5, [x6], #255
        ldst_imm9(0, 0, 5, 7, -256, 3), // strb w5, [x7, #-256]!
        ldst_imm9(3, 1, 8, 1, 0, 2),    // ldtr x8, [x1]
        ldst_imm9(1, 2, 9, 1, 1, 0),    // ldursh x9, [x1, #1]
    ]);
    poke(&mut m, a - 8, &[0x11; 8]);
    poke(&mut m, a, &0xAAAA_BBBB_CCCC_DDDDu64.to_le_bytes());
    poke(&mut m, a + 8, &0x1234u64.to_le_bytes());
    m.x[1] = a;
    m.x[5] = 0xCAFE_F00D;
    m.x[6] = DATA + 0x400;
    m.x[7] = DATA + 0x600;
    assert!(matches!(m.run(100), Stop::Breakpoint { .. }));
    assert_eq!((m.x[2], m.x[3], m.x[1]), (0x1234, 0x1234, a));
    assert_eq!(m.x[4], 0xAABB_BBCC_CCDD_DD11);
    assert_eq!(m.x[6], DATA + 0x400 + 255);
    assert_eq!(peek(&m, DATA + 0x400, 4), 0xCAFE_F00D);
    assert_eq!(m.x[7], DATA + 0x500);
    assert_eq!(peek(&m, DATA + 0x500, 1), 0x0D);
    assert_eq!(m.x[8], 0xAAAA_BBBB_CCCC_DDDD);
    assert_eq!(m.x[9], 0xFFFF_FFFF_FFFF_CCDD);
}

#[test]
fn load_store_register_offset() {
    let a = DATA + 0x300;
    let mut m = machine(&[
        ldst_reg(3, 1, 3, 1, 2, 3, F),  // ldr x3, [x1, x2]
        ldst_reg(3, 1, 4, 1, 5, 3, T),  // ldr x4, [x1, x5, lsl #3]
        ldst_reg(2, 1, 6, 1, 7, 6, T),  // ldr w6, [x1, w7, sxtw #2]
        ldst_reg(0, 1, 8, 1, 9, 2, F),  // ldrb w8, [x1, w9, uxtw]
        ldst_reg(1, 0, 10, 1, 7, 7, T), // strh w10, [x1, x7, sxtx #1]
    ]);
    for i in 0..8u64 {
        poke(&mut m, a - 32 + 8 * i, &(i * 0x101).to_le_bytes());
    }
    m.x[1] = a;
    m.x[2] = 8;
    m.x[5] = 2;
    m.x[7] = (-2i64) as u64;
    m.x[9] = 0xFFFF_FFFF_0000_0010; // uxtw ignores the upper half
    m.x[10] = 0xBEEF;
    assert!(matches!(m.run(100), Stop::Breakpoint { .. }));
    assert_eq!(m.x[3], 5 * 0x101);
    assert_eq!(m.x[4], 6 * 0x101);
    assert_eq!(m.x[6], 3 * 0x101);
    assert_eq!(m.x[8], 6);
    assert_eq!(peek(&m, a - 4, 2), 0xBEEF);
}

#[test]
fn load_literal_and_prefetch() {
    // 0: ldr x2, .+12; 1: ldrsw x3, .+12; 2: ldr w4, .+8; 3: prfm; 4: b .+12; 5,6: data
    let lit = [
        ldr_lit(1, 2, 5),
        ldr_lit(2, 3, 4),
        ldr_lit(0, 4, 3),
        ldr_lit(3, 0, 0),
        b_imm(F, 3),
        0x8000_0001,
        0x1234_5678,
    ];
    let m = exec(&lit, &[]);
    assert_eq!(m.x[2], 0x1234_5678_8000_0001);
    assert_eq!(m.x[3], 0xFFFF_FFFF_8000_0001);
    assert_eq!(m.x[4], 0x8000_0001);
    // prfm (immediate) is a no-op
    exec(&[ldst_uimm(3, 2, 0, 1, 0)], &[(1, 0xDEAD_0000)]);
}

#[test]
fn load_store_pair() {
    let a = DATA + 0x400;
    let mut m = machine(&[
        ldstp(2, F, 2, 2, 3, 1, 2),    // stp x2, x3, [x1, #16]
        ldstp(2, T, 2, 4, 5, 1, 2),    // ldp x4, x5, [x1, #16]
        ldstp(0, F, 3, 2, 3, 1, -2),   // stp w2, w3, [x1, #-8]!
        ldstp(1, T, 1, 6, 7, 1, 4),    // ldpsw x6, x7, [x1], #16
        ldstp(0, T, 0, 8, 9, 10, 0),   // ldnp w8, w9, [x10]
        ldstp(2, F, 3, 2, 3, SP, -2),  // stp x2, x3, [sp, #-16]!
        ldstp(2, T, 1, 11, 12, SP, 2), // ldp x11, x12, [sp], #16
    ]);
    m.x[1] = a;
    m.x[2] = 0x1111_2222_8000_0000;
    m.x[3] = 0x3333_4444_7FFF_FFFF;
    m.x[10] = a + 16;
    let sp = m.sp;
    assert!(matches!(m.run(100), Stop::Breakpoint { .. }));
    assert_eq!(
        (m.x[4], m.x[5]),
        (0x1111_2222_8000_0000, 0x3333_4444_7FFF_FFFF)
    );
    assert_eq!(peek(&m, a - 8, 8), 0x7FFF_FFFF_8000_0000);
    assert_eq!((m.x[6], m.x[7]), (0xFFFF_FFFF_8000_0000, 0x7FFF_FFFF));
    assert_eq!(m.x[1], a - 8 + 16);
    assert_eq!((m.x[8], m.x[9]), (0x8000_0000, 0x1111_2222));
    assert_eq!((m.x[11], m.x[12], m.sp), (m.x[2], m.x[3], sp));
}

#[test]
fn unaligned_normal_access_and_page_crossing() {
    let a = DATA + 0x1000 - 3;
    let m = exec(
        &[ldst_imm9(3, 0, 2, 1, 0, 0), ldst_imm9(3, 1, 3, 1, 0, 0)],
        &[(1, a), (2, 0x0102_0304_0506_0708)],
    );
    assert_eq!(m.x[3], 0x0102_0304_0506_0708);
    assert_eq!(peek(&m, DATA + 0x1000, 1), 0x05);
}

#[test]
fn constrained_unpredictable_forms_stop() {
    for w in [
        ldst_imm9(3, 1, 1, 1, 8, 3), // ldr x1, [x1, #8]!
        ldst_imm9(3, 0, 1, 1, 8, 1), // str x1, [x1], #8
        ldstp(2, T, 2, 3, 3, 1, 0),  // ldp x3, x3, [x1]
        ldstp(2, F, 3, 1, 2, 1, 2),  // stp x1, x2, [x1, #16]!
        stxr(3, 2, 2, 1),            // stxr w2, x2, [x1]
    ] {
        let (m, stop) = stop_of(&[w], &[(1, DATA)]);
        assert_eq!(stop, Stop::Unpredictable { pc: CODE, word: w });
        assert_eq!(m.pc, CODE);
    }
    // writeback with SP as base onto Rt = 31 (XZR) is fine
    exec(&[ldst_imm9(3, 0, 31, SP, -16, 3)], &[]);
}

// ---- exclusives, atomics, ordering -----------------------------------------

#[test]
fn exclusives_single_core() {
    let a = DATA + 0x800;
    let m = exec(
        &[
            ldxr(3, 2, 1), // ldxr x2, [x1]
            add_imm(T, F, F, 2, 2, 1, F),
            stxr(3, 3, 2, 1), // stxr w3, x2, [x1]: succeeds
            stxr(3, 4, 2, 1), // again: no reservation, fails
            ldxr(2, 5, 1),    // ldxr w5, [x1]
            0xD503_3F5F,      // clrex
            stxr(2, 6, 5, 1), // fails after clrex
            ldxr(2, 7, 1),
            stxr(3, 11, 2, 1), // size differs from the reservation: fails
            ldxr(0, 9, 1),     // ldxrb
            SVC0,              // a syscall clears the monitor (getpid)
            stxr(0, 10, 9, 1),
        ],
        &[(1, a), (8, 172)],
    );
    assert_eq!(peek(&m, a, 8), 1);
    assert_eq!((m.x[3], m.x[4], m.x[6], m.x[11], m.x[10]), (0, 1, 1, 1, 1));
}

#[test]
fn exclusive_pairs_and_acquire_release() {
    let a = DATA + 0x900;
    let ldaxp = excl(3, F, T, T, 31, T, 3, 1, 2); // ldaxp x2, x3, [x1]
    let stlxp = excl(3, F, F, T, 4, T, 6, 1, 5); // stlxp w4, x5, x6, [x1]
    let ldar = excl(3, T, T, F, 31, T, 31, 1, 7);
    let stlr = excl(2, T, F, F, 31, T, 31, 1, 8);
    let m = exec(
        &[ldaxp, stlxp, ldar, stlr],
        &[(1, a), (5, 0xAA), (6, 0xBB), (8, 0xFFFF_FFFF_1234_5678)],
    );
    assert_eq!((m.x[2], m.x[3], m.x[4]), (0, 0, 0));
    assert_eq!(m.x[7], 0xAA);
    assert_eq!((peek(&m, a, 8), peek(&m, a + 8, 8)), (0x1234_5678, 0xBB));
    // exclusives must be aligned (pairs to their total size)
    for (w, at) in [(ldxr(3, 2, 1), a + 4), (ldaxp, a + 8), (ldar, a + 1)] {
        let (_, stop) = stop_of(&[w], &[(1, at)]);
        assert_eq!(
            stop,
            Stop::Signal {
                sig: Signal::Bus,
                pc: CODE,
                addr: at
            }
        );
    }
}

#[test]
fn atomics_and_cas() {
    let a = DATA + 0xA00;
    let cas = excl(3, T, F, T, 2, F, 31, 1, 3); // cas x2, x3, [x1]
    let casw = excl(2, T, F, T, 4, F, 31, 1, 5); // cas w4, w5, [x1]
    let mut m = machine(&[cas, cas, casw]);
    poke(&mut m, a, &5u64.to_le_bytes());
    m.x[1] = a;
    m.x[2] = 5;
    m.x[3] = 9;
    m.x[4] = 0xFFFF_FFFF_0000_0009;
    m.x[5] = 0xAAAA_AAAA_0000_0007;
    assert!(matches!(m.run(10), Stop::Breakpoint { .. }));
    // first: 5 == 5, stores 9, x2 = 5; second: 9 != 5, x2 = 9; then w: 9 == 9, stores 7
    assert_eq!((m.x[2], m.x[4]), (9, 9));
    assert_eq!(peek(&m, a, 8), 7);

    let at = |opc: u32, o3: bool, old: u64, s: u64, size: u32| {
        let mut m = machine(&[atomic(size, o3, opc, 2, 1, 3)]);
        poke(&mut m, a, &old.to_le_bytes());
        m.x[1] = a;
        m.x[2] = s;
        assert!(matches!(m.run(10), Stop::Breakpoint { .. }));
        (m.x[3], peek(&m, a, 8))
    };
    assert_eq!(at(0, F, 5, 3, 3), (5, 8)); // ldadd
    assert_eq!(at(1, F, 0xFF, 0x0F, 3), (0xFF, 0xF0)); // ldclr
    assert_eq!(at(2, F, 0xFF, 0x0F, 3), (0xFF, 0xF0)); // ldeor
    assert_eq!(at(3, F, 0xF0, 0x0F, 3), (0xF0, 0xFF)); // ldset
    assert_eq!(at(4, F, ONES, 1, 3), (ONES, 1)); // ldsmax: -1 vs 1
    assert_eq!(at(5, F, ONES, 1, 3), (ONES, ONES)); // ldsmin
    assert_eq!(at(6, F, ONES, 1, 3), (ONES, ONES)); // ldumax
    assert_eq!(at(7, F, ONES, 1, 3), (ONES, 1)); // ldumin
    assert_eq!(at(0, T, 5, 6, 3), (5, 6)); // swp
    // byte forms: ldsmaxb compares as i8; the upper bytes are untouched
    assert_eq!(at(4, F, 0x1180, 0x7F, 0), (0x80, 0x117F));
    assert_eq!(at(0, F, 0x11FF, 1, 0), (0xFF, 0x1100));
    // ldaddw: the result register is a W register
    assert_eq!(at(0, F, 0xFFFF_FFFF, 1, 2), (0xFFFF_FFFF, 0));
}

// ---- system -------------------------------------------------------------

#[test]
fn system_registers_hints_barriers() {
    let m = exec(
        &[
            msr(TPIDR_EL0, 1),
            mrs(2, TPIDR_EL0),
            msr(NZCV, 3),
            mrs(4, NZCV),
            0xD503_201F, // nop
            0xD503_233F, // paciasp (hint space)
            0xD503_241F, // bti
            0xD503_3BBF, // dmb ish
            0xD503_3F9F, // dsb sy
            0xD503_3FDF, // isb
        ],
        &[(1, 0x7F00_DEAD_BEEF), (3, 0xF000_0000 | 0x0FFF)],
    );
    assert_eq!((m.x[2], m.tpidr), (0x7F00_DEAD_BEEF, 0x7F00_DEAD_BEEF));
    assert_eq!(m.x[4], 0xF000_0000);
    assert_eq!(m.nzcv(), [T, T, T, T]);
}

// ---- stops ----------------------------------------------------------------

#[test]
fn unknown_encodings_stop_with_word_and_pc() {
    for w in [
        0x1EE2_0820u32, // fmul h0, h1, h2 (half precision)
        0xFFFF_FFFF,
        0x4E20_8400, // add v0.16b, v0.16b, v0.16b (Advanced SIMD)
        0xD69F_03E0, // eret
        0x3D80_0000, // str q0, [x0]
        0xD500_401F, // cfinv (FEAT_FlagM)
        0xD538_0000, // mrs x0, midr_el1
        0xD400_0002, // hvc #0
    ] {
        let (m, stop) = stop_of(&[movz(T, 0, 1, 0), w], &[]);
        assert_eq!(
            stop,
            Stop::Unsupported {
                pc: CODE + 4,
                word: w
            }
        );
        assert_eq!((m.pc, m.x[0]), (CODE + 4, 1));
        let text = stop.to_string();
        assert!(
            text.contains(&format!("{w:#010x}")) && text.contains("0x10004"),
            "{text}"
        );
    }
}

#[test]
fn faults_and_traps() {
    // udf #0: SIGILL
    assert_eq!(
        stop_of(&[0x0000_0000], &[]).1,
        Stop::Signal {
            sig: Signal::Ill,
            pc: CODE,
            addr: CODE
        }
    );
    // brk #0x3E8
    assert_eq!(
        stop_of(&[brk(0x3E8)], &[]).1,
        Stop::Breakpoint {
            pc: CODE,
            imm: 0x3E8
        }
    );
    // load from unmapped memory
    let w = ldst_uimm(3, 1, 0, 1, 0);
    let (m, stop) = stop_of(&[w], &[(1, 0x123_4567)]);
    assert_eq!(
        stop,
        Stop::Signal {
            sig: Signal::Segv,
            pc: CODE,
            addr: 0x123_4567
        }
    );
    assert_eq!(m.x[0], 0);
    // store to the read/execute code page
    let (_, stop) = stop_of(&[ldst_uimm(3, 0, 0, 1, 0)], &[(1, CODE)]);
    assert_eq!(
        stop,
        Stop::Signal {
            sig: Signal::Segv,
            pc: CODE,
            addr: CODE
        }
    );
    // a store straddling into an unmapped page writes nothing
    let end = DATA + DATA_LEN - 4;
    let (m, stop) = stop_of(&[ldst_imm9(3, 0, 2, 1, 0, 0)], &[(1, end), (2, ONES)]);
    assert_eq!(
        stop,
        Stop::Signal {
            sig: Signal::Segv,
            pc: CODE,
            addr: DATA + DATA_LEN
        }
    );
    assert_eq!(peek(&m, end, 4), 0);
    // fetch from a page without PROT_EXEC
    let (_, stop) = stop_of(&[br(0, 1)], &[(1, DATA)]);
    assert_eq!(
        stop,
        Stop::Signal {
            sig: Signal::Segv,
            pc: DATA,
            addr: DATA
        }
    );
    // misaligned PC
    let (_, stop) = stop_of(&[br(0, 1)], &[(1, CODE + 2)]);
    assert_eq!(
        stop,
        Stop::Signal {
            sig: Signal::Bus,
            pc: CODE + 2,
            addr: CODE + 2
        }
    );
    // SP as base must be 16-byte aligned
    let (_, stop) = stop_of(
        &[add_imm(T, T, F, SP, SP, 8, F), ldst_uimm(3, 1, 0, SP, 0)],
        &[],
    );
    let sp = DATA + DATA_LEN / 2 - 8;
    assert_eq!(
        stop,
        Stop::Signal {
            sig: Signal::Bus,
            pc: CODE + 4,
            addr: sp
        }
    );
    // ...but SP arithmetic itself may misalign it
    exec(
        &[
            add_imm(T, T, F, SP, SP, 8, F),
            add_imm(T, F, F, SP, SP, 8, F),
            ldst_uimm(3, 1, 0, SP, 0),
        ],
        &[],
    );
    // step limit
    let mut m = machine(&[b_imm(F, 0)]);
    assert_eq!(m.run(5), Stop::StepLimit);
    assert_eq!((m.steps, m.pc), (5, CODE));
    // resume after a breakpoint
    let mut m = machine(&[brk(1), movz(T, 0, 3, 0)]);
    assert_eq!(m.run(10), Stop::Breakpoint { pc: CODE, imm: 1 });
    m.pc += 4;
    assert_eq!(
        m.run(10),
        Stop::Breakpoint {
            pc: CODE + 8,
            imm: 0
        }
    );
    assert_eq!(m.x[0], 3);
}

#[test]
fn write_only_pages_are_readable() {
    // arm64 Linux maps PROT_WRITE alone as read/write.
    let at = DATA + DATA_LEN;
    let mut m = machine(&[ldst_uimm(3, 0, 2, 1, 0), ldst_uimm(3, 1, 3, 1, 0)]);
    assert!(m.mem.map(at, 0x1000, a64_sim::mem::PROT_WRITE));
    m.x[1] = at;
    m.x[2] = 0x55;
    assert!(matches!(m.run(10), Stop::Breakpoint { .. }));
    assert_eq!(m.x[3], 0x55);
    // ...but not executable
    let (_, stop) = stop_of(&[br(0, 1)], &[(1, DATA)]);
    assert!(matches!(
        stop,
        Stop::Signal {
            sig: Signal::Segv,
            ..
        }
    ));
}

#[test]
fn unsupported_syscall_keeps_the_monitor() {
    // ldxr; svc (clone: unsupported, stops); the host skips it; stxr succeeds.
    let a = DATA + 0x800;
    let mut m = machine(&[ldxr(3, 2, 1), SVC0, stxr(3, 3, 2, 1)]);
    m.x[1] = a;
    m.x[8] = 220;
    assert!(matches!(m.run(10), Stop::Syscall { nr: 220, .. }));
    assert_eq!(m.pc, CODE + 4);
    m.pc += 4;
    assert!(matches!(m.run(10), Stop::Breakpoint { .. }));
    assert_eq!(m.x[3], 0, "store-exclusive succeeded");
}

/// `openat` of `/dev/urandom` (read-only) gives a descriptor from 3 whose reads come from the
/// `getrandom` generator; any other path is `ENOENT`, a write mode `EACCES`, and a closed
/// descriptor `EBADF`. `getrandom_errno` and `urandom` model their absence (#168).
#[test]
fn openat_dev_urandom() {
    let a = DATA + 0x800;
    // One syscall with x0, x1 = `a` (x0 = `a`, x1 = 8 for getrandom), x2; gives x0 after it.
    let sys = |m: &mut a64_sim::Machine, nr: u64, x0: u64, x2: u64| {
        m.pc = CODE;
        let x1 = if nr == 278 { 8 } else { a };
        (m.x[0], m.x[1], m.x[2], m.x[8]) = (x0, x1, x2, nr);
        assert!(matches!(m.run(10), Stop::Breakpoint { .. }));
        m.x[0]
    };
    let at = (-100i64) as u64;
    let with_path = |path: &[u8]| {
        let mut m = machine(&[SVC0]);
        m.mem.write(a, path, false).unwrap();
        m
    };
    let mut m = with_path(b"/dev/urandom\0");
    assert_eq!(sys(&mut m, 56, at, 0o2000000), 3);
    assert_eq!(m.urandom_fds, [3]);
    assert_eq!(sys(&mut m, 63, 3, 8), 8);
    let mut got = [0u8; 8];
    m.mem.read(a, &mut got, a64_sim::mem::PROT_READ).unwrap();
    assert_ne!(&got, b"/dev/ura");
    assert_eq!(sys(&mut m, 57, 3, 0), 0);
    assert!(m.urandom_fds.is_empty());
    assert_eq!(sys(&mut m, 57, 3, 0), 9u64.wrapping_neg());
    assert_eq!(sys(&mut m, 63, 3, 8), 9u64.wrapping_neg());
    let enoent = 2u64.wrapping_neg();
    let mut m = with_path(b"/dev/random\0");
    assert_eq!(sys(&mut m, 56, at, 0), enoent);
    let mut m = with_path(b"/dev/urandom\0");
    assert_eq!(sys(&mut m, 56, at, 2), 13u64.wrapping_neg());
    m.cfg.urandom = false;
    assert_eq!(sys(&mut m, 56, at, 0), enoent);
    assert_eq!(sys(&mut m, 278, a, 0), 8);
    m.cfg.getrandom_errno = 38;
    assert_eq!(sys(&mut m, 278, a, 0), 38u64.wrapping_neg());
}
