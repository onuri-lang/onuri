//! The minimizer: greedy, verifier-checked reductions of a module that keep one backend's
//! mismatch with the interpreter (of the same [`crate::class`]) on one input.
//!
//! A candidate counts only when it verifies and the interpreter runs it to a defined end (no
//! runtime error, step budget or stack overflow), so a reduction never trades the miscompile
//! for undefined behaviour (an uninitialized read once a store is gone, an endless loop once a
//! fuel check is gone).
//!
//! Passes, repeated until none makes progress or the budget is spent: drop functions (calls
//! become constants), simplify terminators (`cond_br`/`switch` to one `br`, switch cases,
//! `ret`), drop instructions in halving chunks (a scalar result becomes a constant), drop
//! block and function parameters, zero constants, and prune unreachable blocks and items.

use std::collections::{HashMap, HashSet};

use onuri_interp::ir::{Func, Inst, Lit, Module, Op, Term, Ty};

use crate::run::{Backend, End, agrees, interp};

/// The reduction target: a backend, an input and the mismatch class to keep.
pub struct Target<'a> {
    pub backend: &'a dyn Backend,
    pub case: Vec<u32>,
    pub class: String,
}

impl Target<'_> {
    /// Whether `m` still shows the mismatch.
    pub fn holds(&self, m: &Module) -> bool {
        if onuri_interp::check::verify(m).is_err() {
            return false;
        }
        let want = interp(m, &self.case);
        if matches!(want.end, End::Error(_) | End::Timeout | End::StackOverflow) {
            return false;
        }
        match self.backend.run(m, std::slice::from_ref(&self.case)) {
            Ok(got) => !agrees(&want, &got[0]) && crate::class(&want, &got[0]) == self.class,
            Err(_) => false,
        }
    }
}

/// Reduces `m` (which must hold for `t`) with at most `budget` checks.
pub fn reduce(m: &Module, t: &Target, budget: usize) -> Module {
    let mut r = Reducer {
        best: m.clone(),
        t,
        left: budget,
    };
    r.cleanup();
    loop {
        let before = size(&r.best);
        r.drop_functions();
        r.terminators();
        r.instructions();
        r.block_params();
        r.fn_params();
        r.constants();
        r.cleanup();
        if size(&r.best) >= before || r.left == 0 {
            break;
        }
    }
    r.best
}

/// Instructions plus terminators plus parameters: what the reducer makes smaller.
pub fn size(m: &Module) -> usize {
    m.fns
        .iter()
        .map(|f| {
            f.params.len()
                + f.blocks
                    .iter()
                    .map(|b| 1 + b.insts.len() + b.params.len())
                    .sum::<usize>()
        })
        .sum::<usize>()
        + m.globals.len()
}

struct Reducer<'a> {
    best: Module,
    t: &'a Target<'a>,
    left: usize,
}

