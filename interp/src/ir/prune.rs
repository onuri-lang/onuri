//! `ir::prune`: guaranteed removal of unused items (RFC-0012 §4.9, ADR-0012 decision 3,
//! spec/ir-v0.md section 8.1).
//!
//! One IR-to-IR pass after the frontend, the verifier and the capability checker, and before
//! every consumer: [`crate::interp::Machine::new`] and each backend's `lower` call it, so
//! checking still sees (and reports errors in) code that no root reaches.
//!
//! **Roots.** The `entry` function; every `handler(..)` function (`interrupt(n)`, `kernel`);
//! every `export("sym")` function; and every IR symbol a consumer names besides these (its
//! runtime, its vector table, the generated shim), which the consumer passes as `runtime`.
//! An address-taken function (RFC-0012 §4.9 root 4) is kept through the `func.addr` edge:
//! every function whose address kept code takes is kept, and `call_indirect` reaches no other
//! (RFC-0011 section 4.2). A panic hook becomes a root when one exists (see [`refs`], whose
//! match has no wildcard, so a new instruction cannot be added without deciding its edges).
//!
//! **Edges.** From a kept function: `call` targets, `call_extern` targets, `func.addr`
//! targets and `global.addr` targets (globals and `rodata`). Destructors and the generated functions of a std
//! collection are reached through these: the frontend lowers every drop and every collection
//! method to an explicit `call`. A global's initializer is a literal and holds no address
//! (RFC-0012 §4.1), so globals have no outgoing edges.
//!
//! **Result.** Every function, global, `rodata` object and `extern fn` not reached is removed;
//! the survivors keep their order. Then [`closed`] checks that no survivor refers to a removed
//! item: a miss in the root list is a build failure (`internal` error naming both), never a
//! call to removed code. [`require`] does the same for a symbol a consumer looks up by name.

use std::collections::{HashMap, HashSet};

use super::{Func, Module, Op};
use crate::Diag;

/// The items that survive pruning, by IR name (with the `@`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kept<'m> {
    pub fns: HashSet<&'m str>,
    pub globals: HashSet<&'m str>,
    pub externs: HashSet<&'m str>,
}

/// One reference from an instruction to a module item.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ref<'a> {
    Fn(&'a str),
    Extern(&'a str),
    Global(&'a str),
}

/// The item `op` refers to, if any: the edges of the reachability graph.
pub fn refs(op: &Op) -> Option<Ref<'_>> {
    match op {
        Op::Call(f, _) => Some(Ref::Fn(f)),
        Op::CallExtern(e, _) => Some(Ref::Extern(e)),
        Op::GlobalAddr(g) => Some(Ref::Global(g)),
        // The address of an export (RFC-0014): the function is already a root, but the edge
        // keeps the graph closed under every reference.
        Op::FuncAddr(f) => Some(Ref::Fn(f)),
        // `call_indirect` reaches only functions whose `func.addr` some kept code takes, so the
        // `func.addr` edge above keeps every function it can call (RFC-0011 section 4.2).
        Op::CallIndirect(..) | Op::FnPtrNull(_) | Op::FnPtrIsNull(_) => None,
        // No other instruction names a module item. Listed one by one on purpose: an
        // instruction added to `Op` must be placed here (RFC-0012 §4.9 hard failure).
        Op::Const(..)
        | Op::Bin(..)
        | Op::Not(_)
        | Op::Cmp(..)
        | Op::Zext(..)
        | Op::Sext(..)
        | Op::Trunc(..)
        | Op::IntToPtr(..)
        | Op::ElemAddr(..)
        | Op::FieldAddr(..)
        | Op::CopyBytes(..)
        | Op::StackAlloc(_)
        | Op::HeapAlloc(_)
        | Op::HeapAllocN(..)
        | Op::HeapTryAllocN(..)
        | Op::HeapFree(_)
        | Op::Load(_)
        | Op::Store(..)
        | Op::VolatileLoad(_)
        | Op::VolatileStore(..)
        | Op::AtomicLoad(_)
        | Op::AtomicStore(..)
        | Op::AtomicAdd { .. }
        | Op::CriticalEnter
        | Op::CriticalExit
        | Op::BoundsCheck(..)
        | Op::GpuLocalId(_)
        | Op::GpuWorkgroupId(_)
        | Op::GpuBarrier
        | Op::GpuSharedAlloc(_)
        | Op::FBin(..)
        | Op::FNeg(_)
        | Op::FCvt(..) => None,
    }
}

/// The roots of `m`: `entry`, every handler, every export, then each name of `runtime` that
/// `m` defines (a function, global, `rodata` or extern), in that order.
pub fn roots<'m>(m: &'m Module, runtime: &[&str]) -> Vec<Ref<'m>> {
    let mut r: Vec<Ref<'m>> = m
        .fns
        .iter()
        .filter(|f| {
            f.attrs.entry
                || f.attrs.interrupt.is_some()
                || f.attrs.kernel
                || f.attrs.export.is_some()
        })
        .map(|f| Ref::Fn(f.name.as_str()))
        .collect();
    for &n in runtime {
        if let Some(f) = m.func(n) {
            r.push(Ref::Fn(f.name.as_str()));
        }
        if let Some(g) = m.globals.iter().find(|g| g.name == n) {
            r.push(Ref::Global(g.name.as_str()));
        }
        if let Some(e) = m.ext(n) {
            r.push(Ref::Extern(e.name.as_str()));
        }
    }
    r
}

