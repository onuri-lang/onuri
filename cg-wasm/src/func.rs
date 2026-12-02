//! Function bodies: a builder that type-checks every instruction as it is
//! added, using the validation algorithm of the core spec (appendix A.3,
//! "Validation Algorithm"): an operand stack of known or unknown types and
//! a stack of control frames. A sequence that would make the module invalid
//! is rejected at the call that adds it, and the builder is left unchanged,
//! so an invalid body cannot be built silently.

use crate::instr::Instr;
use crate::module::{FuncIdx, GlobalIdx, LocalIdx, Module, limits};
use crate::types::{BlockType, FuncType, RefType, ValType};
use crate::{Error, Feature, leb128};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameKind {
    Func,
    Block,
    Loop,
    If,
    Else,
}

#[derive(Clone, Debug)]
struct Frame {
    kind: FrameKind,
    end: Vec<ValType>,
    height: usize,
    unreachable: bool,
    id: u64,
}

impl Frame {
    /// The types a branch to this frame carries: none for a loop (its start
    /// types; block parameters are not emitted), the results otherwise.
    fn label_types(&self) -> Vec<ValType> {
        if self.kind == FrameKind::Loop {
            vec![]
        } else {
            self.end.clone()
        }
    }
}

/// A branch target: an open `block`, `loop` or `if`. Using a label after
/// its construct has ended is an error, not a branch to whatever frame now
/// sits at that depth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Label {
    builder: u64,
    index: usize,
    id: u64,
}

/// Each builder gets a nonce, so a label from another builder is rejected.
static NEXT_BUILDER: AtomicU64 = AtomicU64::new(1);

/// A finished, valid function body, ready for [`Module::set_body`].
#[derive(Clone, Debug)]
pub struct Body {
    pub(crate) module: u64,
    pub(crate) func: FuncIdx,
    pub(crate) locals: Vec<ValType>,
    pub(crate) code: Vec<u8>,
    pub(crate) refs: BTreeSet<u32>,
    pub(crate) uses_data_count: bool,
    pub(crate) features: BTreeSet<Feature>,
}

impl Body {
    /// The encoded instructions, including the final `end`.
    pub fn code(&self) -> &[u8] {
        &self.code
    }
}

/// Builds the body of one defined function. Get one from [`Module::func`].
pub struct FuncBuilder<'m> {
    m: &'m Module,
    func: FuncIdx,
    ty: FuncType,
    locals: Vec<ValType>,
    code: Vec<u8>,
    vals: Vec<Option<ValType>>,
    ctrls: Vec<Frame>,
    next_id: u64,
    nonce: u64,
    count: usize,
    refs: BTreeSet<u32>,
    uses_data_count: bool,
    features: BTreeSet<Feature>,
}

type Check<T> = Result<T, String>;

