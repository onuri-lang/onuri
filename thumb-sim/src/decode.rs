//! Thumb-2 decoder for the ARMv7-M subset (ARMv7-M ARM, DDI 0403E, A5 and A7).
//!
//! Anything outside the subset decodes to [`DecodeError`], and so do these
//! UNPREDICTABLE forms: PC or SP where an encoding forbids them (MUL, SDIV,
//! UDIV, MOVW/MOVT, register shifts, register offsets, ADD/SUB with
//! `rd = SP` and `rn != SP`), writeback onto the transfer register, empty or
//! SP-containing register lists, LDREX/STREX field misuse and zero
//! ThumbExpandImm patterns. Other UNPREDICTABLE forms may decode as their
//! nearest defined behaviour. The decoder never panics.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AluOp {
    And,
    Eor,
    Orr,
    Orn,
    Bic,
    Mov,
    Mvn,
    Add,
    Adc,
    Sub,
    Sbc,
    Rsb,
    Tst,
    Teq,
    Cmp,
    Cmn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shift {
    Lsl,
    Lsr,
    Asr,
    Ror,
    Rrx,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op2 {
    /// Immediate. `carry` is ThumbExpandImm's carry out when it rotated.
    Imm { value: u32, carry: Option<bool> },
    /// Register shifted by a constant (DecodeImmShift already applied).
    Reg { rm: u8, shift: Shift, amount: u8 },
    /// Register shifted by the low byte of register `rs`.
    RegReg { rm: u8, shift: Shift, rs: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offset {
    Imm(u32),
    Reg { rm: u8, lsl: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Insn {
    /// Data processing. `rd` is unused by TST/TEQ/CMP/CMN, `rn` by MOV/MVN.
    /// MOVW, the LSL/LSR/ASR forms and NEG all land here.
    Alu {
        op: AluOp,
        s: bool,
        rd: u8,
        rn: u8,
        op2: Op2,
    },
    Movt {
        rd: u8,
        imm: u16,
    },
    /// ADR: `rd = Align(PC, 4) + imm`.
    Adr {
        rd: u8,
        imm: u32,
    },
    /// MULS (16-bit) sets N and Z only; MUL.W sets nothing.
    Mul {
        s: bool,
        rd: u8,
        rn: u8,
        rm: u8,
    },
    /// UMULL/SMULL: `rdhi:rdlo = rn * rm` (64-bit product).
    MulLong {
        signed: bool,
        rdlo: u8,
        rdhi: u8,
        rn: u8,
        rm: u8,
    },
    Div {
        signed: bool,
        rd: u8,
        rn: u8,
        rm: u8,
    },
    /// `cond` 14 is unconditional. Target is `PC + 4 + offset`.
    B {
        cond: u8,
        offset: i32,
    },
    Bl {
        offset: i32,
    },
    Bx {
        rm: u8,
    },
    Blx {
        rm: u8,
    },
    /// Single load/store. `rn` 15 means a literal (base `Align(PC, 4)`).
    Mem {
        load: bool,
        size: u8,
        signed: bool,
        rt: u8,
        rn: u8,
        offset: Offset,
        index: bool,
        add: bool,
        wback: bool,
    },
    Ldrex {
        rt: u8,
        rn: u8,
        imm: u32,
    },
    Strex {
        rd: u8,
        rt: u8,
        rn: u8,
        imm: u32,
    },
    Push {
        regs: u16,
    },
    Pop {
        regs: u16,
    },
    /// DMB, DSB or ISB: a no-op on a single in-order core.
    Barrier,
    Cps {
        disable: bool,
    },
    MrsPrimask {
        rd: u8,
    },
    MsrPrimask {
        rn: u8,
    },
    Udf {
        imm: u16,
    },
    Bkpt {
        imm: u8,
    },
    Nop,
    Wfi,
}

/// An instruction outside the supported subset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeError {
    pub hw1: u16,
    pub hw2: Option<u16>,
}

/// True when `hw1` is the first halfword of a 32-bit instruction.
pub fn is_wide(hw1: u16) -> bool {
    hw1 >> 11 >= 0b11101
}

/// Decodes one instruction; `hw2` is ignored for 16-bit ones.
/// Returns the instruction and its length in bytes.
pub fn decode(hw1: u16, hw2: u16) -> Result<(Insn, u32), DecodeError> {
    if is_wide(hw1) {
        decode32(hw1 as u32, hw2 as u32)
            .map(|i| (i, 4))
            .ok_or(DecodeError {
                hw1,
                hw2: Some(hw2),
            })
    } else {
        decode16(hw1 as u32)
            .map(|i| (i, 2))
            .ok_or(DecodeError { hw1, hw2: None })
    }
}

fn f(x: u32, hi: u32, lo: u32) -> u32 {
    (x >> lo) & ((1 << (hi - lo + 1)) - 1)
}

fn r(x: u32, lo: u32) -> u8 {
    f(x, lo + 2, lo) as u8
}

fn sext(x: u32, bits: u32) -> i32 {
    ((x << (32 - bits)) as i32) >> (32 - bits)
}

fn imm(value: u32) -> Op2 {
    Op2::Imm { value, carry: None }
}

fn reg(rm: u8) -> Op2 {
    Op2::Reg {
        rm,
        shift: Shift::Lsl,
        amount: 0,
    }
}

fn alu(op: AluOp, s: bool, rd: u8, rn: u8, op2: Op2) -> Option<Insn> {
    Some(Insn::Alu { op, s, rd, rn, op2 })
}

fn mem(load: bool, size: u8, signed: bool, rt: u8, rn: u8, offset: Offset) -> Option<Insn> {
    Some(Insn::Mem {
        load,
        size,
        signed,
        rt,
        rn,
        offset,
        index: true,
        add: true,
        wback: false,
    })
}

const SHIFTS: [Shift; 4] = [Shift::Lsl, Shift::Lsr, Shift::Asr, Shift::Ror];

/// DecodeImmShift.
fn imm_shift(ty: u32, imm5: u32) -> Op2Shift {
    let n = imm5 as u8;
    match (ty, n) {
        (0, _) => (Shift::Lsl, n),
        (1, 0) => (Shift::Lsr, 32),
        (2, 0) => (Shift::Asr, 32),
        (3, 0) => (Shift::Rrx, 1),
        _ => (SHIFTS[ty as usize], n),
    }
}
type Op2Shift = (Shift, u8);

/// ThumbExpandImm_C; `None` for the UNPREDICTABLE zero patterns.
fn expand_imm(imm12: u32) -> Option<Op2> {
    let b = imm12 & 0xFF;
    if imm12 >> 10 == 0 {
        let value = match (imm12 >> 8) & 3 {
            0 => b,
            _ if b == 0 => return None,
            1 => (b << 16) | b,
            2 => (b << 24) | (b << 8),
            _ => b * 0x0101_0101,
        };
        Some(imm(value))
    } else {
        let value = (0x80 | (imm12 & 0x7F)).rotate_right(imm12 >> 7);
        Some(Op2::Imm {
            value,
            carry: Some(value >> 31 != 0),
        })
    }
}

fn decode16(x: u32) -> Option<Insn> {
    use AluOp::*;
    let imm8 = f(x, 7, 0);
    match f(x, 15, 11) {
        // LSL/LSR/ASR (immediate): MOVS with a shifted register.
        0b00000..=0b00010 => {
            let (shift, amount) = imm_shift(f(x, 12, 11), f(x, 10, 6));
            alu(
                Mov,
                true,
                r(x, 0),
                0,
                Op2::Reg {
                    rm: r(x, 3),
                    shift,
                    amount,
                },
            )
        }
        0b00011 => {
            let op = if f(x, 9, 9) == 0 { Add } else { Sub };
            let op2 = if f(x, 10, 10) == 0 {
                reg(r(x, 6))
            } else {
                imm(f(x, 8, 6))
            };
            alu(op, true, r(x, 0), r(x, 3), op2)
        }
        0b00100 => alu(Mov, true, r(x, 8), 0, imm(imm8)),
        0b00101 => alu(Cmp, true, 0, r(x, 8), imm(imm8)),
        0b00110 => alu(Add, true, r(x, 8), r(x, 8), imm(imm8)),
        0b00111 => alu(Sub, true, r(x, 8), r(x, 8), imm(imm8)),
        0b01000 if f(x, 10, 10) == 0 => {
            let (rdn, rm) = (r(x, 0), r(x, 3));
            let by_reg = |shift| {
                alu(
                    Mov,
                    true,
                    rdn,
                    0,
                    Op2::RegReg {
                        rm: rdn,
                        shift,
                        rs: rm,
                    },
                )
            };
            match f(x, 9, 6) {
                0 => alu(And, true, rdn, rdn, reg(rm)),
                1 => alu(Eor, true, rdn, rdn, reg(rm)),
                2 => by_reg(Shift::Lsl),
                3 => by_reg(Shift::Lsr),
                4 => by_reg(Shift::Asr),
                5 => alu(Adc, true, rdn, rdn, reg(rm)),
                6 => alu(Sbc, true, rdn, rdn, reg(rm)),
                7 => by_reg(Shift::Ror),
                8 => alu(Tst, true, 0, rdn, reg(rm)),
                9 => alu(Rsb, true, rdn, rm, imm(0)),
                10 => alu(Cmp, true, 0, rdn, reg(rm)),
                11 => alu(Cmn, true, 0, rdn, reg(rm)),
                12 => alu(Orr, true, rdn, rdn, reg(rm)),
                13 => Some(Insn::Mul {
                    s: true,
                    rd: rdn,
                    rn: rm,
                    rm: rdn,
                }),
                14 => alu(Bic, true, rdn, rdn, reg(rm)),
                _ => alu(Mvn, true, rdn, 0, reg(rm)),
            }
        }
        // Special data processing and branch-and-exchange (high registers).
        0b01000 => {
            let rm = f(x, 6, 3) as u8;
            let rdn = ((f(x, 7, 7) << 3) | f(x, 2, 0)) as u8;
            match f(x, 9, 8) {
                0 => alu(Add, false, rdn, rdn, reg(rm)),
                1 if rdn != 15 && rm != 15 => alu(Cmp, true, 0, rdn, reg(rm)),
                2 => alu(Mov, false, rdn, 0, reg(rm)),
                3 if f(x, 2, 0) == 0 && f(x, 7, 7) == 0 => Some(Insn::Bx { rm }),
                3 if f(x, 2, 0) == 0 && rm != 15 => Some(Insn::Blx { rm }),
                _ => None,
            }
        }
        0b01001 => mem(true, 4, false, r(x, 8), 15, Offset::Imm(imm8 * 4)),
        0b01010 | 0b01011 => {
            let (load, size, signed) = [
                (false, 4, false),
                (false, 2, false),
                (false, 1, false),
                (true, 1, true),
                (true, 4, false),
                (true, 2, false),
                (true, 1, false),
                (true, 2, true),
            ][f(x, 11, 9) as usize];
            let offset = Offset::Reg {
                rm: r(x, 6),
                lsl: 0,
            };
            mem(load, size, signed, r(x, 0), r(x, 3), offset)
        }
        op @ 0b01100..=0b10001 => {
            let (load, size) = [
                (false, 4),
                (true, 4),
                (false, 1),
                (true, 1),
                (false, 2),
                (true, 2),
            ][(op - 0b01100) as usize];
            let offset = Offset::Imm(f(x, 10, 6) * size as u32);
            mem(load, size, false, r(x, 0), r(x, 3), offset)
        }
        op @ (0b10010 | 0b10011) => mem(op & 1 == 1, 4, false, r(x, 8), 13, Offset::Imm(imm8 * 4)),
        0b10100 => Some(Insn::Adr {
            rd: r(x, 8),
            imm: imm8 * 4,
        }),
        0b10101 => alu(Add, false, r(x, 8), 13, imm(imm8 * 4)),
        0b10110 | 0b10111 => decode_misc16(x),
        0b11010 | 0b11011 => match f(x, 11, 8) {
            14 => Some(Insn::Udf { imm: imm8 as u16 }),
            15 => None, // SVC
            cond => Some(Insn::B {
                cond: cond as u8,
                offset: sext(imm8 << 1, 9),
            }),
        },
        0b11100 => Some(Insn::B {
            cond: 14,
            offset: sext(f(x, 10, 0) << 1, 12),
        }),
        _ => None,
    }
}

fn decode_misc16(x: u32) -> Option<Insn> {
    let list = f(x, 7, 0) as u16;
    match f(x, 11, 8) {
        0b0000 => {
            let op = if f(x, 7, 7) == 0 {
                AluOp::Add
            } else {
                AluOp::Sub
            };
            alu(op, false, 13, 13, imm(f(x, 6, 0) * 4))
        }
        0b0100 | 0b0101 => {
            let regs = list | (f(x, 8, 8) as u16) << 14;
            (regs != 0).then_some(Insn::Push { regs })
        }
        0b1100 | 0b1101 => {
            let regs = list | (f(x, 8, 8) as u16) << 15;
            (regs != 0).then_some(Insn::Pop { regs })
        }
        // CPSIE i / CPSID i only (A and F are not in the subset).
        0b0110 if x & 0xFFEF == 0xB662 => Some(Insn::Cps {
            disable: f(x, 4, 4) == 1,
        }),
        0b1110 => Some(Insn::Bkpt { imm: list as u8 }),
        0b1111 => match x & 0xFF {
            0x00 => Some(Insn::Nop),
            0x30 => Some(Insn::Wfi),
            _ => None, // IT, YIELD, WFE, SEV
        },
        _ => None,
    }
}

/// The data-processing op table shared by the modified-immediate and
/// shifted-register encodings (A5.3.1, A5.3.11).
fn dp32(op: u32, s: bool, rd: u8, rn: u8, op2: Op2) -> Option<Insn> {
    use AluOp::*;
    let test = rd == 15 && s;
    let op = match op {
        0 if test => Tst,
        0 => And,
        1 => Bic,
        2 if rn == 15 => Mov,
        2 => Orr,
        3 if rn == 15 => Mvn,
        3 => Orn,
        4 if test => Teq,
        4 => Eor,
        8 if test => Cmn,
        8 => Add,
        10 => Adc,
        11 => Sbc,
        13 if test => Cmp,
        13 => Sub,
        14 => Rsb,
        _ => return None,
    };
    let compare = matches!(op, Tst | Teq | Cmp | Cmn);
    if (rd == 15 && !compare)
        || (rn == 15 && !matches!(op, Mov | Mvn))
        || (matches!(op, Add | Sub) && rd == 13 && rn != 13)
    {
        return None;
    }
    alu(op, s, rd, rn, op2)
}

fn decode32(a: u32, b: u32) -> Option<Insn> {
    let rn = f(a, 3, 0) as u8;
    let rd = f(b, 11, 8) as u8;
    let rt = f(b, 15, 12) as u8;
    let rm = f(b, 3, 0) as u8;
    let s = f(a, 4, 4) == 1;
    match f(a, 15, 11) {
        0b11101 => {
            if a & 0xFFF0 == 0xE850 && f(b, 11, 8) == 0xF && rt != 15 && rn != 15 {
                return Some(Insn::Ldrex {
                    rt,
                    rn,
                    imm: f(b, 7, 0) * 4,
                });
            }
            if a & 0xFFF0 == 0xE840 && ![rd, rt, rn].contains(&15) && rd != rt && rd != rn {
                return Some(Insn::Strex {
                    rd,
                    rt,
                    rn,
                    imm: f(b, 7, 0) * 4,
                });
            }
            // PUSH.W = STMDB SP!, POP.W = LDMIA SP!. Two or more registers, no SP.
            let regs = b as u16;
            if a == 0xE92D && regs & 0xA000 == 0 && regs.count_ones() >= 2 {
                return Some(Insn::Push { regs });
            }
            if a == 0xE8BD
                && regs & 0x2000 == 0
                && regs & 0xC000 != 0xC000
                && regs.count_ones() >= 2
            {
                return Some(Insn::Pop { regs });
            }
            if a & 0xFE00 == 0xEA00 && b & 0x8000 == 0 {
                let (shift, amount) = imm_shift(f(b, 5, 4), (f(b, 14, 12) << 2) | f(b, 7, 6));
                return dp32(f(a, 8, 5), s, rd, rn, Op2::Reg { rm, shift, amount });
            }
            None
        }
        0b11110 if b & 0x8000 == 0 => {
            let imm12 = (f(a, 10, 10) << 11) | (f(b, 14, 12) << 8) | f(b, 7, 0);
            if a & 0x0200 == 0 {
                return dp32(f(a, 8, 5), s, rd, rn, expand_imm(imm12)?);
            }
            if rd == 15 {
                return None;
            }
            let imm16 = (f(a, 3, 0) << 12) | imm12;
            let sp_ok = rd != 13 || rn == 13;
            match f(a, 8, 4) {
                0b00000 if rn != 15 && sp_ok => alu(AluOp::Add, false, rd, rn, imm(imm12)),
                0b01010 if rn != 15 && sp_ok => alu(AluOp::Sub, false, rd, rn, imm(imm12)),
                0b00100 if rd != 13 => alu(AluOp::Mov, false, rd, 0, imm(imm16)),
                0b01100 if rd != 13 => Some(Insn::Movt {
                    rd,
                    imm: imm16 as u16,
                }),
                _ => None,
            }
        }
        0b11110 => decode_branch32(a, b),
        _ => {
            if a & 0xFE00 == 0xF800 {
                return decode_ldst32(a, b);
            }
            let rd = f(b, 11, 8) as u8;
            if matches!(a & 0xFFF0, 0xFB80 | 0xFBA0) && b & 0xF0 == 0 {
                let (rdlo, rdhi) = (f(b, 15, 12) as u8, rd);
                let bad = [rdlo, rdhi, rn, rm].iter().any(|&r| r >= 13);
                return (!bad && rdlo != rdhi).then_some(Insn::MulLong {
                    signed: a & 0xFFF0 == 0xFB80,
                    rdlo,
                    rdhi,
                    rn,
                    rm,
                });
            }
            if [rd, rn, rm].iter().any(|&r| r >= 13 && r != 14) || b & 0xF000 != 0xF000 {
                return None;
            }
            if a & 0xFF80 == 0xFA00 && b & 0xF0 == 0 {
                let shift = SHIFTS[f(a, 6, 5) as usize];
                return alu(
                    AluOp::Mov,
                    s,
                    rd,
                    0,
                    Op2::RegReg {
                        rm: rn,
                        shift,
                        rs: rm,
                    },
                );
            }
            let signed = match (a & 0xFFF0, b & 0xF0) {
                (0xFB00, 0) => {
                    return Some(Insn::Mul {
                        s: false,
                        rd,
                        rn,
                        rm,
                    });
                }
                (0xFB90, 0xF0) => true,
                (0xFBB0, 0xF0) => false,
                _ => return None,
            };
            Some(Insn::Div { signed, rd, rn, rm })
        }
    }
}

fn decode_branch32(a: u32, b: u32) -> Option<Insn> {
    let sign = f(a, 10, 10);
    let (j1, j2) = (f(b, 13, 13), f(b, 11, 11));
    let imm11 = f(b, 10, 0);
    // B T4 / BL: I1 = NOT(J1 EOR S), I2 = NOT(J2 EOR S).
    let long = || {
        let (i1, i2) = (1 ^ j1 ^ sign, 1 ^ j2 ^ sign);
        let x = (sign << 24) | (i1 << 23) | (i2 << 22) | (f(a, 9, 0) << 12) | (imm11 << 1);
        sext(x, 25)
    };
    match f(b, 14, 12) & 0b101 {
        0b000 if f(a, 9, 7) != 0b111 => {
            let x = (sign << 20) | (j2 << 19) | (j1 << 18) | (f(a, 5, 0) << 12) | (imm11 << 1);
            Some(Insn::B {
                cond: f(a, 9, 6) as u8,
                offset: sext(x, 21),
            })
        }
        0b000 if j1 == 1 => (a & 0xFFF0 == 0xF7F0 && b & 0xF000 == 0xA000).then_some(Insn::Udf {
            imm: ((f(a, 3, 0) << 12) | f(b, 11, 0)) as u16,
        }),
        0b000 => match (a, b) {
            (_, 0x8810) if a & 0xFFF0 == 0xF380 && a & 0xF != 15 => Some(Insn::MsrPrimask {
                rn: f(a, 3, 0) as u8,
            }),
            (0xF3AF, 0x8000) => Some(Insn::Nop),
            (0xF3AF, 0x8003) => Some(Insn::Wfi),
            (0xF3BF, _) if matches!(b & 0xFFF0, 0x8F40 | 0x8F50) || b == 0x8F6F => {
                Some(Insn::Barrier)
            }
            (0xF3EF, _) if b & 0xF0FF == 0x8010 && f(b, 11, 8) != 15 => Some(Insn::MrsPrimask {
                rd: f(b, 11, 8) as u8,
            }),
            _ => None,
        },
        0b001 => Some(Insn::B {
            cond: 14,
            offset: long(),
        }),
        0b101 => Some(Insn::Bl { offset: long() }),
        _ => None,
    }
}

fn decode_ldst32(a: u32, b: u32) -> Option<Insn> {
    let signed = f(a, 8, 8) == 1;
    let load = f(a, 4, 4) == 1;
    let rn = f(a, 3, 0) as u8;
    let rt = f(b, 15, 12) as u8;
    let size = match f(a, 6, 5) {
        0 => 1,
        1 => 2,
        2 => 4,
        _ => return None,
    };
    if (signed && (!load || size == 4)) || (rt == 15 && (size != 4 || !load)) {
        return None; // PLD/PLI hints and undefined forms
    }
    let (offset, index, add, wback) = if rn == 15 {
        if !load {
            return None;
        }
        (Offset::Imm(f(b, 11, 0)), true, f(a, 7, 7) == 1, false)
    } else if f(a, 7, 7) == 1 {
        (Offset::Imm(f(b, 11, 0)), true, true, false)
    } else if f(b, 11, 11) == 1 {
        let (p, u, w) = (f(b, 10, 10) == 1, f(b, 9, 9) == 1, f(b, 8, 8) == 1);
        if (p && u && !w) || (!p && !w) || (w && rn == rt) {
            return None; // LDRT/STRT, undefined, UNPREDICTABLE
        }
        (Offset::Imm(f(b, 7, 0)), p, u, w)
    } else if f(b, 11, 6) == 0 && !matches!(f(b, 3, 0), 13 | 15) {
        let offset = Offset::Reg {
            rm: f(b, 3, 0) as u8,
            lsl: f(b, 5, 4) as u8,
        };
        (offset, true, true, false)
    } else {
        return None;
    };
    Some(Insn::Mem {
        load,
        size,
        signed,
        rt,
        rn,
        offset,
        index,
        add,
        wback,
    })
}
