//! Operands the encoder must reject, with the error it must give.

use cg_a64::alias::*;
use cg_a64::*;

const X0: Reg = Reg::X0;
const X1: Reg = Reg::X1;
const X2: Reg = Reg::X2;
const SP: Reg = Reg::SP;
const ZR: Reg = Reg::ZR;
use Width::{W, X};

fn range(form: Form, operand: &'static str, value: i64, min: i64, max: i64) -> Error {
    Error::Range {
        form,
        operand,
        value,
        min,
        max,
    }
}

fn align(form: Form, operand: &'static str, value: i64, align: u32) -> Error {
    Error::Align {
        form,
        operand,
        value,
        align,
    }
}

fn reg(form: Form, operand: &'static str, reg: Reg, allowed: &'static str) -> Error {
    Error::Reg {
        form,
        operand,
        reg,
        allowed,
    }
}

fn operand(form: Form, why: &'static str) -> Error {
    Error::Operand { form, why }
}

#[rustfmt::skip]
fn cases() -> Vec<(Inst, Error)> {
    use Form as F;
    let asi = |s, rd, rn, imm| Inst::AddSubImm { op: AddSub::Add, s, w: X, rd, rn, imm };
    let ldst = |op, rt, addr| Inst::Ldst { op, rt, addr };
    let pair = |op, mode, rt1, rt2, rn, offset| Inst::Pair { op, mode, rt1, rt2, rn, offset };
    vec![
        // Add/subtract immediates.
        (asi(false, X0, X1, 0x1001), Error::Imm { form: F::AddSubImm, operand: "imm", value: 0x1001, expect: "0..=4095, or 0..=4095 shifted left by 12" }),
        (asi(false, X0, X1, 0x100_0000), Error::Imm { form: F::AddSubImm, operand: "imm", value: 0x100_0000, expect: "0..=4095, or 0..=4095 shifted left by 12" }),
        // Register classes: SP where ZR is read, ZR where SP is read.
        (asi(false, ZR, X1, 1), reg(F::AddSubImm, "rd", ZR, "x0-x30, sp")),
        (asi(true, SP, X1, 1), reg(F::AddSubImm, "rd", SP, "x0-x30, zr")),
        (asi(false, X0, ZR, 1), reg(F::AddSubImm, "rn", ZR, "x0-x30, sp")),
        (Inst::AddSubShifted { op: AddSub::Add, s: false, w: X, rd: SP, rn: X0, rm: X1, shift: Shift::Lsl, amount: 0 }, reg(F::AddSubShifted, "rd", SP, "x0-x30, zr")),
        (Inst::AddSubShifted { op: AddSub::Add, s: false, w: X, rd: X0, rn: X0, rm: X1, shift: Shift::Ror, amount: 0 }, operand(F::AddSubShifted, "ROR is not a shift of add/subtract")),
        (Inst::AddSubShifted { op: AddSub::Add, s: false, w: W, rd: X0, rn: X0, rm: X1, shift: Shift::Lsl, amount: 32 }, range(F::AddSubShifted, "amount", 32, 0, 31)),
        (Inst::AddSubExtended { op: AddSub::Add, s: false, w: X, rd: X0, rn: X0, rm: X1, ext: Extend::Uxtw, amount: 5 }, range(F::AddSubExtended, "amount", 5, 0, 4)),
        (Inst::AddSubExtended { op: AddSub::Add, s: false, w: X, rd: X0, rn: X0, rm: SP, ext: Extend::Uxtx, amount: 0 }, reg(F::AddSubExtended, "rm", SP, "x0-x30, zr")),
        (Inst::AddSubCarry { op: AddSub::Add, s: false, w: X, rd: X0, rn: SP, rm: X1 }, reg(F::AddSubCarry, "rn", SP, "x0-x30, zr")),
        // Logical immediates.
        (Inst::LogicalImm { op: LogicOp::And, w: X, rd: X0, rn: X1, imm: 0 }, Error::Bitmask { value: 0, width: X }),
        (Inst::LogicalImm { op: LogicOp::And, w: X, rd: X0, rn: X1, imm: u64::MAX }, Error::Bitmask { value: u64::MAX, width: X }),
        (Inst::LogicalImm { op: LogicOp::Orr, w: X, rd: X0, rn: X1, imm: 5 }, Error::Bitmask { value: 5, width: X }),
        (Inst::LogicalImm { op: LogicOp::Orr, w: W, rd: X0, rn: X1, imm: 0xffff_ffff }, Error::Bitmask { value: 0xffff_ffff, width: W }),
        (Inst::LogicalImm { op: LogicOp::Orr, w: W, rd: X0, rn: X1, imm: 0x1_0000_0001 }, Error::Bitmask { value: 0x1_0000_0001, width: W }),
        (Inst::LogicalImm { op: LogicOp::Ands, w: X, rd: SP, rn: X1, imm: 1 }, reg(F::LogicalImm, "rd", SP, "x0-x30, zr")),
        (Inst::LogicalImm { op: LogicOp::And, w: X, rd: X0, rn: SP, imm: 1 }, reg(F::LogicalImm, "rn", SP, "x0-x30, zr")),
        (Inst::LogicalShifted { op: LogicOp::Orr, invert: false, w: X, rd: X0, rn: X1, rm: X2, shift: Shift::Ror, amount: 64 }, range(F::LogicalShifted, "amount", 64, 0, 63)),
        // Move wide.
        (Inst::MoveWide { op: MovOp::Movz, w: W, rd: X0, imm: 1, shift: 32 }, Error::Imm { form: F::MoveWide, operand: "shift", value: 32, expect: "0 or 16" }),
        (Inst::MoveWide { op: MovOp::Movz, w: X, rd: X0, imm: 1, shift: 8 }, Error::Imm { form: F::MoveWide, operand: "shift", value: 8, expect: "0, 16, 32 or 48" }),
        (Inst::MoveWide { op: MovOp::Movk, w: X, rd: X0, imm: 1, shift: 64 }, Error::Imm { form: F::MoveWide, operand: "shift", value: 64, expect: "0, 16, 32 or 48" }),
        (Inst::MoveWide { op: MovOp::Movz, w: X, rd: SP, imm: 1, shift: 0 }, reg(F::MoveWide, "rd", SP, "x0-x30, zr")),
        // Bitfield and extract.
        (Inst::Bitfield { op: BitfieldOp::Ubfm, w: W, rd: X0, rn: X1, immr: 32, imms: 0 }, range(F::Bitfield, "immr", 32, 0, 31)),
        (Inst::Bitfield { op: BitfieldOp::Sbfm, w: X, rd: X0, rn: X1, immr: 0, imms: 64 }, range(F::Bitfield, "imms", 64, 0, 63)),
        (Inst::Extract { w: W, rd: X0, rn: X1, rm: X1, lsb: 32 }, range(F::Extract, "lsb", 32, 0, 31)),
        // Data processing.
        (Inst::DataProc1 { op: Dp1Op::Rev32, w: W, rd: X0, rn: X1 }, operand(F::DataProc1, "REV32 is X-width only (REV reverses a W register)")),
        (Inst::DataProc2 { op: Dp2Op::Udiv, w: X, rd: X0, rn: X1, rm: SP }, reg(F::DataProc2, "rm", SP, "x0-x30, zr")),
        (Inst::DataProc3 { op: Dp3Op::Smaddl, w: W, rd: X0, rn: X1, rm: X2, ra: ZR }, operand(F::DataProc3, "long and high multiplies are X-width only")),
        (Inst::DataProc3 { op: Dp3Op::Umulh, w: X, rd: X0, rn: X1, rm: X2, ra: X0 }, reg(F::DataProc3, "ra", X0, "zr (SMULH/UMULH have no addend)")),
        (Inst::CondSelect { op: CondSelOp::Csel, w: X, rd: SP, rn: X1, rm: X2, cond: Cond::Eq }, reg(F::CondSelect, "rd", SP, "x0-x30, zr")),
        (Inst::CondCompareReg { op: CcmpOp::Ccmp, w: X, rn: X0, rm: X1, nzcv: 16, cond: Cond::Eq }, range(F::CondCompareReg, "nzcv", 16, 0, 15)),
        (Inst::CondCompareImm { op: CcmpOp::Ccmn, w: X, rn: X0, imm: 32, nzcv: 0, cond: Cond::Eq }, range(F::CondCompareImm, "imm", 32, 0, 31)),
        // PC-relative.
        (Inst::Adr { rd: X0, offset: 0x10_0000 }, range(F::Adr, "offset", 0x10_0000, -0x10_0000, 0xf_ffff)),
        (Inst::Adr { rd: X0, offset: -0x10_0001 }, range(F::Adr, "offset", -0x10_0001, -0x10_0000, 0xf_ffff)),
        (Inst::Adrp { rd: X0, offset: 1 << 32 }, range(F::Adrp, "offset", 1 << 32, -(1 << 32), (1 << 32) - 4096)),
        (Inst::Adrp { rd: X0, offset: 4097 }, align(F::Adrp, "offset", 4097, 4096)),
        (Inst::Adrp { rd: SP, offset: 0 }, reg(F::Adrp, "rd", SP, "x0-x30, zr")),
        // Loads and stores.
        (ldst(MemOp::Ldr64, X0, Addr::Uimm { rn: X1, off: 4 }), align(F::LdstUimm, "offset", 4, 8)),
        (ldst(MemOp::Ldr64, X0, Addr::Uimm { rn: X1, off: 32768 }), range(F::LdstUimm, "offset", 32768, 0, 32760)),
        (ldst(MemOp::Ldrb, X0, Addr::Uimm { rn: X1, off: 4096 }), range(F::LdstUimm, "offset", 4096, 0, 4095)),
        (ldst(MemOp::Ldrh, X0, Addr::Uimm { rn: X1, off: 3 }), align(F::LdstUimm, "offset", 3, 2)),
        (ldst(MemOp::Ldr32, X0, Addr::Unscaled { rn: X1, off: 256 }), range(F::LdstUnscaled, "offset", 256, -256, 255)),
        (ldst(MemOp::Ldr32, X0, Addr::PreIndex { rn: X1, off: -257 }), range(F::LdstPreIndex, "offset", -257, -256, 255)),
        (ldst(MemOp::Str64, X0, Addr::PostIndex { rn: X1, off: 256 }), range(F::LdstPostIndex, "offset", 256, -256, 255)),
        (ldst(MemOp::Ldr64, X0, Addr::Uimm { rn: ZR, off: 0 }), reg(F::LdstUimm, "rn", ZR, "x0-x30, sp")),
        (ldst(MemOp::Ldr64, SP, Addr::base(X1)), reg(F::LdstUimm, "rt", SP, "x0-x30, zr")),
        (ldst(MemOp::Ldr64, X0, Addr::Reg { rn: X1, rm: SP, ext: IndexExt::Lsl, shift: false }), reg(F::LdstRegOffset, "rm", SP, "x0-x30, zr")),
        (ldst(MemOp::Ldr64, X1, Addr::PreIndex { rn: X1, off: 8 }), operand(F::LdstPreIndex, "writeback with the base register equal to rt")),
        (ldst(MemOp::Str32, X1, Addr::PostIndex { rn: X1, off: 8 }), operand(F::LdstPostIndex, "writeback with the base register equal to rt")),
        (Inst::LdstFp { load: true, size: FpSize::D, rt: VReg::V0, addr: Addr::Uimm { rn: X1, off: 12 } }, align(F::LdstUimm, "offset", 12, 8)),
        (Inst::LdstFp { load: true, size: FpSize::S, rt: VReg::V0, addr: Addr::Uimm { rn: X1, off: 16384 } }, range(F::LdstUimm, "offset", 16384, 0, 16380)),
        (Inst::LdrLiteral { w: X, rt: X0, offset: 2 }, align(F::LdrLiteral, "offset", 2, 4)),
        (Inst::LdrLiteral { w: X, rt: X0, offset: 0x10_0000 }, range(F::LdrLiteral, "offset", 0x10_0000, -0x10_0000, 0xf_fffc)),
        (Inst::LdrLiteralFp { size: FpSize::D, rt: VReg::V0, offset: -0x10_0004 }, range(F::LdrLiteral, "offset", -0x10_0004, -0x10_0000, 0xf_fffc)),
        // Pairs.
        (pair(PairOp::Stp64, PairMode::Offset, X0, X1, SP, 4), align(F::LdstPairOffset, "offset", 4, 8)),
        (pair(PairOp::Stp64, PairMode::PreIndex, X0, X1, SP, 512), range(F::LdstPairPreIndex, "offset", 512, -512, 504)),
        (pair(PairOp::Ldp32, PairMode::PostIndex, X0, X1, SP, -260), range(F::LdstPairPostIndex, "offset", -260, -256, 252)),
        (pair(PairOp::Ldp64, PairMode::Offset, X0, X0, SP, 0), operand(F::LdstPairOffset, "load pair with rt1 equal to rt2")),
        (pair(PairOp::Stp64, PairMode::PreIndex, X0, X1, X1, 16), operand(F::LdstPairPreIndex, "writeback with the base register equal to rt1 or rt2")),
        (pair(PairOp::Stp64, PairMode::Offset, SP, X1, X2, 16), reg(F::LdstPairOffset, "rt1", SP, "x0-x30, zr")),
        (Inst::PairFp { load: true, size: FpSize::D, mode: PairMode::Offset, rt1: VReg::V1, rt2: VReg::V1, rn: SP, offset: 0 }, operand(F::LdstPairOffset, "load pair with rt1 equal to rt2")),
        (Inst::PairFp { load: false, size: FpSize::S, mode: PairMode::Offset, rt1: VReg::V0, rt2: VReg::V1, rn: SP, offset: 256 }, range(F::LdstPairOffset, "offset", 256, -256, 252)),
        // Exclusives and atomics.
        (Inst::StoreExclusive { release: true, size: MemSize::X, rs: X0, rt: X0, rn: X1 }, operand(F::LdstExclusive, "status register rs equal to rt or rn")),
        (Inst::StoreExclusive { release: true, size: MemSize::X, rs: X1, rt: X0, rn: X1 }, operand(F::LdstExclusive, "status register rs equal to rt or rn")),
        (Inst::StoreExclusive { release: true, size: MemSize::X, rs: ZR, rt: X0, rn: X1 }, reg(F::LdstExclusive, "rs", ZR, "x0-x30")),
        (Inst::LoadExclusive { acquire: true, size: MemSize::X, rt: X0, rn: ZR }, reg(F::LdstExclusive, "rn", ZR, "x0-x30, sp")),
        (Inst::Cas { acquire: true, release: true, size: MemSize::X, rs: SP, rt: X1, rn: X2 }, reg(F::Cas, "rs", SP, "x0-x30, zr")),
        (Inst::AtomicRmw { op: RmwOp::Ldadd, acquire: false, release: false, size: MemSize::W, rs: X0, rt: X1, rn: ZR }, reg(F::AtomicRmw, "rn", ZR, "x0-x30, sp")),
        // Branches: range and alignment.
        (Inst::B { offset: 2 }, align(F::B, "offset", 2, 4)),
        (Inst::B { offset: 0x800_0000 }, range(F::B, "offset", 0x800_0000, -0x800_0000, 0x7ff_fffc)),
        (Inst::Bl { offset: -0x800_0004 }, range(F::Bl, "offset", -0x800_0004, -0x800_0000, 0x7ff_fffc)),
        (Inst::BCond { cond: Cond::Eq, offset: 0x10_0000 }, range(F::BCond, "offset", 0x10_0000, -0x10_0000, 0xf_fffc)),
        (Inst::BCond { cond: Cond::Eq, offset: 6 }, align(F::BCond, "offset", 6, 4)),
        (Inst::Cbz { nz: false, w: X, rt: X0, offset: -0x10_0004 }, range(F::Cbz, "offset", -0x10_0004, -0x10_0000, 0xf_fffc)),
        (Inst::Cbz { nz: false, w: X, rt: SP, offset: 0 }, reg(F::Cbz, "rt", SP, "x0-x30, zr")),
        (Inst::Tbz { nz: false, rt: X0, bit: 64, offset: 0 }, range(F::Tbz, "bit", 64, 0, 63)),
        (Inst::Tbz { nz: true, rt: X0, bit: 0, offset: 0x8000 }, range(F::Tbz, "offset", 0x8000, -0x8000, 0x7ffc)),
        (Inst::Br { rn: ZR }, reg(F::Br, "rn", ZR, "x0-x30")),
        (Inst::Blr { rn: SP }, reg(F::Blr, "rn", SP, "x0-x30")),
        (Inst::Ret { rn: ZR }, reg(F::Ret, "rn", ZR, "x0-x30")),
        // System.
        (Inst::Mrs { rt: SP, sr: SysReg::TpidrEl0 }, reg(F::Mrs, "rt", SP, "x0-x30, zr")),
        (Inst::Msr { sr: SysReg::CntvctEl0, rt: X0 }, operand(F::Msr, "system register is read-only at EL0")),
        (Inst::Msr { sr: SysReg::TpidrroEl0, rt: X0 }, operand(F::Msr, "system register is read-only at EL0")),
        (Inst::Msr { sr: SysReg::CntfrqEl0, rt: X0 }, operand(F::Msr, "system register is read-only at EL0")),
        // FP <-> integer.
        (Inst::IntToFp { signed: true, w: X, size: FpSize::D, rd: VReg::V0, rn: SP }, reg(F::FpIntConvert, "rn", SP, "x0-x30, zr")),
        (Inst::FpToInt { signed: true, w: X, size: FpSize::D, rd: SP, rn: VReg::V0 }, reg(F::FpIntConvert, "rd", SP, "x0-x30, zr")),
    ]
}

