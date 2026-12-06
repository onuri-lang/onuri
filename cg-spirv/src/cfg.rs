//! Structured control flow for SPIR-V (SPIR-V specification section 2.11).
//!
//! IR v0 has an unstructured control-flow graph (blocks and branches); SPIR-V for Vulkan
//! needs every conditional branch and loop to be part of a construct with a declared merge
//! block. This pass recovers the constructs from the dominator and post-dominator trees of
//! the graph and lays the function out as SPIR-V blocks. A graph it cannot structure without
//! duplicating code (an irreducible loop, a loop with two exits, a join shared by two
//! selections) is `unsupported_spirv`: whether IR guarantees a structurable graph under
//! `cap(gpu)` is RFC-A's item 7 (ADR-0025 decision 9), and until then the backend refuses
//! what it cannot lay out rather than emitting a module that fails validation.
//!
//! Shape of the output, for a loop with header `H` and exit `E`:
//!
//! ```text
//! Hh:  OpLoopMerge Ems C           ; synthetic header
//!      OpBranch H
//! H:   ...body...                  ; IR blocks; a branch back to H goes to C, out to E to Ems
//! C:   OpBranch Hh                 ; the only back edge
//! Ems: OpBranch E                  ; or OpUnreachable when the loop never exits
//! ```
//!
//! and for a conditional branch in `B` whose immediate post-dominator is `P`:
//!
//! ```text
//! B:   OpSelectionMerge Ms
//!      OpBranchConditional %c T F  ; a branch to P from inside goes to Ms
//! ...arms...
//! Ms:  OpBranch P
//! ```
//!
//! Every merge block is a fresh synthetic block, so no block is the merge of two constructs.
//! Block parameters are not SPIR-V `OpPhi`s: the lowering keeps them in function variables,
//! so synthetic blocks can be put on any edge.

use std::collections::{HashMap, HashSet};

use onuri_interp::ir::{Func, Term};

/// Index of a SPIR-V block in [`Structured::blocks`].
pub type SId = usize;

