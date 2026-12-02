//! Instruction words (Arm ARM C4.1).

use crate::Error;
use crate::bitmask::encode_bitmask;
use crate::form::Form;
use crate::inst::*;
use crate::reg::{FpSize, Reg, VReg, Width};

/// Operand checks for one form; every error names the form.
struct Ck(Form);

impl Ck {
    /// X0..X30 or ZR.
    fn zr(&self, operand: &'static str, r: Reg) -> Result<u32, Error> {
        if r.is_sp() {
            return Err(self.reg(operand, r, "x0-x30, zr"));
        }
        Ok(r.field())
    }

    /// X0..X30 or SP.
    fn sp(&self, operand: &'static str, r: Reg) -> Result<u32, Error> {
        if r.is_zr() {
            return Err(self.reg(operand, r, "x0-x30, sp"));
        }
        Ok(r.field())
    }

    /// X0..X30 only.
    fn x(&self, operand: &'static str, r: Reg) -> Result<u32, Error> {
        if r.is_zr() || r.is_sp() {
            return Err(self.reg(operand, r, "x0-x30"));
        }
        Ok(r.field())
    }

    fn reg(&self, operand: &'static str, reg: Reg, allowed: &'static str) -> Error {
        Error::Reg {
            form: self.0,
            operand,
            reg,
            allowed,
        }
    }

    fn range(&self, operand: &'static str, value: i64, min: i64, max: i64) -> Result<(), Error> {
        if value < min || value > max {
            return Err(Error::Range {
                form: self.0,
                operand,
                value,
                min,
                max,
            });
        }
        Ok(())
    }

    fn align(&self, operand: &'static str, value: i64, align: u32) -> Result<(), Error> {
        if value % align as i64 != 0 {
            return Err(Error::Align {
                form: self.0,
                operand,
                value,
                align,
            });
        }
        Ok(())
    }

    /// A signed, `align`-scaled immediate of `bits` bits: the field value.
    fn simm(&self, operand: &'static str, value: i64, bits: u32, align: u32) -> Result<u32, Error> {
        let a = align as i64;
        self.range(
            operand,
            value,
            -(1 << (bits - 1)) * a,
            ((1 << (bits - 1)) - 1) * a,
        )?;
        self.align(operand, value, align)?;
        Ok(((value / a) as u32) & ((1 << bits) - 1))
    }

    fn bad(&self, why: &'static str) -> Error {
        Error::Operand { form: self.0, why }
    }
}

fn add_sub(op: AddSub) -> u32 {
    match op {
        AddSub::Add => 0,
        AddSub::Sub => 1,
    }
}

fn logic_opc(op: LogicOp) -> u32 {
    match op {
        LogicOp::And => 0,
        LogicOp::Orr => 1,
        LogicOp::Eor => 2,
        LogicOp::Ands => 3,
    }
}

fn shift_field(s: Shift) -> u32 {
    match s {
        Shift::Lsl => 0,
        Shift::Lsr => 1,
        Shift::Asr => 2,
        Shift::Ror => 3,
    }
}

fn extend_option(e: Extend) -> u32 {
    match e {
        Extend::Uxtb => 0,
        Extend::Uxth => 1,
        Extend::Uxtw => 2,
        Extend::Uxtx => 3,
        Extend::Sxtb => 4,
        Extend::Sxth => 5,
        Extend::Sxtw => 6,
        Extend::Sxtx => 7,
    }
}

fn index_option(e: IndexExt) -> u32 {
    match e {
        IndexExt::Uxtw => 0b010,
        IndexExt::Lsl => 0b011,
        IndexExt::Sxtw => 0b110,
        IndexExt::Sxtx => 0b111,
    }
}

