//! Hand-assembled encodings from the ARMv7-M ARM (DDI 0403E). No assembler,
//! no `cg-thumb`: the bytes here are the independent reference.

use thumb_sim::*;

const CODE: u32 = 0x100;
const SP: u32 = 0x2000_1000;
const RAM: u32 = 0x2000_0100;
const BKPT: u16 = 0xBE00;

fn put(img: &mut [u8], at: u32, v: u32) {
    img[at as usize..at as usize + 4].copy_from_slice(&v.to_le_bytes());
}

/// Flash: vector table (SP, reset = CODE, plus `vectors` as (exception
/// number, halfword index into `code`)), then `code` at CODE.
fn machine_with(cfg: Config, code: &[u16], vectors: &[(u32, usize)]) -> Machine {
    let mut img = vec![0u8; CODE as usize];
    put(&mut img, 0, SP);
    put(&mut img, 4, CODE | 1);
    for &(n, i) in vectors {
        put(&mut img, 4 * n, at(i) | 1);
    }
    img.extend(code.iter().flat_map(|h| h.to_le_bytes()));
    let mut m = Machine::new(cfg);
    m.write_bytes(cfg.code_base, &img).unwrap();
    m.reset().unwrap();
    m
}

fn machine(code: &[u16]) -> Machine {
    machine_with(Config::default(), code, &[])
}

/// Address of halfword `i` of the code.
fn at(i: usize) -> u32 {
    CODE + 2 * i as u32
}

/// Runs `code` with registers preset until it hits a BKPT.
fn exec(code: &[u16], regs: &[(usize, u32)]) -> Machine {
    let mut m = machine(code);
    for &(r, v) in regs {
        m.r[r] = v;
    }
    let stop = m.run(1000);
    assert!(matches!(stop, Stop::Breakpoint { .. }), "{stop:?}");
    m
}

fn nzcv(m: &Machine) -> [bool; 4] {
    [m.n, m.z, m.c, m.v]
}

fn imm(value: u32) -> Op2 {
    Op2::Imm { value, carry: None }
}

fn reg(rm: u8, shift: Shift, amount: u8) -> Op2 {
    Op2::Reg { rm, shift, amount }
}

fn alu(op: AluOp, s: bool, rd: u8, rn: u8, op2: Op2) -> Insn {
    Insn::Alu { op, s, rd, rn, op2 }
}

fn mem(load: bool, size: u8, signed: bool, rt: u8, rn: u8, offset: Offset) -> Insn {
    Insn::Mem {
        load,
        size,
        signed,
        rt,
        rn,
        offset,
        index: true,
        add: true,
        wback: false,
    }
}