#[derive(Debug, Clone, PartialEq)]
pub enum STerm {
    Br(SId),
    /// `OpBranchConditional` on the IR value `cond`.
    Cond(String, SId, SId),
    Ret,
    Unreachable,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SMerge {
    None,
    Sel(SId),
    /// (merge block, continue target)
    Loop(SId, SId),
}

#[derive(Debug, Clone)]
pub struct SBlock {
    /// The IR block whose instructions this block holds; `None` for a synthetic block.
    pub ir: Option<usize>,
    pub merge: SMerge,
    pub term: STerm,
    /// The blocks with a conditional branch that this block is control dependent on inside
    /// its loop nest (outermost first): the headers of the selections it lies in.
    pub sels: Vec<SId>,
    /// Loop headers (IR block indices) of the loops containing this block, outermost first.
    pub loops: Vec<usize>,
    /// Loops (IR header indices) that this block's terminator leaves or restarts: a branch to
    /// the loop's merge block or continue target. A `ret` leaves every loop it is in.
    pub exits: Vec<usize>,
    /// The terminator is a `ret` (it leaves the function).
    pub returns: bool,
}

pub struct Structured {
    pub blocks: Vec<SBlock>,
    /// Layout order of the blocks: every block comes after the blocks dominating it.
    pub order: Vec<SId>,
    /// The SPIR-V block holding each IR block (`None` when unreachable).
    pub content: Vec<Option<SId>>,
}

type R<T> = Result<T, (usize, String)>;

/// The successors of an IR block (by index), `None` for a terminator the backend rejects
/// before structuring (`switch`, `trap`).
fn succs(f: &Func, idx: &HashMap<&str, usize>, b: usize) -> Vec<usize> {
    match &f.blocks[b].term {
        Term::Br(t, _) => vec![idx[t.as_str()]],
        Term::CondBr(_, (t, _), (e, _)) => {
            let (t, e) = (idx[t.as_str()], idx[e.as_str()]);
            if t == e { vec![t] } else { vec![t, e] }
        }
        Term::Ret(_) | Term::Trap(_) | Term::Switch(..) => vec![],
    }
}

/// `dom[b][d]`: `d` dominates `b` (over blocks reachable from the entry; iterative).
fn dominators(n: usize, succ: &[Vec<usize>], reach: &[bool]) -> Vec<Vec<bool>> {
    let mut preds = vec![Vec::new(); n];
    for (b, ss) in succ.iter().enumerate() {
        if reach[b] {
            for &s in ss {
                preds[s].push(b);
            }
        }
    }
    let mut dom: Vec<Vec<bool>> = (0..n)
        .map(|b| {
            if b == 0 {
                (0..n).map(|d| d == 0).collect()
            } else {
                reach.to_vec()
            }
        })
        .collect();
    let mut changed = true;
    while changed {
        changed = false;
        for b in 1..n {
            if !reach[b] {
                continue;
            }
            let mut new: Vec<bool> = reach.to_vec();
            for &p in &preds[b] {
                for d in 0..n {
                    new[d] &= dom[p][d];
                }
            }
            new[b] = true;
            if new != dom[b] {
                dom[b] = new;
                changed = true;
            }
        }
    }
    dom
}

struct Loop {
    header: usize,
    body: HashSet<usize>,
    exit: Option<usize>,
    hh: SId,
    cont: SId,
    ems: SId,
}

/// A node of the post-dominator graph of one loop level, beyond the IR blocks.
#[derive(Clone, Copy, PartialEq, Debug)]
enum PNode {
    Block(usize),
    /// The loop's continue target (a back edge).
    Cont,
    /// The loop's merge block (a break).
    Brk,
    /// Leaving the function (`ret`) or the virtual exit both merge into.
    Exit,
}

struct Ctx {
    /// Innermost loop (index into `loops`), `None` at the function's top level.
    level: Option<usize>,
    /// The IR block where this region ends, and the SPIR-V block that a branch to it takes.
    stop: Option<(usize, SId)>,
    sels: Vec<SId>,
    loops: Vec<usize>,
    entry: usize,
}

struct St<'f> {
    f: &'f Func,
    succ: Vec<Vec<usize>>,
    dom: Vec<Vec<bool>>,
    loops: Vec<Loop>,
    /// Loop index by header block.
    header_of: HashMap<usize, usize>,
    /// Innermost loop of each block.
    inner: Vec<Option<usize>>,
    blocks: Vec<SBlock>,
    order: Vec<SId>,
    content: Vec<Option<SId>>,
    done: Vec<bool>,
    pdoms: HashMap<Option<usize>, HashMap<usize, Option<PNode>>>,
}

fn unstructured<T>(b: usize, why: impl Into<String>) -> R<T> {
    Err((b, why.into()))
}

