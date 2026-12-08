//! RFC-0013 stage 1 (§12): the borrow check's markers, side table and action table.
//!
//! Stage 1 runs no check. These tests pin what it does provide:
//! - lowering emits the six markers of §4.3 where the source borrows, moves, ends a scope or
//!   awaits, with a side-table entry for each marker and each call;
//! - every scope an exit edge leaves has its `storage.dead` markers on that edge (§11.10,
//!   "Exit edges");
//! - erasing the markers gives exactly the IR lowered without them, and no program's verdict
//!   changes (R4), over every `.onu` file of the repository, as a program and as a C library;
//! - the action table (§5.4) is closed and gives the table's actions;
//! - the review probes of §11.10 keep `main`'s verdicts, with the IR check's expected verdicts
//!   recorded for stage 2 (`tests/borrowck/probes/expect.txt`), and the disagreement file of §10
//!   is well formed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use onuri_interp::check::check;
use onuri_interp::front::borrowck::{self, ArgKind, Def, Effect, Marked, MarkedFunc, Marker, Role};
use onuri_interp::front::{Candidate, compile_library, compile_with, modules::compile_dir};
use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{Machine, Outcome, Val};
use onuri_interp::ir::{Func, Inst, Op, Term, Ty};

fn marked(src: &str) -> Marked {
    borrowck::compile_marked(src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()))
}

fn func<'m>(m: &'m Marked, name: &str) -> &'m MarkedFunc {
    m.func(name).unwrap_or_else(|| {
        let names: Vec<&str> = m.funcs.iter().map(|f| f.func.name.as_str()).collect();
        panic!("no marked function {name} among {names:?}")
    })
}

/// The markers of `f` in order: (marker, role, source text, operand).
fn markers(f: &MarkedFunc) -> Vec<(Marker, Role, String, Option<String>)> {
    f.func
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter_map(|i| {
            let (m, site, p) = borrowck::marker(&i.op)?;
            let s = &f.sites[site];
            assert_eq!(s.marker, m, "side-table entry {site} is for another marker");
            Some((m, s.role, s.text.clone(), p.map(str::to_string)))
        })
        .collect()
}

fn has(f: &MarkedFunc, m: Marker, role: Role, text: &str) -> bool {
    markers(f)
        .iter()
        .any(|(m2, r2, t2, _)| *m2 == m && *r2 == role && t2 == text)
}

fn assert_has(f: &MarkedFunc, m: Marker, role: Role, text: &str) {
    assert!(
        has(f, m, role, text),
        "no `{}` ({}) for `{text}` in\n{}",
        m.name(),
        role.name(),
        borrowck::dump(f)
    );
}

const PRELUDE: &str = "extern fn output(v: u32);
resource struct H { s: &[u32], t: &mut [u32] }
fn g(w: &mut Vec<u32>) -> u32 { w.push(3); return w.len(); }
fn sum(s: &[u32]) -> u32 { var t = 0u32; for x in s { t = t + x; } return t; }
fn eat(v: Vec<u32>) -> u32 { return v.len(); }
fn peek(v: &Vec<u32>) -> u32 { return v.len(); }
";

#[test]
fn each_borrow_form_gets_its_marker() {
    let src = format!(
        "{PRELUDE}
#[entry]
fn main() {{
    var v: Vec<u32> = Vec::new();
    v.push(1);
    let n = v.len();
    let k = g(&mut v);
    let p = peek(&v);
    var a = [1u32, 2, 3];
    var b = [4u32, 5, 6];
    let s = &a[0..2];
    output(sum(s));
    output(sum(&b));
    let r = &mut a;
    r[0] = 4;
    for x in &mut b {{ output(*x); }}
    var h = H {{ s: &a, t: &mut b }};
    output(h.s[0] + h.t[0]);
    let w = v;
    output(eat(w) + n + k + p);
}}"
    );
    let m = marked(&src);
    let f = func(&m, "@main");
    use Marker::*;
    assert_has(f, TwoPhase, Role::Receiver, "v"); // v.push(1): `&mut self`, O5
    assert_has(f, Shared, Role::Receiver, "v"); // v.len(): `&self`
    assert_has(f, TwoPhase, Role::Argument, "&mut v"); // O5 for a `&mut` argument
    assert_has(f, Shared, Role::Argument, "&v");
    assert_has(f, Shared, Role::Let, "&a[0..2]"); // O3: at the base of `&a[0..2]`
    assert_has(f, Shared, Role::Argument, "&b"); // a view formed for a slice parameter
    assert_has(f, Unique, Role::Let, "&mut a");
    assert_has(f, Unique, Role::Loop, "&mut b"); // O6: one loan for the whole loop
    assert_has(f, Shared, Role::Holder, "&a");
    assert_has(f, Unique, Role::Holder, "&mut b");
    assert_has(f, Move, Role::MoveValue, "v"); // let w = v;
    assert_has(f, Move, Role::MoveArgument, "w"); // eat(w)
    // `w` takes over `v`'s slot, which ends once.
    for local in ["v", "a", "b", "h"] {
        assert_has(f, StorageDead, Role::ScopeEnd, local);
    }
    // In a callee, a reference parameter's autoref is a receiver loan on the parameter.
    let g = func(&m, "@g");
    assert_has(g, TwoPhase, Role::Receiver, "w");
    assert_has(g, Shared, Role::Receiver, "w");
    // `as_mut_slice` is a unique loan, `as_slice` a shared one (§4.3).
    let m = marked(&format!(
        "{PRELUDE}
#[entry]
fn main() -> u32 {{
    var f: FixedVec<u32, 4> = FixedVec::new();
    let _ = f.push(1);
    let s = f.as_slice();
    let n = sum(s);
    let t = f.as_mut_slice();
    t[0] = 2;
    return n;
}}"
    ));
    let f = func(&m, "@main");
    assert_has(f, Shared, Role::Let, "f.as_slice()");
    assert_has(f, Unique, Role::Let, "f.as_mut_slice()");
}

#[test]
fn a_borrow_marker_carries_the_loan_in_place_of_its_pointer() {
    let m = marked(
        "#[entry] fn main() -> u32 { var a = [1u32, 2]; let r = &mut a; r[1] = 7; return a[1]; }",
    );
    let f = func(&m, "@main");
    let insts: Vec<&Inst> = f.func.blocks.iter().flat_map(|b| &b.insts).collect();
    let (k, loan) = insts
        .iter()
        .enumerate()
        .find_map(|(k, i)| match borrowck::marker(&i.op) {
            Some((Marker::Unique, ..)) => Some((k, i.dest.clone().unwrap())),
            _ => None,
        })
        .expect("a unique loan");
    assert!(loan.starts_with("%bk."));
    let Some(Def::Loan {
        marker: Marker::Unique,
        base,
    }) = Some(borrowck::def(&insts[k].op))
    else {
        panic!("not a loan")
    };
    // The store through `r` goes through the loan, not the slot.
    assert!(
        insts[k..].iter().any(|i| match &i.op {
            Op::ElemAddr(p, _) => *p == loan,
            _ => false,
        }),
        "{}",
        borrowck::dump(f)
    );
    // The slot itself is a root, and every later direct use of `a` uses it.
    assert!(
        insts
            .iter()
            .any(|i| i.dest.as_deref() == Some(base) && borrowck::def(&i.op) == Def::Root)
    );
}

