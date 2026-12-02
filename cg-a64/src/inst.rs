//! The A64 instruction subset: operand enums and [`Inst`].
//!
//! Section references are to the Arm Architecture Reference Manual for
//! A-profile (DDI 0487), chapter C4 "A64 Instruction Set Encoding".

use crate::form::Form;
use crate::reg::{FpSize, Reg, VReg, Width};

/// ADD or SUB.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AddSub {
    Add,
    Sub,
}

/// Logical operations. With `invert` in [`Inst::LogicalShifted`] they
/// become BIC, ORN, EON and BICS.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LogicOp {
    And,
    Orr,
    Eor,
    /// AND that sets the flags (TST is `ANDS ZR, ...`).
    Ands,
}

/// Shift applied to the register operand of a shifted-register form.
/// `Ror` is valid only for the logical instructions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shift {
    Lsl,
    Lsr,
    Asr,
    Ror,
}

/// Extension applied to the register operand of an extended-register
/// ADD/SUB, then shifted left by 0..=4.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Extend {
    Uxtb,
    Uxth,
    Uxtw,
    Uxtx,
    Sxtb,
    Sxth,
    Sxtw,
    Sxtx,
}

/// Move-wide operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MovOp {
    /// `rd = !(imm << shift)`
    Movn,
    /// `rd = imm << shift`
    Movz,
    /// Replace the 16 bits at `shift`, keep the rest.
    Movk,
}

/// Bitfield moves; LSL/LSR/ASR (immediate), SXT*/UXT*, UBFX, SBFX, BFI and
/// BFXIL are aliases of these (see [`crate::alias`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BitfieldOp {
    Sbfm,
    Bfm,
    Ubfm,
}

/// Data-processing (2 source).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dp2Op {
    /// Unsigned divide; division by zero gives 0.
    Udiv,
    /// Signed divide; division by zero gives 0, MIN / -1 gives MIN.
    Sdiv,
    /// Shift by register (amount taken modulo the width).
    Lslv,
    Lsrv,
    Asrv,
    Rorv,
}

/// Data-processing (1 source).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dp1Op {
    Rbit,
    /// Reverse bytes in each halfword.
    Rev16,
    /// Reverse bytes in each word (X width only).
    Rev32,
    /// Reverse all bytes of the register.
    Rev,
    Clz,
    Cls,
}

/// Data-processing (3 source). Only `Madd` and `Msub` take both widths; the
/// long and high forms are X-width (the long forms read W sources).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dp3Op {
    /// `rd = ra + rn * rm` (MUL is `ra = ZR`).
    Madd,
    /// `rd = ra - rn * rm` (MNEG is `ra = ZR`).
    Msub,
    /// `xd = xa + sext(wn) * sext(wm)` (SMULL is `ra = ZR`).
    Smaddl,
    Smsubl,
    /// `xd = xa + zext(wn) * zext(wm)` (UMULL is `ra = ZR`).
    Umaddl,
    Umsubl,
    /// High 64 bits of the signed 128-bit product; `ra` must be ZR.
    Smulh,
    /// High 64 bits of the unsigned 128-bit product; `ra` must be ZR.
    Umulh,
}

/// Conditional select operations: `rd = cond ? rn : f(rm)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CondSelOp {
    Csel,
    /// `f(rm) = rm + 1` (CSET is `CSINC rd, ZR, ZR, !cond`).
    Csinc,
    /// `f(rm) = !rm` (CSETM is `CSINV rd, ZR, ZR, !cond`).
    Csinv,
    /// `f(rm) = -rm`.
    Csneg,
}

/// Conditional compare: if `cond` holds, set the flags from the compare,
/// else set them to `nzcv`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CcmpOp {
    /// Flags of `rn + rhs`.
    Ccmn,
    /// Flags of `rn - rhs`.
    Ccmp,
}

