//! ADR-0010 criterion 3b: the Thumb-2 encoder and assembler written in Onuri
//! (`selfhost/thumb2`) must give the code the Rust `Asm::finish` gives, on
//! the interpreter and as a native x86-64 executable (`cg-x64`).
//!
//! Inputs (`Case`) come from three places:
//! - every image of the oracle suite (`common/oracle.rs`, `programs()`): the
//!   stream lowering hands its assembler, from `lower_traced`;
//! - assembler cases built here: relaxation, literal pools, data and every
//!   error `finish` reports;
//! - a sweep of single instructions over registers, immediates and offsets,
//!   run in the encoder's list mode against `try_encode`, errors included.
//!
//! The Onuri output (see `selfhost/thumb2/asm.onu`) is compared word for
//! word with the Rust result. A mismatch or a failed run fails the test;
//! nothing is skipped.
//!
//! A plain `cargo test` runs every case natively, and on the interpreter the
//! assembler cases, the sweep and every 16th oracle program (all its
//! images). The full interpreter run (every image) is the CI job's:
//!
//! ```text
//! ONURI_SELFHOST_FULL=1 cargo test --release -p cg-thumb --test selfhost -- --nocapture
//! ```
//!
//! which prints [`PASS_LINE`] when every case matched.

mod common;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use cg_thumb::lower::{AsmTrace, IRQS, Image, lower_traced};
use cg_thumb::{Addr, Asm, Code, Cond, DpOp, Error, Inst, MemOp, Operand, Reg, ShiftOp};
use cg_thumb::{inst_to_words, try_encode};
use common::oracle::{input, module, opts_for, program_of, programs};
use onuri_interp::front::Candidate;
use onuri_interp::front::modules::compile_dir;
use onuri_interp::host::TaskHost;
use onuri_interp::interp::{Machine, Outcome, STACK_BYTES};
use onuri_interp::ir::Module;

/// Printed by the full interpreter run when every case matched; the CI job greps for it.
const PASS_LINE: &str = "selfhost thumb2: full interpreter run matches the Rust encoder";

/// The interpreter's default sample: every this-many-th oracle program.
const SAMPLE_EVERY: usize = 16;

/// One input of the Onuri encoder and the output the Rust encoder implies.
pub struct Case {
    pub name: String,
    pub input: Vec<u32>,
    pub want: Vec<u32>,
}

/// First word of the list mode: encode each instruction on its own.
const LIST_MODE: u32 = 0xFFFF_FFFF;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

pub fn encoder() -> Module {
    compile_dir(&root().join("selfhost/thumb2"), Candidate::A)
        .unwrap_or_else(|d| panic!("selfhost/thumb2: {}", d.to_json()))
        .module
}

/// `(kind, value)` of an error, as the Onuri encoder writes it.
fn error_words(e: Error) -> [u32; 2] {
    match e {
        Error::BadReg(r) => [1, r.0 as u32],
        Error::BadImm(v) => [2, v],
        Error::BadOffset(o) => [3, o as u32],
        Error::BadRegList(l) => [4, l as u32],
        Error::UnboundLabel(l) => [5, l.0 as u32],
        Error::LabelRebound(l) => [6, l.0 as u32],
        Error::BadVector(v) => panic!("the assembler never reports BadVector({v})"),
    }
}

/// The Onuri output for a finished `Code`.
fn code_words(c: &Code) -> Vec<u32> {
    let mut w = vec![0, c.bytes.len() as u32];
    w.extend(c.bytes.iter().map(|&b| u32::from(b)));
    w.push(c.label_count() as u32);
    w.extend((0..c.label_count()).map(|l| c.offset(cg_thumb::Label(l)).unwrap_or(u32::MAX)));
    w
}

fn finish_words(r: Result<Code, Error>) -> Vec<u32> {
    match r {
        Ok(c) => code_words(&c),
        Err(e) => [&[1][..], &error_words(e)].concat(),
    }
}

fn asm_case(name: &str, a: Asm) -> Case {
    let input = a.to_words();
    Case {
        name: name.into(),
        input,
        want: finish_words(a.finish()),
    }
}