#[test]
fn decodes_reference_encodings() {
    use AluOp::*;
    use Shift::*;
    let lsl0 = |r| reg(r, Lsl, 0);
    let cases: &[(&[u16], Insn, &str)] = &[
        (&[0x2001], alu(Mov, true, 0, 0, imm(1)), "movs r0, #1"),
        (&[0x1840], alu(Add, true, 0, 0, lsl0(1)), "adds r0, r0, r1"),
        (&[0x1A88], alu(Sub, true, 0, 1, lsl0(2)), "subs r0, r1, r2"),
        (&[0x1C48], alu(Add, true, 0, 1, imm(1)), "adds r0, r1, #1"),
        (&[0x3801], alu(Sub, true, 0, 0, imm(1)), "subs r0, #1"),
        (&[0x2800], alu(Cmp, true, 0, 0, imm(0)), "cmp r0, #0"),
        (&[0x4288], alu(Cmp, true, 0, 0, lsl0(1)), "cmp r0, r1"),
        (&[0x4580], alu(Cmp, true, 0, 8, lsl0(0)), "cmp r8, r0"),
        (&[0x4440], alu(Add, false, 0, 0, lsl0(8)), "add r0, r8"),
        (&[0x4680], alu(Mov, false, 8, 0, lsl0(0)), "mov r8, r0"),
        (&[0x4248], alu(Rsb, true, 0, 1, imm(0)), "rsbs r0, r1, #0"),
        (&[0x43C8], alu(Mvn, true, 0, 0, lsl0(1)), "mvns r0, r1"),
        (&[0x4008], alu(And, true, 0, 0, lsl0(1)), "ands r0, r1"),
        (&[0x4048], alu(Eor, true, 0, 0, lsl0(1)), "eors r0, r1"),
        (&[0x4308], alu(Orr, true, 0, 0, lsl0(1)), "orrs r0, r1"),
        (
            &[0x0048],
            alu(Mov, true, 0, 0, reg(1, Lsl, 1)),
            "lsls r0, r1, #1",
        ),
        (
            &[0x0808],
            alu(Mov, true, 0, 0, reg(1, Lsr, 32)),
            "lsrs r0, r1, #32",
        ),
        (
            &[0x1048],
            alu(Mov, true, 0, 0, reg(1, Asr, 1)),
            "asrs r0, r1, #1",
        ),
        (
            &[0x4088],
            alu(
                Mov,
                true,
                0,
                0,
                Op2::RegReg {
                    rm: 0,
                    shift: Lsl,
                    rs: 1,
                },
            ),
            "lsls r0, r1",
        ),
        (
            &[0x4348],
            Insn::Mul {
                s: true,
                rd: 0,
                rn: 1,
                rm: 0,
            },
            "muls r0, r1, r0",
        ),
        (&[0xB082], alu(Sub, false, 13, 13, imm(8)), "sub sp, #8"),
        (&[0xB002], alu(Add, false, 13, 13, imm(8)), "add sp, #8"),
        (&[0xA801], alu(Add, false, 0, 13, imm(4)), "add r0, sp, #4"),
        (&[0xA301], Insn::Adr { rd: 3, imm: 4 }, "adr r3, +4"),
        (&[0x4770], Insn::Bx { rm: 14 }, "bx lr"),
        (&[0x4788], Insn::Blx { rm: 1 }, "blx r1"),
        (
            &[0xD1FE],
            Insn::B {
                cond: 1,
                offset: -4,
            },
            "bne .",
        ),
        (
            &[0xE7FE],
            Insn::B {
                cond: 14,
                offset: -4,
            },
            "b .",
        ),
        (&[0xB580], Insn::Push { regs: 0x4080 }, "push {r7, lr}"),
        (&[0xBD80], Insn::Pop { regs: 0x8080 }, "pop {r7, pc}"),
        (
            &[0x4801],
            mem(true, 4, false, 0, 15, Offset::Imm(4)),
            "ldr r0, [pc, #4]",
        ),
        (
            &[0x6848],
            mem(true, 4, false, 0, 1, Offset::Imm(4)),
            "ldr r0, [r1, #4]",
        ),
        (
            &[0x6008],
            mem(false, 4, false, 0, 1, Offset::Imm(0)),
            "str r0, [r1]",
        ),
        (
            &[0x7848],
            mem(true, 1, false, 0, 1, Offset::Imm(1)),
            "ldrb r0, [r1, #1]",
        ),
        (
            &[0x8048],
            mem(false, 2, false, 0, 1, Offset::Imm(2)),
            "strh r0, [r1, #2]",
        ),
        (
            &[0x9001],
            mem(false, 4, false, 0, 13, Offset::Imm(4)),
            "str r0, [sp, #4]",
        ),
        (
            &[0x5688],
            mem(true, 1, true, 0, 1, Offset::Reg { rm: 2, lsl: 0 }),
            "ldrsb r0, [r1, r2]",
        ),
        (
            &[0x5E88],
            mem(true, 2, true, 0, 1, Offset::Reg { rm: 2, lsl: 0 }),
            "ldrsh r0, [r1, r2]",
        ),
        (&[0xB672], Insn::Cps { disable: true }, "cpsid i"),
        (&[0xB662], Insn::Cps { disable: false }, "cpsie i"),
        (&[0xDE00], Insn::Udf { imm: 0 }, "udf #0"),
        (&[0xBE01], Insn::Bkpt { imm: 1 }, "bkpt #1"),
        (&[0xBF00], Insn::Nop, "nop"),
        (&[0xBF30], Insn::Wfi, "wfi"),
        // 32-bit
        (
            &[0xF241, 0x2034],
            alu(Mov, false, 0, 0, imm(0x1234)),
            "movw r0, #0x1234",
        ),
        (
            &[0xF2C5, 0x6078],
            Insn::Movt { rd: 0, imm: 0x5678 },
            "movt r0, #0x5678",
        ),
        (
            &[0xF04F, 0x407F],
            alu(
                Mov,
                false,
                0,
                15,
                Op2::Imm {
                    value: 0xFF00_0000,
                    carry: Some(true),
                },
            ),
            "mov.w r0, #0xff000000",
        ),
        (
            &[0xF111, 0x0001],
            alu(Add, true, 0, 1, imm(1)),
            "adds.w r0, r1, #1",
        ),
        (
            &[0xF1C1, 0x0005],
            alu(Rsb, false, 0, 1, imm(5)),
            "rsb.w r0, r1, #5",
        ),
        (
            &[0xF601, 0x70FF],
            alu(Add, false, 0, 1, imm(0xFFF)),
            "addw r0, r1, #0xfff",
        ),
        (
            &[0xF2A1, 0x0001],
            alu(Sub, false, 0, 1, imm(1)),
            "subw r0, r1, #1",
        ),
        (
            &[0xF1B0, 0x0F00],
            alu(Cmp, true, 15, 0, imm(0)),
            "cmp.w r0, #0",
        ),
        (
            &[0xF010, 0x3FFF],
            alu(Tst, true, 15, 0, imm(0xFFFF_FFFF)),
            "tst.w r0, #0xffffffff",
        ),
        (
            &[0xEB01, 0x00C2],
            alu(Add, false, 0, 1, reg(2, Lsl, 3)),
            "add.w r0, r1, r2, lsl #3",
        ),
        (
            &[0xEA4F, 0x0031],
            alu(Mov, false, 0, 15, reg(1, Rrx, 1)),
            "rrx r0, r1",
        ),
        (
            &[0xFA01, 0xF002],
            alu(
                Mov,
                false,
                0,
                0,
                Op2::RegReg {
                    rm: 1,
                    shift: Lsl,
                    rs: 2,
                },
            ),
            "lsl.w r0, r1, r2",
        ),
        (
            &[0xFB01, 0xF002],
            Insn::Mul {
                s: false,
                rd: 0,
                rn: 1,
                rm: 2,
            },
            "mul.w r0, r1, r2",
        ),
        (
            &[0xFB90, 0xF0F1],
            Insn::Div {
                signed: true,
                rd: 0,
                rn: 0,
                rm: 1,
            },
            "sdiv r0, r0, r1",
        ),
        (
            &[0xFBB0, 0xF0F1],
            Insn::Div {
                signed: false,
                rd: 0,
                rn: 0,
                rm: 1,
            },
            "udiv r0, r0, r1",
        ),
        (&[0xF000, 0xF800], Insn::Bl { offset: 0 }, "bl .+4"),
        (&[0xF7FF, 0xFFFE], Insn::Bl { offset: -4 }, "bl ."),
        (
            &[0xF000, 0xB800],
            Insn::B {
                cond: 14,
                offset: 0,
            },
            "b.w .+4",
        ),
        (
            &[0xF43F, 0xAFFE],
            Insn::B {
                cond: 0,
                offset: -4,
            },
            "beq.w .",
        ),
        (
            &[0xE850, 0x1F00],
            Insn::Ldrex {
                rt: 1,
                rn: 0,
                imm: 0,
            },
            "ldrex r1, [r0]",
        ),
        (
            &[0xE840, 0x1200],
            Insn::Strex {
                rd: 2,
                rt: 1,
                rn: 0,
                imm: 0,
            },
            "strex r2, r1, [r0]",
        ),
        (&[0xF3BF, 0x8F5F], Insn::Barrier, "dmb sy"),
        (
            &[0xF3EF, 0x8010],
            Insn::MrsPrimask { rd: 0 },
            "mrs r0, primask",
        ),
        (
            &[0xF380, 0x8810],
            Insn::MsrPrimask { rn: 0 },
            "msr primask, r0",
        ),
        (&[0xF7F0, 0xA000], Insn::Udf { imm: 0 }, "udf.w #0"),
        (&[0xF3AF, 0x8003], Insn::Wfi, "wfi.w"),
        (
            &[0xE92D, 0x4FF0],
            Insn::Push { regs: 0x4FF0 },
            "push.w {r4-r11, lr}",
        ),
        (
            &[0xE8BD, 0x8FF0],
            Insn::Pop { regs: 0x8FF0 },
            "pop.w {r4-r11, pc}",
        ),
        (
            &[0xF8D1, 0x0100],
            mem(true, 4, false, 0, 1, Offset::Imm(0x100)),
            "ldr.w r0, [r1, #256]",
        ),
        (
            &[0xF991, 0x0001],
            mem(true, 1, true, 0, 1, Offset::Imm(1)),
            "ldrsb.w r0, [r1, #1]",
        ),
        (
            &[0xF851, 0x0022],
            mem(true, 4, false, 0, 1, Offset::Reg { rm: 2, lsl: 2 }),
            "ldr.w r0, [r1, r2, lsl #2]",
        ),
        (
            &[0xF851, 0x002E],
            mem(true, 4, false, 0, 1, Offset::Reg { rm: 14, lsl: 2 }),
            "ldr.w r0, [r1, lr, lsl #2]",
        ),
        (
            &[0xF10D, 0x0D08],
            alu(Add, false, 13, 13, imm(8)),
            "add.w sp, sp, #8",
        ),
        (
            &[0xF2AD, 0x0D04],
            alu(Sub, false, 13, 13, imm(4)),
            "subw sp, sp, #4",
        ),
        (
            &[0xF851, 0x0B04],
            Insn::Mem {
                load: true,
                size: 4,
                signed: false,
                rt: 0,
                rn: 1,
                offset: Offset::Imm(4),
                index: false,
                add: true,
                wback: true,
            },
            "ldr r0, [r1], #4",
        ),
        (
            &[0xF84D, 0x0D04],
            Insn::Mem {
                load: false,
                size: 4,
                signed: false,
                rt: 0,
                rn: 13,
                offset: Offset::Imm(4),
                index: true,
                add: false,
                wback: true,
            },
            "str r0, [sp, #-4]!",
        ),
    ];
    for (hw, want, text) in cases {
        let got = decode(hw[0], hw.get(1).copied().unwrap_or(0));
        assert_eq!(got, Ok((*want, 2 * hw.len() as u32)), "{text}");
    }
}