impl Reducer<'_> {
    /// Takes `m` if it still holds.
    fn try_take(&mut self, m: Module) -> bool {
        if self.left == 0 || m == self.best {
            return false;
        }
        self.left -= 1;
        if self.t.holds(&m) {
            self.best = m;
            true
        } else {
            false
        }
    }

    fn cleanup(&mut self) {
        let mut m = self.best.clone();
        for f in &mut m.fns {
            drop_unreachable(f);
        }
        if let Ok(p) = onuri_interp::ir::prune(&m, &[]) {
            m = p;
        }
        dce(&mut m);
        self.try_take(m);
    }

    fn drop_functions(&mut self) {
        let names: Vec<String> = self
            .best
            .fns
            .iter()
            .filter(|f| !f.attrs.entry)
            .map(|f| f.name.clone())
            .collect();
        for name in names {
            let mut m = self.best.clone();
            let Some(ret) = m.func(&name).map(|f| f.ret.clone()) else {
                continue;
            };
            for f in &mut m.fns {
                for b in &mut f.blocks {
                    let mut out = Vec::new();
                    for i in b.insts.drain(..) {
                        match &i.op {
                            Op::Call(g, _) if *g == name => {
                                if let Some(c) = zero(&ret) {
                                    out.push(Inst {
                                        dest: i.dest,
                                        op: c,
                                        line: i.line,
                                    });
                                }
                            }
                            _ => out.push(i),
                        }
                    }
                    b.insts = out;
                }
            }
            m.fns.retain(|f| f.name != name);
            self.try_take(m);
        }
    }

    fn terminators(&mut self) {
        let mut fi = 0;
        while fi < self.best.fns.len() {
            let mut bi = 0;
            while bi < self.best.fns[fi].blocks.len() {
                let term = self.best.fns[fi].blocks[bi].term.clone();
                let ret = self.best.fns[fi].ret.clone();
                let mut cands: Vec<(Term, Option<Inst>)> = Vec::new();
                // A return first: it cuts the most.
                match zero(&ret) {
                    _ if ret == Ty::Unit => cands.push((Term::Ret(None), None)),
                    Some(c) => cands.push((
                        Term::Ret(Some("%rz".into())),
                        Some(Inst {
                            dest: Some("%rz".into()),
                            op: c,
                            line: 0,
                        }),
                    )),
                    None => {}
                }
                match &term {
                    Term::CondBr(_, a, b) => {
                        cands.push((Term::Br(a.0.clone(), a.1.clone()), None));
                        cands.push((Term::Br(b.0.clone(), b.1.clone()), None));
                    }
                    Term::Switch(v, d, cases) => {
                        cands.push((Term::Br(d.0.clone(), d.1.clone()), None));
                        for (_, c) in cases.iter().take(4) {
                            cands.push((Term::Br(c.0.clone(), c.1.clone()), None));
                        }
                        let n = cases.len();
                        if n > 1 {
                            cands.push((
                                Term::Switch(v.clone(), d.clone(), cases[..n / 2].to_vec()),
                                None,
                            ));
                            cands.push((
                                Term::Switch(v.clone(), d.clone(), cases[n / 2..].to_vec()),
                                None,
                            ));
                        }
                        if n > 0 {
                            cands.push((Term::Switch(v.clone(), d.clone(), vec![]), None));
                        }
                    }
                    _ => {}
                }
                for (t, extra) in cands {
                    if t == term || (matches!(term, Term::Ret(_)) && matches!(t, Term::Ret(_))) {
                        continue;
                    }
                    let mut m = self.best.clone();
                    let b = &mut m.fns[fi].blocks[bi];
                    if let Some(e) = extra {
                        if b.insts.iter().any(|i| i.dest.as_deref() == Some("%rz")) {
                            continue;
                        }
                        b.insts.push(e);
                    }
                    b.term = t;
                    drop_unreachable(&mut m.fns[fi]);
                    if self.try_take(m) {
                        break;
                    }
                }
                bi += 1;
            }
            fi += 1;
        }
    }

    /// Drops instructions of each block in halving chunks.
    fn instructions(&mut self) {
        let mut fi = 0;
        while fi < self.best.fns.len() {
            let mut bi = 0;
            while bi < self.best.fns[fi].blocks.len() {
                let mut chunk = self.best.fns[fi].blocks[bi].insts.len().max(1);
                while chunk >= 1 {
                    let mut at = 0;
                    while at < self.best.fns[fi].blocks[bi].insts.len() {
                        let mut m = self.best.clone();
                        let ty = crate::corpus::value_types(&m, &m.fns[fi]);
                        let b = &mut m.fns[fi].blocks[bi];
                        let end = (at + chunk).min(b.insts.len());
                        let mut changed = false;
                        let mut out = Vec::new();
                        for (k, i) in b.insts.drain(..).enumerate() {
                            if k < at || k >= end || matches!(i.op, Op::StackAlloc(_)) {
                                out.push(i);
                                continue;
                            }
                            if matches!(i.op, Op::Const(..)) {
                                out.push(i);
                                continue;
                            }
                            match &i.dest {
                                None => changed = true,
                                Some(d) => match ty.get(d).and_then(zero) {
                                    Some(c) => {
                                        changed = true;
                                        out.push(Inst {
                                            dest: i.dest,
                                            op: c,
                                            line: i.line,
                                        });
                                    }
                                    None => out.push(i),
                                },
                            }
                        }
                        b.insts = out;
                        if !changed || !self.try_take(m) {
                            at += chunk;
                        }
                        if self.left == 0 {
                            return;
                        }
                    }
                    chunk /= 2;
                }
                bi += 1;
            }
            fi += 1;
        }
    }

    fn block_params(&mut self) {
        for fi in 0..self.best.fns.len() {
            let mut bi = 1;
            while bi < self.best.fns.get(fi).map_or(0, |f| f.blocks.len()) {
                let mut k = 0;
                while k < self.best.fns[fi].blocks[bi].params.len() {
                    let mut m = self.best.clone();
                    let f = &mut m.fns[fi];
                    let label = f.blocks[bi].label.clone();
                    let (name, t) = f.blocks[bi].params.remove(k);
                    let Some(c) = zero(&t) else {
                        k += 1;
                        continue;
                    };
                    f.blocks[bi].insts.insert(
                        0,
                        Inst {
                            dest: Some(name),
                            op: c,
                            line: 0,
                        },
                    );
                    for b in &mut f.blocks {
                        for (l, a) in targets_mut(&mut b.term) {
                            if *l == label && k < a.len() {
                                a.remove(k);
                            }
                        }
                    }
                    if !self.try_take(m) {
                        k += 1;
                    }
                }
                bi += 1;
            }
        }
    }

    fn fn_params(&mut self) {
        for fi in 0..self.best.fns.len() {
            if self.best.fns[fi].attrs.entry {
                continue;
            }
            let mut k = 0;
            while k < self.best.fns[fi].params.len() {
                let mut m = self.best.clone();
                let name = m.fns[fi].name.clone();
                let (p, t) = m.fns[fi].params.remove(k);
                let Some(c) = zero(&t) else {
                    k += 1;
                    continue;
                };
                // The entry block either restates the parameters or omits them.
                let entry = &mut m.fns[fi].blocks[0];
                if !entry.params.is_empty() {
                    entry.params.remove(k);
                }
                entry.insts.insert(
                    0,
                    Inst {
                        dest: Some(p),
                        op: c,
                        line: 0,
                    },
                );
                for f in &mut m.fns {
                    for b in &mut f.blocks {
                        for i in &mut b.insts {
                            if let Op::Call(g, a) = &mut i.op
                                && *g == name
                                && k < a.len()
                            {
                                a.remove(k);
                            }
                        }
                    }
                }
                if !self.try_take(m) {
                    k += 1;
                }
            }
        }
    }

    /// Constants to zero (or one), one at a time.
    fn constants(&mut self) {
        let mut sites = Vec::new();
        for (fi, f) in self.best.fns.iter().enumerate() {
            for (bi, b) in f.blocks.iter().enumerate() {
                for (ii, i) in b.insts.iter().enumerate() {
                    if let Op::Const(t, l) = &i.op
                        && Some(&i.op) != zero(t).as_ref()
                        && !matches!(l, Lit::Int(1))
                    {
                        sites.push((fi, bi, ii));
                    }
                }
            }
        }
        for (fi, bi, ii) in sites {
            if self.left == 0 {
                return;
            }
            let mut m = self.best.clone();
            let Some(i) = m
                .fns
                .get_mut(fi)
                .and_then(|f| f.blocks.get_mut(bi))
                .and_then(|b| b.insts.get_mut(ii))
            else {
                continue;
            };
            let Op::Const(t, _) = &i.op else {
                continue;
            };
            let Some(z) = zero(t) else {
                continue;
            };
            i.op = z;
            self.try_take(m);
        }
    }
}

