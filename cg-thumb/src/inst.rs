//! Thumb-2 instructions and their encodings (ARMv7-M ARM, chapter A7).

use crate::Error;

/// A core register r0..r15.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reg(pub u8);

impl Reg {
    pub const R0: Reg = Reg(0);
    pub const R1: Reg = Reg(1);
    pub const R2: Reg = Reg(2);
    pub const R3: Reg = Reg(3);
    pub const R4: Reg = Reg(4);
    pub const R5: Reg = Reg(5);
    pub const R6: Reg = Reg(6);
    pub const R7: Reg = Reg(7);
    pub const R8: Reg = Reg(8);
    pub const R9: Reg = Reg(9);
    pub const R10: Reg = Reg(10);
    pub const R11: Reg = Reg(11);
    pub const R12: Reg = Reg(12);
    pub const SP: Reg = Reg(13);
    pub const LR: Reg = Reg(14);
    pub const PC: Reg = Reg(15);
}

/// Condition codes for `B<cond>`. `Al` is the unconditional `B`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cond {
    Eq,
    Ne,
    Hs,
    Lo,
    Mi,
    Pl,
    Vs,
    Vc,
    Hi,
    Ls,
    Ge,
    Lt,
    Gt,
    Le,
    Al,
}

/// Second operand of a data-processing instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operand {
    Reg(Reg),
    /// Encoded as a 16-bit immediate field, a Thumb modified immediate, or
    /// (ADD/SUB without flags) a plain 12-bit immediate.
    Imm(u32),
}

/// Three-operand data-processing operations: `rd = rn op op2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DpOp {
    Add,
    Sub,
    /// Reverse subtract: `rd = op2 - rn`.
    Rsb,
    And,
    Orr,
    Eor,
    /// Add with carry: `rd = rn + op2 + C`.
    Adc,
    /// Subtract with carry: `rd = rn - op2 - !C`.
    Sbc,
}

/// Shift by register: `rd = rn shift (rm & 0xff)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShiftOp {
    Lsl,
    Lsr,
    Asr,
}

/// Loads and stores. `Ldrsb`/`Ldrsh` sign-extend, the other loads zero-extend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemOp {
    Ldr,
    Ldrb,
    Ldrh,
    Ldrsb,
    Ldrsh,
    Str,
    Strb,
    Strh,
}

/// Memory address of a load or store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Addr {
    /// `[rn, #off]`, off in -255..=4095. `rn` may be SP but not PC.
    Imm { rn: Reg, off: i32 },
    /// `[rn, rm, LSL #shift]`, shift in 0..=3.
    Reg { rn: Reg, rm: Reg, shift: u8 },
}

/// One Thumb-2 instruction.
///
/// Registers must be r0-r12 or LR unless a variant says otherwise; SP is
/// allowed as `rn`/`rd` of `Dp` Add/Sub (`rd == SP` needs `rn == SP`), in
/// `Mov` register form without flags, and as the base of `Mem`.
/// PC is never an operand; use `Bx`/`Pop` to write it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inst {
    /// `ADD/SUB/RSB/AND/ORR/EOR{S} rd, rn, op2`.
    Dp {
        op: DpOp,
        rd: Reg,
        rn: Reg,
        op2: Operand,
        s: bool,
    },
    /// `MOV{S} rd, op2`. An immediate without flags may become MOVW.
    Mov {
        rd: Reg,
        op2: Operand,
        s: bool,
    },
    /// `MVN{S} rd, op2` (bitwise NOT).
    Mvn {
        rd: Reg,
        op2: Operand,
        s: bool,
    },
    /// `MOVW rd, #imm16` (zero-extends).
    Movw {
        rd: Reg,
        imm: u16,
    },
    /// `MOVT rd, #imm16` (writes the top half, keeps the bottom).
    Movt {
        rd: Reg,
        imm: u16,
    },
    /// `LSL/LSR/ASR{S} rd, rn, rm`.
    Shift {
        op: ShiftOp,
        rd: Reg,
        rn: Reg,
        rm: Reg,
        s: bool,
    },
    /// `MUL{S} rd, rn, rm`. `MULS` (sets N and Z) exists only in 16 bits:
    /// low registers with `rd` equal to `rn` or `rm`.
    Mul {
        rd: Reg,
        rn: Reg,
        rm: Reg,
        s: bool,
    },
    /// `UMULL rdlo, rdhi, rn, rm`: 64-bit unsigned product.
    Umull {
        rdlo: Reg,
        rdhi: Reg,
        rn: Reg,
        rm: Reg,
    },
    /// `SMULL rdlo, rdhi, rn, rm`: 64-bit signed product.
    Smull {
        rdlo: Reg,
        rdhi: Reg,
        rn: Reg,
        rm: Reg,
    },
    /// `SDIV rd, rn, rm`. Division by zero gives 0 unless CCR.DIV_0_TRP is set.
    Sdiv {
        rd: Reg,
        rn: Reg,
        rm: Reg,
    },
    /// `UDIV rd, rn, rm`.
    Udiv {
        rd: Reg,
        rn: Reg,
        rm: Reg,
    },
    /// `CMP rn, op2` (any register except PC; immediate is a modified immediate).
    Cmp {
        rn: Reg,
        op2: Operand,
    },
    /// `B<cond> label`. `offset` = target - (address of this instruction + 4);
    /// even, within ±1 MiB (conditional) or ±16 MiB (`Cond::Al`).
    B {
        cond: Cond,
        offset: i32,
    },
    /// `BL label`, same offset rule as `B`, ±16 MiB.
    Bl {
        offset: i32,
    },
    /// `BX rm` (any register except PC: `BX PC` would leave Thumb state,
    /// which faults on M-profile).
    Bx {
        rm: Reg,
    },
    /// `BLX rm` (any register except PC).
    Blx {
        rm: Reg,
    },
    /// Load or store. `rt` must be r0-r12 or LR.
    Mem {
        op: MemOp,
        rt: Reg,
        addr: Addr,
    },
    /// `LDR rt, [pc, #offset]`; `offset` = literal address - Align(this + 4, 4),
    /// within ±4095 (a forward multiple of 4 below 1024 fits 16 bits).
    LdrLit {
        rt: Reg,
        offset: i32,
    },
    /// `PUSH {regs}`, bit n = rn. No SP or PC.
    Push {
        regs: u16,
    },
    /// `POP {regs}`, bit n = rn. No SP; not both LR and PC.
    Pop {
        regs: u16,
    },
    /// `LDREX rt, [rn, #offset]`, offset a multiple of 4 up to 1020.
    Ldrex {
        rt: Reg,
        rn: Reg,
        offset: u32,
    },
    /// `STREX rd, rt, [rn, #offset]`; rd = 0 on success, 1 on failure.
    Strex {
        rd: Reg,
        rt: Reg,
        rn: Reg,
        offset: u32,
    },
    /// `DMB SY`.
    Dmb,
    /// `DSB SY`.
    Dsb,
    /// `ISB SY`.
    Isb,
    /// `CPSID i` (mask interrupts, PRIMASK = 1).
    Cpsid,
    /// `CPSIE i` (unmask interrupts, PRIMASK = 0).
    Cpsie,
    /// `MRS rd, PRIMASK`.
    MrsPrimask {
        rd: Reg,
    },
    /// `MSR PRIMASK, rn`.
    MsrPrimask {
        rn: Reg,
    },
    /// `UDF #imm` (permanently undefined, traps to UsageFault/HardFault).
    Udf(u8),
    Nop,
    Wfi,
    Bkpt(u8),
}