/// The case of one oracle image. The code must also be what the image holds:
/// its loadable segment (file offset 84) is the vector table, then exactly
/// this code.
pub fn image_case(name: &str, img: &Image, t: AsmTrace) -> Case {
    let table = 4 * (16 + IRQS as usize);
    let seg = u32::from_le_bytes(img.elf[52 + 16..52 + 20].try_into().unwrap()) as usize;
    assert_eq!(seg, table + t.code.bytes.len(), "{name}: segment size");
    assert_eq!(
        &img.elf[84 + table..84 + seg],
        &t.code.bytes[..],
        "{name}: the image holds the code"
    );
    Case {
        name: name.into(),
        input: t.words,
        want: code_words(&t.code),
    }
}

/// How many instructions (items that are not labels, pools or data) a stream holds.
pub fn instructions(words: &[u32]) -> usize {
    let pools = words[1] as usize;
    let mut k = 2;
    for _ in 0..pools {
        k += 1 + words[k] as usize;
    }
    let items = words[k] as usize;
    k += 1;
    let mut n = 0;
    for _ in 0..items {
        let len = match words[k] {
            0 => 8,
            1 => 3,
            2 => 2,
            3 => 4,
            4 | 5 => 2,
            6 => 2 + (words[k + 1] as usize).div_ceil(4),
            x => panic!("bad item kind {x}"),
        };
        n += usize::from(words[k] <= 3);
        k += len;
    }
    assert_eq!(k, words.len(), "the stream ends after its items");
    n
}

// ---------------------------------------------------------------- assembler cases

fn movw() -> Inst {
    Inst::Movw {
        rd: Reg::R0,
        imm: 1,
    }
}

/// Assembler behaviour the oracle images may not reach: both branch widths
/// in both directions, cascading relaxation, literal ranges and sharing,
/// explicit pools, data, and every error `finish` reports.
pub fn asm_cases() -> Vec<Case> {
    let mut v = Vec::new();

    let mut a = Asm::new();
    let (back, fwd) = (a.label(), a.label());
    a.bind(back);
    a.inst(Inst::Nop);
    a.b(Cond::Al, back);
    a.b(Cond::Eq, fwd);
    a.inst(Inst::Nop);
    a.bind(fwd);
    a.inst(Inst::Bx { rm: Reg::LR });
    v.push(asm_case("short-branches", a));

    let mut a = Asm::new();
    let f = a.label();
    a.bl(f);
    a.inst(Inst::Nop);
    a.bind(f);
    a.inst(Inst::Bx { rm: Reg::LR });
    v.push(asm_case("bl", a));

    let mut a = Asm::new();
    let (t, u) = (a.label(), a.label());
    a.b(Cond::Eq, t);
    a.b(Cond::Al, u);
    for _ in 0..127 {
        a.inst(Inst::Nop);
    }
    a.bind(t);
    for _ in 0..1100 {
        a.inst(Inst::Nop);
    }
    a.bind(u);
    v.push(asm_case("relaxation-cascades", a));

    // Conditional and unconditional branches backwards and forwards at the
    // edges of the 16-bit ranges, each in its own stream.
    for (cond, nops) in [
        (Cond::Ne, 126),
        (Cond::Ne, 127),
        (Cond::Ne, 128),
        (Cond::Al, 1022),
        (Cond::Al, 1023),
        (Cond::Al, 1024),
    ] {
        for back in [false, true] {
            let mut a = Asm::new();
            let l = a.label();
            if back {
                a.bind(l);
            } else {
                a.b(cond, l);
            }
            for _ in 0..nops {
                a.inst(Inst::Nop);
            }
            if back {
                a.b(cond, l);
            } else {
                a.bind(l);
            }
            let dir = if back { "back" } else { "fwd" };
            v.push(asm_case(&format!("branch-{cond:?}-{nops}-{dir}"), a));
        }
    }

    let mut a = Asm::new();
    a.ldr_lit(Reg::R0, 0xdead_beef);
    a.ldr_lit(Reg::R1, 0xdead_beef);
    a.ldr_lit(Reg::R8, 7);
    a.inst(Inst::Bx { rm: Reg::LR });
    v.push(asm_case("literal-pool-at-end", a));

    let mut a = Asm::new();
    let over = a.label();
    a.ldr_lit(Reg::R0, 1);
    a.b(Cond::Al, over);
    a.pool();
    a.bind(over);
    a.inst(Inst::Bx { rm: Reg::LR });
    a.pool(); // empty: places nothing
    a.ldr_lit(Reg::R2, 2);
    a.inst(Inst::Nop);
    v.push(asm_case("explicit-pools", a));

    let mut a = Asm::new();
    let after = a.label();
    a.data(&[1, 2, 3]);
    a.bind(after);
    a.ldr_lit(Reg::R0, 9);
    a.data(&[0xfe, 0xdc, 0xba, 0x98, 0x76]);
    v.push(asm_case("raw-data", a));

    for n in [254, 255, 256, 600, 1020, 1021, 1100] {
        let mut a = Asm::new();
        a.ldr_lit(Reg::R0, 5);
        for _ in 0..n {
            a.inst(movw());
        }
        v.push(asm_case(&format!("literal-range-{n}"), a));
    }

    let mut a = Asm::new();
    let l = a.label();
    a.b(Cond::Ne, l);
    v.push(asm_case("err-unbound-label", a));

    let mut a = Asm::new();
    let (l, m) = (a.label(), a.label());
    a.inst(Inst::Nop);
    a.bl(m);
    a.b(Cond::Ne, l);
    v.push(asm_case("err-unbound-bl", a));

    let mut a = Asm::new();
    let (l, m) = (a.label(), a.label());
    a.bind(m);
    a.bind(l);
    a.bind(l);
    a.bind(m);
    a.inst(Inst::Bkpt(0));
    v.push(asm_case("err-label-rebound", a));

    let mut a = Asm::new();
    a.inst(Inst::Nop);
    a.inst(Inst::Mov {
        rd: Reg::R0,
        op2: Operand::Imm(0x1234_5678),
        s: false,
    });
    a.inst(Inst::Bx { rm: Reg::PC });
    v.push(asm_case("err-encoding", a));

    let mut a = Asm::new();
    let unused = a.label();
    let _ = unused;
    a.inst(Inst::Wfi);
    v.push(asm_case("unbound-but-unused", a));

    v.push(asm_case("empty", Asm::new()));
    v
}