/// Encodes one instruction as its 32-bit word.
pub fn encode(inst: &Inst) -> Result<u32, Error> {
    let c = Ck(inst.form());
    let word = match *inst {
        Inst::AddSubImm {
            op,
            s,
            w,
            rd,
            rn,
            imm,
        } => {
            let rd = if s { c.zr("rd", rd)? } else { c.sp("rd", rd)? };
            let rn = c.sp("rn", rn)?;
            let (sh, imm12) = if imm < 0x1000 {
                (0, imm)
            } else if imm & 0xfff == 0 && imm >> 12 < 0x1000 {
                (1, imm >> 12)
            } else {
                return Err(Error::Imm {
                    form: c.0,
                    operand: "imm",
                    value: imm as i64,
                    expect: "0..=4095, or 0..=4095 shifted left by 12",
                });
            };
            w.sf() << 31
                | add_sub(op) << 30
                | (s as u32) << 29
                | 0b100010 << 23
                | sh << 22
                | imm12 << 10
                | rn << 5
                | rd
        }
        Inst::AddSubShifted {
            op,
            s,
            w,
            rd,
            rn,
            rm,
            shift,
            amount,
        } => {
            if shift == Shift::Ror {
                return Err(c.bad("ROR is not a shift of add/subtract"));
            }
            c.range("amount", amount as i64, 0, w.bits() as i64 - 1)?;
            w.sf() << 31
                | add_sub(op) << 30
                | (s as u32) << 29
                | 0b01011 << 24
                | shift_field(shift) << 22
                | c.zr("rm", rm)? << 16
                | (amount as u32) << 10
                | c.zr("rn", rn)? << 5
                | c.zr("rd", rd)?
        }
        Inst::AddSubExtended {
            op,
            s,
            w,
            rd,
            rn,
            rm,
            ext,
            amount,
        } => {
            let rd = if s { c.zr("rd", rd)? } else { c.sp("rd", rd)? };
            c.range("amount", amount as i64, 0, 4)?;
            w.sf() << 31
                | add_sub(op) << 30
                | (s as u32) << 29
                | 0b01011 << 24
                | 1 << 21
                | c.zr("rm", rm)? << 16
                | extend_option(ext) << 13
                | (amount as u32) << 10
                | c.sp("rn", rn)? << 5
                | rd
        }
        Inst::AddSubCarry {
            op,
            s,
            w,
            rd,
            rn,
            rm,
        } => {
            w.sf() << 31
                | add_sub(op) << 30
                | (s as u32) << 29
                | 0b11010000 << 21
                | c.zr("rm", rm)? << 16
                | c.zr("rn", rn)? << 5
                | c.zr("rd", rd)?
        }
        Inst::LogicalImm { op, w, rd, rn, imm } => {
            let rd = if op == LogicOp::Ands {
                c.zr("rd", rd)?
            } else {
                c.sp("rd", rd)?
            };
            let (n, immr, imms) = encode_bitmask(imm, w).ok_or(Error::Bitmask {
                value: imm,
                width: w,
            })?;
            w.sf() << 31
                | logic_opc(op) << 29
                | 0b100100 << 23
                | n << 22
                | immr << 16
                | imms << 10
                | c.zr("rn", rn)? << 5
                | rd
        }
        Inst::LogicalShifted {
            op,
            invert,
            w,
            rd,
            rn,
            rm,
            shift,
            amount,
        } => {
            c.range("amount", amount as i64, 0, w.bits() as i64 - 1)?;
            w.sf() << 31
                | logic_opc(op) << 29
                | 0b01010 << 24
                | shift_field(shift) << 22
                | (invert as u32) << 21
                | c.zr("rm", rm)? << 16
                | (amount as u32) << 10
                | c.zr("rn", rn)? << 5
                | c.zr("rd", rd)?
        }
        Inst::MoveWide {
            op,
            w,
            rd,
            imm,
            shift,
        } => {
            let max = w.bits() as u8 - 16;
            if shift % 16 != 0 || shift > max {
                return Err(Error::Imm {
                    form: c.0,
                    operand: "shift",
                    value: shift as i64,
                    expect: match w {
                        Width::W => "0 or 16",
                        Width::X => "0, 16, 32 or 48",
                    },
                });
            }
            let opc = match op {
                MovOp::Movn => 0b00,
                MovOp::Movz => 0b10,
                MovOp::Movk => 0b11,
            };
            w.sf() << 31
                | opc << 29
                | 0b100101 << 23
                | (shift as u32 / 16) << 21
                | (imm as u32) << 5
                | c.zr("rd", rd)?
        }
        Inst::Bitfield {
            op,
            w,
            rd,
            rn,
            immr,
            imms,
        } => {
            let max = w.bits() as i64 - 1;
            c.range("immr", immr as i64, 0, max)?;
            c.range("imms", imms as i64, 0, max)?;
            let opc = match op {
                BitfieldOp::Sbfm => 0,
                BitfieldOp::Bfm => 1,
                BitfieldOp::Ubfm => 2,
            };
            w.sf() << 31
                | opc << 29
                | 0b100110 << 23
                | w.sf() << 22
                | (immr as u32) << 16
                | (imms as u32) << 10
                | c.zr("rn", rn)? << 5
                | c.zr("rd", rd)?
        }
        Inst::Extract { w, rd, rn, rm, lsb } => {
            c.range("lsb", lsb as i64, 0, w.bits() as i64 - 1)?;
            w.sf() << 31
                | 0b100111 << 23
                | w.sf() << 22
                | c.zr("rm", rm)? << 16
                | (lsb as u32) << 10
                | c.zr("rn", rn)? << 5
                | c.zr("rd", rd)?
        }
        Inst::DataProc2 { op, w, rd, rn, rm } => {
            let opcode = match op {
                Dp2Op::Udiv => 0b000010,
                Dp2Op::Sdiv => 0b000011,
                Dp2Op::Lslv => 0b001000,
                Dp2Op::Lsrv => 0b001001,
                Dp2Op::Asrv => 0b001010,
                Dp2Op::Rorv => 0b001011,
            };
            w.sf() << 31
                | 0b11010110 << 21
                | c.zr("rm", rm)? << 16
                | opcode << 10
                | c.zr("rn", rn)? << 5
                | c.zr("rd", rd)?
        }
        Inst::DataProc1 { op, w, rd, rn } => {
            let opcode = match (op, w) {
                (Dp1Op::Rbit, _) => 0b000000,
                (Dp1Op::Rev16, _) => 0b000001,
                (Dp1Op::Rev32, Width::X) => 0b000010,
                (Dp1Op::Rev32, Width::W) => {
                    return Err(c.bad("REV32 is X-width only (REV reverses a W register)"));
                }
                (Dp1Op::Rev, Width::W) => 0b000010,
                (Dp1Op::Rev, Width::X) => 0b000011,
                (Dp1Op::Clz, _) => 0b000100,
                (Dp1Op::Cls, _) => 0b000101,
            };
            w.sf() << 31
                | 1 << 30
                | 0b11010110 << 21
                | opcode << 10
                | c.zr("rn", rn)? << 5
                | c.zr("rd", rd)?
        }
        Inst::DataProc3 {
            op,
            w,
            rd,
            rn,
            rm,
            ra,
        } => {
            let (op31, o0) = match op {
                Dp3Op::Madd => (0b000, 0),
                Dp3Op::Msub => (0b000, 1),
                Dp3Op::Smaddl => (0b001, 0),
                Dp3Op::Smsubl => (0b001, 1),
                Dp3Op::Smulh => (0b010, 0),
                Dp3Op::Umaddl => (0b101, 0),
                Dp3Op::Umsubl => (0b101, 1),
                Dp3Op::Umulh => (0b110, 0),
            };
            if op31 != 0 && w == Width::W {
                return Err(c.bad("long and high multiplies are X-width only"));
            }
            if matches!(op, Dp3Op::Smulh | Dp3Op::Umulh) && !ra.is_zr() {
                return Err(c.reg("ra", ra, "zr (SMULH/UMULH have no addend)"));
            }
            w.sf() << 31
                | 0b11011 << 24
                | op31 << 21
                | c.zr("rm", rm)? << 16
                | o0 << 15
                | c.zr("ra", ra)? << 10
                | c.zr("rn", rn)? << 5
                | c.zr("rd", rd)?
        }
        Inst::CondSelect {
            op,
            w,
            rd,
            rn,
            rm,
            cond,
        } => {
            let (o, o2) = match op {
                CondSelOp::Csel => (0, 0),
                CondSelOp::Csinc => (0, 1),
                CondSelOp::Csinv => (1, 0),
                CondSelOp::Csneg => (1, 1),
            };
            w.sf() << 31
                | o << 30
                | 0b11010100 << 21
                | c.zr("rm", rm)? << 16
                | cond.field() << 12
                | o2 << 10
                | c.zr("rn", rn)? << 5
                | c.zr("rd", rd)?
        }
        Inst::CondCompareReg {
            op,
            w,
            rn,
            rm,
            nzcv,
            cond,
        } => {
            c.range("nzcv", nzcv as i64, 0, 15)?;
            w.sf() << 31
                | ((op == CcmpOp::Ccmp) as u32) << 30
                | 1 << 29
                | 0b11010010 << 21
                | c.zr("rm", rm)? << 16
                | cond.field() << 12
                | c.zr("rn", rn)? << 5
                | nzcv as u32
        }
        Inst::CondCompareImm {
            op,
            w,
            rn,
            imm,
            nzcv,
            cond,
        } => {
            c.range("imm", imm as i64, 0, 31)?;
            c.range("nzcv", nzcv as i64, 0, 15)?;
            w.sf() << 31
                | ((op == CcmpOp::Ccmp) as u32) << 30
                | 1 << 29
                | 0b11010010 << 21
                | (imm as u32) << 16
                | cond.field() << 12
                | 1 << 11
                | c.zr("rn", rn)? << 5
                | nzcv as u32
        }
        Inst::Adr { rd, offset } => {
            let imm = c.simm("offset", offset as i64, 21, 1)?;
            (imm & 3) << 29 | 0b10000 << 24 | (imm >> 2) << 5 | c.zr("rd", rd)?
        }
        Inst::Adrp { rd, offset } => {
            let imm = c.simm("offset", offset, 21, 4096)?;
            1 << 31 | (imm & 3) << 29 | 0b10000 << 24 | (imm >> 2) << 5 | c.zr("rd", rd)?
        }
        Inst::Ldst { op, rt, addr } => {
            let (size, opc) = op.size_opc();
            let rtf = c.zr("rt", rt)?;
            if let Addr::PreIndex { rn, .. } | Addr::PostIndex { rn, .. } = addr
                && rn == rt
            {
                return Err(c.bad("writeback with the base register equal to rt"));
            }
            ldst(&c, size, false, opc, rtf, addr)?
        }
        Inst::LdstFp {
            load,
            size,
            rt,
            addr,
        } => {
            let sz = match size {
                FpSize::S => 2,
                FpSize::D => 3,
            };
            ldst(&c, sz, true, load as u32, rt.field(), addr)?
        }
        Inst::LdrLiteral { w, rt, offset } => {
            0b011 << 27 | lit(&c, offset)? << 5 | w.sf() << 30 | c.zr("rt", rt)?
        }
        Inst::LdrLiteralFp { size, rt, offset } => {
            size.ftype() << 30 | 0b011 << 27 | 1 << 26 | lit(&c, offset)? << 5 | rt.field()
        }
        Inst::Pair {
            op,
            mode,
            rt1,
            rt2,
            rn,
            offset,
        } => {
            let (opc, load) = match op {
                PairOp::Stp32 => (0b00, false),
                PairOp::Ldp32 => (0b00, true),
                PairOp::Ldpsw => (0b01, true),
                PairOp::Stp64 => (0b10, false),
                PairOp::Ldp64 => (0b10, true),
            };
            if load && rt1 == rt2 {
                return Err(c.bad("load pair with rt1 equal to rt2"));
            }
            if mode != PairMode::Offset && (rn == rt1 || rn == rt2) {
                return Err(c.bad("writeback with the base register equal to rt1 or rt2"));
            }
            let scale = if opc == 0b10 { 8 } else { 4 };
            let (t1, t2) = (c.zr("rt1", rt1)?, c.zr("rt2", rt2)?);
            pair(&c, opc, false, mode, load, t1, t2, rn, offset, scale)?
        }
        Inst::PairFp {
            load,
            size,
            mode,
            rt1,
            rt2,
            rn,
            offset,
        } => {
            if load && rt1 == rt2 {
                return Err(c.bad("load pair with rt1 equal to rt2"));
            }
            let (opc, scale) = match size {
                FpSize::S => (0b00, 4),
                FpSize::D => (0b01, 8),
            };
            pair(
                &c,
                opc,
                true,
                mode,
                load,
                rt1.field(),
                rt2.field(),
                rn,
                offset,
                scale,
            )?
        }
        Inst::LoadExclusive {
            acquire,
            size,
            rt,
            rn,
        } => excl(&c, size, 0, 1, 0, 31, acquire as u32, c.zr("rt", rt)?, rn)?,
        Inst::StoreExclusive {
            release,
            size,
            rs,
            rt,
            rn,
        } => {
            if rs == rt || rs == rn {
                return Err(c.bad("status register rs equal to rt or rn"));
            }
            let rs = c.x("rs", rs)?;
            excl(&c, size, 0, 0, 0, rs, release as u32, c.zr("rt", rt)?, rn)?
        }
        Inst::LoadAcquire { size, rt, rn } => excl(&c, size, 1, 1, 0, 31, 1, c.zr("rt", rt)?, rn)?,
        Inst::StoreRelease { size, rt, rn } => excl(&c, size, 1, 0, 0, 31, 1, c.zr("rt", rt)?, rn)?,
        Inst::Cas {
            acquire,
            release,
            size,
            rs,
            rt,
            rn,
        } => excl(
            &c,
            size,
            1,
            acquire as u32,
            1,
            c.zr("rs", rs)?,
            release as u32,
            c.zr("rt", rt)?,
            rn,
        )?,
        Inst::AtomicRmw {
            op,
            acquire,
            release,
            size,
            rs,
            rt,
            rn,
        } => {
            let (o3, opc) = match op {
                RmwOp::Ldadd => (0, 0b000),
                RmwOp::Ldclr => (0, 0b001),
                RmwOp::Ldeor => (0, 0b010),
                RmwOp::Ldset => (0, 0b011),
                RmwOp::Swp => (1, 0b000),
            };
            size.field() << 30
                | 0b111000 << 24
                | (acquire as u32) << 23
                | (release as u32) << 22
                | 1 << 21
                | c.zr("rs", rs)? << 16
                | o3 << 15
                | opc << 12
                | c.sp("rn", rn)? << 5
                | c.zr("rt", rt)?
        }
        Inst::B { offset } => 0b000101 << 26 | c.simm("offset", offset as i64, 26, 4)?,
        Inst::Bl { offset } => 0b100101 << 26 | c.simm("offset", offset as i64, 26, 4)?,
        Inst::BCond { cond, offset } => {
            0b01010100 << 24 | c.simm("offset", offset as i64, 19, 4)? << 5 | cond.field()
        }
        Inst::Cbz { nz, w, rt, offset } => {
            w.sf() << 31
                | 0b011010 << 25
                | (nz as u32) << 24
                | c.simm("offset", offset as i64, 19, 4)? << 5
                | c.zr("rt", rt)?
        }
        Inst::Tbz {
            nz,
            rt,
            bit,
            offset,
        } => {
            c.range("bit", bit as i64, 0, 63)?;
            (bit as u32 >> 5) << 31
                | 0b011011 << 25
                | (nz as u32) << 24
                | (bit as u32 & 31) << 19
                | c.simm("offset", offset as i64, 14, 4)? << 5
                | c.zr("rt", rt)?
        }
        Inst::Br { rn } => 0xd61f_0000 | c.x("rn", rn)? << 5,
        Inst::Blr { rn } => 0xd63f_0000 | c.x("rn", rn)? << 5,
        Inst::Ret { rn } => 0xd65f_0000 | c.x("rn", rn)? << 5,
        Inst::Svc { imm } => 0xd400_0001 | (imm as u32) << 5,
        Inst::Brk { imm } => 0xd420_0000 | (imm as u32) << 5,
        // UDF #imm16 (C6.2.388): op0 0000, bits 28..16 zero.
        Inst::Udf { imm } => imm as u32,
        Inst::Nop => 0xd503_201f,
        // DSB: op2 = 100, DMB: op2 = 101, ISB: op2 = 110 (CRm = SY).
        Inst::Dsb { opt } => 0xd503_301f | (opt as u32) << 8 | 0b100 << 5,
        Inst::Dmb { opt } => 0xd503_301f | (opt as u32) << 8 | 0b101 << 5,
        Inst::Isb => 0xd503_301f | (Barrier::Sy as u32) << 8 | 0b110 << 5,
        Inst::Mrs { rt, sr } => 0xd530_0000 | sysreg(sr) | c.zr("rt", rt)?,
        Inst::Msr { sr, rt } => {
            if matches!(
                sr,
                SysReg::TpidrroEl0 | SysReg::CntvctEl0 | SysReg::CntfrqEl0
            ) {
                return Err(c.bad("system register is read-only at EL0"));
            }
            0xd510_0000 | sysreg(sr) | c.zr("rt", rt)?
        }
        Inst::FpDp2 {
            op,
            size,
            rd,
            rn,
            rm,
        } => {
            let opcode = match op {
                FpOp2::Fmul => 0b0000,
                FpOp2::Fdiv => 0b0001,
                FpOp2::Fadd => 0b0010,
                FpOp2::Fsub => 0b0011,
                FpOp2::Fmax => 0b0100,
                FpOp2::Fmin => 0b0101,
                FpOp2::Fmaxnm => 0b0110,
                FpOp2::Fminnm => 0b0111,
                FpOp2::Fnmul => 0b1000,
            };
            0x1e20_0800 | size.ftype() << 22 | rm.field() << 16 | opcode << 12 | vv(rn, rd)
        }
        Inst::FpDp1 { op, size, rd, rn } => {
            let opcode = match op {
                FpOp1::Fmov => 0b000000,
                FpOp1::Fabs => 0b000001,
                FpOp1::Fneg => 0b000010,
                FpOp1::Fsqrt => 0b000011,
            };
            0x1e20_4000 | size.ftype() << 22 | opcode << 15 | vv(rn, rd)
        }
        Inst::FpCvt { from, rd, rn } => {
            let to = match from {
                FpSize::S => FpSize::D,
                FpSize::D => FpSize::S,
            };
            0x1e20_4000 | from.ftype() << 22 | (0b000100 | to.ftype()) << 15 | vv(rn, rd)
        }
        Inst::FpCmp { size, rn, rm } => {
            let (rm, opc2) = match rm {
                Some(rm) => (rm.field(), 0b00000),
                None => (0, 0b01000),
            };
            0x1e20_2000 | size.ftype() << 22 | rm << 16 | rn.field() << 5 | opc2
        }
        Inst::FpCondSelect {
            size,
            rd,
            rn,
            rm,
            cond,
        } => 0x1e20_0c00 | size.ftype() << 22 | rm.field() << 16 | cond.field() << 12 | vv(rn, rd),
        Inst::IntToFp {
            signed,
            w,
            size,
            rd,
            rn,
        } => {
            let opcode = if signed { 0b010 } else { 0b011 };
            fp_int(w, size, 0b00, opcode, c.zr("rn", rn)?, rd.field())
        }
        Inst::FpToInt {
            signed,
            w,
            size,
            rd,
            rn,
        } => {
            let opcode = if signed { 0b000 } else { 0b001 };
            fp_int(w, size, 0b11, opcode, rn.field(), c.zr("rd", rd)?)
        }
        Inst::FmovToFp { w, rd, rn } => {
            fp_int(w, fmov_size(w), 0b00, 0b111, c.zr("rn", rn)?, rd.field())
        }
        Inst::FmovFromFp { w, rd, rn } => {
            fp_int(w, fmov_size(w), 0b00, 0b110, rn.field(), c.zr("rd", rd)?)
        }
    };
    debug_assert!(inst.form().matches(word), "{inst:?} -> {word:#010x}");
    Ok(word)
}

