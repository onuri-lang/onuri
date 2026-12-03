//! Coverage: what a set of programs exercises, so the generated programs can be compared with
//! the hand-written oracle corpora.
//!
//! Three views:
//! - **IR keys**: the oracle coverage keys of `cg-x64/tests/corpus` (instruction by operation,
//!   overflow mode and operand type), plus *combination* keys the per-instruction gate cannot
//!   see: call argument counts (past the 8 argument registers of AAPCS64 and SysV), float
//!   arguments, frame sizes, switch sizes, block parameter counts, recursion, loads and stores
//!   by type, dynamic `copy.bytes` counts.
//! - **A64 forms**: the encoding form ([`cg_a64::Form`]) of every word in the text segment of
//!   the `cg-a64` image (runtime routines included, for both sides alike).
//! - **Thumb instructions**: each instruction `cg-thumb` hands its assembler, by variant and
//!   operation (`Dp.Add`, `Mem.Ldrb.reg`), from `lower_traced`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use onuri_interp::ir::{Module, Op, Term, Ty};

use crate::corpus;

pub type Counts = BTreeMap<String, u64>;

/// Counts key `k`; a key naming an unknown type (`.?`: `value_types` does not follow
/// `heap.alloc` results) is not a key of its own.
fn bump(c: &mut Counts, k: impl Into<String>) {
    let k = k.into();
    if !k.ends_with(".?") {
        *c.entry(k).or_default() += 1;
    }
}

fn bucket(n: u64, edges: &[u64]) -> String {
    let mut lo = 0;
    for &e in edges {
        if n < e {
            return format!("{lo}..{e}");
        }
        lo = e;
    }
    format!("{lo}+")
}

/// The IR coverage keys of `m` (each counted once per occurrence).
pub fn ir_keys(m: &Module, c: &mut Counts) {
    let callers: HashMap<&str, BTreeSet<&str>> = {
        let mut g: HashMap<&str, BTreeSet<&str>> = HashMap::new();
        for f in &m.fns {
            for b in &f.blocks {
                for i in &b.insts {
                    if let Op::Call(t, _) = &i.op {
                        g.entry(f.name.as_str()).or_default().insert(t.as_str());
                    }
                }
            }
        }
        g
    };
    for f in &m.fns {
        let ty = corpus::value_types(m, f);
        let mut frame = 0u64;
        for b in &f.blocks {
            if !b.params.is_empty() {
                bump(
                    c,
                    format!(
                        "+BlockParams.{}",
                        bucket(b.params.len() as u64, &[4, 8, 16])
                    ),
                );
            }
            for i in &b.insts {
                if let Some(keys) = corpus::op_keys(&i.op, &ty) {
                    for k in keys {
                        bump(c, k);
                    }
                }
                let tn = |v: &String| corpus::ty_name(ty.get(v));
                match &i.op {
                    Op::Call(g, a) => {
                        bump(
                            c,
                            format!("+Call.args.{}", bucket(a.len() as u64, &[1, 5, 9, 13])),
                        );
                        let floats = a
                            .iter()
                            .filter(|v| matches!(ty.get(*v), Some(Ty::Float { .. })))
                            .count() as u64;
                        let ints = a.len() as u64 - floats;
                        if floats > 8 {
                            bump(c, "+Call.float-args>8");
                        }
                        if ints > 8 {
                            bump(c, "+Call.int-args>8");
                        }
                        if a.iter().any(|v| matches!(ty.get(v), Some(Ty::Ptr { .. }))) {
                            bump(c, "+Call.ptr-arg");
                        }
                        let rec = *g == f.name
                            || callers
                                .get(g.as_str())
                                .is_some_and(|s| s.contains(f.name.as_str()));
                        if rec {
                            bump(c, "+Call.recursive");
                        }
                    }
                    Op::StackAlloc(t) => frame += t.size().unwrap_or(0),
                    Op::Load(p) => bump(c, format!("+Load.{}", ptr_to(ty.get(p)))),
                    Op::Store(p, _) => bump(c, format!("+Store.{}", ptr_to(ty.get(p)))),
                    Op::ElemAddr(_, x) => bump(c, format!("+ElemAddr.index.{}", tn(x))),
                    Op::CopyBytes(_, _, n) => {
                        let konst =
                            f.blocks.iter().flat_map(|b| &b.insts).any(|j| {
                                j.dest.as_ref() == Some(n) && matches!(j.op, Op::Const(..))
                            });
                        bump(
                            c,
                            if konst {
                                "+CopyBytes.const"
                            } else {
                                "+CopyBytes.dynamic"
                            },
                        );
                    }
                    Op::BoundsCheck(x, _) => bump(c, format!("+BoundsCheck.{}", tn(x))),
                    Op::GlobalAddr(g) => {
                        if let Some(gl) = m.globals.iter().find(|x| x.name == *g) {
                            bump(
                                c,
                                if gl.bytes.is_some() {
                                    "+GlobalAddr.rodata-bytes"
                                } else if gl.elems.is_some() {
                                    "+GlobalAddr.rodata-typed"
                                } else {
                                    "+GlobalAddr.global"
                                },
                            );
                        }
                    }
                    _ => {}
                }
            }
            bump(c, corpus::term_key(&b.term));
            if let Term::Switch(_, _, cases) = &b.term {
                bump(
                    c,
                    format!(
                        "+Switch.cases.{}",
                        bucket(cases.len() as u64, &[1, 8, 32, 64])
                    ),
                );
            }
        }
        if frame > 0 {
            bump(
                c,
                format!("+Frame.{}", bucket(frame, &[256, 4096, 65536, 1 << 20])),
            );
        }
        bump(
            c,
            format!(
                "+Fn.params.{}",
                bucket(f.params.len() as u64, &[1, 5, 9, 13])
            ),
        );
    }
}

