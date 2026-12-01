//! Capability checker (spec/ir-v0.md section 6): stage 0's novel feature.

use std::collections::{HashMap, HashSet};

use crate::Diag;
use crate::ir::*;

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    /// Stack bound in bytes for each `no_heap` function (E3).
    pub stack_bounds: Vec<(String, u64)>,
}

fn cap_err(cap: &str, f: &Func, line: usize, msg: impl Into<String>) -> Diag {
    Diag::new("capability", line, msg)
        .with("cap", cap)
        .with("fn", f.name.clone())
}

/// How to fix a call from a `no_heap` function to `c`, which lacks `no_heap`.
fn fix(c: &str, when: &str) -> String {
    let n = c.trim_start_matches('@');
    format!(
        "mark `{n}` with `#[cap(no_heap)]` if {when}, or write `#![cap(no_heap)]` for the whole file"
    )
}

fn insts(f: &Func) -> impl Iterator<Item = &Inst> {
    f.blocks.iter().flat_map(|b| b.insts.iter())
}

fn callees(f: &Func) -> impl Iterator<Item = (&str, usize)> {
    insts(f).filter_map(|i| match &i.op {
        Op::Call(c, _) => Some((c.as_str(), i.line)),
        _ => None,
    })
}

fn reachable<'a>(m: &'a Module, roots: impl Iterator<Item = &'a Func>) -> HashSet<&'a str> {
    let mut seen = HashSet::new();
    let mut stack: Vec<&Func> = roots.collect();
    while let Some(f) = stack.pop() {
        if seen.insert(f.name.as_str()) {
            stack.extend(callees(f).filter_map(|(c, _)| m.func(c)));
        }
    }
    seen
}