/// Encodes one instruction as its 4 little-endian bytes.
pub fn encode_bytes(inst: &Inst) -> Result<[u8; 4], Error> {
    encode(inst).map(u32::to_le_bytes)
}

fn vv(rn: VReg, rd: VReg) -> u32 {
    rn.field() << 5 | rd.field()
}

fn fmov_size(w: Width) -> FpSize {
    match w {
        Width::W => FpSize::S,
        Width::X => FpSize::D,
    }
}

fn fp_int(w: Width, size: FpSize, rmode: u32, opcode: u32, rn: u32, rd: u32) -> u32 {
    w.sf() << 31 | 0x1e20_0000 | size.ftype() << 22 | rmode << 19 | opcode << 16 | rn << 5 | rd
}

fn sysreg(sr: SysReg) -> u32 {
    let (op0, op1, crn, crm, op2) = sr.fields();
    (op0 - 2) << 19 | op1 << 16 | crn << 12 | crm << 8 | op2 << 5
}

fn lit(c: &Ck, offset: i32) -> Result<u32, Error> {
    c.simm("offset", offset as i64, 19, 4)
}

/// Single-register load/store with any addressing form.
fn ldst(c: &Ck, size: u32, v: bool, opc: u32, rt: u32, addr: Addr) -> Result<u32, Error> {
    let head = size << 30 | 0b111 << 27 | (v as u32) << 26 | opc << 22 | rt;
    let bytes = 1i64 << size;
    Ok(match addr {
        Addr::Uimm { rn, off } => {
            let off = off as i64;
            c.range("offset", off, 0, 4095 * bytes)?;
            c.align("offset", off, bytes as u32)?;
            head | 0b01 << 24 | ((off / bytes) as u32) << 10 | c.sp("rn", rn)? << 5
        }
        Addr::Unscaled { rn, off } => head | imm9(c, off)? | c.sp("rn", rn)? << 5,
        Addr::PostIndex { rn, off } => head | imm9(c, off)? | 0b01 << 10 | c.sp("rn", rn)? << 5,
        Addr::PreIndex { rn, off } => head | imm9(c, off)? | 0b11 << 10 | c.sp("rn", rn)? << 5,
        Addr::Reg { rn, rm, ext, shift } => {
            head | 1 << 21
                | c.zr("rm", rm)? << 16
                | index_option(ext) << 13
                | (shift as u32) << 12
                | 0b10 << 10
                | c.sp("rn", rn)? << 5
        }
    })
}