#[test]
fn calls_carry_the_callee_and_each_arguments_kind() {
    let m = marked(&format!(
        "{PRELUDE}
#[entry]
fn main() {{
    var v: Vec<u32> = Vec::new();
    let b = [1u32, 2];
    output(g(&mut v) + sum(&b) + peek(&v));
    output(eat(v));
}}"
    ));
    let f = func(&m, "@main");
    let mut seen: HashMap<String, Vec<ArgKind>> = HashMap::new();
    for c in &f.calls {
        let i = &f.func.blocks[c.block].insts[c.inst];
        let (Op::Call(name, args) | Op::CallExtern(name, args)) = &i.op else {
            panic!("call entry {c:?} is at {i:?}");
        };
        assert_eq!(args.len(), c.args.len(), "{name}: {c:?}");
        seen.insert(c.callee.clone(), c.args.clone());
    }
    use ArgKind::*;
    assert_eq!(seen["g"], vec![Unique]);
    assert_eq!(seen["sum"], vec![Shared, Value]);
    assert_eq!(seen["peek"], vec![Shared]);
    assert_eq!(seen["eat"], vec![Owned]);
    assert_eq!(seen["output"], vec![Value]);
}

#[test]
fn an_await_is_a_suspend_with_its_resume_block() {
    let m = marked(
        "global var out: u32 = 0;
pub fn one(w: Waker) -> Option<u32> { return Some(1u32); }
#[tasks(1)] async fn t(k: u32) {
    var a = [k, 2u32];
    let x = await one();
    out = a[0] + x;
}
#[entry] fn main() -> u32 { t::start(0, 3u32); var d = false; while !d { d = t::poll(0, Waker { slot: 0, gen: 1 }); } return out; }",
    );
    let f = func(&m, "@t.poll");
    let s: Vec<_> = f
        .sites
        .iter()
        .filter(|s| s.marker == Marker::Suspend)
        .collect();
    assert_eq!(s.len(), 1, "{}", borrowck::dump(f));
    let resume = s[0].resume.as_deref().expect("the resume block");
    assert!(f.func.blocks.iter().any(|b| b.label == resume));
    // The suspend sits on the path that returns `Pending`.
    let b = f
        .func
        .blocks
        .iter()
        .find(|b| {
            b.insts
                .iter()
                .any(|i| matches!(borrowck::marker(&i.op), Some((Marker::Suspend, ..))))
        })
        .unwrap();
    assert!(
        matches!(b.term, Term::Ret(Some(_))),
        "{}",
        borrowck::dump(f)
    );
    assert_has(f, Marker::StorageDead, Role::ScopeEnd, "a");
}

/// Every scope an edge leaves has its `storage.dead` on that edge (§11.10, "Exit edges"): for
/// each slot with a `storage.dead`, no path from a use of the slot reaches a `ret` without
/// passing a `storage.dead` of it (a `ret` after a `suspend` keeps the task's locals). A
/// `break`, `continue`, `?` or `return` that skipped one leaves such a path.
fn scope_errors(f: &Func, locals: &[String]) -> Vec<String> {
    let dead_slot = |i: &Inst| match borrowck::marker(&i.op) {
        Some((Marker::StorageDead, _, Some(s))) => Some(s.to_string()),
        _ => None,
    };
    // The slots checked: every scoped local of the side table, every slot with a
    // `storage.dead`, and every `stack.alloc` slot a `borrow.*` marker borrows from.
    let defs: HashMap<&str, &Op> = f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter_map(|i: &Inst| i.dest.as_deref().map(|d| (d, &i.op)))
        .collect();
    let root = |v: &str| -> Option<String> {
        let mut v: String = v.to_string();
        for _ in 0..64 {
            match defs.get(v.as_str())? {
                Op::StackAlloc(_) => return Some(v),
                Op::FieldAddr(p, _) | Op::ElemAddr(p, _) => v = p.clone(),
                op => match borrowck::marker(op) {
                    Some((_, _, Some(p))) => v = p.to_string(),
                    _ => return None,
                },
            }
        }
        None
    };
    let mut slots: Vec<String> = f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter_map(|i| {
            dead_slot(i).or_else(|| match borrowck::marker(&i.op) {
                Some((m, _, Some(p))) if m.is_borrow() => root(p),
                _ => None,
            })
        })
        .chain(locals.iter().cloned())
        .collect();
    slots.sort();
    slots.dedup();
    let idx: HashMap<&str, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    let succ = |t: &Term| -> Vec<usize> {
        let ls: Vec<&String> = match t {
            Term::Br(l, _) => vec![l],
            Term::CondBr(_, (a, _), (b, _)) => vec![a, b],
            Term::Switch(_, (d, _), cs) => {
                let mut v = vec![d];
                v.extend(cs.iter().map(|(_, (l, _))| l));
                v
            }
            Term::Ret(_) | Term::Trap(_) => vec![],
        };
        ls.into_iter()
            .filter_map(|l| idx.get(l.as_str()).copied())
            .collect()
    };
    let mut errs = Vec::new();
    for s in &slots {
        // None: not reached yet; Some(open).
        let mut at: Vec<Option<bool>> = vec![None; f.blocks.len()];
        at[0] = Some(false);
        let mut work = vec![0usize];
        while let Some(b) = work.pop() {
            let mut open = at[b].unwrap();
            for i in &f.blocks[b].insts {
                if dead_slot(i).as_deref() == Some(s.as_str()) {
                    open = false;
                } else if borrowck::marker(&i.op).is_none() && op_uses(&i.op, s) {
                    open = true;
                }
            }
            let t = &f.blocks[b].term;
            // A task returning `Pending` keeps its locals: that `ret` follows a `suspend`.
            let suspends = f.blocks[b]
                .insts
                .iter()
                .any(|i| matches!(borrowck::marker(&i.op), Some((Marker::Suspend, ..))));
            if matches!(t, Term::Ret(_)) && open && !suspends {
                errs.push(format!(
                    "{}: `{s}` is still in scope at the `ret` of ^{}",
                    f.name, f.blocks[b].label
                ));
            }
            for n in succ(t) {
                // May-analysis: in scope if it is on some path.
                let next = Some(at[n].unwrap_or(false) || open);
                if at[n] != next {
                    at[n] = next;
                    work.push(n);
                }
            }
        }
    }
    errs.sort();
    errs.dedup();
    errs
}

/// The side-table entries of the markers left in `f` (a marker lowering emitted on code it
/// then discarded keeps its entry, unused).
fn markers_sites(f: &MarkedFunc) -> impl Iterator<Item = &borrowck::Site> {
    f.func
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter_map(|i| borrowck::marker(&i.op).map(|(_, k, _)| &f.sites[k]))
}

/// [`scope_errors`] and [`dead_errors`] of a marked function.
fn all_scope_errors(f: &MarkedFunc) -> Vec<String> {
    let mut e = scope_errors(&f.func, &f.locals);
    e.extend(dead_errors(f));
    e
}