/// Condition codes (C1.2.4). `Hs` is also called CS and `Lo` CC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cond {
    Eq = 0,
    Ne = 1,
    Hs = 2,
    Lo = 3,
    Mi = 4,
    Pl = 5,
    Vs = 6,
    Vc = 7,
    Hi = 8,
    Ls = 9,
    Ge = 10,
    Lt = 11,
    Gt = 12,
    Le = 13,
    Al = 14,
    Nv = 15,
}

impl Cond {
    pub const ALL: [Cond; 16] = [
        Cond::Eq,
        Cond::Ne,
        Cond::Hs,
        Cond::Lo,
        Cond::Mi,
        Cond::Pl,
        Cond::Vs,
        Cond::Vc,
        Cond::Hi,
        Cond::Ls,
        Cond::Ge,
        Cond::Lt,
        Cond::Gt,
        Cond::Le,
        Cond::Al,
        Cond::Nv,
    ];

    /// The 4-bit field value.
    pub const fn field(self) -> u32 {
        self as u32
    }

    /// The opposite condition (flips bit 0). `Al` and `Nv` both mean
    /// "always", so their inverses are not "never".
    pub const fn invert(self) -> Cond {
        Cond::ALL[(self as usize) ^ 1]
    }
}

/// Integer loads and stores. The number is the access size; `Ldrs*32` and
/// `Ldrs*64` sign-extend into a W or an X register.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MemOp {
    Strb,
    Strh,
    Str32,
    Str64,
    /// Zero-extending loads.
    Ldrb,
    Ldrh,
    Ldr32,
    Ldr64,
    Ldrsb32,
    Ldrsb64,
    Ldrsh32,
    Ldrsh64,
    Ldrsw,
}

impl MemOp {
    pub const ALL: [MemOp; 13] = [
        MemOp::Strb,
        MemOp::Strh,
        MemOp::Str32,
        MemOp::Str64,
        MemOp::Ldrb,
        MemOp::Ldrh,
        MemOp::Ldr32,
        MemOp::Ldr64,
        MemOp::Ldrsb32,
        MemOp::Ldrsb64,
        MemOp::Ldrsh32,
        MemOp::Ldrsh64,
        MemOp::Ldrsw,
    ];

    /// `(size, opc)` fields of the load/store register encodings.
    pub const fn size_opc(self) -> (u32, u32) {
        match self {
            MemOp::Strb => (0, 0),
            MemOp::Ldrb => (0, 1),
            MemOp::Ldrsb64 => (0, 2),
            MemOp::Ldrsb32 => (0, 3),
            MemOp::Strh => (1, 0),
            MemOp::Ldrh => (1, 1),
            MemOp::Ldrsh64 => (1, 2),
            MemOp::Ldrsh32 => (1, 3),
            MemOp::Str32 => (2, 0),
            MemOp::Ldr32 => (2, 1),
            MemOp::Ldrsw => (2, 2),
            MemOp::Str64 => (3, 0),
            MemOp::Ldr64 => (3, 1),
        }
    }

    /// Access size in bytes.
    pub const fn bytes(self) -> u32 {
        1 << self.size_opc().0
    }

    pub const fn is_load(self) -> bool {
        self.size_opc().1 != 0
    }
}

/// How the index register of a register-offset address is extended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IndexExt {
    /// 64-bit index (`[xn, xm{, lsl #s}]`).
    Lsl,
    /// 32-bit index, zero-extended.
    Uxtw,
    /// 32-bit index, sign-extended.
    Sxtw,
    /// 64-bit index, written SXTX.
    Sxtx,
}