#[test]
fn rejects_instructions_outside_the_subset() {
    let cases: &[(&[u16], &str)] = &[
        (&[0xBA00], "rev r0, r0"),
        (&[0xDF00], "svc #0"),
        (&[0xBF08], "it eq"),
        (&[0xBF20], "wfe"),
        (&[0xC001], "stm r0!, {r0}"),
        (&[0xB400], "push {} (empty list)"),
        (&[0xB2C0], "uxtb r0, r0"),
        (&[0xB100], "cbz r0, ."),
        (&[0x47F8], "blx pc"),
        (&[0xE9D0, 0x0100], "ldrd r0, r1, [r0]"),
        (&[0xF3EF, 0x8000], "mrs r0, apsr"),
        (&[0xF3EF, 0x8014], "mrs r0, control"),
        (&[0xF851, 0x0E04], "ldrt r0, [r1, #4]"),
        (&[0xF890, 0xF000], "pld [r0]"),
        (&[0xF04F, 0x0F00], "mov.w pc, #0"),
        (&[0xFB01, 0x2002], "mla r0, r1, r2, r2"),
        (&[0xE92D, 0x2010], "push.w {r4, sp}"),
        (&[0xE8BD, 0xC010], "pop.w {r4, lr, pc}"),
        (&[0xF851, 0x1D04], "ldr r1, [r1, #-4]! (writeback to Rt)"),
        (&[0xF840, 0x0E00], "strt r0, [r0]"),
        (&[0xE840, 0x0000], "strex r0, r0, [r0]"),
        (&[0xF851, 0x002D], "ldr.w r0, [r1, sp, lsl #2]"),
        (&[0xF851, 0x002F], "ldr.w r0, [r1, pc, lsl #2]"),
        (&[0xE850, 0x1E00], "ldrex with hw2[11:8] != 1111"),
        (&[0xFB0D, 0xF002], "mul r0, sp, r2"),
        (&[0xFB01, 0xFD02], "mul sp, r1, r2"),
        (&[0xFB90, 0xFDF1], "sdiv sp, r0, r1"),
        (&[0xFBA2, 0x1103], "umull r1, r1, r2, r3 (RdLo == RdHi)"),
        (&[0xFB82, 0xD103], "smull sp, r1, r2, r3"),
        (&[0xFBB0, 0xF0FD], "udiv r0, r0, sp"),
        (&[0xFA0D, 0xF002], "lsl.w r0, sp, r2"),
        (&[0xF2C0, 0x0D00], "movt sp, #0"),
        (&[0xF240, 0x0D00], "movw sp, #0"),
        (&[0xF100, 0x0D01], "add.w sp, r0, #1"),
        (&[0xF200, 0x0D01], "addw sp, r0, #1"),
        (&[0xEBA1, 0x0D02], "sub.w sp, r1, r2"),
    ];
    for (hw, text) in cases {
        let got = decode(hw[0], hw.get(1).copied().unwrap_or(0));
        assert_eq!(
            got,
            Err(DecodeError {
                hw1: hw[0],
                hw2: hw.get(1).copied()
            }),
            "{text}"
        );
    }
}

/// (code, preset registers, preset C, expected r0, expected NZCV, name)
type FlagCase<'a> = (&'a [u16], &'a [(usize, u32)], bool, u32, [bool; 4], &'a str);

#[test]
fn flags_are_exact() {
    const T: bool = true;
    const F: bool = false;
    let cases: &[FlagCase] = &[
        (
            &[0x1840],
            &[(0, 0x7FFF_FFFF), (1, 1)],
            F,
            0x8000_0000,
            [T, F, F, T],
            "adds signed overflow",
        ),
        (
            &[0x1840],
            &[(0, 0xFFFF_FFFF), (1, 1)],
            F,
            0,
            [F, T, T, F],
            "adds unsigned carry",
        ),
        (
            &[0x1840],
            &[(0, 0x8000_0000), (1, 0x8000_0000)],
            F,
            0,
            [F, T, T, T],
            "adds carry and overflow",
        ),
        (
            &[0x1A88],
            &[(1, 0), (2, 1)],
            T,
            0xFFFF_FFFF,
            [T, F, F, F],
            "subs borrow clears C",
        ),
        (
            &[0x1A88],
            &[(1, 5), (2, 5)],
            F,
            0,
            [F, T, T, F],
            "subs equal sets C",
        ),
        (
            &[0x1A88],
            &[(1, 0x8000_0000), (2, 1)],
            F,
            0x7FFF_FFFF,
            [F, F, T, T],
            "subs overflow",
        ),
        (
            &[0x4288],
            &[(0, 0x7FFF_FFFF), (1, 0xFFFF_FFFF)],
            F,
            0x7FFF_FFFF,
            [T, F, F, T],
            "cmp pos - neg",
        ),
        (
            &[0x4248],
            &[(1, 0x8000_0000)],
            F,
            0x8000_0000,
            [T, F, F, T],
            "negs INT_MIN",
        ),
        (&[0x4248], &[(1, 0)], F, 0, [F, T, T, F], "negs 0"),
        (
            &[0x4148],
            &[(0, 0xFFFF_FFFF), (1, 0)],
            T,
            0,
            [F, T, T, F],
            "adcs carry in",
        ),
        (
            &[0x4188],
            &[(0, 0), (1, 0)],
            F,
            0xFFFF_FFFF,
            [T, F, F, F],
            "sbcs borrow in",
        ),
        (
            &[0x4188],
            &[(0, 0), (1, 0)],
            T,
            0,
            [F, T, T, F],
            "sbcs no borrow",
        ),
        (
            &[0x0048],
            &[(1, 0x8000_0001)],
            F,
            2,
            [F, F, T, F],
            "lsls #1 carry out",
        ),
        (
            &[0x0808],
            &[(1, 0x8000_0000)],
            F,
            0,
            [F, T, T, F],
            "lsrs #32",
        ),
        (
            &[0x1048],
            &[(1, 0x8000_0001)],
            F,
            0xC000_0000,
            [T, F, T, F],
            "asrs #1",
        ),
        (
            &[0x4088],
            &[(0, 1), (1, 0)],
            T,
            1,
            [F, F, T, F],
            "lsls by 0 keeps C",
        ),
        (
            &[0x4088],
            &[(0, 1), (1, 32)],
            F,
            0,
            [F, T, T, F],
            "lsls by 32: C = bit 0",
        ),
        (
            &[0x4088],
            &[(0, 1), (1, 33)],
            T,
            0,
            [F, T, F, F],
            "lsls by 33: C = 0",
        ),
        (
            &[0x4088],
            &[(0, 1), (1, 0x101)],
            F,
            2,
            [F, F, F, F],
            "shift uses the low byte only",
        ),
        (
            &[0xF05F, 0x407F],
            &[],
            F,
            0xFF00_0000,
            [T, F, T, F],
            "movs.w rotated imm sets C",
        ),
        (
            &[0xF05F, 0x00FF],
            &[],
            T,
            0xFF,
            [F, F, T, F],
            "movs.w plain imm keeps C",
        ),
        (
            &[0xF111, 0x0001],
            &[(1, 0x7FFF_FFFF)],
            F,
            0x8000_0000,
            [T, F, F, T],
            "adds.w overflow",
        ),
        (
            &[0xF1B1, 0x0001],
            &[(1, 0)],
            T,
            0xFFFF_FFFF,
            [T, F, F, F],
            "subs.w borrow",
        ),
        (
            &[0xEB11, 0x0002],
            &[(1, 1), (2, 0xFFFF_FFFF)],
            F,
            0,
            [F, T, T, F],
            "adds.w reg carry",
        ),
    ];
    for (code, regs, c, r0, flags, text) in cases {
        let mut m = machine(&[code, &[BKPT][..]].concat());
        for &(r, v) in *regs {
            m.r[r] = v;
        }
        m.c = *c;
        assert!(matches!(m.run(10), Stop::Breakpoint { .. }), "{text}");
        assert_eq!(m.r[0], *r0, "{text}");
        assert_eq!(nzcv(&m), *flags, "{text}");
    }
}

#[test]
fn non_flag_setting_forms_leave_flags_alone() {
    // muls r0, r1, r0 sets N and Z only; mov.w, add.w and logical ops keep V.
    let mut m = machine(&[0x4348, 0xF04F, 0x407F, 0xEB01, 0x0002, BKPT]);
    (m.c, m.v) = (true, true);
    m.run(10);
    assert_eq!(nzcv(&m), [false, true, true, true]);
    assert_eq!(m.r[0], 0); // add.w r0, r1, r2 with r1 = r2 = 0
    let m = exec(&[0x4008, BKPT], &[(0, 0x8000_0000), (1, 0x8000_0000)]);
    assert_eq!(nzcv(&m), [true, false, false, false]); // ands keeps C and V
}