/// Every `storage.dead` names a root this function owns (a `stack.alloc` slot, a by-value
/// parameter the side table lists as a local, or in a task's poll function a field of the
/// task state), and nothing uses that slot, or a pointer derived from it, after the
/// `storage.dead` on any path until the slot is written again (a store or copy into it, or a
/// call that fills it as its result slot).
///
/// The paths are those of the control-flow graph, with one exception: the fill loop of an
/// array literal `[v; N]` (`fill` in lowering) runs its body `N` times, so when `N > 0` the
/// edge that enters it cannot take the loop's exit before the body stored into the array.
/// The entry edge of such a loop counts as the body's store ([`counted_fill`]); without it,
/// `var a = [0u32; 4];` in a loop body reads as used after the previous turn's
/// `storage.dead` on the never-taken zero-trip path.
fn dead_errors(f: &MarkedFunc) -> Vec<String> {
    let func = &f.func;
    let defs: HashMap<String, Op> = func
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter_map(|i| i.dest.clone().map(|d| (d, i.op.clone())))
        .collect();
    let root_of = |v: &str| -> String {
        let mut v = v.to_string();
        for _ in 0..64 {
            match defs.get(&v) {
                Some(Op::FieldAddr(p, _) | Op::ElemAddr(p, _)) if p != "%task.st" => v = p.clone(),
                Some(op) => match borrowck::marker(op) {
                    Some((m, _, Some(p))) if m.is_borrow() => v = p.to_string(),
                    _ => return v,
                },
                None => return v,
            }
        }
        v
    };
    let mut errs = Vec::new();
    let poll = func.name.ends_with(".poll");
    for b in &func.blocks {
        for i in &b.insts {
            if let Some((Marker::StorageDead, _, Some(s))) = borrowck::marker(&i.op) {
                let ok = match defs.get(s) {
                    Some(Op::StackAlloc(_)) => true,
                    Some(Op::FieldAddr(t, _)) => poll && t == "%task.st",
                    _ => s.starts_with("%arg.") && f.locals.iter().any(|l| l == s),
                };
                if !ok {
                    errs.push(format!(
                        "{}: storage.dead of `{s}`, which is no root this function owns",
                        func.name
                    ));
                }
            }
        }
    }
    let idx: HashMap<&str, usize> = func
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    let succ = |t: &Term| -> Vec<usize> {
        let ls: Vec<&String> = match t {
            Term::Br(l, _) => vec![l],
            Term::CondBr(_, (a, _), (b, _)) => vec![a, b],
            Term::Switch(_, (d, _), cs) => {
                let mut v = vec![d];
                v.extend(cs.iter().map(|(_, (l, _))| l));
                v
            }
            Term::Ret(_) | Term::Trap(_) => vec![],
        };
        ls.into_iter()
            .filter_map(|l| idx.get(l.as_str()).copied())
            .collect()
    };
    // May-dead sets per block entry.
    let mut at: Vec<Option<Vec<String>>> = vec![None; func.blocks.len()];
    at[0] = Some(Vec::new());
    let mut work = vec![0usize];
    let mut seen = std::collections::HashSet::new();
    while let Some(bi) = work.pop() {
        let mut dead = at[bi].clone().unwrap();
        let blk = &func.blocks[bi];
        for (k, i) in blk.insts.iter().enumerate() {
            if let Some((m, _, p)) = borrowck::marker(&i.op) {
                match (m, p) {
                    (Marker::StorageDead, Some(s)) => {
                        if !dead.iter().any(|d| d == s) {
                            dead.push(s.to_string());
                        }
                    }
                    (_, Some(p)) => {
                        let r = root_of(p);
                        if dead.contains(&r) && seen.insert((bi, k)) {
                            errs.push(format!(
                                "{}: `{}` on `{r}` after its storage.dead in ^{}",
                                func.name,
                                m.name(),
                                blk.label
                            ));
                        }
                    }
                    _ => {}
                }
                continue;
            }
            let out = f.call(bi, k).map(|c| c.args.clone());
            let ops: Vec<(String, bool)> = match &i.op {
                // Computing an address uses nothing.
                Op::FieldAddr(..) | Op::ElemAddr(..) => vec![],
                Op::Store(p, v) | Op::VolatileStore(p, v) | Op::AtomicStore(p, v) => {
                    vec![(p.clone(), true), (v.clone(), false)]
                }
                Op::CopyBytes(d, src, _) => vec![(d.clone(), true), (src.clone(), false)],
                Op::HeapTryAllocN(_, _, d) => vec![(d.clone(), true)],
                Op::Call(_, a) | Op::CallExtern(_, a) => a
                    .iter()
                    .enumerate()
                    .map(|(j, x)| {
                        let fills = out
                            .as_ref()
                            .is_some_and(|o| o.get(j) == Some(&ArgKind::Out));
                        (x.clone(), fills)
                    })
                    .collect(),
                Op::Load(p) | Op::VolatileLoad(p) | Op::AtomicLoad(p) | Op::HeapFree(p) => {
                    vec![(p.clone(), false)]
                }
                Op::AtomicAdd { ptr, .. } => vec![(ptr.clone(), false)],
                _ => vec![],
            };
            for (o, writes) in ops {
                let r = root_of(&o);
                if let Some(pos) = dead.iter().position(|d| *d == r) {
                    if writes {
                        dead.remove(pos);
                    } else if seen.insert((bi, k)) {
                        errs.push(format!(
                            "{}: `{r}` used after its storage.dead in ^{} ({:?})",
                            func.name, blk.label, i.op
                        ));
                    }
                }
            }
        }
        let t = &blk.term;
        let tu: Vec<&String> = match t {
            Term::Br(_, a) => a.iter().collect(),
            Term::CondBr(c, (_, a), (_, d)) => std::iter::once(c).chain(a).chain(d).collect(),
            Term::Switch(c, (_, a), cs) => std::iter::once(c)
                .chain(a)
                .chain(cs.iter().flat_map(|(_, (_, a))| a))
                .collect(),
            Term::Ret(r) => r.iter().collect(),
            Term::Trap(_) => vec![],
        };
        for v in tu {
            let r = root_of(v);
            if dead.contains(&r) && seen.insert((bi, usize::MAX)) {
                errs.push(format!(
                    "{}: `{r}` used by the terminator of ^{} after its storage.dead",
                    func.name, blk.label
                ));
            }
        }
        let filled = match t {
            Term::Br(h, a) if a.is_empty() => idx
                .get(h.as_str())
                .and_then(|&h| counted_fill(func, &idx, bi, h))
                .map(|p| root_of(&p)),
            _ => None,
        };
        for n in succ(t) {
            let mut next = at[n].clone().unwrap_or_default();
            let before = at[n].clone();
            for d in &dead {
                if filled.as_ref() == Some(d) {
                    continue;
                }
                if !next.contains(d) {
                    next.push(d.clone());
                }
            }
            if before.as_ref() != Some(&next) {
                at[n] = Some(next);
                work.push(n);
            }
        }
    }
    errs
}