impl<'m> FuncBuilder<'m> {
    pub(crate) fn new(m: &'m Module, func: FuncIdx, ty: FuncType) -> FuncBuilder<'m> {
        let frame = Frame {
            kind: FrameKind::Func,
            end: ty.results.clone(),
            height: 0,
            unreachable: false,
            id: 0,
        };
        FuncBuilder {
            m,
            func,
            locals: ty.params.clone(),
            ty,
            code: Vec::new(),
            vals: Vec::new(),
            ctrls: vec![frame],
            next_id: 1,
            nonce: NEXT_BUILDER.fetch_add(1, Ordering::Relaxed),
            count: 0,
            refs: BTreeSet::new(),
            uses_data_count: false,
            features: BTreeSet::new(),
        }
    }

    /// Parameter `i` as a local.
    pub fn param(&self, i: u32) -> LocalIdx {
        assert!((i as usize) < self.ty.params.len(), "no parameter {i}");
        LocalIdx(i)
    }

    /// Declares a new local of type `t` (zero-initialized; `null` for a
    /// reference).
    pub fn local(&mut self, t: ValType) -> LocalIdx {
        self.locals.push(t);
        if !t.is_num() {
            self.features.insert(Feature::ReferenceTypes);
        }
        LocalIdx(self.locals.len() as u32 - 1)
    }

    /// The type stack as the validator sees it, innermost frame only
    /// (`None` is an unknown type after `unreachable`, `br` or `return`).
    pub fn stack(&self) -> &[Option<ValType>] {
        let h = self.ctrls.last().map_or(0, |f| f.height);
        &self.vals[h..]
    }

    /// Adds one instruction after checking it. On error nothing changes.
    /// `block`, `loop` and `if` are better added with [`Self::block`],
    /// [`Self::loop_`] and [`Self::if_`], which return a [`Label`].
    pub fn op(&mut self, i: Instr) -> Result<(), Error> {
        let saved_vals = self.vals.clone();
        let saved_ctrls = self.ctrls.clone();
        let saved_features = self.features.clone();
        let saved_refs = self.refs.clone();
        let saved_data_count = self.uses_data_count;
        match self.check(&i) {
            Ok(()) => {
                i.encode(&mut self.code);
                let f = i.feature();
                if f != Feature::Mvp {
                    self.features.insert(f);
                }
                // table.init/table.copy on a table other than 0 need both
                if matches!(i, Instr::TableInit { .. } | Instr::TableCopy { .. }) {
                    self.features.insert(Feature::BulkMemory);
                }
                self.count += 1;
                Ok(())
            }
            Err(msg) => {
                self.vals = saved_vals;
                self.ctrls = saved_ctrls;
                self.features = saved_features;
                self.refs = saved_refs;
                self.uses_data_count = saved_data_count;
                Err(Error::new(format!(
                    "function {}, instruction {} ({:?}): {msg}",
                    self.func.0, self.count, i
                )))
            }
        }
    }

    /// Adds several instructions; stops at the first error.
    pub fn ops(&mut self, is: impl IntoIterator<Item = Instr>) -> Result<(), Error> {
        for i in is {
            self.op(i)?;
        }
        Ok(())
    }

    fn open(&mut self, i: Instr) -> Result<Label, Error> {
        self.op(i)?;
        let index = self.ctrls.len() - 1;
        Ok(Label {
            builder: self.nonce,
            index,
            id: self.ctrls[index].id,
        })
    }

    pub fn block(&mut self, bt: BlockType) -> Result<Label, Error> {
        self.open(Instr::Block(bt))
    }

    pub fn loop_(&mut self, bt: BlockType) -> Result<Label, Error> {
        self.open(Instr::Loop(bt))
    }

    /// `if`: pops the `i32` condition. The label stays valid through `else`.
    pub fn if_(&mut self, bt: BlockType) -> Result<Label, Error> {
        self.open(Instr::If(bt))
    }

    pub fn else_(&mut self) -> Result<(), Error> {
        self.op(Instr::Else)
    }

    pub fn end(&mut self) -> Result<(), Error> {
        self.op(Instr::End)
    }

    fn depth(&self, l: Label) -> Result<u32, Error> {
        if l.builder != self.nonce {
            return Err(Error::new(format!(
                "function {}, instruction {}: a label from another function builder",
                self.func.0, self.count
            )));
        }
        match self.ctrls.get(l.index) {
            Some(f) if f.id == l.id && l.index > 0 => Ok((self.ctrls.len() - 1 - l.index) as u32),
            _ => Err(Error::new(format!(
                "function {}, instruction {}: branch to a label whose construct has ended",
                self.func.0, self.count
            ))),
        }
    }

    pub fn br(&mut self, l: Label) -> Result<(), Error> {
        let d = self.depth(l)?;
        self.op(Instr::Br(d))
    }

    pub fn br_if(&mut self, l: Label) -> Result<(), Error> {
        let d = self.depth(l)?;
        self.op(Instr::BrIf(d))
    }

    pub fn br_table(&mut self, targets: &[Label], default: Label) -> Result<(), Error> {
        let ls = targets
            .iter()
            .map(|&l| self.depth(l))
            .collect::<Result<Vec<_>, _>>()?;
        let d = self.depth(default)?;
        self.op(Instr::BrTable(ls, d))
    }

    pub fn call(&mut self, f: FuncIdx) -> Result<(), Error> {
        self.op(Instr::Call(f.0))
    }

    pub fn local_get(&mut self, l: LocalIdx) -> Result<(), Error> {
        self.op(Instr::LocalGet(l.0))
    }

    pub fn local_set(&mut self, l: LocalIdx) -> Result<(), Error> {
        self.op(Instr::LocalSet(l.0))
    }

    pub fn local_tee(&mut self, l: LocalIdx) -> Result<(), Error> {
        self.op(Instr::LocalTee(l.0))
    }

    pub fn global_get(&mut self, g: GlobalIdx) -> Result<(), Error> {
        self.op(Instr::GlobalGet(g.0))
    }

    pub fn global_set(&mut self, g: GlobalIdx) -> Result<(), Error> {
        self.op(Instr::GlobalSet(g.0))
    }

    /// Ends the function: checks that every construct is closed and that the
    /// stack holds exactly the results, then emits the final `end`.
    pub fn finish(mut self) -> Result<Body, Error> {
        if self.ctrls.len() != 1 {
            return Err(Error::new(format!(
                "function {}: {} block(s) not ended",
                self.func.0,
                self.ctrls.len() - 1
            )));
        }
        let end = self.ctrls[0].end.clone();
        self.pop_vals(&end)
            .and_then(|_| self.expect_height())
            .map_err(|msg| Error::new(format!("function {}, at the end: {msg}", self.func.0)))?;
        self.code.push(0x0b);
        if self.locals.len() > limits::LOCALS {
            return Err(Error::new(format!(
                "function {}: {} locals (parameters included) exceed V8's {} (W10)",
                self.func.0,
                self.locals.len(),
                limits::LOCALS
            )));
        }
        if self.code.len() > limits::BODY_BYTES {
            return Err(Error::new(format!(
                "function {}: a body of {} bytes exceeds V8's {} (W10)",
                self.func.0,
                self.code.len(),
                limits::BODY_BYTES
            )));
        }
        if self
            .ty
            .params
            .iter()
            .chain(&self.ty.results)
            .any(|t| !t.is_num())
        {
            self.features.insert(Feature::ReferenceTypes);
        }
        let n_params = self.ty.params.len();
        Ok(Body {
            module: self.m.id(),
            func: self.func,
            locals: self.locals.split_off(n_params),
            code: self.code,
            refs: self.refs,
            uses_data_count: self.uses_data_count,
            features: self.features,
        })
    }

    // ---- the validation algorithm ----

    fn frame(&self) -> &Frame {
        self.ctrls
            .last()
            .expect("the function frame is always open")
    }

    fn push(&mut self, t: ValType) {
        self.vals.push(Some(t));
    }

    fn pop(&mut self) -> Check<Option<ValType>> {
        let f = self.frame();
        if self.vals.len() == f.height {
            if f.unreachable {
                return Ok(None);
            }
            return Err("the operand stack is empty".into());
        }
        Ok(self.vals.pop().expect("checked above"))
    }

    fn pop_expect(&mut self, want: ValType) -> Check<Option<ValType>> {
        match self.pop()? {
            Some(t) if t != want => Err(format!("expected {want}, found {t}")),
            None => Ok(Some(want)),
            got => Ok(got),
        }
    }

    fn pop_vals(&mut self, ts: &[ValType]) -> Check<()> {
        for &t in ts.iter().rev() {
            self.pop_expect(t)?;
        }
        Ok(())
    }

    fn push_vals(&mut self, ts: &[ValType]) {
        for &t in ts {
            self.push(t);
        }
    }

    fn pop_ref(&mut self) -> Check<()> {
        match self.pop()? {
            Some(ValType::Ref(_)) | None => Ok(()),
            Some(t) => Err(format!("expected a reference, found {t}")),
        }
    }

    fn expect_height(&self) -> Check<()> {
        let f = self.frame();
        if self.vals.len() != f.height {
            let extra: Vec<String> = self.vals[f.height..]
                .iter()
                .map(|t| t.map_or("?".into(), |t| t.to_string()))
                .collect();
            return Err(format!(
                "values left on the stack at the end of the block: [{}]",
                extra.join(" ")
            ));
        }
        Ok(())
    }

    fn push_ctrl(&mut self, kind: FrameKind, end: Vec<ValType>) {
        let id = self.next_id;
        self.next_id += 1;
        self.ctrls.push(Frame {
            kind,
            end,
            height: self.vals.len(),
            unreachable: false,
            id,
        });
    }

    fn pop_ctrl(&mut self) -> Check<Frame> {
        let end = self.frame().end.clone();
        self.pop_vals(&end)?;
        self.expect_height()?;
        Ok(self.ctrls.pop().expect("checked by the caller"))
    }

    fn set_unreachable(&mut self) {
        let h = self.frame().height;
        self.vals.truncate(h);
        self.ctrls.last_mut().expect("open").unreachable = true;
    }

    fn label(&self, depth: u32) -> Check<Vec<ValType>> {
        let n = self.ctrls.len();
        if depth as usize >= n {
            return Err(format!("branch depth {depth} but only {n} labels are open"));
        }
        Ok(self.ctrls[n - 1 - depth as usize].label_types())
    }

    fn block_results(&mut self, bt: BlockType) -> Check<Vec<ValType>> {
        if let BlockType::Value(ValType::Ref(_)) = bt {
            self.features.insert(Feature::ReferenceTypes);
        }
        Ok(bt.results())
    }

    fn table(&self, x: u32) -> Check<RefType> {
        self.m
            .table_type(x)
            .map(|t| t.elem)
            .ok_or_else(|| format!("no table {x}"))
    }

    fn memory(&self) -> Check<()> {
        if self.m.has_memory() {
            Ok(())
        } else {
            Err("the module has no memory".into())
        }
    }

    fn check(&mut self, i: &Instr) -> Check<()> {
        use Instr::*;
        use ValType::{F32, F64, I32, I64};
        match i {
            Unreachable => self.set_unreachable(),
            Nop => {}
            Block(bt) => {
                let r = self.block_results(*bt)?;
                self.push_ctrl(FrameKind::Block, r);
            }
            Loop(bt) => {
                let r = self.block_results(*bt)?;
                self.push_ctrl(FrameKind::Loop, r);
            }
            If(bt) => {
                let r = self.block_results(*bt)?;
                self.pop_expect(I32)?;
                self.push_ctrl(FrameKind::If, r);
            }
            Else => {
                if self.frame().kind != FrameKind::If {
                    return Err("`else` without an open `if`".into());
                }
                let f = self.pop_ctrl()?;
                // the `else` arm reuses the same label
                self.ctrls.push(Frame {
                    kind: FrameKind::Else,
                    end: f.end,
                    height: self.vals.len(),
                    unreachable: false,
                    id: f.id,
                });
            }
            End => {
                if self.ctrls.len() == 1 {
                    return Err("`end` of the function body: call `finish` instead".into());
                }
                let kind = self.frame().kind;
                if kind == FrameKind::If && !self.frame().end.is_empty() {
                    return Err("an `if` with a result needs an `else`".into());
                }
                let f = self.pop_ctrl()?;
                self.push_vals(&f.end);
            }
            Br(l) => {
                let ts = self.label(*l)?;
                self.pop_vals(&ts)?;
                self.set_unreachable();
            }
            BrIf(l) => {
                self.pop_expect(I32)?;
                let ts = self.label(*l)?;
                self.pop_vals(&ts)?;
                self.push_vals(&ts);
            }
            BrTable(ls, d) => {
                if ls.len() > limits::BR_TABLE_TARGETS {
                    return Err(format!(
                        "br_table with {} targets exceeds V8's {} (W10)",
                        ls.len(),
                        limits::BR_TABLE_TARGETS
                    ));
                }
                self.pop_expect(I32)?;
                let def = self.label(*d)?;
                for l in ls {
                    let ts = self.label(*l)?;
                    if ts.len() != def.len() {
                        return Err(format!(
                            "br_table target {l} carries {} value(s), the default {}",
                            ts.len(),
                            def.len()
                        ));
                    }
                    let saved = self.vals.clone();
                    self.pop_vals(&ts)?;
                    self.vals = saved;
                }
                self.pop_vals(&def)?;
                self.set_unreachable();
            }
            Return => {
                let ts = self.ctrls[0].end.clone();
                self.pop_vals(&ts)?;
                self.set_unreachable();
            }
            Call(f) => {
                let ty = self
                    .m
                    .func_type(FuncIdx(*f))
                    .ok_or_else(|| format!("no function {f}"))?
                    .clone();
                self.pop_vals(&ty.params)?;
                self.push_vals(&ty.results);
            }
            CallIndirect { ty, table } => {
                if self.table(*table)? != RefType::FuncRef {
                    return Err(format!(
                        "call_indirect through table {table}, which is not funcref"
                    ));
                }
                let ft = self
                    .m
                    .types()
                    .get(*ty as usize)
                    .ok_or_else(|| format!("no type {ty}"))?
                    .clone();
                self.pop_expect(I32)?;
                self.pop_vals(&ft.params)?;
                self.push_vals(&ft.results);
            }
            RefNull(t) => self.push(ValType::Ref(*t)),
            RefIsNull => {
                self.pop_ref()?;
                self.push(I32);
            }
            RefFunc(f) => {
                if self.m.func_type(FuncIdx(*f)).is_none() {
                    return Err(format!("no function {f}"));
                }
                self.refs.insert(*f);
                self.push(ValType::FUNCREF);
            }
            Drop => {
                self.pop()?;
            }
            Select(None) => {
                self.pop_expect(I32)?;
                let t1 = self.pop()?;
                let t2 = self.pop()?;
                for t in [t1, t2].into_iter().flatten() {
                    if !t.is_num() {
                        return Err(format!("untyped `select` on {t}: use `select {t}`"));
                    }
                }
                match (t1, t2) {
                    (Some(a), Some(b)) if a != b => {
                        return Err(format!("`select` operands differ: {b} and {a}"));
                    }
                    _ => {}
                }
                self.vals.push(t1.or(t2));
            }
            Select(Some(t)) => {
                self.pop_expect(I32)?;
                self.pop_expect(*t)?;
                self.pop_expect(*t)?;
                self.push(*t);
            }
            LocalGet(x) => {
                let t = self.local_type(*x)?;
                self.push(t);
            }
            LocalSet(x) => {
                let t = self.local_type(*x)?;
                self.pop_expect(t)?;
            }
            LocalTee(x) => {
                let t = self.local_type(*x)?;
                self.pop_expect(t)?;
                self.push(t);
            }
            GlobalGet(x) => {
                let g = self
                    .m
                    .global_type(*x)
                    .ok_or_else(|| format!("no global {x}"))?;
                self.push(g.val);
            }
            GlobalSet(x) => {
                let g = self
                    .m
                    .global_type(*x)
                    .ok_or_else(|| format!("no global {x}"))?;
                if !g.mutable {
                    return Err(format!("global {x} is immutable"));
                }
                self.pop_expect(g.val)?;
            }
            TableGet(x) => {
                let t = self.table(*x)?;
                self.pop_expect(I32)?;
                self.push(ValType::Ref(t));
            }
            TableSet(x) => {
                let t = self.table(*x)?;
                self.pop_expect(ValType::Ref(t))?;
                self.pop_expect(I32)?;
            }
            TableSize(x) => {
                self.table(*x)?;
                self.push(I32);
            }
            TableGrow(x) => {
                let t = self.table(*x)?;
                self.pop_expect(I32)?;
                self.pop_expect(ValType::Ref(t))?;
                self.push(I32);
            }
            TableFill(x) => {
                let t = self.table(*x)?;
                self.pop_expect(I32)?;
                self.pop_expect(ValType::Ref(t))?;
                self.pop_expect(I32)?;
            }
            TableCopy { dst, src } => {
                let (d, s) = (self.table(*dst)?, self.table(*src)?);
                if d != s {
                    return Err(format!(
                        "table.copy from {s:?} table {src} to {d:?} table {dst}"
                    ));
                }
                self.pop_vals(&[I32, I32, I32])?;
            }
            TableInit { elem, table } => {
                let t = self.table(*table)?;
                if *elem as usize >= self.m.elem_count() {
                    return Err(format!("no element segment {elem}"));
                }
                if t != RefType::FuncRef {
                    return Err(format!(
                        "table.init of funcref elements into {t:?} table {table}"
                    ));
                }
                self.pop_vals(&[I32, I32, I32])?;
            }
            ElemDrop(x) => {
                if *x as usize >= self.m.elem_count() {
                    return Err(format!("no element segment {x}"));
                }
            }
            Load(op, m) => {
                self.memory()?;
                if m.align > op.natural_align() {
                    return Err(format!(
                        "alignment 2^{} exceeds the natural 2^{}",
                        m.align,
                        op.natural_align()
                    ));
                }
                self.pop_expect(I32)?;
                self.push(op.result());
            }
            Store(op, m) => {
                self.memory()?;
                if m.align > op.natural_align() {
                    return Err(format!(
                        "alignment 2^{} exceeds the natural 2^{}",
                        m.align,
                        op.natural_align()
                    ));
                }
                self.pop_expect(op.operand())?;
                self.pop_expect(I32)?;
            }
            MemorySize => {
                self.memory()?;
                self.push(I32);
            }
            MemoryGrow => {
                self.memory()?;
                self.pop_expect(I32)?;
                self.push(I32);
            }
            MemoryInit(x) => {
                self.memory()?;
                if *x as usize >= self.m.data_count() {
                    return Err(format!("no data segment {x}"));
                }
                self.pop_vals(&[I32, I32, I32])?;
                self.uses_data_count = true;
            }
            DataDrop(x) => {
                if *x as usize >= self.m.data_count() {
                    return Err(format!("no data segment {x}"));
                }
                self.uses_data_count = true;
            }
            MemoryCopy | MemoryFill => {
                self.memory()?;
                self.pop_vals(&[I32, I32, I32])?;
            }
            I32Const(_) => self.push(I32),
            I64Const(_) => self.push(I64),
            F32Const(_) => self.push(F32),
            F64Const(_) => self.push(F64),
            Num(op) => {
                self.pop_vals(op.params())?;
                self.push(op.result());
            }
        }
        Ok(())
    }

    fn local_type(&self, x: u32) -> Check<ValType> {
        self.locals
            .get(x as usize)
            .copied()
            .ok_or_else(|| format!("no local {x}"))
    }
}

/// Encodes a body: locals in runs of one type, then the code.
pub(crate) fn encode_body(b: &Body, out: &mut Vec<u8>) {
    let mut runs: Vec<(u32, ValType)> = Vec::new();
    for &t in &b.locals {
        match runs.last_mut() {
            Some((n, rt)) if *rt == t => *n += 1,
            _ => runs.push((1, t)),
        }
    }
    let mut body = Vec::new();
    leb128::write_u32(&mut body, runs.len() as u32);
    for (n, t) in runs {
        leb128::write_u32(&mut body, n);
        body.push(t.byte());
    }
    body.extend_from_slice(&b.code);
    leb128::write_u32(out, body.len() as u32);
    out.extend_from_slice(&body);
}
