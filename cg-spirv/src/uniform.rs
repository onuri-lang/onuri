//! A conservative check that every `gpu.barrier` is reached in workgroup-uniform control flow
//! (G3), so that no lowered barrier is undefined behaviour on the device.
//!
//! SPIR-V requires a workgroup `OpControlBarrier` to be executed in uniform control flow;
//! the interpreter reports barrier divergence only at run time. The language rule is RFC-A's
//! item 2 (ADR-0025 decision 9). Until it exists, the backend accepts a barrier only where this
//! analysis proves uniformity, and rejects every other barrier as `unsupported_spirv`. The
//! analysis is deliberately simple and errs towards rejection:
//!
//! - **Uniform values:** constants, the kernel's scalar parameters (push constants, the same
//!   for the whole dispatch), `gpu.workgroup_id`, and pure operations on uniform values. A load
//!   from a stack slot is uniform when every store to the slot stores a uniform value through
//!   a uniform index in uniform control flow. Loads from buffers or shared memory,
//!   atomics and `gpu.local_id` are not uniform.
//! - **Block parameters** are uniform when every edge into the block carries uniform
//!   arguments and is taken in uniform control flow.
//! - **Uniform control flow** at a block: every selection it lies in branches on a uniform
//!   value; no loop it lies in has an exit (`break`, `continue`, `return`) taken in
//!   non-uniform control flow; and no `return` anywhere in the kernel is taken in
//!   non-uniform control flow.

use std::collections::{HashMap, HashSet};

use onuri_interp::ir::{Func, Op, Term};

use crate::cfg::{STerm, Structured};

/// Checks every barrier of `f`; `Err((line, why))` names the first one not proven uniform.
pub fn check_barriers(f: &Func, s: &Structured) -> Result<(), (usize, String)> {
    let barriers: Vec<(usize, usize)> = f
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(b, blk)| {
            blk.insts
                .iter()
                .filter(|i| i.op == Op::GpuBarrier)
                .map(move |i| (b, i.line))
        })
        .collect();
    if barriers.is_empty() {
        return Ok(());
    }
    let idx: HashMap<&str, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    // The stack slot (by its `stack.alloc` name) a pointer value is derived from.
    let mut slot_of: HashMap<&str, &str> = HashMap::new();
    for blk in &f.blocks {
        for i in &blk.insts {
            if let (Some(d), Op::StackAlloc(_)) = (&i.dest, &i.op) {
                slot_of.insert(d, d);
            }
        }
    }
    let mut grew = true;
    while grew {
        grew = false;
        for blk in &f.blocks {
            for i in &blk.insts {
                if let (Some(d), Op::ElemAddr(p, _)) = (&i.dest, &i.op)
                    && let Some(&r) = slot_of.get(p.as_str())
                    && slot_of.insert(d, r).is_none()
                {
                    grew = true;
                }
            }
        }
    }

    let mut non_uni: HashSet<&str> = HashSet::new();
    let mut slot_non_uni: HashSet<&str> = HashSet::new();
    let mut ctrl_non_uni = vec![false; s.blocks.len()];
    let mut div_loops: HashSet<usize> = HashSet::new();
    let mut func_div = false;
    let uni = |n: &HashSet<&str>, v: &str| !n.contains(v);
    loop {
        let before = (
            non_uni.len(),
            slot_non_uni.len(),
            ctrl_non_uni.iter().filter(|&&x| x).count(),
            div_loops.len(),
            func_div,
        );
        // Control flow.
        let cond_uni = |sid: usize, n: &HashSet<&str>| match &s.blocks[sid].term {
            STerm::Cond(c, ..) => uni(n, c),
            _ => true,
        };
        for sid in 0..s.blocks.len() {
            let b = &s.blocks[sid];
            let nu = func_div
                || b.sels.iter().any(|&h| !cond_uni(h, &non_uni))
                || b.loops.iter().any(|l| div_loops.contains(l));
            ctrl_non_uni[sid] |= nu;
        }
        for sid in 0..s.blocks.len() {
            let b = &s.blocks[sid];
            let taken_non_uni = ctrl_non_uni[sid] || !cond_uni(sid, &non_uni);
            if taken_non_uni {
                div_loops.extend(b.exits.iter().copied());
                func_div |= b.returns;
            }
        }
        // Values.
        for (bi, blk) in f.blocks.iter().enumerate() {
            let Some(sid) = s.content[bi] else { continue };
            for i in &blk.insts {
                let operands_uni = |n: &HashSet<&str>, xs: &[&String]| xs.iter().all(|x| uni(n, x));
                let u = match &i.op {
                    Op::Const(..)
                    | Op::GpuWorkgroupId(_)
                    | Op::StackAlloc(_)
                    | Op::GpuSharedAlloc(_) => true,
                    Op::Bin(_, _, a, b) | Op::Cmp(_, a, b) | Op::FBin(_, a, b) => {
                        operands_uni(&non_uni, &[a, b])
                    }
                    Op::Not(a)
                    | Op::Zext(_, a)
                    | Op::Sext(_, a)
                    | Op::Trunc(_, a)
                    | Op::FNeg(a)
                    | Op::FCvt(_, a) => operands_uni(&non_uni, &[a]),
                    Op::ElemAddr(p, x) => operands_uni(&non_uni, &[p, x]),
                    Op::Load(p) => match slot_of.get(p.as_str()) {
                        Some(r) => !slot_non_uni.contains(r) && uni(&non_uni, p),
                        None => false,
                    },
                    Op::Store(p, v) => {
                        if let Some(&r) = slot_of.get(p.as_str())
                            && (ctrl_non_uni[sid] || !uni(&non_uni, p) || !uni(&non_uni, v))
                        {
                            slot_non_uni.insert(r);
                        }
                        true
                    }
                    _ => false,
                };
                if let Some(d) = &i.dest
                    && !u
                {
                    non_uni.insert(d);
                }
            }
            // Edges into block parameters.
            let edges: Vec<(&String, &Vec<String>)> = match &blk.term {
                Term::Br(t, a) => vec![(t, a)],
                Term::CondBr(_, (t, a), (e, x)) => vec![(t, a), (e, x)],
                _ => vec![],
            };
            let edge_uni = !ctrl_non_uni[sid]
                && cond_uni(sid, &non_uni)
                && match &blk.term {
                    // Both edges to one block: the argument depends on the condition.
                    Term::CondBr(c, (t, _), (e, _)) if t == e => uni(&non_uni, c),
                    _ => true,
                };
            for (t, args) in edges {
                let tb = &f.blocks[idx[t.as_str()]];
                for ((p, _), a) in tb.params.iter().zip(args) {
                    if !edge_uni || !uni(&non_uni, a) {
                        non_uni.insert(p);
                    }
                }
            }
        }
        let after = (
            non_uni.len(),
            slot_non_uni.len(),
            ctrl_non_uni.iter().filter(|&&x| x).count(),
            div_loops.len(),
            func_div,
        );
        if after == before {
            break;
        }
    }
    for (b, line) in barriers {
        if let Some(sid) = s.content[b]
            && ctrl_non_uni[sid]
        {
            return Err((
                line,
                "gpu.barrier in control flow that cg-spirv cannot prove workgroup-uniform (G3; the rule is RFC-A item 2, ADR-0025 decision 9)".into(),
            ));
        }
    }
    Ok(())
}