/// `i` as eight words for the Onuri encoder (`selfhost/thumb2`): its variant
/// number (declaration order, `Dp` = 0 … `Bkpt` = 32), then up to six fields
/// in declaration order, unused ones 0. Registers and enums are their numbers,
/// `bool` is 0 or 1, an `i32` is its two's complement bits, an [`Operand`] is
/// two fields (0 for a register, 1 for an immediate; then the value) and an
/// [`Addr`] three (0 = `Imm`, `rn`, `off`; 1 = `Reg`, `rn`, `rm`, `shift`).
pub fn to_words(i: &Inst) -> [u32; 7] {
    use Inst::*;
    let rg = |x: Reg| x.0 as u32;
    let op2 = |o: Operand| match o {
        Operand::Reg(x) => (0, rg(x)),
        Operand::Imm(v) => (1, v),
    };
    let f: (u32, [u32; 6]) = match *i {
        Dp {
            op,
            rd,
            rn,
            op2: o,
            s,
        } => {
            let (k, v) = op2(o);
            (0, [op as u32, rg(rd), rg(rn), k, v, s as u32])
        }
        Mov { rd, op2: o, s } => {
            let (k, v) = op2(o);
            (1, [rg(rd), k, v, s as u32, 0, 0])
        }
        Mvn { rd, op2: o, s } => {
            let (k, v) = op2(o);
            (2, [rg(rd), k, v, s as u32, 0, 0])
        }
        Movw { rd, imm } => (3, [rg(rd), imm as u32, 0, 0, 0, 0]),
        Movt { rd, imm } => (4, [rg(rd), imm as u32, 0, 0, 0, 0]),
        Shift { op, rd, rn, rm, s } => (5, [op as u32, rg(rd), rg(rn), rg(rm), s as u32, 0]),
        Mul { rd, rn, rm, s } => (6, [rg(rd), rg(rn), rg(rm), s as u32, 0, 0]),
        Umull { rdlo, rdhi, rn, rm } => (7, [rg(rdlo), rg(rdhi), rg(rn), rg(rm), 0, 0]),
        Smull { rdlo, rdhi, rn, rm } => (8, [rg(rdlo), rg(rdhi), rg(rn), rg(rm), 0, 0]),
        Sdiv { rd, rn, rm } => (9, [rg(rd), rg(rn), rg(rm), 0, 0, 0]),
        Udiv { rd, rn, rm } => (10, [rg(rd), rg(rn), rg(rm), 0, 0, 0]),
        Cmp { rn, op2: o } => {
            let (k, v) = op2(o);
            (11, [rg(rn), k, v, 0, 0, 0])
        }
        B { cond, offset } => (12, [cond as u32, offset as u32, 0, 0, 0, 0]),
        Bl { offset } => (13, [offset as u32, 0, 0, 0, 0, 0]),
        Bx { rm } => (14, [rg(rm), 0, 0, 0, 0, 0]),
        Blx { rm } => (15, [rg(rm), 0, 0, 0, 0, 0]),
        Mem { op, rt, addr } => {
            let a = match addr {
                Addr::Imm { rn, off } => [0, rg(rn), off as u32, 0],
                Addr::Reg { rn, rm, shift } => [1, rg(rn), rg(rm), shift as u32],
            };
            (16, [op as u32, rg(rt), a[0], a[1], a[2], a[3]])
        }
        LdrLit { rt, offset } => (17, [rg(rt), offset as u32, 0, 0, 0, 0]),
        Push { regs } => (18, [regs as u32, 0, 0, 0, 0, 0]),
        Pop { regs } => (19, [regs as u32, 0, 0, 0, 0, 0]),
        Ldrex { rt, rn, offset } => (20, [rg(rt), rg(rn), offset, 0, 0, 0]),
        Strex { rd, rt, rn, offset } => (21, [rg(rd), rg(rt), rg(rn), offset, 0, 0]),
        Dmb => (22, [0; 6]),
        Dsb => (23, [0; 6]),
        Isb => (24, [0; 6]),
        Cpsid => (25, [0; 6]),
        Cpsie => (26, [0; 6]),
        MrsPrimask { rd } => (27, [rg(rd), 0, 0, 0, 0, 0]),
        MsrPrimask { rn } => (28, [rg(rn), 0, 0, 0, 0, 0]),
        Udf(imm) => (29, [imm as u32, 0, 0, 0, 0, 0]),
        Nop => (30, [0; 6]),
        Wfi => (31, [0; 6]),
        Bkpt(imm) => (32, [imm as u32, 0, 0, 0, 0, 0]),
    };
    let mut w = [f.0; 7];
    w[1..].copy_from_slice(&f.1);
    w
}

/// Encodes `i`, panicking if it has no encoding. Use [`try_encode`] to get
/// the error instead.
pub fn encode(i: &Inst) -> Vec<u8> {
    try_encode(i).unwrap_or_else(|e| panic!("cannot encode {i:?}: {e}"))
}

/// Encodes `i` as 2 or 4 bytes, little-endian halfwords, first halfword first.
pub fn try_encode(i: &Inst) -> Result<Vec<u8>, Error> {
    use Inst::*;
    Ok(match *i {
        Dp { op, rd, rn, op2, s } => dp(op, rd, rn, op2, s)?,
        Mov { rd, op2, s } => mov(rd, op2, s)?,
        Mvn { rd, op2, s } => mvn(rd, op2, s)?,
        Movw { rd, imm } => movw(0xF240, rd, imm)?,
        Movt { rd, imm } => movw(0xF2C0, rd, imm)?,
        Shift { op, rd, rn, rm, s } => {
            gp(&[rd, rn, rm])?;
            let (n16, ty) = match op {
                ShiftOp::Lsl => (0x4080, 0),
                ShiftOp::Lsr => (0x40C0, 1),
                ShiftOp::Asr => (0x4100, 2),
            };
            if s && lo(&[rd, rm]) && rd == rn {
                h(n16 | r(rm) << 3 | r(rd))
            } else {
                w(
                    0xFA00 | ty << 5 | sb(s) | r(rn),
                    0xF000 | r(rd) << 8 | r(rm),
                )
            }
        }
        Mul { rd, rn, rm, s } => {
            gp(&[rd, rn, rm])?;
            let (rn, rm) = if rd == rn { (rm, rn) } else { (rn, rm) };
            if s {
                if !lo(&[rd, rn]) || rd != rm {
                    return Err(Error::BadReg(rd));
                }
                h(0x4340 | r(rn) << 3 | r(rd))
            } else {
                w(0xFB00 | r(rn), 0xF000 | r(rd) << 8 | r(rm))
            }
        }
        Umull { rdlo, rdhi, rn, rm } => long_mul(0xFBA0, rdlo, rdhi, rn, rm)?,
        Smull { rdlo, rdhi, rn, rm } => long_mul(0xFB80, rdlo, rdhi, rn, rm)?,
        Sdiv { rd, rn, rm } => div(0xFB90, rd, rn, rm)?,
        Udiv { rd, rn, rm } => div(0xFBB0, rd, rn, rm)?,
        Cmp { rn, op2 } => cmp(rn, op2)?,
        B { cond, offset } => {
            branch(cond, offset, false).or_else(|_| branch(cond, offset, true))?
        }
        Bl { offset } => {
            let (hw1, hw2) = b_t4(offset)?;
            w(hw1, 0xD000 | hw2)
        }
        Bx { rm } | Blx { rm } if rm == Reg::PC => return Err(Error::BadReg(rm)),
        Bx { rm } => h(0x4700 | r(any(rm)?) << 3),
        Blx { rm } => {
            if rm == Reg::PC {
                return Err(Error::BadReg(rm));
            }
            h(0x4780 | r(any(rm)?) << 3)
        }
        Mem { op, rt, addr } => mem(op, rt, addr)?,
        LdrLit { rt, offset } => {
            ldr_lit(rt, offset, false).or_else(|_| ldr_lit(rt, offset, true))?
        }
        Push { regs } => {
            if regs == 0 || regs & 0xA000 != 0 {
                return Err(Error::BadRegList(regs));
            }
            if regs & !0x40FF == 0 {
                h(0xB400 | (regs & 0x4000) >> 6 | (regs & 0xFF))
            } else if regs.count_ones() == 1 {
                // STR rt, [sp, #-4]!
                w(0xF84D, (regs.trailing_zeros() as u16) << 12 | 0x0D04)
            } else {
                w(0xE92D, regs)
            }
        }
        Pop { regs } => {
            if regs == 0 || regs & 0x2000 != 0 || regs & 0xC000 == 0xC000 {
                return Err(Error::BadRegList(regs));
            }
            if regs & !0x80FF == 0 {
                h(0xBC00 | (regs & 0x8000) >> 7 | (regs & 0xFF))
            } else if regs.count_ones() == 1 {
                // LDR rt, [sp], #4
                w(0xF85D, (regs.trailing_zeros() as u16) << 12 | 0x0B04)
            } else {
                w(0xE8BD, regs)
            }
        }
        Ldrex { rt, rn, offset } => {
            gp(&[rt])?;
            base(rn)?;
            w(0xE850 | r(rn), r(rt) << 12 | 0x0F00 | excl_off(offset)?)
        }
        Strex { rd, rt, rn, offset } => {
            gp(&[rd, rt])?;
            base(rn)?;
            if rd == rt || rd == rn {
                return Err(Error::BadReg(rd));
            }
            w(0xE840 | r(rn), r(rt) << 12 | r(rd) << 8 | excl_off(offset)?)
        }
        Dmb => w(0xF3BF, 0x8F5F),
        Dsb => w(0xF3BF, 0x8F4F),
        Isb => w(0xF3BF, 0x8F6F),
        Cpsid => h(0xB672),
        Cpsie => h(0xB662),
        MrsPrimask { rd } => w(0xF3EF, 0x8010 | r(gp(&[rd])?) << 8),
        MsrPrimask { rn } => w(0xF380 | r(gp(&[rn])?), 0x8810),
        Udf(imm) => h(0xDE00 | imm as u16),
        Nop => h(0xBF00),
        Wfi => h(0xBF30),
        Bkpt(imm) => h(0xBE00 | imm as u16),
    })
}