/// Everything reachable from the roots of `m` (see [`roots`]).
pub fn reach<'m>(m: &'m Module, runtime: &[&str]) -> Kept<'m> {
    let fns: HashMap<&str, &'m Func> = m.fns.iter().map(|f| (f.name.as_str(), f)).collect();
    let globals: HashSet<&str> = m.globals.iter().map(|g| g.name.as_str()).collect();
    let externs: HashSet<&str> = m.externs.iter().map(|e| e.name.as_str()).collect();
    let mut k = Kept::default();
    let mut work: Vec<&'m Func> = Vec::new();
    let visit = |r: Ref<'m>, k: &mut Kept<'m>, work: &mut Vec<&'m Func>| match r {
        Ref::Fn(f) => {
            if let Some(&func) = fns.get(f)
                && k.fns.insert(f)
            {
                work.push(func);
            }
        }
        Ref::Extern(e) => {
            if externs.contains(e) {
                k.externs.insert(e);
            }
        }
        Ref::Global(g) => {
            if globals.contains(g) {
                k.globals.insert(g);
            }
        }
    };
    for r in roots(m, runtime) {
        visit(r, &mut k, &mut work);
    }
    while let Some(f) = work.pop() {
        for i in f.blocks.iter().flat_map(|b| &b.insts) {
            if let Some(r) = refs(&i.op) {
                visit(r, &mut k, &mut work);
            }
        }
    }
    k
}

/// The module with only the items reachable from its roots, in their original order.
/// `runtime` names the IR symbols the consumer refers to besides `entry`, handlers and exports.
/// Fails (an `internal` error) if a survivor refers to a removed item.
pub fn prune(m: &Module, runtime: &[&str]) -> Result<Module, Diag> {
    let k = reach(m, runtime);
    closed_in(m, &k)?;
    let out = Module {
        externs: m
            .externs
            .iter()
            .filter(|e| k.externs.contains(e.name.as_str()))
            .cloned()
            .collect(),
        globals: m
            .globals
            .iter()
            .filter(|g| k.globals.contains(g.name.as_str()))
            .cloned()
            .collect(),
        fns: m
            .fns
            .iter()
            .filter(|f| k.fns.contains(f.name.as_str()))
            .cloned()
            .collect(),
        c_library: m.c_library,
        std_colls: m.std_colls,
        struct_defs: m.struct_defs.clone(),
    };
    Ok(out)
}

