//! Golden encodings for every form the encoder emits.
//!
//! The expected words are not computed by the crate. Each one is assembled
//! here from the encoding diagram of its class in the Arm ARM (DDI 0487,
//! C4.1), written out as a list of `(high bit, low bit, value)` fields that
//! must cover bits 31..0 exactly once, in order. The fixed opcode bits are
//! copied from the diagrams, not from the encoder.
//!
//! `reference.rs` checks a second, independent set: well-known encodings
//! as disassemblers print them.

use cg_a64::*;
use std::collections::BTreeSet;

/// A word from diagram fields `(hi, lo, value)`, listed from bit 31 down.
fn w(fields: &[(u32, u32, u32)]) -> u32 {
    let mut next = 31i32;
    let mut word = 0u32;
    for &(hi, lo, v) in fields {
        assert_eq!(hi as i32, next, "fields must be contiguous from bit 31");
        assert!(hi >= lo);
        let width = hi - lo + 1;
        assert!(
            width == 32 || v < (1 << width),
            "field {hi}:{lo} value {v:#x}"
        );
        word |= v << lo;
        next = lo as i32 - 1;
    }
    assert_eq!(next, -1, "fields must end at bit 0");
    word
}

// Encoding diagrams, one per class. Field names as in the Arm ARM.

fn addsub_imm(sf: u32, op: u32, s: u32, sh: u32, imm12: u32, rn: u32, rd: u32) -> u32 {
    w(&[
        (31, 31, sf),
        (30, 30, op),
        (29, 29, s),
        (28, 23, 0b100010),
        (22, 22, sh),
        (21, 10, imm12),
        (9, 5, rn),
        (4, 0, rd),
    ])
}

#[allow(clippy::too_many_arguments)]
fn addsub_shifted(
    sf: u32,
    op: u32,
    s: u32,
    shift: u32,
    rm: u32,
    imm6: u32,
    rn: u32,
    rd: u32,
) -> u32 {
    w(&[
        (31, 31, sf),
        (30, 30, op),
        (29, 29, s),
        (28, 24, 0b01011),
        (23, 22, shift),
        (21, 21, 0),
        (20, 16, rm),
        (15, 10, imm6),
        (9, 5, rn),
        (4, 0, rd),
    ])
}

#[allow(clippy::too_many_arguments)]
fn addsub_ext(sf: u32, op: u32, s: u32, rm: u32, option: u32, imm3: u32, rn: u32, rd: u32) -> u32 {
    w(&[
        (31, 31, sf),
        (30, 30, op),
        (29, 29, s),
        (28, 24, 0b01011),
        (23, 22, 0b00),
        (21, 21, 1),
        (20, 16, rm),
        (15, 13, option),
        (12, 10, imm3),
        (9, 5, rn),
        (4, 0, rd),
    ])
}

fn addsub_carry(sf: u32, op: u32, s: u32, rm: u32, rn: u32, rd: u32) -> u32 {
    w(&[
        (31, 31, sf),
        (30, 30, op),
        (29, 29, s),
        (28, 21, 0b11010000),
        (20, 16, rm),
        (15, 10, 0),
        (9, 5, rn),
        (4, 0, rd),
    ])
}

#[allow(clippy::too_many_arguments)]
fn logical_imm(sf: u32, opc: u32, n: u32, immr: u32, imms: u32, rn: u32, rd: u32) -> u32 {
    w(&[
        (31, 31, sf),
        (30, 29, opc),
        (28, 23, 0b100100),
        (22, 22, n),
        (21, 16, immr),
        (15, 10, imms),
        (9, 5, rn),
        (4, 0, rd),
    ])
}

#[allow(clippy::too_many_arguments)]
fn logical_shifted(
    sf: u32,
    opc: u32,
    shift: u32,
    n: u32,
    rm: u32,
    imm6: u32,
    rn: u32,
    rd: u32,
) -> u32 {
    w(&[
        (31, 31, sf),
        (30, 29, opc),
        (28, 24, 0b01010),
        (23, 22, shift),
        (21, 21, n),
        (20, 16, rm),
        (15, 10, imm6),
        (9, 5, rn),
        (4, 0, rd),
    ])
}

fn move_wide(sf: u32, opc: u32, hw: u32, imm16: u32, rd: u32) -> u32 {
    w(&[
        (31, 31, sf),
        (30, 29, opc),
        (28, 23, 0b100101),
        (22, 21, hw),
        (20, 5, imm16),
        (4, 0, rd),
    ])
}

fn bitfield(sf: u32, opc: u32, n: u32, immr: u32, imms: u32, rn: u32, rd: u32) -> u32 {
    w(&[
        (31, 31, sf),
        (30, 29, opc),
        (28, 23, 0b100110),
        (22, 22, n),
        (21, 16, immr),
        (15, 10, imms),
        (9, 5, rn),
        (4, 0, rd),
    ])
}

fn extract(sf: u32, n: u32, rm: u32, imms: u32, rn: u32, rd: u32) -> u32 {
    w(&[
        (31, 31, sf),
        (30, 29, 0b00),
        (28, 23, 0b100111),
        (22, 22, n),
        (21, 21, 0),
        (20, 16, rm),
        (15, 10, imms),
        (9, 5, rn),
        (4, 0, rd),
    ])
}

fn dp2(sf: u32, rm: u32, opcode: u32, rn: u32, rd: u32) -> u32 {
    w(&[
        (31, 31, sf),
        (30, 30, 0),
        (29, 29, 0),
        (28, 21, 0b11010110),
        (20, 16, rm),
        (15, 10, opcode),
        (9, 5, rn),
        (4, 0, rd),
    ])
}

fn dp1(sf: u32, opcode: u32, rn: u32, rd: u32) -> u32 {
    w(&[
        (31, 31, sf),
        (30, 30, 1),
        (29, 29, 0),
        (28, 21, 0b11010110),
        (20, 16, 0b00000),
        (15, 10, opcode),
        (9, 5, rn),
        (4, 0, rd),
    ])
}

#[allow(clippy::too_many_arguments)]
fn dp3(sf: u32, op31: u32, rm: u32, o0: u32, ra: u32, rn: u32, rd: u32) -> u32 {
    w(&[
        (31, 31, sf),
        (30, 29, 0b00),
        (28, 24, 0b11011),
        (23, 21, op31),
        (20, 16, rm),
        (15, 15, o0),
        (14, 10, ra),
        (9, 5, rn),
        (4, 0, rd),
    ])
}

#[allow(clippy::too_many_arguments)]
fn cond_select(sf: u32, op: u32, rm: u32, cond: u32, op2: u32, rn: u32, rd: u32) -> u32 {
    w(&[
        (31, 31, sf),
        (30, 30, op),
        (29, 29, 0),
        (28, 21, 0b11010100),
        (20, 16, rm),
        (15, 12, cond),
        (11, 10, op2),
        (9, 5, rn),
        (4, 0, rd),
    ])
}