/// When block `from` enters, at block `head`, the counted loop lowering emits to fill an
/// array literal `[v; N]` with `N > 0`, the pointer the loop's body stores through (indexed
/// by the counter). The shape is exactly `fill`'s:
///
/// ```text
///   from:  ... store %i, 0;  br ^head
///   head:  %iv = load %i;  %n = const N;  %more = lt %iv, %n;  cond_br %more, ^body, ^exit
///   body:  %p = elem.addr %arr, %iv;  store %p, %v;  %one = const 1;
///          %next = add.wrap %iv, %one;  store %i, %next;  br ^head
/// ```
///
/// The counter starts at 0 below `N`, so the first test takes `^body`: every path from `from`
/// through `head` stores through `%arr` before it can reach `^exit`, and `head` uses nothing
/// else.
fn counted_fill(
    func: &Func,
    idx: &HashMap<&str, usize>,
    from: usize,
    head: usize,
) -> Option<String> {
    let int = |v: &str, insts: &[Inst]| {
        insts.iter().find_map(|i| match &i.op {
            Op::Const(_, onuri_interp::ir::Lit::Int(k)) if i.dest.as_deref() == Some(v) => Some(*k),
            _ => None,
        })
    };
    let pre = &func.blocks[from].insts;
    let Some(Op::Store(ctr, zero)) = pre.last().map(|i| &i.op) else {
        return None;
    };
    if int(zero, pre) != Some(0) {
        return None;
    }
    let h = &func.blocks[head];
    let [load, len, more] = &h.insts[..] else {
        return None;
    };
    let (Some(iv), Some(n), Some(c)) = (&load.dest, &len.dest, &more.dest) else {
        return None;
    };
    if load.op != Op::Load(ctr.clone())
        || int(n, &h.insts).is_none_or(|k| k <= 0)
        || more.op != Op::Cmp(onuri_interp::ir::CmpOp::Lt, iv.clone(), n.clone())
    {
        return None;
    }
    let Term::CondBr(cv, (body, ba), (_, ea)) = &h.term else {
        return None;
    };
    if cv != c || !ba.is_empty() || !ea.is_empty() {
        return None;
    }
    let b = &func.blocks[*idx.get(body.as_str())?];
    let [addr, store, one, add, bump] = &b.insts[..] else {
        return None;
    };
    let Op::ElemAddr(arr, i) = &addr.op else {
        return None;
    };
    let (Some(p), Some(o), Some(nx)) = (&addr.dest, &one.dest, &add.dest) else {
        return None;
    };
    let back =
        matches!(&b.term, Term::Br(l, a) if a.is_empty() && idx.get(l.as_str()) == Some(&head));
    let stores = matches!(&store.op, Op::Store(q, _) if q == p);
    let adds =
        matches!(&add.op, Op::Bin(onuri_interp::ir::BinOp::Add, _, x, y) if x == iv && y == o);
    (i == iv
        && stores
        && int(o, &b.insts) == Some(1)
        && adds
        && bump.op == Op::Store(ctr.clone(), nx.clone())
        && back)
        .then(|| arr.clone())
}

fn op_uses(op: &Op, v: &str) -> bool {
    match op {
        Op::Call(_, a) | Op::CallExtern(_, a) => a.iter().any(|x| x == v),
        Op::Load(p)
        | Op::VolatileLoad(p)
        | Op::AtomicLoad(p)
        | Op::FieldAddr(p, _)
        | Op::HeapFree(p) => p == v,
        Op::Store(p, x) | Op::VolatileStore(p, x) | Op::AtomicStore(p, x) | Op::ElemAddr(p, x) => {
            p == v || x == v
        }
        Op::CopyBytes(d, s, _) => d == v || s == v,
        _ => false,
    }
}

#[test]
fn every_exit_edge_ends_the_scopes_it_leaves() {
    let progs = [
        // `return` from a nested scope, and from inside a branch value.
        "fn f(c: bool) -> u32 { var v: Vec<u32> = Vec::new(); v.push(1); { var a = [1u32, 2]; if c { return a[0]; } } let y = if c { return 9; } else { 2u32 }; return y + v.len(); }
#[entry] fn main() -> u32 { return f(false); }",
        // `break` and `continue` out of a loop body with locals.
        "#[entry] fn main() -> u32 { var t = 0u32; var i = 0u32; while i < 10 { i += 1; var a = [i, 1u32]; var w: Vec<u32> = Vec::new(); w.push(i); if i == 3 { continue; } if i == 7 { break; } t += a[0] + w.len(); } return t; }",
        // `for` over a view, with a local in its body.
        "#[entry] fn main() -> u32 { var t = 0u32; let a = [1u32, 2, 3]; for x in &a { var b = [x, x]; if x == 2 { continue; } t += b[0]; } return t; }",
        // `?` leaves the function.
        "enum E { Bad }
fn half(x: u32) -> Result<u32, E> { if x % 2 == 1 { return Err(E::Bad); } return Ok(x / 2); }
fn f(x: u32) -> Result<u32, E> { var a = [x, 1u32]; var v: Vec<u32> = Vec::new(); v.push(x); let h = half(a[0])?; return Ok(h + v.len()); }
#[entry] fn main() -> u32 { match f(4) { Ok(v) => { return v; } Err(_) => { return 0; } } }",
    ];
    for src in progs {
        let m = marked(src);
        let mut deads = 0;
        for f in &m.funcs {
            deads += markers(f)
                .iter()
                .filter(|(m, ..)| *m == Marker::StorageDead)
                .count();
            let errs = all_scope_errors(f);
            assert!(errs.is_empty(), "{errs:#?}\n{}", borrowck::dump(f));
        }
        assert!(deads > 0, "no storage.dead in {src}");
    }
    // The check finds an exit edge without its `storage.dead`: drop the one on the `break`
    // edge of `a` (the first of its several) and the path from its use to `ret` stays open.
    let m = marked(progs[1]);
    let mut f = func(&m, "@main").func.clone();
    let slot = |i: &Inst| match borrowck::marker(&i.op) {
        Some((Marker::StorageDead, _, Some(s))) => Some(s.to_string()),
        _ => None,
    };
    let mf = func(&m, "@main");
    let first = f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .find_map(|i| match borrowck::marker(&i.op) {
            Some((Marker::StorageDead, site, Some(p))) if mf.sites[site].text == "a" => {
                Some(p.to_string())
            }
            _ => None,
        })
        .expect("a storage.dead of `a`");
    let b = f
        .blocks
        .iter()
        .position(|b| {
            b.insts
                .iter()
                .any(|i| slot(i).as_deref() == Some(first.as_str()))
        })
        .unwrap();
    f.blocks[b]
        .insts
        .retain(|i| slot(i).as_deref() != Some(first.as_str()));
    assert!(
        !scope_errors(&f, &[]).is_empty(),
        "{}",
        onuri_interp::ir::print::func(&f)
    );
}

#[test]
fn erasing_restores_the_ir_and_a_left_over_marker_fails_verify() {
    let src = format!(
        "{PRELUDE}
#[entry] fn main() -> u32 {{ var v: Vec<u32> = Vec::new(); v.push(2); let a = [1u32, 2]; return g(&mut v) + sum(&a); }}"
    );
    let m = marked(&src);
    let plain = borrowck::without_markers(|| compile_with(&src, Candidate::A)).unwrap();
    assert_eq!(m.module, plain);
    for f in &m.funcs {
        let mut e = f.func.clone();
        borrowck::erase(&mut e);
        assert_eq!(Some(&e), plain.func(&f.func.name), "{}", borrowck::dump(f));
    }
    // A marker that escaped erasing is a call to a reserved `@#` name: `check::verify` rejects it, so a
    // missing erase fails closed (§4.2).
    let mut bad = m.module.clone();
    let main = bad.fns.iter_mut().find(|f| f.name == "@main").unwrap();
    main.blocks[0]
        .insts
        .insert(0, borrowck::marker_inst(Marker::Suspend, 0, None, 1));
    assert!(check(&bad).is_err());
}

