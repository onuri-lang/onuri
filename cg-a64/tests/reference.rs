//! Well-known encodings, as disassemblers print them (`objdump -d` word
//! order). These are a second source next to the field-by-field diagrams of
//! `golden.rs`: common function prologues and epilogues, Linux syscall
//! stubs, and the aliases compilers use.

use cg_a64::alias::*;
use cg_a64::*;

const X0: Reg = Reg::X0;
const X1: Reg = Reg::X1;
const X2: Reg = Reg::X2;
const X3: Reg = Reg::X3;
const X8: Reg = Reg::X8;
const X16: Reg = Reg::X16;
const X29: Reg = Reg::X29;
const X30: Reg = Reg::X30;
const SP: Reg = Reg::SP;
const ZR: Reg = Reg::ZR;
use Width::{W, X};

fn ok(r: Result<Inst, Error>) -> Inst {
    r.unwrap()
}

#[rustfmt::skip]
fn table() -> Vec<(Inst, u32, &'static str)> {
    let ldst = |op, rt, addr| Inst::Ldst { op, rt, addr };
    let base = Addr::base;
    vec![
        (ret(), 0xd65f03c0, "ret"),
        (Inst::Nop, 0xd503201f, "nop"),
        (Inst::Svc { imm: 0 }, 0xd4000001, "svc #0"),
        (Inst::Brk { imm: 1 }, 0xd4200020, "brk #1"),
        (Inst::Udf { imm: 0 }, 0x00000000, "udf #0"),
        (Inst::Br { rn: X16 }, 0xd61f0200, "br x16"),
        (Inst::Blr { rn: X8 }, 0xd63f0100, "blr x8"),
        (Inst::Ret { rn: X1 }, 0xd65f0020, "ret x1"),
        (Inst::B { offset: 0 }, 0x14000000, "b ."),
        (Inst::Bl { offset: 0 }, 0x94000000, "bl ."),
        (Inst::B { offset: -4 }, 0x17ffffff, "b .-4"),
        (Inst::BCond { cond: Cond::Eq, offset: 0 }, 0x54000000, "b.eq ."),
        (Inst::BCond { cond: Cond::Ne, offset: 8 }, 0x54000041, "b.ne .+8"),
        (Inst::Cbz { nz: false, w: X, rt: X0, offset: 0 }, 0xb4000000, "cbz x0, ."),
        (Inst::Cbz { nz: true, w: W, rt: X0, offset: 0 }, 0x35000000, "cbnz w0, ."),
        (Inst::Tbz { nz: false, rt: X0, bit: 63, offset: 0 }, 0xb6f80000, "tbz x0, #63, ."),
        (Inst::Tbz { nz: true, rt: X0, bit: 0, offset: 0 }, 0x37000000, "tbnz w0, #0, ."),
        (Inst::Adr { rd: X0, offset: 0 }, 0x10000000, "adr x0, ."),
        (Inst::Adrp { rd: X0, offset: 0 }, 0x90000000, "adrp x0, ."),
        // Prologue and epilogue.
        (Inst::Pair { op: PairOp::Stp64, mode: PairMode::PreIndex, rt1: X29, rt2: X30, rn: SP, offset: -16 }, 0xa9bf7bfd, "stp x29, x30, [sp, #-16]!"),
        (mov(X, X29, SP), 0x910003fd, "mov x29, sp"),
        (Inst::Pair { op: PairOp::Ldp64, mode: PairMode::PostIndex, rt1: X29, rt2: X30, rn: SP, offset: 16 }, 0xa8c17bfd, "ldp x29, x30, [sp], #16"),
        (Inst::Pair { op: PairOp::Ldp64, mode: PairMode::Offset, rt1: X0, rt2: X1, rn: SP, offset: 0 }, 0xa94007e0, "ldp x0, x1, [sp]"),
        (Inst::Pair { op: PairOp::Stp64, mode: PairMode::Offset, rt1: X0, rt2: X1, rn: SP, offset: 16 }, 0xa90107e0, "stp x0, x1, [sp, #16]"),
        (Inst::Pair { op: PairOp::Ldp32, mode: PairMode::Offset, rt1: X0, rt2: X1, rn: X2, offset: 0 }, 0x29400440, "ldp w0, w1, [x2]"),
        (Inst::PairFp { load: false, size: FpSize::D, mode: PairMode::PreIndex, rt1: VReg::V8, rt2: VReg::V9, rn: SP, offset: -16 }, 0x6dbf27e8, "stp d8, d9, [sp, #-16]!"),
        (Inst::PairFp { load: true, size: FpSize::D, mode: PairMode::Offset, rt1: VReg::V0, rt2: VReg::V1, rn: SP, offset: 0 }, 0x6d4007e0, "ldp d0, d1, [sp]"),
        (Inst::AddSubImm { op: AddSub::Sub, s: false, w: X, rd: SP, rn: SP, imm: 16 }, 0xd10043ff, "sub sp, sp, #16"),
        (Inst::AddSubImm { op: AddSub::Add, s: false, w: X, rd: SP, rn: SP, imm: 16 }, 0x910043ff, "add sp, sp, #16"),
        (Inst::AddSubImm { op: AddSub::Add, s: false, w: X, rd: X0, rn: X0, imm: 1 }, 0x91000400, "add x0, x0, #1"),
        // Linux syscall stub.
        (Inst::MoveWide { op: MovOp::Movz, w: X, rd: X8, imm: 93, shift: 0 }, 0xd2800ba8, "mov x8, #93"),
        (Inst::MoveWide { op: MovOp::Movz, w: X, rd: X0, imm: 0, shift: 0 }, 0xd2800000, "mov x0, #0"),
        (Inst::MoveWide { op: MovOp::Movz, w: W, rd: X0, imm: 0, shift: 0 }, 0x52800000, "mov w0, #0"),
        (Inst::MoveWide { op: MovOp::Movk, w: X, rd: X0, imm: 1, shift: 16 }, 0xf2a00020, "movk x0, #1, lsl #16"),
        (Inst::MoveWide { op: MovOp::Movn, w: X, rd: X0, imm: 0, shift: 0 }, 0x92800000, "mov x0, #-1"),
        (Inst::MoveWide { op: MovOp::Movz, w: X, rd: X0, imm: 1, shift: 48 }, 0xd2e00020, "mov x0, #0x1000000000000"),
        // Moves, compares and arithmetic.
        (mov(X, X0, X1), 0xaa0103e0, "mov x0, x1"),
        (mov(W, X0, X1), 0x2a0103e0, "mov w0, w1"),
        (mvn(X, X0, X1), 0xaa2103e0, "mvn x0, x1"),
        (neg(X, X0, X1), 0xcb0103e0, "neg x0, x1"),
        (cmp_imm(X, X0, 0), 0xf100001f, "cmp x0, #0"),
        (cmp(W, X0, X1), 0x6b01001f, "cmp w0, w1"),
        (cmn_imm(X, X0, 1), 0xb100041f, "cmn x0, #1"),
        (tst_imm(X, X0, 1), 0xf240001f, "tst x0, #1"),
        (tst(X, X0, X1), 0xea01001f, "tst x0, x1"),
        (Inst::AddSubShifted { op: AddSub::Add, s: false, w: X, rd: X0, rn: X1, rm: X2, shift: Shift::Lsl, amount: 3 }, 0x8b020c20, "add x0, x1, x2, lsl #3"),
        (Inst::AddSubExtended { op: AddSub::Add, s: false, w: X, rd: X0, rn: SP, rm: X1, ext: Extend::Uxtx, amount: 0 }, 0x8b2163e0, "add x0, sp, x1"),
        (Inst::AddSubExtended { op: AddSub::Add, s: false, w: X, rd: X0, rn: X1, rm: X2, ext: Extend::Sxtw, amount: 0 }, 0x8b22c020, "add x0, x1, w2, sxtw"),
        (Inst::AddSubCarry { op: AddSub::Add, s: false, w: X, rd: X0, rn: X1, rm: X2 }, 0x9a020020, "adc x0, x1, x2"),
        (Inst::AddSubCarry { op: AddSub::Sub, s: false, w: X, rd: X0, rn: X1, rm: X2 }, 0xda020020, "sbc x0, x1, x2"),
        (Inst::LogicalImm { op: LogicOp::And, w: X, rd: X0, rn: X1, imm: 0xff }, 0x92401c20, "and x0, x1, #0xff"),
        (Inst::LogicalImm { op: LogicOp::Orr, w: X, rd: X0, rn: X1, imm: 1 }, 0xb2400020, "orr x0, x1, #1"),
        (Inst::LogicalImm { op: LogicOp::And, w: W, rd: X0, rn: X1, imm: 1 }, 0x12000020, "and w0, w1, #1"),
        (Inst::LogicalImm { op: LogicOp::Eor, w: X, rd: X0, rn: X1, imm: 0x5555_5555_5555_5555 }, 0xd200f020, "eor x0, x1, #0x5555555555555555"),
        (Inst::LogicalShifted { op: LogicOp::And, invert: true, w: X, rd: X0, rn: X1, rm: X2, shift: Shift::Lsl, amount: 0 }, 0x8a220020, "bic x0, x1, x2"),
        (Inst::LogicalShifted { op: LogicOp::Orr, invert: true, w: X, rd: X0, rn: X1, rm: X2, shift: Shift::Lsl, amount: 0 }, 0xaa220020, "orn x0, x1, x2"),
        (Inst::LogicalShifted { op: LogicOp::Eor, invert: true, w: X, rd: X0, rn: X1, rm: X2, shift: Shift::Lsl, amount: 0 }, 0xca220020, "eon x0, x1, x2"),
        (mul(X, X0, X1, X2), 0x9b027c20, "mul x0, x1, x2"),
        (Inst::DataProc3 { op: Dp3Op::Madd, w: X, rd: X0, rn: X1, rm: X2, ra: X3 }, 0x9b020c20, "madd x0, x1, x2, x3"),
        (Inst::DataProc3 { op: Dp3Op::Msub, w: X, rd: X0, rn: X1, rm: X2, ra: X3 }, 0x9b028c20, "msub x0, x1, x2, x3"),
        (mulh(false, X0, X1, X2), 0x9bc27c20, "umulh x0, x1, x2"),
        (mulh(true, X0, X1, X2), 0x9b427c20, "smulh x0, x1, x2"),
        (mull(true, X0, X1, X2), 0x9b227c20, "smull x0, w1, w2"),
        (mull(false, X0, X1, X2), 0x9ba27c20, "umull x0, w1, w2"),
        (Inst::DataProc2 { op: Dp2Op::Udiv, w: X, rd: X0, rn: X1, rm: X2 }, 0x9ac20820, "udiv x0, x1, x2"),
        (Inst::DataProc2 { op: Dp2Op::Sdiv, w: X, rd: X0, rn: X1, rm: X2 }, 0x9ac20c20, "sdiv x0, x1, x2"),
        (Inst::DataProc2 { op: Dp2Op::Lslv, w: X, rd: X0, rn: X1, rm: X2 }, 0x9ac22020, "lsl x0, x1, x2"),
        (Inst::DataProc2 { op: Dp2Op::Lsrv, w: X, rd: X0, rn: X1, rm: X2 }, 0x9ac22420, "lsr x0, x1, x2"),
        (Inst::DataProc2 { op: Dp2Op::Asrv, w: X, rd: X0, rn: X1, rm: X2 }, 0x9ac22820, "asr x0, x1, x2"),
        (Inst::DataProc2 { op: Dp2Op::Rorv, w: X, rd: X0, rn: X1, rm: X2 }, 0x9ac22c20, "ror x0, x1, x2"),
        (ok(lsl_imm(X, X0, X1, 3)), 0xd37df020, "lsl x0, x1, #3"),
        (ok(lsr_imm(X, X0, X1, 3)), 0xd343fc20, "lsr x0, x1, #3"),
        (ok(asr_imm(X, X0, X1, 3)), 0x9343fc20, "asr x0, x1, #3"),
        (ok(ror_imm(X, X0, X1, 3)), 0x93c10c20, "ror x0, x1, #3"),
        (ok(lsl_imm(W, X0, X1, 0)), 0x53007c20, "lsl w0, w1, #0"),
        (sxtw(X0, X1), 0x93407c20, "sxtw x0, w1"),
        (sxtb(X, X0, X1), 0x93401c20, "sxtb x0, w1"),
        (sxth(X, X0, X1), 0x93403c20, "sxth x0, w1"),
        (sxtb(W, X0, X1), 0x13001c20, "sxtb w0, w1"),
        (uxtb(X0, X1), 0x53001c20, "uxtb w0, w1"),
        (uxth(X0, X1), 0x53003c20, "uxth w0, w1"),
        (uxtw(X0, X1), 0x2a0103e0, "mov w0, w1"),
        (ok(ubfx(X, X0, X1, 4, 8)), 0xd3442c20, "ubfx x0, x1, #4, #8"),
        (ok(sbfx(W, X0, X1, 0, 16)), 0x13003c20, "sxth w0, w1"),
        (ok(bfi(W, X0, X1, 4, 4)), 0x331c0c20, "bfi w0, w1, #4, #4"),
        (ok(bfxil(X, X0, X1, 8, 8)), 0xb3483c20, "bfxil x0, x1, #8, #8"),
        (Inst::DataProc1 { op: Dp1Op::Clz, w: X, rd: X0, rn: X1 }, 0xdac01020, "clz x0, x1"),
        (Inst::DataProc1 { op: Dp1Op::Rbit, w: X, rd: X0, rn: X1 }, 0xdac00020, "rbit x0, x1"),
        (Inst::DataProc1 { op: Dp1Op::Rev, w: X, rd: X0, rn: X1 }, 0xdac00c20, "rev x0, x1"),
        (Inst::DataProc1 { op: Dp1Op::Rev, w: W, rd: X0, rn: X1 }, 0x5ac00820, "rev w0, w1"),
        (Inst::DataProc1 { op: Dp1Op::Rev16, w: W, rd: X0, rn: X1 }, 0x5ac00420, "rev16 w0, w1"),
        (ok(cset(W, X0, Cond::Eq)), 0x1a9f17e0, "cset w0, eq"),
        (ok(csetm(X, X0, Cond::Ne)), 0xda9f03e0, "csetm x0, ne"),
        (Inst::CondSelect { op: CondSelOp::Csel, w: X, rd: X0, rn: X1, rm: X2, cond: Cond::Eq }, 0x9a820020, "csel x0, x1, x2, eq"),
        (Inst::CondSelect { op: CondSelOp::Csneg, w: X, rd: X0, rn: X1, rm: X2, cond: Cond::Eq }, 0xda820420, "csneg x0, x1, x2, eq"),
        (Inst::CondSelect { op: CondSelOp::Csinv, w: X, rd: X0, rn: X1, rm: X2, cond: Cond::Eq }, 0xda820020, "csinv x0, x1, x2, eq"),
        (Inst::CondCompareReg { op: CcmpOp::Ccmp, w: X, rn: X0, rm: X1, nzcv: 0, cond: Cond::Eq }, 0xfa410000, "ccmp x0, x1, #0, eq"),
        (Inst::CondCompareImm { op: CcmpOp::Ccmp, w: X, rn: X0, imm: 1, nzcv: 0, cond: Cond::Ne }, 0xfa411800, "ccmp x0, #1, #0, ne"),
        // Loads and stores.
        (ldst(MemOp::Ldr64, X0, Addr::Uimm { rn: SP, off: 8 }), 0xf94007e0, "ldr x0, [sp, #8]"),
        (ldst(MemOp::Str64, X0, Addr::Uimm { rn: SP, off: 8 }), 0xf90007e0, "str x0, [sp, #8]"),
        (ldst(MemOp::Ldr32, X0, base(X1)), 0xb9400020, "ldr w0, [x1]"),
        (ldst(MemOp::Ldrb, X0, base(X1)), 0x39400020, "ldrb w0, [x1]"),
        (ldst(MemOp::Strb, X0, base(X1)), 0x39000020, "strb w0, [x1]"),
        (ldst(MemOp::Ldrh, X0, base(X1)), 0x79400020, "ldrh w0, [x1]"),
        (ldst(MemOp::Ldrsw, X0, base(X1)), 0xb9800020, "ldrsw x0, [x1]"),
        (ldst(MemOp::Ldrsb64, X0, base(X1)), 0x39800020, "ldrsb x0, [x1]"),
        (ldst(MemOp::Ldrsb32, X0, base(X1)), 0x39c00020, "ldrsb w0, [x1]"),
        (ldst(MemOp::Ldrsh64, X0, base(X1)), 0x79800020, "ldrsh x0, [x1]"),
        (ldst(MemOp::Ldrsh32, X0, base(X1)), 0x79c00020, "ldrsh w0, [x1]"),
        (ldst(MemOp::Ldr64, X0, Addr::Reg { rn: X1, rm: X2, ext: IndexExt::Lsl, shift: true }), 0xf8627820, "ldr x0, [x1, x2, lsl #3]"),
        (ldst(MemOp::Ldr64, X0, Addr::Reg { rn: X1, rm: X2, ext: IndexExt::Lsl, shift: false }), 0xf8626820, "ldr x0, [x1, x2]"),
        (ldst(MemOp::Ldr32, X0, Addr::Reg { rn: X1, rm: X2, ext: IndexExt::Sxtw, shift: true }), 0xb862d820, "ldr w0, [x1, w2, sxtw #2]"),
        (ldst(MemOp::Ldr64, X0, Addr::PreIndex { rn: X1, off: 8 }), 0xf8408c20, "ldr x0, [x1, #8]!"),
        (ldst(MemOp::Ldr64, X0, Addr::PostIndex { rn: X1, off: 8 }), 0xf8408420, "ldr x0, [x1], #8"),
        (ldst(MemOp::Str64, X0, Addr::PreIndex { rn: SP, off: -16 }), 0xf81f0fe0, "str x0, [sp, #-16]!"),
        (ldst(MemOp::Ldr64, X0, Addr::Unscaled { rn: X1, off: -8 }), 0xf85f8020, "ldur x0, [x1, #-8]"),
        (Inst::LdrLiteral { w: X, rt: X0, offset: 0 }, 0x58000000, "ldr x0, ."),
        (Inst::LdrLiteral { w: W, rt: X0, offset: 8 }, 0x18000040, "ldr w0, .+8"),
        (Inst::LdstFp { load: true, size: FpSize::D, rt: VReg::V0, addr: base(X1) }, 0xfd400020, "ldr d0, [x1]"),
        (Inst::LdstFp { load: false, size: FpSize::D, rt: VReg::V0, addr: base(X1) }, 0xfd000020, "str d0, [x1]"),
        (Inst::LdstFp { load: true, size: FpSize::S, rt: VReg::V0, addr: base(X1) }, 0xbd400020, "ldr s0, [x1]"),
        (Inst::LdstFp { load: true, size: FpSize::D, rt: VReg::V0, addr: Addr::PostIndex { rn: X1, off: 8 } }, 0xfc408420, "ldr d0, [x1], #8"),
        (Inst::LdrLiteralFp { size: FpSize::D, rt: VReg::V0, offset: 0 }, 0x5c000000, "ldr d0, ."),
        // Atomics and barriers.
        (Inst::LoadExclusive { acquire: true, size: MemSize::X, rt: X0, rn: X1 }, 0xc85ffc20, "ldaxr x0, [x1]"),
        (Inst::StoreExclusive { release: true, size: MemSize::X, rs: X2, rt: X0, rn: X1 }, 0xc802fc20, "stlxr w2, x0, [x1]"),
        (Inst::LoadExclusive { acquire: false, size: MemSize::X, rt: X0, rn: X1 }, 0xc85f7c20, "ldxr x0, [x1]"),
        (Inst::StoreExclusive { release: false, size: MemSize::X, rs: X2, rt: X0, rn: X1 }, 0xc8027c20, "stxr w2, x0, [x1]"),
        (Inst::LoadExclusive { acquire: true, size: MemSize::W, rt: X0, rn: X1 }, 0x885ffc20, "ldaxr w0, [x1]"),
        (Inst::LoadAcquire { size: MemSize::X, rt: X0, rn: X1 }, 0xc8dffc20, "ldar x0, [x1]"),
        (Inst::StoreRelease { size: MemSize::X, rt: X0, rn: X1 }, 0xc89ffc20, "stlr x0, [x1]"),
        (Inst::LoadAcquire { size: MemSize::B, rt: X0, rn: X1 }, 0x08dffc20, "ldarb w0, [x1]"),
        (Inst::Cas { acquire: true, release: true, size: MemSize::X, rs: X0, rt: X1, rn: X2 }, 0xc8e0fc41, "casal x0, x1, [x2]"),
        (Inst::Cas { acquire: false, release: false, size: MemSize::W, rs: X0, rt: X1, rn: X2 }, 0x88a07c41, "cas w0, w1, [x2]"),
        (Inst::AtomicRmw { op: RmwOp::Ldadd, acquire: true, release: true, size: MemSize::X, rs: X0, rt: X1, rn: X2 }, 0xf8e00041, "ldaddal x0, x1, [x2]"),
        (Inst::AtomicRmw { op: RmwOp::Swp, acquire: false, release: false, size: MemSize::X, rs: X0, rt: X1, rn: X2 }, 0xf8208041, "swp x0, x1, [x2]"),
        (Inst::Dmb { opt: Barrier::Ish }, 0xd5033bbf, "dmb ish"),
        (Inst::Dmb { opt: Barrier::Sy }, 0xd5033fbf, "dmb sy"),
        (Inst::Dsb { opt: Barrier::Sy }, 0xd5033f9f, "dsb sy"),
        (Inst::Dsb { opt: Barrier::Ish }, 0xd5033b9f, "dsb ish"),
        (Inst::Dmb { opt: Barrier::IshLd }, 0xd50339bf, "dmb ishld"),
        (Inst::Isb, 0xd5033fdf, "isb"),
        (Inst::Mrs { rt: X0, sr: SysReg::TpidrEl0 }, 0xd53bd040, "mrs x0, tpidr_el0"),
        (Inst::Msr { sr: SysReg::TpidrEl0, rt: X0 }, 0xd51bd040, "msr tpidr_el0, x0"),
        (Inst::Mrs { rt: X0, sr: SysReg::CntvctEl0 }, 0xd53be040, "mrs x0, cntvct_el0"),
        // Floating point.
        (Inst::FpDp2 { op: FpOp2::Fadd, size: FpSize::D, rd: VReg::V0, rn: VReg::V1, rm: VReg::V2 }, 0x1e622820, "fadd d0, d1, d2"),
        (Inst::FpDp2 { op: FpOp2::Fadd, size: FpSize::S, rd: VReg::V0, rn: VReg::V1, rm: VReg::V2 }, 0x1e222820, "fadd s0, s1, s2"),
        (Inst::FpDp2 { op: FpOp2::Fsub, size: FpSize::D, rd: VReg::V0, rn: VReg::V1, rm: VReg::V2 }, 0x1e623820, "fsub d0, d1, d2"),
        (Inst::FpDp2 { op: FpOp2::Fmul, size: FpSize::D, rd: VReg::V0, rn: VReg::V1, rm: VReg::V2 }, 0x1e620820, "fmul d0, d1, d2"),
        (Inst::FpDp2 { op: FpOp2::Fdiv, size: FpSize::D, rd: VReg::V0, rn: VReg::V1, rm: VReg::V2 }, 0x1e621820, "fdiv d0, d1, d2"),
        (Inst::FpDp1 { op: FpOp1::Fneg, size: FpSize::D, rd: VReg::V0, rn: VReg::V1 }, 0x1e614020, "fneg d0, d1"),
        (Inst::FpDp1 { op: FpOp1::Fabs, size: FpSize::D, rd: VReg::V0, rn: VReg::V1 }, 0x1e60c020, "fabs d0, d1"),
        (Inst::FpDp1 { op: FpOp1::Fsqrt, size: FpSize::D, rd: VReg::V0, rn: VReg::V1 }, 0x1e61c020, "fsqrt d0, d1"),
        (Inst::FpDp1 { op: FpOp1::Fmov, size: FpSize::D, rd: VReg::V0, rn: VReg::V1 }, 0x1e604020, "fmov d0, d1"),
        (Inst::FpCmp { size: FpSize::D, rn: VReg::V0, rm: Some(VReg::V1) }, 0x1e612000, "fcmp d0, d1"),
        (Inst::FpCmp { size: FpSize::D, rn: VReg::V0, rm: None }, 0x1e602008, "fcmp d0, #0.0"),
        (Inst::FpCvt { from: FpSize::S, rd: VReg::V0, rn: VReg::V1 }, 0x1e22c020, "fcvt d0, s1"),
        (Inst::FpCvt { from: FpSize::D, rd: VReg::V0, rn: VReg::V1 }, 0x1e624020, "fcvt s0, d1"),
        (Inst::FpCondSelect { size: FpSize::D, rd: VReg::V0, rn: VReg::V1, rm: VReg::V2, cond: Cond::Eq }, 0x1e620c20, "fcsel d0, d1, d2, eq"),
        (Inst::IntToFp { signed: true, w: X, size: FpSize::D, rd: VReg::V0, rn: X1 }, 0x9e620020, "scvtf d0, x1"),
        (Inst::IntToFp { signed: false, w: X, size: FpSize::D, rd: VReg::V0, rn: X1 }, 0x9e630020, "ucvtf d0, x1"),
        (Inst::IntToFp { signed: true, w: W, size: FpSize::D, rd: VReg::V0, rn: X1 }, 0x1e620020, "scvtf d0, w1"),
        (Inst::FpToInt { signed: true, w: X, size: FpSize::D, rd: X0, rn: VReg::V1 }, 0x9e780020, "fcvtzs x0, d1"),
        (Inst::FpToInt { signed: false, w: X, size: FpSize::D, rd: X0, rn: VReg::V1 }, 0x9e790020, "fcvtzu x0, d1"),
        (Inst::FmovFromFp { w: X, rd: X0, rn: VReg::V1 }, 0x9e660020, "fmov x0, d1"),
        (Inst::FmovToFp { w: X, rd: VReg::V0, rn: X1 }, 0x9e670020, "fmov d0, x1"),
        (Inst::FmovFromFp { w: W, rd: X0, rn: VReg::V1 }, 0x1e260020, "fmov w0, s1"),
        (Inst::FmovToFp { w: W, rd: VReg::V0, rn: X1 }, 0x1e270020, "fmov s0, w1"),
        (Inst::FmovToFp { w: X, rd: VReg::V0, rn: ZR }, 0x9e6703e0, "fmov d0, xzr"),
    ]
}

#[test]
fn reference_encodings() {
    let mut bad = Vec::new();
    for (inst, want, asm) in table() {
        match encode(&inst) {
            Ok(got) if got == want => {}
            Ok(got) => bad.push(format!("{asm}: got {got:#010x}, want {want:#010x}")),
            Err(e) => bad.push(format!("{asm}: {e}")),
        }
    }
    assert!(
        bad.is_empty(),
        "{} mismatches:\n{}",
        bad.len(),
        bad.join("\n")
    );
}