/// `const T 0` (`false`, `0.0`) for a scalar `T`.
fn zero(t: &Ty) -> Option<Op> {
    Some(match t {
        Ty::Int { .. } => Op::Const(t.clone(), Lit::Int(0)),
        Ty::Bool => Op::Const(t.clone(), Lit::Bool(false)),
        Ty::Float { .. } => Op::Const(t.clone(), Lit::Float(0.0, 0.0)),
        _ => return None,
    })
}

fn targets_mut(t: &mut Term) -> Vec<(&mut String, &mut Vec<String>)> {
    match t {
        Term::Br(l, a) => vec![(l, a)],
        Term::CondBr(_, (a, aa), (b, ba)) => vec![(a, aa), (b, ba)],
        Term::Switch(_, (d, da), cases) => {
            let mut v = vec![(d, da)];
            v.extend(cases.iter_mut().map(|(_, (l, a))| (l, a)));
            v
        }
        _ => vec![],
    }
}

fn targets(t: &Term) -> Vec<&str> {
    match t {
        Term::Br(l, _) => vec![l],
        Term::CondBr(_, a, b) => vec![&a.0, &b.0],
        Term::Switch(_, d, cases) => {
            let mut v = vec![d.0.as_str()];
            v.extend(cases.iter().map(|(_, c)| c.0.as_str()));
            v
        }
        _ => vec![],
    }
}