/// Conditional compare; `imm` selects the immediate form (bit 11).
#[allow(clippy::too_many_arguments)]
fn cond_compare(sf: u32, op: u32, rm_imm5: u32, cond: u32, imm: u32, rn: u32, nzcv: u32) -> u32 {
    w(&[
        (31, 31, sf),
        (30, 30, op),
        (29, 29, 1),
        (28, 21, 0b11010010),
        (20, 16, rm_imm5),
        (15, 12, cond),
        (11, 11, imm),
        (10, 10, 0),
        (9, 5, rn),
        (4, 4, 0),
        (3, 0, nzcv),
    ])
}

fn pcrel(op: u32, immlo: u32, immhi: u32, rd: u32) -> u32 {
    w(&[
        (31, 31, op),
        (30, 29, immlo),
        (28, 24, 0b10000),
        (23, 5, immhi),
        (4, 0, rd),
    ])
}

fn ldst_uimm(size: u32, v: u32, opc: u32, imm12: u32, rn: u32, rt: u32) -> u32 {
    w(&[
        (31, 30, size),
        (29, 27, 0b111),
        (26, 26, v),
        (25, 24, 0b01),
        (23, 22, opc),
        (21, 10, imm12),
        (9, 5, rn),
        (4, 0, rt),
    ])
}

/// Unscaled (`idx` 00), post-indexed (01) and pre-indexed (11) forms.
#[allow(clippy::too_many_arguments)]
fn ldst_imm9(size: u32, v: u32, opc: u32, imm9: u32, idx: u32, rn: u32, rt: u32) -> u32 {
    w(&[
        (31, 30, size),
        (29, 27, 0b111),
        (26, 26, v),
        (25, 24, 0b00),
        (23, 22, opc),
        (21, 21, 0),
        (20, 12, imm9),
        (11, 10, idx),
        (9, 5, rn),
        (4, 0, rt),
    ])
}

#[allow(clippy::too_many_arguments)]
fn ldst_reg(size: u32, v: u32, opc: u32, rm: u32, option: u32, s: u32, rn: u32, rt: u32) -> u32 {
    w(&[
        (31, 30, size),
        (29, 27, 0b111),
        (26, 26, v),
        (25, 24, 0b00),
        (23, 22, opc),
        (21, 21, 1),
        (20, 16, rm),
        (15, 13, option),
        (12, 12, s),
        (11, 10, 0b10),
        (9, 5, rn),
        (4, 0, rt),
    ])
}

fn ldr_lit(opc: u32, v: u32, imm19: u32, rt: u32) -> u32 {
    w(&[
        (31, 30, opc),
        (29, 27, 0b011),
        (26, 26, v),
        (25, 24, 0b00),
        (23, 5, imm19),
        (4, 0, rt),
    ])
}

/// Pair: `mode` 001 post-indexed, 010 signed offset, 011 pre-indexed.
#[allow(clippy::too_many_arguments)]
fn ldst_pair(opc: u32, v: u32, mode: u32, l: u32, imm7: u32, rt2: u32, rn: u32, rt: u32) -> u32 {
    w(&[
        (31, 30, opc),
        (29, 27, 0b101),
        (26, 26, v),
        (25, 23, mode),
        (22, 22, l),
        (21, 15, imm7),
        (14, 10, rt2),
        (9, 5, rn),
        (4, 0, rt),
    ])
}

/// Load/store exclusive and ordered, and compare-and-swap (one diagram).
#[allow(clippy::too_many_arguments)]
fn ldst_excl(
    size: u32,
    o2: u32,
    l: u32,
    o1: u32,
    rs: u32,
    o0: u32,
    rt2: u32,
    rn: u32,
    rt: u32,
) -> u32 {
    w(&[
        (31, 30, size),
        (29, 24, 0b001000),
        (23, 23, o2),
        (22, 22, l),
        (21, 21, o1),
        (20, 16, rs),
        (15, 15, o0),
        (14, 10, rt2),
        (9, 5, rn),
        (4, 0, rt),
    ])
}

#[allow(clippy::too_many_arguments)]
fn atomic(size: u32, a: u32, r: u32, rs: u32, o3: u32, opc: u32, rn: u32, rt: u32) -> u32 {
    w(&[
        (31, 30, size),
        (29, 27, 0b111),
        (26, 26, 0),
        (25, 24, 0b00),
        (23, 23, a),
        (22, 22, r),
        (21, 21, 1),
        (20, 16, rs),
        (15, 15, o3),
        (14, 12, opc),
        (11, 10, 0b00),
        (9, 5, rn),
        (4, 0, rt),
    ])
}

fn b_imm(op: u32, imm26: u32) -> u32 {
    w(&[(31, 31, op), (30, 26, 0b00101), (25, 0, imm26)])
}

fn b_cond(imm19: u32, cond: u32) -> u32 {
    w(&[
        (31, 24, 0b01010100),
        (23, 5, imm19),
        (4, 4, 0),
        (3, 0, cond),
    ])
}

fn cbz(sf: u32, op: u32, imm19: u32, rt: u32) -> u32 {
    w(&[
        (31, 31, sf),
        (30, 25, 0b011010),
        (24, 24, op),
        (23, 5, imm19),
        (4, 0, rt),
    ])
}

fn tbz(b5: u32, op: u32, b40: u32, imm14: u32, rt: u32) -> u32 {
    w(&[
        (31, 31, b5),
        (30, 25, 0b011011),
        (24, 24, op),
        (23, 19, b40),
        (18, 5, imm14),
        (4, 0, rt),
    ])
}

/// Unconditional branch (register): opc 0000 BR, 0001 BLR, 0010 RET.
fn br_reg(opc: u32, rn: u32) -> u32 {
    w(&[
        (31, 25, 0b1101011),
        (24, 21, opc),
        (20, 16, 0b11111),
        (15, 10, 0b000000),
        (9, 5, rn),
        (4, 0, 0b00000),
    ])
}

/// Exception generation: opc 000 + LL 01 is SVC, opc 001 + LL 00 is BRK.
fn exception(opc: u32, imm16: u32, ll: u32) -> u32 {
    w(&[
        (31, 24, 0b11010100),
        (23, 21, opc),
        (20, 5, imm16),
        (4, 2, 0),
        (1, 0, ll),
    ])
}

/// System instructions: hints, barriers and system register moves.
#[allow(clippy::too_many_arguments)]
fn system(l: u32, op0: u32, op1: u32, crn: u32, crm: u32, op2: u32, rt: u32) -> u32 {
    w(&[
        (31, 22, 0b1101010100),
        (21, 21, l),
        (20, 19, op0),
        (18, 16, op1),
        (15, 12, crn),
        (11, 8, crm),
        (7, 5, op2),
        (4, 0, rt),
    ])
}