/// The address of a single-register load or store. Offsets are in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Addr {
    /// `[rn, #off]`, unsigned offset: `off` is a multiple of the access
    /// size in `0..=4095 * size`.
    Uimm { rn: Reg, off: u32 },
    /// `[rn, #off]`, unscaled (LDUR/STUR): `off` in -256..=255.
    Unscaled { rn: Reg, off: i32 },
    /// `[rn, #off]!`: `rn += off`, then access. `off` in -256..=255.
    PreIndex { rn: Reg, off: i32 },
    /// `[rn], #off`: access, then `rn += off`. `off` in -256..=255.
    PostIndex { rn: Reg, off: i32 },
    /// `[rn, rm{, ext} {#log2(size)}]`: `shift` scales the index by the
    /// access size.
    Reg {
        rn: Reg,
        rm: Reg,
        ext: IndexExt,
        shift: bool,
    },
}

impl Addr {
    /// `[rn]`.
    pub const fn base(rn: Reg) -> Addr {
        Addr::Uimm { rn, off: 0 }
    }

    /// `[rn, #off]` for an access of `bytes` bytes: the unsigned-offset
    /// form when `off` fits it, else the unscaled form when `off` is in
    /// -256..=255, else `None`.
    pub fn offset(rn: Reg, off: i64, bytes: u32) -> Option<Addr> {
        let b = bytes as i64;
        if off >= 0 && off % b == 0 && off / b <= 4095 {
            Some(Addr::Uimm {
                rn,
                off: off as u32,
            })
        } else if (-256..=255).contains(&off) {
            Some(Addr::Unscaled {
                rn,
                off: off as i32,
            })
        } else {
            None
        }
    }

    pub(crate) fn form(&self) -> Form {
        match self {
            Addr::Uimm { .. } => Form::LdstUimm,
            Addr::Unscaled { .. } => Form::LdstUnscaled,
            Addr::PreIndex { .. } => Form::LdstPreIndex,
            Addr::PostIndex { .. } => Form::LdstPostIndex,
            Addr::Reg { .. } => Form::LdstRegOffset,
        }
    }
}

/// Integer load/store pair operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PairOp {
    Stp32,
    Ldp32,
    /// Load two words, sign-extending each into an X register.
    Ldpsw,
    Stp64,
    Ldp64,
}

/// Addressing of a pair: `[rn, #off]`, `[rn, #off]!` or `[rn], #off`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PairMode {
    Offset,
    PreIndex,
    PostIndex,
}

/// Access size of the exclusive, ordered and atomic memory instructions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MemSize {
    B,
    H,
    W,
    X,
}

impl MemSize {
    /// The `size` field.
    pub const fn field(self) -> u32 {
        self as u32
    }
}

/// Atomic read-modify-write operations (ARMv8.1 LSE, not in Android's ARMv8.0 baseline: lowering must not
/// emit it unconditionally (see the crate docs on atomics)). Each loads the old value into `rt` and stores
/// `old op rs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RmwOp {
    /// `old + rs`.
    Ldadd,
    /// `old & !rs`.
    Ldclr,
    /// `old ^ rs`.
    Ldeor,
    /// `old | rs`.
    Ldset,
    /// `rs` (swap).
    Swp,
}

/// Memory barrier domain and access types (the CRm field of DMB/DSB).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Barrier {
    OshLd = 0b0001,
    OshSt = 0b0010,
    Osh = 0b0011,
    NshLd = 0b0101,
    NshSt = 0b0110,
    Nsh = 0b0111,
    IshLd = 0b1001,
    IshSt = 0b1010,
    Ish = 0b1011,
    Ld = 0b1101,
    St = 0b1110,
    Sy = 0b1111,
}

/// System registers reachable by MRS/MSR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SysReg {
    /// Thread pointer, read-write at EL0 (Bionic's TLS base).
    TpidrEl0,
    /// Read-only thread pointer at EL0.
    TpidrroEl0,
    /// The condition flags.
    Nzcv,
    /// Floating-point control register.
    Fpcr,
    /// Floating-point status register.
    Fpsr,
    /// Virtual counter.
    CntvctEl0,
    /// Counter frequency.
    CntfrqEl0,
}