/// Lays `f` out as structured SPIR-V blocks, or names the IR block where it cannot.
pub fn structure(f: &Func) -> R<Structured> {
    let n = f.blocks.len();
    let idx: HashMap<&str, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    let succ: Vec<Vec<usize>> = (0..n).map(|b| succs(f, &idx, b)).collect();
    let mut reach = vec![false; n];
    let mut stack = vec![0];
    while let Some(b) = stack.pop() {
        if !std::mem::replace(&mut reach[b], true) {
            stack.extend(succ[b].iter().copied());
        }
    }
    let dom = dominators(n, &succ, &reach);

    // Retreating edges (to a block on the depth-first stack) must be back edges, whose target
    // dominates the source; anything else is an irreducible loop.
    let mut state = vec![0u8; n]; // 0 new, 1 on stack, 2 done
    let mut back: Vec<(usize, usize)> = Vec::new();
    let mut dfs = vec![(0usize, 0usize)];
    state[0] = 1;
    while let Some(&mut (b, ref mut k)) = dfs.last_mut() {
        if *k < succ[b].len() {
            let s = succ[b][*k];
            *k += 1;
            match state[s] {
                0 => {
                    state[s] = 1;
                    dfs.push((s, 0));
                }
                1 => {
                    if !dom[b][s] {
                        return unstructured(
                            s,
                            "an irreducible loop (a cycle entered other than through one header)",
                        );
                    }
                    back.push((b, s));
                }
                _ => {}
            }
        } else {
            state[b] = 2;
            dfs.pop();
        }
    }
    // Also back edges found as cross edges to finished blocks cannot exist: a back edge's
    // target dominates its source, so it is still on the stack when the edge is seen.

    // Natural loops, one per header.
    let mut headers: Vec<usize> = back.iter().map(|&(_, h)| h).collect();
    headers.sort();
    headers.dedup();
    let mut preds = vec![Vec::new(); n];
    for b in 0..n {
        if reach[b] {
            for &s in &succ[b] {
                preds[s].push(b);
            }
        }
    }
    let preds_of = preds.clone();
    let mut loops: Vec<Loop> = Vec::new();
    for &h in &headers {
        let mut body: HashSet<usize> = HashSet::from([h]);
        let mut work: Vec<usize> = back
            .iter()
            .filter(|&&(_, t)| t == h)
            .map(|&(l, _)| l)
            .collect();
        while let Some(b) = work.pop() {
            if body.insert(b) {
                work.extend(preds[b].iter().copied());
            }
        }
        loops.push(Loop {
            header: h,
            body,
            exit: None,
            hh: 0,
            cont: 0,
            ems: 0,
        });
    }
    // Innermost first. A loop's exit must be unique. The natural loop holds only the blocks
    // that reach a back edge; the paths that leave it (a `break` through some blocks, a tail
    // that returns) are taken into the loop when they end at one exit `E` or return, are
    // dominated by the header and are entered only from the loop, as SPIR-V's loop construct
    // is every block the header dominates up to the merge block.
    let mut by_size: Vec<usize> = (0..loops.len()).collect();
    by_size.sort_by_key(|&l| loops[l].body.len());
    for &l in &by_size {
        let h = loops[l].header;
        let exits = |body: &HashSet<usize>| {
            let mut e: Vec<usize> = body
                .iter()
                .flat_map(|&b| succ[b].iter().copied())
                .filter(|s| !body.contains(s))
                .collect();
            e.sort();
            e.dedup();
            e
        };
        let ex = exits(&loops[l].body);
        if ex.len() > 1 {
            // Candidates for E: an exit the header does not dominate first (it must be E).
            // Then the exit most branches of the loop go to: every `break` may go to the
            // merge block, while a tail taken into the loop is laid out inside one arm, so
            // it must be entered from one place (issue #173: a loop with a `break` from two
            // places and a `return`).
            let mut cands = ex.clone();
            let entered = |x: usize| {
                preds_of[x]
                    .iter()
                    .filter(|p| loops[l].body.contains(p))
                    .count()
            };
            cands.sort_by_key(|&x| (dom[x][h], std::cmp::Reverse(entered(x))));
            for &e in &cands {
                let mut add: HashSet<usize> = HashSet::new();
                let mut w: Vec<usize> = ex.iter().copied().filter(|&x| x != e).collect();
                while let Some(b) = w.pop() {
                    if b != e && add.insert(b) {
                        w.extend(succ[b].iter().copied());
                    }
                }
                let body = &loops[l].body;
                let ok = add.iter().all(|&b| {
                    b != h
                        && dom[b][h]
                        && preds_of[b]
                            .iter()
                            .all(|p| body.contains(p) || add.contains(p))
                });
                if ok {
                    let outer: Vec<usize> = (0..loops.len())
                        .filter(|&g| g != l && loops[g].body.contains(&h))
                        .collect();
                    for g in outer.into_iter().chain([l]) {
                        loops[g].body.extend(add.iter().copied());
                    }
                    break;
                }
            }
        }
        let ex = exits(&loops[l].body);
        if ex.len() > 1 {
            return unstructured(
                h,
                format!(
                    "a loop with {} exits (^{} and ^{}); only one is supported",
                    ex.len(),
                    f.blocks[ex[0]].label,
                    f.blocks[ex[1]].label
                ),
            );
        }
        loops[l].exit = ex.first().copied();
    }
    let inner: Vec<Option<usize>> = (0..n)
        .map(|b| {
            (0..loops.len())
                .filter(|&l| loops[l].body.contains(&b))
                .min_by_key(|&l| loops[l].body.len())
        })
        .collect();
    // Loop bodies must nest: two loops either are disjoint or one contains the other.
    for a in 0..loops.len() {
        for c in 0..loops.len() {
            let (x, y) = (&loops[a].body, &loops[c].body);
            if a != c && !x.is_disjoint(y) && !x.is_subset(y) && !y.is_subset(x) {
                return unstructured(loops[a].header, "two loops that overlap without nesting");
            }
        }
    }

    let mut st = St {
        f,
        succ,
        dom,
        header_of: loops
            .iter()
            .enumerate()
            .map(|(i, l)| (l.header, i))
            .collect(),
        loops,
        inner,
        blocks: Vec::new(),
        order: Vec::new(),
        content: vec![None; n],
        done: vec![false; n],
        pdoms: HashMap::new(),
    };
    for b in 0..n {
        if reach[b] {
            st.content[b] = Some(st.new_block(Some(b)));
        }
    }
    for l in 0..st.loops.len() {
        st.loops[l].hh = st.new_block(None);
        st.loops[l].cont = st.new_block(None);
        st.loops[l].ems = st.new_block(None);
    }
    let ctx = Ctx {
        level: None,
        stop: None,
        sels: Vec::new(),
        loops: Vec::new(),
        entry: 0,
    };
    st.region(0, &ctx)?;
    Ok(Structured {
        blocks: st.blocks,
        order: st.order,
        content: st.content,
    })
}

