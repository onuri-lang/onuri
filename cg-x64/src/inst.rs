//! x86-64 instruction subset and its encoder (Intel SDM vol. 2).

use crate::Error;

/// A general-purpose register, 0 (RAX) to 15 (R15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reg(u8);

impl Reg {
    pub const RAX: Reg = Reg(0);
    pub const RCX: Reg = Reg(1);
    pub const RDX: Reg = Reg(2);
    pub const RBX: Reg = Reg(3);
    pub const RSP: Reg = Reg(4);
    pub const RBP: Reg = Reg(5);
    pub const RSI: Reg = Reg(6);
    pub const RDI: Reg = Reg(7);
    pub const R8: Reg = Reg(8);
    pub const R9: Reg = Reg(9);
    pub const R10: Reg = Reg(10);
    pub const R11: Reg = Reg(11);
    pub const R12: Reg = Reg(12);
    pub const R13: Reg = Reg(13);
    pub const R14: Reg = Reg(14);
    pub const R15: Reg = Reg(15);

    pub fn new(n: u8) -> Option<Reg> {
        (n < 16).then_some(Reg(n))
    }

    pub fn num(self) -> u8 {
        self.0
    }
}

/// An SSE register, XMM0 to XMM15.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Xmm(u8);

impl Xmm {
    pub fn new(n: u8) -> Option<Xmm> {
        (n < 16).then_some(Xmm(n))
    }

    pub fn num(self) -> u8 {
        self.0
    }
}

/// A memory operand `[base + index*scale + disp]`. With no base it is the
/// absolute address `[index*scale + disp32]` (fine for a non-PIE binary).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mem {
    pub base: Option<Reg>,
    /// Index register and scale (1, 2, 4 or 8). RSP cannot be an index.
    pub index: Option<(Reg, u8)>,
    pub disp: i32,
}

impl Mem {
    /// `[base + disp]`
    pub fn at(base: Reg, disp: i32) -> Mem {
        Mem {
            base: Some(base),
            index: None,
            disp,
        }
    }
}

/// A general-purpose register or memory operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rm {
    Reg(Reg),
    Mem(Mem),
}

/// An SSE register or memory operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XRm {
    Xmm(Xmm),
    Mem(Mem),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Width {
    B8,
    B16,
    B32,
    B64,
}

/// Two-operand ALU ops; the value is the opcode-extension digit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AluOp {
    Add = 0,
    Or = 1,
    And = 4,
    Sub = 5,
    Xor = 6,
    Cmp = 7,
}

/// One-operand F6/F7 ops; the value is the opcode-extension digit.
/// `Mul`, `Div` and `Idiv` use RDX:RAX implicitly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Not = 2,
    Neg = 3,
    Mul = 4,
    Div = 6,
    Idiv = 7,
}

/// Shifts by CL; the value is the opcode-extension digit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShiftOp {
    Shl = 4,
    Shr = 5,
    Sar = 7,
}

/// Condition codes (the low nibble of Jcc/SETcc).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cc {
    O = 0,
    No = 1,
    B = 2,
    Ae = 3,
    E = 4,
    Ne = 5,
    Be = 6,
    A = 7,
    S = 8,
    Ns = 9,
    P = 10,
    Np = 11,
    L = 12,
    Ge = 13,
    Le = 14,
    G = 15,
}

/// Scalar float precision: `F64` is the SD form, `F32` the SS form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fp {
    F32,
    F64,
}