/// Removes the blocks the entry block does not reach.
pub fn drop_unreachable(f: &mut Func) {
    let idx: HashMap<&str, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(k, b)| (b.label.as_str(), k))
        .collect();
    let mut seen = HashSet::new();
    let mut work = vec![0usize];
    while let Some(b) = work.pop() {
        if !seen.insert(b) {
            continue;
        }
        for t in targets(&f.blocks[b].term) {
            if let Some(&k) = idx.get(t) {
                work.push(k);
            }
        }
    }
    let mut k = 0;
    f.blocks.retain(|_| {
        k += 1;
        seen.contains(&(k - 1))
    });
}

/// Removes results nobody uses of instructions that cannot trap or write.
fn dce(m: &mut Module) {
    for f in &mut m.fns {
        loop {
            let mut used: HashSet<String> = HashSet::new();
            for b in &f.blocks {
                for i in &b.insts {
                    used.extend(operands(&i.op).into_iter().cloned());
                }
                match &b.term {
                    Term::Br(_, a) => used.extend(a.iter().cloned()),
                    Term::CondBr(c, a, b2) => {
                        used.insert(c.clone());
                        used.extend(a.1.iter().cloned());
                        used.extend(b2.1.iter().cloned());
                    }
                    Term::Switch(v, d, cases) => {
                        used.insert(v.clone());
                        used.extend(d.1.iter().cloned());
                        for (_, c) in cases {
                            used.extend(c.1.iter().cloned());
                        }
                    }
                    Term::Ret(Some(v)) => {
                        used.insert(v.clone());
                    }
                    _ => {}
                }
            }
            let mut changed = false;
            for b in &mut f.blocks {
                b.insts.retain(|i| {
                    let keep = match &i.dest {
                        Some(d) => used.contains(d) || !pure(&i.op),
                        None => true,
                    };
                    changed |= !keep;
                    keep
                });
            }
            if !changed {
                break;
            }
        }
    }
}

fn pure(op: &Op) -> bool {
    use onuri_interp::ir::{BinOp, Overflow};
    match op {
        Op::Const(..)
        | Op::Not(_)
        | Op::Cmp(..)
        | Op::Zext(..)
        | Op::Sext(..)
        | Op::Trunc(..)
        | Op::ElemAddr(..)
        | Op::FieldAddr(..)
        | Op::GlobalAddr(_)
        | Op::FBin(..)
        | Op::FNeg(_)
        | Op::Load(_) => true,
        Op::Bin(o, m, _, _) => {
            matches!(o, BinOp::And | BinOp::Or | BinOp::Xor)
                || (matches!(o, BinOp::Add | BinOp::Sub | BinOp::Mul) && *m == Some(Overflow::Wrap))
        }
        _ => false,
    }
}

fn operands(op: &Op) -> Vec<&String> {
    match op {
        Op::Bin(_, _, a, b)
        | Op::Cmp(_, a, b)
        | Op::ElemAddr(a, b)
        | Op::Store(a, b)
        | Op::VolatileStore(a, b)
        | Op::AtomicStore(a, b)
        | Op::BoundsCheck(a, b)
        | Op::FBin(_, a, b)
        | Op::HeapTryAllocN(_, a, b) => vec![a, b],
        Op::AtomicAdd { ptr, val, .. } => vec![ptr, val],
        Op::Not(a)
        | Op::Zext(_, a)
        | Op::Sext(_, a)
        | Op::Trunc(_, a)
        | Op::IntToPtr(a, _)
        | Op::FieldAddr(a, _)
        | Op::Load(a)
        | Op::VolatileLoad(a)
        | Op::AtomicLoad(a)
        | Op::HeapFree(a)
        | Op::HeapAllocN(_, a)
        | Op::FNeg(a)
        | Op::FCvt(_, a) => vec![a],
        Op::CopyBytes(a, b, c) => vec![a, b, c],
        Op::Call(_, a) | Op::CallExtern(_, a) => a.iter().collect(),
        _ => vec![],
    }
}