fn fp_dp2(ftype: u32, rm: u32, opcode: u32, rn: u32, rd: u32) -> u32 {
    w(&[
        (31, 31, 0),
        (30, 30, 0),
        (29, 29, 0),
        (28, 24, 0b11110),
        (23, 22, ftype),
        (21, 21, 1),
        (20, 16, rm),
        (15, 12, opcode),
        (11, 10, 0b10),
        (9, 5, rn),
        (4, 0, rd),
    ])
}

fn fp_dp1(ftype: u32, opcode: u32, rn: u32, rd: u32) -> u32 {
    w(&[
        (31, 24, 0b00011110),
        (23, 22, ftype),
        (21, 21, 1),
        (20, 15, opcode),
        (14, 10, 0b10000),
        (9, 5, rn),
        (4, 0, rd),
    ])
}

fn fp_cmp(ftype: u32, rm: u32, rn: u32, opcode2: u32) -> u32 {
    w(&[
        (31, 24, 0b00011110),
        (23, 22, ftype),
        (21, 21, 1),
        (20, 16, rm),
        (15, 14, 0b00),
        (13, 10, 0b1000),
        (9, 5, rn),
        (4, 0, opcode2),
    ])
}

fn fp_csel(ftype: u32, rm: u32, cond: u32, rn: u32, rd: u32) -> u32 {
    w(&[
        (31, 24, 0b00011110),
        (23, 22, ftype),
        (21, 21, 1),
        (20, 16, rm),
        (15, 12, cond),
        (11, 10, 0b11),
        (9, 5, rn),
        (4, 0, rd),
    ])
}

#[allow(clippy::too_many_arguments)]
fn fp_int(sf: u32, ftype: u32, rmode: u32, opcode: u32, rn: u32, rd: u32) -> u32 {
    w(&[
        (31, 31, sf),
        (30, 30, 0),
        (29, 29, 0),
        (28, 24, 0b11110),
        (23, 22, ftype),
        (21, 21, 1),
        (20, 19, rmode),
        (18, 16, opcode),
        (15, 10, 0),
        (9, 5, rn),
        (4, 0, rd),
    ])
}

// Short names for the cases.

const X0: Reg = Reg::X0;
const X1: Reg = Reg::X1;
const X2: Reg = Reg::X2;
const X3: Reg = Reg::X3;
const X5: Reg = Reg::X5;
const X17: Reg = Reg::X17;
const X29: Reg = Reg::X29;
const X30: Reg = Reg::X30;
const SP: Reg = Reg::SP;
const ZR: Reg = Reg::ZR;
const V0: VReg = VReg::V0;
const V1: VReg = VReg::V1;
const V2: VReg = VReg::V2;
const V31: VReg = VReg::V31;
use Width::{W as W32, X as X64};

/// Two's complement of `v` in `bits` bits (for signed offset fields).
fn tc(v: i64, bits: u32) -> u32 {
    (v as u32) & ((1u32 << bits) - 1)
}