fn imm9(c: &Ck, off: i32) -> Result<u32, Error> {
    Ok(c.simm("offset", off as i64, 9, 1)? << 12)
}

#[allow(clippy::too_many_arguments)]
fn pair(
    c: &Ck,
    opc: u32,
    v: bool,
    mode: PairMode,
    load: bool,
    rt1: u32,
    rt2: u32,
    rn: Reg,
    offset: i32,
    scale: u32,
) -> Result<u32, Error> {
    let m = match mode {
        PairMode::PostIndex => 0b01,
        PairMode::Offset => 0b10,
        PairMode::PreIndex => 0b11,
    };
    Ok(opc << 30
        | 0b101 << 27
        | (v as u32) << 26
        | m << 23
        | (load as u32) << 22
        | c.simm("offset", offset as i64, 7, scale)? << 15
        | rt2 << 10
        | c.sp("rn", rn)? << 5
        | rt1)
}

/// Load/store exclusive, ordered, and compare-and-swap.
#[allow(clippy::too_many_arguments)]
fn excl(
    c: &Ck,
    size: MemSize,
    o2: u32,
    l: u32,
    o1: u32,
    rs: u32,
    o0: u32,
    rt: u32,
    rn: Reg,
) -> Result<u32, Error> {
    Ok(size.field() << 30
        | 0b001000 << 24
        | o2 << 23
        | l << 22
        | o1 << 21
        | rs << 16
        | o0 << 15
        | 0b11111 << 10
        | c.sp("rn", rn)? << 5
        | rt)
}
