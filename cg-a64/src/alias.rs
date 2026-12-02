//! Assembler aliases (Arm ARM C6, "alias of") and constant materialization.
//!
//! Each function returns the base instruction the alias stands for. The
//! ones whose fields are derived from their arguments check them and return
//! an [`Error`]; the rest leave all checks to [`crate::encode`].

use crate::Error;
use crate::bitmask::encode_bitmask;
use crate::form::Form;
use crate::inst::*;
use crate::reg::{Reg, Width};

/// `MOV rd, rm`: `ADD rd, rm, #0` when either is SP, else `ORR rd, ZR, rm`.
pub fn mov(w: Width, rd: Reg, rm: Reg) -> Inst {
    if rd.is_sp() || rm.is_sp() {
        Inst::AddSubImm {
            op: AddSub::Add,
            s: false,
            w,
            rd,
            rn: rm,
            imm: 0,
        }
    } else {
        orr_reg(w, rd, Reg::ZR, rm)
    }
}

fn orr_reg(w: Width, rd: Reg, rn: Reg, rm: Reg) -> Inst {
    Inst::LogicalShifted {
        op: LogicOp::Orr,
        invert: false,
        w,
        rd,
        rn,
        rm,
        shift: Shift::Lsl,
        amount: 0,
    }
}

/// `MVN rd, rm`: `ORN rd, ZR, rm`.
pub fn mvn(w: Width, rd: Reg, rm: Reg) -> Inst {
    Inst::LogicalShifted {
        op: LogicOp::Orr,
        invert: true,
        w,
        rd,
        rn: Reg::ZR,
        rm,
        shift: Shift::Lsl,
        amount: 0,
    }
}

/// `NEG rd, rm`: `SUB rd, ZR, rm`.
pub fn neg(w: Width, rd: Reg, rm: Reg) -> Inst {
    Inst::AddSubShifted {
        op: AddSub::Sub,
        s: false,
        w,
        rd,
        rn: Reg::ZR,
        rm,
        shift: Shift::Lsl,
        amount: 0,
    }
}

/// `CMP rn, #imm`: `SUBS ZR, rn, #imm`.
pub fn cmp_imm(w: Width, rn: Reg, imm: u32) -> Inst {
    Inst::AddSubImm {
        op: AddSub::Sub,
        s: true,
        w,
        rd: Reg::ZR,
        rn,
        imm,
    }
}

/// `CMN rn, #imm`: `ADDS ZR, rn, #imm`.
pub fn cmn_imm(w: Width, rn: Reg, imm: u32) -> Inst {
    Inst::AddSubImm {
        op: AddSub::Add,
        s: true,
        w,
        rd: Reg::ZR,
        rn,
        imm,
    }
}

/// `CMP rn, rm`: `SUBS ZR, rn, rm`.
pub fn cmp(w: Width, rn: Reg, rm: Reg) -> Inst {
    Inst::AddSubShifted {
        op: AddSub::Sub,
        s: true,
        w,
        rd: Reg::ZR,
        rn,
        rm,
        shift: Shift::Lsl,
        amount: 0,
    }
}

/// `TST rn, rm`: `ANDS ZR, rn, rm`.
pub fn tst(w: Width, rn: Reg, rm: Reg) -> Inst {
    Inst::LogicalShifted {
        op: LogicOp::Ands,
        invert: false,
        w,
        rd: Reg::ZR,
        rn,
        rm,
        shift: Shift::Lsl,
        amount: 0,
    }
}

/// `TST rn, #imm`: `ANDS ZR, rn, #imm`.
pub fn tst_imm(w: Width, rn: Reg, imm: u64) -> Inst {
    Inst::LogicalImm {
        op: LogicOp::Ands,
        w,
        rd: Reg::ZR,
        rn,
        imm,
    }
}

/// `MUL rd, rn, rm`: `MADD rd, rn, rm, ZR`.
pub fn mul(w: Width, rd: Reg, rn: Reg, rm: Reg) -> Inst {
    Inst::DataProc3 {
        op: Dp3Op::Madd,
        w,
        rd,
        rn,
        rm,
        ra: Reg::ZR,
    }
}

/// `SMULH/UMULH xd, xn, xm`.
pub fn mulh(signed: bool, rd: Reg, rn: Reg, rm: Reg) -> Inst {
    Inst::DataProc3 {
        op: if signed { Dp3Op::Smulh } else { Dp3Op::Umulh },
        w: Width::X,
        rd,
        rn,
        rm,
        ra: Reg::ZR,
    }
}

/// `SMULL/UMULL xd, wn, wm`: the 64-bit product of two 32-bit values.
pub fn mull(signed: bool, rd: Reg, rn: Reg, rm: Reg) -> Inst {
    Inst::DataProc3 {
        op: if signed { Dp3Op::Smaddl } else { Dp3Op::Umaddl },
        w: Width::X,
        rd,
        rn,
        rm,
        ra: Reg::ZR,
    }
}