#[test]
fn movw_movt_and_logic() {
    // movw r0, #0x1234; movt r0, #0x5678; mvns r1, r0; eors r1, r0
    let m = exec(&[0xF241, 0x2034, 0xF2C5, 0x6078, 0x43C1, 0x4041, BKPT], &[]);
    assert_eq!(m.r[0], 0x5678_1234);
    assert_eq!(m.r[1], 0xFFFF_FFFF);
}

#[test]
fn loop_and_call() {
    let m = exec(
        &[
            0x2005, // movs r0, #5
            0x2100, // movs r1, #0
            0x1809, // loop: adds r1, r1, r0
            0x3801, // subs r0, #1
            0xD1FC, // bne loop
            0xF000, 0xF801, // bl f
            BKPT,   // 7
            0x2207, // f: movs r2, #7
            0x4770, // bx lr
        ],
        &[],
    );
    assert_eq!((m.r[1], m.r[2]), (15, 7));
    assert_eq!(m.r[14], at(7) | 1);
    assert_eq!(m.r[15], at(7));
}

#[test]
fn wide_conditional_branch() {
    // cmp r0, #0; beq.w +2; movs r1, #1; movs r2, #2; bkpt
    let code = [0x2800, 0xF000, 0x8001, 0x2101, 0x2202, BKPT];
    let m = exec(&code, &[(0, 0)]);
    assert_eq!((m.r[1], m.r[2]), (0, 2));
    let m = exec(&code, &[(0, 1)]);
    assert_eq!((m.r[1], m.r[2]), (1, 2));
}

#[test]
fn blx_interworks_and_rejects_arm_state() {
    // adr r3, f; adds r3, #1; blx r3; bkpt; f: movs r2, #9; bx lr
    let m = exec(&[0xA301, 0x3301, 0x4798, BKPT, 0x2209, 0x4770], &[]);
    assert_eq!(m.r[2], 9);
    assert_eq!(m.r[14], at(3) | 1);
    // Without the Thumb bit: INVSTATE.
    let mut m = machine(&[0xA301, 0xBF00, 0x4798, BKPT, 0x2209, 0x4770]);
    assert_eq!(
        m.run(10),
        Stop::Fault {
            pc: at(2),
            fault: Fault::InvalidState { target: at(4) }
        }
    );
}

#[test]
fn loads_and_stores() {
    let m = exec(
        &[
            0x6008, // str r0, [r1]
            0x780A, // ldrb r2, [r1]
            0x570B, // ldrsb r3, [r1, r4]
            0x880D, // ldrh r5, [r1]
            0x5F0E, // ldrsh r6, [r1, r4]
            0x8088, // strh r0, [r1, #4]
            0x7188, // strb r0, [r1, #6]
            0x684F, // ldr r7, [r1, #4]
            BKPT,
        ],
        &[(0, 0xFFFF_FF80), (1, RAM), (4, 0)],
    );
    assert_eq!(
        m.r[2..8],
        [0x80, 0xFFFF_FF80, 0, 0xFF80, 0xFFFF_FF80, 0x0080_FF80]
    );
}

#[test]
fn literal_and_indexed_addressing() {
    // ldr r0, [pc, #0] at both alignments of PC.
    let m = exec(&[0x4800, BKPT, 0x5678, 0x1234], &[]);
    assert_eq!(m.r[0], 0x1234_5678);
    let m = exec(&[0xBF00, 0x4801, BKPT, 0xBF00, 0x5678, 0x1234], &[]);
    assert_eq!(m.r[0], 0x1234_5678);
    let mut m = exec(
        &[
            0xF841, 0x0D04, // str r0, [r1, #-4]!
            0xF851, 0x2B04, // ldr r2, [r1], #4
            0xF851, 0x3024, // ldr.w r3, [r1, r4, lsl #2]
            BKPT,
        ],
        &[(0, 0xCAFE), (1, RAM), (4, 0x3FFF_FFFF)],
    );
    assert_eq!((m.r[1], m.r[2], m.r[3]), (RAM, 0xCAFE, 0xCAFE));
    assert_eq!(m.read_u32(RAM - 4), Ok(0xCAFE));
}

#[test]
fn push_pop_and_nested_call() {
    // push {r4, r5, lr}; movs r4, #0; movs r5, #0; pop {r4, r5}
    let mut m = exec(
        &[0xB530, 0x2400, 0x2500, 0xBC30, BKPT],
        &[(4, 4), (5, 5), (14, 0xAB)],
    );
    assert_eq!((m.r[4], m.r[5], m.r[13]), (4, 5, SP - 4));
    assert_eq!(m.read_u32(SP - 4), Ok(0xAB));
    // bl f; bkpt; f: push.w {r4-r11, lr}; movs r4, #1; pop.w {r4-r11, pc}
    let m = exec(
        &[0xF000, 0xF801, BKPT, 0xE92D, 0x4FF0, 0x2401, 0xE8BD, 0x8FF0],
        &[(4, 0x44)],
    );
    assert_eq!((m.r[4], m.r[13], m.r[15]), (0x44, SP, at(2)));
}

#[test]
fn long_multiply() {
    let umull = [0xFBA2, 0x0103, BKPT]; // umull r0, r1, r2, r3
    let smull = [0xFB82, 0x0103, BKPT]; // smull r0, r1, r2, r3
    let m = exec(&umull, &[(2, 0xFFFF_FFFF), (3, 0xFFFF_FFFF)]);
    assert_eq!((m.r[0], m.r[1]), (1, 0xFFFF_FFFE));
    let m = exec(&smull, &[(2, -3i32 as u32), (3, 0x4000_0000)]);
    assert_eq!((m.r[0], m.r[1]), (0x4000_0000, 0xFFFF_FFFF));
    // RdLo may equal Rn.
    let m = exec(&[0xFB80, 0x0201, BKPT], &[(0, 0x10000), (1, 0x10000)]); // smull r0, r2, r0, r1
    assert_eq!((m.r[0], m.r[2]), (0, 1));
}

#[test]
fn division() {
    let sdiv = [0xFB91, 0xF0F2, BKPT]; // sdiv r0, r1, r2
    let udiv = [0xFBB1, 0xF0F2, BKPT]; // udiv r0, r1, r2
    assert_eq!(exec(&sdiv, &[(1, -7i32 as u32), (2, 2)]).r[0], -3i32 as u32);
    assert_eq!(
        exec(&sdiv, &[(1, 0x8000_0000), (2, u32::MAX)]).r[0],
        0x8000_0000
    );
    assert_eq!(exec(&udiv, &[(1, 0xFFFF_FFFF), (2, 2)]).r[0], 0x7FFF_FFFF);
    // Regression: CCR.DIV_0_TRP resets to 0, so by default x / 0 = 0.
    assert!(!Config::default().div0_trap);
    assert_eq!(exec(&udiv, &[(0, 9), (1, 1), (2, 0)]).r[0], 0);
    // With the trap enabled through CCR, divide by zero faults.
    let mut m = machine(&udiv);
    m.r[1] = 1;
    m.write_u32(0xE000_ED14, 1 << 4).unwrap();
    assert_eq!(
        m.run(10),
        Stop::Fault {
            pc: CODE,
            fault: Fault::DivideByZero
        }
    );
}

const HANDLER_LOOP: &[u16] = &[
    0x2001, // 0: movs r0, #1
    0x2102, // 1: movs r1, #2
    0x2203, // 2: movs r2, #3
    0x2304, // 3: movs r3, #4
    0xE7FE, // 4: b .
    0x3401, // 5: handler: adds r4, #1
    0x2063, // 6: movs r0, #99
    0x4770, // 7: bx lr
];