#[test]
fn the_action_table_gives_section_5_4() {
    use Effect::*;
    let s = |x: &str| x.to_string();
    let e = |op: Op| -> Vec<String> {
        borrowck::effects(&op, None)
            .iter()
            .map(|e| format!("{e:?}"))
            .collect()
    };
    assert_eq!(
        borrowck::effects(&Op::Load(s("%p")), None),
        vec![Read { ptr: "%p" }]
    );
    assert_eq!(
        borrowck::effects(&Op::Store(s("%p"), s("%v")), None),
        vec![
            Write { ptr: "%p" },
            Store {
                value: "%v",
                into: "%p"
            }
        ]
    );
    assert_eq!(
        borrowck::effects(&Op::AtomicLoad(s("%p")), None),
        vec![Atomic { ptr: "%p" }]
    );
    assert_eq!(
        borrowck::effects(&Op::HeapFree(s("%p")), None),
        vec![WriteAll { ptr: "%p" }]
    );
    assert_eq!(e(Op::CriticalExit), vec!["CriticalExit"]);
    assert!(e(Op::GpuBarrier).is_empty() && e(Op::CriticalEnter).is_empty());
    // A call with no side-table entry: every argument is a deep write (default deny).
    assert_eq!(
        borrowck::effects(&Op::Call(s("@f"), vec![s("%a"), s("%b")]), None),
        vec![
            DeepWrite { arg: "%a" },
            DeepWrite { arg: "%b" },
            Summary { callee: "@f" }
        ]
    );
    // With one: shared and copied arguments are deep reads, scalars are uses.
    let c = borrowck::CallSite {
        block: 0,
        inst: 0,
        callee: "f".into(),
        args: vec![
            ArgKind::Shared,
            ArgKind::Copy,
            ArgKind::Value,
            ArgKind::Unique,
            ArgKind::Out,
        ],
    };
    let op = Op::Call(s("@f"), vec![s("%a"), s("%b"), s("%n"), s("%m"), s("%o")]);
    assert_eq!(
        borrowck::effects(&op, Some(&c)),
        vec![
            DeepRead { arg: "%a" },
            DeepRead { arg: "%b" },
            Use { value: "%n" },
            DeepWrite { arg: "%m" },
            OutSlot { dest: "%o" },
            Summary { callee: "@f" }
        ]
    );
    // What results are (§5.1, §5.2).
    assert_eq!(borrowck::def(&Op::StackAlloc(Ty::Bool)), Def::Root);
    assert_eq!(
        borrowck::def(&Op::FieldAddr(s("%p"), 1)),
        Def::Derived { base: "%p" }
    );
    assert_eq!(borrowck::def(&Op::Load(s("%p"))), Def::Loaded { ptr: "%p" });
    assert_eq!(borrowck::def(&Op::IntToPtr(s("%i"), Ty::Bool)), Def::Raw);
    // Markers (§4.3).
    let shared = borrowck::marker_inst(Marker::Shared, 3, Some(s("%s1")), 1);
    assert_eq!(shared.dest.as_deref(), Some("%bk.3"));
    assert_eq!(
        borrowck::def(&shared.op),
        Def::Loan {
            marker: Marker::Shared,
            base: "%s1"
        }
    );
    assert_eq!(
        borrowck::effects(&shared.op, None),
        vec![Borrow {
            kind: Marker::Shared,
            ptr: "%s1"
        }]
    );
    let mv = borrowck::marker_inst(Marker::Move, 4, Some(s("%s1")), 1);
    assert_eq!(borrowck::effects(&mv.op, None), vec![Move { place: "%s1" }]);
    let dead = borrowck::marker_inst(Marker::StorageDead, 5, Some(s("%s1")), 1);
    assert_eq!(
        borrowck::effects(&dead.op, None),
        vec![StorageDead { slot: "%s1" }]
    );
    let sus = borrowck::marker_inst(Marker::Suspend, 6, None, 1);
    assert_eq!(borrowck::effects(&sus.op, None), vec![Suspend]);
    assert_eq!(
        borrowck::term_effects(&Term::Ret(Some(s("%r")))),
        vec![Return { value: Some("%r") }]
    );
    assert_eq!(
        borrowck::term_effects(&Term::CondBr(
            s("%c"),
            (s("a"), vec![s("%x")]),
            (s("b"), vec![])
        )),
        vec![Use { value: "%c" }, Use { value: "%x" }]
    );
}

#[test]
fn dump_prints_markers_and_the_side_table() {
    let m = marked(&format!(
        "{PRELUDE}
#[entry] fn main() -> u32 {{ var v: Vec<u32> = Vec::new(); v.push(2); return g(&mut v); }}"
    ));
    let d = borrowck::dump(func(&m, "@main"));
    let line = PRELUDE.lines().count() + 2;
    assert!(d.contains("= borrow.two_phase %s"), "{d}");
    assert!(d.contains(&format!("; receiver line {line}: v")), "{d}");
    assert!(
        d.contains(&format!("; argument line {line}: &mut v")),
        "{d}"
    );
    assert!(d.contains("; g(unique)"), "{d}");
    assert!(d.contains("storage.dead %s"), "{d}");
}

// ---------------------------------------------------------------------------------------------
// R4 and the byte-identical condition over the repository's programs.

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn onu_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut es: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    es.sort();
    for p in es {
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if p.is_dir() {
            if name.starts_with('.') || name.starts_with("target") || name == "node_modules" {
                continue;
            }
            onu_files(&p, out);
        } else if name.ends_with(".onu") {
            out.push(p);
        }
    }
}

/// Compile with markers (keeping the marked IR) and without, and compare.
fn same(
    what: &str,
    compile: &dyn Fn() -> Result<onuri_interp::ir::Module, onuri_interp::Diag>,
    stats: &mut Stats,
) -> Option<String> {
    let t0 = Instant::now();
    let (with, funcs) = borrowck::with_marked(compile);
    let t1 = Instant::now();
    let without = borrowck::without_markers(compile);
    stats.with += t1 - t0;
    stats.without += t1.elapsed();
    stats.programs += 1;
    if with.is_ok() {
        stats.accepted += 1;
    }
    for f in &funcs {
        for (k, n) in f.counts().iter().enumerate() {
            stats.markers[k] += n;
        }
        stats.calls += f.calls.len();
        stats
            .scopes
            .extend(markers_sites(f).filter(|s| s.line == 0).map(|s| {
                format!(
                    "{what}: {}: a side-table entry with no line: {s:?}",
                    f.func.name
                )
            }));
        if with.is_ok() {
            stats.scopes.extend(
                all_scope_errors(f)
                    .into_iter()
                    .map(|e| format!("{what}: {e}")),
            );
        }
    }
    borrowck::difference(&with, &without).map(|d| format!("{what}: {d}"))
}

#[derive(Default)]
struct Stats {
    programs: usize,
    accepted: usize,
    markers: [usize; 6],
    calls: usize,
    /// Exit edges that leave a scope without its `storage.dead` (§11.10).
    scopes: Vec<String>,
    with: Duration,
    without: Duration,
}

