//! A binary form of an IR [`Module`] that holds all of it (ADR-0042 decision 9).
//!
//! The IR text form (`ir::print`, `parse`) does not: it leaves out `struct_defs`, `std_colls`
//! and `c_library`. The pilot grader compiles a submission once, in a child process, and writes
//! the checked module in this form for the child processes that run its cases.
//!
//! [`decode`] reads bytes it does not trust: every length is checked against the bytes left,
//! types nest at most [`MAX_TYPE_DEPTH`] deep, and anything malformed (a bad tag, a bool other
//! than 0 or 1, text that is not UTF-8, bytes left over) is an error, never a panic. It
//! checks the form only: a decoded module must still pass `check::verify` before it is run,
//! which `Machine::new` does. The grader's case child runs no `check::check` on it: the module
//! passed `check::check` in the compile child that wrote it (ADR-0042 decision 9, "What the
//! case child trusts").
//!
//! Every match below names each variant, so a new field or variant of the IR does not compile
//! until it has a place here; `decode(&encode(m)) == m` for every module
//! (`interp/tests/ir_wire.rs`).

use super::*;

/// The first bytes of an encoded module, with the form's version.
const MAGIC: &[u8; 12] = b"ONURI-IR\0\0\0\x01";

/// The deepest a type may nest in an encoded module: the frontend's `TYPE_NODES_LIMIT` (2^14
/// parts per type) bounds a source program's types below it.
pub const MAX_TYPE_DEPTH: usize = 1 << 15;

/// `m` in the binary form.
pub fn encode(m: &Module) -> Vec<u8> {
    let mut w = W(MAGIC.to_vec());
    w.seq(&m.externs, |w, e| {
        w.str(&e.name);
        w.seq(&e.params, W::ty);
        w.ty(&e.ret);
        w.attrs(&e.attrs);
    });
    w.seq(&m.globals, |w, g| {
        w.str(&g.name);
        w.ty(&g.ty);
        w.lit(&g.init);
        w.opt(&g.bytes, |w, b| w.bytes(b));
        w.opt(&g.elems, |w, ls| w.seq(ls, W::lit));
    });
    w.seq(&m.fns, |w, f| {
        w.str(&f.name);
        w.seq(&f.params, W::param);
        w.ty(&f.ret);
        w.attrs(&f.attrs);
        w.seq(&f.blocks, |w, b| {
            w.str(&b.label);
            w.seq(&b.params, W::param);
            w.seq(&b.insts, |w, i| {
                w.opt(&i.dest, |w, d| w.str(d));
                w.op(&i.op);
                w.u64(i.line as u64);
            });
            w.term(&b.term);
            w.u64(b.term_line as u64);
        });
        w.u64(f.line as u64);
    });
    w.bool(m.c_library);
    w.bool(m.std_colls);
    w.seq(&m.struct_defs, |w, (n, fs)| {
        w.str(n);
        w.seq(fs, W::ty);
    });
    w.0
}

/// The module encoded in `b`, or what is wrong with the bytes.
pub fn decode(b: &[u8]) -> Result<Module, String> {
    let mut r = R { b, at: 0, depth: 0 };
    if r.take(MAGIC.len())? != MAGIC {
        return Err("not an encoded IR module of this version".into());
    }
    let externs = r.seq(|r| {
        Ok(Extern {
            name: r.str()?,
            params: r.seq(R::ty)?,
            ret: r.ty()?,
            attrs: r.attrs()?,
        })
    })?;
    let globals = r.seq(|r| {
        Ok(Global {
            name: r.str()?,
            ty: r.ty()?,
            init: r.lit()?,
            bytes: r.opt(R::bytes)?,
            elems: r.opt(|r| r.seq(R::lit))?,
        })
    })?;
    let fns = r.seq(|r| {
        Ok(Func {
            name: r.str()?,
            params: r.seq(R::param)?,
            ret: r.ty()?,
            attrs: r.attrs()?,
            blocks: r.seq(|r| {
                Ok(Block {
                    label: r.str()?,
                    params: r.seq(R::param)?,
                    insts: r.seq(|r| {
                        Ok(Inst {
                            dest: r.opt(R::str)?,
                            op: r.op()?,
                            line: r.usize()?,
                        })
                    })?,
                    term: r.term()?,
                    term_line: r.usize()?,
                })
            })?,
            line: r.usize()?,
        })
    })?;
    let m = Module {
        externs,
        globals,
        fns,
        c_library: r.bool()?,
        std_colls: r.bool()?,
        struct_defs: r.seq(|r| Ok((r.str()?, r.seq(R::ty)?)))?,
    };
    if r.at != b.len() {
        return Err(format!(
            "{} bytes after the end of the module",
            b.len() - r.at
        ));
    }
    Ok(m)
}