/// Scalar SSE arithmetic; the value is the second opcode byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SseOp {
    Add = 0x58,
    Mul = 0x59,
    Sub = 0x5C,
    Div = 0x5E,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Inst {
    /// `mov r/m, r`
    Mov {
        w: Width,
        dst: Rm,
        src: Reg,
    },
    /// `mov r, m`
    Load {
        w: Width,
        dst: Reg,
        src: Mem,
    },
    /// `mov r/m, imm`. At 64 bits the imm32 is sign-extended, so it can
    /// only encode -2^31..2^31: an address at or above 0x8000_0000 must use
    /// `MovAbs` (casting it to i32 would silently produce a negative value).
    MovImm {
        w: Width,
        dst: Rm,
        imm: i32,
    },
    /// `mov r64, imm64`
    MovAbs {
        dst: Reg,
        imm: i64,
    },
    /// `movzx`; `w` is the destination width, `src_w` is B8 or B16.
    Movzx {
        w: Width,
        dst: Reg,
        src_w: Width,
        src: Rm,
    },
    /// `movsx`, or `movsxd` when `src_w` is B32 (then `w` must be B64).
    Movsx {
        w: Width,
        dst: Reg,
        src_w: Width,
        src: Rm,
    },
    /// `lea r64, m`
    Lea {
        dst: Reg,
        src: Mem,
    },
    /// `op r/m, r`
    Alu {
        op: AluOp,
        w: Width,
        dst: Rm,
        src: Reg,
    },
    /// `op r, m`
    AluLoad {
        op: AluOp,
        w: Width,
        dst: Reg,
        src: Mem,
    },
    /// `op r/m, imm`
    AluImm {
        op: AluOp,
        w: Width,
        dst: Rm,
        imm: i32,
    },
    /// `test r/m, r`
    Test {
        w: Width,
        dst: Rm,
        src: Reg,
    },
    /// `imul r, r/m` (no 8-bit form)
    Imul {
        w: Width,
        dst: Reg,
        src: Rm,
    },
    Unary {
        op: UnOp,
        w: Width,
        dst: Rm,
    },
    /// sign-extend EAX into EDX
    Cdq,
    /// sign-extend RAX into RDX
    Cqo,
    /// `op r/m, cl`
    Shift {
        op: ShiftOp,
        w: Width,
        dst: Rm,
    },
    /// `setcc r/m8`
    Setcc {
        cc: Cc,
        dst: Rm,
    },
    /// `jcc rel32`; `rel` is from the end of the instruction.
    Jcc {
        cc: Cc,
        rel: i32,
    },
    Jmp {
        rel: i32,
    },
    Call {
        rel: i32,
    },
    /// `call r/m64`
    CallInd {
        target: Rm,
    },
    Ret,
    Push(Reg),
    Pop(Reg),
    /// `lock xadd m, r`
    LockXadd {
        w: Width,
        dst: Mem,
        src: Reg,
    },
    /// `lock cmpxchg m, r` (compares with RAX)
    LockCmpxchg {
        w: Width,
        dst: Mem,
        src: Reg,
    },
    Mfence,
    /// `movsd/movss xmm, xmm/m`
    SseMov {
        fp: Fp,
        dst: Xmm,
        src: XRm,
    },
    /// `movsd/movss m, xmm`
    SseStore {
        fp: Fp,
        dst: Mem,
        src: Xmm,
    },
    /// `addsd/subsd/mulsd/divsd` and the SS forms
    SseArith {
        op: SseOp,
        fp: Fp,
        dst: Xmm,
        src: XRm,
    },
    /// `ucomisd/ucomiss xmm, xmm/m`
    Ucomis {
        fp: Fp,
        a: Xmm,
        b: XRm,
    },
    /// `cvtsi2sd/cvtsi2ss xmm, r/m`; `w` is B32 or B64.
    Cvtsi2s {
        fp: Fp,
        w: Width,
        dst: Xmm,
        src: Rm,
    },
    /// `cvttsd2si/cvttss2si r, xmm/m`; `w` is B32 or B64.
    Cvtts2si {
        fp: Fp,
        w: Width,
        dst: Reg,
        src: XRm,
    },
    /// `cvtss2sd` (from F32) or `cvtsd2ss` (from F64) `xmm, xmm/m`
    Cvts2s {
        from: Fp,
        dst: Xmm,
        src: XRm,
    },
    Syscall,
    /// `ud2`, the trap instruction
    Ud2,
}

/// The ModRM `reg/rm` operand as raw register numbers.
enum Raw<'a> {
    R(u8),
    M(&'a Mem),
}

fn gp_rm(rm: &Rm) -> Raw<'_> {
    match rm {
        Rm::Reg(r) => Raw::R(r.0),
        Rm::Mem(m) => Raw::M(m),
    }
}

fn x_rm(rm: &XRm) -> Raw<'_> {
    match rm {
        XRm::Xmm(x) => Raw::R(x.0),
        XRm::Mem(m) => Raw::M(m),
    }
}

/// Emits `pfx [REX] opc ModRM [SIB] [disp]`. `force_rex` adds an empty REX
/// so that byte registers 4-7 mean SPL/BPL/SIL/DIL instead of AH/CH/DH/BH.
fn emit(
    out: &mut Vec<u8>,
    pfx: &[u8],
    w: bool,
    force_rex: bool,
    opc: &[u8],
    reg: u8,
    rm: Raw,
) -> Result<(), Error> {
    let (x, b) = match rm {
        Raw::R(r) => (0, r >> 3),
        Raw::M(m) => {
            if let Some((i, s)) = m.index {
                if i == Reg::RSP {
                    return Err(Error("RSP cannot be an index register"));
                }
                if !matches!(s, 1 | 2 | 4 | 8) {
                    return Err(Error("scale must be 1, 2, 4 or 8"));
                }
            }
            (
                m.index.map_or(0, |(i, _)| i.0 >> 3),
                m.base.map_or(0, |r| r.0 >> 3),
            )
        }
    };
    out.extend_from_slice(pfx);
    let rex = 0x40 | (w as u8) << 3 | (reg >> 3 & 1) << 2 | x << 1 | b;
    if rex != 0x40 || force_rex {
        out.push(rex);
    }
    out.extend_from_slice(opc);
    let modrm = |md: u8, rm: u8| md << 6 | (reg & 7) << 3 | (rm & 7);
    match rm {
        Raw::R(r) => out.push(modrm(3, r)),
        Raw::M(m) => {
            let scale = |s: u8| s.trailing_zeros() as u8;
            let sib = |s: u8, i: u8, b: u8| scale(s) << 6 | (i & 7) << 3 | (b & 7);
            let (idx, s) = m.index.map_or((4, 1), |(i, s)| (i.0, s));
            match m.base {
                // No base: mod=00 rm=100, SIB base=101 means disp32 only.
                None => {
                    out.push(modrm(0, 4));
                    out.push(sib(s, idx, 5));
                    out.extend_from_slice(&m.disp.to_le_bytes());
                }
                Some(base) => {
                    // RBP/R13 with mod=00 would mean RIP/disp32, so they need a disp8 of 0.
                    let md = if m.disp == 0 && base.0 & 7 != 5 {
                        0
                    } else if i8::try_from(m.disp).is_ok() {
                        1
                    } else {
                        2
                    };
                    // RSP/R12 as rm=100 would mean "SIB follows", so they always need a SIB.
                    if m.index.is_some() || base.0 & 7 == 4 {
                        out.push(modrm(md, 4));
                        out.push(sib(s, idx, base.0));
                    } else {
                        out.push(modrm(md, base.0));
                    }
                    match md {
                        1 => out.push(m.disp as u8),
                        2 => out.extend_from_slice(&m.disp.to_le_bytes()),
                        _ => {}
                    }
                }
            }
        }
    }
    Ok(())
}

