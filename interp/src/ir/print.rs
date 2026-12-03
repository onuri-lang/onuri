//! IR v0 as text (spec/ir-v0.md section 2), for dumps (`oir dump`).
//!
//! The text follows the syntax `parse` reads. Two things in frontend IR have no IR v0 text:
//! a struct type prints as `{Name}` and an atomic access prints without its order and scope
//! (the frontend keeps neither in `Op`), so a dump of frontend IR is for reading, not parsing.

use super::*;

fn space(s: Space) -> &'static str {
    match s {
        Space::Private => "private",
        Space::Global => "global",
        Space::Shared => "shared",
        Space::Host => "host",
    }
}

pub fn ty(t: &Ty) -> String {
    match t {
        Ty::Int { signed, bits } => format!("{}{bits}", if *signed { 'i' } else { 'u' }),
        Ty::Bool => "bool".into(),
        Ty::Float { bits } => format!("f{bits}"),
        Ty::Unit => "unit".into(),
        Ty::Array(e, n) => format!("[{}; {n}]", ty(e)),
        Ty::Struct(n, _) => format!("{{{n}}}"),
        Ty::FnPtr(sig) => {
            let ps: Vec<String> = sig.params.iter().map(ty).collect();
            let mut s = format!("fnptr<({}) -> {}", ps.join(", "), ty(&sig.ret));
            if sig.no_heap {
                s.push_str(", cap(no_heap)");
            }
            if sig.ui_thread {
                s.push_str(", cap(ui_thread)");
            }
            s.push('>');
            s
        }
        Ty::Ptr {
            volatile,
            pointee,
            space: s,
        } => format!(
            "ptr<{}{}, {}>",
            if *volatile { "volatile " } else { "" },
            ty(pointee),
            space(*s)
        ),
    }
}

fn lit(l: &Lit) -> String {
    match l {
        Lit::Int(v) => v.to_string(),
        Lit::Bool(b) => b.to_string(),
        Lit::Float(d, _) => format!("{d:?}"),
    }
}

fn bin(b: BinOp) -> &'static str {
    match b {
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

fn cmp(c: CmpOp) -> &'static str {
    match c {
        CmpOp::Eq => "eq",
        CmpOp::Ne => "ne",
        CmpOp::Lt => "lt",
        CmpOp::Le => "le",
        CmpOp::Gt => "gt",
        CmpOp::Ge => "ge",
    }
}