impl SysReg {
    /// `(op0, op1, CRn, CRm, op2)`.
    pub const fn fields(self) -> (u32, u32, u32, u32, u32) {
        match self {
            SysReg::TpidrEl0 => (3, 3, 13, 0, 2),
            SysReg::TpidrroEl0 => (3, 3, 13, 0, 3),
            SysReg::Nzcv => (3, 3, 4, 2, 0),
            SysReg::Fpcr => (3, 3, 4, 4, 0),
            SysReg::Fpsr => (3, 3, 4, 4, 1),
            SysReg::CntvctEl0 => (3, 3, 14, 0, 2),
            SysReg::CntfrqEl0 => (3, 3, 14, 0, 0),
        }
    }
}

/// Floating-point data-processing (2 source).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FpOp2 {
    Fmul,
    Fdiv,
    Fadd,
    Fsub,
    Fmax,
    Fmin,
    Fmaxnm,
    Fminnm,
    Fnmul,
}

/// Floating-point data-processing (1 source), same precision in and out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FpOp1 {
    Fmov,
    Fabs,
    Fneg,
    Fsqrt,
}

/// One A64 instruction with its operands.
///
/// Branch and literal offsets are in bytes, relative to the address of the
/// instruction itself. [`crate::encode`] checks every operand and returns an
/// [`crate::Error`] naming the operand that does not fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Inst {
    /// `ADD/SUB{S} rd, rn, #imm`: `imm` in 0..=4095, or a multiple of 4096
    /// up to 4095 << 12. `rd` may be SP unless `s`; `rn` may be SP.
    AddSubImm {
        op: AddSub,
        s: bool,
        w: Width,
        rd: Reg,
        rn: Reg,
        imm: u32,
    },
    /// `ADD/SUB{S} rd, rn, rm{, shift #amount}`; no ROR; ZR, not SP.
    AddSubShifted {
        op: AddSub,
        s: bool,
        w: Width,
        rd: Reg,
        rn: Reg,
        rm: Reg,
        shift: Shift,
        amount: u8,
    },
    /// `ADD/SUB{S} rd, rn, rm, ext #amount`, `amount` in 0..=4. `rd` may be
    /// SP unless `s`; `rn` may be SP; `rm` may be ZR.
    AddSubExtended {
        op: AddSub,
        s: bool,
        w: Width,
        rd: Reg,
        rn: Reg,
        rm: Reg,
        ext: Extend,
        amount: u8,
    },
    /// `ADC/SBC{S} rd, rn, rm`.
    AddSubCarry {
        op: AddSub,
        s: bool,
        w: Width,
        rd: Reg,
        rn: Reg,
        rm: Reg,
    },
    /// `AND/ORR/EOR/ANDS rd, rn, #imm` with a bitmask immediate. `rd` may
    /// be SP except for ANDS.
    LogicalImm {
        op: LogicOp,
        w: Width,
        rd: Reg,
        rn: Reg,
        imm: u64,
    },
    /// `AND/ORR/EOR/ANDS rd, rn, rm{, shift #amount}`; with `invert`,
    /// BIC/ORN/EON/BICS (the shifted `rm` is inverted).
    LogicalShifted {
        op: LogicOp,
        invert: bool,
        w: Width,
        rd: Reg,
        rn: Reg,
        rm: Reg,
        shift: Shift,
        amount: u8,
    },
    /// `MOVN/MOVZ/MOVK rd, #imm, LSL #shift`, `shift` in {0, 16, 32, 48}
    /// (W: {0, 16}).
    MoveWide {
        op: MovOp,
        w: Width,
        rd: Reg,
        imm: u16,
        shift: u8,
    },
    /// `SBFM/BFM/UBFM rd, rn, #immr, #imms`.
    Bitfield {
        op: BitfieldOp,
        w: Width,
        rd: Reg,
        rn: Reg,
        immr: u8,
        imms: u8,
    },
    /// `EXTR rd, rn, rm, #lsb`: bits `lsb..` of the pair `rn:rm`
    /// (ROR #lsb is `rn == rm`).
    Extract {
        w: Width,
        rd: Reg,
        rn: Reg,
        rm: Reg,
        lsb: u8,
    },
    /// UDIV, SDIV, LSLV, LSRV, ASRV, RORV.
    DataProc2 {
        op: Dp2Op,
        w: Width,
        rd: Reg,
        rn: Reg,
        rm: Reg,
    },
    /// RBIT, REV16, REV32, REV, CLZ, CLS.
    DataProc1 {
        op: Dp1Op,
        w: Width,
        rd: Reg,
        rn: Reg,
    },
    /// MADD, MSUB, SMADDL, SMSUBL, UMADDL, UMSUBL, SMULH, UMULH.
    DataProc3 {
        op: Dp3Op,
        w: Width,
        rd: Reg,
        rn: Reg,
        rm: Reg,
        ra: Reg,
    },
    /// CSEL, CSINC, CSINV, CSNEG.
    CondSelect {
        op: CondSelOp,
        w: Width,
        rd: Reg,
        rn: Reg,
        rm: Reg,
        cond: Cond,
    },
    /// `CCMP/CCMN rn, rm, #nzcv, cond`.
    CondCompareReg {
        op: CcmpOp,
        w: Width,
        rn: Reg,
        rm: Reg,
        nzcv: u8,
        cond: Cond,
    },
    /// `CCMP/CCMN rn, #imm, #nzcv, cond`, `imm` in 0..=31.
    CondCompareImm {
        op: CcmpOp,
        w: Width,
        rn: Reg,
        imm: u8,
        nzcv: u8,
        cond: Cond,
    },
    /// `ADR rd, label`: `offset` in -2^20..2^20.
    Adr { rd: Reg, offset: i32 },
    /// `ADRP rd, label`: `rd = (pc & !0xfff) + offset`, where `offset` is
    /// the difference of the two 4 KiB pages: a multiple of 4096 in
    /// -2^32..2^32.
    Adrp { rd: Reg, offset: i64 },
    /// `LDR/STR rt, addr` (all widths and sign extensions). `rt` may be ZR,
    /// the base may be SP.
    Ldst { op: MemOp, rt: Reg, addr: Addr },
    /// `LDR/STR st|dt, addr`.
    LdstFp {
        load: bool,
        size: FpSize,
        rt: VReg,
        addr: Addr,
    },
    /// `LDR wt|xt, label`: `offset` a multiple of 4 in -2^20..2^20.
    LdrLiteral { w: Width, rt: Reg, offset: i32 },
    /// `LDR st|dt, label`.
    LdrLiteralFp { size: FpSize, rt: VReg, offset: i32 },
    /// `LDP/STP/LDPSW rt1, rt2, [rn...]`: `offset` a multiple of the
    /// element size in -64..=63 elements.
    Pair {
        op: PairOp,
        mode: PairMode,
        rt1: Reg,
        rt2: Reg,
        rn: Reg,
        offset: i32,
    },
    /// `LDP/STP st1|dt1, st2|dt2, [rn...]`.
    PairFp {
        load: bool,
        size: FpSize,
        mode: PairMode,
        rt1: VReg,
        rt2: VReg,
        rn: Reg,
        offset: i32,
    },
    /// `LDXR/LDAXR{B,H} rt, [rn]`.
    LoadExclusive {
        acquire: bool,
        size: MemSize,
        rt: Reg,
        rn: Reg,
    },
    /// `STXR/STLXR{B,H} ws, rt, [rn]`: `ws` gets 0 on success, 1 on failure.
    StoreExclusive {
        release: bool,
        size: MemSize,
        rs: Reg,
        rt: Reg,
        rn: Reg,
    },
    /// `LDAR{B,H} rt, [rn]`.
    LoadAcquire { size: MemSize, rt: Reg, rn: Reg },
    /// `STLR{B,H} rt, [rn]`.
    StoreRelease { size: MemSize, rt: Reg, rn: Reg },
    /// `CAS{A}{L}{B,H} rs, rt, [rn]`: compare `[rn]` with `rs`, store `rt`
    /// if equal; `rs` gets the old value. ARMv8.1 LSE, not in Android's
    /// ARMv8.0 baseline: lowering must not emit it unconditionally (see the
    /// crate docs on atomics).
    Cas {
        acquire: bool,
        release: bool,
        size: MemSize,
        rs: Reg,
        rt: Reg,
        rn: Reg,
    },
    /// `LDADD/LDCLR/LDEOR/LDSET/SWP{A}{L}{B,H} rs, rt, [rn]`. ARMv8.1 LSE,
    /// not in Android's ARMv8.0 baseline: lowering must not emit it
    /// unconditionally (see the crate docs on atomics).
    AtomicRmw {
        op: RmwOp,
        acquire: bool,
        release: bool,
        size: MemSize,
        rs: Reg,
        rt: Reg,
        rn: Reg,
    },
    /// `B label`: `offset` a multiple of 4 in -2^27..2^27.
    B { offset: i32 },
    /// `BL label`, same range as `B`.
    Bl { offset: i32 },
    /// `B.cond label`: `offset` a multiple of 4 in -2^20..2^20.
    BCond { cond: Cond, offset: i32 },
    /// `CBZ/CBNZ rt, label`, same range as `B.cond`.
    Cbz {
        nz: bool,
        w: Width,
        rt: Reg,
        offset: i32,
    },
    /// `TBZ/TBNZ rt, #bit, label`: `bit` in 0..=63, `offset` a multiple of
    /// 4 in -2^15..2^15.
    Tbz {
        nz: bool,
        rt: Reg,
        bit: u8,
        offset: i32,
    },
    /// `BR rn`.
    Br { rn: Reg },
    /// `BLR rn`.
    Blr { rn: Reg },
    /// `RET rn` (normally X30).
    Ret { rn: Reg },
    /// `SVC #imm`.
    Svc { imm: u16 },
    /// `BRK #imm`.
    Brk { imm: u16 },
    /// `UDF #imm`: permanently undefined; Linux delivers SIGILL. Lowering
    /// uses it as the trap instruction (x86-64 uses `ud2`).
    Udf { imm: u16 },
    /// `NOP`.
    Nop,
    /// `DMB option`.
    Dmb { opt: Barrier },
    /// `DSB option`.
    Dsb { opt: Barrier },
    /// `ISB` (SY).
    Isb,
    /// `MRS rt, sysreg`.
    Mrs { rt: Reg, sr: SysReg },
    /// `MSR sysreg, rt`. Only writable registers: TPIDR_EL0, NZCV, FPCR and
    /// FPSR (TPIDRRO_EL0, CNTVCT_EL0 and CNTFRQ_EL0 are read-only at EL0).
    Msr { sr: SysReg, rt: Reg },
    /// FMUL, FDIV, FADD, FSUB, FMAX, FMIN, FMAXNM, FMINNM, FNMUL.
    FpDp2 {
        op: FpOp2,
        size: FpSize,
        rd: VReg,
        rn: VReg,
        rm: VReg,
    },
    /// FMOV (register), FABS, FNEG, FSQRT.
    FpDp1 {
        op: FpOp1,
        size: FpSize,
        rd: VReg,
        rn: VReg,
    },
    /// `FCVT`: from `from` to the other precision.
    FpCvt { from: FpSize, rd: VReg, rn: VReg },
    /// `FCMP rn, rm`, or `FCMP rn, #0.0` when `rm` is `None`.
    FpCmp {
        size: FpSize,
        rn: VReg,
        rm: Option<VReg>,
    },
    /// `FCSEL rd, rn, rm, cond`.
    FpCondSelect {
        size: FpSize,
        rd: VReg,
        rn: VReg,
        rm: VReg,
        cond: Cond,
    },
    /// `SCVTF/UCVTF rd, rn`: integer `rn` (width `w`) to float.
    IntToFp {
        signed: bool,
        w: Width,
        size: FpSize,
        rd: VReg,
        rn: Reg,
    },
    /// `FCVTZS/FCVTZU rd, rn`: float to integer, rounding toward zero
    /// (saturates; NaN gives 0).
    FpToInt {
        signed: bool,
        w: Width,
        size: FpSize,
        rd: Reg,
        rn: VReg,
    },
    /// `FMOV st, wn` (W) or `FMOV dt, xn` (X): copy bits.
    FmovToFp { w: Width, rd: VReg, rn: Reg },
    /// `FMOV wd, sn` (W) or `FMOV xd, dn` (X): copy bits.
    FmovFromFp { w: Width, rd: Reg, rn: VReg },
}