/// A general-purpose op: picks the 8-bit opcode or the full-size one
/// (`opc8` with its last byte +1), the 66 prefix and REX.W from `w`.
/// `reg` is `Ok(register)` or `Err(extension digit)`.
fn gp(
    out: &mut Vec<u8>,
    lock: bool,
    w: Width,
    opc8: &[u8],
    reg: Result<Reg, u8>,
    rm: Raw,
) -> Result<(), Error> {
    let mut pfx = Vec::new();
    if w == Width::B16 {
        pfx.push(0x66);
    }
    if lock {
        pfx.push(0xF0);
    }
    let mut opc = opc8.to_vec();
    if w != Width::B8 {
        *opc.last_mut().unwrap() += 1;
    }
    let low = |n: u8| (4..8).contains(&n);
    let force =
        w == Width::B8 && (matches!(reg, Ok(r) if low(r.0)) || matches!(rm, Raw::R(r) if low(r)));
    let field = match reg {
        Ok(r) => r.0,
        Err(d) => d,
    };
    emit(out, &pfx, w == Width::B64, force, &opc, field, rm)
}

fn imm(out: &mut Vec<u8>, w: Width, v: i32) -> Result<(), Error> {
    match w {
        Width::B8 if (-128..=255).contains(&v) => out.push(v as u8),
        Width::B16 if (-32768..=65535).contains(&v) => {
            out.extend_from_slice(&(v as u16).to_le_bytes())
        }
        Width::B32 | Width::B64 => out.extend_from_slice(&v.to_le_bytes()),
        _ => return Err(Error("immediate does not fit the operand width")),
    }
    Ok(())
}

fn sse_pfx(fp: Fp) -> u8 {
    match fp {
        Fp::F64 => 0xF2,
        Fp::F32 => 0xF3,
    }
}

fn int_w(w: Width) -> Result<bool, Error> {
    match w {
        Width::B32 => Ok(false),
        Width::B64 => Ok(true),
        _ => Err(Error("integer operand must be 32 or 64 bits")),
    }
}