// ---------------------------------------------------------------- instruction sweep

const REGS: &[u8] = &[0, 1, 7, 8, 12, 13, 14, 15, 16];
const FEW_REGS: &[u8] = &[0, 7, 8, 13, 14, 15];
const IMMS: &[u32] = &[
    0,
    1,
    3,
    7,
    8,
    200,
    255,
    256,
    508,
    511,
    512,
    1020,
    1024,
    4095,
    4096,
    0xFFFF,
    0x1_0000,
    0x00AB_00AB,
    0xAB00_AB00,
    0xABAB_ABAB,
    0x0003_FC00,
    0x8000_0000,
    0xFF00_0000,
    0x1234_5678,
    0xFFFF_FFFF,
];
const OFFSETS: &[i32] = &[
    -0x100_0002,
    -0x100_0000,
    -0x10_0002,
    -0x10_0000,
    -4096,
    -4095,
    -2050,
    -2048,
    -258,
    -256,
    -255,
    -4,
    -1,
    0,
    1,
    2,
    4,
    254,
    256,
    1020,
    1022,
    1024,
    2046,
    2048,
    4095,
    4096,
    0xF_FFFE,
    0x10_0000,
    0xFF_FFFE,
    0x100_0000,
];

fn reg(r: u8) -> Reg {
    Reg(r)
}

