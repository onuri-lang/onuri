//! IR text: a printer for whole modules, and the reader for the repro files it writes.
//!
//! The IR text format has no struct types (spec/ir-v0.md; the frontend builds them). The
//! printer writes each struct as a placeholder array type `[i8; 990001]`, `[i8; 990002]`, …
//! and declares it in a comment line `; struct [i8; 990001] = u8, [u16; 3], [i8; 990002]`
//! (fields may name other placeholders). [`read`] parses the text and substitutes them back.
//! The oracle corpus's `; struct` directive (`cg-x64/tests/corpus`) is the one-struct case.

use std::collections::HashMap;
use std::fmt::Write as _;

use onuri_interp::ir::{
    Attrs, BinOp, CmpOp, FOp, Func, Global, Lit, Module, Op, Overflow, Space, Term, Ty,
};

/// The first placeholder length; generated programs never use `i8` arrays this long.
const PLACEHOLDER: u64 = 990_001;

struct Printer {
    structs: Vec<(String, Vec<Ty>)>,
}

impl Printer {
    fn ty(&mut self, t: &Ty) -> String {
        match t {
            Ty::Int { signed, bits } => format!("{}{bits}", if *signed { 'i' } else { 'u' }),
            Ty::Bool => "bool".into(),
            Ty::Float { bits } => format!("f{bits}"),
            Ty::Unit => "unit".into(),
            Ty::Array(e, n) => format!("[{}; {n}]", self.ty(e)),
            Ty::Struct(name, fs) => {
                let k = match self.structs.iter().position(|(n, f)| n == name && f == fs) {
                    Some(k) => k,
                    None => {
                        // Fields first, so a nested struct gets the smaller placeholder.
                        for f in fs {
                            self.ty(f);
                        }
                        self.structs.push((name.clone(), fs.clone()));
                        self.structs.len() - 1
                    }
                };
                format!("[i8; {}]", PLACEHOLDER + k as u64)
            }
            Ty::Ptr {
                volatile,
                pointee,
                space,
            } => {
                let sp = match space {
                    Space::Private => "private",
                    Space::Global => "global",
                    Space::Shared => "shared",
                    Space::Host => "host",
                };
                let v = if *volatile { "volatile " } else { "" };
                format!("ptr<{v}{}, {sp}>", self.ty(pointee))
            }
            // `fnptr<(T, …) -> R[, cap(no_heap)][, cap(ui_thread)]>` (RFC-0011 section 7).
            Ty::FnPtr(s) => {
                let ps: Vec<String> = s.params.iter().map(|p| self.ty(p)).collect();
                format!(
                    "fnptr<({}) -> {}{}{}>",
                    ps.join(", "),
                    self.ty(&s.ret),
                    if s.no_heap { ", cap(no_heap)" } else { "" },
                    if s.ui_thread { ", cap(ui_thread)" } else { "" }
                )
            }
        }
    }
}

fn lit(t: &Ty, l: &Lit) -> String {
    match (t, l) {
        (_, Lit::Int(v)) => v.to_string(),
        (_, Lit::Bool(b)) => b.to_string(),
        (Ty::Float { bits: 32 }, Lit::Float(_, f)) => float32(*f),
        (_, Lit::Float(d, _)) => float64(*d),
    }
}

/// A float literal the parser reads back to the same value (`{:?}` is the shortest
/// round-tripping form); an integral value keeps a `.0` so it is not read as an integer.
fn float64(d: f64) -> String {
    format!("{d:?}")
}
fn float32(f: f32) -> String {
    format!("{f:?}")
}

fn args(a: &[String]) -> String {
    a.join(", ")
}

fn target(l: &str, a: &[String]) -> String {
    if a.is_empty() {
        format!("^{l}")
    } else {
        format!("^{l}({})", args(a))
    }
}

fn attrs(a: &Attrs, out: &mut String) {
    if a.no_heap {
        out.push_str("cap(no_heap)\n");
    }
    if a.gpu {
        out.push_str("cap(gpu)\n");
    }
    if a.nonblocking {
        out.push_str("cap(nonblocking)\n");
    }
    if a.ui_thread {
        out.push_str("cap(ui_thread)\n");
    }
    if let Some(n) = a.bound {
        let _ = writeln!(out, "bound({n})");
    }
    if let Some(n) = a.interrupt {
        let _ = writeln!(out, "handler(interrupt({n}))");
    }
    if a.kernel {
        out.push_str("handler(kernel)\n");
    }
    if let Some((lib, sym)) = &a.import {
        let _ = writeln!(out, "import(\"{lib}\", \"{sym}\")");
    }
    if let Some(s) = &a.export {
        let _ = writeln!(out, "export(\"{s}\")");
    }
    if a.entry {
        out.push_str("entry\n");
    }
}