pub fn check(m: &Module) -> Result<Report, Vec<Diag>> {
    let mut errs = Vec::new();

    // Rules for `no_heap` / `gpu` functions (E1, E2, G1).
    for f in m.fns.iter().filter(|f| f.attrs.is_no_heap()) {
        let cap = if f.attrs.gpu { "gpu" } else { "no_heap" };
        for i in insts(f) {
            match &i.op {
                Op::HeapAlloc(_) => {
                    errs.push(cap_err(cap, f, i.line, "heap allocation").with("inst", "heap.alloc"))
                }
                Op::HeapFree(_) => {
                    errs.push(cap_err(cap, f, i.line, "heap free").with("inst", "heap.free"))
                }
                Op::Call(c, _) => match m.func(c) {
                    None => errs.push(Diag::new(
                        "verify",
                        i.line,
                        format!("unknown function `{c}`"),
                    )),
                    Some(g) if !g.attrs.is_no_heap() => errs.push(
                        cap_err(
                            cap,
                            f,
                            i.line,
                            format!(
                                "calls `{c}`, which is not `cap(no_heap)`; {}",
                                fix(c, "it does not use the heap")
                            ),
                        )
                        .with("via", format!("{} -> {c}", f.name)),
                    ),
                    _ => {}
                },
                Op::CallExtern(c, _) => match m.ext(c) {
                    None => errs.push(Diag::new("verify", i.line, format!("unknown extern `{c}`"))),
                    Some(e) if !e.attrs.is_no_heap() => errs.push(cap_err(
                        cap,
                        f,
                        i.line,
                        format!(
                            "calls extern `{c}`, which is not `cap(no_heap)`; {}",
                            fix(c, "the host does not allocate there")
                        ),
                    )),
                    _ => {}
                },
                _ => {}
            }
        }
    }

    // Recursion and stack bounds (E3, G1).
    let mut bounds = HashMap::new();
    let mut report = Report::default();
    for f in m.fns.iter().filter(|f| f.attrs.is_no_heap()) {
        match stack_bound(m, f, &mut Vec::new(), &mut bounds) {
            Ok(b) => report.stack_bounds.push((f.name.clone(), b)),
            Err(d) => {
                if !errs.contains(&d) {
                    errs.push(d)
                }
            }
        }
    }

    // Shared state between interrupt and main context (E8).
    let irq = reachable(m, m.fns.iter().filter(|f| f.attrs.interrupt.is_some()));
    if !irq.is_empty() {
        let main = reachable(m, m.fns.iter().filter(|f| f.attrs.entry));
        let mut touched: HashMap<&str, (bool, bool)> = HashMap::new();
        let mut plain: Vec<(&str, &Func, usize)> = Vec::new();
        for f in &m.fns {
            let (in_irq, in_main) = (
                irq.contains(f.name.as_str()),
                main.contains(f.name.as_str()),
            );
            if !in_irq && !in_main {
                continue;
            }
            let depth = match critical_depths(f) {
                Ok(d) => d,
                Err(d) => {
                    errs.push(d);
                    continue;
                }
            };
            for i in insts(f) {
                let (Op::GlobalAddr(g), Some(p)) = (&i.op, &i.dest) else {
                    continue;
                };
                let e = touched.entry(g).or_default();
                e.0 |= in_irq;
                e.1 |= in_main;
                // Every value derived from the address (element and field addresses).
                let mut derived: HashSet<&str> = HashSet::from([p.as_str()]);
                loop {
                    let n = derived.len();
                    for j in insts(f) {
                        if let (Op::ElemAddr(x, _) | Op::FieldAddr(x, _), Some(d)) =
                            (&j.op, &j.dest)
                            && derived.contains(x.as_str())
                        {
                            derived.insert(d);
                        }
                    }
                    if derived.len() == n {
                        break;
                    }
                }
                // A use outside `critical` that is not an atomic access is a plain access.
                for (b, k, j) in
                    f.blocks.iter().enumerate().flat_map(|(b, bl)| {
                        bl.insts.iter().enumerate().map(move |(k, j)| (b, k, j))
                    })
                {
                    let atomic_ptr = match &j.op {
                        Op::AtomicLoad(x)
                        | Op::AtomicStore(x, _)
                        | Op::AtomicAdd { ptr: x, .. } => Some(x.as_str()),
                        _ => None,
                    };
                    let uses = operands(&j.op).into_iter().filter(|x| derived.contains(x));
                    let non_atomic = uses
                        .enumerate()
                        .any(|(n, x)| n > 0 || Some(x) != atomic_ptr);
                    // The address escapes (stored as a value or passed to a call): plain even
                    // inside `critical`, since it may be used after the section ends.
                    let escapes = match &j.op {
                        Op::Store(_, v)
                        | Op::AtomicStore(_, v)
                        | Op::AtomicAdd { val: v, .. }
                        | Op::VolatileStore(_, v) => derived.contains(v.as_str()),
                        Op::Call(_, a) | Op::CallExtern(_, a) => {
                            a.iter().any(|x| derived.contains(x.as_str()))
                        }
                        _ => false,
                    };
                    if escapes
                        || (non_atomic
                            && !matches!(j.op, Op::ElemAddr(..) | Op::FieldAddr(..))
                            && depth[b][k] == 0)
                    {
                        plain.push((g, f, j.line));
                    }
                }
                // Returning the address or passing it as a block argument loses track of it:
                // count it as plain.
                for bl in &f.blocks {
                    if let Term::Ret(Some(v)) = &bl.term
                        && derived.contains(v.as_str())
                    {
                        plain.push((g, f, bl.term_line));
                    }
                    let args: Vec<&String> = match &bl.term {
                        Term::Br(_, a) => a.iter().collect(),
                        Term::CondBr(_, (_, a), (_, b)) => a.iter().chain(b).collect(),
                        Term::Switch(_, (_, a), cases) => {
                            a.iter().chain(cases.iter().flat_map(|c| &c.1.1)).collect()
                        }
                        _ => Vec::new(),
                    };
                    if args.iter().any(|a| derived.contains(a.as_str())) {
                        plain.push((g, f, bl.term_line));
                    }
                }
            }
        }
        for (g, f, line) in plain {
            if touched.get(g) == Some(&(true, true)) {
                errs.push(
                    Diag::new("capability", line, format!("`{g}` is shared between interrupt and main code; use atomic.load/store or a critical section (E8)"))
                        .with("fn", f.name.clone())
                        .with("global", g),
                );
            }
        }
    }

    if errs.is_empty() {
        Ok(report)
    } else {
        Err(errs)
    }
}

/// Critical-section depth before each instruction, `[block][inst]`, along the control flow.
/// Paths that join with different depths, and an exit without an enter, are errors.
fn critical_depths(f: &Func) -> Result<Vec<Vec<u32>>, Diag> {
    let mut at_entry: Vec<Option<u32>> = vec![None; f.blocks.len()];
    let mut out = vec![Vec::new(); f.blocks.len()];
    let mut work = vec![0];
    if f.blocks.is_empty() {
        return Ok(out);
    }
    at_entry[0] = Some(0);
    while let Some(b) = work.pop() {
        let bl = &f.blocks[b];
        let mut d = at_entry[b].unwrap();
        out[b].clear();
        for i in &bl.insts {
            out[b].push(d);
            match i.op {
                Op::CriticalEnter => d += 1,
                Op::CriticalExit if d == 0 => {
                    return Err(Diag::new(
                        "verify",
                        i.line,
                        "critical.exit without critical.enter",
                    )
                    .with("fn", f.name.clone()));
                }
                Op::CriticalExit => d -= 1,
                _ => {}
            }
        }
        let targets: Vec<&String> = match &bl.term {
            Term::Br(l, _) => vec![l],
            Term::CondBr(_, (a, _), (b, _)) => vec![a, b],
            Term::Switch(_, (d, _), cases) => std::iter::once(d)
                .chain(cases.iter().map(|c| &c.1.0))
                .collect(),
            _ => Vec::new(),
        };
        for l in targets {
            let Some(t) = f.blocks.iter().position(|x| &x.label == l) else {
                continue;
            };
            match at_entry[t] {
                None => {
                    at_entry[t] = Some(d);
                    work.push(t);
                }
                Some(e) if e != d => {
                    return Err(Diag::new(
                        "verify",
                        bl.term_line,
                        format!("critical-section depth differs on paths into `^{l}`"),
                    )
                    .with("fn", f.name.clone()));
                }
                _ => {}
            }
        }
    }
    // Unreachable blocks: treat as outside any critical section.
    for (b, bl) in f.blocks.iter().enumerate() {
        if at_entry[b].is_none() {
            out[b] = vec![0; bl.insts.len()];
        }
    }
    Ok(out)
}