/// Every instruction form over a grid of operands, valid and invalid.
pub fn sweep() -> Vec<Inst> {
    use Inst::*;
    let mut v = Vec::new();
    let ops2 = || {
        REGS.iter()
            .map(|&r| Operand::Reg(reg(r)))
            .chain(IMMS.iter().map(|&i| Operand::Imm(i)))
    };
    let dps = [
        DpOp::Add,
        DpOp::Sub,
        DpOp::Rsb,
        DpOp::And,
        DpOp::Orr,
        DpOp::Eor,
        DpOp::Adc,
        DpOp::Sbc,
    ];
    for op in dps {
        for &rd in REGS {
            for &rn in REGS {
                for op2 in ops2() {
                    for s in [false, true] {
                        v.push(Dp {
                            op,
                            rd: reg(rd),
                            rn: reg(rn),
                            op2,
                            s,
                        });
                    }
                }
            }
        }
    }
    for &rd in REGS {
        for op2 in ops2() {
            for s in [false, true] {
                v.push(Mov {
                    rd: reg(rd),
                    op2,
                    s,
                });
                v.push(Mvn {
                    rd: reg(rd),
                    op2,
                    s,
                });
            }
        }
        v.push(Cmp {
            rn: reg(rd),
            op2: Operand::Imm(0),
        });
        for op2 in ops2() {
            v.push(Cmp { rn: reg(rd), op2 });
        }
        for imm in [0u16, 1, 0xFFF, 0x1000, 0xABCD, 0xFFFF] {
            v.push(Movw { rd: reg(rd), imm });
            v.push(Movt { rd: reg(rd), imm });
        }
        v.push(Bx { rm: reg(rd) });
        v.push(Blx { rm: reg(rd) });
        v.push(MrsPrimask { rd: reg(rd) });
        v.push(MsrPrimask { rn: reg(rd) });
    }
    for &a in FEW_REGS {
        for &b in FEW_REGS {
            for &c in FEW_REGS {
                let (a, b, c) = (reg(a), reg(b), reg(c));
                for s in [false, true] {
                    for op in [ShiftOp::Lsl, ShiftOp::Lsr, ShiftOp::Asr] {
                        v.push(Shift {
                            op,
                            rd: a,
                            rn: b,
                            rm: c,
                            s,
                        });
                    }
                    v.push(Mul {
                        rd: a,
                        rn: b,
                        rm: c,
                        s,
                    });
                }
                v.push(Sdiv {
                    rd: a,
                    rn: b,
                    rm: c,
                });
                v.push(Udiv {
                    rd: a,
                    rn: b,
                    rm: c,
                });
                for &d in &[0u8, 1, 8, 15] {
                    v.push(Umull {
                        rdlo: a,
                        rdhi: b,
                        rn: c,
                        rm: reg(d),
                    });
                    v.push(Smull {
                        rdlo: a,
                        rdhi: b,
                        rn: c,
                        rm: reg(d),
                    });
                }
                for offset in [0u32, 4, 2, 1020, 1024] {
                    v.push(Ldrex {
                        rt: a,
                        rn: b,
                        offset,
                    });
                    v.push(Strex {
                        rd: a,
                        rt: b,
                        rn: c,
                        offset,
                    });
                }
            }
        }
    }
    let mems = [
        MemOp::Ldr,
        MemOp::Ldrb,
        MemOp::Ldrh,
        MemOp::Ldrsb,
        MemOp::Ldrsh,
        MemOp::Str,
        MemOp::Strb,
        MemOp::Strh,
    ];
    let mem_offs = [
        -256, -255, -4, -1, 0, 1, 2, 3, 4, 31, 62, 64, 124, 128, 1020, 1024, 4095, 4096,
    ];
    for op in mems {
        for &rt in FEW_REGS {
            for &rn in FEW_REGS {
                for off in mem_offs {
                    v.push(Mem {
                        op,
                        rt: reg(rt),
                        addr: Addr::Imm { rn: reg(rn), off },
                    });
                }
                for &rm in FEW_REGS {
                    for shift in [0, 1, 3, 4] {
                        v.push(Mem {
                            op,
                            rt: reg(rt),
                            addr: Addr::Reg {
                                rn: reg(rn),
                                rm: reg(rm),
                                shift,
                            },
                        });
                    }
                }
            }
        }
    }
    let conds = [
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
    ];
    for &offset in OFFSETS {
        for cond in conds {
            v.push(B { cond, offset });
        }
        v.push(Bl { offset });
        for &rt in FEW_REGS {
            v.push(LdrLit {
                rt: reg(rt),
                offset,
            });
        }
    }
    for regs in [
        0u16, 1, 0x80, 0x100, 0x1000, 0x2000, 0x4000, 0x8000, 0x40FF, 0x80FF, 0x4010, 0x8010,
        0x0F00, 0x0FF0, 0xC000, 0xA000, 0x5FFF, 0x9FFF, 0xDFFF, 0xFFFF,
    ] {
        v.push(Push { regs });
        v.push(Pop { regs });
    }
    for imm in [0u8, 1, 0x7F, 0xFF] {
        v.push(Udf(imm));
        v.push(Bkpt(imm));
    }
    v.extend([Dmb, Dsb, Isb, Cpsid, Cpsie, Nop, Wfi]);
    v
}

/// The sweep in list-mode cases of at most `n` instructions each (a native
/// run takes its input on the command line).
pub fn sweep_cases(n: usize) -> Vec<Case> {
    sweep()
        .chunks(n)
        .enumerate()
        .map(|(k, part)| {
            let mut input = vec![LIST_MODE, part.len() as u32];
            let mut want = Vec::new();
            for i in part {
                input.extend(inst_to_words(i));
                match try_encode(i) {
                    Ok(b) => {
                        want.extend([0, b.len() as u32]);
                        want.extend(b.iter().map(|&x| u32::from(x)));
                    }
                    Err(e) => {
                        want.push(1);
                        want.extend(error_words(e));
                    }
                }
            }
            Case {
                name: format!("sweep#{k}"),
                input,
                want,
            }
        })
        .collect()
}