/// Branch with an explicit width (`wide` = 32-bit). Used by the assembler,
/// which fixes instruction sizes before it knows the final offsets.
pub(crate) fn branch(cond: Cond, off: i32, wide: bool) -> Result<Vec<u8>, Error> {
    let c = cond as u16;
    let bad = Err(Error::BadOffset(off));
    if off & 1 != 0 {
        return bad;
    }
    match (cond, wide) {
        (Cond::Al, false) if (-2048..=2046).contains(&off) => {
            Ok(h(0xE000 | (off >> 1) as u16 & 0x7FF))
        }
        (_, false) if (-256..=254).contains(&off) => {
            Ok(h(0xD000 | c << 8 | (off >> 1) as u16 & 0xFF))
        }
        (Cond::Al, true) => {
            let (hw1, hw2) = b_t4(off)?;
            Ok(w(hw1, 0x9000 | hw2))
        }
        (_, true) if (-0x10_0000..0x10_0000).contains(&off) => {
            let u = off as u32;
            let (s, j2, j1) = (u >> 20 & 1, u >> 19 & 1, u >> 18 & 1);
            let hw1 = 0xF000 | s << 10 | (c as u32) << 6 | (u >> 12 & 0x3F);
            let hw2 = 0x8000 | j1 << 13 | j2 << 11 | (u >> 1 & 0x7FF);
            Ok(w(hw1 as u16, hw2 as u16))
        }
        _ => bad,
    }
}

/// Fields of the B.W/BL T4 encoding (±16 MiB), without the hw2 opcode bits.
fn b_t4(off: i32) -> Result<(u16, u16), Error> {
    if off & 1 != 0 || !(-0x100_0000..0x100_0000).contains(&off) {
        return Err(Error::BadOffset(off));
    }
    let u = off as u32;
    let s = u >> 24 & 1;
    let j1 = (!(u >> 23) & 1) ^ s;
    let j2 = (!(u >> 22) & 1) ^ s;
    let hw1 = 0xF000 | s << 10 | (u >> 12 & 0x3FF);
    let hw2 = j1 << 13 | j2 << 11 | (u >> 1 & 0x7FF);
    Ok((hw1 as u16, hw2 as u16))
}

/// LDR (literal) with an explicit width.
pub(crate) fn ldr_lit(rt: Reg, off: i32, wide: bool) -> Result<Vec<u8>, Error> {
    gp(&[rt])?;
    if !wide && lo(&[rt]) && off & 3 == 0 && (0..1024).contains(&off) {
        Ok(h(0x4800 | r(rt) << 8 | (off >> 2) as u16))
    } else if wide && (-4095..=4095).contains(&off) {
        let hw1 = if off >= 0 { 0xF8DF } else { 0xF85F };
        Ok(w(hw1, r(rt) << 12 | off.unsigned_abs() as u16))
    } else {
        Err(Error::BadOffset(off))
    }
}

fn dp(op: DpOp, rd: Reg, rn: Reg, op2: Operand, s: bool) -> Result<Vec<u8>, Error> {
    use DpOp::*;
    use Operand::{Imm, Reg as R};
    let addsub = matches!(op, Add | Sub);
    if addsub && rn == Reg::SP {
        any(rd).and_then(|_| {
            if rd == Reg::PC {
                Err(Error::BadReg(rd))
            } else {
                Ok(())
            }
        })?;
    } else {
        gp(&[rd, rn])?;
    }
    let (mut rn, mut op2) = (rn, op2);
    if let R(rm) = op2 {
        gp(&[rm])?;
        // Commutative: put rd first so a two-operand 16-bit form can apply.
        if matches!(op, Add | And | Orr | Eor) && rm == rd && rn != Reg::SP {
            (rn, op2) = (rm, R(rn));
        }
    }
    let sub = op == Sub;
    let narrow = match (op, op2) {
        (Add | Sub, R(rm)) if s && lo(&[rd, rn, rm]) => {
            Some(0x1800 | (sub as u16) << 9 | r(rm) << 6 | r(rn) << 3 | r(rd))
        }
        (Add, R(rm)) if !s && rd == rn => Some(0x4400 | (r(rd) & 8) << 4 | r(rm) << 3 | r(rd) & 7),
        (Add | Sub, Imm(i)) if s && lo(&[rd, rn]) && i < 8 => {
            Some(0x1C00 | (sub as u16) << 9 | (i as u16) << 6 | r(rn) << 3 | r(rd))
        }
        (Add | Sub, Imm(i)) if s && lo(&[rd]) && rd == rn && i < 256 => {
            Some(0x3000 | (sub as u16) << 11 | r(rd) << 8 | i as u16)
        }
        (Add | Sub, Imm(i)) if !s && rd == Reg::SP && rn == Reg::SP && i & 3 == 0 && i < 512 => {
            Some(0xB000 | (sub as u16) << 7 | (i >> 2) as u16)
        }
        (Add, Imm(i)) if !s && lo(&[rd]) && rn == Reg::SP && i & 3 == 0 && i < 1024 => {
            Some(0xA800 | r(rd) << 8 | (i >> 2) as u16)
        }
        (Rsb, Imm(0)) if s && lo(&[rd, rn]) => Some(0x4240 | r(rn) << 3 | r(rd)),
        (Adc | Sbc, R(rm)) if s && lo(&[rd, rm]) && rd == rn => {
            Some(if op == Adc { 0x4140 } else { 0x4180 } | r(rm) << 3 | r(rd))
        }
        (And | Orr | Eor, R(rm)) if s && lo(&[rd, rm]) && rd == rn => {
            let base = [0x4000, 0x4300, 0x4040][op as usize - And as usize];
            Some(base | r(rm) << 3 | r(rd))
        }
        _ => None,
    };
    if let Some(x) = narrow {
        return Ok(h(x));
    }
    let opc: u16 = match op {
        And => 0,
        Orr => 2,
        Eor => 4,
        Add => 8,
        Adc => 10,
        Sbc => 11,
        Sub => 13,
        Rsb => 14,
    };
    match op2 {
        R(rm) => Ok(w(0xEA00 | opc << 5 | sb(s) | r(rn), r(rd) << 8 | r(rm))),
        Imm(i) => {
            if let Some(m) = mod_imm(i) {
                Ok(imm12(0xF000 | opc << 5 | sb(s) | r(rn), r(rd) << 8, m))
            } else if !s && addsub && i < 4096 {
                // ADDW / SUBW
                Ok(imm12(
                    0xF200 | (sub as u16) << 7 | (sub as u16) << 5 | r(rn),
                    r(rd) << 8,
                    i as u16,
                ))
            } else {
                Err(Error::BadImm(i))
            }
        }
    }
}