#[test]
fn markers_change_no_program_of_the_repository() {
    let mut files = Vec::new();
    onu_files(&repo(), &mut files);
    assert!(files.len() > 500, "found only {} .onu files", files.len());
    let mut bad = Vec::new();
    let mut stats = Stats::default();
    let mut packages: Vec<PathBuf> = Vec::new();
    for p in &files {
        let src = std::fs::read_to_string(p).unwrap();
        let rel = p.strip_prefix(repo()).unwrap().display().to_string();
        bad.extend(same(&rel, &|| compile_with(&src, Candidate::A), &mut stats));
        bad.extend(same(
            &format!("{rel} (C library)"),
            &|| compile_library(&src, Candidate::A),
            &mut stats,
        ));
        if p.file_name().is_some_and(|n| n == "main.onu") {
            packages.push(p.parent().unwrap().to_path_buf());
        }
    }
    for d in &packages {
        let rel = d.strip_prefix(repo()).unwrap().display().to_string();
        bad.extend(same(
            &format!("{rel}/ (package)"),
            &|| compile_dir(d, Candidate::A).map(|p| p.module),
            &mut stats,
        ));
    }
    let names: Vec<String> = Marker::ALL
        .iter()
        .zip(stats.markers)
        .map(|(m, n)| format!("{} {n}", m.name()))
        .collect();
    println!(
        "RFC-0013 stage 1: {} compiles ({} accepted) of {} files and {} packages; markers: {}; {} call entries; lowering with markers {:?}, without {:?}",
        stats.programs,
        stats.accepted,
        files.len(),
        packages.len(),
        names.join(", "),
        stats.calls,
        stats.with,
        stats.without,
    );
    assert!(
        bad.is_empty(),
        "{} differences:\n{}",
        bad.len(),
        bad.join("\n")
    );
    assert!(
        stats.scopes.is_empty(),
        "{} scope errors:\n{}",
        stats.scopes.len(),
        stats.scopes.join("\n")
    );
    assert!(stats.markers.iter().take(5).all(|n| *n > 0), "{names:?}");
}

// ---------------------------------------------------------------------------------------------
// §11.10 probes and the disagreement file.

fn verdict(src: &str) -> Result<onuri_interp::ir::Module, onuri_interp::Diag> {
    let m = compile_with(src, Candidate::A)?;
    check(&m).map_err(|e| e[0].clone())?;
    Ok(m)
}

#[test]
fn review_probes_keep_mains_verdicts() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/borrowck/probes");
    let manifest = std::fs::read_to_string(dir.join("expect.txt")).unwrap();
    let mut n = 0;
    for line in manifest.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split_whitespace().collect();
        let [file, main, ir, out, ..] = cols.as_slice() else {
            panic!("bad line `{line}`");
        };
        assert!(
            matches!(*ir, "accept" | "reject"),
            "{file}: IR verdict `{ir}`"
        );
        let src = std::fs::read_to_string(dir.join(file)).unwrap();
        let got = verdict(&src);
        match *main {
            "reject" => assert!(got.is_err(), "{file} is accepted on main"),
            "accept" => {
                let m = got.unwrap_or_else(|d| panic!("{file}: {}", d.to_json()));
                let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
                let v = match vm.run_entry() {
                    Ok(Outcome::Returned(Val::Int { v, .. })) => v,
                    o => panic!("{file}: {o:?}"),
                };
                assert_eq!(v.to_string(), *out, "{file}");
                // The marked IR exists and erases to the IR without markers.
                let mk = marked(&src);
                assert!(!mk.funcs.is_empty());
                let plain = borrowck::without_markers(|| compile_with(&src, Candidate::A));
                assert_eq!(Ok(mk.module), plain, "{file}");
            }
            v => panic!("{file}: main verdict `{v}`"),
        }
        n += 1;
    }
    assert!(n >= 15, "{n} probes");
}

#[test]
fn d2_is_rejected_by_mains_mut_view_field_rule() {
    // Pass 8, M8-2: `main`'s rule that a `&mut` view field is never assigned or copied rejects
    // d2 in every phase (RFC-0013 §8.3.2, §11.10).
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/borrowck/probes");
    for f in ["d1.onu", "d2.onu", "mutsw.onu"] {
        let src = std::fs::read_to_string(dir.join(f)).unwrap();
        let d = verdict(&src).unwrap_err();
        assert!(
            d.msg.contains("cannot assign over this &mut[]"),
            "{f}: {}",
            d.to_json()
        );
    }
}

#[test]
fn the_disagreement_file_is_well_formed() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/borrowck/disagree.txt");
    let text = std::fs::read_to_string(path).unwrap();
    for line in text.lines() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        let [prog, dir, reason] = cols.as_slice() else {
            panic!("an entry has three tab-separated columns: `{line}`");
        };
        assert!(
            matches!(*dir, "old-accepts-new-rejects" | "old-rejects-new-accepts"),
            "`{line}`"
        );
        assert!(!reason.trim().is_empty(), "`{line}` has no reason");
        assert!(
            prog.starts_with("test:") || repo().join(prog).exists(),
            "`{prog}` does not exist"
        );
    }
}

#[test]
fn the_lexer_gives_columns() {
    // RFC-0013 §9, stage 1: columns in the lexer, for diagnostics with a source position.
    let toks = onuri_interp::front::lex::lex("let x = 1;\n  y.f(\"\u{e9}\", z)").unwrap();
    let at: Vec<(usize, usize)> = toks.iter().map(|t| (t.line, t.col)).collect();
    assert_eq!(
        at,
        vec![
            (1, 1),
            (1, 5),
            (1, 7),
            (1, 9),
            (1, 10),
            (2, 3),
            (2, 4),
            (2, 5),
            (2, 6),
            (2, 7),
            (2, 11),
            (2, 13),
            (2, 14),
            (2, 15)
        ]
    );
}

/// Programs whose scopes end slots the first version of stage 1 missed: a shadowed binding,
/// `let _ = …` of a resource, a binding in a loop body, a copied `match` payload, a byte
/// literal, a by-value scrutinee and a `?` operand (review of #135, items 1-4).
const SCOPE_PROGS: &[&str] = &[
    "extern fn output(v: u32);
#[entry] fn main() { var a = [1u32, 2]; output(a[0]); var a = [3u32, 4]; output(a[1]); var f: FixedVec<u32, 4> = FixedVec::new(); let _ = f.push(1); var i = 0u32; while i < 3 { var b = [i, i]; let _ = f.push(b[0]); i += 1; } output(f.len()); }",
    "extern fn output(v: u32);
struct P { x: u32, y: u32 }
enum E { A(P), B }
fn mk(k: u32) -> E { if k > 0 { return E::A(P { x: k, y: 1 }); } return E::B; }
#[entry] fn main() { let e = mk(2); match e { E::A(p) => { output(p.x + p.y); } E::B => {} } match mk(3) { E::A(q) => { output(q.x); } E::B => {} } }",
    "extern fn output(v: u32);
fn n(s: &[u8]) -> u32 { return s.len(); }
#[entry] fn main() { output(n(&b\"abc\")); let k = n(&b\"de\") + 1; output(k); }",
    "enum Bad { No }
fn half(x: u32) -> Result<u32, Bad> { if x % 2 == 1 { return Err(Bad::No); } return Ok(x / 2); }
fn f(x: u32) -> Result<u32, Bad> { let h = half(x)?; let g = half(h)? + 1; return Ok(g); }
#[entry] fn main() -> u32 { match f(8) { Ok(v) => { return v; } Err(_) => { return 0; } } }",
];