// ---------------------------------------------------------------- running

/// The first differing word, for the failure message.
fn first_diff(want: &[u32], got: &[u32]) -> String {
    let i = (0..want.len().max(got.len()))
        .find(|&i| want.get(i) != got.get(i))
        .unwrap_or(0);
    let at = |v: &[u32]| v.get(i).map_or("<end>".into(), |x| format!("{x:#x}"));
    let ctx = |v: &[u32]| {
        format!(
            "{:x?}",
            &v[i.saturating_sub(4).min(v.len())..(i + 4).min(v.len())]
        )
    };
    format!(
        "word {i}: rust {} onuri {} (rust near {}, onuri near {})",
        at(want),
        at(got),
        ctx(want),
        ctx(got)
    )
}

/// Asserts that every result matches; reports all mismatches at once.
pub fn check(results: &[(String, Vec<u32>, Vec<u32>)], how: &str) {
    let fails: Vec<String> = results
        .iter()
        .filter(|(_, want, got)| want != got)
        .map(|(name, want, got)| format!("{name}: {}", first_diff(want, got)))
        .collect();
    assert!(
        fails.is_empty(),
        "{how}: {} of {} inputs differ from the Rust encoder:\n{}",
        fails.len(),
        results.len(),
        fails.join("\n")
    );
}