fn cases() -> Vec<(Inst, u32)> {
    use AddSub::*;
    let mut c: Vec<(Inst, u32)> = Vec::new();

    // Add/subtract (immediate).
    let asi = |op, s, w, rd, rn, imm| Inst::AddSubImm {
        op,
        s,
        w,
        rd,
        rn,
        imm,
    };
    c.push((
        asi(Add, false, X64, X0, X1, 1),
        addsub_imm(1, 0, 0, 0, 1, 1, 0),
    ));
    c.push((
        asi(Add, false, X64, SP, SP, 16),
        addsub_imm(1, 0, 0, 0, 16, 31, 31),
    ));
    c.push((
        asi(Sub, false, X64, X0, SP, 4095),
        addsub_imm(1, 1, 0, 0, 4095, 31, 0),
    ));
    c.push((
        asi(Sub, true, W32, X3, Reg::X4, 0x5000),
        addsub_imm(0, 1, 1, 1, 5, 4, 3),
    ));
    c.push((
        asi(Add, true, X64, ZR, X1, 0xfff000),
        addsub_imm(1, 0, 1, 1, 0xfff, 1, 31),
    ));
    c.push((
        asi(Sub, true, X64, ZR, X0, 0),
        addsub_imm(1, 1, 1, 0, 0, 0, 31),
    ));

    // Add/subtract (shifted register). shift: 00 LSL, 01 LSR, 10 ASR.
    let ass = |op, s, w, rd, rn, rm, shift, amount| Inst::AddSubShifted {
        op,
        s,
        w,
        rd,
        rn,
        rm,
        shift,
        amount,
    };
    c.push((
        ass(Add, false, X64, X0, X1, X2, Shift::Lsl, 3),
        addsub_shifted(1, 0, 0, 0, 2, 3, 1, 0),
    ));
    c.push((
        ass(Sub, true, W32, X5, Reg::X6, Reg::X7, Shift::Asr, 31),
        addsub_shifted(0, 1, 1, 2, 7, 31, 6, 5),
    ));
    c.push((
        ass(Sub, false, X64, X0, ZR, X1, Shift::Lsr, 63),
        addsub_shifted(1, 1, 0, 1, 1, 63, 31, 0),
    ));
    c.push((
        ass(Add, true, X64, X30, X29, ZR, Shift::Lsl, 0),
        addsub_shifted(1, 0, 1, 0, 31, 0, 29, 30),
    ));

    // Add/subtract (extended register). option: UXTB 000 .. SXTX 111.
    let ext = [
        Extend::Uxtb,
        Extend::Uxth,
        Extend::Uxtw,
        Extend::Uxtx,
        Extend::Sxtb,
        Extend::Sxth,
        Extend::Sxtw,
        Extend::Sxtx,
    ];
    for (option, &e) in ext.iter().enumerate() {
        let amount = (option % 5) as u8;
        let i = Inst::AddSubExtended {
            op: Add,
            s: false,
            w: X64,
            rd: SP,
            rn: SP,
            rm: X2,
            ext: e,
            amount,
        };
        c.push((
            i,
            addsub_ext(1, 0, 0, 2, option as u32, amount as u32, 31, 31),
        ));
    }
    let i = Inst::AddSubExtended {
        op: Sub,
        s: true,
        w: W32,
        rd: ZR,
        rn: X1,
        rm: ZR,
        ext: Extend::Sxtb,
        amount: 4,
    };
    c.push((i, addsub_ext(0, 1, 1, 31, 0b100, 4, 1, 31)));

    // Add/subtract (with carry).
    for (op, s) in [(Add, false), (Add, true), (Sub, false), (Sub, true)] {
        let i = Inst::AddSubCarry {
            op,
            s,
            w: X64,
            rd: X0,
            rn: X1,
            rm: X2,
        };
        c.push((i, addsub_carry(1, (op == Sub) as u32, s as u32, 2, 1, 0)));
    }
    let i = Inst::AddSubCarry {
        op: Sub,
        s: false,
        w: W32,
        rd: X3,
        rn: ZR,
        rm: X5,
    };
    c.push((i, addsub_carry(0, 1, 0, 5, 31, 3)));

    // Logical (immediate). opc: 00 AND, 01 ORR, 10 EOR, 11 ANDS. The
    // (N, immr, imms) triples are worked out by hand from the definition:
    // element size from N:imms, run length imms+1, rotate right by immr.
    let li = |op, w, rd, rn, imm| Inst::LogicalImm { op, w, rd, rn, imm };
    // 0xff: 64-bit element, 8 ones, no rotation.
    c.push((
        li(LogicOp::And, X64, X0, X1, 0xff),
        logical_imm(1, 0b00, 1, 0, 7, 1, 0),
    ));
    // 1 in 32 bits: 32-bit element (imms 0b0xxxxx), 1 one.
    c.push((
        li(LogicOp::Orr, W32, X0, X1, 1),
        logical_imm(0, 0b01, 0, 0, 0, 1, 0),
    ));
    // 0x5555...: 2-bit element (imms 0b11110x), 1 one.
    c.push((
        li(LogicOp::Eor, X64, X0, X1, 0x5555_5555_5555_5555),
        logical_imm(1, 0b10, 0, 0, 0b111100, 1, 0),
    ));
    // The sign bit: 1 one rotated right by 1.
    c.push((
        li(LogicOp::Ands, X64, X0, X1, 1 << 63),
        logical_imm(1, 0b11, 1, 1, 0, 1, 0),
    ));
    // !0xf: 60 ones rotated right by 60 (left by 4); rd may be SP.
    c.push((
        li(LogicOp::And, X64, SP, X0, !0xf),
        logical_imm(1, 0b00, 1, 60, 59, 0, 31),
    ));
    // 0x00ff00ff...: 16-bit element (imms 0b10xxxx), 8 ones.
    c.push((
        li(LogicOp::Orr, X64, X2, ZR, 0x00ff_00ff_00ff_00ff),
        logical_imm(1, 0b01, 0, 0, 0b100111, 31, 2),
    ));
    // 0x0f0f0f0f in 32 bits: 8-bit element (imms 0b110xxx), 4 ones.
    c.push((
        li(LogicOp::And, W32, X1, X2, 0x0f0f_0f0f),
        logical_imm(0, 0b00, 0, 0, 0b110011, 2, 1),
    ));
    // 0xf000000f in 32 bits: 8 ones rotated right by 4.
    c.push((
        li(LogicOp::Ands, W32, ZR, X3, 0xf000_000f),
        logical_imm(0, 0b11, 0, 4, 7, 3, 31),
    ));
    // 0x6666...: 4-bit element 0110 (imms 0b1110xx), 2 ones rotated right by 3.
    c.push((
        li(LogicOp::Eor, X64, X0, X0, 0x6666_6666_6666_6666),
        logical_imm(1, 0b10, 0, 3, 0b111001, 0, 0),
    ));

    // Logical (shifted register). N inverts rm; shift 11 is ROR.
    let ops = [LogicOp::And, LogicOp::Orr, LogicOp::Eor, LogicOp::Ands];
    for (opc, &op) in ops.iter().enumerate() {
        for invert in [false, true] {
            let i = Inst::LogicalShifted {
                op,
                invert,
                w: X64,
                rd: X0,
                rn: X1,
                rm: X2,
                shift: Shift::Ror,
                amount: 5,
            };
            c.push((
                i,
                logical_shifted(1, opc as u32, 3, invert as u32, 2, 5, 1, 0),
            ));
        }
    }
    let i = Inst::LogicalShifted {
        op: LogicOp::Orr,
        invert: false,
        w: W32,
        rd: X0,
        rn: ZR,
        rm: X1,
        shift: Shift::Lsl,
        amount: 0,
    };
    c.push((i, logical_shifted(0, 0b01, 0, 0, 1, 0, 31, 0)));

    // Move wide. opc: 00 MOVN, 10 MOVZ, 11 MOVK; hw = shift / 16.
    let mw = |op, w, rd, imm, shift| Inst::MoveWide {
        op,
        w,
        rd,
        imm,
        shift,
    };
    c.push((
        mw(MovOp::Movz, X64, X0, 0x1234, 48),
        move_wide(1, 0b10, 3, 0x1234, 0),
    ));
    c.push((mw(MovOp::Movn, W32, X1, 0, 0), move_wide(0, 0b00, 0, 0, 1)));
    c.push((
        mw(MovOp::Movk, X64, X2, 0xffff, 16),
        move_wide(1, 0b11, 1, 0xffff, 2),
    ));
    c.push((
        mw(MovOp::Movk, W32, X17, 0xbeef, 16),
        move_wide(0, 0b11, 1, 0xbeef, 17),
    ));
    c.push((
        mw(MovOp::Movn, X64, X30, 0x8000, 32),
        move_wide(1, 0b00, 2, 0x8000, 30),
    ));

    // Bitfield. opc: 00 SBFM, 01 BFM, 10 UBFM; N = sf.
    let bf = |op, w, rd, rn, immr, imms| Inst::Bitfield {
        op,
        w,
        rd,
        rn,
        immr,
        imms,
    };
    c.push((
        bf(BitfieldOp::Sbfm, X64, X0, X1, 0, 31),
        bitfield(1, 0b00, 1, 0, 31, 1, 0),
    ));
    c.push((
        bf(BitfieldOp::Bfm, W32, X0, X1, 28, 3),
        bitfield(0, 0b01, 0, 28, 3, 1, 0),
    ));
    c.push((
        bf(BitfieldOp::Ubfm, X64, X0, X1, 61, 60),
        bitfield(1, 0b10, 1, 61, 60, 1, 0),
    ));
    c.push((
        bf(BitfieldOp::Ubfm, W32, X3, X5, 31, 31),
        bitfield(0, 0b10, 0, 31, 31, 5, 3),
    ));

    // Extract.
    let ex = |w, rd, rn, rm, lsb| Inst::Extract { w, rd, rn, rm, lsb };
    c.push((ex(X64, X0, X1, X2, 7), extract(1, 1, 2, 7, 1, 0)));
    c.push((
        ex(W32, X3, Reg::X4, Reg::X4, 31),
        extract(0, 0, 4, 31, 4, 3),
    ));

    // Data-processing (1 source).
    let d1 = |op, w, rd, rn| Inst::DataProc1 { op, w, rd, rn };
    for (op, opc_w, opc_x) in [
        (Dp1Op::Rbit, Some(0b000000), 0b000000),
        (Dp1Op::Rev16, Some(0b000001), 0b000001),
        (Dp1Op::Rev32, None, 0b000010),
        (Dp1Op::Rev, Some(0b000010), 0b000011),
        (Dp1Op::Clz, Some(0b000100), 0b000100),
        (Dp1Op::Cls, Some(0b000101), 0b000101),
    ] {
        c.push((d1(op, X64, X0, X1), dp1(1, opc_x, 1, 0)));
        if let Some(o) = opc_w {
            c.push((d1(op, W32, X2, X3), dp1(0, o, 3, 2)));
        }
    }

    // Data-processing (2 source).
    let d2 = |op, w, rd, rn, rm| Inst::DataProc2 { op, w, rd, rn, rm };
    for (op, opcode) in [
        (Dp2Op::Udiv, 0b000010),
        (Dp2Op::Sdiv, 0b000011),
        (Dp2Op::Lslv, 0b001000),
        (Dp2Op::Lsrv, 0b001001),
        (Dp2Op::Asrv, 0b001010),
        (Dp2Op::Rorv, 0b001011),
    ] {
        c.push((d2(op, X64, X0, X1, X2), dp2(1, 2, opcode, 1, 0)));
        c.push((d2(op, W32, X5, X3, ZR), dp2(0, 31, opcode, 3, 5)));
    }

    // Data-processing (3 source).
    let d3 = |op, w, rd, rn, rm, ra| Inst::DataProc3 {
        op,
        w,
        rd,
        rn,
        rm,
        ra,
    };
    for (op, op31, o0) in [
        (Dp3Op::Madd, 0b000, 0),
        (Dp3Op::Msub, 0b000, 1),
        (Dp3Op::Smaddl, 0b001, 0),
        (Dp3Op::Smsubl, 0b001, 1),
        (Dp3Op::Umaddl, 0b101, 0),
        (Dp3Op::Umsubl, 0b101, 1),
    ] {
        c.push((d3(op, X64, X0, X1, X2, X3), dp3(1, op31, 2, o0, 3, 1, 0)));
    }
    c.push((
        d3(Dp3Op::Smulh, X64, X0, X1, X2, ZR),
        dp3(1, 0b010, 2, 0, 31, 1, 0),
    ));
    c.push((
        d3(Dp3Op::Umulh, X64, X0, X1, X2, ZR),
        dp3(1, 0b110, 2, 0, 31, 1, 0),
    ));
    c.push((
        d3(Dp3Op::Madd, W32, X0, X1, X2, ZR),
        dp3(0, 0b000, 2, 0, 31, 1, 0),
    ));
    c.push((
        d3(Dp3Op::Msub, W32, X5, X17, X29, X30),
        dp3(0, 0b000, 29, 1, 30, 17, 5),
    ));

    // Conditional select. (op, op2): CSEL 0/00, CSINC 0/01, CSINV 1/00, CSNEG 1/01.
    for (op, o, o2) in [
        (CondSelOp::Csel, 0, 0b00),
        (CondSelOp::Csinc, 0, 0b01),
        (CondSelOp::Csinv, 1, 0b00),
        (CondSelOp::Csneg, 1, 0b01),
    ] {
        for cond in Cond::ALL {
            let i = Inst::CondSelect {
                op,
                w: X64,
                rd: X0,
                rn: X1,
                rm: X2,
                cond,
            };
            c.push((i, cond_select(1, o, 2, cond as u32, o2, 1, 0)));
        }
        let i = Inst::CondSelect {
            op,
            w: W32,
            rd: X3,
            rn: ZR,
            rm: ZR,
            cond: Cond::Le,
        };
        c.push((i, cond_select(0, o, 31, 0b1101, o2, 31, 3)));
    }

    // Conditional compare. op: 0 CCMN, 1 CCMP.
    for (op, o) in [(CcmpOp::Ccmn, 0), (CcmpOp::Ccmp, 1)] {
        let i = Inst::CondCompareReg {
            op,
            w: X64,
            rn: X0,
            rm: X1,
            nzcv: 0b1010,
            cond: Cond::Ne,
        };
        c.push((i, cond_compare(1, o, 1, 0b0001, 0, 0, 0b1010)));
        let i = Inst::CondCompareImm {
            op,
            w: W32,
            rn: X5,
            imm: 31,
            nzcv: 15,
            cond: Cond::Gt,
        };
        c.push((i, cond_compare(0, o, 31, 0b1100, 1, 5, 15)));
    }

    // ADR / ADRP: imm = immhi:immlo (21 bits, two's complement); for ADRP
    // the unit is a 4 KiB page.
    let adr = |off: i64| {
        let imm = tc(off, 21);
        (imm & 3, imm >> 2)
    };
    for off in [0i64, -1, 1, 0xf_ffff, -0x10_0000, 0x1235] {
        let (lo, hi) = adr(off);
        c.push((
            Inst::Adr {
                rd: X3,
                offset: off as i32,
            },
            pcrel(0, lo, hi, 3),
        ));
    }
    for pages in [0i64, 1, -1, 0xf_ffff, -0x10_0000, 0x12345] {
        let (lo, hi) = adr(pages);
        c.push((
            Inst::Adrp {
                rd: X17,
                offset: pages * 4096,
            },
            pcrel(1, lo, hi, 17),
        ));
    }

    // Load/store register, every integer op in every addressing form.
    // (size, opc) from the Arm ARM tables: STRB 00/00, LDRB 00/01,
    // LDRSB(X) 00/10, LDRSB(W) 00/11, STRH 01/00, LDRH 01/01, LDRSH(X)
    // 01/10, LDRSH(W) 01/11, STR(W) 10/00, LDR(W) 10/01, LDRSW 10/10,
    // STR(X) 11/00, LDR(X) 11/01.
    let table = [
        (MemOp::Strb, 0, 0),
        (MemOp::Ldrb, 0, 1),
        (MemOp::Ldrsb64, 0, 2),
        (MemOp::Ldrsb32, 0, 3),
        (MemOp::Strh, 1, 0),
        (MemOp::Ldrh, 1, 1),
        (MemOp::Ldrsh64, 1, 2),
        (MemOp::Ldrsh32, 1, 3),
        (MemOp::Str32, 2, 0),
        (MemOp::Ldr32, 2, 1),
        (MemOp::Ldrsw, 2, 2),
        (MemOp::Str64, 3, 0),
        (MemOp::Ldr64, 3, 1),
    ];
    assert_eq!(table.len(), MemOp::ALL.len());
    for (op, size, opc) in table {
        let bytes = 1u32 << size;
        let m = |addr| Inst::Ldst { op, rt: X0, addr };
        c.push((
            m(Addr::Uimm { rn: X1, off: 0 }),
            ldst_uimm(size, 0, opc, 0, 1, 0),
        ));
        c.push((
            m(Addr::Uimm {
                rn: SP,
                off: 4095 * bytes,
            }),
            ldst_uimm(size, 0, opc, 4095, 31, 0),
        ));
        c.push((
            m(Addr::Uimm {
                rn: X2,
                off: 3 * bytes,
            }),
            ldst_uimm(size, 0, opc, 3, 2, 0),
        ));
        c.push((
            m(Addr::Unscaled { rn: X1, off: -256 }),
            ldst_imm9(size, 0, opc, tc(-256, 9), 0b00, 1, 0),
        ));
        c.push((
            m(Addr::Unscaled { rn: SP, off: 255 }),
            ldst_imm9(size, 0, opc, 255, 0b00, 31, 0),
        ));
        c.push((
            m(Addr::PostIndex { rn: X1, off: 8 }),
            ldst_imm9(size, 0, opc, 8, 0b01, 1, 0),
        ));
        c.push((
            m(Addr::PostIndex { rn: SP, off: -1 }),
            ldst_imm9(size, 0, opc, tc(-1, 9), 0b01, 31, 0),
        ));
        c.push((
            m(Addr::PreIndex { rn: X1, off: -16 }),
            ldst_imm9(size, 0, opc, tc(-16, 9), 0b11, 1, 0),
        ));
        c.push((
            m(Addr::PreIndex { rn: SP, off: 255 }),
            ldst_imm9(size, 0, opc, 255, 0b11, 31, 0),
        ));
        // option: 010 UXTW, 011 LSL, 110 SXTW, 111 SXTX.
        for (ext, option) in [
            (IndexExt::Uxtw, 0b010),
            (IndexExt::Lsl, 0b011),
            (IndexExt::Sxtw, 0b110),
            (IndexExt::Sxtx, 0b111),
        ] {
            for shift in [false, true] {
                let addr = Addr::Reg {
                    rn: X1,
                    rm: X2,
                    ext,
                    shift,
                };
                c.push((
                    m(addr),
                    ldst_reg(size, 0, opc, 2, option, shift as u32, 1, 0),
                ));
            }
        }
    }
    // Storing ZR, and a base of SP with a ZR index.
    let i = Inst::Ldst {
        op: MemOp::Str64,
        rt: ZR,
        addr: Addr::Uimm { rn: SP, off: 8 },
    };
    c.push((i, ldst_uimm(3, 0, 0, 1, 31, 31)));
    let i = Inst::Ldst {
        op: MemOp::Ldrb,
        rt: X5,
        addr: Addr::Reg {
            rn: SP,
            rm: ZR,
            ext: IndexExt::Lsl,
            shift: false,
        },
    };
    c.push((i, ldst_reg(0, 0, 1, 31, 0b011, 0, 31, 5)));

    // FP load/store: V = 1; S is size 10, D is size 11; opc 00 store, 01 load.
    for (size, sz) in [(FpSize::S, 2), (FpSize::D, 3)] {
        let bytes = 1u32 << sz;
        for load in [false, true] {
            let m = |addr| Inst::LdstFp {
                load,
                size,
                rt: V31,
                addr,
            };
            let opc = load as u32;
            c.push((
                m(Addr::Uimm {
                    rn: X1,
                    off: 4095 * bytes,
                }),
                ldst_uimm(sz, 1, opc, 4095, 1, 31),
            ));
            c.push((
                m(Addr::Unscaled { rn: X1, off: -3 }),
                ldst_imm9(sz, 1, opc, tc(-3, 9), 0b00, 1, 31),
            ));
            c.push((
                m(Addr::PostIndex { rn: SP, off: 16 }),
                ldst_imm9(sz, 1, opc, 16, 0b01, 31, 31),
            ));
            c.push((
                m(Addr::PreIndex { rn: SP, off: -16 }),
                ldst_imm9(sz, 1, opc, tc(-16, 9), 0b11, 31, 31),
            ));
            let addr = Addr::Reg {
                rn: X1,
                rm: X2,
                ext: IndexExt::Sxtw,
                shift: true,
            };
            c.push((m(addr), ldst_reg(sz, 1, opc, 2, 0b110, 1, 1, 31)));
        }
    }

    // Load register (literal). opc 00 W/S, 01 X/D.
    for off in [0i32, 4, -4, 0xf_fffc, -0x10_0000] {
        let imm19 = tc(off as i64 / 4, 19);
        c.push((
            Inst::LdrLiteral {
                w: W32,
                rt: X1,
                offset: off,
            },
            ldr_lit(0b00, 0, imm19, 1),
        ));
        c.push((
            Inst::LdrLiteral {
                w: X64,
                rt: X1,
                offset: off,
            },
            ldr_lit(0b01, 0, imm19, 1),
        ));
        c.push((
            Inst::LdrLiteralFp {
                size: FpSize::S,
                rt: V2,
                offset: off,
            },
            ldr_lit(0b00, 1, imm19, 2),
        ));
        c.push((
            Inst::LdrLiteralFp {
                size: FpSize::D,
                rt: V2,
                offset: off,
            },
            ldr_lit(0b01, 1, imm19, 2),
        ));
    }

    // Load/store pair. opc: 00 32-bit, 01 LDPSW, 10 64-bit; L = load.
    for (op, opc, l, scale) in [
        (PairOp::Stp32, 0b00, 0, 4),
        (PairOp::Ldp32, 0b00, 1, 4),
        (PairOp::Ldpsw, 0b01, 1, 4),
        (PairOp::Stp64, 0b10, 0, 8),
        (PairOp::Ldp64, 0b10, 1, 8),
    ] {
        for (mode, m) in [
            (PairMode::PostIndex, 0b001),
            (PairMode::Offset, 0b010),
            (PairMode::PreIndex, 0b011),
        ] {
            for k in [-64i32, -2, 0, 1, 63] {
                let i = Inst::Pair {
                    op,
                    mode,
                    rt1: X29,
                    rt2: X30,
                    rn: SP,
                    offset: k * scale,
                };
                c.push((i, ldst_pair(opc, 0, m, l, tc(k as i64, 7), 30, 31, 29)));
            }
        }
    }
    // FP pairs: opc 00 S, 01 D.
    for (size, opc, scale) in [(FpSize::S, 0b00, 4), (FpSize::D, 0b01, 8)] {
        for load in [false, true] {
            for (mode, m) in [
                (PairMode::PostIndex, 0b001),
                (PairMode::Offset, 0b010),
                (PairMode::PreIndex, 0b011),
            ] {
                let i = Inst::PairFp {
                    load,
                    size,
                    mode,
                    rt1: VReg::V8,
                    rt2: VReg::V9,
                    rn: SP,
                    offset: -2 * scale,
                };
                c.push((i, ldst_pair(opc, 1, m, load as u32, tc(-2, 7), 9, 31, 8)));
            }
        }
    }

    // Exclusive: (o2, L, o1, o0) = LDXR 0100, LDAXR 0101, STXR 0000, STLXR
    // 0001; Rs and Rt2 are 11111 where unused.
    let sizes = [
        (MemSize::B, 0),
        (MemSize::H, 1),
        (MemSize::W, 2),
        (MemSize::X, 3),
    ];
    for (size, sz) in sizes {
        for acquire in [false, true] {
            let i = Inst::LoadExclusive {
                acquire,
                size,
                rt: X0,
                rn: X1,
            };
            c.push((i, ldst_excl(sz, 0, 1, 0, 31, acquire as u32, 31, 1, 0)));
        }
        for release in [false, true] {
            let i = Inst::StoreExclusive {
                release,
                size,
                rs: X2,
                rt: X0,
                rn: SP,
            };
            c.push((i, ldst_excl(sz, 0, 0, 0, 2, release as u32, 31, 31, 0)));
        }
        // LDAR: o2 L o1 o0 = 1 1 0 1; STLR: 1 0 0 1.
        let i = Inst::LoadAcquire {
            size,
            rt: X3,
            rn: X1,
        };
        c.push((i, ldst_excl(sz, 1, 1, 0, 31, 1, 31, 1, 3)));
        let i = Inst::StoreRelease {
            size,
            rt: ZR,
            rn: X1,
        };
        c.push((i, ldst_excl(sz, 1, 0, 0, 31, 1, 31, 1, 31)));
        // CAS: o2 = 1, o1 = 1, L = acquire, o0 = release.
        for (acquire, release) in [(false, false), (true, false), (false, true), (true, true)] {
            let i = Inst::Cas {
                acquire,
                release,
                size,
                rs: X0,
                rt: X1,
                rn: X2,
            };
            c.push((
                i,
                ldst_excl(sz, 1, acquire as u32, 1, 0, release as u32, 31, 2, 1),
            ));
        }
        // Atomic memory operations: (o3, opc) = LDADD 0/000, LDCLR 0/001,
        // LDEOR 0/010, LDSET 0/011, SWP 1/000.
        for (op, o3, opc) in [
            (RmwOp::Ldadd, 0, 0b000),
            (RmwOp::Ldclr, 0, 0b001),
            (RmwOp::Ldeor, 0, 0b010),
            (RmwOp::Ldset, 0, 0b011),
            (RmwOp::Swp, 1, 0b000),
        ] {
            for (a, r) in [(false, false), (true, true), (true, false), (false, true)] {
                let i = Inst::AtomicRmw {
                    op,
                    acquire: a,
                    release: r,
                    size,
                    rs: X5,
                    rt: ZR,
                    rn: SP,
                };
                c.push((i, atomic(sz, a as u32, r as u32, 5, o3, opc, 31, 31)));
            }
        }
    }

    // Branches.
    for off in [0i32, 4, -4, 0x7ff_fffc, -0x800_0000] {
        let imm26 = tc(off as i64 / 4, 26);
        c.push((Inst::B { offset: off }, b_imm(0, imm26)));
        c.push((Inst::Bl { offset: off }, b_imm(1, imm26)));
    }
    for off in [0i32, -4, 0xf_fffc, -0x10_0000] {
        let imm19 = tc(off as i64 / 4, 19);
        for cond in Cond::ALL {
            c.push((
                Inst::BCond { cond, offset: off },
                b_cond(imm19, cond as u32),
            ));
        }
        for nz in [false, true] {
            c.push((
                Inst::Cbz {
                    nz,
                    w: X64,
                    rt: X17,
                    offset: off,
                },
                cbz(1, nz as u32, imm19, 17),
            ));
            c.push((
                Inst::Cbz {
                    nz,
                    w: W32,
                    rt: X0,
                    offset: off,
                },
                cbz(0, nz as u32, imm19, 0),
            ));
        }
    }
    for off in [0i32, -4, 0x7ffc, -0x8000] {
        let imm14 = tc(off as i64 / 4, 14);
        for bit in [0u8, 1, 31, 32, 63] {
            for nz in [false, true] {
                let i = Inst::Tbz {
                    nz,
                    rt: X3,
                    bit,
                    offset: off,
                };
                c.push((
                    i,
                    tbz(bit as u32 >> 5, nz as u32, bit as u32 & 31, imm14, 3),
                ));
            }
        }
    }
    for r in [X0, X17, X30] {
        let n = r.field();
        c.push((Inst::Br { rn: r }, br_reg(0b0000, n)));
        c.push((Inst::Blr { rn: r }, br_reg(0b0001, n)));
        c.push((Inst::Ret { rn: r }, br_reg(0b0010, n)));
    }

    // Exceptions.
    for imm in [0u16, 1, 0x80, 0xffff] {
        c.push((Inst::Svc { imm }, exception(0b000, imm as u32, 0b01)));
        c.push((Inst::Brk { imm }, exception(0b001, imm as u32, 0b00)));
        // UDF: bits 31..16 all zero ("reserved, permanently undefined"), imm16 in 15..0.
        c.push((Inst::Udf { imm }, imm as u32));
    }

    // System: NOP is HINT #0 (op0 00, op1 011, CRn 0010, CRm 0000, op2 000,
    // Rt 11111). Barriers: op0 00, op1 011, CRn 0011, CRm = option, op2
    // 100 DSB, 101 DMB, 110 ISB, Rt 11111.
    c.push((Inst::Nop, system(0, 0b00, 0b011, 0b0010, 0, 0, 31)));
    let barriers = [
        (Barrier::OshLd, 0b0001),
        (Barrier::OshSt, 0b0010),
        (Barrier::Osh, 0b0011),
        (Barrier::NshLd, 0b0101),
        (Barrier::NshSt, 0b0110),
        (Barrier::Nsh, 0b0111),
        (Barrier::IshLd, 0b1001),
        (Barrier::IshSt, 0b1010),
        (Barrier::Ish, 0b1011),
        (Barrier::Ld, 0b1101),
        (Barrier::St, 0b1110),
        (Barrier::Sy, 0b1111),
    ];
    for (opt, crm) in barriers {
        c.push((
            Inst::Dsb { opt },
            system(0, 0b00, 0b011, 0b0011, crm, 0b100, 31),
        ));
        c.push((
            Inst::Dmb { opt },
            system(0, 0b00, 0b011, 0b0011, crm, 0b101, 31),
        ));
    }
    c.push((Inst::Isb, system(0, 0b00, 0b011, 0b0011, 0b1111, 0b110, 31)));
    // System registers: op0 = 3 is the field value 11 (o0 = 1 with the
    // high bit fixed). (op1, CRn, CRm, op2) from the register descriptions.
    let sysregs = [
        (SysReg::TpidrEl0, (0b011, 13, 0, 0b010)),
        (SysReg::TpidrroEl0, (0b011, 13, 0, 0b011)),
        (SysReg::Nzcv, (0b011, 4, 2, 0b000)),
        (SysReg::Fpcr, (0b011, 4, 4, 0b000)),
        (SysReg::Fpsr, (0b011, 4, 4, 0b001)),
        (SysReg::CntvctEl0, (0b011, 14, 0, 0b010)),
        (SysReg::CntfrqEl0, (0b011, 14, 0, 0b000)),
    ];
    for (sr, (op1, crn, crm, op2)) in sysregs {
        c.push((
            Inst::Mrs { rt: X5, sr },
            system(1, 0b11, op1, crn, crm, op2, 5),
        ));
        // MSR only to the registers EL0 may write; the read-only ones are
        // rejected (tests/errors.rs).
        if !matches!(
            sr,
            SysReg::TpidrroEl0 | SysReg::CntvctEl0 | SysReg::CntfrqEl0
        ) {
            c.push((
                Inst::Msr { sr, rt: X30 },
                system(0, 0b11, op1, crn, crm, op2, 30),
            ));
        }
    }

    // FP data-processing (2 source). ftype 00 single, 01 double.
    let fp2 = [
        (FpOp2::Fmul, 0b0000),
        (FpOp2::Fdiv, 0b0001),
        (FpOp2::Fadd, 0b0010),
        (FpOp2::Fsub, 0b0011),
        (FpOp2::Fmax, 0b0100),
        (FpOp2::Fmin, 0b0101),
        (FpOp2::Fmaxnm, 0b0110),
        (FpOp2::Fminnm, 0b0111),
        (FpOp2::Fnmul, 0b1000),
    ];
    for (size, ft) in [(FpSize::S, 0b00), (FpSize::D, 0b01)] {
        for (op, opcode) in fp2 {
            let i = Inst::FpDp2 {
                op,
                size,
                rd: V0,
                rn: V1,
                rm: V31,
            };
            c.push((i, fp_dp2(ft, 31, opcode, 1, 0)));
        }
        for (op, opcode) in [
            (FpOp1::Fmov, 0),
            (FpOp1::Fabs, 1),
            (FpOp1::Fneg, 2),
            (FpOp1::Fsqrt, 3),
        ] {
            c.push((
                Inst::FpDp1 {
                    op,
                    size,
                    rd: V2,
                    rn: V31,
                },
                fp_dp1(ft, opcode, 31, 2),
            ));
        }
        c.push((
            Inst::FpCmp {
                size,
                rn: V1,
                rm: Some(V2),
            },
            fp_cmp(ft, 2, 1, 0b00000),
        ));
        c.push((
            Inst::FpCmp {
                size,
                rn: V31,
                rm: None,
            },
            fp_cmp(ft, 0, 31, 0b01000),
        ));
        for cond in [Cond::Eq, Cond::Mi, Cond::Nv] {
            let i = Inst::FpCondSelect {
                size,
                rd: V0,
                rn: V1,
                rm: V2,
                cond,
            };
            c.push((i, fp_csel(ft, 2, cond as u32, 1, 0)));
        }
        for (w, sf) in [(W32, 0), (X64, 1)] {
            for signed in [true, false] {
                // SCVTF rmode 00 opcode 010, UCVTF 00/011.
                let i = Inst::IntToFp {
                    signed,
                    w,
                    size,
                    rd: V1,
                    rn: X2,
                };
                c.push((
                    i,
                    fp_int(sf, ft, 0b00, if signed { 0b010 } else { 0b011 }, 2, 1),
                ));
                // FCVTZS rmode 11 opcode 000, FCVTZU 11/001.
                let i = Inst::FpToInt {
                    signed,
                    w,
                    size,
                    rd: X2,
                    rn: V1,
                };
                c.push((
                    i,
                    fp_int(sf, ft, 0b11, if signed { 0b000 } else { 0b001 }, 1, 2),
                ));
            }
        }
    }
    // FCVT: opcode 0001 + opc (00 to single, 01 to double); ftype is the source.
    c.push((
        Inst::FpCvt {
            from: FpSize::S,
            rd: V0,
            rn: V1,
        },
        fp_dp1(0b00, 0b000101, 1, 0),
    ));
    c.push((
        Inst::FpCvt {
            from: FpSize::D,
            rd: V0,
            rn: V1,
        },
        fp_dp1(0b01, 0b000100, 1, 0),
    ));
    // FMOV (general): rmode 00, opcode 111 to FP, 110 from FP; W<->S
    // (sf 0, ftype 00) and X<->D (sf 1, ftype 01).
    c.push((
        Inst::FmovToFp {
            w: W32,
            rd: V1,
            rn: ZR,
        },
        fp_int(0, 0b00, 0b00, 0b111, 31, 1),
    ));
    c.push((
        Inst::FmovToFp {
            w: X64,
            rd: V1,
            rn: X2,
        },
        fp_int(1, 0b01, 0b00, 0b111, 2, 1),
    ));
    c.push((
        Inst::FmovFromFp {
            w: W32,
            rd: X2,
            rn: V1,
        },
        fp_int(0, 0b00, 0b00, 0b110, 1, 2),
    ));
    c.push((
        Inst::FmovFromFp {
            w: X64,
            rd: X2,
            rn: V1,
        },
        fp_int(1, 0b01, 0b00, 0b110, 1, 2),
    ));

    c
}