/// The values an instruction reads.
fn operands(op: &Op) -> Vec<&str> {
    match op {
        Op::Bin(_, _, a, b)
        | Op::Cmp(_, a, b)
        | Op::ElemAddr(a, b)
        | Op::Store(a, b)
        | Op::VolatileStore(a, b)
        | Op::AtomicStore(a, b)
        | Op::AtomicAdd { ptr: a, val: b, .. }
        | Op::BoundsCheck(a, b)
        | Op::FBin(_, a, b) => vec![a, b],
        Op::Not(a)
        | Op::Zext(_, a)
        | Op::Sext(_, a)
        | Op::Trunc(_, a)
        | Op::IntToPtr(a, _)
        | Op::FieldAddr(a, _)
        | Op::HeapFree(a)
        | Op::Load(a)
        | Op::VolatileLoad(a)
        | Op::AtomicLoad(a)
        | Op::FNeg(a)
        | Op::FCvt(_, a) => vec![a],
        Op::CopyBytes(a, b, c) => vec![a, b, c],
        Op::Call(_, a) | Op::CallExtern(_, a) => a.iter().map(String::as_str).collect(),
        Op::Const(..)
        | Op::GlobalAddr(_)
        | Op::StackAlloc(_)
        | Op::HeapAlloc(_)
        | Op::CriticalEnter
        | Op::CriticalExit
        | Op::GpuLocalId(_)
        | Op::GpuWorkgroupId(_)
        | Op::GpuBarrier
        | Op::GpuSharedAlloc(_) => vec![],
    }
}

fn frame(f: &Func) -> u64 {
    insts(f)
        .map(|i| match &i.op {
            Op::StackAlloc(t) => t.size(),
            _ => 0,
        })
        .sum()
}

fn stack_bound<'a>(
    m: &'a Module,
    f: &'a Func,
    path: &mut Vec<&'a str>,
    memo: &mut HashMap<&'a str, u64>,
) -> Result<u64, Diag> {
    if let Some(b) = memo.get(f.name.as_str()) {
        return Ok(*b);
    }
    if let Some(pos) = path.iter().position(|n| *n == f.name) {
        let cycle = &path[pos..];
        let funcs: Vec<&Func> = cycle.iter().filter_map(|n| m.func(n)).collect();
        if f.attrs.gpu || funcs.iter().any(|g| g.attrs.gpu) {
            return Err(cap_err(
                "gpu",
                f,
                f.line,
                "recursion is not allowed under `cap(gpu)`",
            )
            .with("via", cycle.join(" -> ")));
        }
        let Some(depth) = funcs
            .iter()
            .filter_map(|g| g.attrs.bound)
            .max()
            .filter(|_| funcs.iter().all(|g| g.attrs.bound.is_some()))
        else {
            return Err(cap_err(
                "no_heap",
                f,
                f.line,
                "unbounded recursion; add `bound(N)` to every function in the cycle",
            )
            .with("via", cycle.join(" -> ")));
        };
        // `bound(N)`: at most N active frames of each function in the cycle. The path already
        // counts each frame once, so add N-1 more rounds of the cycle.
        // ponytail: whole-cycle frame times depth; tighten per call site if bounds get too loose.
        return Ok(funcs.iter().map(|g| frame(g)).sum::<u64>() * (depth.max(1) as u64 - 1));
    }
    path.push(&f.name);
    let mut deepest = 0;
    for (c, _) in callees(f) {
        if let Some(g) = m.func(c) {
            deepest = deepest.max(stack_bound(m, g, path, memo)?);
        }
    }
    path.pop();
    let b = frame(f) + deepest;
    memo.insert(&f.name, b);
    Ok(b)
}