pub fn op(o: &Op) -> String {
    match o {
        Op::Const(t, l) => format!("const {} {}", ty(t), lit(l)),
        Op::Bin(b, ovf, a, c) => {
            let m = match ovf {
                Some(Overflow::Wrap) => ".wrap",
                Some(Overflow::Trap) => ".trap",
                None => "",
            };
            format!("{}{m} {a}, {c}", bin(*b))
        }
        Op::Not(a) => format!("not {a}"),
        Op::Cmp(c, a, b) => format!("{} {a}, {b}", cmp(*c)),
        Op::Zext(t, a) => format!("zext.{} {a}", ty(t)),
        Op::Sext(t, a) => format!("sext.{} {a}", ty(t)),
        Op::Trunc(t, a) => format!("trunc.{} {a}", ty(t)),
        Op::IntToPtr(a, t) => format!("inttoptr {a}, {}", ty(t)),
        Op::ElemAddr(p, i) => format!("elem.addr {p}, {i}"),
        Op::FieldAddr(p, k) => format!("field.addr {p}, {k}"),
        Op::CopyBytes(d, s, n) => format!("copy.bytes {d}, {s}, {n}"),
        Op::GlobalAddr(g) => format!("global.addr {g}"),
        Op::FuncAddr(g) => format!("func.addr {g}"),
        Op::StackAlloc(t) => format!("stack.alloc {}", ty(t)),
        Op::HeapAlloc(t) => format!("heap.alloc {}", ty(t)),
        Op::HeapAllocN(t, n) => format!("heap.alloc_n {}, {n}", ty(t)),
        Op::HeapTryAllocN(t, n, d) => format!("heap.try_alloc_n {}, {n}, {d}", ty(t)),
        Op::HeapFree(p) => format!("heap.free {p}"),
        Op::Load(p) => format!("load {p}"),
        Op::Store(p, v) => format!("store {p}, {v}"),
        Op::VolatileLoad(p) => format!("volatile.load {p}"),
        Op::VolatileStore(p, v) => format!("volatile.store {p}, {v}"),
        Op::AtomicLoad(p) => format!("atomic.load {p}"),
        Op::AtomicStore(p, v) => format!("atomic.store {p}, {v}"),
        Op::AtomicAdd {
            ptr,
            val,
            order,
            scope,
        } => format!("atomic.rmw add {ptr}, {val}, {order}, {scope}"),
        Op::CriticalEnter => "critical.enter".into(),
        Op::CriticalExit => "critical.exit".into(),
        Op::Call(f, a) => format!("call {f}({})", a.join(", ")),
        Op::CallExtern(f, a) => format!("call_extern {f}({})", a.join(", ")),
        Op::CallIndirect(p, a) => format!("call_indirect {p}({})", a.join(", ")),
        Op::FnPtrNull(t) => format!("fnptr.null {}", ty(t)),
        Op::FnPtrIsNull(p) => format!("fnptr.is_null {p}"),
        Op::BoundsCheck(i, n) => format!("bounds.check {i}, {n}"),
        Op::GpuLocalId(d) => format!("gpu.local_id {d}"),
        Op::GpuWorkgroupId(d) => format!("gpu.workgroup_id {d}"),
        Op::GpuBarrier => "gpu.barrier".into(),
        Op::GpuSharedAlloc(t) => format!("gpu.shared_alloc {}", ty(t)),
        Op::FBin(f, a, b) => {
            let n = match f {
                FOp::Add => "fadd",
                FOp::Sub => "fsub",
                FOp::Mul => "fmul",
                FOp::Div => "fdiv",
            };
            format!("{n} {a}, {b}")
        }
        Op::FNeg(a) => format!("fneg {a}"),
        Op::FCvt(t, a) => format!("fcvt.{} {a}", ty(t)),
    }
}

pub fn inst(i: &Inst) -> String {
    match &i.dest {
        Some(d) => format!("{d} = {}", op(&i.op)),
        None => op(&i.op),
    }
}

fn target((l, a): &(String, Vec<String>)) -> String {
    if a.is_empty() {
        format!("^{l}")
    } else {
        format!("^{l}({})", a.join(", "))
    }
}

pub fn term(t: &Term) -> String {
    match t {
        Term::Br(l, a) => format!("br {}", target(&(l.clone(), a.clone()))),
        Term::CondBr(c, a, b) => format!("cond_br {c}, {}, {}", target(a), target(b)),
        Term::Switch(v, d, cases) => {
            let mut s = format!("switch {v}, {}", target(d));
            for (k, t) in cases {
                s.push_str(&format!(", {k}: {}", target(t)));
            }
            s
        }
        Term::Ret(None) => "ret".into(),
        Term::Ret(Some(v)) => format!("ret {v}"),
        Term::Trap(None) => "trap".into(),
        Term::Trap(Some(c)) => format!("trap {c}"),
    }
}

/// `^label(%p: T):` and a newline.
pub fn block_head(b: &Block) -> String {
    if b.params.is_empty() {
        format!("  ^{}:\n", b.label)
    } else {
        let ps: Vec<String> = b
            .params
            .iter()
            .map(|(n, t)| format!("{n}: {}", ty(t)))
            .collect();
        format!("  ^{}({}):\n", b.label, ps.join(", "))
    }
}

pub fn func(f: &Func) -> String {
    let ps: Vec<String> = f
        .params
        .iter()
        .map(|(n, t)| format!("{n}: {}", ty(t)))
        .collect();
    let mut s = format!("fn {}({}) -> {} {{\n", f.name, ps.join(", "), ty(&f.ret));
    for b in &f.blocks {
        s.push_str(&block_head(b));
        for i in &b.insts {
            s.push_str("    ");
            s.push_str(&inst(i));
            s.push('\n');
        }
        s.push_str("    ");
        s.push_str(&term(&b.term));
        s.push('\n');
    }
    s.push_str("}\n");
    s
}