#[test]
fn exception_entry_stacks_the_frame() {
    let mut code = HANDLER_LOOP.to_vec();
    code[5] = BKPT;
    let mut m = machine_with(Config::default(), &code, &[(16, 5)]);
    m.enable_irq(0);
    assert_eq!(m.run(5), Stop::StepLimit);
    (m.r[12], m.r[14], m.z) = (12, 0x1235, true);
    m.pend_irq(0);
    assert_eq!(m.run(10), Stop::Breakpoint { pc: at(5), imm: 0 });
    assert_eq!((m.ipsr, m.r[14], m.r[13]), (16, 0xFFFF_FFF9, SP - 32));
    let frame: Vec<u32> = (0..8)
        .map(|i| m.read_u32(SP - 32 + 4 * i).unwrap())
        .collect();
    assert_eq!(frame, [1, 2, 3, 4, 12, 0x1235, at(4), 1 << 30 | 1 << 24]);
}

#[test]
fn exception_entry_realigns_the_stack() {
    let mut code = HANDLER_LOOP.to_vec();
    code[7] = 0x4770;
    let mut m = machine_with(Config::default(), &code, &[(16, 5)]);
    m.enable_irq(0);
    m.run(5);
    m.r[13] = SP - 4; // bit 2 set
    m.pend_irq(0);
    m.step().unwrap();
    assert_eq!(m.r[13], SP - 40);
    assert_eq!(m.read_u32(SP - 40 + 28).unwrap() >> 9 & 1, 1);
    m.run(3); // handler and return
    assert_eq!((m.r[13], m.ipsr, m.r[15]), (SP - 4, 0, at(4)));
}

#[test]
fn exception_return_restores_state() {
    let mut m = machine_with(Config::default(), HANDLER_LOOP, &[(16, 5)]);
    m.enable_irq(0);
    m.run(5);
    m.c = true;
    m.pend_irq(0);
    assert_eq!(m.run(20), Stop::StepLimit);
    assert_eq!(m.r[4], 1, "handler ran once");
    assert_eq!(m.r[..4], [1, 2, 3, 4], "r0-r3 unstacked");
    assert_eq!((m.r[13], m.ipsr, m.r[15]), (SP, 0, at(4)));
    assert_eq!(nzcv(&m), [false, false, true, false], "flags unstacked");
}

#[test]
fn bad_exception_return_faults() {
    // handler: bx r5 with r5 = 0xFFFFFFFD (process stack, not modelled)
    let mut code = HANDLER_LOOP.to_vec();
    code[5] = 0x4728;
    let mut m = machine_with(Config::default(), &code, &[(16, 5)]);
    m.enable_irq(0);
    m.r[5] = 0xFFFF_FFFD;
    m.pend_irq(0);
    assert_eq!(
        m.run(10),
        Stop::Fault {
            pc: at(5),
            fault: Fault::BadExcReturn { value: 0xFFFF_FFFD }
        }
    );
}

#[test]
fn systick_set_up_by_code_interrupts_periodically() {
    let code = [
        0xF24E, 0x0010, // movw r0, #0xE010
        0xF2CE, 0x0000, // movt r0, #0xE000
        0x2109, // movs r1, #9
        0x6041, // str r1, [r0, #4]   SYST_RVR = 9
        0x2107, // movs r1, #7
        0x6001, // str r1, [r0]       SYST_CSR = ENABLE | TICKINT | CLKSOURCE
        0xE7FE, // b .
        0x3401, // handler: adds r4, #1
        0x4770, // bx lr
    ];
    let mut m = machine_with(Config::default(), &code, &[(15, 9)]);
    assert_eq!(m.run(1000), Stop::StepLimit);
    // One interrupt every 10 clocks.
    assert!((95..=100).contains(&m.r[4]), "{}", m.r[4]);
}

#[test]
fn primask_masks_interrupts() {
    let mask_variants: [&[u16]; 2] = [
        &[0xB672, 0xBF00],         // cpsid i; nop
        &[0x2601, 0xF386, 0x8810], // movs r6, #1; msr primask, r6
    ];
    for mask in mask_variants {
        let mut code = mask.to_vec();
        let n = mask.len() as u32 / 2 + 1;
        code.extend([
            0xBF00, 0xBF00, // nop; nop
            0xF3EF, 0x8510, // mrs r5, primask
            0xB662, // cpsie i
            0xE7FE, // b .
            0x3401, 0x4770, // handler: adds r4, #1; bx lr
        ]);
        let handler = code.len() - 2;
        let mut m = machine_with(Config::default(), &code, &[(19, handler)]);
        m.enable_irq(3);
        m.run(n as u64);
        assert!(m.primask);
        m.pend_irq(3);
        m.run(3);
        assert_eq!((m.r[4], m.r[5]), (0, 1), "masked");
        m.run(10);
        assert_eq!(m.r[4], 1, "taken after cpsie");
        assert!(!m.primask);
    }
}

#[test]
fn wfi_sleeps_and_wakes_even_when_masked() {
    let code = [
        0xB672, // cpsid i
        0xBF30, // wfi
        0x2001, // movs r0, #1
        0xB662, // cpsie i
        0xE7FE, // b .
        0x3401, 0x4770, // handler
    ];
    let mut m = machine_with(Config::default(), &code, &[(16, 5)]);
    assert_eq!(m.run(10), Stop::Asleep { pc: at(2) });
    m.enable_irq(0);
    m.pend_irq(0);
    m.run(2);
    assert_eq!((m.r[0], m.r[4]), (1, 0), "woke but did not take the IRQ");
    m.run(10);
    assert_eq!(m.r[4], 1);
}

const LDREX_INC: &[u16] = &[
    0xE850, 0x1F00, // ldrex r1, [r0]
    0x3101, // adds r1, #1
    0xE840, 0x1200, // strex r2, r1, [r0]
    0xF3BF, 0x8F5F, // dmb sy
    BKPT, 0x4770, // 8: handler: bx lr
];

#[test]
fn exclusive_monitor() {
    let mut m = machine(LDREX_INC);
    m.r[0] = RAM;
    m.write_bytes(RAM, &5u32.to_le_bytes()).unwrap();
    assert!(matches!(m.run(10), Stop::Breakpoint { .. }));
    assert_eq!((m.r[2], m.read_u32(RAM)), (0, Ok(6)));
    // An exception between LDREX and STREX clears the monitor.
    let mut m = machine_with(Config::default(), LDREX_INC, &[(16, 8)]);
    m.r[0] = RAM;
    m.write_bytes(RAM, &5u32.to_le_bytes()).unwrap();
    m.enable_irq(0);
    m.run(1);
    m.pend_irq(0);
    assert!(matches!(m.run(10), Stop::Breakpoint { .. }));
    assert_eq!((m.r[2], m.read_u32(RAM)), (1, Ok(5)));
    // STREX without LDREX fails.
    let m = exec(&LDREX_INC[3..], &[(0, RAM)]);
    assert_eq!(m.r[2], 1);
}