#[test]
fn rejects_with_clear_errors() {
    let mut bad = Vec::new();
    for (inst, want) in cases() {
        let got = encode(&inst);
        if got != Err(want.clone()) {
            bad.push(format!("{inst:?}: got {got:?}, want {want:?}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn every_rejecting_form_is_reported() {
    // Each error names the form the instruction would have been emitted as.
    for (inst, err) in cases() {
        let form = match err {
            Error::Reg { form, .. }
            | Error::Range { form, .. }
            | Error::Align { form, .. }
            | Error::Imm { form, .. }
            | Error::Operand { form, .. } => form,
            Error::Bitmask { .. } => Form::LogicalImm,
        };
        assert_eq!(form, inst.form(), "{inst:?}");
    }
}

#[test]
fn edges_are_accepted() {
    // The extreme values just inside each range encode.
    let ok = [
        Inst::B { offset: 0x7ff_fffc },
        Inst::B {
            offset: -0x800_0000,
        },
        Inst::Adr {
            rd: X0,
            offset: 0xf_ffff,
        },
        Inst::Adrp {
            rd: X0,
            offset: (1 << 32) - 4096,
        },
        Inst::Adrp {
            rd: X0,
            offset: -(1 << 32),
        },
        Inst::Tbz {
            nz: false,
            rt: X0,
            bit: 63,
            offset: -0x8000,
        },
        Inst::Ldst {
            op: MemOp::Ldr64,
            rt: X0,
            addr: Addr::Uimm { rn: SP, off: 32760 },
        },
        Inst::Ldst {
            op: MemOp::Ldr64,
            rt: ZR,
            addr: Addr::PreIndex { rn: SP, off: -256 },
        },
        Inst::Pair {
            op: PairOp::Ldp64,
            mode: PairMode::PreIndex,
            rt1: X0,
            rt2: X1,
            rn: SP,
            offset: 504,
        },
        Inst::Pair {
            op: PairOp::Stp64,
            mode: PairMode::Offset,
            rt1: X0,
            rt2: X0,
            rn: SP,
            offset: -512,
        },
        Inst::AddSubImm {
            op: AddSub::Add,
            s: false,
            w: X,
            rd: X0,
            rn: X1,
            imm: 0xfff000,
        },
    ];
    for i in ok {
        assert!(encode(&i).is_ok(), "{i:?}: {:?}", encode(&i));
    }
}

#[test]
fn alias_argument_checks() {
    assert_eq!(
        lsl_imm(W, X0, X1, 32),
        Err(range(Form::Bitfield, "shift", 32, 0, 31))
    );
    assert_eq!(
        asr_imm(X, X0, X1, 64),
        Err(range(Form::Bitfield, "shift", 64, 0, 63))
    );
    assert_eq!(
        ror_imm(X, X0, X1, 64),
        Err(range(Form::Extract, "shift", 64, 0, 63))
    );
    assert_eq!(
        ubfx(X, X0, X1, 64, 1),
        Err(range(Form::Bitfield, "lsb", 64, 0, 63))
    );
    assert_eq!(
        ubfx(X, X0, X1, 60, 5),
        Err(range(Form::Bitfield, "width", 5, 1, 4))
    );
    assert_eq!(
        sbfx(W, X0, X1, 0, 0),
        Err(range(Form::Bitfield, "width", 0, 1, 32))
    );
    assert_eq!(
        bfi(W, X0, X1, 31, 2),
        Err(range(Form::Bitfield, "width", 2, 1, 1))
    );
    assert_eq!(
        mov_imm(W, X0, 1 << 32),
        Err(range(Form::MoveWide, "value", 1 << 32, 0, u32::MAX as i64))
    );
    for cond in [Cond::Al, Cond::Nv] {
        let e = Err(operand(
            Form::CondSelect,
            "CSET/CSETM need a condition other than AL or NV",
        ));
        assert_eq!(cset(X, X0, cond), e);
        assert_eq!(csetm(W, X0, cond), e);
    }
    assert_eq!(
        mov_imm(X, SP, 1),
        Err(reg(Form::MoveWide, "rd", SP, "x0-x30"))
    );
    assert!(Addr::offset(X0, 8, 8) == Some(Addr::Uimm { rn: X0, off: 8 }));
    assert!(Addr::offset(X0, -8, 8) == Some(Addr::Unscaled { rn: X0, off: -8 }));
    assert!(Addr::offset(X0, 3, 8) == Some(Addr::Unscaled { rn: X0, off: 3 }));
    assert_eq!(Addr::offset(X0, 32768, 8), None);
    assert_eq!(Addr::offset(X0, -257, 1), None);
}

#[test]
fn messages_name_the_operand_and_range() {
    let msg = |i: Inst| encode(&i).unwrap_err().to_string();
    assert_eq!(
        msg(Inst::B { offset: 0x800_0000 }),
        "B: offset 134217728 is out of range -134217728..=134217724"
    );
    assert_eq!(
        msg(Inst::AddSubImm {
            op: AddSub::Add,
            s: true,
            w: X,
            rd: SP,
            rn: X0,
            imm: 0
        }),
        "add/subtract (immediate): rd cannot be sp (allowed: x0-x30, zr)"
    );
    assert_eq!(
        msg(Inst::Ldst {
            op: MemOp::Ldr32,
            rt: X0,
            addr: Addr::Uimm { rn: X1, off: 6 }
        }),
        "load/store register (unsigned immediate): offset 6 is not a multiple of 4"
    );
    assert!(
        msg(Inst::LogicalImm {
            op: LogicOp::And,
            w: X,
            rd: X0,
            rn: X1,
            imm: 5
        })
        .starts_with("logical (immediate): 0x5 is not a 64-bit bitmask immediate")
    );
    assert_eq!(
        msg(Inst::AddSubImm {
            op: AddSub::Add,
            s: false,
            w: X,
            rd: X0,
            rn: X1,
            imm: 0x1001
        }),
        "add/subtract (immediate): imm 0x1001 has no encoding (expected 0..=4095, or 0..=4095 shifted left by 12)"
    );
}

#[test]
fn registers() {
    assert_eq!(Reg::x(30), Some(Reg::LR));
    assert_eq!(Reg::x(31), None);
    assert_eq!(VReg::new(31), Some(VReg::V31));
    assert_eq!(VReg::new(32), None);
    assert_eq!(Reg::SP.field(), 31);
    assert_eq!(Reg::ZR.field(), 31);
    assert_ne!(Reg::SP, Reg::ZR);
    assert_eq!(format!("{} {} {}", Reg::X7, Reg::SP, Reg::ZR), "x7 sp zr");
    for c in Cond::ALL {
        assert_eq!(c.invert().invert(), c);
        assert_eq!(c.invert().field(), c.field() ^ 1);
    }
}
