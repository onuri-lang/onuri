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

/// Externs that block the calling thread: never reached from `nonblocking` code.
const BLOCKING: &[&str] = &["@net_recv", "@net_wait", "@wfi", "@ui_next_event"];

fn insts(f: &Func) -> impl Iterator<Item = &Inst> {
    f.blocks.iter().flat_map(|b| b.insts.iter())
}

/// The functions `f` may call, with the line of each call: every `call` target, and for each
/// `call_indirect` every function the pointer may hold (RFC-0011 section 4.2, E3): the
/// address-taken functions whose own pointer type [`coerces`] to the pointer's type. The
/// verifier keeps a pointer's type on every flow ([`fnptr_flows`]), so the set is complete for
/// pointers IR code makes; foreign data never has a `no_heap` pointer type (the boundary rule
/// in `check`), so through such a type it is complete without exception.
fn callees<'a>(m: &'a Module, f: &'a Func) -> Vec<(&'a str, usize)> {
    let mut out = Vec::new();
    let mut ty = None;
    for i in insts(f) {
        match &i.op {
            Op::Call(c, _) => out.push((c.as_str(), i.line)),
            Op::CallIndirect(p, _) => {
                let ty = ty.get_or_insert_with(|| value_types(m, &m.structs(), f));
                if let Some(Ty::FnPtr(sig)) = ty.get(p.as_str()) {
                    out.extend(
                        indirect_targets(m, sig)
                            .into_iter()
                            .map(|g| (g.name.as_str(), i.line)),
                    );
                }
            }
            _ => {}
        }
    }
    out
}

/// Whether a `call_indirect` through a pointer of type `sig` checks the class of its target
/// at run time (ADR-0022): when the type carries `cap(no_heap)` or `cap(ui_thread)`. A plain
/// pointer type may hold a foreign function (a C callback, an `Option<unsafe fn>` field), which
/// is in no table; its calls are not checked, and the rules that read the target set already
/// treat a call through it like a call of foreign code (RFC-0011 §10.7 I5).
pub fn checks_class(sig: &FnSig) -> bool {
    sig.no_heap || sig.ui_thread
}

/// Whether `g` may be the target of a class-checked `call_indirect` through `sig`: it is an
/// address-taken function (not exported) whose own pointer type converts to `sig`.
pub fn in_class(g: &Func, sig: &FnSig) -> bool {
    g.attrs.export.is_none()
        && coerces(
            &Ty::FnPtr(Box::new(g.sig())),
            &Ty::FnPtr(Box::new(sig.clone())),
        )
}

/// The static pointer type of every `call_indirect` in `m`, keyed by the instruction's
/// address (`&Inst as *const _ as usize`), for the interpreter's class check (ADR-0022).
pub fn call_indirect_types(m: &Module) -> HashMap<usize, FnSig> {
    let mut out = HashMap::new();
    let st = m.structs();
    for f in &m.fns {
        let ty = value_types(m, &st, f);
        for i in insts(f) {
            if let Op::CallIndirect(p, _) = &i.op
                && let Some(Ty::FnPtr(s)) = ty.get(p.as_str())
            {
                out.insert(i as *const Inst as usize, (**s).clone());
            }
        }
    }
    out
}

/// The address-taken functions a pointer of type `sig` may hold.
fn indirect_targets<'a>(m: &'a Module, sig: &FnSig) -> Vec<&'a Func> {
    m.address_taken()
        .into_iter()
        .filter(|g| {
            coerces(
                &Ty::FnPtr(Box::new(g.sig())),
                &Ty::FnPtr(Box::new(sig.clone())),
            )
        })
        .collect()
}

/// Whether a value of type `from` may be passed where `to` is expected: equal up to pointer
/// address spaces, and a function pointer may change capabilities by value in one direction
/// only (RFC-0011 section 4.2): it may drop `cap(no_heap)` (a promise) and gain
/// `cap(ui_thread)` (a demand), never the reverse. The parameter and result types of the
/// pointer types match exactly, and nothing converts behind a pointer or inside an aggregate.
pub fn coerces(from: &Ty, to: &Ty) -> bool {
    match (from, to) {
        (Ty::FnPtr(a), Ty::FnPtr(b)) => {
            a.params == b.params
                && a.ret == b.ret
                && (a.no_heap || !b.no_heap)
                && (!a.ui_thread || b.ui_thread)
        }
        _ => same_but_space(from, to),
    }
}

/// Where a value of type `from` flows into a slot of type `to` (a `ret`, a block argument, a
/// `store`, a `copy.bytes`) and either holds a function pointer, the types must agree by
/// [`coerces`]: a function pointer never changes its signature on the way (RFC-0011 section
/// 4.2), which keeps [`indirect_targets`] complete. Every other type is [`value_rules`]'.
fn fnptr_flow(from: &Ty, to: &Ty) -> bool {
    !(from.has_fnptr() || to.has_fnptr()) || coerces(from, to)
}

/// Every place a function pointer value flows, checked with [`fnptr_flow`].
fn fnptr_flows(f: &Func, ty: &HashMap<&str, Ty>, errs: &mut Vec<Diag>) {
    let mut bad = |line: usize, what: String, from: &Ty, to: &Ty| {
        let (from, to) = fmt_pair(from, to);
        errs.push(verify_err(
            f,
            line,
            format!(
                "{what}: {from} where {to} is expected; a function pointer keeps its type (RFC-0011 4.2)"
            ),
        ))
    };
    let pointee = |p: &str| match ty.get(p) {
        Some(Ty::Ptr { pointee, .. }) => Some((**pointee).clone()),
        _ => None,
    };
    for i in insts(f) {
        match &i.op {
            Op::Store(p, v) | Op::AtomicStore(p, v) | Op::VolatileStore(p, v) => {
                if let (Some(to), Some(from)) = (pointee(p), ty.get(v.as_str()))
                    && !fnptr_flow(from, &to)
                {
                    bad(i.line, format!("store to {p}"), from, &to);
                }
            }
            Op::CopyBytes(d, s, _) => {
                // Through memory: the element types are equal (no conversion behind a pointer).
                if let (Some(to), Some(from)) = (pointee(d), pointee(s))
                    && (to.has_fnptr() || from.has_fnptr())
                    && !same_but_space(&from, &to)
                {
                    bad(i.line, format!("copy.bytes {s} to {d}"), &from, &to);
                }
            }
            _ => {}
        }
    }
    let index = block_index(f);
    for b in &f.blocks {
        let line = b.term_line;
        if let Term::Ret(Some(v)) = &b.term
            && let Some(from) = ty.get(v.as_str())
            && !fnptr_flow(from, &f.ret)
        {
            bad(line, format!("ret {v}"), from, &f.ret);
        }
        for (l, args) in jumps(&b.term) {
            let Some(t) = index.get(l.as_str()).map(|&k| &f.blocks[k]) else {
                continue;
            };
            for (a, (pn, pt)) in args.iter().zip(&t.params) {
                if let Some(from) = ty.get(a.as_str())
                    && !fnptr_flow(from, pt)
                {
                    bad(line, format!("block argument {a} to ^{l}({pn})"), from, pt);
                }
            }
        }
    }
}

/// Where a pointer value points, as far as one function can tell (for [`pointer_steps`]).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Prov {
    /// A whole object: `stack.alloc`, `heap.alloc`, `global.addr`, `gpu.shared_alloc`
    /// (`interior` false), or one field of an object, `field.addr` (`interior` true).
    One { interior: bool },
    /// An element of an array: from `elem.addr`, or `heap.alloc_n`'s run of elements.
    /// `interior` when the array may lie inside a struct, next to fields of other types.
    Elem { interior: bool },
    /// A parameter, a block parameter, a load, a call result or `inttoptr`: anything.
    Unknown,
}

impl Prov {
    fn interior(self) -> bool {
        match self {
            Prov::One { interior } | Prov::Elem { interior } => interior,
            Prov::Unknown => true,
        }
    }
}

/// The number of scalar slots of `t` (what `copy.bytes` counts).
fn slots(t: &Ty) -> u64 {
    match t {
        Ty::Array(e, n) => slots(e).saturating_mul(*n),
        Ty::Struct(_, fs) => fs.iter().map(slots).fold(0, u64::saturating_add),
        Ty::Unit => 0,
        _ => 1,
    }
}