#[test]
fn unaligned_access_policy() {
    let ldr = [0x6802, BKPT]; // ldr r2, [r0]
    let mut m = machine(&ldr);
    m.r[0] = RAM + 1;
    m.write_bytes(RAM, &[0x11, 0x22, 0x33, 0x44, 0x55]).unwrap();
    assert!(matches!(m.run(10), Stop::Breakpoint { .. }));
    assert_eq!(m.r[2], 0x5544_3322, "unaligned LDR allowed by default");
    let cfg = Config {
        unaligned_trap: true,
        ..Config::default()
    };
    let mut m = machine_with(cfg, &ldr, &[]);
    m.r[0] = RAM + 2;
    assert_eq!(
        m.run(10),
        Stop::Fault {
            pc: CODE,
            fault: Fault::Unaligned { addr: RAM + 2 }
        }
    );
    // Halfword trap set through CCR from the program's point of view.
    let mut m = machine(&[0x8001, BKPT]); // strh r1, [r0]
    m.write_u32(0xE000_ED14, 1 << 3).unwrap();
    m.r[0] = RAM + 1;
    assert_eq!(
        m.run(10),
        Stop::Fault {
            pc: CODE,
            fault: Fault::Unaligned { addr: RAM + 1 }
        }
    );
    // LDREX and PUSH always need alignment.
    let mut m = machine(LDREX_INC);
    m.r[0] = RAM + 2;
    assert_eq!(
        m.run(10),
        Stop::Fault {
            pc: CODE,
            fault: Fault::Unaligned { addr: RAM + 2 }
        }
    );
}

#[test]
fn unknown_instruction_stops_with_its_address() {
    let mut m = machine(&[0xBF00, 0xBA00]);
    assert_eq!(
        m.run(10),
        Stop::Fault {
            pc: at(1),
            fault: Fault::Unsupported(DecodeError {
                hw1: 0xBA00,
                hw2: None
            })
        }
    );
    let mut m = machine(&[0xE9D0, 0x0100]);
    assert_eq!(
        m.run(10),
        Stop::Fault {
            pc: CODE,
            fault: Fault::Unsupported(DecodeError {
                hw1: 0xE9D0,
                hw2: Some(0x0100)
            })
        }
    );
}

#[test]
fn step_limit_udf_and_bkpt() {
    let mut m = machine(&[0xE7FE]);
    assert_eq!(m.run(100), Stop::StepLimit);
    assert_eq!(m.steps, 100);
    assert_eq!(
        machine(&[0xDE07]).run(10),
        Stop::Undefined { pc: CODE, imm: 7 }
    );
    assert_eq!(
        machine(&[0xF7F1, 0xA002]).run(10),
        Stop::Undefined {
            pc: CODE,
            imm: 0x1002
        }
    );
    assert_eq!(
        machine(&[0xBF00, 0xBE2A]).run(10),
        Stop::Breakpoint { pc: at(1), imm: 42 }
    );
}

#[test]
fn bus_faults() {
    let mut m = machine(&[0x6802]); // ldr r2, [r0]
    m.r[0] = 0x4000_0000;
    assert_eq!(
        m.run(10),
        Stop::Fault {
            pc: CODE,
            fault: Fault::Bus { addr: 0x4000_0000 }
        }
    );
    // Regression: the mps2-an385 code region is SSRAM, so code may write it.
    let mut m = exec(&[0x6001, BKPT], &[(0, 0x80), (1, 0xABCD)]); // str r1, [r0]
    assert_eq!(m.read_u32(0x80), Ok(0xABCD));
    // Just past the 4 MiB code region and the 4 MiB RAM.
    for addr in [0x40_0000, 0x2040_0000] {
        let mut m = machine(&[0x6001]);
        m.r[0] = addr;
        assert_eq!(
            m.run(10),
            Stop::Fault {
                pc: CODE,
                fault: Fault::Bus { addr }
            }
        );
    }
    let mut m = machine(&[0x4700]); // bx r0 into unmapped memory
    m.r[0] = 0x1000_0001;
    assert_eq!(
        m.run(10),
        Stop::Fault {
            pc: 0x1000_0000,
            fault: Fault::Bus { addr: 0x1000_0000 }
        }
    );
}

#[derive(Default)]
struct Uart {
    out: Vec<u8>,
}

impl Mmio for Uart {
    fn read(&mut self, addr: u32, _: u32) -> Option<u32> {
        (addr == 0x4000_C018).then_some(0) // flags: never busy
    }
    fn write(&mut self, addr: u32, size: u32, value: u32) -> bool {
        if addr == 0x4000_C000 && size == 1 {
            self.out.push(value as u8);
        }
        addr == 0x4000_C000
    }
}

#[test]
fn mmio_callbacks() {
    let mut m = Machine::with_mmio(Config::default(), Uart::default());
    let mut img = vec![0u8; CODE as usize];
    put(&mut img, 0, SP);
    put(&mut img, 4, CODE | 1);
    // ldr r2, [r0, #0x18]; movs r1, #'h'; strb r1, [r0]; movs r1, #'i'; strb r1, [r0]; bkpt
    for h in [0x6982u16, 0x2168, 0x7001, 0x2169, 0x7001, BKPT] {
        img.extend(h.to_le_bytes());
    }
    m.write_bytes(0, &img).unwrap();
    m.reset().unwrap();
    m.r[0] = 0x4000_C000;
    assert!(matches!(m.run(10), Stop::Breakpoint { .. }));
    assert_eq!(m.mmio.out, b"hi");
    m.reset().unwrap();
    m.r[0] = 0x4000_C004; // nothing answers there
    assert_eq!(
        m.run(10),
        Stop::Fault {
            pc: CODE,
            fault: Fault::Bus { addr: 0x4000_C01C }
        }
    );
}

/// A minimal ELF32 ARM executable with the given (paddr, bytes, memsz) PT_LOAD segments.
fn elf(segments: &[(u32, &[u8], u32)]) -> Vec<u8> {
    let mut out = vec![0u8; 52 + 32 * segments.len()];
    out[..7].copy_from_slice(&[0x7F, b'E', b'L', b'F', 1, 1, 1]);
    out[16..18].copy_from_slice(&2u16.to_le_bytes()); // ET_EXEC
    out[18..20].copy_from_slice(&40u16.to_le_bytes()); // EM_ARM
    put(&mut out, 20, 1);
    put(&mut out, 28, 52);
    out[40..42].copy_from_slice(&52u16.to_le_bytes());
    out[42..44].copy_from_slice(&32u16.to_le_bytes());
    out[44..46].copy_from_slice(&(segments.len() as u16).to_le_bytes());
    for (i, (paddr, data, memsz)) in segments.iter().enumerate() {
        let ph = 52 + 32 * i as u32;
        let offset = out.len() as u32;
        out.extend_from_slice(data);
        for (k, v) in [1, offset, *paddr, *paddr, data.len() as u32, *memsz, 5, 4]
            .into_iter()
            .enumerate()
        {
            put(&mut out, ph + 4 * k as u32, v);
        }
    }
    out
}

fn image(code: &[u16]) -> Vec<u8> {
    let mut img = vec![0u8; 8];
    put(&mut img, 0, SP);
    put(&mut img, 4, 9);
    img.extend(code.iter().flat_map(|h| h.to_le_bytes()));
    img
}

#[test]
fn load_elf_and_run() {
    let flash = image(&[0x202A, BKPT]); // movs r0, #42; bkpt
    let mut m = Machine::new(Config::default());
    m.write_bytes(RAM, &[0xEE; 8]).unwrap();
    m.load_elf(&elf(&[(0, &flash, flash.len() as u32), (RAM, &[1, 2], 8)]))
        .unwrap();
    assert_eq!((m.r[13], m.r[15]), (SP, 8));
    assert_eq!(m.run(10), Stop::Breakpoint { pc: 10, imm: 0 });
    assert_eq!(m.r[0], 42);
    assert_eq!(m.read_u32(RAM), Ok(0x0201), ".data copied, .bss zeroed");
    assert_eq!(m.read_u32(RAM + 4), Ok(0));
}