#[test]
fn golden_words() {
    let mut bad = Vec::new();
    for (inst, want) in cases() {
        match encode(&inst) {
            Ok(got) if got == want => {}
            Ok(got) => bad.push(format!("{inst:?}: got {got:#010x}, want {want:#010x}")),
            Err(e) => bad.push(format!("{inst:?}: {e}")),
        }
    }
    assert!(
        bad.is_empty(),
        "{} mismatches:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

#[test]
fn bytes_are_little_endian() {
    for (inst, want) in cases() {
        assert_eq!(encode_bytes(&inst).unwrap(), want.to_le_bytes());
    }
}

/// Every form in `Form::ALL` has golden cases, and nothing else is emitted.
#[test]
fn every_form_is_covered() {
    let covered: BTreeSet<Form> = cases().iter().map(|(i, _)| i.form()).collect();
    let all: BTreeSet<Form> = Form::ALL.iter().copied().collect();
    assert_eq!(all.len(), Form::ALL.len(), "Form::ALL has duplicates");
    let missing: Vec<_> = all.difference(&covered).collect();
    assert!(
        missing.is_empty(),
        "forms without golden cases: {missing:?}"
    );
}

/// Each golden word matches its own form's pattern and no other's, so a
/// decoder that uses the patterns classifies it the same way.
#[test]
fn patterns_classify_uniquely() {
    for (inst, want) in cases() {
        let hits: Vec<Form> = Form::ALL
            .iter()
            .copied()
            .filter(|f| f.matches(want))
            .collect();
        assert_eq!(hits, vec![inst.form()], "{inst:?} = {want:#010x}");
    }
}