/// Address arithmetic stays inside what a pointer points at (review of #128, H1): early
/// errors for the relabels a function writes in plain sight. Without them, `elem.addr` on a
/// field pointer, or an index past an array that is a struct field, reaches the next field,
/// and memory of one type is used as another: a plain function pointer's bits written over a
/// `cap(no_heap)` field (as an element of a function-pointer array, #207, or as a `u64`
/// through an integer array next to it, #221) and loaded as `cap(no_heap)`. These rules are
/// not what soundness rests on (ADR-0022 decision 4): a pointer this function cannot trace (a
/// parameter, a load, a call result) may still be stepped, as a slice is, and the class check
/// at `call_indirect` (`fnptr_class`) catches what gets through.
///
/// - **Every type:** `elem.addr` with an index that is not the constant 0 steps only from a
///   pointer to an array element (`elem.addr`, `heap.alloc_n`, or anything this function
///   cannot see, such as a slice parameter); never from a pointer to one object or one field
///   (`stack.alloc`, `heap.alloc`, `global.addr`, `field.addr` of a type that is not an array).
/// - **Memory that holds a function pointer** and may lie inside a struct (from `field.addr`,
///   or a pointer this function cannot trace): `elem.addr` into an array takes a constant
///   index below its length or an index checked by a dominating `bounds.check` against a
///   constant no larger than the length; stepping from an element pointer is not allowed,
///   except from `%q = elem.addr %a, c` (constant `c`, `%a` a pointer to `[E; n]`) by an index
///   `x` with `c + x < n` shown the same way (a constant, or a dominating `bounds.check %x`
///   against a constant no larger than `n - c`): that step is the index `c + x` into `%a`,
///   which the previous rule accepts (the frontend's `for g in &s.cbs`, #228);
///   `copy.bytes` copies a constant count of at most the pointee's slots. Past the end of a
///   whole object (`stack.alloc`, `heap.alloc_n`, …) is outside it, which is already an error
///   in the interpreter and undefined natively (section 4, `elem.addr`). A struct written by
///   name only holds what its definition holds ([`Structs::has_fnptr`], #207).
/// - **Memory of any type inside a struct that holds a function pointer** in some field, as
///   far as this function derives it (`field.addr` from a pointer to such a struct, then
///   `field.addr`, `elem.addr` and block arguments: `near` in the code; #221): only literal
///   constants out of bounds are refused, a `const` `elem.addr` index outside `0..len` of an
///   array that no dominating `bounds.check` guards (the frontend's `s.arr[7]`) and a `const`
///   `copy.bytes` count above the pointee's slots. A dynamic or computed index and a step from
///   an element pointer stay allowed: they are how the frontend iterates and slices an array
///   field (`for x in &s.arr`, `&s.arr[k..n]`), and the class check covers them (ADR-0038
///   decision 12).
fn pointer_steps(f: &Func, st: &Structs, ty: &HashMap<&str, Ty>, errs: &mut Vec<Diag>) {
    let konst: HashMap<&str, i128> = insts(f)
        .filter_map(|i| match (&i.dest, &i.op) {
            (Some(d), Op::Const(_, Lit::Int(v))) => Some((d.as_str(), *v)),
            _ => None,
        })
        .collect();
    let pointee = |p: &str| match ty.get(p) {
        Some(Ty::Ptr { pointee, .. }) => Some((**pointee).clone()),
        _ => None,
    };
    let mut prov: HashMap<&str, Prov> = HashMap::new();
    // Uses may come before definitions in block order: repeat until nothing changes.
    loop {
        let mut changed = false;
        for i in insts(f) {
            let Some(d) = i.dest.as_deref() else { continue };
            let p = match &i.op {
                Op::StackAlloc(_)
                | Op::HeapAlloc(_)
                | Op::GlobalAddr(_)
                | Op::GpuSharedAlloc(_) => Prov::One { interior: false },
                Op::HeapAllocN(..) => Prov::Elem { interior: false },
                Op::FieldAddr(..) => Prov::One { interior: true },
                Op::ElemAddr(b, _) => Prov::Elem {
                    interior: prov
                        .get(b.as_str())
                        .copied()
                        .unwrap_or(Prov::Unknown)
                        .interior(),
                },
                _ => continue,
            };
            if prov.insert(d, p) != Some(p) {
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let of = |v: &str| prov.get(v).copied().unwrap_or(Prov::Unknown);
    // `near`: pointers this function derives from a pointer to a struct that holds a function
    // pointer in some field (#221), by `field.addr`, then `field.addr`, `elem.addr` and block
    // arguments. A worklist over the derivations, linear in the function.
    let index = block_index(f);
    let mut derived: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut work: Vec<&str> = Vec::new();
    for bl in &f.blocks {
        for i in &bl.insts {
            if let (Some(d), Op::FieldAddr(b, _) | Op::ElemAddr(b, _)) = (i.dest.as_deref(), &i.op)
            {
                derived.entry(b.as_str()).or_default().push(d);
                if matches!(i.op, Op::FieldAddr(..)) && pointee(b).is_some_and(|t| st.has_fnptr(&t))
                {
                    work.push(d);
                }
            }
        }
        for (l, args) in jumps(&bl.term) {
            if let Some(t) = index.get(l.as_str()).map(|&k| &f.blocks[k]) {
                for (a, (pn, _)) in args.iter().zip(&t.params) {
                    derived.entry(a.as_str()).or_default().push(pn.as_str());
                }
            }
        }
    }
    let mut near: HashSet<&str> = HashSet::new();
    while let Some(v) = work.pop() {
        if near.insert(v) {
            work.extend(derived.get(v).into_iter().flatten().copied());
        }
    }
    let near = |v: &str| near.contains(v);
    // `bounds.check %i, %n` with a constant `%n`, by position, for the dominance test.
    let idom = idoms(f);
    let dominates = |a: usize, mut b: usize| loop {
        if a == b {
            return true;
        }
        match idom[b] {
            Some(p) if p != b => b = p,
            _ => return false,
        }
    };
    let checked = |at_b: usize, at_k: usize, idx: &str, len: u64| {
        f.blocks.iter().enumerate().any(|(b, bl)| {
            bl.insts.iter().enumerate().any(|(k, i)| {
                matches!(&i.op, Op::BoundsCheck(x, n)
                    if x == idx && konst.get(n.as_str()).is_some_and(|n| *n >= 0 && (*n as u64) <= len))
                    && ((b == at_b && k < at_k) || (b != at_b && dominates(b, at_b)))
            })
        })
    };
    // `%q = elem.addr %a, %c` with `%a` a pointer to an array `[E; n]` and `%c` a constant
    // `0..=n` (#228): a step `elem.addr %q, %x` is the index `c + x` into that array, so it
    // stays inside it under the same evidence a direct index needs, a constant `c + x` below
    // `n` or a dominating `bounds.check %x` against a constant no larger than `n - c`.
    let elem_of: HashMap<&str, (&str, &str)> = insts(f)
        .filter_map(|i| match (&i.dest, &i.op) {
            (Some(d), Op::ElemAddr(a, c)) => Some((d.as_str(), (a.as_str(), c.as_str()))),
            _ => None,
        })
        .collect();
    let step_in_array = |at_b: usize, at_k: usize, q: &str, x: &str| {
        let Some(&(a, c)) = elem_of.get(q) else {
            return false;
        };
        let (Some(Ty::Array(_, n)), Some(&c)) = (pointee(a), konst.get(c)) else {
            return false;
        };
        if c < 0 || c as u64 > n {
            return false;
        }
        let room = n - c as u64;
        match konst.get(x) {
            Some(&x) => x >= 0 && (x as u64) < room,
            None => checked(at_b, at_k, x, room),
        }
    };
    for (b, bl) in f.blocks.iter().enumerate() {
        for (k, i) in bl.insts.iter().enumerate() {
            let mut bad = |msg: String| errs.push(verify_err(f, i.line, msg));
            match &i.op {
                Op::ElemAddr(p, x) => {
                    let Some(pt) = pointee(p) else { continue };
                    let zero = konst.get(x.as_str()) == Some(&0);
                    match &pt {
                        Ty::Array(e, n) => {
                            let c = konst.get(x.as_str());
                            let in_bounds = c.is_some_and(|c| *c >= 0 && (*c as u64) < *n);
                            if st.has_fnptr(e) && of(p).interior() {
                                if !in_bounds && !checked(b, k, x, *n) {
                                    bad(format!(
                                        "elem.addr {p}, {x}: an array of function pointers that may lie inside a struct needs a constant index below {n} or a dominating bounds.check, so no index reaches the next field (RFC-0011 4.2)"
                                    ));
                                }
                            } else if near(p) && c.is_some() && !in_bounds && !checked(b, k, x, *n)
                            {
                                bad(format!(
                                    "elem.addr {p}, {x}: a constant index outside 0..{n} of an array inside a struct that holds a function pointer reaches another field (RFC-0011 4.2)"
                                ));
                            }
                        }
                        _ if zero => {}
                        _ => match of(p) {
                            Prov::One { .. } => bad(format!(
                                "elem.addr {p}, {x}: `{p}` points at one object or field, not at an array element; only an element pointer may step (spec section 4, elem.addr)"
                            )),
                            prov if st.has_fnptr(&pt)
                                && prov.interior()
                                && !step_in_array(b, k, p, x) =>
                            {
                                bad(format!(
                                    "elem.addr {p}, {x}: stepping a pointer to memory that holds a function pointer and may lie inside a struct would reach the next field; step only an element pointer `elem.addr %arr, const c` of a known array by a constant or `bounds.check`ed index that stays below its length (RFC-0011 4.2)"
                                ))
                            }
                            _ => {}
                        },
                    }
                }
                Op::CopyBytes(d, s, n) => {
                    for p in [d, s] {
                        let Some(pt) = pointee(p) else { continue };
                        let c = konst.get(n.as_str());
                        let fits = c.is_some_and(|c| *c >= 0 && (*c as u64) <= slots(&pt));
                        if st.has_fnptr(&pt) && of(p) != (Prov::Elem { interior: false }) {
                            if !fits {
                                bad(format!(
                                    "copy.bytes {d}, {s}, {n}: memory that holds a function pointer is copied by a constant count of at most its {} slot(s), so the copy stays inside it (RFC-0011 4.2)",
                                    slots(&pt)
                                ));
                            }
                        } else if near(p) && c.is_some() && !fits {
                            bad(format!(
                                "copy.bytes {d}, {s}, {n}: a constant count above the {} slot(s) of memory inside a struct that holds a function pointer reaches another field (RFC-0011 4.2)",
                                slots(&pt)
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// Whether `t` holds a `cap(no_heap)` function pointer type at any depth, a struct written
/// by name only included (its definition's fields).
fn has_no_heap_fnptr(st: &Structs, t: &Ty) -> bool {
    st.any_inside(t, &|t| matches!(t, Ty::FnPtr(s) if s.no_heap))
}

fn reachable<'a>(m: &'a Module, roots: impl Iterator<Item = &'a Func>) -> HashSet<&'a str> {
    let mut seen = HashSet::new();
    let mut stack: Vec<&Func> = roots.collect();
    while let Some(f) = stack.pop() {
        if seen.insert(f.name.as_str()) {
            stack.extend(callees(m, f).into_iter().filter_map(|(c, _)| m.func(c)));
        }
    }
    seen
}

pub fn check(m: &Module) -> Result<Report, Vec<Diag>> {
    m.with_index(|| check_indexed(m))
}

/// [`check`] inside [`Module::with_index`] (issue #218).
fn check_indexed(m: &Module) -> Result<Report, Vec<Diag>> {
    verify(m)?;
    let mut errs = Vec::new();

    // Rules for `no_heap` / `gpu` functions (E1, E2, G1).
    // Open (issue #115): a `gpu` function or kernel may still read `rodata` (const tables, text
    // literals) through `global.addr`, a host address on a real device (RFC-0012 4.1, G2). The
    // check goes here: reject `global.addr` of a rodata object under `gpu`, or lower it to
    // device constant data once a GPU backend exists.
    let st = m.structs();
    for f in m.fns.iter().filter(|f| f.attrs.is_no_heap()) {
        let cap = if f.attrs.gpu { "gpu" } else { "no_heap" };
        let ty = value_types(m, &st, f);
        if f.attrs.gpu {
            // G1: no function pointers under `gpu` (RFC-0011 section 4.2), as a value, a
            // parameter or behind a pointer.
            let mut vals: Vec<(&str, &Ty)> = ty.iter().map(|(v, t)| (*v, t)).collect();
            vals.sort_by_key(|v| v.0);
            if let Some((v, _)) = vals.into_iter().find(|(_, t)| st.has_fnptr(t)) {
                errs.push(
                    cap_err(
                        "gpu",
                        f,
                        f.line,
                        format!("`{v}` is a function pointer, which `cap(gpu)` forbids"),
                    )
                    .with("inst", "fnptr"),
                );
            }
        }
        for i in insts(f) {
            match &i.op {
                Op::FuncAddr(_) | Op::CallIndirect(..) | Op::FnPtrNull(_) if f.attrs.gpu => {
                    let inst = match &i.op {
                        Op::FuncAddr(_) => "func.addr",
                        Op::CallIndirect(..) => "call_indirect",
                        _ => "fnptr.null",
                    };
                    errs.push(
                        cap_err("gpu", f, i.line, format!("{inst} under `cap(gpu)`"))
                            .with("inst", inst),
                    )
                }
                // RFC-0011 section 4.10: no import under `gpu`. A kernel runs on a device,
                // where no C library is loaded.
                Op::CallExtern(e, _)
                    if f.attrs.gpu && m.ext(e).is_some_and(|x| x.attrs.import.is_some()) =>
                {
                    errs.push(
                        cap_err(
                            "gpu",
                            f,
                            i.line,
                            format!(
                                "calls the C import `{e}` under `cap(gpu)`: device code calls no C library (RFC-0011 4.10)"
                            ),
                        )
                        .with("inst", "import"),
                    )
                }
                Op::CallIndirect(p, _) => match ty.get(p.as_str()) {
                    Some(Ty::FnPtr(s)) if s.no_heap => {}
                    Some(t) => errs.push(
                        cap_err(
                            cap,
                            f,
                            i.line,
                            format!(
                                "calls through `{p}` of type {}, which is not `cap(no_heap)`; give the pointer type `#[cap(no_heap)]` and point it only at `no_heap` functions",
                                fmt_ty(t)
                            ),
                        )
                        .with("inst", "call_indirect"),
                    ),
                    None => {}
                },
                Op::HeapAlloc(_) | Op::HeapAllocN(..) | Op::HeapTryAllocN(..) => {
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

    // A7 (domains/android/VALUES.md; spec/ir-v0.md section 5): a `ui_thread` function or extern,
    // and the `#[entry]` function (the main thread's own code), may be called only from code
    // that runs on the UI thread. Code that may run on another thread is every function
    // reachable over call edges from a root that is not UI: an `#[export]` without
    // `#[cap(ui_thread)]` (C or JNI may call it from any thread), an address-taken function
    // without it (a `pthread_create` start routine), an interrupt handler or a kernel. A call
    // from such code to UI-only code is a compile error, not a run-time hope (criterion 1b, L2;
    // ADR-0026). Every other function runs only on the UI thread: a helper reached only from
    // `ui_thread` code or the entry needs no mark (checker precision, ADR-0007 principle 3), and
    // neither does compiler-generated code (drop glue, collection methods, `main.body`). An error
    // inside generated code is reported at the user's call or drop that reached it.
    {
        let taken: HashSet<&str> = m.address_taken().iter().map(|g| g.name.as_str()).collect();
        let generated = |n: &str| n.contains('.');
        // The functions that may run off the UI thread, each with the user call site that
        // brought it there: (user function, line); line 0 for a root itself.
        let mut off: HashMap<&str, (&str, usize)> = HashMap::new();
        let mut todo: Vec<&str> = Vec::new();
        for f in &m.fns {
            let root = !f.attrs.ui_thread
                && !f.attrs.entry
                && (f.attrs.export.is_some()
                    || taken.contains(f.name.as_str())
                    || f.attrs.interrupt.is_some()
                    || f.attrs.kernel);
            if root {
                off.insert(f.name.as_str(), (f.name.as_str(), 0));
                todo.push(f.name.as_str());
            }
        }
        while let Some(g) = todo.pop() {
            let Some(gf) = m.func(g) else { continue };
            let from = off[g];
            for i in insts(gf) {
                if let Op::Call(c, _) = &i.op
                    && let Some(h) = m.func(c)
                    && !h.attrs.ui_thread
                    && !h.attrs.entry
                    && !off.contains_key(h.name.as_str())
                {
                    let site = if generated(g) { from } else { (g, i.line) };
                    off.insert(h.name.as_str(), site);
                    todo.push(h.name.as_str());
                }
            }
        }
        let mut seen = HashSet::new();
        for f in m.fns.iter().filter(|f| off.contains_key(f.name.as_str())) {
            for i in insts(f) {
                let callee = match &i.op {
                    Op::Call(c, _) => m
                        .func(c)
                        .filter(|g| g.attrs.ui_thread || g.attrs.entry)
                        .map(|_| c),
                    Op::CallExtern(c, _) => m.ext(c).filter(|e| e.attrs.ui_thread).map(|_| c),
                    _ => None,
                };
                let Some(c) = callee else { continue };
                let cn = c.trim_start_matches('@');
                let (user, line, through) = if generated(&f.name) {
                    let (u, l) = off[f.name.as_str()];
                    (
                        u,
                        l,
                        format!(
                            " through `{}` (compiler-generated)",
                            f.name.trim_start_matches('@')
                        ),
                    )
                } else {
                    (f.name.as_str(), i.line, String::new())
                };
                if !seen.insert((user, line, c.as_str())) {
                    continue;
                }
                let un = user.trim_start_matches('@');
                let what = if m.func(c).is_some_and(|g| g.attrs.entry) {
                    "the `#[entry]` function (the UI thread's own code)".to_string()
                } else {
                    "`#[cap(ui_thread)]` (UI thread only)".to_string()
                };
                let uf = m.func(user).unwrap_or(f);
                errs.push(
                    cap_err(
                        "ui_thread",
                        uf,
                        line,
                        format!(
                            "calls `{cn}`{through}, which is {what}, from `{un}`, which may run on a background thread (A7). Mark `{un}` `#[cap(ui_thread)]` if only the UI thread runs it, or post the work to the UI thread"
                        ),
                    )
                    .with("via", format!("{} -> {c}", f.name)),
                );
            }
        }
    }
    // Through pointers: only `ui_thread` code calls a `cap(ui_thread)` pointer.
    for f in m.fns.iter().filter(|f| !f.attrs.ui_thread) {
        let ty = value_types(m, &st, f);
        for i in insts(f) {
            if let Op::CallIndirect(p, _) = &i.op
                && let Some(Ty::FnPtr(s)) = ty.get(p.as_str())
                && s.ui_thread
            {
                errs.push(
                    cap_err(
                        "ui_thread",
                        f,
                        i.line,
                        format!(
                            "calls through `{p}`, a `cap(ui_thread)` pointer, from code that is not `cap(ui_thread)`; mark `{}` `#[cap(ui_thread)]` or call it on the UI thread",
                            f.name.trim_start_matches('@')
                        ),
                    )
                    .with("inst", "call_indirect"),
                );
            }
        }
    }

    // A pointer from foreign data never has a `no_heap` type (RFC-0011 section 4.2): no
    // `cap(no_heap)` function pointer type in the signature of an extern, an export or an
    // address-taken function (foreign code may call the last two with any pointer), nor in
    // the target of `inttoptr` (memory foreign code may have written), at any depth.
    for e in &m.externs {
        if e.params
            .iter()
            .chain([&e.ret])
            .any(|t| has_no_heap_fnptr(&st, t))
        {
            errs.push(
                Diag::new(
                    "capability",
                    0,
                    format!(
                        "extern `{}` has a `cap(no_heap)` function pointer in its signature; a pointer from foreign code never has a `no_heap` type (RFC-0011 4.2)",
                        e.name
                    ),
                )
                .with("cap", "no_heap")
                .with("fn", e.name.clone()),
            );
        }
    }
    let taken: HashSet<&str> = m.address_taken().iter().map(|f| f.name.as_str()).collect();
    for f in &m.fns {
        if (f.attrs.export.is_some() || taken.contains(f.name.as_str()))
            && f.params
                .iter()
                .map(|(_, t)| t)
                .chain([&f.ret])
                .any(|t| has_no_heap_fnptr(&st, t))
        {
            errs.push(cap_err(
                "no_heap",
                f,
                f.line,
                "an export or address-taken function has a `cap(no_heap)` function pointer in its signature; a pointer from foreign code never has a `no_heap` type (RFC-0011 4.2)",
            ));
        }
        for i in insts(f) {
            if let Op::IntToPtr(_, t) = &i.op
                && has_no_heap_fnptr(&st, t)
            {
                errs.push(cap_err(
                    "no_heap",
                    f,
                    i.line,
                    "inttoptr to memory that holds a `cap(no_heap)` function pointer; a pointer from foreign data never has a `no_heap` type (RFC-0011 4.2)",
                ));
            }
        }
    }

    // `nonblocking` (RFC-0003 decision 13): nothing reachable may call a blocking extern.
    for f in m.fns.iter().filter(|f| f.attrs.nonblocking) {
        let mut via: HashMap<&str, &str> = HashMap::new();
        let mut stack = vec![f];
        let mut seen = HashSet::from([f.name.as_str()]);
        while let Some(g) = stack.pop() {
            // Through a pointer: every function it may hold (RFC-0011 section 4.2).
            for (c, _) in callees(m, g) {
                if let Some(h) = m.func(c)
                    && seen.insert(h.name.as_str())
                {
                    via.insert(h.name.as_str(), g.name.as_str());
                    stack.push(h);
                }
            }
            for i in insts(g) {
                match &i.op {
                    Op::CallExtern(c, _) if BLOCKING.contains(&c.as_str()) => {
                        let mut path = vec![g.name.as_str()];
                        while let Some(p) = via.get(path[0]) {
                            path.insert(0, p);
                        }
                        errs.push(
                            cap_err(
                                "nonblocking",
                                f,
                                i.line,
                                format!("calls the blocking extern `{c}` inside async code"),
                            )
                            .with("via", format!("{} -> {c}", path.join(" -> "))),
                        );
                    }
                    Op::Call(c, _) => {
                        if let Some(h) = m.func(c)
                            && seen.insert(h.name.as_str())
                        {
                            via.insert(h.name.as_str(), g.name.as_str());
                            stack.push(h);
                        }
                    }
                    _ => {}
                }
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

    // Shared state between interrupt and main context (E8). Main context: `entry` and every
    // export (an any-thread export also meets `threads`' stronger rule on native targets).
    let irq = reachable(m, m.fns.iter().filter(|f| f.attrs.interrupt.is_some()));
    if !irq.is_empty() {
        let main = reachable(
            m,
            m.fns
                .iter()
                .filter(|f| f.attrs.entry || f.attrs.export.is_some()),
        );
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
            let uses = match global_uses(m, f) {
                Ok(u) => u,
                Err(d) => {
                    errs.push(d);
                    continue;
                }
            };
            for g in uses.touched {
                let e = touched.entry(g).or_default();
                e.0 |= in_irq;
                e.1 |= in_main;
            }
            for (g, line, kind) in uses.plain {
                if kind != Use::InCritical {
                    plain.push((g, f, line));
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

/// The globals shared between interrupt and main context (E8, spec/ir-v0.md §6): touched
/// (`global.addr`) both by a function reachable from a `handler(interrupt(n))` and by one
/// reachable from `entry` or an export. `rodata` is never written and does not count. Empty
/// when the module has no interrupt handler.
pub fn handler_shared_globals(m: &Module) -> HashSet<String> {
    let irq = reachable(m, m.fns.iter().filter(|f| f.attrs.interrupt.is_some()));
    if irq.is_empty() {
        return HashSet::new();
    }
    let main = reachable(
        m,
        m.fns
            .iter()
            .filter(|f| f.attrs.entry || f.attrs.export.is_some()),
    );
    let mut touched: HashMap<&str, (bool, bool)> = HashMap::new();
    for f in &m.fns {
        let (in_irq, in_main) = (
            irq.contains(f.name.as_str()),
            main.contains(f.name.as_str()),
        );
        if !in_irq && !in_main {
            continue;
        }
        for i in insts(f) {
            if let Op::GlobalAddr(g) = &i.op {
                let e = touched.entry(g.as_str()).or_default();
                e.0 |= in_irq;
                e.1 |= in_main;
            }
        }
    }
    m.globals
        .iter()
        .filter(|g| !g.is_rodata() && touched.get(g.name.as_str()) == Some(&(true, true)))
        .map(|g| g.name.clone())
        .collect()
}

/// How a function uses a global's address other than as the pointer of an `atomic.*` access.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Use {
    /// A load, store or other plain use inside a critical section.
    InCritical,
    /// A plain use outside any critical section.
    Outside,
    /// The address escapes (stored as a value, passed to a call, returned, passed as a block
    /// argument): plain even inside `critical`, since it may be used after the section ends.
    Escapes,
}

/// The globals `f` touches (`global.addr`, `rodata` aside) and its non-atomic uses of them.
struct Uses<'m> {
    touched: Vec<&'m str>,
    plain: Vec<(&'m str, usize, Use)>,
}

fn global_uses<'m>(m: &'m Module, f: &'m Func) -> Result<Uses<'m>, Diag> {
    // Read-only literal data (`rodata`) cannot be written, so sharing it is no race. The
    // frontend dedups identical literals, so contexts often name one `@str.N`.
    let rodata: HashSet<&str> = m
        .globals
        .iter()
        .filter(|g| g.is_rodata())
        .map(|g| g.name.as_str())
        .collect();
    let depth = critical_depths(f)?;
    let mut out = Uses {
        touched: Vec::new(),
        plain: Vec::new(),
    };
    for i in insts(f) {
        let (Op::GlobalAddr(g), Some(p)) = (&i.op, &i.dest) else {
            continue;
        };
        if rodata.contains(g.as_str()) {
            continue;
        }
        out.touched.push(g);
        // Every value derived from the address (element and field addresses).
        let mut derived: HashSet<&str> = HashSet::from([p.as_str()]);
        loop {
            let n = derived.len();
            for j in insts(f) {
                if let (Op::ElemAddr(x, _) | Op::FieldAddr(x, _), Some(d)) = (&j.op, &j.dest)
                    && derived.contains(x.as_str())
                {
                    derived.insert(d);
                }
            }
            if derived.len() == n {
                break;
            }
        }
        // A use that is not an atomic access is a plain access.
        for (b, k, j) in f
            .blocks
            .iter()
            .enumerate()
            .flat_map(|(b, bl)| bl.insts.iter().enumerate().map(move |(k, j)| (b, k, j)))
        {
            let atomic_ptr = match &j.op {
                Op::AtomicLoad(x) | Op::AtomicStore(x, _) | Op::AtomicAdd { ptr: x, .. } => {
                    Some(x.as_str())
                }
                _ => None,
            };
            let uses = operands(&j.op).into_iter().filter(|x| derived.contains(x));
            let non_atomic = uses
                .enumerate()
                .any(|(n, x)| n > 0 || Some(x) != atomic_ptr);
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
            if escapes {
                out.plain.push((g, j.line, Use::Escapes));
            } else if non_atomic && !matches!(j.op, Op::ElemAddr(..) | Op::FieldAddr(..)) {
                let u = if depth[b][k] == 0 {
                    Use::Outside
                } else {
                    Use::InCritical
                };
                out.plain.push((g, j.line, u));
            }
        }
        // Returning the address or passing it as a block argument loses track of it.
        for bl in &f.blocks {
            if let Term::Ret(Some(v)) = &bl.term
                && derived.contains(v.as_str())
            {
                out.plain.push((g, bl.term_line, Use::Escapes));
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
                out.plain.push((g, bl.term_line, Use::Escapes));
            }
        }
    }
    Ok(out)
}

/// Rule S's thread rule (RFC-0012 §4.7.3, B2; RFC-0011 §4.8 "Concurrent entries"), which needs
/// the target. On a target with more than one thread (`one_thread` false: every native
/// target), an `#[export]` that is not `cap(ui_thread)` may be called from any thread, at once
/// with other entries. Every global the any-thread context touches is shared with no lock, so
/// every access to it, anywhere in the program, must be atomic: `critical` masks interrupts,
/// it is not a lock between threads. A task pool (`@f.tasks`) is a global too (B5). The error
/// is RFC-0011's `thread_shared_global` (RFC-0012's `global_thread_shared`). On a one-thread
/// target (Wasm without threads, W10, and the interpreter) every export is main context.
pub fn threads(m: &Module, one_thread: bool) -> Result<(), Vec<Diag>> {
    if one_thread {
        return Ok(());
    }
    // The roots of the any-thread context, each with how a foreign thread gets there.
    let mut roots: Vec<(&Func, String)> = m
        .fns
        .iter()
        .filter(|f| f.attrs.export.is_some() && !f.attrs.ui_thread)
        .map(|f| {
            (
                f,
                format!("`{}`, an `#[export]` that any thread may call", f.name),
            )
        })
        .collect();
    // An address-taken function is a foreign entry too (RFC-0011 section 4.11) when foreign
    // code can get its pointer: then it may call it on any thread, unless the pointer type is
    // `cap(ui_thread)` (review of #128, H2).
    for g in m.address_taken().into_iter().filter(|g| !g.attrs.ui_thread) {
        if let Some(route) = foreign_route(m, g) {
            roots.push((g, format!("`{}`, whose address {route}", g.name)));
        }
    }
    if roots.is_empty() {
        return Ok(());
    }
    // The first root that reaches each function, to name it in the error.
    let mut by: HashMap<&str, &str> = HashMap::new();
    for (r, why) in &roots {
        for f in reachable(m, std::iter::once(*r)) {
            by.entry(f).or_insert(why.as_str());
        }
    }
    let any: HashSet<&str> = by.keys().copied().collect();
    let mut errs = Vec::new();
    // The native heap (a bump pointer and a free list) is a global without a lock: until a
    // thread-safe allocator exists, any-thread code may not allocate or free (RFC-0012 §10.12).
    for f in m.fns.iter().filter(|f| any.contains(f.name.as_str())) {
        if let Some(i) = insts(f).find(|i| {
            matches!(
                i.op,
                Op::HeapAlloc(_) | Op::HeapAllocN(..) | Op::HeapTryAllocN(..) | Op::HeapFree(_)
            )
        }) {
            errs.push(
                Diag::new(
                    "capability",
                    i.line,
                    format!(
                        "`{}` may allocate or free on the heap and is reached from {}: the native heap is one global with no lock; make that entry `#[cap(ui_thread)]`, or use Fixed collections there",
                        f.name, by[f.name.as_str()]
                    ),
                )
                .with("rule", "thread_shared_global")
                .with("fn", f.name.clone())
                .with("global", "heap"),
            );
            break;
        }
    }
    let mut shared: HashMap<&str, (&str, &str)> = HashMap::new();
    let mut all = Vec::new();
    for f in &m.fns {
        let uses = global_uses(m, f).map_err(|d| vec![d])?;
        if let Some(why) = by.get(f.name.as_str()) {
            for g in &uses.touched {
                shared.entry(g).or_insert((f.name.as_str(), why));
            }
        }
        all.push((f, uses));
    }
    let mut seen = HashSet::new();
    for (f, uses) in &all {
        for (g, line, _) in &uses.plain {
            let Some((by, why)) = shared.get(g) else {
                continue;
            };
            if !seen.insert(*g) {
                continue;
            }
            let what = if g.ends_with(".tasks") {
                "a task pool; make the task operations `#[cap(ui_thread)]`: the executor runs on the UI thread, and a background thread posts its result there"
            } else {
                "make that entry `#[cap(ui_thread)]`, use `Atomic<T>`, or keep the state in task slots"
            };
            errs.push(
                Diag::new(
                    "capability",
                    *line,
                    format!(
                        "`{g}` is touched from the any-thread context (`{by}`, reached from {why}) and accessed here without an atomic: {what}"
                    ),
                )
                .with("rule", "thread_shared_global")
                .with("fn", f.name.clone())
                .with("global", *g),
            );
        }
    }
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

/// How a pointer to the address-taken function `g` can reach foreign code, which may then call
/// it on any thread (review of #128, H2), or `None`. In a C library (`Module::c_library`, the
/// `.so` foreign code loads) every address-taken function counts. In an executable a pointer
/// keeps its type on every flow (`fnptr_flows`), and no instruction turns it into an integer
/// (IR v0 has no `ptrtoint` and no `bitcast` of a `fnptr`), so it reaches foreign code only
/// through a value of a `fnptr` type that `g`'s own pointer type converts to, appearing at any
/// depth in an extern's signature, an export's signature or the target of `inttoptr` (memory
/// foreign code shares), or **stored to memory** (`store`, `copy.bytes`), where other code may
/// read its bits as an integer and hand them on (ADR-0022).
pub(crate) fn foreign_route(m: &Module, g: &Func) -> Option<String> {
    if m.c_library {
        return Some("is in a C library, where foreign code may hold it".into());
    }
    let own = Ty::FnPtr(Box::new(g.sig()));
    let fits = |t: &Ty| {
        let mut sigs = Vec::new();
        fnptr_sigs(t, &mut sigs);
        sigs.into_iter()
            .any(|s| coerces(&own, &Ty::FnPtr(Box::new(s.clone()))))
    };
    let st = m.structs();
    for e in &m.externs {
        if e.params.iter().chain([&e.ret]).any(fits) {
            return Some(format!("reaches foreign code through extern `{}`", e.name));
        }
    }
    for f in &m.fns {
        if f.attrs.export.is_some() && f.params.iter().map(|p| &p.1).chain([&f.ret]).any(fits) {
            return Some(format!("reaches foreign code through export `{}`", f.name));
        }
        let ty = value_types(m, &st, f);
        let pointee = |p: &str| match ty.get(p) {
            Some(Ty::Ptr { pointee, .. }) => Some((**pointee).clone()),
            _ => None,
        };
        for i in insts(f) {
            match &i.op {
                Op::IntToPtr(_, t) if fits(t) => {
                    return Some(format!(
                        "reaches foreign code through `inttoptr` memory in `{}`",
                        f.name
                    ));
                }
                Op::Store(_, v) | Op::AtomicStore(_, v) | Op::VolatileStore(_, v)
                    if ty.get(v.as_str()).is_some_and(&fits) =>
                {
                    return Some(format!("is stored to memory in `{}`", f.name));
                }
                Op::CopyBytes(d, s, _)
                    if pointee(d).is_some_and(|t| fits(&t))
                        || pointee(s).is_some_and(|t| fits(&t)) =>
                {
                    return Some(format!("is copied in memory in `{}`", f.name));
                }
                _ => {}
            }
        }
    }
    None
}

/// The address-taken functions for which [`foreign_route`] finds a route, in one pass over the
/// module (#161): the function pointer signatures that may reach foreign code (in an extern's
/// or an export's signature, the target of `inttoptr`, a value stored or copied to memory) are
/// collected once, and each address-taken function is matched against them.
pub(crate) fn foreign_routed(m: &Module) -> HashSet<String> {
    let taken = m.address_taken();
    if m.c_library {
        return taken.iter().map(|g| g.name.clone()).collect();
    }
    let mut routed: HashSet<String> = HashSet::new();
    // The functions some type in `tys` routes, added to `routed`; whether any is left.
    let route = |tys: &[Ty], routed: &mut HashSet<String>| {
        let mut sigs: Vec<&FnSig> = Vec::new();
        for t in tys {
            let mut v = Vec::new();
            fnptr_sigs(t, &mut v);
            for s in v {
                if !sigs.contains(&s) {
                    sigs.push(s);
                }
            }
        }
        let hit: Vec<String> = taken
            .iter()
            .filter(|g| !routed.contains(&g.name))
            .filter(|g| {
                let own = Ty::FnPtr(Box::new(g.sig()));
                sigs.iter()
                    .any(|s| coerces(&own, &Ty::FnPtr(Box::new((*s).clone()))))
            })
            .map(|g| g.name.clone())
            .collect();
        routed.extend(hit);
        routed.len() < taken.len()
    };
    // Signatures first: they need no types of values (usually they route every callback).
    let mut tys: Vec<Ty> = Vec::new();
    for e in &m.externs {
        tys.extend(e.params.iter().cloned());
        tys.push(e.ret.clone());
    }
    for f in m.fns.iter().filter(|f| f.attrs.export.is_some()) {
        tys.extend(f.params.iter().map(|p| p.1.clone()));
        tys.push(f.ret.clone());
    }
    if !route(&tys, &mut routed) {
        return routed;
    }
    // Then memory: `inttoptr` targets and values stored or copied.
    let mut tys: Vec<Ty> = Vec::new();
    let st = m.structs();
    for f in &m.fns {
        let ty = value_types(m, &st, f);
        let pointee = |p: &str| match ty.get(p) {
            Some(Ty::Ptr { pointee, .. }) => Some((**pointee).clone()),
            _ => None,
        };
        for i in insts(f) {
            match &i.op {
                Op::IntToPtr(_, t) => tys.push(t.clone()),
                Op::Store(_, v) | Op::AtomicStore(_, v) | Op::VolatileStore(_, v) => {
                    tys.extend(ty.get(v.as_str()).cloned());
                }
                Op::CopyBytes(d, s, _) => {
                    tys.extend(pointee(d));
                    tys.extend(pointee(s));
                }
                _ => {}
            }
        }
    }
    route(&tys, &mut routed);
    routed
}

/// Every function pointer signature in `t`, at any depth.
fn fnptr_sigs<'t>(t: &'t Ty, out: &mut Vec<&'t FnSig>) {
    match t {
        Ty::FnPtr(s) => {
            out.push(s);
            s.params.iter().for_each(|p| fnptr_sigs(p, out));
            fnptr_sigs(&s.ret, out);
        }
        Ty::Ptr { pointee, .. } | Ty::Array(pointee, _) => fnptr_sigs(pointee, out),
        Ty::Struct(_, fs) => fs.iter().for_each(|f| fnptr_sigs(f, out)),
        _ => {}
    }
}

/// Critical-section depth before each instruction, `[block][inst]`, along the control flow.
/// Paths that join with different depths, and an exit without an enter, are errors.
pub(crate) fn critical_depths(f: &Func) -> Result<Vec<Vec<u32>>, Diag> {
    let index = block_index(f);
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
            let Some(&t) = index.get(l.as_str()) else {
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
pub fn operands(op: &Op) -> Vec<&str> {
    match op {
        Op::Bin(_, _, a, b)
        | Op::Cmp(_, a, b)
        | Op::ElemAddr(a, b)
        | Op::Store(a, b)
        | Op::VolatileStore(a, b)
        | Op::AtomicStore(a, b)
        | Op::AtomicAdd { ptr: a, val: b, .. }
        | Op::BoundsCheck(a, b)
        | Op::HeapTryAllocN(_, a, b)
        | Op::FBin(_, a, b) => vec![a, b],
        Op::Not(a)
        | Op::Zext(_, a)
        | Op::Sext(_, a)
        | Op::Trunc(_, a)
        | Op::IntToPtr(a, _)
        | Op::FieldAddr(a, _)
        | Op::HeapFree(a)
        | Op::HeapAllocN(_, a)
        | Op::Load(a)
        | Op::VolatileLoad(a)
        | Op::AtomicLoad(a)
        | Op::FNeg(a)
        | Op::FCvt(_, a) => vec![a],
        Op::CopyBytes(a, b, c) => vec![a, b, c],
        Op::Call(_, a) | Op::CallExtern(_, a) => a.iter().map(String::as_str).collect(),
        Op::CallIndirect(p, a) => std::iter::once(p.as_str())
            .chain(a.iter().map(String::as_str))
            .collect(),
        Op::FnPtrIsNull(a) => vec![a],
        Op::Const(..)
        | Op::GlobalAddr(_)
        | Op::FuncAddr(_)
        | Op::FnPtrNull(_)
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

/// The operands of `op`, in the order of [`operands`], to rename them.
pub fn operands_mut(op: &mut Op) -> Vec<&mut String> {
    match op {
        Op::Bin(_, _, a, b)
        | Op::Cmp(_, a, b)
        | Op::ElemAddr(a, b)
        | Op::Store(a, b)
        | Op::VolatileStore(a, b)
        | Op::AtomicStore(a, b)
        | Op::AtomicAdd { ptr: a, val: b, .. }
        | Op::BoundsCheck(a, b)
        | Op::HeapTryAllocN(_, a, b)
        | Op::FBin(_, a, b) => vec![a, b],
        Op::Not(a)
        | Op::Zext(_, a)
        | Op::Sext(_, a)
        | Op::Trunc(_, a)
        | Op::IntToPtr(a, _)
        | Op::FieldAddr(a, _)
        | Op::HeapFree(a)
        | Op::HeapAllocN(_, a)
        | Op::Load(a)
        | Op::VolatileLoad(a)
        | Op::AtomicLoad(a)
        | Op::FNeg(a)
        | Op::FCvt(_, a) => vec![a],
        Op::CopyBytes(a, b, c) => vec![a, b, c],
        Op::Call(_, a) | Op::CallExtern(_, a) => a.iter_mut().collect(),
        Op::CallIndirect(p, a) => std::iter::once(p).chain(a.iter_mut()).collect(),
        Op::FnPtrIsNull(a) => vec![a],
        Op::Const(..)
        | Op::GlobalAddr(_)
        | Op::FuncAddr(_)
        | Op::FnPtrNull(_)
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
            // Verified to have a size.
            Op::StackAlloc(t) => t.size().unwrap_or(u64::MAX),
            _ => 0,
        })
        .fold(0, u64::saturating_add)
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
        return Ok(funcs
            .iter()
            .map(|g| frame(g))
            .fold(0, u64::saturating_add)
            .saturating_mul(depth.max(1) as u64 - 1));
    }
    path.push(&f.name);
    let mut deepest = 0;
    for (c, _) in callees(m, f) {
        if let Some(g) = m.func(c) {
            deepest = deepest.max(stack_bound(m, g, path, memo)?);
        }
    }
    path.pop();
    let b = frame(f).saturating_add(deepest);
    memo.insert(&f.name, b);
    Ok(b)
}

/// A store, `copy.bytes` destination or atomic through a pointer derived from `global.addr` of a
/// `rodata` global: by `elem.addr` / `field.addr`, or as a block argument (the block parameter
/// then counts as read-only, even if another predecessor passes a writable pointer). This is the
/// guard for read-only data: no backend faults on such a store (mps2-an385 flash at address 0 is
/// writable SSRAM).
// ponytail: follows pointers within a function, not through calls, returns or memory (a pointer
// stored and loaded back); the frontend never passes a literal's address on in a writable form
// (v0 has no safe producer of `&mut str`), and the interpreter rejects such a store at run time.
fn rodata_stores(m: &Module, f: &Func, errs: &mut Vec<Diag>) {
    let index = block_index(f);
    let mut ro: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let insts = || f.blocks.iter().flat_map(|b| &b.insts);
    loop {
        let n = ro.len();
        for i in insts() {
            let derived = match &i.op {
                Op::GlobalAddr(g) => m.globals.iter().any(|x| &x.name == g && x.is_rodata()),
                Op::ElemAddr(p, _) | Op::FieldAddr(p, _) => ro.contains(p.as_str()),
                _ => false,
            };
            if derived && let Some(d) = &i.dest {
                ro.insert(d);
            }
        }
        for bl in &f.blocks {
            let edges: Vec<(&String, &Vec<String>)> = match &bl.term {
                Term::Br(l, a) => vec![(l, a)],
                Term::CondBr(_, (l, a), (k, b)) => vec![(l, a), (k, b)],
                Term::Switch(_, (l, a), cases) => std::iter::once((l, a))
                    .chain(cases.iter().map(|(_, (k, b))| (k, b)))
                    .collect(),
                Term::Ret(_) | Term::Trap(_) => Vec::new(),
            };
            for (l, args) in edges {
                let Some(t) = index.get(l.as_str()).map(|&t| &f.blocks[t]) else {
                    continue;
                };
                for ((p, _), a) in t.params.iter().zip(args) {
                    if ro.contains(a.as_str()) {
                        ro.insert(p);
                    }
                }
            }
        }
        if ro.len() == n {
            break;
        }
    }
    for i in insts() {
        if let Op::Store(p, _)
        | Op::VolatileStore(p, _)
        | Op::AtomicStore(p, _)
        | Op::AtomicAdd { ptr: p, .. }
        | Op::HeapTryAllocN(_, _, p)
        | Op::CopyBytes(p, _, _) = &i.op
            && ro.contains(p.as_str())
        {
            errs.push(verify_err(f, i.line, "write to read-only data (rodata)"));
        }
    }
}

fn verify_err(f: &Func, line: usize, msg: impl Into<String>) -> Diag {
    Diag::new("verify", line, msg).with("fn", f.name.clone())
}

/// What the verifier knows of a pointer's address: it is `r` modulo `m` (`m` in 1, 2, 4, 8).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Align {
    r: u64,
    m: u64,
}

impl Align {
    /// Nothing known.
    const ANY: Align = Align { r: 0, m: 1 };
    /// A root object: globals, `stack.alloc` regions and heap blocks are 8-byte aligned.
    const ROOT: Align = Align { r: 0, m: 8 };

    fn add(self, c: u64) -> Align {
        Align {
            r: (self.r + c % self.m) % self.m,
            m: self.m,
        }
    }

    /// Plus an unknown multiple of `e`.
    fn add_multiple(self, e: u64) -> Align {
        let m = if e == 0 {
            self.m
        } else {
            (1u64 << e.trailing_zeros().min(3)).min(self.m)
        };
        Align { r: self.r % m, m }
    }

    /// Whether an access of `n` bytes here is naturally aligned.
    fn fits(self, n: u64) -> bool {
        n <= 1 || (self.m.is_multiple_of(n) && self.r.is_multiple_of(n))
    }
}

/// Alignment and, if it derives from one, the parameter of each pointer value of `f`.
/// `req[(f, k)]` is the alignment assumed for pointer parameter `k`.
fn pointer_facts<'f>(
    f: &'f Func,
    ty: &HashMap<&str, Ty>,
    st: &Structs,
    req: &HashMap<(String, usize), u64>,
) -> HashMap<&'f str, (Align, Option<usize>)> {
    let konst: HashMap<&str, i128> = insts(f)
        .filter_map(|i| match (&i.dest, &i.op) {
            (Some(d), Op::Const(_, Lit::Int(v))) => Some((d.as_str(), *v)),
            _ => None,
        })
        .collect();
    let pointee = |p: &str| match ty.get(p) {
        Some(Ty::Ptr { pointee, .. }) => Some((**pointee).clone()),
        _ => None,
    };
    let mut al: HashMap<&str, (Align, Option<usize>)> = HashMap::new();
    for (k, (p, t)) in f.params.iter().enumerate() {
        if matches!(t, Ty::Ptr { .. }) {
            let m = req.get(&(f.name.clone(), k)).copied().unwrap_or(1);
            al.insert(p.as_str(), (Align { r: 0, m }, Some(k)));
        }
    }
    // Definitions may follow their uses in block order: repeat until nothing changes.
    loop {
        let mut progress = false;
        for i in insts(f) {
            let Some(d) = i.dest.as_deref() else { continue };
            let a = match &i.op {
                Op::GlobalAddr(_)
                | Op::StackAlloc(_)
                | Op::HeapAlloc(_)
                | Op::HeapAllocN(..)
                | Op::GpuSharedAlloc(_)
                // `inttoptr` is unchecked (MMIO): its address is the program's claim.
                | Op::IntToPtr(..) => Some((Align::ROOT, None)),
                Op::FieldAddr(p, k) => match (al.get(p.as_str()), pointee(p)) {
                    (Some(&(a, root)), Some(Ty::Struct(n, fs))) => st
                        .fields(&n, &fs)
                        .iter()
                        .take(*k as usize)
                        .map(Ty::size)
                        .sum::<Option<u64>>()
                        .map(|o| (a.add(o), root)),
                    _ => None,
                },
                Op::ElemAddr(p, x) => match (al.get(p.as_str()), pointee(p)) {
                    (Some(&(a, root)), Some(t)) => {
                        let e = match t {
                            Ty::Array(e, _) => e.size(),
                            t => t.size(),
                        };
                        e.map(|e| match konst.get(x.as_str()) {
                            Some(&c) => (a.add((c as u64).wrapping_mul(e) % 8), root),
                            None => (a.add_multiple(e), root),
                        })
                    }
                    _ => None,
                },
                _ => None,
            };
            if let Some(a) = a
                && al.get(d) != Some(&a)
            {
                al.insert(d, a);
                progress = true;
            }
        }
        if !progress {
            return al;
        }
    }
}

/// The pointer and access size of an atomic instruction.
fn atomic_access<'i>(op: &'i Op, ty: &HashMap<&str, Ty>) -> Option<(&'static str, &'i str, u64)> {
    let (name, p) = match op {
        Op::AtomicLoad(p) => ("atomic.load", p),
        Op::AtomicStore(p, _) => ("atomic.store", p),
        Op::AtomicAdd { ptr, .. } => ("atomic.rmw", ptr),
        _ => return None,
    };
    match ty.get(p.as_str()) {
        Some(Ty::Ptr { pointee, .. }) => Some((name, p, pointee.size()?)),
        _ => None,
    }
}

/// Atomic accesses must be naturally aligned (AArch64 faults otherwise, and a locked x86
/// access across a cache line is not guaranteed atomic everywhere). The layout is packed
/// (spec/ir-v0.md section 3), so the verifier tracks each pointer's alignment within its
/// function from its root:
/// - a `global.addr`, `stack.alloc`, `heap.alloc*` or `gpu.shared_alloc` result is 8-byte
///   aligned (every backend places them so), and so is an `inttoptr` result (unchecked:
///   the address is the program's claim);
/// - a pointer parameter is assumed aligned to the largest atomic access the function makes
///   through it, directly or by passing it on to such a parameter; every `call` must then
///   pass an argument provably aligned that much;
/// - `field.addr` adds the field's packed offset and `elem.addr` the index times the element
///   size.
///
/// An atomic access of more than one byte through a pointer not provably aligned this way
/// (one from a load, a call result or a block parameter, or a misaligned field) is an error.
fn atomic_alignment(m: &Module, errs: &mut Vec<Diag>) {
    let st = m.structs();
    let types: Vec<HashMap<&str, Ty>> = m.fns.iter().map(|f| value_types(m, &st, f)).collect();
    // The requirement of each pointer parameter, grown to a fixed point (at most 8).
    let mut req: HashMap<(String, usize), u64> = HashMap::new();
    loop {
        let mut grown = false;
        for (f, ty) in m.fns.iter().zip(&types) {
            let facts = pointer_facts(f, ty, &st, &req);
            let mut need = |root: Option<usize>, n: u64, req: &mut HashMap<_, u64>| {
                if let Some(k) = root
                    && n > 1
                {
                    let e = req.entry((f.name.clone(), k)).or_insert(1);
                    if *e < n {
                        *e = n;
                        grown = true;
                    }
                }
            };
            for i in insts(f) {
                if let Some((_, p, n)) = atomic_access(&i.op, ty) {
                    let root = facts.get(p).and_then(|x| x.1);
                    need(root, n.min(8), &mut req);
                }
                if let Op::Call(c, args) = &i.op {
                    for (k, a) in args.iter().enumerate() {
                        let n = req.get(&(c.clone(), k)).copied().unwrap_or(1);
                        let root = facts.get(a.as_str()).and_then(|x| x.1);
                        need(root, n, &mut req);
                    }
                }
            }
        }
        if !grown {
            break;
        }
    }
    for (f, ty) in m.fns.iter().zip(&types) {
        let facts = pointer_facts(f, ty, &st, &req);
        let align = |p: &str| facts.get(p).map_or(Align::ANY, |x| x.0);
        for i in insts(f) {
            if let Some((name, p, n)) = atomic_access(&i.op, ty)
                && !align(p).fits(n)
            {
                errs.push(verify_err(
                    f,
                    i.line,
                    format!(
                        "{name} through {p}: the address is not provably {n}-byte aligned (an atomic needs a naturally aligned address: from global.addr, stack.alloc or heap.alloc in the same function, or a pointer parameter, through aligned field and element offsets)",
                    ),
                ));
            }
            if let Op::Call(c, args) = &i.op {
                for (k, a) in args.iter().enumerate() {
                    let n = req.get(&(c.clone(), k)).copied().unwrap_or(1);
                    if !align(a).fits(n) {
                        errs.push(verify_err(
                            f,
                            i.line,
                            format!(
                                "call {c}: argument {k} ({a}) is not provably {n}-byte aligned, and {c} makes {n}-byte atomic accesses through it"
                            ),
                        ));
                    }
                }
            }
        }
    }
}

/// Types equal up to pointer address spaces: CPU memory is flat, so the frontend passes a
/// `global` pointer where a `private` one is expected (the `gpu` capability checks spaces).
pub fn same_but_space(a: &Ty, b: &Ty) -> bool {
    match (a, b) {
        (
            Ty::Ptr {
                volatile: v1,
                pointee: p1,
                ..
            },
            Ty::Ptr {
                volatile: v2,
                pointee: p2,
                ..
            },
        ) => v1 == v2 && same_but_space(p1, p2),
        (Ty::Array(x, n), Ty::Array(y, k)) => n == k && same_but_space(x, y),
        // Structs are nominal. One written with no fields names a struct whose layout is
        // given elsewhere (a class object, which may refer to itself: ADR-0038 decision 8).
        (Ty::Struct(n1, f1), Ty::Struct(n2, f2)) => {
            n1 == n2
                && (f1.is_empty()
                    || f2.is_empty()
                    || (f1.len() == f2.len()
                        && f1.iter().zip(f2).all(|(x, y)| same_but_space(x, y))))
        }
        _ => a == b,
    }
}

/// Every `call` and `call_extern` passes as many arguments as the callee takes, each of the
/// parameter's type (pointer address spaces aside).
fn call_types(m: &Module, f: &Func, ty: &HashMap<&str, Ty>, errs: &mut Vec<Diag>) {
    for i in insts(f) {
        let (c, args, params): (&str, &Vec<String>, Vec<&Ty>) = match &i.op {
            Op::Call(c, a) => match m.func(c) {
                Some(g) => (c, a, g.params.iter().map(|(_, t)| t).collect()),
                None => continue,
            },
            Op::CallExtern(c, a) => match m.ext(c) {
                Some(e) => (c, a, e.params.iter().collect()),
                None => continue,
            },
            Op::CallIndirect(p, a) => match ty.get(p.as_str()) {
                Some(Ty::FnPtr(sig)) => (p, a, sig.params.iter().collect()),
                Some(t) => {
                    errs.push(verify_err(
                        f,
                        i.line,
                        format!(
                            "call_indirect {p}: needs a function pointer, got {}",
                            fmt_ty(t)
                        ),
                    ));
                    continue;
                }
                None => continue,
            },
            _ => continue,
        };
        if args.len() != params.len() {
            errs.push(verify_err(
                f,
                i.line,
                format!(
                    "call {c}: takes {} argument(s), got {}",
                    params.len(),
                    args.len()
                ),
            ));
            continue;
        }
        for (k, (a, p)) in args.iter().zip(params).enumerate() {
            if let Some(t) = ty.get(a.as_str())
                && !coerces(t, p)
            {
                let (t, p) = fmt_pair(t, p);
                errs.push(verify_err(
                    f,
                    i.line,
                    format!("call {c}: argument {k} ({a}) is {t}, the parameter is {p}"),
                ));
            }
        }
    }
}

/// A type one value holds: an integer, a `bool`, a float, a pointer or a function pointer.
/// Memory is read and written one such slot at a time (`load`, `store`, the atomics).
fn scalar(t: &Ty) -> bool {
    matches!(
        t,
        Ty::Int { .. } | Ty::Bool | Ty::Float { .. } | Ty::Ptr { .. } | Ty::FnPtr(_)
    )
}

/// Whether `l` is a value of the scalar type `t`, as `const` writes one: an integer in range, a
/// `bool` literal, a float or (converted once) an integer for a float type.
fn lit_fits(t: &Ty, l: &Lit) -> bool {
    match (t, l) {
        (Ty::Int { signed, bits }, Lit::Int(v)) => {
            let (lo, hi) = if *signed {
                (-(1i128 << (bits - 1)), 1i128 << (bits - 1))
            } else {
                (0, 1i128 << bits)
            };
            *v >= lo && *v < hi
        }
        (Ty::Bool, Lit::Bool(_)) => true,
        (Ty::Float { .. }, Lit::Float(..) | Lit::Int(_)) => true,
        _ => false,
    }
}

/// The scalar leaves of `t`, in layout order (arrays once: every element is alike).
fn scalar_leaves<'t>(t: &'t Ty, out: &mut Vec<&'t Ty>) {
    match t {
        Ty::Array(e, _) => scalar_leaves(e, out),
        Ty::Struct(_, fs) => fs.iter().for_each(|f| scalar_leaves(f, out)),
        Ty::Unit => {}
        t => out.push(t),
    }
}

fn fmt_lit(l: &Lit) -> String {
    match l {
        Lit::Int(v) => v.to_string(),
        Lit::Bool(b) => b.to_string(),
        Lit::Float(d, _) => format!("{d:?}"),
    }
}

/// Whether a value of type `from` may sit where `to` is expected (a `ret`, a block argument,
/// a `store`), function pointers aside: the same type up to pointer address spaces
/// ([`same_but_space`], as for call arguments). A type that holds a function pointer is
/// [`fnptr_flows`]' to judge, which reports it in its own words.
fn value_flow(from: &Ty, to: &Ty) -> bool {
    from.has_fnptr() || to.has_fnptr() || same_but_space(from, to)
}

/// The type rules (spec/ir-v0.md section 8, ADR-0038): every value has a type, and every use
/// of a value is of that type. The interpreter's values carry their types and the backends'
/// do not, so without these rules one module computes different results on each: a `u32` 2
/// that reaches a `bool` block parameter is 2 on the interpreter (`not` gives 0xfffffffd) and
/// a byte the backends treat as 0 or 1 (`not` gives 3, or 0, or 1). ADR-0007: such a module
/// is refused, never run.
///
/// Call arguments are [`call_types`]' and function-pointer flows [`fnptr_flows`]'; the
/// conversion widths, `field.addr`, `bounds.check`, the `heap.*_n` operands and `switch`
/// are checked in [`verify`] itself.
fn value_rules(m: &Module, st: &Structs, f: &Func, ty: &HashMap<&str, Ty>, errs: &mut Vec<Diag>) {
    let ptr = |v: &str| match ty.get(v) {
        Some(Ty::Ptr {
            volatile, pointee, ..
        }) => Some((*volatile, &**pointee)),
        _ => None,
    };
    let show = |v: &str| ty.get(v).map_or("?".to_string(), fmt_ty);
    // A pointer to a struct written without fields whose fields the module defines: the
    // spelling has the definition's fields but no size of its own (ADR-0038 decision 8).
    let name_only = |v: &str| matches!(ptr(v), Some((_, Ty::Struct(n, fs))) if fs.is_empty() && st.defined(n).is_some());
    let index = block_index(f);
    for bl in &f.blocks {
        for i in &bl.insts {
            // An operand without a type is reported where it is defined (or as undefined).
            if operands(&i.op).iter().any(|v| !ty.contains_key(v)) {
                continue;
            }
            let t = |v: &str| &ty[v];
            let mut e: Vec<String> = Vec::new();
            match &i.op {
                Op::Const(t, l) if !lit_fits(t, l) => e.push(format!(
                    "const {}: `{}` is not a literal of that type",
                    fmt_ty(t),
                    fmt_lit(l)
                )),
                Op::Bin(op, _, a, b) => {
                    let bits = matches!(op, BinOp::And | BinOp::Or | BinOp::Xor);
                    let ok = t(a) == t(b)
                        && match t(a) {
                            Ty::Int { .. } => true,
                            Ty::Bool => bits,
                            _ => false,
                        };
                    if !ok {
                        e.push(format!(
                            "{}: needs two operands of one integer type{}, got {} and {}",
                            format!("{op:?}").to_lowercase(),
                            if bits { " or two `bool`s" } else { "" },
                            show(a),
                            show(b)
                        ));
                    }
                }
                Op::Not(a) if !matches!(t(a), Ty::Int { .. } | Ty::Bool) => e.push(format!(
                    "not: needs an integer or a `bool`, got {}",
                    show(a)
                )),
                Op::Cmp(c, a, b) => {
                    let ok = t(a) == t(b)
                        && match t(a) {
                            Ty::Int { .. } | Ty::Float { .. } => true,
                            Ty::Bool => matches!(c, CmpOp::Eq | CmpOp::Ne),
                            _ => false,
                        };
                    if !ok {
                        e.push(format!(
                            "{}: needs two integers or two floats of one type (`eq`/`ne` also two `bool`s), got {} and {}",
                            format!("{c:?}").to_lowercase(),
                            show(a),
                            show(b)
                        ));
                    }
                }
                Op::Zext(to, a) | Op::Sext(to, a) | Op::Trunc(to, a) => {
                    let name = match &i.op {
                        Op::Zext(..) => "zext",
                        Op::Sext(..) => "sext",
                        _ => "trunc",
                    };
                    if !matches!(to, Ty::Int { .. }) || width(t(a)).is_none() {
                        e.push(format!(
                            "{name}.{}: converts an integer or a `bool` to an integer type, got {}",
                            fmt_ty(to),
                            show(a)
                        ));
                    }
                }
                Op::FCvt(to, a) => {
                    let ok = matches!(
                        (to, t(a)),
                        (Ty::Float { .. }, Ty::Float { .. } | Ty::Int { .. })
                            | (Ty::Int { .. }, Ty::Float { .. })
                    );
                    if !ok {
                        e.push(format!(
                            "fcvt.{}: converts between a float and an integer or between floats, got {}",
                            fmt_ty(to),
                            show(a)
                        ));
                    }
                }
                Op::FBin(op, a, b) if !(matches!(t(a), Ty::Float { .. }) && t(a) == t(b)) => {
                    e.push(format!(
                        "f{}: needs two floats of one type, got {} and {}",
                        format!("{op:?}").to_lowercase(),
                        show(a),
                        show(b)
                    ))
                }
                Op::FNeg(a) if !matches!(t(a), Ty::Float { .. }) => {
                    e.push(format!("fneg: needs a float, got {}", show(a)))
                }
                Op::IntToPtr(a, to)
                    if !(matches!(to, Ty::Ptr { .. }) && matches!(t(a), Ty::Int { .. })) =>
                {
                    e.push(format!(
                        "inttoptr: makes a pointer type from an integer, got {} to {}",
                        show(a),
                        fmt_ty(to)
                    ))
                }
                Op::ElemAddr(p, _) if ptr(p).is_none() => {
                    e.push(format!("elem.addr: needs a pointer, got {}", show(p)))
                }
                Op::ElemAddr(p, _) if name_only(p) => e.push(format!(
                    "elem.addr: {} names its struct without fields, which has no element size; step a pointer whose type writes the fields",
                    show(p)
                )),
                Op::CopyBytes(d, s, _) if name_only(d) || name_only(s) => e.push(format!(
                    "copy.bytes: {} and {}: a struct named without fields has no size to copy; use pointers whose type writes the fields",
                    show(d),
                    show(s)
                )),
                Op::HeapFree(p) if !matches!(ptr(p), Some((false, _))) => e.push(format!(
                    "heap.free: needs a pointer that is not volatile, got {}",
                    show(p)
                )),
                Op::CopyBytes(d, s, n) => {
                    match (ptr(d), ptr(s)) {
                        (Some((false, x)), Some((false, y))) => {
                            // Memory that holds a function pointer: `fnptr_flows` reports it.
                            if !(x.has_fnptr() || y.has_fnptr()) && !same_but_space(x, y) {
                                let (x, y) = fmt_pair(t(d), t(s));
                                e.push(format!(
                                    "copy.bytes: both pointers need the same pointee type, got {x} and {y}"
                                ));
                            }
                        }
                        _ => e.push(format!(
                            "copy.bytes: needs two pointers that are not volatile, got {} and {}",
                            show(d),
                            show(s)
                        )),
                    }
                    if !matches!(t(n), Ty::Int { .. }) {
                        e.push(format!(
                            "copy.bytes: the count must be an integer, got {}",
                            show(n)
                        ));
                    }
                }
                Op::Load(p) | Op::AtomicLoad(p) => {
                    let name = if matches!(i.op, Op::Load(_)) {
                        "load"
                    } else {
                        "atomic.load"
                    };
                    match ptr(p) {
                        Some((false, x)) if scalar(x) => {}
                        Some((true, _)) => e.push(format!(
                            "{name}: {} is volatile; only volatile.load and volatile.store access it (E7)",
                            show(p)
                        )),
                        _ => e.push(format!(
                            "{name}: needs a pointer to one scalar (an integer, `bool`, float or pointer), got {}; reach a field or an element with field.addr or elem.addr",
                            show(p)
                        )),
                    }
                }
                Op::Store(p, v) | Op::AtomicStore(p, v) => {
                    let name = if matches!(i.op, Op::Store(..)) {
                        "store"
                    } else {
                        "atomic.store"
                    };
                    match ptr(p) {
                        Some((false, x)) if scalar(x) => {
                            if !value_flow(t(v), x) {
                                let (from, to) = fmt_pair(t(v), x);
                                e.push(format!(
                                    "{name}: the value {v} is {from}, the pointer {p} points at {to}"
                                ));
                            }
                        }
                        Some((true, _)) => e.push(format!(
                            "{name}: {} is volatile; only volatile.load and volatile.store access it (E7)",
                            show(p)
                        )),
                        _ => e.push(format!(
                            "{name}: needs a pointer to one scalar (an integer, `bool`, float or pointer), got {}; reach a field or an element with field.addr or elem.addr",
                            show(p)
                        )),
                    }
                }
                Op::VolatileLoad(p) if !matches!(ptr(p), Some((true, Ty::Int { .. }))) => {
                    e.push(format!(
                        "volatile.load: needs a pointer to a volatile integer, got {}",
                        show(p)
                    ))
                }
                Op::VolatileStore(p, v) => match ptr(p) {
                    Some((true, x @ Ty::Int { .. })) => {
                        if t(v) != x {
                            e.push(format!(
                                "volatile.store: the value {v} is {}, the pointer {p} points at {}",
                                show(v),
                                fmt_ty(x)
                            ));
                        }
                    }
                    _ => e.push(format!(
                        "volatile.store: needs a pointer to a volatile integer, got {}",
                        show(p)
                    )),
                },
                Op::AtomicAdd { ptr: p, val, .. } => match ptr(p) {
                    Some((false, x @ (Ty::Int { .. } | Ty::Float { .. }))) => {
                        if t(val) != x {
                            e.push(format!(
                                "atomic.rmw add: the value {val} is {}, the pointer {p} points at {}",
                                show(val),
                                fmt_ty(x)
                            ));
                        }
                    }
                    _ => e.push(format!(
                        "atomic.rmw add: needs a pointer to an integer or a float that is not volatile, got {}",
                        show(p)
                    )),
                },
                Op::Call(c, _) if m.func(c).is_none() && !c.starts_with("@#") => {
                    e.push(format!("call `{c}`: no such function"))
                }
                Op::GlobalAddr(g) if !m.globals.iter().any(|x| &x.name == g) => {
                    e.push(format!("global.addr `{g}`: no such global"))
                }
                _ => {}
            }
            // Every value has a type. One that an error above explains is not reported twice.
            if let Some(d) = &i.dest
                && !ty.contains_key(d.as_str())
                && e.is_empty()
                && !matches!(
                    i.op,
                    Op::FuncAddr(_) | Op::CallExtern(..) | Op::FieldAddr(..)
                )
                && !matches!(&i.op, Op::Call(c, _) if c.starts_with("@#"))
            {
                e.push(format!(
                    "`{d}` has no type: this instruction gives no value, or its operands do not give it one"
                ));
            }
            errs.extend(e.into_iter().map(|msg| verify_err(f, i.line, msg)));
        }
        let line = bl.term_line;
        let mut bad = |msg: String| errs.push(verify_err(f, line, msg));
        match &bl.term {
            Term::Ret(Some(v)) => {
                if let Some(from) = ty.get(v.as_str())
                    && !value_flow(from, &f.ret)
                {
                    let (from, to) = fmt_pair(from, &f.ret);
                    bad(format!(
                        "ret {v}: the value is {from}, the function returns {to}"
                    ));
                }
            }
            Term::Ret(None) if f.ret != Ty::Unit => bad(format!(
                "ret: the function returns {}, so `ret` needs a value",
                fmt_ty(&f.ret)
            )),
            Term::CondBr(c, ..) => {
                if let Some(t) = ty.get(c.as_str())
                    && *t != Ty::Bool
                {
                    bad(format!("cond_br: needs a `bool`, got {}", fmt_ty(t)));
                }
            }
            _ => {}
        }
        // Every edge: the block exists, takes as many arguments as it is given, and each
        // argument has the parameter's type.
        for (l, args) in jumps(&bl.term) {
            let Some(to) = index.get(l.as_str()).map(|&k| &f.blocks[k]) else {
                bad(format!("branch to `^{l}`: no such block"));
                continue;
            };
            if args.len() != to.params.len() {
                bad(format!(
                    "branch to `^{l}`: the block takes {} argument(s), got {}",
                    to.params.len(),
                    args.len()
                ));
                continue;
            }
            for (a, (pn, pt)) in args.iter().zip(&to.params) {
                if let Some(from) = ty.get(a.as_str())
                    && !value_flow(from, pt)
                {
                    let (from, to) = fmt_pair(from, pt);
                    bad(format!(
                        "block argument {a} to ^{l}({pn}): the value is {from}, the parameter is {to}"
                    ));
                }
            }
        }
    }
}

/// Every edge of a terminator: the target label and the arguments passed to it.
fn jumps(t: &Term) -> Vec<(&String, &Vec<String>)> {
    match t {
        Term::Br(l, a) => vec![(l, a)],
        Term::CondBr(_, (l1, a1), (l2, a2)) => vec![(l1, a1), (l2, a2)],
        Term::Switch(_, (d, da), cases) => std::iter::once((d, da))
            .chain(cases.iter().map(|(_, (l, a))| (l, a)))
            .collect(),
        _ => vec![],
    }
}

/// One definition per name (spec/ir-v0.md section 8, "Names"): the interpreter's tables keep
/// the last definition of a name and the verifier and the backends look up the first, so a
/// second `global`/`rodata`, function or extern of one name is a different program on each.
/// A function and an extern may share a name (section 4: separate tables, `call` names the
/// one and `call_extern` the other, #168); a global shares its name with neither.
fn unique_names(m: &Module, errs: &mut Vec<Diag>) {
    let mut bad = |line: usize, msg: String| errs.push(Diag::new("verify", line, msg));
    let mut globals = HashSet::new();
    for g in &m.globals {
        if !globals.insert(g.name.as_str()) {
            bad(0, format!("global `{}` is defined more than once", g.name));
        }
    }
    let mut externs = HashSet::new();
    for e in &m.externs {
        if !externs.insert(e.name.as_str()) {
            bad(0, format!("extern `{}` is declared more than once", e.name));
        } else if globals.contains(e.name.as_str()) {
            bad(0, format!("`{}` is both a global and an extern", e.name));
        }
    }
    let mut fns = HashSet::new();
    for f in &m.fns {
        if !fns.insert(f.name.as_str()) {
            bad(
                f.line,
                format!("function `{}` is defined more than once", f.name),
            );
        } else if globals.contains(f.name.as_str()) {
            bad(
                f.line,
                format!("`{}` is both a global and a function", f.name),
            );
        }
    }
}

/// Struct types are nominal (ADR-0038 decision 8): a struct name has one field list in a
/// module. Every spelling of a name with fields has the same fields (pointer address spaces
/// aside), which makes [`same_but_space`] an equivalence; the spelling without fields names
/// that definition and is written only as the pointee of a pointer (a class object, whose
/// type may refer to itself), because nothing else about it has a size.
fn struct_rules(m: &Module, st: &Structs, errs: &mut Vec<Diag>) {
    // What is wrong with each name, reported once.
    let mut clash: Vec<(&str, String)> = Vec::new();
    let mut bare: Vec<&str> = Vec::new();
    fn walk<'m>(
        t: &'m Ty,
        pointee: bool,
        st: &Structs<'m>,
        clash: &mut Vec<(&'m str, String)>,
        bare: &mut Vec<&'m str>,
    ) {
        match t {
            Ty::Struct(n, fs) => {
                match st.defined(n) {
                    Some(_) if fs.is_empty() => {
                        if !pointee && !bare.contains(&n.as_str()) {
                            bare.push(n);
                        }
                    }
                    Some(def) => {
                        let same = def.len() == fs.len()
                            && def.iter().zip(fs).all(|(x, y)| same_but_space(x, y));
                        if !same && !clash.iter().any(|c| c.0 == n) {
                            clash.push((n, format!("{} and {}", fmt_fields(def), fmt_fields(fs))));
                        }
                    }
                    None => {}
                }
                fs.iter().for_each(|f| walk(f, false, st, clash, bare));
            }
            Ty::Array(e, _) => walk(e, false, st, clash, bare),
            Ty::Ptr { pointee, .. } => walk(pointee, true, st, clash, bare),
            Ty::FnPtr(sig) => {
                sig.params
                    .iter()
                    .for_each(|p| walk(p, false, st, clash, bare));
                walk(&sig.ret, false, st, clash, bare);
            }
            _ => {}
        }
    }
    // The module's own definitions: one per name, each a spelling like any other.
    let mut defined = HashSet::new();
    for (n, fs) in &m.struct_defs {
        if !defined.insert(n.as_str()) {
            errs.push(Diag::new(
                "verify",
                0,
                format!("struct {n} is defined more than once"),
            ));
        }
        if let Some(def) = st.defined(n) {
            let same =
                def.len() == fs.len() && def.iter().zip(fs).all(|(x, y)| same_but_space(x, y));
            if !same && !clash.iter().any(|c| c.0 == n) {
                clash.push((n, format!("{} and {}", fmt_fields(def), fmt_fields(fs))));
            }
        }
        fs.iter()
            .for_each(|f| walk(f, false, st, &mut clash, &mut bare));
    }
    m.each_ty(|t| walk(t, false, st, &mut clash, &mut bare));
    for (n, how) in clash {
        errs.push(Diag::new(
            "verify",
            0,
            format!(
                "struct {n} is written with two different field lists, {how}: a struct name has one field list in a module (ADR-0038 decision 8)"
            ),
        ));
    }
    for n in bare {
        errs.push(Diag::new(
            "verify",
            0,
            format!(
                "struct {n} is written without its fields where its size is needed: only a pointer's pointee may name a struct that has fields without them (ADR-0038 decision 8)"
            ),
        ));
    }
}

/// The signatures of the functions a host starts (spec/ir-v0.md section 5): the `entry`
/// function and an interrupt handler are called with no arguments, so they take no
/// parameters; a handler's result is read by nobody, so it returns `unit` (the `entry`
/// function may return a value: the interpreter hands it to its caller as the run's outcome
/// and a backend's start code drops it; the frontend emits `#[entry] fn main() -> u32`). A
/// module has at most one `entry` and one handler per interrupt. A kernel's and an export's
/// arguments come from the host, which checks them against the signature
/// ([`crate::interp::Machine::launch`], `call_export`).
fn root_rules(m: &Module, errs: &mut Vec<Diag>) {
    let mut entry = false;
    let mut irqs = HashSet::new();
    for f in &m.fns {
        if f.attrs.entry && !f.params.is_empty() {
            errs.push(verify_err(
                f,
                f.line,
                "the entry function takes no parameters: nothing passes it arguments",
            ));
        }
        if f.attrs.interrupt.is_some() && (!f.params.is_empty() || f.ret != Ty::Unit) {
            errs.push(verify_err(
                f,
                f.line,
                "an interrupt handler takes no parameters and returns unit: nothing passes it arguments or reads its result",
            ));
        }
        if f.attrs.entry && std::mem::replace(&mut entry, true) {
            errs.push(verify_err(
                f,
                f.line,
                "a module has one `entry` function, and this is a second",
            ));
        }
        if let Some(n) = f.attrs.interrupt
            && !irqs.insert(n)
        {
            errs.push(verify_err(
                f,
                f.line,
                format!("a second handler for interrupt({n})"),
            ));
        }
    }
}

/// The first volatile pointer type inside `t` (`t` included, at any depth) whose pointee
/// holds a struct: is one, or is an array whose elements are, at any depth.
fn volatile_struct(t: &Ty) -> Option<&Ty> {
    fn holds_struct(t: &Ty) -> bool {
        match t {
            Ty::Struct(..) => true,
            Ty::Array(e, _) => holds_struct(e),
            _ => false,
        }
    }
    match t {
        Ty::Ptr {
            volatile: true,
            pointee,
            ..
        } if holds_struct(pointee) => Some(t),
        Ty::Ptr { pointee: e, .. } | Ty::Array(e, _) => volatile_struct(e),
        Ty::Struct(_, fs) => fs.iter().find_map(volatile_struct),
        Ty::FnPtr(s) => s.params.iter().chain([&s.ret]).find_map(volatile_struct),
        _ => None,
    }
}

/// A volatile pointer points at an integer or an array of integers, never at a struct
/// (ADR-0038 decision 10): IR v0 defines no layout for a block of device registers written
/// as a struct (the interpreter stepped `field.addr`/`elem.addr` through one by packed
/// offsets, cg-thumb by aligned ones), and no producer needs one. Checked on every type the
/// module writes, at any depth, so no value of such a type exists: `field.addr` never steps
/// through a volatile pointer, and `inttoptr` makes no volatile struct pointer.
fn volatile_rules(m: &Module, errs: &mut Vec<Diag>) {
    let msg = |t: &Ty| {
        format!(
            "{}: a volatile pointer points at an integer or an array of integers, not at a struct: IR v0 defines no layout for device registers written as a struct (ADR-0038 decision 10)",
            fmt_ty(t)
        )
    };
    for (n, fs) in &m.struct_defs {
        if let Some(v) = fs.iter().find_map(volatile_struct) {
            errs.push(Diag::new("verify", 0, format!("struct {n}: {}", msg(v))));
        }
    }
    for e in &m.externs {
        if let Some(v) = e.params.iter().chain([&e.ret]).find_map(volatile_struct) {
            errs.push(Diag::new(
                "verify",
                0,
                format!("extern fn @{}: {}", e.name, msg(v)),
            ));
        }
    }
    for g in &m.globals {
        if let Some(v) = volatile_struct(&g.ty) {
            errs.push(Diag::new(
                "verify",
                0,
                format!("global @{}: {}", g.name, msg(v)),
            ));
        }
    }
    for f in &m.fns {
        let mut at = |line: usize, t: &Ty| {
            if let Some(v) = volatile_struct(t) {
                errs.push(verify_err(f, line, msg(v)));
            }
        };
        f.params.iter().for_each(|(_, t)| at(f.line, t));
        at(f.line, &f.ret);
        for b in &f.blocks {
            b.params.iter().for_each(|(_, t)| at(b.term_line, t));
            for i in &b.insts {
                match &i.op {
                    Op::Const(t, _)
                    | Op::Zext(t, _)
                    | Op::Sext(t, _)
                    | Op::Trunc(t, _)
                    | Op::IntToPtr(_, t)
                    | Op::FnPtrNull(t)
                    | Op::StackAlloc(t)
                    | Op::HeapAlloc(t)
                    | Op::HeapAllocN(t, _)
                    | Op::HeapTryAllocN(t, ..)
                    | Op::GpuSharedAlloc(t)
                    | Op::FCvt(t, _) => at(i.line, t),
                    _ => {}
                }
            }
        }
    }
}

/// Verifier rules (spec/ir-v0.md section 8) that keep the interpreter and the backends in step.
/// Run by `check`, `Machine::new` and the backends before anything executes.
pub fn verify(m: &Module) -> Result<(), Vec<Diag>> {
    m.with_index(|| verify_indexed(m))
}

/// [`verify`] inside [`Module::with_index`] (issue #218).
fn verify_indexed(m: &Module) -> Result<(), Vec<Diag>> {
    let mut errs = Vec::new();
    unique_names(m, &mut errs);
    let st = m.structs();
    struct_rules(m, &st, &mut errs);
    volatile_rules(m, &mut errs);
    root_rules(m, &mut errs);
    for g in &m.globals {
        let u8t = Ty::Int {
            signed: false,
            bits: 8,
        };
        if let Some(bs) = &g.bytes
            && g.ty != Ty::Array(Box::new(u8t), bs.len() as u64)
        {
            errs.push(Diag::new(
                "verify",
                0,
                format!("rodata {}: the type must be [u8; {}]", g.name, bs.len()),
            ));
        }
        if let Some(es) = &g.elems {
            // A typed `rodata` array: scalar leaves, one literal each (RFC-0012 section 5).
            let leaves = {
                let (mut t, mut n) = (&g.ty, 1u64);
                while let Ty::Array(e, k) = t {
                    (t, n) = (e, n.saturating_mul(*k));
                }
                n
            };
            let t = g.leaf_ty();
            let fits = |l: &Lit| match (t, l) {
                (Ty::Int { signed, bits }, Lit::Int(v)) => {
                    let (lo, hi) = if *signed {
                        (-(1i128 << (bits - 1)), 1i128 << (bits - 1))
                    } else {
                        (0, 1i128 << bits)
                    };
                    *v >= lo && *v < hi
                }
                (Ty::Bool, Lit::Bool(_)) | (Ty::Float { .. }, Lit::Float(..)) => true,
                _ => false,
            };
            if !matches!(g.ty, Ty::Array(..)) || es.len() as u64 != leaves || !es.iter().all(fits) {
                errs.push(Diag::new(
                    "verify",
                    0,
                    format!(
                        "rodata {}: a typed rodata array is `[T; N]` of a scalar `T` (or arrays of one) with one literal of `T` per element",
                        g.name
                    ),
                ));
            }
        }
        if !g.ty.sized() {
            errs.push(Diag::new(
                "verify",
                0,
                format!("global {}: the type's size overflows 64 bits", g.name),
            ));
        }
        // A writable global's literal sets every scalar leaf (section 2): it must be a value
        // of each leaf's type. `0` also makes a `bool` field of a struct false, and a pointer
        // field starts unset whatever the literal.
        if !g.is_rodata() {
            let mut elem = &g.ty;
            while let Ty::Array(e, _) = elem {
                elem = e;
            }
            let in_struct = matches!(elem, Ty::Struct(..));
            let mut leaves = Vec::new();
            scalar_leaves(elem, &mut leaves);
            if let Some(t) = leaves.into_iter().find(|t| {
                !(matches!(t, Ty::Ptr { .. } | Ty::FnPtr(_))
                    || lit_fits(t, &g.init)
                    || (in_struct && **t == Ty::Bool && g.init == Lit::Int(0)))
            }) {
                errs.push(Diag::new(
                    "verify",
                    0,
                    format!(
                        "global {}: `{}` is not a literal of {}",
                        g.name,
                        fmt_lit(&g.init),
                        fmt_ty(t)
                    ),
                ));
            }
        }
        // A global's initializer is a literal, which cannot name a function, and IR v0 has no
        // null literal of a `fnptr` (`fnptr.null` is an instruction). RFC-0011 section 9 item
        // 11 needs a relocation form first.
        if st.has_fnptr(&g.ty) {
            errs.push(Diag::new(
                "verify",
                0,
                format!(
                    "global {}: a global may not hold a function pointer in IR v0; its initializer cannot express one",
                    g.name
                ),
            ));
        }
    }
    // RFC-0011 sections 4.5 and 7: `import("lib", "sym")` belongs on an `extern fn`, `sym` is
    // the extern's own name (the symbol is never mangled), and `lib` is a library file name.
    for e in &m.externs {
        let Some((lib, sym)) = &e.attrs.import else {
            continue;
        };
        if e.name.strip_prefix('@') != Some(sym.as_str()) {
            errs.push(
                Diag::new(
                    "verify",
                    0,
                    format!(
                        "import(\"{lib}\", \"{sym}\") must name the extern's own symbol `{}`",
                        e.name
                    ),
                )
                .with("fn", e.name.clone()),
            );
        }
        if !crate::ir::import_lib_ok(lib) {
            errs.push(
                Diag::new(
                    "verify",
                    0,
                    format!(
                        "import(\"{}\", \"{sym}\"): the library is a file name (letters, digits, `.`, `_`, `+`, `-`), not a path",
                        lib.escape_default()
                    ),
                )
                .with("fn", e.name.clone()),
            );
        }
    }
    for f in &m.fns {
        if f.attrs.import.is_some() {
            errs.push(verify_err(
                f,
                f.line,
                "import(…) belongs on an `extern fn`: a function with a body is not imported",
            ));
        }
        if let Some(sym) = &f.attrs.export {
            // RFC-0008 9.1: the IR name is the symbol, and no extern declares it.
            if f.name.strip_prefix('@') != Some(sym.as_str()) {
                errs.push(verify_err(
                    f,
                    f.line,
                    format!("export(\"{sym}\") must be the function's own name `@{sym}`"),
                ));
            }
            if m.externs.iter().any(|e| e.name == f.name) {
                errs.push(verify_err(
                    f,
                    f.line,
                    format!("`@{sym}` is both exported and declared as an extern"),
                ));
            }
        }
        rodata_stores(m, f, &mut errs);
        verify_ssa(f, &mut errs);
        let ty = value_types(m, &st, f);
        call_types(m, f, &ty, &mut errs);
        value_rules(m, &st, f, &ty, &mut errs);
        fnptr_flows(f, &ty, &mut errs);
        pointer_steps(f, &st, &ty, &mut errs);
        let mut names: Vec<&&str> = ty.keys().collect();
        names.sort();
        for v in names {
            if !ty[*v].sized() {
                errs.push(verify_err(
                    f,
                    0,
                    format!("{v}: the type's size overflows 64 bits"),
                ));
            }
        }
        for (b, bl) in f.blocks.iter().enumerate() {
            for i in &bl.insts {
                match &i.op {
                    Op::StackAlloc(_) if b > 0 => errs.push(verify_err(
                        f,
                        i.line,
                        "stack.alloc must be in the entry block",
                    )),
                    Op::FuncAddr(g) => match m.func(g) {
                        None => errs.push(verify_err(
                            f,
                            i.line,
                            format!("func.addr `{g}`: no such function"),
                        )),
                        // Foreign code enters an address-taken function with the C ABI
                        // (RFC-0011 section 4.2): never the program's entry, a handler or a
                        // kernel, and there is no `gpu` pointer type.
                        Some(t)
                            if t.attrs.export.is_none()
                                && (t.attrs.entry
                                    || t.attrs.interrupt.is_some()
                                    || t.attrs.kernel
                                    || t.attrs.gpu) =>
                        {
                            errs.push(verify_err(
                                f,
                                i.line,
                                format!(
                                    "func.addr `{g}`: an entry, handler, kernel or `gpu` function has no function pointer"
                                ),
                            ))
                        }
                        _ => {}
                    },
                    Op::FnPtrNull(t) if !matches!(t, Ty::FnPtr(_)) => errs.push(verify_err(
                        f,
                        i.line,
                        format!("fnptr.null needs a function pointer type, got {}", fmt_ty(t)),
                    )),
                    Op::FnPtrIsNull(p) => match ty.get(p.as_str()) {
                        Some(Ty::FnPtr(_)) | None => {}
                        Some(t) => errs.push(verify_err(
                            f,
                            i.line,
                            format!(
                                "fnptr.is_null needs a function pointer, got {}",
                                fmt_ty(t)
                            ),
                        )),
                    },
                    // A borrow-check marker (RFC-0013 §4.3) lives only inside the frontend,
                    // which erases it; one that got here fails closed.
                    Op::Call(c, _) if c.starts_with("@#") => errs.push(verify_err(
                        f,
                        i.line,
                        format!("`{c}` is a borrow-check marker, which the frontend erases"),
                    )),
                    Op::CallExtern(c, _) if m.ext(c).is_none() => errs.push(verify_err(
                        f,
                        i.line,
                        format!("call_extern `{c}`, which is not an extern"),
                    )),
                    Op::Zext(t, a) | Op::Sext(t, a) | Op::Trunc(t, a) => {
                        let (Some(src), Ty::Int { bits: to, .. }) = (ty.get(a.as_str()), t) else {
                            continue;
                        };
                        let Some(from) = width(src) else { continue };
                        // Same-width `zext` that changes signedness reinterprets the bits (the
                        // frontend's `as` between same-width integers).
                        let reinterpret = matches!(src, Ty::Int { .. }) && src != t;
                        let (name, ok) = match &i.op {
                            Op::Trunc(..) => ("trunc", from > *to),
                            Op::Zext(..) => ("zext", from < *to || (from == *to && reinterpret)),
                            _ => ("sext", from < *to),
                        };
                        if !ok {
                            errs.push(verify_err(
                                f,
                                i.line,
                                format!(
                                    "{name}.{} from {} ({from} bits): trunc must narrow, zext/sext must widen",
                                    fmt_ty(t),
                                    fmt_ty(src)
                                ),
                            ));
                        }
                    }
                    Op::HeapAllocN(t, n) | Op::HeapTryAllocN(t, n, _)
                        if ty
                            .get(n.as_str())
                            .is_some_and(|c| !matches!(c, Ty::Int { signed: false, .. })) =>
                    {
                        let name = if matches!(i.op, Op::HeapAllocN(..)) {
                            "heap.alloc_n"
                        } else {
                            "heap.try_alloc_n"
                        };
                        errs.push(verify_err(
                            f,
                            i.line,
                            format!(
                                "{name} {}: the count must be an unsigned integer, got {}",
                                fmt_ty(t),
                                fmt_ty(&ty[n.as_str()])
                            ),
                        ));
                    }
                    Op::FieldAddr(p, k) => match ty.get(p.as_str()) {
                        Some(Ty::Ptr { pointee, .. }) => match &**pointee {
                            // A struct written without fields has the fields of the module's
                            // one definition of its name (ADR-0038 decision 8), or none.
                            Ty::Struct(name, fs) => {
                                let n = st.fields(name, fs).len();
                                if (*k as usize) >= n {
                                    errs.push(verify_err(
                                        f,
                                        i.line,
                                        format!("field.addr {k}: struct {name} has {n} field(s)"),
                                    ));
                                }
                            }
                            _ => errs.push(verify_err(
                                f,
                                i.line,
                                format!(
                                    "field.addr needs a pointer to a struct, got {}",
                                    fmt_ty(&ty[p.as_str()])
                                ),
                            )),
                        },
                        None => {}
                        Some(t) => errs.push(verify_err(
                            f,
                            i.line,
                            format!("field.addr needs a pointer to a struct, got {}", fmt_ty(t)),
                        )),
                    },
                    Op::HeapTryAllocN(t, _, d) => match ty.get(d.as_str()) {
                        // A plain pointer to a plain `ptr<T>` (any address spaces): the
                        // success path is a `store` of the new pointer through it.
                        Some(Ty::Ptr {
                            volatile: false,
                            pointee,
                            ..
                        }) if matches!(&**pointee, Ty::Ptr { volatile: false, pointee: e, .. } if same_but_space(e, t)) => {}
                        None => {}
                        Some(d) => errs.push(verify_err(
                            f,
                            i.line,
                            format!(
                                "heap.try_alloc_n {}: the destination must be a pointer to ptr<{}>, neither volatile, got {}",
                                fmt_ty(t),
                                fmt_ty(t),
                                fmt_ty(d)
                            ),
                        )),
                    },
                    Op::ElemAddr(_, x) => match ty.get(x.as_str()) {
                        Some(Ty::Int { .. }) | None => {}
                        Some(t) => errs.push(verify_err(
                            f,
                            i.line,
                            format!("elem.addr index must be an integer, got {}", fmt_ty(t)),
                        )),
                    },
                    Op::BoundsCheck(x, n) => match (ty.get(x.as_str()), ty.get(n.as_str())) {
                        (Some(a @ Ty::Int { .. }), Some(b)) if a == b => {}
                        (Some(a), Some(b)) => errs.push(verify_err(
                            f,
                            i.line,
                            format!(
                                "bounds.check needs two operands of the same integer type, got {} and {}",
                                fmt_ty(a),
                                fmt_ty(b)
                            ),
                        )),
                        _ => {}
                    },
                    _ => {}
                }
            }
            if let Term::Switch(v, _, cases) = &bl.term {
                let line = bl.term_line;
                match ty.get(v.as_str()) {
                    Some(t @ Ty::Int { signed, bits }) => {
                        let (lo, hi) = if *signed {
                            (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1)
                        } else {
                            (0, (1i128 << bits) - 1)
                        };
                        for (k, (c, _)) in cases.iter().enumerate() {
                            if !(lo..=hi).contains(c) {
                                errs.push(verify_err(
                                    f,
                                    line,
                                    format!("switch case {c} does not fit {}", fmt_ty(t)),
                                ));
                            }
                            if cases[..k].iter().any(|d| d.0 == *c) {
                                errs.push(verify_err(
                                    f,
                                    line,
                                    format!("switch case {c} appears twice"),
                                ));
                            }
                        }
                    }
                    Some(t) => errs.push(verify_err(
                        f,
                        line,
                        format!("switch needs an integer value, got {}", fmt_ty(t)),
                    )),
                    None => {}
                }
            }
        }
    }
    atomic_alignment(m, &mut errs);
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

/// The values a terminator reads: its condition or switch value, returned value and block
/// arguments (read at the end of the block that branches).
fn term_operands(t: &Term) -> Vec<&str> {
    fn args((_, a): &(String, Vec<String>)) -> impl Iterator<Item = &str> {
        a.iter().map(String::as_str)
    }
    match t {
        Term::Br(_, a) => a.iter().map(String::as_str).collect(),
        Term::CondBr(c, x, y) => std::iter::once(c.as_str())
            .chain(args(x))
            .chain(args(y))
            .collect(),
        Term::Switch(v, d, cases) => std::iter::once(v.as_str())
            .chain(args(d))
            .chain(cases.iter().flat_map(|c| args(&c.1)))
            .collect(),
        Term::Ret(v) => v.iter().map(String::as_str).collect(),
        Term::Trap(_) => Vec::new(),
    }
}

/// Labels a terminator can jump to.
fn successors(t: &Term) -> Vec<&str> {
    match t {
        Term::Br(l, _) => vec![l],
        Term::CondBr(_, (a, _), (b, _)) => vec![a, b],
        Term::Switch(_, (d, _), cases) => std::iter::once(d.as_str())
            .chain(cases.iter().map(|c| c.1.0.as_str()))
            .collect(),
        Term::Ret(_) | Term::Trap(_) => Vec::new(),
    }
}

/// The index of each block by label (the first, for a duplicate label, as the interpreter jumps).
fn block_index(f: &Func) -> HashMap<&str, usize> {
    let mut m = HashMap::new();
    for (b, bl) in f.blocks.iter().enumerate() {
        m.entry(bl.label.as_str()).or_insert(b);
    }
    m
}

/// Immediate dominators over the control-flow graph (Cooper, Harvey and Kennedy, "A Simple,
/// Fast Dominance Algorithm"). `None` for blocks unreachable from the entry block; the entry
/// block is its own immediate dominator. Jumps to unknown labels are ignored here.
fn idoms(f: &Func) -> Vec<Option<usize>> {
    let n = f.blocks.len();
    let index: HashMap<&str, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(b, bl)| (bl.label.as_str(), b))
        .collect();
    let succ: Vec<Vec<usize>> = f
        .blocks
        .iter()
        .map(|bl| {
            successors(&bl.term)
                .into_iter()
                .filter_map(|l| index.get(l).copied())
                .collect()
        })
        .collect();
    // Postorder of the reachable blocks (iterative depth-first search from the entry block).
    let mut post = Vec::with_capacity(n);
    let mut seen = vec![false; n];
    let mut stack = vec![(0, 0)];
    seen[0] = true;
    while let Some((b, k)) = stack.pop() {
        if let Some(&s) = succ[b].get(k) {
            stack.push((b, k + 1));
            if !seen[s] {
                seen[s] = true;
                stack.push((s, 0));
            }
        } else {
            post.push(b);
        }
    }
    let mut order = vec![usize::MAX; n];
    for (k, &b) in post.iter().enumerate() {
        order[b] = k;
    }
    let mut preds = vec![Vec::new(); n];
    for &b in &post {
        for &s in &succ[b] {
            preds[s].push(b);
        }
    }
    let mut idom = vec![None; n];
    idom[0] = Some(0);
    // Walk both blocks up the dominator tree until they meet (the entry is last in postorder).
    let intersect = |idom: &[Option<usize>], mut a: usize, mut b: usize| {
        while a != b {
            while order[a] < order[b] {
                a = idom[a].expect("processed");
            }
            while order[b] < order[a] {
                b = idom[b].expect("processed");
            }
        }
        a
    };
    loop {
        let mut changed = false;
        // Reverse postorder, skipping the entry block.
        for &b in post.iter().rev().skip(1) {
            let mut new = None;
            for &p in &preds[b] {
                if idom[p].is_some() {
                    new = Some(new.map_or(p, |q| intersect(&idom, p, q)));
                }
            }
            if new != idom[b] {
                idom[b] = new;
                changed = true;
            }
        }
        if !changed {
            return idom;
        }
    }
}

/// SSA well-formedness (spec/ir-v0.md section 8): every value is defined once, and every use
/// (instruction operand, terminator operand, block argument) is dominated by its definition.
/// Function parameters are defined everywhere (the entry block's parameters, when present, must
/// restate them exactly); a block's parameters at its entry. A use in a
/// block unreachable from the entry block never executes: it only has to name a value the
/// function defines somewhere. A definition in an unreachable block dominates nothing reachable.
/// Block labels must be unique, so the control-flow graph checked is the one that runs.
fn verify_ssa(f: &Func, errs: &mut Vec<Diag>) {
    if f.blocks.is_empty() {
        return;
    }
    // The interpreter jumps to the first block with a label: with a duplicate, the graph checked
    // below would not be the one that runs, so stop here.
    let mut labels = HashSet::new();
    let mut dup = false;
    for bl in &f.blocks {
        if !labels.insert(bl.label.as_str()) {
            dup = true;
            errs.push(verify_err(
                f,
                bl.insts.first().map_or(bl.term_line, |i| i.line),
                format!("block `^{}` is defined more than once", bl.label),
            ));
        }
    }
    if dup {
        return;
    }
    // The entry block's parameters are absent or exactly the function's (same names, types and
    // order; section 2's example): the same values, not new definitions.
    let entry = &f.blocks[0];
    let restated = entry.params.is_empty() || entry.params == f.params;
    if !restated {
        errs.push(verify_err(
            f,
            entry.insts.first().map_or(entry.term_line, |i| i.line),
            "the entry block's parameters must be absent or exactly the function's parameters",
        ));
    }
    // No branch goes to the entry block: it runs once per call, so each `stack.alloc` (entry
    // block only) makes exactly one object per call (section 4), and a backend may place each
    // one at a fixed spot in the frame.
    for bl in &f.blocks {
        let targets: Vec<&str> = match &bl.term {
            Term::Br(l, _) => vec![l],
            Term::CondBr(_, (a, _), (b, _)) => vec![a, b],
            Term::Switch(_, (d, _), cases) => std::iter::once(d.as_str())
                .chain(cases.iter().map(|(_, (l, _))| l.as_str()))
                .collect(),
            Term::Ret(_) | Term::Trap(_) => vec![],
        };
        if targets.contains(&entry.label.as_str()) {
            errs.push(verify_err(
                f,
                bl.term_line,
                format!(
                    "`^{}` branches to the entry block `^{}`, which runs once per call",
                    bl.label, entry.label
                ),
            ));
        }
    }
    // Where each value is defined: `None` for a function parameter, else the block and the
    // position in it (0 = block entry, k + 1 = after instruction k).
    type At = Option<(usize, usize)>;
    let mut defs: Vec<(&str, At, usize)> = f
        .params
        .iter()
        .map(|(n, _)| (n.as_str(), None, f.line))
        .collect();
    for (b, bl) in f.blocks.iter().enumerate() {
        let line = bl.insts.first().map_or(bl.term_line, |i| i.line);
        defs.extend(
            bl.params
                .iter()
                // Restated entry parameters are not definitions. A mismatched entry block is
                // reported above: skip its parameters named like a function parameter rather
                // than report them again as redefinitions.
                .filter(|(n, _)| b > 0 || !(restated || f.params.iter().any(|(m, _)| m == n)))
                .map(|(n, _)| (n.as_str(), Some((b, 0)), line)),
        );
        for (k, i) in bl.insts.iter().enumerate() {
            if let Some(d) = &i.dest {
                defs.push((d, Some((b, k + 1)), i.line));
            }
        }
    }
    let mut def: HashMap<&str, At> = HashMap::new();
    for (name, at, line) in defs {
        if def.insert(name, at).is_some() {
            errs.push(verify_err(
                f,
                line,
                format!("`{name}` is defined more than once"),
            ));
        }
    }
    let idom = idoms(f);
    let dominates = |a: usize, mut b: usize| loop {
        if a == b {
            return true;
        }
        match idom[b] {
            Some(p) if p != b => b = p,
            _ => return false,
        }
    };
    for (b, bl) in f.blocks.iter().enumerate() {
        let uses = bl
            .insts
            .iter()
            .enumerate()
            .flat_map(|(k, i)| operands(&i.op).into_iter().map(move |v| (v, k, i.line)))
            .chain(
                term_operands(&bl.term)
                    .into_iter()
                    .map(|v| (v, bl.insts.len(), bl.term_line)),
            );
        for (v, pos, line) in uses {
            let err = |msg: String| verify_err(f, line, msg).with("block", bl.label.clone());
            match def.get(v) {
                None => errs.push(err(format!("undefined value `{v}`"))),
                // Unreachable use, or a function parameter.
                _ if idom[b].is_none() => {}
                Some(None) => {}
                Some(Some((db, dpos))) if *db == b => {
                    if *dpos > pos {
                        errs.push(err(format!("`{v}` is used before its definition")));
                    }
                }
                Some(Some((db, _))) => {
                    if !dominates(*db, b) {
                        errs.push(err(format!(
                            "`{v}` is used in `^{}`, which its definition in `^{}` does not dominate",
                            bl.label, f.blocks[*db].label
                        )));
                    }
                }
            }
        }
    }
}

/// A struct's field list, `{u32, ptr<struct A, private>}` (nested structs by name).
fn fmt_fields(fs: &[Ty]) -> String {
    format!(
        "{{{}}}",
        fs.iter().map(fmt_ty).collect::<Vec<_>>().join(", ")
    )
}

/// Two types for one error message: as [`fmt_ty`] writes them, and with the fields of their
/// structs when that would print the same text for both (structs of one name).
fn fmt_pair(a: &Ty, b: &Ty) -> (String, String) {
    fn full(t: &Ty) -> String {
        match t {
            Ty::Struct(n, fs) => format!("struct {n} {}", fmt_fields(fs)),
            Ty::Array(e, n) => format!("[{}; {n}]", full(e)),
            Ty::Ptr { pointee, .. } => {
                let outer = fmt_ty(t);
                outer.replacen(&fmt_ty(pointee), &full(pointee), 1)
            }
            t => fmt_ty(t),
        }
    }
    let (x, y) = (fmt_ty(a), fmt_ty(b));
    if x == y { (full(a), full(b)) } else { (x, y) }
}

/// A type as IR text writes it (`u32`, `ptr<u8, private>`, `[u32; 4]`); a struct by its name.
fn fmt_ty(t: &Ty) -> String {
    match t {
        Ty::Int { signed, bits } => format!("{}{bits}", if *signed { 'i' } else { 'u' }),
        Ty::Bool => "bool".into(),
        Ty::Float { bits } => format!("f{bits}"),
        Ty::Unit => "unit".into(),
        Ty::Array(e, n) => format!("[{}; {n}]", fmt_ty(e)),
        Ty::Struct(name, _) => format!("struct {name}"),
        Ty::Ptr {
            volatile,
            pointee,
            space,
        } => format!(
            "ptr<{}{}, {}>",
            if *volatile { "volatile " } else { "" },
            fmt_ty(pointee),
            match space {
                Space::Private => "private",
                Space::Global => "global",
                Space::Shared => "shared",
                Space::Host => "host",
            }
        ),
        Ty::FnPtr(s) => format!(
            "fnptr<({}) -> {}{}{}>",
            s.params.iter().map(fmt_ty).collect::<Vec<_>>().join(", "),
            fmt_ty(&s.ret),
            if s.no_heap { ", cap(no_heap)" } else { "" },
            if s.ui_thread { ", cap(ui_thread)" } else { "" }
        ),
    }
}

/// Bit width of an integer or bool type.
fn width(t: &Ty) -> Option<u8> {
    match t {
        Ty::Int { bits, .. } => Some(*bits),
        Ty::Bool => Some(1),
        _ => None,
    }
}

/// Static type of every value whose type can be inferred.
/// A value whose type cannot be inferred is left out; [`value_rules`] rejects the instruction
/// that defines it. `st` is the module's struct table ([`Module::structs`]).
fn value_types<'a>(m: &Module, st: &Structs, f: &'a Func) -> HashMap<&'a str, Ty> {
    let mut ty: HashMap<&str, Ty> = f
        .params
        .iter()
        .map(|(n, t)| (n.as_str(), t.clone()))
        .collect();
    for b in &f.blocks {
        ty.extend(b.params.iter().map(|(n, t)| (n.as_str(), t.clone())));
    }
    // Values can be used in blocks listed before their definition: repeat until nothing changes.
    loop {
        let mut progress = false;
        for i in insts(f) {
            let Some(d) = i.dest.as_deref().filter(|d| !ty.contains_key(d)) else {
                continue;
            };
            if let Some(t) = result_ty(m, st, &i.op, &ty) {
                ty.insert(d, t);
                progress = true;
            }
        }
        if !progress {
            return ty;
        }
    }
}

pub(crate) fn result_ty<S: std::hash::BuildHasher>(
    m: &Module,
    st: &Structs,
    op: &Op,
    ty: &HashMap<&str, Ty, S>,
) -> Option<Ty> {
    let ptr = |t: &Ty, space| Ty::Ptr {
        volatile: false,
        pointee: Box::new(t.clone()),
        space,
    };
    let pointee = |p: &str| match ty.get(p)? {
        Ty::Ptr { pointee, .. } => Some((**pointee).clone()),
        _ => None,
    };
    // `elem.addr` and `field.addr` step through a volatile pointer: the result is volatile
    // too (ADR-0038 decision 4), so only `volatile.*` reaches the register behind it.
    let step = |p: &str, t: &Ty| match ty.get(p)? {
        Ty::Ptr {
            volatile, space, ..
        } => Some(Ty::Ptr {
            volatile: *volatile,
            pointee: Box::new(t.clone()),
            space: *space,
        }),
        _ => None,
    };
    Some(match op {
        Op::Const(t, _) | Op::Zext(t, _) | Op::Sext(t, _) | Op::Trunc(t, _) | Op::FCvt(t, _) => {
            t.clone()
        }
        Op::IntToPtr(_, t) => t.clone(),
        Op::Bin(_, _, a, _) | Op::Not(a) | Op::FBin(_, a, _) | Op::FNeg(a) => {
            ty.get(a.as_str())?.clone()
        }
        Op::Cmp(..) | Op::HeapTryAllocN(..) | Op::FnPtrIsNull(_) => Ty::Bool,
        Op::FuncAddr(g) => m.func_addr_ty(g)?,
        Op::FnPtrNull(t) => t.clone(),
        Op::CallIndirect(p, _) => match ty.get(p.as_str())? {
            Ty::FnPtr(s) => s.ret.clone(),
            _ => return None,
        },
        Op::ElemAddr(p, _) => match pointee(p)? {
            Ty::Array(e, _) => step(p, &e)?,
            t => step(p, &t)?,
        },
        // A struct written without fields is typed by the module's one definition of the
        // name (ADR-0038 decision 8).
        Op::FieldAddr(p, k) => match pointee(p)? {
            Ty::Struct(n, fs) => step(p, st.fields(&n, &fs).get(*k as usize)?)?,
            _ => return None,
        },
        Op::GlobalAddr(g) => {
            // `rodata` (text literals) is viewed like any other memory, through `private`
            // pointers: a `&str` may point at a literal or at a validated stack buffer.
            let g = m.globals.iter().find(|x| &x.name == g)?;
            let space = if g.is_rodata() {
                Space::Private
            } else {
                Space::Global
            };
            ptr(&g.ty, space)
        }
        Op::StackAlloc(t) | Op::HeapAlloc(t) | Op::HeapAllocN(t, _) => ptr(t, Space::Private),
        Op::GpuSharedAlloc(t) => ptr(t, Space::Shared),
        Op::Load(p) | Op::VolatileLoad(p) | Op::AtomicLoad(p) | Op::AtomicAdd { ptr: p, .. } => {
            pointee(p)?
        }
        Op::Call(c, _) => m.func(c)?.ret.clone(),
        Op::CallExtern(c, _) => m.ext(c)?.ret.clone(),
        Op::GpuLocalId(_) | Op::GpuWorkgroupId(_) => Ty::Int {
            signed: false,
            bits: 32,
        },
        _ => return None,
    })
}