#[test]
fn load_elf_rejects_bad_images() {
    let flash = image(&[BKPT]);
    let good = elf(&[(0, &flash, flash.len() as u32)]);
    let mut m = Machine::new(Config::default());
    assert!(m.load_elf(&good).is_ok());

    let mut bad = good.clone();
    bad[0] = 0;
    assert_eq!(
        m.load_elf(&bad),
        Err(LoadError::BadHeader("not an ELF file"))
    );
    let mut bad = good.clone();
    bad[4] = 2;
    assert_eq!(
        m.load_elf(&bad),
        Err(LoadError::BadHeader("not little-endian ELF32"))
    );
    let mut bad = good.clone();
    bad[18] = 62;
    assert_eq!(
        m.load_elf(&bad),
        Err(LoadError::BadHeader("not an ARM image"))
    );
    assert_eq!(
        m.load_elf(&good[..60]),
        Err(LoadError::BadHeader("truncated program header"))
    );
    assert_eq!(
        m.load_elf(&good[..10]),
        Err(LoadError::BadHeader("not an ELF file"))
    );
    let truncated = &good[..good.len() - 1];
    assert_eq!(
        m.load_elf(truncated),
        Err(LoadError::BadSegment { paddr: 0 })
    );
    let outside = elf(&[(0x1000_0000, &flash, flash.len() as u32)]);
    assert_eq!(
        m.load_elf(&outside),
        Err(LoadError::BadSegment { paddr: 0x1000_0000 })
    );
    let overflow = elf(&[(0x203F_FFFC, &[0; 8], 8)]);
    assert_eq!(
        m.load_elf(&overflow),
        Err(LoadError::BadSegment { paddr: 0x203F_FFFC })
    );

    let mut arm_state = image(&[BKPT]);
    put(&mut arm_state, 4, 8); // reset vector without the Thumb bit
    let mut m = Machine::new(Config::default());
    assert_eq!(
        m.load_elf(&elf(&[(0, &arm_state, 10)])),
        Err(LoadError::BadVectorTable(Fault::InvalidState { target: 8 }))
    );
}

/// xorshift32: a fixed pseudo-random stream, no external crate.
fn rng(mut x: u32) -> impl FnMut() -> u32 {
    move || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x
    }
}

#[test]
fn decoder_never_panics() {
    for hw1 in 0..=u16::MAX {
        let _ = decode(hw1, 0);
    }
    let mut next = rng(0x1234_5678);
    for hw1 in 0xE800..=u16::MAX {
        for _ in 0..64 {
            let _ = decode(hw1, next() as u16);
        }
    }
}

#[test]
fn random_code_never_panics() {
    let mut next = rng(0xDEAD_BEEF);
    for _ in 0..200 {
        let code: Vec<u16> = (0..64).map(|_| next() as u16).collect();
        let mut m = machine_with(Config::default(), &code, &[(15, 0), (16, 8)]);
        for r in &mut m.r[..13] {
            *r = if next() & 1 == 0 {
                RAM + (next() & 0xFFC)
            } else {
                next()
            };
        }
        m.enable_irq(0);
        m.pend_irq(0);
        m.write_u32(0xE000_E014, 3).unwrap();
        m.write_u32(0xE000_E010, 7).unwrap();
        let _ = m.run(500);
    }
}

#[test]
fn register_offset_with_lr() {
    // Regression: m = LR is legal in register-offset loads (LLVM emits it).
    let m = exec(&[0xF851, 0x002E, BKPT], &[(1, RAM), (14, 1)]);
    assert_eq!(m.r[0], 0);
    let mut m = machine(&[0xF851, 0x002E, BKPT]);
    (m.r[1], m.r[14]) = (RAM, 1);
    m.write_bytes(RAM + 4, &0x1234u32.to_le_bytes()).unwrap();
    assert!(matches!(m.run(10), Stop::Breakpoint { .. }));
    assert_eq!(m.r[0], 0x1234);
}

#[test]
fn default_board_is_mps2_an385() {
    let c = Config::default();
    assert_eq!((c.code_base, c.code_size), (0, 4 << 20));
    assert_eq!((c.ram_base, c.ram_size), (0x2000_0000, 4 << 20));
    assert!(!c.unaligned_trap && !c.div0_trap && !c.vector_faults);
    // CCR reads its reset value: only STKALIGN.
    assert_eq!(machine(&[BKPT]).read_u32(0xE000_ED14), Ok(1 << 9));
}

#[test]
fn cmsdk_uart0() {
    let mut m = Machine::with_mmio(Config::default(), CmsdkUart::uart0());
    let mut img = vec![0u8; CODE as usize];
    put(&mut img, 0, SP);
    put(&mut img, 4, CODE | 1);
    for h in [
        0x2178u16, // movs r1, #'x': dropped, TX not enabled yet
        0x7001,    // strb r1, [r0]
        0x2101,    // movs r1, #1
        0x6081,    // str r1, [r0, #8]  CTRL.TXEN
        0x6842,    // ldr r2, [r0, #4]  STATE: not full
        0x2168,    // movs r1, #'h'
        0x6001,    // str r1, [r0]
        0x2169,    // movs r1, #'i'
        0x7001,    // strb r1, [r0]
        BKPT,
    ] {
        img.extend(h.to_le_bytes());
    }
    m.write_bytes(0, &img).unwrap();
    m.reset().unwrap();
    m.r[0] = UART0_BASE;
    assert!(matches!(m.run(20), Stop::Breakpoint { .. }));
    assert_eq!(m.mmio.out, b"hi");
    assert_eq!((m.mmio.ctrl, m.r[2]), (1, 0));
    assert_eq!(
        m.read_u32(UART0_BASE + 0x20),
        Err(Fault::Bus {
            addr: UART0_BASE + 0x20
        })
    );
}

#[test]
fn cmsdk_uart0_receive() {
    let mut u = CmsdkUart::uart0();
    // Receiver off: the byte is refused.
    assert!(!u.receive(7));
    u.write(UART0_BASE + 8, 4, 0b1010); // RXEN, RXINTEN
    assert!(u.receive(7));
    assert!(!u.receive(8), "holding register full");
    assert!(u.rx_irq());
    assert_eq!(u.read(UART0_BASE + 4, 4), Some(2)); // STATE.RXFULL
    assert_eq!(u.read(UART0_BASE + 0xC, 4), Some(2));
    u.write(UART0_BASE + 0xC, 4, 2); // INTCLEAR.RX
    assert!(!u.rx_irq());
    assert_eq!(u.read(UART0_BASE, 4), Some(7));
    assert_eq!(u.read(UART0_BASE, 4), Some(0), "empty after the read");
    assert_eq!(u.read(UART0_BASE + 4, 4), Some(0));
    // Without RXINTEN a byte arrives but raises no interrupt.
    u.write(UART0_BASE + 8, 4, 0b0010);
    assert!(u.receive(9) && !u.rx_irq());
}

#[test]
fn startup_scs_registers() {
    let mut m = machine(&[
        0x7001, // strb r1, [r0]       NVIC_IPR byte (r0 = 0xE000E403)
        0x6011, // str r1, [r2]        SHPR3 (r2 = 0xE000ED20)
        0x681B, // ldr r3, [r3]        ICSR (r3 = 0xE000ED04)
        BKPT,
    ]);
    (m.r[0], m.r[1], m.r[2], m.r[3]) = (0xE000_E403, 0xC0, 0xE000_ED20, 0xE000_ED04);
    assert!(matches!(m.run(10), Stop::Breakpoint { .. }));
    assert_eq!(m.read_u32(0xE000_E400), Ok(0xC000_0000));
    assert_eq!(m.read_u32(0xE000_ED20), Ok(0xC0));
    assert_eq!(m.r[3], 0, "ICSR in thread mode with nothing pending");
    assert_eq!(
        m.read_u32(0xE000_ED08),
        Ok(0),
        "VTOR resets to the code base"
    );
    assert_eq!(
        m.read_u32(0xE000_E440),
        Err(Fault::Bus { addr: 0xE000_E440 })
    );
}

