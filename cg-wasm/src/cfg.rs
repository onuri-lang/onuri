//! Control-flow analysis of one IR function for the structured lowering
//! ([`crate::lower`]): reverse postorder, dominators, loop headers, merge
//! nodes and the reducibility check.
//!
//! The lowering places Wasm `block`, `loop` and `if` constructs by the
//! dominator tree, following N. Ramsey, "Beyond Relooper: recursive
//! translation of unstructured control flow to structured control flow"
//! (ICFP 2022). That needs a reducible graph: every retreating edge (in
//! reverse postorder) must go to a block that dominates its source. Loops
//! from `loop`, `while` and `for` are reducible; the `poll` state machines
//! the frontend generates for `async fn` (RFC-0003) are not, because they
//! resume in the middle of a loop. For such a function [`Cfg::irreducible`]
//! is set and the lowering dispatches every block through one loop and a
//! `br_table` on a label local instead (no block is duplicated either way).

use std::collections::HashMap;

use onuri_interp::ir::{Func, Term};

/// The analysis of one function. Block numbers are indices into
/// `Func::blocks`; blocks not reachable from the entry block have no
/// reverse-postorder number and are not emitted.
pub(crate) struct Cfg {
    /// Reverse-postorder number of each reachable block.
    pub rpo: Vec<Option<usize>>,
    /// Dominator-tree children of each block, in reverse postorder.
    pub children: Vec<Vec<usize>>,
    /// Forward (non-retreating) in-edges of each block.
    pub forward_in: Vec<usize>,
    /// Blocks that some retreating edge goes to.
    pub loop_header: Vec<bool>,
    /// Some retreating edge goes to a block that does not dominate its
    /// source.
    pub irreducible: bool,
    /// The reachable blocks in reverse postorder.
    pub order: Vec<usize>,
}

/// The label index of every block of `f`.
pub(crate) fn labels(f: &Func) -> HashMap<&str, usize> {
    f.blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect()
}

/// The targets of a terminator, one per edge.
pub(crate) fn targets(t: &Term) -> Vec<&str> {
    match t {
        Term::Br(l, _) => vec![l.as_str()],
        Term::CondBr(_, (a, _), (b, _)) => vec![a.as_str(), b.as_str()],
        Term::Switch(_, (d, _), cases) => std::iter::once(d.as_str())
            .chain(cases.iter().map(|(_, (l, _))| l.as_str()))
            .collect(),
        Term::Ret(_) | Term::Trap(_) => vec![],
    }
}

impl Cfg {
    /// Analyzes `f`. Fails on a branch to a missing label (the verifier
    /// rejects it first).
    pub fn new(f: &Func) -> Result<Cfg, String> {
        let n = f.blocks.len();
        let idx = labels(f);
        let mut succs = Vec::with_capacity(n);
        for b in &f.blocks {
            let mut s = Vec::new();
            for l in targets(&b.term) {
                s.push(
                    *idx.get(l)
                        .ok_or_else(|| format!("{}: branch to missing block ^{l}", f.name))?,
                );
            }
            succs.push(s);
        }

        // Postorder by an iterative depth-first search from the entry block.
        let mut post = Vec::with_capacity(n);
        let mut seen = vec![false; n];
        if n > 0 {
            let mut stack = vec![(0usize, 0usize)];
            seen[0] = true;
            while let Some(&mut (b, ref mut k)) = stack.last_mut() {
                if let Some(&s) = succs[b].get(*k) {
                    *k += 1;
                    if !seen[s] {
                        seen[s] = true;
                        stack.push((s, 0));
                    }
                } else {
                    post.push(b);
                    stack.pop();
                }
            }
        }
        let order: Vec<usize> = post.iter().rev().copied().collect();
        let mut rpo = vec![None; n];
        for (i, &b) in order.iter().enumerate() {
            rpo[b] = Some(i);
        }

        // Dominators: Cooper, Harvey and Kennedy, "A Simple, Fast Dominance
        // Algorithm", over reverse-postorder numbers.
        let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
        for &b in &order {
            for &s in &succs[b] {
                preds[s].push(b);
            }
        }
        let mut idom: Vec<Option<usize>> = vec![None; n];
        if n > 0 {
            idom[0] = Some(0);
        }
        let num = |b: usize| rpo[b].expect("reachable");
        let mut changed = true;
        while changed {
            changed = false;
            for &b in order.iter().skip(1) {
                let mut new: Option<usize> = None;
                for &p in &preds[b] {
                    if idom[p].is_none() {
                        continue;
                    }
                    new = Some(match new {
                        None => p,
                        Some(mut x) => {
                            let mut y = p;
                            while x != y {
                                while num(x) > num(y) {
                                    x = idom[x].unwrap();
                                }
                                while num(y) > num(x) {
                                    y = idom[y].unwrap();
                                }
                            }
                            x
                        }
                    });
                }
                if new.is_some() && idom[b] != new {
                    idom[b] = new;
                    changed = true;
                }
            }
        }
        let idom: Vec<usize> = idom.iter().map(|d| d.unwrap_or(usize::MAX)).collect();
        let dominates = |a: usize, mut b: usize| loop {
            if a == b {
                return true;
            }
            if b == 0 || idom[b] == usize::MAX {
                return false;
            }
            b = idom[b];
        };

        let mut forward_in = vec![0; n];
        let mut loop_header = vec![false; n];
        let mut irreducible = false;
        for &b in &order {
            for &s in &succs[b] {
                if num(s) <= num(b) {
                    irreducible |= !dominates(s, b);
                    loop_header[s] = true;
                } else {
                    forward_in[s] += 1;
                }
            }
        }
        let mut children = vec![Vec::new(); n];
        for &b in order.iter().skip(1) {
            children[idom[b]].push(b);
        }
        Ok(Cfg {
            rpo,
            children,
            forward_in,
            loop_header,
            irreducible,
            order,
        })
    }

    /// A block reached by two or more forward edges: it gets a Wasm `block`
    /// that ends right before it, and branches to it exit that block.
    pub fn is_merge(&self, b: usize) -> bool {
        self.forward_in[b] >= 2
    }

    /// Whether the edge `from -> to` goes backwards (to a loop header).
    pub fn is_backward(&self, from: usize, to: usize) -> bool {
        self.rpo[to] <= self.rpo[from]
    }
}