/// Runs every case on the interpreter, on a few threads with the interpreter's stack.
pub fn run_interpreter(m: &Module, cases: &[Case]) -> Vec<(String, Vec<u32>, Vec<u32>)> {
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let chunk = cases.len().div_ceil(workers).max(1);
    std::thread::scope(|s| {
        let handles: Vec<_> = cases
            .chunks(chunk)
            .map(|part| {
                std::thread::Builder::new()
                    .stack_size(STACK_BYTES)
                    .spawn_scoped(s, move || {
                        part.iter()
                            .map(|c| {
                                let mut vm = Machine::new(m, TaskHost::new(c.input.clone()))
                                    .unwrap_or_else(|d| panic!("{}: {}", c.name, d.to_json()));
                                match vm.run_entry() {
                                    Ok(Outcome::Returned(_)) => {}
                                    Ok(other) => panic!("{}: ended with {other:?}", c.name),
                                    Err(d) => panic!("{}: {}", c.name, d.to_json()),
                                }
                                (c.name.clone(), c.want.clone(), vm.host.output.clone())
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap()
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    })
}

/// Runs every case on the encoder lowered to an x86-64 executable.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub fn run_x86_64(m: &Module, cases: &[Case]) -> Vec<(String, Vec<u32>, Vec<u32>)> {
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};

    /// Removes the executable however the run ends, a failed assertion included.
    struct TempExe(PathBuf);
    impl Drop for TempExe {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    let elf = cg_x64::lower::lower(m).expect("selfhost/thumb2 lowers to x86-64");
    let exe =
        TempExe(std::env::temp_dir().join(format!("onuri-selfhost-thumb2-{}", std::process::id())));
    let path = &exe.0;
    std::fs::write(path, elf).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let chunk = cases.len().div_ceil(workers).max(1);
    std::thread::scope(|s| {
        let handles: Vec<_> = cases
            .chunks(chunk)
            .map(|part| {
                s.spawn(move || {
                    part.iter()
                        .map(|c| {
                            let out = Command::new(path)
                                .args(c.input.iter().map(u32::to_string))
                                .stdout(Stdio::piped())
                                .stderr(Stdio::piped())
                                .output()
                                .unwrap_or_else(|e| panic!("{}: {e}", c.name));
                            assert!(
                                out.status.success(),
                                "{}: {:?} {}",
                                c.name,
                                out.status,
                                String::from_utf8_lossy(&out.stderr)
                            );
                            let got: Vec<u32> = String::from_utf8(out.stdout)
                                .unwrap()
                                .lines()
                                .map(|l| l.parse().unwrap())
                                .collect();
                            (c.name.clone(), c.want.clone(), got)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    })
}

// ---------------------------------------------------------------- the tests

/// The oracle images to assemble: every image of every program, or (`sample`) every image of
/// every [`SAMPLE_EVERY`]th program in suite order. Returns the cases and (programs, images,
/// instructions in the images).
fn image_cases(sample: bool) -> (Vec<Case>, [usize; 3]) {
    let ps = programs();
    let mut order: Vec<&str> = Vec::new();
    for (n, _) in &ps {
        if !order.contains(&program_of(n)) {
            order.push(program_of(n));
        }
    }
    let keep: HashSet<&str> = order
        .iter()
        .enumerate()
        .filter(|(k, _)| !sample || k % SAMPLE_EVERY == 0)
        .map(|(_, n)| *n)
        .collect();
    let mut insts = 0;
    let cases: Vec<Case> = ps
        .iter()
        .filter(|(n, _)| keep.contains(program_of(n)))
        .map(|(name, src)| {
            let m = module(src);
            let (img, t) = lower_traced(&m, &opts_for(input(src)))
                .unwrap_or_else(|d| panic!("{name}: {}", d.to_json()));
            insts += instructions(&t.words);
            image_case(name, &img, t)
        })
        .collect();
    let counts = [keep.len(), cases.len(), insts];
    (cases, counts)
}

/// The assembler cases and the sweep. A native run takes its input on the command line: keep
/// each sweep part small.
fn other_cases() -> Vec<Case> {
    let mut v = asm_cases();
    v.extend(sweep_cases(1000));
    v
}

fn report(how: &str, counts: [usize; 3], results: &[(String, Vec<u32>, Vec<u32>)]) {
    check(results, how);
    let [progs, images, insts] = counts;
    eprintln!(
        "selfhost thumb2 ({how}): {images} images of {progs} oracle programs ({insts} \
         instructions), {} assembler cases and {} swept instructions match the Rust encoder",
        asm_cases().len(),
        sweep().len()
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn encoder_on_x86_64_matches_rust() {
    let (mut cases, counts) = image_cases(false);
    cases.extend(other_cases());
    let results = run_x86_64(&encoder(), &cases);
    report("x86-64", counts, &results);
}

/// Every 16th program by default; every image with `ONURI_SELFHOST_FULL=1` (the CI job).
#[test]
fn encoder_on_the_interpreter_matches_rust() {
    let full = std::env::var("ONURI_SELFHOST_FULL").is_ok_and(|v| v == "1");
    let (mut cases, counts) = image_cases(!full);
    cases.extend(other_cases());
    let results = run_interpreter(&encoder(), &cases);
    let how = if full {
        "interpreter, full"
    } else {
        "interpreter, sample"
    };
    report(how, counts, &results);
    if full {
        let all = programs().len();
        assert_eq!(counts[1], all, "the full run assembles every image");
        eprintln!("{PASS_LINE} ({all} images)");
    }
}

/// The cases beyond the oracle images reach every error the Rust encoder and assembler report
/// (the images themselves all assemble), and the sweep has both widths of every form that has
/// two.
#[test]
fn cases_cover_every_error() {
    let mut kinds = HashSet::new();
    for c in asm_cases() {
        if c.want[0] == 1 {
            kinds.insert(c.want[1]);
        }
    }
    let (mut ok, mut sizes) = (0, HashSet::new());
    for i in sweep() {
        match try_encode(&i) {
            Ok(b) => {
                ok += 1;
                sizes.insert((inst_to_words(&i)[0], b.len()));
            }
            Err(e) => {
                kinds.insert(error_words(e)[0]);
            }
        }
    }
    assert_eq!(kinds, (1..=6).collect(), "error kinds reached");
    assert!(ok > 10_000, "{ok} valid swept instructions");
    // Dp, Mov, Mvn, Shift, Mul, Cmp, B, Mem, LdrLit, Push and Pop have 16- and 32-bit forms.
    for v in [0, 1, 2, 5, 6, 11, 12, 16, 17, 18, 19] {
        assert!(
            sizes.contains(&(v, 2)) && sizes.contains(&(v, 4)),
            "variant {v}"
        );
    }
}

/// The interpreter's default sample is every 16th program, all its images.
#[test]
fn interpreter_sample_is_every_16th_program() {
    let (_, [progs, images, _]) = image_cases(true);
    let (_, [all, ..]) = image_cases(false);
    assert_eq!(progs, all.div_ceil(SAMPLE_EVERY));
    assert!(images >= progs);
}