#[test]
fn icsr_and_vtor_semantics() {
    // Vector table relocated to RAM; the handler reads ICSR then stops.
    let mut m = machine(&[
        0xE7FE, // 0: b .
        0x6808, // 1: handler: ldr r0, [r1]  ICSR
        BKPT,
    ]);
    let table = RAM + 0x400;
    m.write_bytes(table + 4 * 15, &(at(1) | 1).to_le_bytes())
        .unwrap();
    m.write_u32(0xE000_ED08, table).unwrap();
    m.write_u32(0xE000_ED04, 1 << 26).unwrap(); // PENDSTSET
    assert_eq!(m.read_u32(0xE000_ED04), Ok(1 << 26 | 1 << 22 | 15 << 12));
    m.r[1] = 0xE000_ED04;
    assert!(matches!(m.run(10), Stop::Breakpoint { .. }));
    assert_eq!(m.r[0], 15, "VECTACTIVE = SysTick, nothing else pending");
    // PENDSTCLR withdraws a pending SysTick.
    m.write_u32(0xE000_ED04, 1 << 26).unwrap();
    m.write_u32(0xE000_ED04, 1 << 25).unwrap();
    assert_eq!(m.read_u32(0xE000_ED04).map(|v| v >> 26 & 1), Ok(0));
}

#[test]
fn resume_after_breakpoint() {
    let mut m = machine(&[0x2001, BKPT, 0x2102, BKPT]);
    assert_eq!(m.run(10), Stop::Breakpoint { pc: at(1), imm: 0 });
    assert_eq!(m.r[15], at(1));
    m.r[15] += 2;
    assert_eq!(m.run(10), Stop::Breakpoint { pc: at(3), imm: 0 });
    assert_eq!((m.r[0], m.r[1]), (1, 2));
}

/// Sets MPU region `n` (RBAR with VALID, then RASR) and MPU_CTRL.
fn mpu(m: &mut Machine, n: u32, base: u32, rasr: u32, ctrl: u32) {
    m.write_u32(0xE000_ED9C, base | 0x10 | n).unwrap();
    m.write_u32(0xE000_EDA0, rasr).unwrap();
    m.write_u32(0xE000_ED94, ctrl).unwrap();
}

#[test]
fn mpu_regions() {
    let ldr = [0x6802, BKPT]; // ldr r2, [r0]
    let str_ = [0x6001, BKPT]; // str r1, [r0]
    let run = |code: &[u16], rasr: u32, ctrl: u32, addr: u32| {
        let mut m = machine(code);
        // Region 1: the first 256 bytes of RAM.
        mpu(&mut m, 1, 0x2000_0000, rasr, ctrl);
        m.r[0] = addr;
        m.run(10)
    };
    let fault = |addr| Stop::Fault {
        pc: CODE,
        fault: Fault::MemManage { addr },
    };
    let ok = |s: Stop| matches!(s, Stop::Breakpoint { .. });
    const SIZE_256: u32 = 7 << 1 | 1;
    // AP 0b000: no access; the default map (PRIVDEFENA) covers the rest.
    assert_eq!(run(&ldr, SIZE_256, 5, 0x2000_0080), fault(0x2000_0080));
    assert!(ok(run(&ldr, SIZE_256, 5, 0x2000_0100)));
    // AP 0b110: read-only.
    assert!(ok(run(&ldr, 6 << 24 | SIZE_256, 5, 0x2000_0010)));
    assert_eq!(
        run(&str_, 6 << 24 | SIZE_256, 5, 0x2000_0010),
        fault(0x2000_0010)
    );
    // A disabled subregion (the second 32 bytes) falls through to the default map.
    assert!(ok(run(&ldr, 1 << 9 | SIZE_256, 5, 0x2000_0020)));
    assert_eq!(
        run(&ldr, 1 << 9 | SIZE_256, 5, 0x2000_0040),
        fault(0x2000_0040)
    );
    // MPU off, or a disabled region: no check.
    assert!(ok(run(&ldr, SIZE_256, 4, 0x2000_0080)));
    assert!(ok(run(&ldr, 7 << 1, 5, 0x2000_0080)));
    // Without PRIVDEFENA, an address in no region faults, code included.
    assert_eq!(run(&ldr, SIZE_256, 1, 0x2000_0100), fault(CODE));
    // Registers read back; RBAR shows the selected region.
    let mut m = machine(&[BKPT]);
    mpu(&mut m, 1, 0x2000_0000, SIZE_256, 5);
    assert_eq!(m.read_u32(0xE000_ED90), Ok(8 << 8));
    assert_eq!(m.read_u32(0xE000_ED98), Ok(1));
    assert_eq!(m.read_u32(0xE000_ED9C), Ok(0x2000_0001));
    assert_eq!(m.read_u32(0xE000_EDA0), Ok(SIZE_256));
    assert_eq!(m.read_u32(0xE000_ED94), Ok(5));
}

#[test]
fn vectored_faults_enter_hardfault() {
    let cfg = Config {
        vector_faults: true,
        ..Config::default()
    };
    // 0: ldr r2, [r0]; 1: udf #3; 2: push {r4, lr}; 3: handler: bkpt #1
    let code = [0x6802, 0xDE03, 0xB510, 0xBE01];
    let handler = Stop::Breakpoint { pc: at(3), imm: 1 };
    let stacked_pc = |m: &mut Machine| m.read_u32(m.r[13] + 24).unwrap();
    // A bus fault: the frame is stacked with the faulting PC.
    let mut m = machine_with(cfg, &code, &[(3, 3)]);
    m.r[0] = 0x4000_0000;
    assert_eq!(m.run(10), handler);
    assert_eq!((m.ipsr, m.r[13], m.r[14]), (3, SP - 32, 0xFFFF_FFF9));
    assert_eq!(stacked_pc(&mut m), at(0));
    // UDF too.
    let mut m = machine_with(cfg, &code, &[(3, 3)]);
    m.r[15] = at(1);
    assert_eq!(m.run(10), handler);
    assert_eq!(stacked_pc(&mut m), at(1));
    // A stack overflow into a no-access guard: stacking fails as well, but
    // the handler runs (the MPU is off in HardFault) with SP on the frame.
    let guard = 11 << 1 | 1; // 4 KiB, no access: all of RAM below SP
    let mut m = machine_with(cfg, &code, &[(3, 3)]);
    mpu(&mut m, 0, 0x2000_0000, guard, 5);
    m.r[15] = at(2);
    assert_eq!(m.run(10), handler);
    assert_eq!((m.ipsr, m.r[13]), (3, SP - 32));
    assert_eq!(stacked_pc(&mut m), 0, "nothing was stacked");
    // The same overflow on IRQ entry: SP moves once, HardFault preempts the IRQ.
    let mut m = machine_with(cfg, &[0xE7FE, 0xBE02, 0xBE01], &[(3, 2), (16, 1)]);
    mpu(&mut m, 0, 0x2000_0000, guard, 5);
    m.enable_irq(0);
    m.pend_irq(0);
    assert_eq!(m.run(10), Stop::Breakpoint { pc: at(2), imm: 1 });
    assert_eq!((m.ipsr, m.r[13]), (3, SP - 32));
    // A fault in HardFault is lockup: the machine stops.
    let mut m = machine_with(cfg, &[0xDE00, 0x6802], &[(3, 1)]);
    m.r[0] = 0x4000_0000;
    assert_eq!(
        m.run(10),
        Stop::Fault {
            pc: at(1),
            fault: Fault::Bus { addr: 0x4000_0000 }
        }
    );
    // Without vector_faults the same faults stop the machine.
    let mut m = machine(&code);
    m.r[15] = at(1);
    assert_eq!(m.run(10), Stop::Undefined { pc: at(1), imm: 3 });
}