fn bin_name(o: BinOp) -> &'static str {
    match o {
        BinOp::Add => "add",
        BinOp::Sub => "sub",
        BinOp::Mul => "mul",
        BinOp::And => "and",
        BinOp::Or => "or",
        BinOp::Xor => "xor",
        BinOp::Div => "div",
        BinOp::Rem => "rem",
        BinOp::Shl => "shl",
        BinOp::Shr => "shr",
    }
}

fn cmp_name(c: CmpOp) -> &'static str {
    match c {
        CmpOp::Eq => "eq",
        CmpOp::Ne => "ne",
        CmpOp::Lt => "lt",
        CmpOp::Le => "le",
        CmpOp::Gt => "gt",
        CmpOp::Ge => "ge",
    }
}

impl Printer {
    fn op(&mut self, op: &Op) -> String {
        match op {
            Op::Const(t, l) => format!("const {} {}", self.ty(t), lit(t, l)),
            Op::Bin(o, m, a, b) => {
                let m = match m {
                    Some(Overflow::Wrap) => ".wrap",
                    Some(Overflow::Trap) => ".trap",
                    None => "",
                };
                format!("{}{m} {a}, {b}", bin_name(*o))
            }
            Op::Not(a) => format!("not {a}"),
            Op::Cmp(c, a, b) => format!("{} {a}, {b}", cmp_name(*c)),
            Op::Zext(t, a) => format!("zext.{} {a}", self.ty(t)),
            Op::Sext(t, a) => format!("sext.{} {a}", self.ty(t)),
            Op::Trunc(t, a) => format!("trunc.{} {a}", self.ty(t)),
            Op::IntToPtr(a, t) => format!("inttoptr {a}, {}", self.ty(t)),
            Op::ElemAddr(p, i) => format!("elem.addr {p}, {i}"),
            Op::FieldAddr(p, k) => format!("field.addr {p}, {k}"),
            Op::CopyBytes(d, s, n) => format!("copy.bytes {d}, {s}, {n}"),
            Op::GlobalAddr(g) => format!("global.addr {g}"),
            Op::FuncAddr(g) => format!("func.addr {g}"),
            Op::StackAlloc(t) => format!("stack.alloc {}", self.ty(t)),
            Op::HeapAlloc(t) => format!("heap.alloc {}", self.ty(t)),
            Op::HeapAllocN(t, n) => format!("heap.alloc_n {}, {n}", self.ty(t)),
            Op::HeapTryAllocN(t, n, d) => format!("heap.try_alloc_n {}, {n}, {d}", self.ty(t)),
            Op::HeapFree(p) => format!("heap.free {p}"),
            Op::Load(p) => format!("load {p}"),
            Op::Store(p, v) => format!("store {p}, {v}"),
            Op::VolatileLoad(p) => format!("volatile.load {p}"),
            Op::VolatileStore(p, v) => format!("volatile.store {p}, {v}"),
            // The IR keeps no order or scope for these two; the strongest is always valid.
            Op::AtomicLoad(p) => format!("atomic.load {p}, seq_cst, system"),
            Op::AtomicStore(p, v) => format!("atomic.store {p}, {v}, seq_cst, system"),
            Op::AtomicAdd {
                ptr,
                val,
                order,
                scope,
            } => format!("atomic.rmw add {ptr}, {val}, {order}, {scope}"),
            Op::CriticalEnter => "critical.enter".into(),
            Op::CriticalExit => "critical.exit".into(),
            Op::Call(f, a) => format!("call {f}({})", args(a)),
            Op::CallExtern(f, a) => format!("call_extern {f}({})", args(a)),
            Op::CallIndirect(p, a) => format!("call_indirect {p}({})", args(a)),
            Op::FnPtrNull(t) => format!("fnptr.null {}", self.ty(t)),
            Op::FnPtrIsNull(p) => format!("fnptr.is_null {p}"),
            Op::BoundsCheck(i, n) => format!("bounds.check {i}, {n}"),
            Op::GpuLocalId(d) => format!("gpu.local_id {d}"),
            Op::GpuWorkgroupId(d) => format!("gpu.workgroup_id {d}"),
            Op::GpuBarrier => "gpu.barrier".into(),
            Op::GpuSharedAlloc(t) => format!("gpu.shared_alloc {}", self.ty(t)),
            Op::FBin(o, a, b) => {
                let o = match o {
                    FOp::Add => "fadd",
                    FOp::Sub => "fsub",
                    FOp::Mul => "fmul",
                    FOp::Div => "fdiv",
                };
                format!("{o} {a}, {b}")
            }
            Op::FNeg(a) => format!("fneg {a}"),
            Op::FCvt(t, a) => format!("fcvt.{} {a}", self.ty(t)),
        }
    }