fn mov(rd: Reg, op2: Operand, s: bool) -> Result<Vec<u8>, Error> {
    match op2 {
        Operand::Reg(rm) if !s => {
            for x in [rd, rm] {
                if any(x)? == Reg::PC {
                    return Err(Error::BadReg(x));
                }
            }
            Ok(h(0x4600 | (r(rd) & 8) << 4 | r(rm) << 3 | r(rd) & 7))
        }
        Operand::Reg(rm) => {
            gp(&[rd, rm])?;
            if lo(&[rd, rm]) {
                Ok(h(r(rm) << 3 | r(rd)))
            } else {
                Ok(w(0xEA5F, r(rd) << 8 | r(rm)))
            }
        }
        Operand::Imm(i) => {
            gp(&[rd])?;
            if s && lo(&[rd]) && i < 256 {
                Ok(h(0x2000 | r(rd) << 8 | i as u16))
            } else if let Some(m) = mod_imm(i) {
                Ok(imm12(0xF04F | sb(s), r(rd) << 8, m))
            } else if !s && i <= 0xFFFF {
                movw(0xF240, rd, i as u16)
            } else {
                Err(Error::BadImm(i))
            }
        }
    }
}

fn mvn(rd: Reg, op2: Operand, s: bool) -> Result<Vec<u8>, Error> {
    gp(&[rd])?;
    match op2 {
        Operand::Reg(rm) => {
            gp(&[rm])?;
            if s && lo(&[rd, rm]) {
                Ok(h(0x43C0 | r(rm) << 3 | r(rd)))
            } else {
                Ok(w(0xEA6F | sb(s), r(rd) << 8 | r(rm)))
            }
        }
        Operand::Imm(i) => mod_imm(i)
            .map(|m| imm12(0xF06F | sb(s), r(rd) << 8, m))
            .ok_or(Error::BadImm(i)),
    }
}

fn movw(base: u16, rd: Reg, imm: u16) -> Result<Vec<u8>, Error> {
    gp(&[rd])?;
    Ok(imm12(base | imm >> 12, r(rd) << 8, imm & 0xFFF))
}

fn div(base: u16, rd: Reg, rn: Reg, rm: Reg) -> Result<Vec<u8>, Error> {
    gp(&[rd, rn, rm])?;
    Ok(w(base | r(rn), 0xF0F0 | r(rd) << 8 | r(rm)))
}

fn long_mul(base: u16, lo_: Reg, hi: Reg, rn: Reg, rm: Reg) -> Result<Vec<u8>, Error> {
    gp(&[lo_, hi, rn, rm])?;
    if lo_ == hi {
        return Err(Error::BadReg(hi));
    }
    Ok(w(base | r(rn), r(lo_) << 12 | r(hi) << 8 | r(rm)))
}

fn cmp(rn: Reg, op2: Operand) -> Result<Vec<u8>, Error> {
    match op2 {
        Operand::Reg(rm) => {
            for x in [rn, rm] {
                if any(x)? == Reg::PC {
                    return Err(Error::BadReg(x));
                }
            }
            if lo(&[rn, rm]) {
                Ok(h(0x4280 | r(rm) << 3 | r(rn)))
            } else {
                Ok(h(0x4500 | (r(rn) & 8) << 4 | r(rm) << 3 | r(rn) & 7))
            }
        }
        Operand::Imm(i) => {
            if any(rn)? == Reg::PC {
                return Err(Error::BadReg(rn));
            }
            if lo(&[rn]) && i < 256 {
                Ok(h(0x2800 | r(rn) << 8 | i as u16))
            } else {
                let m = mod_imm(i).ok_or(Error::BadImm(i))?;
                Ok(imm12(0xF1B0 | r(rn), 0x0F00, m))
            }
        }
    }
}

fn mem(op: MemOp, rt: Reg, addr: Addr) -> Result<Vec<u8>, Error> {
    use MemOp::*;
    gp(&[rt])?;
    // (16-bit immediate form, log2 access size, 16-bit register form, 32-bit form)
    let (n16, sz, reg16, t32): (Option<u16>, u32, u16, u16) = match op {
        Str => (Some(0x6000), 2, 0x5000, 0xF840),
        Ldr => (Some(0x6800), 2, 0x5800, 0xF850),
        Strb => (Some(0x7000), 0, 0x5400, 0xF800),
        Ldrb => (Some(0x7800), 0, 0x5C00, 0xF810),
        Strh => (Some(0x8000), 1, 0x5200, 0xF820),
        Ldrh => (Some(0x8800), 1, 0x5A00, 0xF830),
        Ldrsb => (None, 0, 0x5600, 0xF910),
        Ldrsh => (None, 1, 0x5E00, 0xF930),
    };
    match addr {
        Addr::Imm { rn, off } => {
            base(rn)?;
            let scaled = off >> sz;
            if let Some(n16) = n16
                && lo(&[rt, rn])
                && off >= 0
                && scaled << sz == off
                && scaled < 32
            {
                Ok(h(n16 | (scaled as u16) << 6 | r(rn) << 3 | r(rt)))
            } else if rn == Reg::SP
                && lo(&[rt])
                && matches!(op, Ldr | Str)
                && off & 3 == 0
                && (0..1024).contains(&off)
            {
                Ok(h(0x9000
                    | ((op == Ldr) as u16) << 11
                    | r(rt) << 8
                    | (off >> 2) as u16))
            } else if (0..4096).contains(&off) {
                Ok(w(t32 | 0x80 | r(rn), r(rt) << 12 | off as u16))
            } else if (-255..0).contains(&off) {
                Ok(w(t32 | r(rn), r(rt) << 12 | 0x0C00 | (-off) as u16))
            } else {
                Err(Error::BadOffset(off))
            }
        }
        Addr::Reg { rn, rm, shift } => {
            base(rn)?;
            gp(&[rm])?;
            if shift > 3 {
                return Err(Error::BadImm(shift as u32));
            }
            if shift == 0 && lo(&[rt, rn, rm]) {
                Ok(h(reg16 | r(rm) << 6 | r(rn) << 3 | r(rt)))
            } else {
                Ok(w(t32 | r(rn), r(rt) << 12 | (shift as u16) << 4 | r(rm)))
            }
        }
    }
}