fn bitfield(op: BitfieldOp, w: Width, rd: Reg, rn: Reg, immr: u32, imms: u32) -> Inst {
    Inst::Bitfield {
        op,
        w,
        rd,
        rn,
        immr: immr as u8,
        imms: imms as u8,
    }
}

fn check_shift(form: Form, w: Width, shift: u32) -> Result<(), Error> {
    if shift >= w.bits() {
        return Err(Error::Range {
            form,
            operand: "shift",
            value: shift as i64,
            min: 0,
            max: w.bits() as i64 - 1,
        });
    }
    Ok(())
}

/// `LSL rd, rn, #shift`: `UBFM rd, rn, #(-shift mod bits), #(bits-1-shift)`.
pub fn lsl_imm(w: Width, rd: Reg, rn: Reg, shift: u32) -> Result<Inst, Error> {
    check_shift(Form::Bitfield, w, shift)?;
    let b = w.bits();
    Ok(bitfield(
        BitfieldOp::Ubfm,
        w,
        rd,
        rn,
        (b - shift) % b,
        b - 1 - shift,
    ))
}

/// `LSR rd, rn, #shift`: `UBFM rd, rn, #shift, #(bits-1)`.
pub fn lsr_imm(w: Width, rd: Reg, rn: Reg, shift: u32) -> Result<Inst, Error> {
    check_shift(Form::Bitfield, w, shift)?;
    Ok(bitfield(BitfieldOp::Ubfm, w, rd, rn, shift, w.bits() - 1))
}

/// `ASR rd, rn, #shift`: `SBFM rd, rn, #shift, #(bits-1)`.
pub fn asr_imm(w: Width, rd: Reg, rn: Reg, shift: u32) -> Result<Inst, Error> {
    check_shift(Form::Bitfield, w, shift)?;
    Ok(bitfield(BitfieldOp::Sbfm, w, rd, rn, shift, w.bits() - 1))
}

/// `ROR rd, rn, #shift`: `EXTR rd, rn, rn, #shift`.
pub fn ror_imm(w: Width, rd: Reg, rn: Reg, shift: u32) -> Result<Inst, Error> {
    check_shift(Form::Extract, w, shift)?;
    Ok(Inst::Extract {
        w,
        rd,
        rn,
        rm: rn,
        lsb: shift as u8,
    })
}

/// `SXTB rd, wn`: sign-extend the low byte into a W or X register.
pub fn sxtb(w: Width, rd: Reg, rn: Reg) -> Inst {
    bitfield(BitfieldOp::Sbfm, w, rd, rn, 0, 7)
}

/// `SXTH rd, wn`.
pub fn sxth(w: Width, rd: Reg, rn: Reg) -> Inst {
    bitfield(BitfieldOp::Sbfm, w, rd, rn, 0, 15)
}

/// `SXTW xd, wn`.
pub fn sxtw(rd: Reg, rn: Reg) -> Inst {
    bitfield(BitfieldOp::Sbfm, Width::X, rd, rn, 0, 31)
}

/// `UXTB wd, wn` (the upper 32 bits of `xd` are zeroed too).
pub fn uxtb(rd: Reg, rn: Reg) -> Inst {
    bitfield(BitfieldOp::Ubfm, Width::W, rd, rn, 0, 7)
}

/// `UXTH wd, wn`.
pub fn uxth(rd: Reg, rn: Reg) -> Inst {
    bitfield(BitfieldOp::Ubfm, Width::W, rd, rn, 0, 15)
}

/// Zero-extend a word into an X register: `MOV wd, wn`.
pub fn uxtw(rd: Reg, rn: Reg) -> Inst {
    orr_reg(Width::W, rd, Reg::ZR, rn)
}

fn check_field(w: Width, lsb: u32, width: u32) -> Result<(), Error> {
    let b = w.bits();
    if lsb >= b {
        return Err(Error::Range {
            form: Form::Bitfield,
            operand: "lsb",
            value: lsb as i64,
            min: 0,
            max: b as i64 - 1,
        });
    }
    if width < 1 || width > b - lsb {
        return Err(Error::Range {
            form: Form::Bitfield,
            operand: "width",
            value: width as i64,
            min: 1,
            max: (b - lsb) as i64,
        });
    }
    Ok(())
}

/// `UBFX rd, rn, #lsb, #width`: extract and zero-extend a field.
pub fn ubfx(w: Width, rd: Reg, rn: Reg, lsb: u32, width: u32) -> Result<Inst, Error> {
    check_field(w, lsb, width)?;
    Ok(bitfield(BitfieldOp::Ubfm, w, rd, rn, lsb, lsb + width - 1))
}

/// `SBFX rd, rn, #lsb, #width`: extract and sign-extend a field.
pub fn sbfx(w: Width, rd: Reg, rn: Reg, lsb: u32, width: u32) -> Result<Inst, Error> {
    check_field(w, lsb, width)?;
    Ok(bitfield(BitfieldOp::Sbfm, w, rd, rn, lsb, lsb + width - 1))
}