    fn term(&self, t: &Term) -> String {
        match t {
            Term::Br(l, a) => format!("br {}", target(l, a)),
            Term::CondBr(c, (a, aa), (b, ba)) => {
                format!("cond_br {c}, {}, {}", target(a, aa), target(b, ba))
            }
            Term::Switch(v, (d, da), cases) => {
                let mut s = format!("switch {v}, {}", target(d, da));
                for (k, (l, a)) in cases {
                    let _ = write!(s, ", {k}: {}", target(l, a));
                }
                s
            }
            Term::Ret(None) => "ret".into(),
            Term::Ret(Some(v)) => format!("ret {v}"),
            Term::Trap(None) => "trap".into(),
            Term::Trap(Some(c)) => format!("trap {c}"),
        }
    }

    fn global(&mut self, g: &Global, out: &mut String) {
        if let Some(bs) = &g.bytes {
            let mut s = String::new();
            for &b in bs {
                match b {
                    b'"' | b'\\' | b';' | b'[' | b']' => {
                        let _ = write!(s, "\\x{b:02x}");
                    }
                    0x20..=0x7E => s.push(b as char),
                    _ => {
                        let _ = write!(s, "\\x{b:02x}");
                    }
                }
            }
            let _ = writeln!(out, "rodata {}: {} = b\"{s}\"", g.name, self.ty(&g.ty));
        } else if let Some(es) = &g.elems {
            let leaf = g.leaf_ty().clone();
            let ls: Vec<String> = es.iter().map(|l| lit(&leaf, l)).collect();
            let _ = writeln!(
                out,
                "rodata {}: {} = [{}]",
                g.name,
                self.ty(&g.ty),
                ls.join(", ")
            );
        } else {
            let mut leaf = &g.ty;
            while let Ty::Array(e, _) = leaf {
                leaf = e;
            }
            let l = lit(leaf, &g.init);
            let _ = writeln!(out, "global {}: {} = {l}", g.name, self.ty(&g.ty));
        }
    }

    fn func(&mut self, f: &Func, out: &mut String) {
        attrs(&f.attrs, out);
        let ps: Vec<String> = f
            .params
            .iter()
            .map(|(n, t)| format!("{n}: {}", self.ty(t)))
            .collect();
        let _ = writeln!(
            out,
            "fn {}({}) -> {} {{",
            f.name,
            ps.join(", "),
            self.ty(&f.ret)
        );
        for b in &f.blocks {
            if b.params.is_empty() {
                let _ = writeln!(out, "^{}:", b.label);
            } else {
                let ps: Vec<String> = b
                    .params
                    .iter()
                    .map(|(n, t)| format!("{n}: {}", self.ty(t)))
                    .collect();
                let _ = writeln!(out, "^{}({}):", b.label, ps.join(", "));
            }
            for i in &b.insts {
                let o = self.op(&i.op);
                match &i.dest {
                    Some(d) => {
                        let _ = writeln!(out, "    {d} = {o}");
                    }
                    None => {
                        let _ = writeln!(out, "    {o}");
                    }
                }
            }
            let _ = writeln!(out, "    {}", self.term(&b.term));
        }
        out.push_str("}\n");
    }
}