fn excl_off(off: u32) -> Result<u16, Error> {
    if off & 3 == 0 && off < 1024 {
        Ok((off >> 2) as u16)
    } else {
        Err(Error::BadImm(off))
    }
}

/// ThumbExpandImm inverse: the 12-bit `i:imm3:imm8` field for `v`, if any.
fn mod_imm(v: u32) -> Option<u16> {
    let b = v & 0xFF;
    if v < 256 {
        return Some(v as u16);
    }
    if v == b * 0x0001_0001 {
        return Some(0x100 | b as u16);
    }
    let b1 = v >> 8 & 0xFF;
    if v == b1 * 0x0100_0100 {
        return Some(0x200 | b1 as u16);
    }
    if v == b * 0x0101_0101 {
        return Some(0x300 | b as u16);
    }
    (8..32).find_map(|rot| {
        let x = v.rotate_left(rot);
        (0x80..0x100)
            .contains(&x)
            .then_some((rot << 7) as u16 | (x & 0x7F) as u16)
    })
}

/// Spreads a 12-bit `i:imm3:imm8` field over a 32-bit encoding.
fn imm12(hw1: u16, hw2: u16, f: u16) -> Vec<u8> {
    w(hw1 | (f >> 11) << 10, hw2 | (f >> 8 & 7) << 12 | f & 0xFF)
}

fn h(x: u16) -> Vec<u8> {
    x.to_le_bytes().to_vec()
}

fn w(a: u16, b: u16) -> Vec<u8> {
    [a.to_le_bytes(), b.to_le_bytes()].concat()
}

fn r(x: Reg) -> u16 {
    x.0 as u16
}

fn sb(s: bool) -> u16 {
    (s as u16) << 4
}

fn lo(rs: &[Reg]) -> bool {
    rs.iter().all(|x| x.0 < 8)
}

/// Any of r0..r15.
fn any(x: Reg) -> Result<Reg, Error> {
    if x.0 < 16 {
        Ok(x)
    } else {
        Err(Error::BadReg(x))
    }
}

/// A general register: r0-r12 or LR (not SP, not PC). Returns the last one.
fn gp(rs: &[Reg]) -> Result<Reg, Error> {
    for &x in rs {
        if any(x)? == Reg::SP || x == Reg::PC {
            return Err(Error::BadReg(x));
        }
    }
    Ok(rs[rs.len() - 1])
}