/// The hard failure: every reference in `m` names an item `m` defines. After [`prune`], a
/// failure means a root is missing from the root list.
pub fn closed(m: &Module) -> Result<(), Diag> {
    let all = Kept {
        fns: m.fns.iter().map(|f| f.name.as_str()).collect(),
        globals: m.globals.iter().map(|g| g.name.as_str()).collect(),
        externs: m.externs.iter().map(|e| e.name.as_str()).collect(),
    };
    check_refs(m, &all, false)
}

/// [`closed`] for the module `m` restricted to the items of `k`, without building it: what
/// [`prune`] checks, and the interpreter, which runs `m` with only `k` callable. A reference
/// to an item `m` never defined is a `verify` error (`unknown function`, …), not the pass's.
pub fn closed_in(m: &Module, k: &Kept) -> Result<(), Diag> {
    check_refs(m, k, true)
}

/// `unknown`: a reference to an item `m` does not define is a `verify` error, not the pass's.
fn check_refs(m: &Module, k: &Kept, unknown: bool) -> Result<(), Diag> {
    m.with_index(|| check_refs_indexed(m, k, unknown))
}

fn check_refs_indexed(m: &Module, k: &Kept, unknown: bool) -> Result<(), Diag> {
    for f in m.fns.iter().filter(|f| k.fns.contains(f.name.as_str())) {
        for i in f.blocks.iter().flat_map(|b| &b.insts) {
            let (kind, to, ok, defined) = match refs(&i.op) {
                None => continue,
                Some(Ref::Fn(t)) => ("function", t, k.fns.contains(t), m.func(t).is_some()),
                Some(Ref::Extern(t)) => ("extern", t, k.externs.contains(t), m.ext(t).is_some()),
                Some(Ref::Global(t)) => (
                    "global",
                    t,
                    k.globals.contains(t),
                    m.globals.iter().any(|g| g.name == t),
                ),
            };
            if ok {
                continue;
            }
            if unknown && !defined {
                return Err(
                    Diag::new("verify", i.line, format!("unknown {kind} `{to}`"))
                        .with("fn", f.name.clone()),
                );
            }
            return Err(Diag::new(
                "internal",
                i.line,
                format!(
                    "ir::prune: `{}` refers to {kind} `{to}`, which is not in the pruned \
                     module (a root is missing from the root list)",
                    f.name
                ),
            )
            .with("fn", f.name.clone())
            .with("ref", to));
        }
    }
    Ok(())
}

/// The hard failure for references from outside the IR: `by` (a backend runtime, a vector
/// table, a generated shim) looks up each of `syms` by name, so each must be in `m` after
/// pruning. Pass every such symbol to [`prune`] as `runtime` so it is a root.
pub fn require(m: &Module, by: &str, syms: &[&str]) -> Result<(), Diag> {
    m.with_index(|| {
        require_where(by, syms, |s| {
            m.func(s).is_some() || m.ext(s).is_some() || m.globals.iter().any(|g| g.name == s)
        })
    })
}

/// [`require`] for the module restricted to the items of `k` (the interpreter's view).
pub fn require_in(k: &Kept, by: &str, syms: &[&str]) -> Result<(), Diag> {
    require_where(by, syms, |s| {
        k.fns.contains(s) || k.externs.contains(s) || k.globals.contains(s)
    })
}

fn require_where(by: &str, syms: &[&str], kept: impl Fn(&str) -> bool) -> Result<(), Diag> {
    for &s in syms {
        if !kept(s) {
            return Err(Diag::new(
                "internal",
                0,
                format!(
                    "ir::prune: {by} refers to `{s}`, which is not in the pruned module \
                     (a root is missing from the root list)"
                ),
            )
            .with("by", by)
            .with("ref", s));
        }
    }
    Ok(())
}