/// The module as IR text, with `comments` (each line gets `; `) after the header.
pub fn print(m: &Module, comments: &[String]) -> String {
    let mut p = Printer {
        structs: Vec::new(),
    };
    let mut body = String::new();
    for e in &m.externs {
        attrs(&e.attrs, &mut body);
        let ps: Vec<String> = e.params.iter().map(|t| p.ty(t)).collect();
        let _ = writeln!(
            body,
            "extern fn {}({}) -> {}",
            e.name,
            ps.join(", "),
            p.ty(&e.ret)
        );
    }
    for g in &m.globals {
        p.global(g, &mut body);
    }
    for f in &m.fns {
        body.push('\n');
        p.func(f, &mut body);
    }
    let mut out = String::from("onuri.ir 0\n");
    for c in comments {
        for l in c.lines() {
            let _ = writeln!(out, "; {l}");
        }
    }
    let structs = p.structs.clone();
    for (k, (name, fs)) in structs.iter().enumerate() {
        let fs: Vec<String> = fs.iter().map(|f| p.ty(f)).collect();
        let _ = writeln!(
            out,
            "; struct [i8; {}] = {} ; {name}",
            PLACEHOLDER + k as u64,
            fs.join(", ")
        );
    }
    out + &body
}

/// Parses IR text written by [`print`] (or by hand): the module with its structs restored.
pub fn read(src: &str) -> Result<Module, String> {
    let mut m = onuri_interp::parse::parse(src).map_err(|d| d.to_json())?;
    let mut defs: HashMap<u64, (String, Vec<Ty>)> = HashMap::new();
    for l in src.lines() {
        let Some(spec) = l.strip_prefix("; struct ") else {
            continue;
        };
        let (from, rest) = spec
            .split_once(" = ")
            .ok_or_else(|| format!("bad struct line `{l}`"))?;
        let (fields, name) = match rest.rsplit_once(" ; ") {
            Some((f, n)) => (f, n.trim().to_string()),
            None => (rest, "S".to_string()),
        };
        let Ty::Array(e, n) = onuri_interp::parse::ty(from, 0).map_err(|d| d.to_json())? else {
            return Err(format!("struct placeholder `{from}` is not an array type"));
        };
        if *e
            != (Ty::Int {
                signed: true,
                bits: 8,
            })
        {
            return Err(format!("struct placeholder `{from}` is not an i8 array"));
        }
        let fs = split_fields(fields)
            .iter()
            .map(|f| onuri_interp::parse::ty(f, 0).map_err(|d| d.to_json()))
            .collect::<Result<Vec<_>, _>>()?;
        defs.insert(n, (name, fs));
    }
    if defs.is_empty() {
        return Ok(m);
    }
    let sub = |t: &mut Ty| substitute(t, &defs, 0);
    for e in &mut m.externs {
        e.params.iter_mut().try_for_each(sub)?;
        sub(&mut e.ret)?;
    }
    for g in &mut m.globals {
        sub(&mut g.ty)?;
    }
    for f in &mut m.fns {
        f.params.iter_mut().try_for_each(|(_, t)| sub(t))?;
        sub(&mut f.ret)?;
        for b in &mut f.blocks {
            b.params.iter_mut().try_for_each(|(_, t)| sub(t))?;
            for i in &mut b.insts {
                match &mut i.op {
                    Op::StackAlloc(t)
                    | Op::HeapAlloc(t)
                    | Op::HeapAllocN(t, _)
                    | Op::HeapTryAllocN(t, _, _)
                    | Op::GpuSharedAlloc(t)
                    | Op::IntToPtr(_, t) => sub(t)?,
                    _ => {}
                }
            }
        }
    }
    Ok(m)
}

/// Splits a field list at top-level commas.
fn split_fields(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut depth) = (Vec::new(), String::new(), 0i32);
    for c in s.chars() {
        match c {
            '<' | '[' => depth += 1,
            '>' | ']' => depth -= 1,
            _ => {}
        }
        if c == ',' && depth == 0 {
            out.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

fn substitute(
    t: &mut Ty,
    defs: &HashMap<u64, (String, Vec<Ty>)>,
    depth: u32,
) -> Result<(), String> {
    if depth > 64 {
        return Err("struct placeholders nest too deep (a cycle?)".into());
    }
    if let Ty::Array(e, n) = t
        && **e
            == (Ty::Int {
                signed: true,
                bits: 8,
            })
        && let Some((name, fs)) = defs.get(n)
    {
        let mut fs = fs.clone();
        for f in &mut fs {
            substitute(f, defs, depth + 1)?;
        }
        *t = Ty::Struct(name.clone(), fs);
        return Ok(());
    }
    match t {
        Ty::Array(e, _) => substitute(e, defs, depth),
        Ty::Ptr { pointee, .. } => substitute(pointee, defs, depth),
        Ty::Struct(_, fs) => fs
            .iter_mut()
            .try_for_each(|f| substitute(f, defs, depth + 1)),
        _ => Ok(()),
    }
}