#[test]
fn every_scoped_slot_ends_on_every_path() {
    for src in SCOPE_PROGS {
        let m = marked(src);
        for f in &m.funcs {
            let errs = all_scope_errors(f);
            assert!(errs.is_empty(), "{errs:#?}\n{}", borrowck::dump(f));
            // Negative: drop every `storage.dead` of one local at a time, and the check reports
            // that local (it is used, so some path reaches `ret` with it in scope).
            for slot in &f.locals {
                let mut g = f.func.clone();
                let mut removed = false;
                for b in &mut g.blocks {
                    b.insts.retain(|i| {
                        let hit = matches!(borrowck::marker(&i.op),
                            Some((Marker::StorageDead, _, Some(p))) if p == slot);
                        removed |= hit;
                        !hit
                    });
                }
                let used = f
                    .func
                    .blocks
                    .iter()
                    .flat_map(|b| &b.insts)
                    .any(|i| borrowck::marker(&i.op).is_none() && op_uses(&i.op, slot));
                if !removed || !used {
                    continue;
                }
                let errs = scope_errors(&g, &f.locals);
                assert!(
                    errs.iter().any(|e| e.contains(&format!("`{slot}`"))),
                    "removing the storage.dead of {slot} went unnoticed in\n{}",
                    borrowck::dump(f)
                );
            }
        }
    }
    // Each kind is there: the shadowed `a`, the payload `p`, the byte literal, the scrutinee
    // `mk(3)` and the `?` operand all have their slots ended.
    let m = marked(SCOPE_PROGS[0]);
    let deads: Vec<String> = markers(func(&m, "@main"))
        .into_iter()
        .filter(|(m, ..)| *m == Marker::StorageDead)
        .map(|(_, _, t, _)| t)
        .collect();
    assert_eq!(deads.iter().filter(|t| *t == "a").count(), 2, "{deads:?}");
    assert!(deads.iter().any(|t| t == "_"), "{deads:?}");
    assert!(deads.iter().any(|t| t == "b"), "{deads:?}");
    for (k, f) in [(1, "@main"), (2, "@main"), (3, "@f")] {
        let m = marked(SCOPE_PROGS[k]);
        let f = func(&m, f);
        let n = markers(f)
            .iter()
            .filter(|(m, ..)| *m == Marker::StorageDead)
            .count();
        assert!(n >= 2, "{}", borrowck::dump(f));
    }
}

#[test]
fn generated_calls_carry_their_argument_kinds() {
    let m = marked(
        "#[entry] fn main() -> u32 { var v: Vec<u32> = Vec::new(); v.push(4); let a = v.get(0); var m: Map<u32, u32> = Map::new_unseeded(); let _ = m.insert(1, 2); let b = m.get(&1); match a { Some(x) => { return x; } None => { return 0; } } }",
    );
    let f = func(&m, "@main");
    let kinds: HashMap<String, Vec<ArgKind>> = f
        .calls
        .iter()
        .map(|c| (c.callee.clone(), c.args.clone()))
        .collect();
    use ArgKind::*;
    assert_eq!(kinds["v.push"], vec![Unique, Owned]);
    assert_eq!(kinds["v.get"], vec![Shared, Value, Out]);
    assert_eq!(kinds["m.insert"], vec![Unique, Owned, Owned, Out]);
    assert_eq!(kinds["m.get"], vec![Shared, Copy, Out]);
    // A read-only call is no deep write of its receiver.
    let c = f.calls.iter().find(|c| c.callee == "v.get").unwrap();
    let i = &f.func.blocks[c.block].insts[c.inst];
    assert!(
        !borrowck::effects(&i.op, Some(c))
            .iter()
            .any(|e| matches!(e, Effect::DeepWrite { .. })),
        "{i:?}"
    );
}

#[test]
fn match_on_a_reference_borrows_its_place() {
    let m = marked(
        "enum E { A(u32), B }
#[entry] fn main() -> u32 { var e = E::A(3); match &e { E::A(x) => { return *x; } E::B => {} } if let E::A(y) = &mut e { *y = 4; } return 0; }",
    );
    let f = func(&m, "@main");
    assert_has(f, Marker::Shared, Role::Temporary, "&e");
    assert_has(f, Marker::Unique, Role::Temporary, "&mut e");
}

#[test]
fn the_markers_check_runs_in_process() {
    // Decision 3 of the #135 review: CI exercises the in-lowering check on a representative
    // subset (the `interp/tests/data` corpora and the x86-64 oracle programs) without the
    // environment variable.
    let mut files = Vec::new();
    onu_files(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data"),
        &mut files,
    );
    onu_files(&repo().join("cg-x64/tests/oracle"), &mut files);
    assert!(files.len() > 400, "{}", files.len());
    borrowck::with_markers_check(|| {
        for p in &files {
            let src = std::fs::read_to_string(p).unwrap();
            // Panics (with the first difference) if markers change anything.
            let _ = compile_with(&src, Candidate::A);
            let _ = compile_library(&src, Candidate::A);
        }
    });
}

/// Review of #135 (B1): a reference parameter is the caller's object, so no `storage.dead`
/// ever names it; only a moved resource parameter is the callee's to end.
#[test]
fn reference_parameters_are_never_ended() {
    let src = "extern fn output(v: u32);
struct P { x: u32, y: u32 }
resource struct R { v: Vec<u32> }
fn inc(x: &mut u32) { *x = *x + 1; }
fn g(w: &mut Vec<u32>) -> u32 { w.push(3); return w.len(); }
fn s(a: &[u32]) -> &[u32] { return a; }
fn px(p: &P) -> &u32 { return &p.x; }
fn pm(p: &mut P) -> &mut P { return p; }
fn byv(p: P) -> u32 { return p.x; }
fn rd(r: &R) -> u32 { return r.v.len(); }
fn take(r: R) -> u32 { return r.v.len(); }
#[entry] fn main() { var a = 1u32; inc(&mut a); var v: Vec<u32> = Vec::new(); output(g(&mut v)); let b = [1u32, 2]; output(s(&b)[0]); var p = P { x: 1, y: 2 }; let r = px(&p); output(*r); let q = pm(&mut p); q.y = 3; output(byv(p) + a); let w = R { v: Vec::new() }; output(rd(&w)); output(take(w)); }";
    let m = marked(src);
    for f in &m.funcs {
        let errs = all_scope_errors(f);
        assert!(errs.is_empty(), "{errs:#?}\n{}", borrowck::dump(f));
        let ended: Vec<String> = markers(f)
            .into_iter()
            .filter(|(m, _, _, p)| {
                *m == Marker::StorageDead && p.as_deref().is_some_and(|p| p.starts_with("%arg."))
            })
            .map(|(_, _, _, p)| p.unwrap())
            .collect();
        let want: &[&str] = if f.func.name == "@take" {
            &["%arg.r"]
        } else {
            &[]
        };
        assert_eq!(ended, want, "{}", borrowck::dump(f));
    }
    // The corpus functions the review named.
    for (path, name) in [
        ("interp/tests/borrowck/probes/r1.onu", "@idh"),
        ("interp/tests/borrowck/probes/r1.onu", "@sw"),
    ] {
        let m = marked(&std::fs::read_to_string(repo().join(path)).unwrap());
        let f = func(&m, name);
        assert!(
            !markers(f)
                .iter()
                .any(|(m, _, _, p)| *m == Marker::StorageDead
                    && p.as_deref().is_some_and(|p| p.starts_with("%arg."))),
            "{}",
            borrowck::dump(f)
        );
    }
    // The check itself catches an end on a reference parameter and a use after an end.
    let m = marked(src);
    let mut f = func(&m, "@px").clone();
    let b = &mut f.func.blocks[0];
    let at = b.insts.len();
    b.insts.insert(
        at,
        borrowck::marker_inst(Marker::StorageDead, 0, Some("%arg.p".into()), 1),
    );
    let errs = dead_errors(&f);
    assert!(errs.iter().any(|e| e.contains("no root")), "{errs:#?}");
    assert!(errs.iter().any(|e| e.contains("terminator")), "{errs:#?}");
    let mut f = func(&m, "@main").clone();
    let b = &mut f.func.blocks[0];
    let slot = b
        .insts
        .iter()
        .find_map(|i| match &i.op {
            Op::StackAlloc(_) => i.dest.clone(),
            _ => None,
        })
        .unwrap();
    let k = b
        .insts
        .iter()
        .position(|i| !matches!(i.op, Op::StackAlloc(_)))
        .unwrap();
    // Ended right after the allocations: its first use is then after its end (it is
    // initialised by a store, so only a later read is flagged).
    b.insts.insert(
        k,
        borrowck::marker_inst(Marker::StorageDead, 0, Some(slot.clone()), 1),
    );
    let first_store = b
        .insts
        .iter()
        .position(|i| matches!(&i.op, Op::Store(p, _) if *p == slot));
    if let Some(sk) = first_store {
        b.insts.remove(sk);
    }
    assert!(
        dead_errors(&f)
            .iter()
            .any(|e| e.contains("after its storage.dead")),
        "{}",
        borrowck::dump(&f)
    );
}