struct W(Vec<u8>);

impl W {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn bool(&mut self, v: bool) {
        self.u8(v as u8);
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn bytes(&mut self, b: &[u8]) {
        self.u64(b.len() as u64);
        self.0.extend_from_slice(b);
    }
    fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
    fn seq<T>(&mut self, xs: &[T], mut f: impl FnMut(&mut Self, &T)) {
        self.u64(xs.len() as u64);
        for x in xs {
            f(self, x);
        }
    }
    fn opt<T>(&mut self, x: &Option<T>, f: impl FnOnce(&mut Self, &T)) {
        match x {
            None => self.u8(0),
            Some(x) => {
                self.u8(1);
                f(self, x);
            }
        }
    }
    fn strs(&mut self, xs: &[String]) {
        self.seq(xs, |w, s| w.str(s));
    }
    fn param(&mut self, (n, t): &(String, Ty)) {
        self.str(n);
        self.ty(t);
    }
    fn target(&mut self, (l, args): &(String, Vec<String>)) {
        self.str(l);
        self.strs(args);
    }
    fn ty(&mut self, t: &Ty) {
        match t {
            Ty::Int { signed, bits } => {
                self.u8(0);
                self.bool(*signed);
                self.u8(*bits);
            }
            Ty::Bool => self.u8(1),
            Ty::Float { bits } => {
                self.u8(2);
                self.u8(*bits);
            }
            Ty::Unit => self.u8(3),
            Ty::Array(e, n) => {
                self.u8(4);
                self.ty(e);
                self.u64(*n);
            }
            Ty::Struct(n, fs) => {
                self.u8(5);
                self.str(n);
                self.seq(fs, W::ty);
            }
            Ty::Ptr {
                volatile,
                pointee,
                space,
            } => {
                self.u8(6);
                self.bool(*volatile);
                self.ty(pointee);
                self.u8(match space {
                    Space::Private => 0,
                    Space::Global => 1,
                    Space::Shared => 2,
                    Space::Host => 3,
                });
            }
            Ty::FnPtr(s) => {
                self.u8(7);
                let FnSig {
                    params,
                    ret,
                    no_heap,
                    ui_thread,
                    src: SrcFn { unsafe_fn, sig },
                } = &**s;
                self.seq(params, W::ty);
                self.ty(ret);
                self.bool(*no_heap);
                self.bool(*ui_thread);
                self.bool(*unsafe_fn);
                self.str(sig);
            }
        }
    }
    fn lit(&mut self, l: &Lit) {
        match l {
            Lit::Int(v) => {
                self.u8(0);
                self.0.extend_from_slice(&v.to_le_bytes());
            }
            Lit::Bool(b) => {
                self.u8(1);
                self.bool(*b);
            }
            Lit::Float(d, f) => {
                self.u8(2);
                self.u64(d.to_bits());
                self.u32(f.to_bits());
            }
        }
    }
    fn attrs(&mut self, a: &Attrs) {
        let Attrs {
            no_heap,
            gpu,
            entry,
            interrupt,
            kernel,
            bound,
            nonblocking,
            export,
            ui_thread,
            import,
        } = a;
        for b in [no_heap, gpu, entry, kernel, nonblocking, ui_thread] {
            self.bool(*b);
        }
        self.opt(interrupt, |w, v| w.u32(*v));
        self.opt(bound, |w, v| w.u32(*v));
        self.opt(export, |w, s| w.str(s));
        self.opt(import, |w, (l, s)| {
            w.str(l);
            w.str(s);
        });
    }
    fn op(&mut self, op: &Op) {
        match op {
            Op::Const(t, l) => {
                self.u8(0);
                self.ty(t);
                self.lit(l);
            }
            Op::Bin(o, ov, a, b) => {
                self.u8(1);
                self.u8(match o {
                    BinOp::Add => 0,
                    BinOp::Sub => 1,
                    BinOp::Mul => 2,
                    BinOp::And => 3,
                    BinOp::Or => 4,
                    BinOp::Xor => 5,
                    BinOp::Div => 6,
                    BinOp::Rem => 7,
                    BinOp::Shl => 8,
                    BinOp::Shr => 9,
                });
                self.u8(match ov {
                    None => 0,
                    Some(Overflow::Wrap) => 1,
                    Some(Overflow::Trap) => 2,
                });
                self.str(a);
                self.str(b);
            }
            Op::Not(a) => {
                self.u8(2);
                self.str(a);
            }
            Op::Cmp(o, a, b) => {
                self.u8(3);
                self.u8(match o {
                    CmpOp::Eq => 0,
                    CmpOp::Ne => 1,
                    CmpOp::Lt => 2,
                    CmpOp::Le => 3,
                    CmpOp::Gt => 4,
                    CmpOp::Ge => 5,
                });
                self.str(a);
                self.str(b);
            }
            Op::Zext(t, a) => {
                self.u8(4);
                self.ty(t);
                self.str(a);
            }
            Op::Sext(t, a) => {
                self.u8(5);
                self.ty(t);
                self.str(a);
            }
            Op::Trunc(t, a) => {
                self.u8(6);
                self.ty(t);
                self.str(a);
            }
            Op::IntToPtr(a, t) => {
                self.u8(7);
                self.str(a);
                self.ty(t);
            }
            Op::ElemAddr(a, b) => {
                self.u8(8);
                self.str(a);
                self.str(b);
            }
            Op::FieldAddr(a, k) => {
                self.u8(9);
                self.str(a);
                self.u32(*k);
            }
            Op::CopyBytes(a, b, c) => {
                self.u8(10);
                self.str(a);
                self.str(b);
                self.str(c);
            }
            Op::GlobalAddr(a) => {
                self.u8(11);
                self.str(a);
            }
            Op::FuncAddr(a) => {
                self.u8(12);
                self.str(a);
            }
            Op::FnPtrNull(t) => {
                self.u8(13);
                self.ty(t);
            }
            Op::FnPtrIsNull(a) => {
                self.u8(14);
                self.str(a);
            }
            Op::CallIndirect(a, args) => {
                self.u8(15);
                self.str(a);
                self.strs(args);
            }
            Op::StackAlloc(t) => {
                self.u8(16);
                self.ty(t);
            }
            Op::HeapAlloc(t) => {
                self.u8(17);
                self.ty(t);
            }
            Op::HeapAllocN(t, a) => {
                self.u8(18);
                self.ty(t);
                self.str(a);
            }
            Op::HeapTryAllocN(t, a, b) => {
                self.u8(19);
                self.ty(t);
                self.str(a);
                self.str(b);
            }
            Op::HeapFree(a) => {
                self.u8(20);
                self.str(a);
            }
            Op::Load(a) => {
                self.u8(21);
                self.str(a);
            }
            Op::Store(a, b) => {
                self.u8(22);
                self.str(a);
                self.str(b);
            }
            Op::VolatileLoad(a) => {
                self.u8(23);
                self.str(a);
            }
            Op::VolatileStore(a, b) => {
                self.u8(24);
                self.str(a);
                self.str(b);
            }
            Op::AtomicLoad(a) => {
                self.u8(25);
                self.str(a);
            }
            Op::AtomicStore(a, b) => {
                self.u8(26);
                self.str(a);
                self.str(b);
            }
            Op::AtomicAdd {
                ptr,
                val,
                order,
                scope,
            } => {
                self.u8(27);
                self.str(ptr);
                self.str(val);
                self.str(order);
                self.str(scope);
            }
            Op::CriticalEnter => self.u8(28),
            Op::CriticalExit => self.u8(29),
            Op::Call(f, args) => {
                self.u8(30);
                self.str(f);
                self.strs(args);
            }
            Op::CallExtern(f, args) => {
                self.u8(31);
                self.str(f);
                self.strs(args);
            }
            Op::BoundsCheck(a, b) => {
                self.u8(32);
                self.str(a);
                self.str(b);
            }
            Op::GpuLocalId(d) => {
                self.u8(33);
                self.u8(*d);
            }
            Op::GpuWorkgroupId(d) => {
                self.u8(34);
                self.u8(*d);
            }
            Op::GpuBarrier => self.u8(35),
            Op::GpuSharedAlloc(t) => {
                self.u8(36);
                self.ty(t);
            }
            Op::FBin(o, a, b) => {
                self.u8(37);
                self.u8(match o {
                    FOp::Add => 0,
                    FOp::Sub => 1,
                    FOp::Mul => 2,
                    FOp::Div => 3,
                });
                self.str(a);
                self.str(b);
            }
            Op::FNeg(a) => {
                self.u8(38);
                self.str(a);
            }
            Op::FCvt(t, a) => {
                self.u8(39);
                self.ty(t);
                self.str(a);
            }
        }
    }
    fn term(&mut self, t: &Term) {
        match t {
            Term::Br(l, args) => {
                self.u8(0);
                self.str(l);
                self.strs(args);
            }
            Term::CondBr(c, a, b) => {
                self.u8(1);
                self.str(c);
                self.target(a);
                self.target(b);
            }
            Term::Switch(v, d, cases) => {
                self.u8(2);
                self.str(v);
                self.target(d);
                self.seq(cases, |w, (k, t)| {
                    w.0.extend_from_slice(&k.to_le_bytes());
                    w.target(t);
                });
            }
            Term::Ret(v) => {
                self.u8(3);
                self.opt(v, |w, s| w.str(s));
            }
            Term::Trap(c) => {
                self.u8(4);
                self.opt(c, |w, v| w.u32(*v));
            }
        }
    }
}

struct R<'b> {
    b: &'b [u8],
    at: usize,
    depth: usize,
}