/// Appends the machine code for `inst` to `out`. On error `out` may hold a
/// partial instruction.
pub fn encode(inst: &Inst, out: &mut Vec<u8>) -> Result<(), Error> {
    use Inst::*;
    match *inst {
        Mov { w, ref dst, src } => gp(out, false, w, &[0x88], Ok(src), gp_rm(dst)),
        Load { w, dst, ref src } => gp(out, false, w, &[0x8A], Ok(dst), Raw::M(src)),
        MovImm { w, ref dst, imm: v } => {
            gp(out, false, w, &[0xC6], Err(0), gp_rm(dst))?;
            imm(out, w, v)
        }
        MovAbs { dst, imm } => {
            out.extend_from_slice(&[0x48 | dst.0 >> 3, 0xB8 + (dst.0 & 7)]);
            out.extend_from_slice(&imm.to_le_bytes());
            Ok(())
        }
        Movzx {
            w,
            dst,
            src_w,
            ref src,
        }
        | Movsx {
            w,
            dst,
            src_w,
            ref src,
        } if src_w == Width::B32 => {
            if !matches!(inst, Movsx { .. }) || w != Width::B64 {
                return Err(Error("a 32-bit source extends only by movsxd to 64 bits"));
            }
            emit(out, &[], true, false, &[0x63], dst.0, gp_rm(src))
        }
        Movzx {
            w,
            dst,
            src_w,
            ref src,
        }
        | Movsx {
            w,
            dst,
            src_w,
            ref src,
        } => {
            let order = |w: Width| w as u8;
            if src_w == Width::B64 || w == Width::B8 || order(src_w) >= order(w) {
                return Err(Error("extension must widen an 8- or 16-bit source"));
            }
            let base = if matches!(inst, Movzx { .. }) {
                0xB6
            } else {
                0xBE
            };
            let op = base + (src_w == Width::B16) as u8;
            let pfx: &[u8] = if w == Width::B16 { &[0x66] } else { &[] };
            let force = src_w == Width::B8 && matches!(src, Rm::Reg(r) if (4..8).contains(&r.0));
            emit(
                out,
                pfx,
                w == Width::B64,
                force,
                &[0x0F, op],
                dst.0,
                gp_rm(src),
            )
        }
        Lea { dst, ref src } => emit(out, &[], true, false, &[0x8D], dst.0, Raw::M(src)),
        Alu {
            op,
            w,
            ref dst,
            src,
        } => gp(out, false, w, &[op as u8 * 8], Ok(src), gp_rm(dst)),
        AluLoad {
            op,
            w,
            dst,
            ref src,
        } => gp(out, false, w, &[op as u8 * 8 + 2], Ok(dst), Raw::M(src)),
        AluImm {
            op,
            w,
            ref dst,
            imm: v,
        } => {
            if w != Width::B8 && i8::try_from(v).is_ok() {
                // 83 /d ib: the sign-extended short form. `gp` turns 82 into 83.
                gp(out, false, w, &[0x82], Err(op as u8), gp_rm(dst))?;
                out.push(v as u8);
                Ok(())
            } else {
                gp(out, false, w, &[0x80], Err(op as u8), gp_rm(dst))?;
                imm(out, w, v)
            }
        }
        Test { w, ref dst, src } => gp(out, false, w, &[0x84], Ok(src), gp_rm(dst)),
        Imul { w, dst, ref src } => {
            if w == Width::B8 {
                return Err(Error("imul has no 8-bit two-operand form"));
            }
            // 0F AF: `gp` would bump AE to AF for non-byte widths.
            gp(out, false, w, &[0x0F, 0xAE], Ok(dst), gp_rm(src))
        }
        Unary { op, w, ref dst } => gp(out, false, w, &[0xF6], Err(op as u8), gp_rm(dst)),
        Cdq => {
            out.push(0x99);
            Ok(())
        }
        Cqo => {
            out.extend_from_slice(&[0x48, 0x99]);
            Ok(())
        }
        Shift { op, w, ref dst } => gp(out, false, w, &[0xD2], Err(op as u8), gp_rm(dst)),
        Setcc { cc, ref dst } => {
            let force = matches!(dst, Rm::Reg(r) if (4..8).contains(&r.0));
            emit(
                out,
                &[],
                false,
                force,
                &[0x0F, 0x90 + cc as u8],
                0,
                gp_rm(dst),
            )
        }
        Jcc { cc, rel } => rel32(out, &[0x0F, 0x80 + cc as u8], rel),
        Jmp { rel } => rel32(out, &[0xE9], rel),
        Call { rel } => rel32(out, &[0xE8], rel),
        CallInd { ref target } => emit(out, &[], false, false, &[0xFF], 2, gp_rm(target)),
        Ret => {
            out.push(0xC3);
            Ok(())
        }
        Push(r) | Pop(r) => {
            if r.0 >= 8 {
                out.push(0x41);
            }
            let base = if matches!(inst, Push(_)) { 0x50 } else { 0x58 };
            out.push(base + (r.0 & 7));
            Ok(())
        }
        LockXadd { w, ref dst, src } => gp(out, true, w, &[0x0F, 0xC0], Ok(src), Raw::M(dst)),
        LockCmpxchg { w, ref dst, src } => gp(out, true, w, &[0x0F, 0xB0], Ok(src), Raw::M(dst)),
        Mfence => {
            out.extend_from_slice(&[0x0F, 0xAE, 0xF0]);
            Ok(())
        }
        SseMov { fp, dst, ref src } => emit(
            out,
            &[sse_pfx(fp)],
            false,
            false,
            &[0x0F, 0x10],
            dst.0,
            x_rm(src),
        ),
        SseStore { fp, ref dst, src } => emit(
            out,
            &[sse_pfx(fp)],
            false,
            false,
            &[0x0F, 0x11],
            src.0,
            Raw::M(dst),
        ),
        SseArith {
            op,
            fp,
            dst,
            ref src,
        } => emit(
            out,
            &[sse_pfx(fp)],
            false,
            false,
            &[0x0F, op as u8],
            dst.0,
            x_rm(src),
        ),
        Ucomis { fp, a, ref b } => {
            let pfx: &[u8] = if fp == Fp::F64 { &[0x66] } else { &[] };
            emit(out, pfx, false, false, &[0x0F, 0x2E], a.0, x_rm(b))
        }
        Cvtsi2s {
            fp,
            w,
            dst,
            ref src,
        } => {
            let w = int_w(w)?;
            emit(
                out,
                &[sse_pfx(fp)],
                w,
                false,
                &[0x0F, 0x2A],
                dst.0,
                gp_rm(src),
            )
        }
        Cvtts2si {
            fp,
            w,
            dst,
            ref src,
        } => {
            let w = int_w(w)?;
            emit(
                out,
                &[sse_pfx(fp)],
                w,
                false,
                &[0x0F, 0x2C],
                dst.0,
                x_rm(src),
            )
        }
        Cvts2s { from, dst, ref src } => emit(
            out,
            &[sse_pfx(from)],
            false,
            false,
            &[0x0F, 0x5A],
            dst.0,
            x_rm(src),
        ),
        Syscall => {
            out.extend_from_slice(&[0x0F, 0x05]);
            Ok(())
        }
        Ud2 => {
            out.extend_from_slice(&[0x0F, 0x0B]);
            Ok(())
        }
    }
}