/// `BFI rd, rn, #lsb, #width`: insert the low `width` bits of `rn` at `lsb`.
pub fn bfi(w: Width, rd: Reg, rn: Reg, lsb: u32, width: u32) -> Result<Inst, Error> {
    check_field(w, lsb, width)?;
    let b = w.bits();
    Ok(bitfield(
        BitfieldOp::Bfm,
        w,
        rd,
        rn,
        (b - lsb) % b,
        width - 1,
    ))
}

/// `BFXIL rd, rn, #lsb, #width`: insert bits `lsb..lsb+width` of `rn` at 0.
pub fn bfxil(w: Width, rd: Reg, rn: Reg, lsb: u32, width: u32) -> Result<Inst, Error> {
    check_field(w, lsb, width)?;
    Ok(bitfield(BitfieldOp::Bfm, w, rd, rn, lsb, lsb + width - 1))
}

/// `AL` and `NV` both mean "always", so their inverse is not "never": a
/// CSET/CSETM on them would silently give the wrong value.
fn check_cond(cond: Cond) -> Result<(), Error> {
    if matches!(cond, Cond::Al | Cond::Nv) {
        return Err(Error::Operand {
            form: Form::CondSelect,
            why: "CSET/CSETM need a condition other than AL or NV",
        });
    }
    Ok(())
}

/// `CSET rd, cond`: `CSINC rd, ZR, ZR, !cond` (1 if `cond`, else 0).
/// `cond` must not be `Al` or `Nv`.
pub fn cset(w: Width, rd: Reg, cond: Cond) -> Result<Inst, Error> {
    check_cond(cond)?;
    Ok(Inst::CondSelect {
        op: CondSelOp::Csinc,
        w,
        rd,
        rn: Reg::ZR,
        rm: Reg::ZR,
        cond: cond.invert(),
    })
}

/// `CSETM rd, cond`: `CSINV rd, ZR, ZR, !cond` (all ones if `cond`).
pub fn csetm(w: Width, rd: Reg, cond: Cond) -> Result<Inst, Error> {
    check_cond(cond)?;
    Ok(Inst::CondSelect {
        op: CondSelOp::Csinv,
        w,
        rd,
        rn: Reg::ZR,
        rm: Reg::ZR,
        cond: cond.invert(),
    })
}

/// `RET` (to X30).
pub fn ret() -> Inst {
    Inst::Ret { rn: Reg::LR }
}

/// The shortest sequence of instructions that leaves `value` in `rd`:
/// one MOVZ or MOVN, or one ORR with a bitmask immediate, or a MOVZ/MOVN
/// followed by MOVKs. For `Width::W` the value must fit in 32 bits.
/// `rd` must be X0..X30.
pub fn mov_imm(w: Width, rd: Reg, value: u64) -> Result<Vec<Inst>, Error> {
    if rd.is_sp() || rd.is_zr() {
        return Err(Error::Reg {
            form: Form::MoveWide,
            operand: "rd",
            reg: rd,
            allowed: "x0-x30",
        });
    }
    let halves = (w.bits() / 16) as usize;
    if w == Width::W && value >> 32 != 0 {
        return Err(Error::Range {
            form: Form::MoveWide,
            operand: "value",
            value: value as i64,
            min: 0,
            max: u32::MAX as i64,
        });
    }
    let hw: Vec<u16> = (0..halves).map(|i| (value >> (16 * i)) as u16).collect();
    let zeros = hw.iter().filter(|&&h| h == 0).count();
    let ones = hw.iter().filter(|&&h| h == 0xffff).count();
    let wide_len = halves - zeros.max(ones);
    if wide_len > 1 && encode_bitmask(value, w).is_some() {
        return Ok(vec![Inst::LogicalImm {
            op: LogicOp::Orr,
            w,
            rd,
            rn: Reg::ZR,
            imm: value,
        }]);
    }
    // Start from all ones (MOVN) when more halfwords are 0xffff than 0.
    let (fill, first_op) = if ones > zeros {
        (0xffff, MovOp::Movn)
    } else {
        (0, MovOp::Movz)
    };
    let mut out = Vec::new();
    for (i, &h) in hw.iter().enumerate() {
        if h == fill {
            continue;
        }
        let shift = (16 * i) as u8;
        if out.is_empty() {
            let imm = if first_op == MovOp::Movn { !h } else { h };
            out.push(Inst::MoveWide {
                op: first_op,
                w,
                rd,
                imm,
                shift,
            });
        } else {
            out.push(Inst::MoveWide {
                op: MovOp::Movk,
                w,
                rd,
                imm: h,
                shift,
            });
        }
    }
    if out.is_empty() {
        // Every halfword is `fill`: 0 or all ones.
        out.push(Inst::MoveWide {
            op: first_op,
            w,
            rd,
            imm: 0,
            shift: 0,
        });
    }
    Ok(out)
}