impl Inst {
    /// The encoding form (decode class) this instruction is emitted as.
    pub fn form(&self) -> Form {
        use Inst::*;
        match self {
            AddSubImm { .. } => Form::AddSubImm,
            AddSubShifted { .. } => Form::AddSubShifted,
            AddSubExtended { .. } => Form::AddSubExtended,
            AddSubCarry { .. } => Form::AddSubCarry,
            LogicalImm { .. } => Form::LogicalImm,
            LogicalShifted { .. } => Form::LogicalShifted,
            MoveWide { .. } => Form::MoveWide,
            Bitfield { .. } => Form::Bitfield,
            Extract { .. } => Form::Extract,
            DataProc2 { .. } => Form::DataProc2,
            DataProc1 { .. } => Form::DataProc1,
            DataProc3 { .. } => Form::DataProc3,
            CondSelect { .. } => Form::CondSelect,
            CondCompareReg { .. } => Form::CondCompareReg,
            CondCompareImm { .. } => Form::CondCompareImm,
            Adr { .. } => Form::Adr,
            Adrp { .. } => Form::Adrp,
            Ldst { addr, .. } | LdstFp { addr, .. } => addr.form(),
            LdrLiteral { .. } | LdrLiteralFp { .. } => Form::LdrLiteral,
            Pair { mode, .. } | PairFp { mode, .. } => match mode {
                PairMode::Offset => Form::LdstPairOffset,
                PairMode::PreIndex => Form::LdstPairPreIndex,
                PairMode::PostIndex => Form::LdstPairPostIndex,
            },
            LoadExclusive { .. } | StoreExclusive { .. } => Form::LdstExclusive,
            LoadAcquire { .. } | StoreRelease { .. } => Form::LdstOrdered,
            Cas { .. } => Form::Cas,
            AtomicRmw { .. } => Form::AtomicRmw,
            B { .. } => Form::B,
            Bl { .. } => Form::Bl,
            BCond { .. } => Form::BCond,
            Cbz { .. } => Form::Cbz,
            Tbz { .. } => Form::Tbz,
            Br { .. } => Form::Br,
            Blr { .. } => Form::Blr,
            Ret { .. } => Form::Ret,
            Svc { .. } => Form::Svc,
            Brk { .. } => Form::Brk,
            Udf { .. } => Form::Udf,
            Nop => Form::Nop,
            Dmb { .. } | Dsb { .. } | Isb => Form::Barrier,
            Mrs { .. } => Form::Mrs,
            Msr { .. } => Form::Msr,
            FpDp2 { .. } => Form::FpDataProc2,
            FpDp1 { .. } | FpCvt { .. } => Form::FpDataProc1,
            FpCmp { .. } => Form::FpCompare,
            FpCondSelect { .. } => Form::FpCondSelect,
            IntToFp { .. } | FpToInt { .. } | FmovToFp { .. } | FmovFromFp { .. } => {
                Form::FpIntConvert
            }
        }
    }

    /// Encodes this instruction; see [`crate::encode`].
    pub fn encode(&self) -> Result<u32, crate::Error> {
        crate::encode::encode(self)
    }
}