type Res<T> = Result<T, String>;

impl<'b> R<'b> {
    fn take(&mut self, n: usize) -> Res<&'b [u8]> {
        if self.b.len() - self.at < n {
            return Err(format!("truncated at byte {}", self.at));
        }
        let s = &self.b[self.at..self.at + n];
        self.at += n;
        Ok(s)
    }
    fn u8(&mut self) -> Res<u8> {
        Ok(self.take(1)?[0])
    }
    fn bad<T>(&self, what: &str) -> Res<T> {
        Err(format!("bad {what} at byte {}", self.at.saturating_sub(1)))
    }
    fn bool(&mut self) -> Res<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => self.bad("bool"),
        }
    }
    fn u32(&mut self) -> Res<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Res<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn i128(&mut self) -> Res<i128> {
        Ok(i128::from_le_bytes(self.take(16)?.try_into().unwrap()))
    }
    fn usize(&mut self) -> Res<usize> {
        usize::try_from(self.u64()?).or_else(|_| self.bad("number"))
    }
    /// A length of a sequence whose items take at least one byte each: never more than the
    /// bytes left, so a forged length cannot make the reader allocate or loop past the input.
    fn len(&mut self) -> Res<usize> {
        let n = self.u64()?;
        if n > (self.b.len() - self.at) as u64 {
            return Err(format!("length {n} past the end at byte {}", self.at));
        }
        Ok(n as usize)
    }
    fn bytes(&mut self) -> Res<Vec<u8>> {
        let n = self.len()?;
        Ok(self.take(n)?.to_vec())
    }
    fn str(&mut self) -> Res<String> {
        let b = self.bytes()?;
        String::from_utf8(b).or_else(|_| self.bad("text"))
    }
    fn seq<T>(&mut self, mut f: impl FnMut(&mut Self) -> Res<T>) -> Res<Vec<T>> {
        let n = self.len()?;
        let mut v = Vec::new();
        for _ in 0..n {
            v.push(f(self)?);
        }
        Ok(v)
    }
    fn opt<T>(&mut self, f: impl FnOnce(&mut Self) -> Res<T>) -> Res<Option<T>> {
        match self.u8()? {
            0 => Ok(None),
            1 => f(self).map(Some),
            _ => self.bad("option"),
        }
    }
    fn strs(&mut self) -> Res<Vec<String>> {
        self.seq(R::str)
    }
    fn param(&mut self) -> Res<(String, Ty)> {
        Ok((self.str()?, self.ty()?))
    }
    fn target(&mut self) -> Res<(String, Vec<String>)> {
        Ok((self.str()?, self.strs()?))
    }
    fn ty(&mut self) -> Res<Ty> {
        if self.depth >= MAX_TYPE_DEPTH {
            return Err(format!("a type nests deeper than {MAX_TYPE_DEPTH}"));
        }
        self.depth += 1;
        let t = self.ty_inner();
        self.depth -= 1;
        t
    }
    fn ty_inner(&mut self) -> Res<Ty> {
        Ok(match self.u8()? {
            0 => Ty::Int {
                signed: self.bool()?,
                bits: self.u8()?,
            },
            1 => Ty::Bool,
            2 => Ty::Float { bits: self.u8()? },
            3 => Ty::Unit,
            4 => Ty::Array(Box::new(self.ty()?), self.u64()?),
            5 => Ty::Struct(self.str()?, self.seq(R::ty)?),
            6 => Ty::Ptr {
                volatile: self.bool()?,
                pointee: Box::new(self.ty()?),
                space: match self.u8()? {
                    0 => Space::Private,
                    1 => Space::Global,
                    2 => Space::Shared,
                    3 => Space::Host,
                    _ => return self.bad("space"),
                },
            },
            7 => Ty::FnPtr(Box::new(FnSig {
                params: self.seq(R::ty)?,
                ret: self.ty()?,
                no_heap: self.bool()?,
                ui_thread: self.bool()?,
                src: SrcFn {
                    unsafe_fn: self.bool()?,
                    sig: self.str()?,
                },
            })),
            _ => return self.bad("type"),
        })
    }
    fn lit(&mut self) -> Res<Lit> {
        Ok(match self.u8()? {
            0 => Lit::Int(self.i128()?),
            1 => Lit::Bool(self.bool()?),
            2 => Lit::Float(f64::from_bits(self.u64()?), f32::from_bits(self.u32()?)),
            _ => return self.bad("literal"),
        })
    }
    fn attrs(&mut self) -> Res<Attrs> {
        let [no_heap, gpu, entry, kernel, nonblocking, ui_thread] = [
            self.bool()?,
            self.bool()?,
            self.bool()?,
            self.bool()?,
            self.bool()?,
            self.bool()?,
        ];
        Ok(Attrs {
            no_heap,
            gpu,
            entry,
            interrupt: self.opt(R::u32)?,
            kernel,
            bound: self.opt(R::u32)?,
            nonblocking,
            export: self.opt(R::str)?,
            ui_thread,
            import: self.opt(|r| Ok((r.str()?, r.str()?)))?,
        })
    }
    fn op(&mut self) -> Res<Op> {
        Ok(match self.u8()? {
            0 => Op::Const(self.ty()?, self.lit()?),
            1 => {
                let o = match self.u8()? {
                    0 => BinOp::Add,
                    1 => BinOp::Sub,
                    2 => BinOp::Mul,
                    3 => BinOp::And,
                    4 => BinOp::Or,
                    5 => BinOp::Xor,
                    6 => BinOp::Div,
                    7 => BinOp::Rem,
                    8 => BinOp::Shl,
                    9 => BinOp::Shr,
                    _ => return self.bad("operator"),
                };
                let ov = match self.u8()? {
                    0 => None,
                    1 => Some(Overflow::Wrap),
                    2 => Some(Overflow::Trap),
                    _ => return self.bad("overflow mode"),
                };
                Op::Bin(o, ov, self.str()?, self.str()?)
            }
            2 => Op::Not(self.str()?),
            3 => {
                let o = match self.u8()? {
                    0 => CmpOp::Eq,
                    1 => CmpOp::Ne,
                    2 => CmpOp::Lt,
                    3 => CmpOp::Le,
                    4 => CmpOp::Gt,
                    5 => CmpOp::Ge,
                    _ => return self.bad("comparison"),
                };
                Op::Cmp(o, self.str()?, self.str()?)
            }
            4 => Op::Zext(self.ty()?, self.str()?),
            5 => Op::Sext(self.ty()?, self.str()?),
            6 => Op::Trunc(self.ty()?, self.str()?),
            7 => Op::IntToPtr(self.str()?, self.ty()?),
            8 => Op::ElemAddr(self.str()?, self.str()?),
            9 => Op::FieldAddr(self.str()?, self.u32()?),
            10 => Op::CopyBytes(self.str()?, self.str()?, self.str()?),
            11 => Op::GlobalAddr(self.str()?),
            12 => Op::FuncAddr(self.str()?),
            13 => Op::FnPtrNull(self.ty()?),
            14 => Op::FnPtrIsNull(self.str()?),
            15 => Op::CallIndirect(self.str()?, self.strs()?),
            16 => Op::StackAlloc(self.ty()?),
            17 => Op::HeapAlloc(self.ty()?),
            18 => Op::HeapAllocN(self.ty()?, self.str()?),
            19 => Op::HeapTryAllocN(self.ty()?, self.str()?, self.str()?),
            20 => Op::HeapFree(self.str()?),
            21 => Op::Load(self.str()?),
            22 => Op::Store(self.str()?, self.str()?),
            23 => Op::VolatileLoad(self.str()?),
            24 => Op::VolatileStore(self.str()?, self.str()?),
            25 => Op::AtomicLoad(self.str()?),
            26 => Op::AtomicStore(self.str()?, self.str()?),
            27 => Op::AtomicAdd {
                ptr: self.str()?,
                val: self.str()?,
                order: self.str()?,
                scope: self.str()?,
            },
            28 => Op::CriticalEnter,
            29 => Op::CriticalExit,
            30 => Op::Call(self.str()?, self.strs()?),
            31 => Op::CallExtern(self.str()?, self.strs()?),
            32 => Op::BoundsCheck(self.str()?, self.str()?),
            33 => Op::GpuLocalId(self.u8()?),
            34 => Op::GpuWorkgroupId(self.u8()?),
            35 => Op::GpuBarrier,
            36 => Op::GpuSharedAlloc(self.ty()?),
            37 => {
                let o = match self.u8()? {
                    0 => FOp::Add,
                    1 => FOp::Sub,
                    2 => FOp::Mul,
                    3 => FOp::Div,
                    _ => return self.bad("float operator"),
                };
                Op::FBin(o, self.str()?, self.str()?)
            }
            38 => Op::FNeg(self.str()?),
            39 => Op::FCvt(self.ty()?, self.str()?),
            _ => return self.bad("instruction"),
        })
    }
    fn term(&mut self) -> Res<Term> {
        Ok(match self.u8()? {
            0 => Term::Br(self.str()?, self.strs()?),
            1 => Term::CondBr(self.str()?, self.target()?, self.target()?),
            2 => Term::Switch(
                self.str()?,
                self.target()?,
                self.seq(|r| Ok((r.i128()?, r.target()?)))?,
            ),
            3 => Term::Ret(self.opt(R::str)?),
            4 => Term::Trap(self.opt(R::u32)?),
            _ => return self.bad("terminator"),
        })
    }
}