/// A load/store base: anything but PC.
fn base(x: Reg) -> Result<(), Error> {
    if any(x)? == Reg::PC {
        Err(Error::BadReg(x))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Addr::Imm as AI;
    use Operand::{Imm, Reg as R};

    const R0: Reg = Reg::R0;
    const R1: Reg = Reg::R1;
    const R2: Reg = Reg::R2;
    const R3: Reg = Reg::R3;
    const R7: Reg = Reg::R7;
    const R8: Reg = Reg::R8;
    const R9: Reg = Reg::R9;
    const SP: Reg = Reg::SP;
    const LR: Reg = Reg::LR;
    const PC: Reg = Reg::PC;

    fn dp(op: DpOp, rd: Reg, rn: Reg, op2: Operand, s: bool) -> Inst {
        Inst::Dp { op, rd, rn, op2, s }
    }
    fn m(op: MemOp, rt: Reg, addr: Addr) -> Inst {
        Inst::Mem { op, rt, addr }
    }
    fn ai(rn: Reg, off: i32) -> Addr {
        AI { rn, off }
    }
    fn ar(rn: Reg, rm: Reg, shift: u8) -> Addr {
        Addr::Reg { rn, rm, shift }
    }

    /// (instruction, expected halfwords as the ARM ARM writes them, assembly).
    /// The bytes were checked against the LLVM assembler (thumbv7m) and the
    /// A7 encoding diagrams; the comments hand-decode the less obvious ones.
    #[rustfmt::skip]
    fn table() -> Vec<(Inst, &'static str, &'static str)> {
        use DpOp::*;
        use MemOp::*;
        use ShiftOp::*;
        vec![
            (dp(Add, R0, R1, R(R2), true), "1888", "adds r0, r1, r2"),
            (dp(Add, R0, R1, R(R2), false), "eb01 0002", "add.w r0, r1, r2"),
            (dp(Add, R0, R0, R(R8), false), "4440", "add r0, r8"),
            (dp(Add, R0, R8, R(R0), false), "4440", "add r0, r8"),
            (dp(Add, R8, R1, R(R2), true), "eb11 0802", "adds.w r8, r1, r2"),
            (dp(Add, R0, R1, Imm(7), true), "1dc8", "adds r0, r1, #7"),
            (dp(Add, R0, R0, Imm(200), true), "30c8", "adds r0, #200"),
            (dp(Add, R0, R1, Imm(200), true), "f111 00c8", "adds.w r0, r1, #200"),
            (dp(Add, R0, R1, Imm(1), false), "f101 0001", "add.w r0, r1, #1"),
            (dp(Add, R0, R1, Imm(0xFFF), false), "f601 70ff", "addw r0, r1, #0xfff"),
            (dp(Add, R0, R1, Imm(0x00AB_00AB), false), "f101 10ab", "add.w r0, r1, #0x00ab00ab"),
            (dp(Add, R0, R1, Imm(0xAB00_AB00), false), "f101 20ab", "add.w r0, r1, #0xab00ab00"),
            (dp(Add, R0, R1, Imm(0xABAB_ABAB), false), "f101 30ab", "add.w r0, r1, #0xabababab"),
            (dp(Add, R0, R1, Imm(0x0003_FC00), false), "f501 307f", "add.w r0, r1, #0x3fc00"),
            (dp(Add, R0, R1, Imm(0x8000_0000), false), "f101 4000", "add.w r0, r1, #0x80000000"),
            (dp(Add, SP, SP, Imm(16), false), "b004", "add sp, #16"),
            (dp(Sub, SP, SP, Imm(508), false), "b0ff", "sub sp, #508"),
            (dp(Sub, SP, SP, Imm(1024), false), "f5ad 6d80", "sub.w sp, sp, #1024"),
            (dp(Add, R3, SP, Imm(8), false), "ab02", "add r3, sp, #8"),
            (dp(Add, R0, SP, R(R1), false), "eb0d 0001", "add.w r0, sp, r1"),
            (dp(Sub, R0, R1, R(R2), true), "1a88", "subs r0, r1, r2"),
            (dp(Sub, R0, R1, R(R2), false), "eba1 0002", "sub.w r0, r1, r2"),
            (dp(Sub, R0, R1, Imm(3), true), "1ec8", "subs r0, r1, #3"),
            (dp(Sub, R2, R2, Imm(255), true), "3aff", "subs r2, #255"),
            (dp(Sub, R0, R1, Imm(4095), false), "f6a1 70ff", "subw r0, r1, #4095"),
            (dp(Sub, R9, R9, Imm(0x100), true), "f5b9 7980", "subs.w r9, r9, #0x100"),
            (dp(Rsb, R0, R1, Imm(0), true), "4248", "rsbs r0, r1, #0"),
            (dp(Rsb, R0, R1, Imm(0), false), "f1c1 0000", "rsb.w r0, r1, #0"),
            (dp(Rsb, R0, R1, R(R2), true), "ebd1 0002", "rsbs.w r0, r1, r2"),
            (dp(And, R0, R0, R(R1), true), "4008", "ands r0, r1"),
            (dp(And, R0, R1, R(R0), true), "4008", "ands r0, r1"),
            (dp(And, R0, R1, R(R2), false), "ea01 0002", "and.w r0, r1, r2"),
            (dp(And, R0, R1, Imm(0xFF), false), "f001 00ff", "and r0, r1, #0xff"),
            (dp(Orr, R3, R3, R(R2), true), "4313", "orrs r3, r2"),
            (dp(Orr, R0, R1, Imm(0x100), true), "f451 7080", "orrs.w r0, r1, #0x100"),
            (dp(Eor, R1, R1, R(R7), true), "4079", "eors r1, r7"),
            (dp(Eor, R0, R8, R(R9), false), "ea88 0009", "eor.w r0, r8, r9"),
            (dp(Adc, R1, R1, R(R3), true), "4159", "adcs r1, r3"),
            (dp(Adc, R1, R2, R(R3), false), "eb42 0103", "adc.w r1, r2, r3"),
            (dp(Sbc, R1, R1, R(R3), true), "4199", "sbcs r1, r3"),
            (dp(Sbc, R8, R1, R(R3), true), "eb71 0803", "sbcs.w r8, r1, r3"),
            (dp(Adc, R1, R1, Imm(0), false), "f141 0100", "adc r1, r1, #0"),
            (Inst::Umull { rdlo: R0, rdhi: R1, rn: R2, rm: R3 }, "fba2 0103", "umull r0, r1, r2, r3"),
            (Inst::Smull { rdlo: R0, rdhi: R2, rn: R0, rm: R1 }, "fb80 0201", "smull r0, r2, r0, r1"),
            (Inst::Mov { rd: R0, op2: Imm(42), s: true }, "202a", "movs r0, #42"),
            (Inst::Mov { rd: R0, op2: Imm(42), s: false }, "f04f 002a", "mov.w r0, #42"),
            (Inst::Mov { rd: R8, op2: Imm(0xFF00_0000), s: true }, "f05f 487f", "movs.w r8, #0xff000000"),
            (Inst::Mov { rd: R0, op2: Imm(0x1234), s: false }, "f241 2034", "movw r0, #0x1234"),
            (Inst::Mov { rd: R0, op2: R(R1), s: false }, "4608", "mov r0, r1"),
            (Inst::Mov { rd: SP, op2: R(R7), s: false }, "46bd", "mov sp, r7"),
            (Inst::Mov { rd: R0, op2: R(R1), s: true }, "0008", "movs r0, r1"),
            (Inst::Mov { rd: R8, op2: R(R1), s: true }, "ea5f 0801", "movs.w r8, r1"),
            (Inst::Movw { rd: R3, imm: 0x1234 }, "f241 2334", "movw r3, #0x1234"),
            (Inst::Movw { rd: R9, imm: 0xFFFF }, "f64f 79ff", "movw r9, #0xffff"),
            (Inst::Movt { rd: R0, imm: 0x2000 }, "f2c2 0000", "movt r0, #0x2000"),
            (Inst::Mvn { rd: R0, op2: R(R1), s: true }, "43c8", "mvns r0, r1"),
            (Inst::Mvn { rd: R0, op2: R(R1), s: false }, "ea6f 0001", "mvn.w r0, r1"),
            (Inst::Mvn { rd: R0, op2: Imm(0), s: false }, "f06f 0000", "mvn r0, #0"),
            (Inst::Shift { op: Lsl, rd: R0, rn: R0, rm: R1, s: true }, "4088", "lsls r0, r1"),
            (Inst::Shift { op: Lsr, rd: R2, rn: R2, rm: R3, s: true }, "40da", "lsrs r2, r3"),
            (Inst::Shift { op: Asr, rd: R0, rn: R0, rm: R1, s: true }, "4108", "asrs r0, r1"),
            (Inst::Shift { op: Lsl, rd: R0, rn: R1, rm: R2, s: false }, "fa01 f002", "lsl.w r0, r1, r2"),
            (Inst::Shift { op: Lsr, rd: R0, rn: R1, rm: R2, s: true }, "fa31 f002", "lsrs.w r0, r1, r2"),
            (Inst::Shift { op: Asr, rd: R8, rn: R9, rm: R0, s: false }, "fa49 f800", "asr.w r8, r9, r0"),
            (Inst::Mul { rd: R0, rn: R1, rm: R0, s: true }, "4348", "muls r0, r1, r0"),
            (Inst::Mul { rd: R0, rn: R0, rm: R1, s: true }, "4348", "muls r0, r1, r0"),
            (Inst::Mul { rd: R0, rn: R1, rm: R2, s: false }, "fb01 f002", "mul r0, r1, r2"),
            (Inst::Sdiv { rd: R0, rn: R1, rm: R2 }, "fb91 f0f2", "sdiv r0, r1, r2"),
            (Inst::Udiv { rd: R8, rn: R9, rm: R3 }, "fbb9 f8f3", "udiv r8, r9, r3"),
            (Inst::Cmp { rn: R0, op2: Imm(10) }, "280a", "cmp r0, #10"),
            (Inst::Cmp { rn: R8, op2: Imm(10) }, "f1b8 0f0a", "cmp.w r8, #10"),
            (Inst::Cmp { rn: R0, op2: Imm(0x1000) }, "f5b0 5f80", "cmp.w r0, #0x1000"),
            (Inst::Cmp { rn: R0, op2: R(R1) }, "4288", "cmp r0, r1"),
            (Inst::Cmp { rn: R8, op2: R(R1) }, "4588", "cmp r8, r1"),
            (Inst::Cmp { rn: R1, op2: R(R8) }, "4541", "cmp r1, r8"),
            (Inst::Bx { rm: LR }, "4770", "bx lr"),
            (Inst::Cmp { rn: SP, op2: Imm(16) }, "f1bd 0f10", "cmp.w sp, #16"),
            (Inst::Blx { rm: R3 }, "4798", "blx r3"),
            (m(Ldr, R0, ai(R1, 4)), "6848", "ldr r0, [r1, #4]"),
            (m(Ldr, R0, ai(R1, 124)), "6fc8", "ldr r0, [r1, #124]"),
            (m(Ldr, R0, ai(R1, 128)), "f8d1 0080", "ldr.w r0, [r1, #128]"),
            (m(Ldr, R0, ai(R1, 2)), "f8d1 0002", "ldr.w r0, [r1, #2]"),
            (m(Ldr, R0, ai(R1, -4)), "f851 0c04", "ldr r0, [r1, #-4]"),
            (m(Ldr, R0, ai(R1, -255)), "f851 0cff", "ldr r0, [r1, #-255]"),
            (m(Ldr, R0, ai(R1, 4095)), "f8d1 0fff", "ldr.w r0, [r1, #4095]"),
            (m(Ldr, R8, ai(R1, 0)), "f8d1 8000", "ldr.w r8, [r1]"),
            (m(Ldr, R2, ai(SP, 1020)), "9aff", "ldr r2, [sp, #1020]"),
            (m(Str, R2, ai(SP, 8)), "9202", "str r2, [sp, #8]"),
            (m(Str, R0, ai(R1, 0)), "6008", "str r0, [r1]"),
            (m(Str, R0, ai(R9, 0x40)), "f8c9 0040", "str.w r0, [r9, #0x40]"),
            (m(Ldrb, R0, ai(R1, 31)), "7fc8", "ldrb r0, [r1, #31]"),
            (m(Strb, R0, ai(R1, 32)), "f881 0020", "strb.w r0, [r1, #32]"),
            (m(Ldrh, R0, ai(R1, 62)), "8fc8", "ldrh r0, [r1, #62]"),
            (m(Strh, R0, ai(R1, 3)), "f8a1 0003", "strh.w r0, [r1, #3]"),
            (m(Ldrsb, R0, ai(R1, 0)), "f991 0000", "ldrsb.w r0, [r1]"),
            (m(Ldrsh, R0, ai(R1, -2)), "f931 0c02", "ldrsh r0, [r1, #-2]"),
            (m(Ldr, R0, ar(R1, R2, 0)), "5888", "ldr r0, [r1, r2]"),
            (m(Ldr, R0, ar(R1, R2, 2)), "f851 0022", "ldr.w r0, [r1, r2, lsl #2]"),
            (m(Str, R0, ar(R1, R2, 0)), "5088", "str r0, [r1, r2]"),
            (m(Strh, R0, ar(R1, R2, 0)), "5288", "strh r0, [r1, r2]"),
            (m(Strb, R0, ar(R1, R2, 0)), "5488", "strb r0, [r1, r2]"),
            (m(Ldrsb, R0, ar(R1, R2, 0)), "5688", "ldrsb r0, [r1, r2]"),
            (m(Ldrh, R0, ar(R1, R2, 0)), "5a88", "ldrh r0, [r1, r2]"),
            (m(Ldrb, R0, ar(R1, R2, 0)), "5c88", "ldrb r0, [r1, r2]"),
            (m(Ldrsh, R0, ar(R1, R2, 0)), "5e88", "ldrsh r0, [r1, r2]"),
            (m(Ldrb, R8, ar(R1, R2, 0)), "f811 8002", "ldrb.w r8, [r1, r2]"),
            (m(Ldrsh, R0, ar(SP, R9, 1)), "f93d 0019", "ldrsh.w r0, [sp, r9, lsl #1]"),
            (Inst::Push { regs: 0x40F0 }, "b5f0", "push {r4-r7, lr}"),
            (Inst::Push { regs: 0x4FF0 }, "e92d 4ff0", "push.w {r4-r11, lr}"),
            (Inst::Push { regs: 0x0100 }, "f84d 8d04", "push.w {r8}"),
            (Inst::Pop { regs: 0x80F0 }, "bdf0", "pop {r4-r7, pc}"),
            (Inst::Pop { regs: 0x8FF0 }, "e8bd 8ff0", "pop.w {r4-r11, pc}"),
            (Inst::Pop { regs: 0x4000 }, "f85d eb04", "pop.w {lr}"),
            (Inst::Ldrex { rt: R0, rn: R1, offset: 0 }, "e851 0f00", "ldrex r0, [r1]"),
            (Inst::Ldrex { rt: R0, rn: R1, offset: 1020 }, "e851 0fff", "ldrex r0, [r1, #1020]"),
            (Inst::Strex { rd: R2, rt: R0, rn: R1, offset: 4 }, "e841 0201", "strex r2, r0, [r1, #4]"),
            (Inst::Dmb, "f3bf 8f5f", "dmb sy"),
            (Inst::Dsb, "f3bf 8f4f", "dsb sy"),
            (Inst::Isb, "f3bf 8f6f", "isb sy"),
            (Inst::Cpsid, "b672", "cpsid i"),
            (Inst::Cpsie, "b662", "cpsie i"),
            (Inst::MrsPrimask { rd: R0 }, "f3ef 8010", "mrs r0, primask"),
            (Inst::MsrPrimask { rn: R3 }, "f383 8810", "msr primask, r3"),
            (Inst::Udf(0), "de00", "udf #0"),
            (Inst::Udf(0xFE), "defe", "udf #254"),
            (Inst::Nop, "bf00", "nop"),
            (Inst::Wfi, "bf30", "wfi"),
            (Inst::Bkpt(0xAB), "beab", "bkpt #0xab"),
        ]
    }

    fn hex(b: &[u8]) -> String {
        let hw: Vec<String> = b
            .chunks(2)
            .map(|c| format!("{:04x}", u16::from_le_bytes([c[0], c[1]])))
            .collect();
        hw.join(" ")
    }

    #[test]
    fn known_encodings() {
        for (i, want, asm) in table() {
            assert_eq!(hex(&encode(&i)), want, "{asm}: {i:?}");
        }
    }

    /// A few encodings decoded field by field against the A7 diagrams.
    #[test]
    fn hand_decoded() {
        // ADDS Rd,Rn,Rm T1: 0001100 Rm Rn Rd = 0001100 010 001 000 = 0x1888.
        #[allow(clippy::unusual_byte_groupings)]
        let x = 0b0001100_010_001_000u16;
        assert_eq!(
            encode(&Inst::Dp {
                op: DpOp::Add,
                rd: R0,
                rn: R1,
                op2: R(R2),
                s: true
            }),
            x.to_le_bytes()
        );
        // MOVW T3: 11110 i 10 0 1 0 0 imm4 | 0 imm3 Rd imm8; 0x1234 -> imm4=1 i=0 imm3=2 imm8=0x34.
        assert_eq!(
            hex(&encode(&Inst::Movw {
                rd: R3,
                imm: 0x1234
            })),
            "f241 2334"
        );
        // ADD.W imm T3, 0x80000000 = ROR(0x80, 8): imm12 = 8 << 7 | (0x80 & 0x7f) = 0x400,
        // so i=0 imm3=4 imm8=0.
        assert_eq!(
            hex(&encode(&Inst::Dp {
                op: DpOp::Add,
                rd: R0,
                rn: R1,
                op2: Imm(0x8000_0000),
                s: false
            })),
            "f101 4000"
        );
        // SDIV T1: 111110111001 Rn | 1111 Rd 1111 Rm.
        assert_eq!(
            hex(&encode(&Inst::Sdiv {
                rd: R0,
                rn: R1,
                rm: R2
            })),
            "fb91 f0f2"
        );
        // B T2 to itself: offset -4 -> imm11 = -2 = 0x7fe -> 11100 11111111110.
        assert_eq!(
            hex(&encode(&Inst::B {
                cond: Cond::Al,
                offset: -4
            })),
            "e7fe"
        );
        // BL T1, offset -4: S=1 imm10=0x3ff, J1=J2=1 (I1=I2=1), imm11=0x7fe.
        assert_eq!(hex(&encode(&Inst::Bl { offset: -4 })), "f7ff fffe");
    }

    #[test]
    fn branches() {
        use Cond::*;
        // (cond, offset, wide, expected) checked against the LLVM assembler.
        let cases = [
            (Eq, -4, false, "d0fe"),
            (Al, -4, false, "e7fe"),
            (Al, -4, true, "f7ff bffe"),
            (Eq, -4, true, "f43f affe"),
            (Ne, 0xffffe, true, "f07f afff"),
            (Al, 0x123456, true, "f123 ba2b"),
            (Gt, 252, false, "dc7e"),
            (Lt, -0x100000, true, "f6c0 8000"),
            (Al, -0x800, false, "e400"),
        ];
        for (c, off, wide, want) in cases {
            assert_eq!(hex(&branch(c, off, wide).unwrap()), want, "{c:?} {off}");
        }
        assert_eq!(hex(&encode(&Inst::Bl { offset: 0xfffffe })), "f3ff d7ff");
        assert_eq!(hex(&encode(&Inst::Bl { offset: -0x1000000 })), "f400 d000");
        // `Inst::B` picks the narrowest form that fits.
        assert_eq!(
            encode(&Inst::B {
                cond: Eq,
                offset: 254
            })
            .len(),
            2
        );
        assert_eq!(
            encode(&Inst::B {
                cond: Eq,
                offset: 256
            })
            .len(),
            4
        );
        assert_eq!(
            encode(&Inst::B {
                cond: Al,
                offset: 2046
            })
            .len(),
            2
        );
        assert_eq!(
            encode(&Inst::B {
                cond: Al,
                offset: 2048
            })
            .len(),
            4
        );
        // Out of range or odd offsets.
        let bad = [
            (Eq, 256, false),
            (Eq, -258, false),
            (Al, 2048, false),
            (Eq, 0x100000, true),
            (Eq, -0x100002, true),
            (Al, 0x1000000, true),
            (Al, 3, false),
            (Eq, 3, true),
        ];
        for (c, off, wide) in bad {
            assert_eq!(
                branch(c, off, wide),
                Err(Error::BadOffset(off)),
                "{c:?} {off} {wide}"
            );
        }
        assert_eq!(
            try_encode(&Inst::Bl { offset: -0x1000002 }),
            Err(Error::BadOffset(-0x1000002))
        );
        assert_eq!(
            try_encode(&Inst::B {
                cond: Ne,
                offset: 0x100000
            }),
            Err(Error::BadOffset(0x100000))
        );
    }

    #[test]
    fn literal_loads() {
        assert_eq!(hex(&ldr_lit(R0, 0, false).unwrap()), "4800");
        assert_eq!(hex(&ldr_lit(R3, 1020, false).unwrap()), "4bff");
        assert_eq!(hex(&ldr_lit(R8, 8, true).unwrap()), "f8df 8008");
        assert_eq!(hex(&ldr_lit(R0, -8, true).unwrap()), "f85f 0008");
        assert_eq!(
            encode(&Inst::LdrLit {
                rt: R0,
                offset: 1024
            })
            .len(),
            4
        );
        for (rt, off, wide) in [
            (R0, 1024, false),
            (R0, -4, false),
            (R0, 2, false),
            (R8, 0, false),
            (R0, 4096, true),
            (R0, -4096, true),
        ] {
            assert_eq!(ldr_lit(rt, off, wide), Err(Error::BadOffset(off)));
        }
        assert_eq!(ldr_lit(SP, 0, true), Err(Error::BadReg(SP)));
    }

    #[test]
    fn rejects_bad_long_multiply() {
        let um = |rdlo, rdhi, rn| Inst::Umull {
            rdlo,
            rdhi,
            rn,
            rm: R3,
        };
        assert_eq!(try_encode(&um(R1, R1, R2)), Err(Error::BadReg(R1)));
        assert_eq!(try_encode(&um(R0, SP, R2)), Err(Error::BadReg(SP)));
        assert_eq!(try_encode(&um(R0, R1, PC)), Err(Error::BadReg(PC)));
        let sbc = dp(DpOp::Sbc, R0, SP, R(R1), false);
        assert_eq!(try_encode(&sbc), Err(Error::BadReg(SP)));
    }

    #[test]
    fn rejects_unencodable() {
        use DpOp::*;
        let bad_imm = [
            (dp(Add, R0, R1, Imm(0x101), true), 0x101),
            (dp(Add, R0, R1, Imm(0x1001), false), 0x1001),
            (dp(And, R0, R1, Imm(0x1234), false), 0x1234),
            (dp(Rsb, R0, R1, Imm(0x101), false), 0x101),
            (
                Inst::Mov {
                    rd: R0,
                    op2: Imm(0x1_2345),
                    s: false,
                },
                0x1_2345,
            ),
            (
                Inst::Mov {
                    rd: R0,
                    op2: Imm(0x1234),
                    s: true,
                },
                0x1234,
            ),
            (
                Inst::Mvn {
                    rd: R0,
                    op2: Imm(0x1234),
                    s: false,
                },
                0x1234,
            ),
            (
                Inst::Cmp {
                    rn: R0,
                    op2: Imm(0x1234),
                },
                0x1234,
            ),
            (
                Inst::Ldrex {
                    rt: R0,
                    rn: R1,
                    offset: 2,
                },
                2,
            ),
            (
                Inst::Ldrex {
                    rt: R0,
                    rn: R1,
                    offset: 1024,
                },
                1024,
            ),
            (m(MemOp::Ldr, R0, ar(R1, R2, 4)), 4),
        ];
        for (i, v) in bad_imm {
            assert_eq!(try_encode(&i), Err(Error::BadImm(v)), "{i:?}");
        }
        let bad_reg = [
            (dp(And, SP, R1, R(R2), false), SP),
            (dp(Add, SP, R1, Imm(4), false), SP),
            (dp(Add, R0, R1, R(PC), false), PC),
            (dp(Add, PC, SP, Imm(4), false), PC),
            (dp(Orr, R0, R1, R(SP), false), SP),
            (
                Inst::Mov {
                    rd: PC,
                    op2: R(R0),
                    s: false,
                },
                PC,
            ),
            (
                Inst::Mov {
                    rd: SP,
                    op2: R(R0),
                    s: true,
                },
                SP,
            ),
            (
                Inst::Mov {
                    rd: Reg(16),
                    op2: Imm(0),
                    s: false,
                },
                Reg(16),
            ),
            (
                Inst::Mul {
                    rd: R0,
                    rn: R1,
                    rm: R2,
                    s: true,
                },
                R0,
            ),
            (
                Inst::Mul {
                    rd: R8,
                    rn: R8,
                    rm: R1,
                    s: true,
                },
                R8,
            ),
            (
                Inst::Sdiv {
                    rd: R0,
                    rn: SP,
                    rm: R1,
                },
                SP,
            ),
            (Inst::Cmp { rn: PC, op2: R(R0) }, PC),
            (Inst::Blx { rm: PC }, PC),
            (Inst::Bx { rm: PC }, PC),
            (
                Inst::Cmp {
                    rn: PC,
                    op2: Imm(1),
                },
                PC,
            ),
            (m(MemOp::Ldr, PC, ai(R0, 0)), PC),
            (m(MemOp::Ldr, R0, ai(PC, 0)), PC),
            (m(MemOp::Str, R0, ar(R1, SP, 0)), SP),
            (
                Inst::Strex {
                    rd: R0,
                    rt: R0,
                    rn: R1,
                    offset: 0,
                },
                R0,
            ),
            (
                Inst::Strex {
                    rd: R1,
                    rt: R0,
                    rn: R1,
                    offset: 0,
                },
                R1,
            ),
            (Inst::MsrPrimask { rn: SP }, SP),
        ];
        for (i, r) in bad_reg {
            assert_eq!(try_encode(&i), Err(Error::BadReg(r)), "{i:?}");
        }
        for off in [4096, -256] {
            assert_eq!(
                try_encode(&m(MemOp::Ldr, R0, ai(R1, off))),
                Err(Error::BadOffset(off))
            );
        }
        for regs in [0, 1 << 13, 1 << 15] {
            assert_eq!(
                try_encode(&Inst::Push { regs }),
                Err(Error::BadRegList(regs))
            );
        }
        for regs in [0, 1 << 13, 0xC000] {
            assert_eq!(
                try_encode(&Inst::Pop { regs }),
                Err(Error::BadRegList(regs))
            );
        }
    }

    #[test]
    #[should_panic(expected = "cannot encode")]
    fn encode_panics_on_error() {
        encode(&Inst::Blx { rm: PC });
    }
}
