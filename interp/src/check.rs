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
            for b in &f.blocks {
                // ponytail: global pointers are tracked only within one function and critical sections only within one block; add dataflow when a litmus needs it.
                let mut addr: HashMap<&str, &str> = HashMap::new();
                let mut critical = false;
                for i in &b.insts {
                    let ptr = match &i.op {
                        Op::GlobalAddr(g) => {
                            if let Some(d) = &i.dest {
                                addr.insert(d, g);
                            }
                            None
                        }
                        Op::ElemAddr(p, _) => {
                            if let (Some(d), Some(g)) = (&i.dest, addr.get(p.as_str()).copied()) {
                                addr.insert(d, g);
                            }
                            None
                        }
                        Op::CriticalEnter => {
                            critical = true;
                            None
                        }
                        Op::CriticalExit => {
                            critical = false;
                            None
                        }
                        Op::Load(p) | Op::Store(p, _) => Some((p, !critical)),
                        Op::AtomicLoad(p)
                        | Op::AtomicStore(p, _)
                        | Op::AtomicAdd { ptr: p, .. } => Some((p, false)),
                        _ => None,
                    };
                    if let Some((p, is_plain)) = ptr
                        && let Some(g) = addr.get(p.as_str())
                    {
                        let e = touched.entry(g).or_default();
                        e.0 |= in_irq;
                        e.1 |= in_main;
                        if is_plain {
                            plain.push((g, f, i.line));
                        }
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