/// Review of #135 (N1): every `storage.dead` names a line.
#[test]
fn every_scope_end_names_a_line() {
    for src in SCOPE_PROGS {
        let m = marked(src);
        for f in &m.funcs {
            for s in markers_sites(f) {
                assert!(s.line > 0, "{s:?} in\n{}", borrowck::dump(f));
            }
        }
    }
}

/// Round 3 of the #135 review: folding a const lowers a synthetic `@main` on the side. It must
/// not be captured as the program's marked IR (a second capture of a name panics).
#[test]
fn a_const_fold_is_not_the_marked_program() {
    let m = marked(
        "extern fn output(v: u32);
const CAP: u32 = 8;
const HALF: u32 = CAP / 2;
#[entry] fn main() { let a = [1u32, 2]; output(a[0] + HALF); }",
    );
    let names: Vec<&str> = m.funcs.iter().map(|f| f.func.name.as_str()).collect();
    assert_eq!(
        names.iter().filter(|n| **n == "@main").count(),
        1,
        "{names:?}"
    );
    let main = func(&m, "@main");
    assert_eq!(main.func.ret, Ty::Unit, "{}", borrowck::dump(main));
    assert!(
        main.calls.iter().any(|c| c.callee == "output"),
        "{}",
        borrowck::dump(main)
    );
    // The same with the program in a package.
    let files = [(
        "main.onu".to_string(),
        "extern fn output(v: u32);\nconst CAP: u32 = 8;\nconst HALF: u32 = CAP / 2;\n#[entry] fn main() { output(HALF); }".to_string(),
    )];
    let (r, funcs) = borrowck::with_marked(|| {
        onuri_interp::front::modules::compile_package(&files, Candidate::A)
    });
    r.unwrap_or_else(|d| panic!("{}", d.to_json()));
    assert_eq!(funcs.iter().filter(|f| f.func.name == "@main").count(), 1);
}

/// An array literal `[v; N]` bound in a loop body: its slot ends with the body's scope and the
/// next turn's fill loop writes it again before any read. The fill is a counted loop, so the
/// control-flow graph has a zero-trip path from the end of one turn to the next turn's first
/// read that no run takes; `dead_errors` reported a use after `storage.dead` on it (a
/// multi-module search program with `var gl = [0u32; 12];` in a loop body, on #262 and #268).
/// The check knows the fill loop runs its body (`counted_fill`), and still reports each way
/// the slot really can be read dead.
#[test]
fn a_fill_loop_writes_its_array_again() {
    let src = "extern fn output(v: u32);
#[entry]
fn main() {
    for i in 0..3u32 {
        var a = [0u32; 4];
        var g = [[i; 2]; 3];
        output(a[i] + g[i][1]);
        a[i] = 7;
        g[i][1] = 9;
    }
}";
    let m = marked(src);
    let f = func(&m, "@main");
    let errs = all_scope_errors(f);
    assert!(errs.is_empty(), "{errs:#?}\n{}", borrowck::dump(f));
    // The fill loops of `a` and `g`, as (block entering, header, constant of the bound).
    let idx: HashMap<&str, usize> = f
        .func
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    let fills: Vec<(usize, usize)> = f
        .func
        .blocks
        .iter()
        .enumerate()
        .filter_map(|(bi, b)| match &b.term {
            Term::Br(h, _) => {
                let h = idx[h.as_str()];
                counted_fill(&f.func, &idx, bi, h).map(|_| (bi, h))
            }
            _ => None,
        })
        .collect();
    assert_eq!(fills.len(), 2, "{}", borrowck::dump(f));
    let reported = |g: &MarkedFunc| {
        dead_errors(g)
            .iter()
            .any(|e| e.contains("after its storage.dead"))
    };
    for &(from, head) in &fills {
        // A bound of 0: the zero-trip path is real, and the read finds the slot dead.
        let mut g = f.clone();
        let n = g.func.blocks[head].insts[1].dest.clone().unwrap();
        g.func.blocks[head].insts[1].op = Op::Const(
            Ty::Int {
                signed: false,
                bits: 32,
            },
            onuri_interp::ir::Lit::Int(0),
        );
        assert_eq!(g.func.blocks[head].insts[1].dest.as_ref(), Some(&n));
        assert!(
            reported(&g),
            "bound 0 went unnoticed in\n{}",
            borrowck::dump(&g)
        );
        // The counter not set to 0 on entry: the first test may fail.
        let mut g = f.clone();
        g.func.blocks[from].insts.pop();
        assert!(
            reported(&g),
            "no counter start went unnoticed in\n{}",
            borrowck::dump(&g)
        );
        // The body stores into another slot: the array is never written again.
        let mut g = f.clone();
        let other = g.func.blocks[0]
            .insts
            .iter()
            .find_map(|i| match &i.op {
                Op::StackAlloc(Ty::Int { .. }) => i.dest.clone(),
                _ => None,
            })
            .unwrap();
        let Term::CondBr(_, (body, _), _) = g.func.blocks[head].term.clone() else {
            unreachable!()
        };
        let b = idx[body.as_str()];
        let Op::ElemAddr(_, iv) = g.func.blocks[b].insts[0].op.clone() else {
            unreachable!()
        };
        g.func.blocks[b].insts[0].op = Op::ElemAddr(other, iv);
        assert!(
            reported(&g),
            "a fill of another slot went unnoticed in\n{}",
            borrowck::dump(&g)
        );
    }
    // A fill loop does not hide a read before it: a load of an array slot just before its
    // fill loop starts (on the next turn, after the slot's `storage.dead`) is still reported.
    let mut g = f.clone();
    let (from, _) = fills[0];
    let Op::Store(_, _) = &g.func.blocks[from].insts.last().unwrap().op else {
        unreachable!()
    };
    let slot = g.func.blocks[0]
        .insts
        .iter()
        .find_map(|i| match &i.op {
            Op::StackAlloc(Ty::Array(..)) => i.dest.clone(),
            _ => None,
        })
        .unwrap();
    let at = g.func.blocks[from].insts.len() - 1;
    g.func.blocks[from].insts.insert(
        at,
        Inst {
            dest: Some("%t.early".into()),
            op: Op::Load(slot),
            line: 4,
        },
    );
    assert!(
        reported(&g),
        "a read before the fill went unnoticed in\n{}",
        borrowck::dump(&g)
    );
}