fn ptr_to(t: Option<&Ty>) -> String {
    match t {
        Some(Ty::Ptr { pointee, .. }) => corpus::ty_name(Some(pointee)),
        _ => "?".into(),
    }
}

/// The encoding forms of the text segment of a `cg-a64` image.
pub fn a64_forms(m: &Module, c: &mut Counts) {
    let Ok(elf) = cg_a64::lower::lower(m) else {
        return;
    };
    for w in exec_words(&elf) {
        match cg_a64::Form::ALL.iter().find(|f| f.matches(w)) {
            Some(f) => bump(c, f.name()),
            None => bump(c, "(no form)"),
        }
    }
}

/// The little-endian words of every executable PT_LOAD segment of an ELF64 file.
fn exec_words(elf: &[u8]) -> Vec<u32> {
    let u16_at = |o: usize| u16::from_le_bytes([elf[o], elf[o + 1]]) as usize;
    let u32_at = |o: usize| u32::from_le_bytes(elf[o..o + 4].try_into().unwrap());
    let u64_at = |o: usize| u64::from_le_bytes(elf[o..o + 8].try_into().unwrap()) as usize;
    let mut out = Vec::new();
    if elf.len() < 64 {
        return out;
    }
    let (phoff, phentsize, phnum) = (u64_at(0x20), u16_at(0x36), u16_at(0x38));
    for k in 0..phnum {
        let ph = phoff + k * phentsize;
        if ph + 56 > elf.len() {
            break;
        }
        let (kind, flags) = (u32_at(ph), u32_at(ph + 4));
        if kind != 1 || flags & 1 == 0 {
            continue;
        }
        let (off, size) = (u64_at(ph + 8), u64_at(ph + 32));
        let end = (off + size).min(elf.len());
        out.extend(
            elf[off..end]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|w| u32::from_le_bytes(*w)),
        );
    }
    out
}

const THUMB_INSTS: [&str; 33] = [
    "Dp",
    "Mov",
    "Mvn",
    "Movw",
    "Movt",
    "Shift",
    "Mul",
    "Umull",
    "Smull",
    "Sdiv",
    "Udiv",
    "Cmp",
    "B",
    "Bl",
    "Bx",
    "Blx",
    "Mem",
    "LdrLit",
    "Push",
    "Pop",
    "Ldrex",
    "Strex",
    "Dmb",
    "Dsb",
    "Isb",
    "Cpsid",
    "Cpsie",
    "MrsPrimask",
    "MsrPrimask",
    "Udf",
    "Nop",
    "Wfi",
    "Bkpt",
];

/// The instructions `cg-thumb` assembles for `m` with `input`.
pub fn thumb_insts(m: &Module, o: &cg_thumb::lower::Options, c: &mut Counts) {
    let Ok((_, trace)) = cg_thumb::lower::lower_traced(m, o) else {
        return;
    };
    let w = &trace.words;
    // [labels, pools, (len, words..)*, items, item*]
    let mut at = 1;
    let pools = w[at] as usize;
    at += 1;
    for _ in 0..pools {
        at += 1 + w[at] as usize;
    }
    let items = w[at] as usize;
    at += 1;
    for _ in 0..items {
        match w[at] {
            0 => {
                let f = &w[at + 1..at + 8];
                let name = THUMB_INSTS.get(f[0] as usize).copied().unwrap_or("?");
                let key = match name {
                    "Dp" => format!(
                        "Dp.{}.{}{}",
                        f[1],
                        if f[4] == 1 { "imm" } else { "reg" },
                        if f[6] == 1 { ".s" } else { "" }
                    ),
                    "Mov" | "Mvn" => format!("{name}.{}", if f[2] == 1 { "imm" } else { "reg" }),
                    "Shift" => format!("Shift.{}", f[1]),
                    "Cmp" => format!("Cmp.{}", if f[2] == 1 { "imm" } else { "reg" }),
                    "B" => format!("B.cond{}", f[1]),
                    "Mem" => format!("Mem.{}.{}", f[1], if f[3] == 0 { "imm" } else { "reg" }),
                    n => n.to_string(),
                };
                bump(c, key);
                at += 8;
            }
            1 => {
                bump(c, format!("B.label.cond{}", w[at + 1]));
                at += 3;
            }
            2 => {
                bump(c, "Bl.label");
                at += 2;
            }
            3 => {
                bump(c, "LdrLit.pool");
                at += 4;
            }
            4 | 5 => at += 2,
            6 => at += 2 + (w[at + 1] as usize).div_ceil(4),
            _ => break,
        }
    }
}

/// Keys in `a` that `b` lacks.
pub fn only_in<'a>(a: &'a Counts, b: &Counts) -> Vec<&'a String> {
    a.keys().filter(|k| !b.contains_key(*k)).collect()
}