fn rel32(out: &mut Vec<u8>, opc: &[u8], rel: i32) -> Result<(), Error> {
    out.extend_from_slice(opc);
    out.extend_from_slice(&rel.to_le_bytes());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use Width::*;

    fn x(n: u8) -> Xmm {
        Xmm::new(n).unwrap()
    }
    fn r(r: Reg) -> Rm {
        Rm::Reg(r)
    }
    fn m(base: Reg, disp: i32) -> Rm {
        Rm::Mem(Mem::at(base, disp))
    }
    fn sib(base: Option<Reg>, i: Reg, s: u8, disp: i32) -> Mem {
        Mem {
            base,
            index: Some((i, s)),
            disp,
        }
    }
    fn enc(i: Inst) -> Result<Vec<u8>, Error> {
        let mut v = Vec::new();
        encode(&i, &mut v).map(|_| v)
    }

    /// Expected bytes come from the Intel SDM and were cross-checked with
    /// `clang -c -arch x86_64` (Intel syntax in each comment).
    #[test]
    fn sdm_encodings() {
        use Reg as G;
        let abs = Mem {
            base: None,
            index: None,
            disp: 0x1000_0000,
        };
        let cases: Vec<(Inst, &[u8])> = vec![
            // mov rbx, rax
            (
                Inst::Mov {
                    w: B64,
                    dst: r(G::RBX),
                    src: G::RAX,
                },
                &[0x48, 0x89, 0xC3],
            ),
            // mov r12, r13
            (
                Inst::Mov {
                    w: B64,
                    dst: r(G::R12),
                    src: G::R13,
                },
                &[0x4D, 0x89, 0xEC],
            ),
            // mov [rsp], eax: RSP base needs a SIB
            (
                Inst::Mov {
                    w: B32,
                    dst: m(G::RSP, 0),
                    src: G::RAX,
                },
                &[0x89, 0x04, 0x24],
            ),
            // mov [rbp], rax: RBP base needs disp8 0
            (
                Inst::Mov {
                    w: B64,
                    dst: m(G::RBP, 0),
                    src: G::RAX,
                },
                &[0x48, 0x89, 0x45, 0x00],
            ),
            // mov [r12], rax
            (
                Inst::Mov {
                    w: B64,
                    dst: m(G::R12, 0),
                    src: G::RAX,
                },
                &[0x49, 0x89, 0x04, 0x24],
            ),
            // mov [r13], rax
            (
                Inst::Mov {
                    w: B64,
                    dst: m(G::R13, 0),
                    src: G::RAX,
                },
                &[0x49, 0x89, 0x45, 0x00],
            ),
            // mov [rsp+8], rdi
            (
                Inst::Mov {
                    w: B64,
                    dst: m(G::RSP, 8),
                    src: G::RDI,
                },
                &[0x48, 0x89, 0x7C, 0x24, 0x08],
            ),
            // mov rax, [rbx + rcx*8 + 0x12345]
            (
                Inst::Load {
                    w: B64,
                    dst: G::RAX,
                    src: sib(Some(G::RBX), G::RCX, 8, 0x12345),
                },
                &[0x48, 0x8B, 0x84, 0xCB, 0x45, 0x23, 0x01, 0x00],
            ),
            // mov rax, [r13 + r12*4]: R12 is a valid index, R13 base needs disp8
            (
                Inst::Load {
                    w: B64,
                    dst: G::RAX,
                    src: sib(Some(G::R13), G::R12, 4, 0),
                },
                &[0x4B, 0x8B, 0x44, 0xA5, 0x00],
            ),
            // mov eax, [rbp-4]
            (
                Inst::Load {
                    w: B32,
                    dst: G::RAX,
                    src: Mem::at(G::RBP, -4),
                },
                &[0x8B, 0x45, 0xFC],
            ),
            // mov ecx, [0x10000000]
            (
                Inst::Load {
                    w: B32,
                    dst: G::RCX,
                    src: abs,
                },
                &[0x8B, 0x0C, 0x25, 0, 0, 0, 0x10],
            ),
            // mov rdx, [rsi*2 + 0x40]
            (
                Inst::Load {
                    w: B64,
                    dst: G::RDX,
                    src: sib(None, G::RSI, 2, 0x40),
                },
                &[0x48, 0x8B, 0x14, 0x75, 0x40, 0, 0, 0],
            ),
            // mov [rdi], sil: empty REX selects SIL, not DH
            (
                Inst::Mov {
                    w: B8,
                    dst: m(G::RDI, 0),
                    src: G::RSI,
                },
                &[0x40, 0x88, 0x37],
            ),
            // mov dil, al
            (
                Inst::Mov {
                    w: B8,
                    dst: r(G::RDI),
                    src: G::RAX,
                },
                &[0x40, 0x88, 0xC7],
            ),
            // mov bl, al: no REX needed
            (
                Inst::Mov {
                    w: B8,
                    dst: r(G::RBX),
                    src: G::RAX,
                },
                &[0x88, 0xC3],
            ),
            // mov [rax], cx
            (
                Inst::Mov {
                    w: B16,
                    dst: m(G::RAX, 0),
                    src: G::RCX,
                },
                &[0x66, 0x89, 0x08],
            ),
            // mov qword [rax], -1
            (
                Inst::MovImm {
                    w: B64,
                    dst: m(G::RAX, 0),
                    imm: -1,
                },
                &[0x48, 0xC7, 0x00, 0xFF, 0xFF, 0xFF, 0xFF],
            ),
            // mov byte [rax], 0x7f
            (
                Inst::MovImm {
                    w: B8,
                    dst: m(G::RAX, 0),
                    imm: 0x7F,
                },
                &[0xC6, 0x00, 0x7F],
            ),
            // mov word [rax], 0x1234
            (
                Inst::MovImm {
                    w: B16,
                    dst: m(G::RAX, 0),
                    imm: 0x1234,
                },
                &[0x66, 0xC7, 0x00, 0x34, 0x12],
            ),
            // mov r15d, 42 (C7 /0 form)
            (
                Inst::MovImm {
                    w: B32,
                    dst: r(G::R15),
                    imm: 42,
                },
                &[0x41, 0xC7, 0xC7, 42, 0, 0, 0],
            ),
            // movabs r9, 0x1122334455667788
            (
                Inst::MovAbs {
                    dst: G::R9,
                    imm: 0x1122_3344_5566_7788,
                },
                &[0x49, 0xB9, 0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11],
            ),
            // movzx eax, sil
            (
                Inst::Movzx {
                    w: B32,
                    dst: G::RAX,
                    src_w: B8,
                    src: r(G::RSI),
                },
                &[0x40, 0x0F, 0xB6, 0xC6],
            ),
            // movzx rax, word [rdi]
            (
                Inst::Movzx {
                    w: B64,
                    dst: G::RAX,
                    src_w: B16,
                    src: m(G::RDI, 0),
                },
                &[0x48, 0x0F, 0xB7, 0x07],
            ),
            // movsx r8, byte [r9]
            (
                Inst::Movsx {
                    w: B64,
                    dst: G::R8,
                    src_w: B8,
                    src: m(G::R9, 0),
                },
                &[0x4D, 0x0F, 0xBE, 0x01],
            ),
            // movsxd rax, dword [rbx]
            (
                Inst::Movsx {
                    w: B64,
                    dst: G::RAX,
                    src_w: B32,
                    src: m(G::RBX, 0),
                },
                &[0x48, 0x63, 0x03],
            ),
            // movsx ax, cl
            (
                Inst::Movsx {
                    w: B16,
                    dst: G::RAX,
                    src_w: B8,
                    src: r(G::RCX),
                },
                &[0x66, 0x0F, 0xBE, 0xC1],
            ),
            // lea rsi, [r12 + r13*2 + 16]
            (
                Inst::Lea {
                    dst: G::RSI,
                    src: sib(Some(G::R12), G::R13, 2, 16),
                },
                &[0x4B, 0x8D, 0x74, 0x6C, 0x10],
            ),
            // lea rax, [rsp + 0x100]: disp32 with SIB
            (
                Inst::Lea {
                    dst: G::RAX,
                    src: Mem::at(G::RSP, 0x100),
                },
                &[0x48, 0x8D, 0x84, 0x24, 0, 1, 0, 0],
            ),
            // add rax, rbx
            (
                Inst::Alu {
                    op: AluOp::Add,
                    w: B64,
                    dst: r(G::RAX),
                    src: G::RBX,
                },
                &[0x48, 0x01, 0xD8],
            ),
            // sub [rsp+16], rcx
            (
                Inst::Alu {
                    op: AluOp::Sub,
                    w: B64,
                    dst: m(G::RSP, 16),
                    src: G::RCX,
                },
                &[0x48, 0x29, 0x4C, 0x24, 0x10],
            ),
            // add eax, [rdx]
            (
                Inst::AluLoad {
                    op: AluOp::Add,
                    w: B32,
                    dst: G::RAX,
                    src: Mem::at(G::RDX, 0),
                },
                &[0x03, 0x02],
            ),
            // cmp rax, 1: 83 short form
            (
                Inst::AluImm {
                    op: AluOp::Cmp,
                    w: B64,
                    dst: r(G::RAX),
                    imm: 1,
                },
                &[0x48, 0x83, 0xF8, 0x01],
            ),
            // and ecx, 0x1000: 81 form
            (
                Inst::AluImm {
                    op: AluOp::And,
                    w: B32,
                    dst: r(G::RCX),
                    imm: 0x1000,
                },
                &[0x81, 0xE1, 0x00, 0x10, 0, 0],
            ),
            // xor r10d, r10d
            (
                Inst::Alu {
                    op: AluOp::Xor,
                    w: B32,
                    dst: r(G::R10),
                    src: G::R10,
                },
                &[0x45, 0x31, 0xD2],
            ),
            // or byte [rax], 0x80
            (
                Inst::AluImm {
                    op: AluOp::Or,
                    w: B8,
                    dst: m(G::RAX, 0),
                    imm: 0x80,
                },
                &[0x80, 0x08, 0x80],
            ),
            // add cx, 1000
            (
                Inst::AluImm {
                    op: AluOp::Add,
                    w: B16,
                    dst: r(G::RCX),
                    imm: 1000,
                },
                &[0x66, 0x81, 0xC1, 0xE8, 0x03],
            ),
            // test rdi, rdi
            (
                Inst::Test {
                    w: B64,
                    dst: r(G::RDI),
                    src: G::RDI,
                },
                &[0x48, 0x85, 0xFF],
            ),
            // test al, al
            (
                Inst::Test {
                    w: B8,
                    dst: r(G::RAX),
                    src: G::RAX,
                },
                &[0x84, 0xC0],
            ),
            // imul rax, [rbp-8]
            (
                Inst::Imul {
                    w: B64,
                    dst: G::RAX,
                    src: m(G::RBP, -8),
                },
                &[0x48, 0x0F, 0xAF, 0x45, 0xF8],
            ),
            // imul r11d, ecx
            (
                Inst::Imul {
                    w: B32,
                    dst: G::R11,
                    src: r(G::RCX),
                },
                &[0x44, 0x0F, 0xAF, 0xD9],
            ),
            // idiv rcx / div r8 / neg rax / not byte [rax] / mul rbx
            (
                Inst::Unary {
                    op: UnOp::Idiv,
                    w: B64,
                    dst: r(G::RCX),
                },
                &[0x48, 0xF7, 0xF9],
            ),
            (
                Inst::Unary {
                    op: UnOp::Div,
                    w: B64,
                    dst: r(G::R8),
                },
                &[0x49, 0xF7, 0xF0],
            ),
            (
                Inst::Unary {
                    op: UnOp::Neg,
                    w: B64,
                    dst: r(G::RAX),
                },
                &[0x48, 0xF7, 0xD8],
            ),
            (
                Inst::Unary {
                    op: UnOp::Not,
                    w: B8,
                    dst: m(G::RAX, 0),
                },
                &[0xF6, 0x10],
            ),
            (
                Inst::Unary {
                    op: UnOp::Mul,
                    w: B64,
                    dst: r(G::RBX),
                },
                &[0x48, 0xF7, 0xE3],
            ),
            (Inst::Cqo, &[0x48, 0x99]),
            (Inst::Cdq, &[0x99]),
            // shl rax, cl / sar r9d, cl / shr byte [rsi], cl
            (
                Inst::Shift {
                    op: ShiftOp::Shl,
                    w: B64,
                    dst: r(G::RAX),
                },
                &[0x48, 0xD3, 0xE0],
            ),
            (
                Inst::Shift {
                    op: ShiftOp::Sar,
                    w: B32,
                    dst: r(G::R9),
                },
                &[0x41, 0xD3, 0xF9],
            ),
            (
                Inst::Shift {
                    op: ShiftOp::Shr,
                    w: B8,
                    dst: m(G::RSI, 0),
                },
                &[0xD2, 0x2E],
            ),
            // sete al / setl sil / setne r8b
            (
                Inst::Setcc {
                    cc: Cc::E,
                    dst: r(G::RAX),
                },
                &[0x0F, 0x94, 0xC0],
            ),
            (
                Inst::Setcc {
                    cc: Cc::L,
                    dst: r(G::RSI),
                },
                &[0x40, 0x0F, 0x9C, 0xC6],
            ),
            (
                Inst::Setcc {
                    cc: Cc::Ne,
                    dst: r(G::R8),
                },
                &[0x41, 0x0F, 0x95, 0xC0],
            ),
            // jcc/jmp/call rel32
            (
                Inst::Jcc { cc: Cc::E, rel: -6 },
                &[0x0F, 0x84, 0xFA, 0xFF, 0xFF, 0xFF],
            ),
            (Inst::Jmp { rel: 0x100 }, &[0xE9, 0, 1, 0, 0]),
            (Inst::Call { rel: 0 }, &[0xE8, 0, 0, 0, 0]),
            // call rax / call [r11]
            (Inst::CallInd { target: r(G::RAX) }, &[0xFF, 0xD0]),
            (
                Inst::CallInd {
                    target: m(G::R11, 0),
                },
                &[0x41, 0xFF, 0x13],
            ),
            (Inst::Ret, &[0xC3]),
            (Inst::Push(G::RBP), &[0x55]),
            (Inst::Push(G::R12), &[0x41, 0x54]),
            (Inst::Pop(G::R15), &[0x41, 0x5F]),
            // lock xadd [rdi], rax
            (
                Inst::LockXadd {
                    w: B64,
                    dst: Mem::at(G::RDI, 0),
                    src: G::RAX,
                },
                &[0xF0, 0x48, 0x0F, 0xC1, 0x07],
            ),
            // lock cmpxchg [r8+4], ecx
            (
                Inst::LockCmpxchg {
                    w: B32,
                    dst: Mem::at(G::R8, 4),
                    src: G::RCX,
                },
                &[0xF0, 0x41, 0x0F, 0xB1, 0x48, 0x04],
            ),
            // lock xadd word [rax], cx
            (
                Inst::LockXadd {
                    w: B16,
                    dst: Mem::at(G::RAX, 0),
                    src: G::RCX,
                },
                &[0x66, 0xF0, 0x0F, 0xC1, 0x08],
            ),
            (Inst::Mfence, &[0x0F, 0xAE, 0xF0]),
            // movsd xmm0, [rsp+8]
            (
                Inst::SseMov {
                    fp: Fp::F64,
                    dst: x(0),
                    src: XRm::Mem(Mem::at(G::RSP, 8)),
                },
                &[0xF2, 0x0F, 0x10, 0x44, 0x24, 0x08],
            ),
            // movsd [rbp-16], xmm9: mandatory prefix comes before REX
            (
                Inst::SseStore {
                    fp: Fp::F64,
                    dst: Mem::at(G::RBP, -16),
                    src: x(9),
                },
                &[0xF2, 0x44, 0x0F, 0x11, 0x4D, 0xF0],
            ),
            // movss xmm1, xmm2
            (
                Inst::SseMov {
                    fp: Fp::F32,
                    dst: x(1),
                    src: XRm::Xmm(x(2)),
                },
                &[0xF3, 0x0F, 0x10, 0xCA],
            ),
            // addsd xmm0, xmm1
            (
                Inst::SseArith {
                    op: SseOp::Add,
                    fp: Fp::F64,
                    dst: x(0),
                    src: XRm::Xmm(x(1)),
                },
                &[0xF2, 0x0F, 0x58, 0xC1],
            ),
            // subss xmm8, [rax]
            (
                Inst::SseArith {
                    op: SseOp::Sub,
                    fp: Fp::F32,
                    dst: x(8),
                    src: XRm::Mem(Mem::at(G::RAX, 0)),
                },
                &[0xF3, 0x44, 0x0F, 0x5C, 0x00],
            ),
            // mulsd xmm15, xmm14
            (
                Inst::SseArith {
                    op: SseOp::Mul,
                    fp: Fp::F64,
                    dst: x(15),
                    src: XRm::Xmm(x(14)),
                },
                &[0xF2, 0x45, 0x0F, 0x59, 0xFE],
            ),
            // divsd xmm2, xmm3
            (
                Inst::SseArith {
                    op: SseOp::Div,
                    fp: Fp::F64,
                    dst: x(2),
                    src: XRm::Xmm(x(3)),
                },
                &[0xF2, 0x0F, 0x5E, 0xD3],
            ),
            // ucomisd xmm0, xmm1 / ucomiss xmm9, xmm0
            (
                Inst::Ucomis {
                    fp: Fp::F64,
                    a: x(0),
                    b: XRm::Xmm(x(1)),
                },
                &[0x66, 0x0F, 0x2E, 0xC1],
            ),
            (
                Inst::Ucomis {
                    fp: Fp::F32,
                    a: x(9),
                    b: XRm::Xmm(x(0)),
                },
                &[0x44, 0x0F, 0x2E, 0xC8],
            ),
            // cvtsi2sd xmm0, rax / cvtsi2sd xmm1, dword [rdi]
            (
                Inst::Cvtsi2s {
                    fp: Fp::F64,
                    w: B64,
                    dst: x(0),
                    src: r(G::RAX),
                },
                &[0xF2, 0x48, 0x0F, 0x2A, 0xC0],
            ),
            (
                Inst::Cvtsi2s {
                    fp: Fp::F64,
                    w: B32,
                    dst: x(1),
                    src: m(G::RDI, 0),
                },
                &[0xF2, 0x0F, 0x2A, 0x0F],
            ),
            // cvttsd2si rax, xmm0 / cvttsd2si r10d, xmm11
            (
                Inst::Cvtts2si {
                    fp: Fp::F64,
                    w: B64,
                    dst: G::RAX,
                    src: XRm::Xmm(x(0)),
                },
                &[0xF2, 0x48, 0x0F, 0x2C, 0xC0],
            ),
            (
                Inst::Cvtts2si {
                    fp: Fp::F64,
                    w: B32,
                    dst: G::R10,
                    src: XRm::Xmm(x(11)),
                },
                &[0xF2, 0x45, 0x0F, 0x2C, 0xD3],
            ),
            // cvtss2sd xmm0, xmm1 / cvtsd2ss xmm9, qword [rbp-8]
            (
                Inst::Cvts2s {
                    from: Fp::F32,
                    dst: x(0),
                    src: XRm::Xmm(x(1)),
                },
                &[0xF3, 0x0F, 0x5A, 0xC1],
            ),
            (
                Inst::Cvts2s {
                    from: Fp::F64,
                    dst: x(9),
                    src: XRm::Mem(Mem::at(G::RBP, -8)),
                },
                &[0xF2, 0x44, 0x0F, 0x5A, 0x4D, 0xF8],
            ),
            (Inst::Syscall, &[0x0F, 0x05]),
            (Inst::Ud2, &[0x0F, 0x0B]),
        ];
        for (inst, want) in cases {
            assert_eq!(enc(inst).unwrap(), want, "{inst:?}");
        }
    }

    #[test]
    fn rejects_invalid_operands() {
        use Reg as G;
        let bad = [
            Inst::Load {
                w: B64,
                dst: G::RAX,
                src: sib(Some(G::RBX), G::RSP, 1, 0),
            },
            Inst::Load {
                w: B64,
                dst: G::RAX,
                src: sib(Some(G::RBX), G::RCX, 3, 0),
            },
            Inst::MovImm {
                w: B8,
                dst: r(G::RAX),
                imm: 256,
            },
            Inst::MovImm {
                w: B16,
                dst: r(G::RAX),
                imm: -32769,
            },
            Inst::AluImm {
                op: AluOp::Add,
                w: B8,
                dst: r(G::RAX),
                imm: -129,
            },
            Inst::Imul {
                w: B8,
                dst: G::RAX,
                src: r(G::RCX),
            },
            Inst::Movzx {
                w: B64,
                dst: G::RAX,
                src_w: B32,
                src: r(G::RCX),
            },
            Inst::Movsx {
                w: B32,
                dst: G::RAX,
                src_w: B32,
                src: r(G::RCX),
            },
            Inst::Movzx {
                w: B16,
                dst: G::RAX,
                src_w: B16,
                src: r(G::RCX),
            },
            Inst::Movsx {
                w: B8,
                dst: G::RAX,
                src_w: B8,
                src: r(G::RCX),
            },
            Inst::Cvtsi2s {
                fp: Fp::F64,
                w: B16,
                dst: x(0),
                src: r(G::RAX),
            },
            Inst::Cvtts2si {
                fp: Fp::F64,
                w: B8,
                dst: G::RAX,
                src: XRm::Xmm(x(0)),
            },
        ];
        for inst in bad {
            assert!(enc(inst).is_err(), "{inst:?}");
        }
        assert_eq!(Reg::new(16), None);
        assert_eq!(Xmm::new(16), None);
    }
}