impl St<'_> {
    fn new_block(&mut self, ir: Option<usize>) -> SId {
        self.blocks.push(SBlock {
            ir,
            merge: SMerge::None,
            term: STerm::Unreachable,
            sels: Vec::new(),
            loops: Vec::new(),
            exits: Vec::new(),
            returns: false,
        });
        self.blocks.len() - 1
    }

    /// Whether `b` is a node of the graph of loop level `level`: a block whose innermost
    /// loop is `level`, or the header of a loop directly inside it.
    fn in_level(&self, level: Option<usize>, b: usize) -> bool {
        match self.inner[b] {
            l if l == level => true,
            Some(l) => self.loops[l].header == b && self.parent(l) == level,
            None => false,
        }
    }

    fn parent(&self, l: usize) -> Option<usize> {
        let h = self.loops[l].header;
        (0..self.loops.len())
            .filter(|&g| g != l && self.loops[g].body.contains(&h))
            .min_by_key(|&g| self.loops[g].body.len())
    }

    fn child_loop(&self, level: Option<usize>, b: usize) -> Option<usize> {
        self.header_of
            .get(&b)
            .copied()
            .filter(|&l| Some(l) != level)
    }

    /// Successors of `b` in the graph of loop level `level` (a nested loop is one node whose
    /// successor is its exit).
    fn level_succ(&self, level: Option<usize>, b: usize) -> R<Vec<PNode>> {
        let raw: Vec<usize> = match self.child_loop(level, b) {
            Some(l) => match self.loops[l].exit {
                Some(e) => vec![e],
                None => return Ok(vec![PNode::Exit]),
            },
            None => self.succ[b].clone(),
        };
        if raw.is_empty() {
            return Ok(vec![PNode::Exit]);
        }
        raw.into_iter()
            .map(|s| match level {
                Some(l) if s == self.loops[l].header => Ok(PNode::Cont),
                Some(l) if !self.loops[l].body.contains(&s) => Ok(PNode::Brk),
                _ if self.in_level(level, s) => Ok(PNode::Block(s)),
                _ => unstructured(s, "a branch into the middle of a loop"),
            })
            .collect()
    }

    /// The immediate post-dominator of `b` in its level's graph; `None` when `b` reaches no
    /// exit (an endless loop) or only the function's exit is common to all paths.
    fn ipdom(&mut self, level: Option<usize>, b: usize) -> R<Option<PNode>> {
        if !self.pdoms.contains_key(&level) {
            let nodes: Vec<usize> = (0..self.f.blocks.len())
                .filter(|&x| self.content[x].is_some() && self.in_level(level, x))
                .collect();
            // Index: blocks, then Cont, Brk, Exit.
            let k = nodes.len();
            let pos: HashMap<usize, usize> =
                nodes.iter().enumerate().map(|(i, &x)| (x, i)).collect();
            let key = |p: PNode| match p {
                PNode::Block(x) => pos[&x],
                PNode::Cont => k,
                PNode::Brk => k + 1,
                PNode::Exit => k + 2,
            };
            let m = k + 3;
            let mut succ: Vec<Vec<usize>> = Vec::with_capacity(m);
            for &x in &nodes {
                succ.push(
                    self.level_succ(level, x)?
                        .into_iter()
                        .map(key)
                        .collect::<Vec<_>>(),
                );
            }
            succ.push(vec![k + 2]);
            succ.push(vec![k + 2]);
            succ.push(vec![]);
            let mut pd: Vec<Vec<bool>> = (0..m)
                .map(|i| {
                    if i == k + 2 {
                        (0..m).map(|j| j == i).collect()
                    } else {
                        vec![true; m]
                    }
                })
                .collect();
            let mut changed = true;
            while changed {
                changed = false;
                for i in 0..m - 1 {
                    let mut new = vec![true; m];
                    for &s in &succ[i] {
                        for j in 0..m {
                            new[j] &= pd[s][j];
                        }
                    }
                    new[i] = true;
                    if new != pd[i] {
                        pd[i] = new;
                        changed = true;
                    }
                }
            }
            let unkey = |j: usize| {
                if j < k {
                    PNode::Block(nodes[j])
                } else if j == k {
                    PNode::Cont
                } else if j == k + 1 {
                    PNode::Brk
                } else {
                    PNode::Exit
                }
            };
            let mut res = HashMap::new();
            for (i, &x) in nodes.iter().enumerate() {
                // Reaches no exit: every set stayed full.
                if pd[i].iter().all(|&v| v) {
                    res.insert(x, None);
                    continue;
                }
                let strict: Vec<usize> = (0..m).filter(|&j| j != i && pd[i][j]).collect();
                let cnt = strict.len();
                let ip = strict
                    .into_iter()
                    .find(|&j| pd[j].iter().filter(|&&v| v).count() == cnt)
                    .map(unkey);
                res.insert(x, ip.filter(|p| *p != PNode::Exit));
            }
            self.pdoms.insert(level, res);
        }
        Ok(self.pdoms[&level][&b])
    }

    /// Whether `to` is reachable from `from` in the level graph.
    fn reaches(&self, level: Option<usize>, from: usize, to: usize) -> R<bool> {
        let mut seen = HashSet::new();
        let mut w = vec![from];
        while let Some(b) = w.pop() {
            if b == to {
                return Ok(true);
            }
            if seen.insert(b) {
                for s in self.level_succ(level, b)? {
                    if let PNode::Block(x) = s {
                        w.push(x);
                    }
                }
            }
        }
        Ok(false)
    }

    /// The SPIR-V block a branch to IR block `t` takes in `ctx`, whether it ends the region,
    /// and the loop it leaves or restarts.
    fn resolve(&self, t: usize, ctx: &Ctx) -> (SId, bool, Option<usize>) {
        if let Some((s, l)) = ctx.stop
            && s == t
        {
            return (l, true, None);
        }
        if let Some(l) = ctx.level {
            let lp = &self.loops[l];
            if t == lp.header {
                return (lp.cont, true, Some(lp.header));
            }
            if Some(t) == lp.exit {
                return (lp.ems, true, Some(lp.header));
            }
        }
        if let Some(&l) = self.header_of.get(&t) {
            return (self.loops[l].hh, false, None);
        }
        (self.content[t].expect("reachable"), false, None)
    }

    fn region(&mut self, entry: usize, ctx: &Ctx) -> R<()> {
        let mut cur = entry;
        loop {
            if !self.dom[cur][ctx.entry] {
                return unstructured(cur, "a join of two constructs that do not nest");
            }
            if self.done[cur] {
                return unstructured(cur, "a block reached from two constructs");
            }
            if let Some(l) = self.child_loop(ctx.level, cur) {
                cur = match self.emit_loop(l, ctx)? {
                    Some(next) => next,
                    None => return Ok(()),
                };
                continue;
            }
            self.done[cur] = true;
            let me = self.content[cur].expect("reachable");
            self.order.push(me);
            self.blocks[me].sels = ctx.sels.clone();
            self.blocks[me].loops = ctx.loops.clone();
            let targets: Vec<usize> = self.succ[cur].clone();
            let cond = match &self.f.blocks[cur].term {
                Term::CondBr(c, ..) if targets.len() == 2 => Some(c.clone()),
                _ => None,
            };
            match (targets.as_slice(), cond) {
                ([], _) => {
                    self.blocks[me].term = STerm::Ret;
                    self.blocks[me].returns = true;
                    self.blocks[me].exits = ctx.loops.clone();
                    return Ok(());
                }
                ([t], _) => {
                    let (lbl, special, ex) = self.resolve(*t, ctx);
                    self.blocks[me].term = STerm::Br(lbl);
                    self.blocks[me].exits.extend(ex);
                    if special {
                        return Ok(());
                    }
                    cur = *t;
                }
                ([t, e], Some(c)) => match self.selection(cur, me, c, *t, *e, ctx)? {
                    Some(next) => cur = next,
                    None => return Ok(()),
                },
                _ => unreachable!("at most two successors"),
            }
        }
    }

    /// Emits the loop `l` entered in `ctx`; gives the block to continue with after it.
    fn emit_loop(&mut self, l: usize, ctx: &Ctx) -> R<Option<usize>> {
        let (h, hh, cont, ems, exit) = {
            let lp = &self.loops[l];
            (lp.header, lp.hh, lp.cont, lp.ems, lp.exit)
        };
        let mut inner_loops = ctx.loops.clone();
        inner_loops.push(h);
        self.order.push(hh);
        self.blocks[hh].merge = SMerge::Loop(ems, cont);
        self.blocks[hh].term = STerm::Br(self.content[h].expect("reachable"));
        self.blocks[hh].sels = ctx.sels.clone();
        self.blocks[hh].loops = inner_loops.clone();
        let body = Ctx {
            level: Some(l),
            stop: None,
            sels: ctx.sels.clone(),
            loops: inner_loops.clone(),
            entry: h,
        };
        self.region(h, &body)?;
        self.order.push(cont);
        self.blocks[cont].term = STerm::Br(hh);
        self.blocks[cont].sels = ctx.sels.clone();
        self.blocks[cont].loops = inner_loops;
        self.order.push(ems);
        self.blocks[ems].sels = ctx.sels.clone();
        self.blocks[ems].loops = ctx.loops.clone();
        match exit {
            None => {
                self.blocks[ems].term = STerm::Unreachable;
                Ok(None)
            }
            Some(e) => {
                let (lbl, special, ex) = self.resolve(e, ctx);
                self.blocks[ems].term = STerm::Br(lbl);
                self.blocks[ems].exits.extend(ex);
                Ok(if special { None } else { Some(e) })
            }
        }
    }

    /// Emits the conditional branch of IR block `cur` (SPIR-V block `me`) and its arms; gives
    /// the block to continue with after the selection's merge.
    fn selection(
        &mut self,
        cur: usize,
        me: SId,
        cond: String,
        t: usize,
        e: usize,
        ctx: &Ctx,
    ) -> R<Option<usize>> {
        let level = ctx.level;
        let p = self.ipdom(level, cur)?;
        let loop_info = level.map(|l| (self.loops[l].header, self.loops[l].exit));
        // The IR block where the arms end, if they end at one: a block, or the loop's
        // continue (its header) or break (its exit).
        let merge_at: Option<usize> = match p {
            Some(PNode::Block(x)) => Some(x),
            Some(PNode::Cont) => loop_info.map(|(h, _)| h),
            Some(PNode::Brk) => loop_info.and_then(|(_, x)| x),
            _ => None,
        };
        let stop_node = ctx.stop.map(|s| s.0);
        let mut arm_sels = ctx.sels.clone();
        arm_sels.push(me);
        // Case 1: no common block after the arms. When one target is already a loop's merge
        // or continue target (a `break` or `continue`), no selection merge is needed
        // (section 2.11); the other arm holds the rest.
        if merge_at.is_none() {
            let (lt, st, xt) = self.resolve(t, ctx);
            let (le, se, xe) = self.resolve(e, ctx);
            if st || se {
                self.blocks[me].term = STerm::Cond(cond, lt, le);
                self.blocks[me].exits.extend(xt.into_iter().chain(xe));
                let arm = Ctx {
                    level,
                    stop: ctx.stop,
                    sels: arm_sels,
                    loops: ctx.loops.clone(),
                    entry: 0,
                };
                for (x, special) in [(t, st), (e, se)] {
                    if !special {
                        self.arm(cur, x, &arm)?;
                    }
                }
                return Ok(None);
            }
        }
        // Case 2: the arms do not all end at one block, because some path returns, but the
        // paths that do not return meet at one join (issue #173: `if a { } else { if b {
        // return } }`). The join is the merge; the returning path ends inside its arm.
        let merge_at = match merge_at {
            None => self.join_after(cur, ctx),
            m => m,
        };
        let ms = self.new_block(None);
        // Where the arms end, and what the merge block does next.
        let (arm_stop, next) = match merge_at {
            Some(x) if Some(x) != stop_node => {
                let (lbl, special, ex) = self.resolve(x, ctx);
                self.blocks[ms].term = STerm::Br(lbl);
                self.blocks[ms].exits.extend(ex);
                (Some((x, ms)), if special { None } else { Some(x) })
            }
            Some(x) => {
                self.blocks[ms].term = STerm::Br(ctx.stop.expect("stop").1);
                (Some((x, ms)), None)
            }
            None => match ctx.stop {
                Some((s, lbl)) if self.reaches(level, cur, s)? => {
                    self.blocks[ms].term = STerm::Br(lbl);
                    (Some((s, ms)), None)
                }
                _ => {
                    self.blocks[ms].term = STerm::Unreachable;
                    (None, None)
                }
            },
        };
        let arm = Ctx {
            level,
            stop: arm_stop,
            sels: arm_sels,
            loops: ctx.loops.clone(),
            entry: 0,
        };
        let (lt, st, xt) = self.resolve(t, &arm);
        let (le, se, xe) = self.resolve(e, &arm);
        if lt == le {
            return unstructured(cur, "a conditional branch whose targets meet at once");
        }
        self.blocks[me].merge = SMerge::Sel(ms);
        self.blocks[me].term = STerm::Cond(cond, lt, le);
        self.blocks[me].exits.extend(xt.into_iter().chain(xe));
        for (x, special) in [(t, st), (e, se)] {
            if !special {
                self.arm(cur, x, &arm)?;
            }
        }
        self.order.push(ms);
        self.blocks[ms].sels = ctx.sels.clone();
        self.blocks[ms].loops = ctx.loops.clone();
        Ok(next)
    }

    /// The one block where the paths from the conditional branch in `cur` that do not return
    /// meet: a block of this loop level that `cur` immediately dominates and that is entered
    /// from two places. `None` when there is none or more than one, and for the blocks a
    /// branch reaches specially in `ctx` (the region's end, the loop's header and exit).
    fn join_after(&self, cur: usize, ctx: &Ctx) -> Option<usize> {
        let n = self.f.blocks.len();
        let level = ctx.level;
        let special = |x: usize| {
            ctx.stop.is_some_and(|s| s.0 == x)
                || level.is_some_and(|l| self.loops[l].header == x || self.loops[l].exit == Some(x))
        };
        let mut joins = (0..n).filter(|&x| {
            x != cur
                && self.content[x].is_some()
                && self.in_level(level, x)
                && !special(x)
                // `cur` is the immediate dominator: it dominates `x`, and every other strict
                // dominator of `x` dominates `cur`.
                && self.dom[x][cur]
                && (0..n).all(|d| d == x || !self.dom[x][d] || self.dom[cur][d])
                // Entered from two places, back edges aside.
                && (0..n)
                    .filter(|&p| {
                        self.content[p].is_some()
                            && self.succ[p].contains(&x)
                            && !self.dom[p][x]
                    })
                    .count()
                    >= 2
        });
        let first = joins.next()?;
        joins.next().is_none().then_some(first)
    }

    /// Emits one arm starting at `x`, a successor of `cur`.
    fn arm(&mut self, cur: usize, x: usize, arm: &Ctx) -> R<()> {
        if !self.dom[x][cur] {
            return unstructured(x, "a block entered from two constructs");
        }
        let ctx = Ctx {
            level: arm.level,
            stop: arm.stop,
            sels: arm.sels.clone(),
            loops: arm.loops.clone(),
            entry: x,
        };
        self.region(x, &ctx)
    }
}
