//! Lowering from the surface AST to IR v0 (spec/syntax-v0.md section 7).
//!
//! `let` bindings become SSA values; `var` bindings get a stack slot (load/store),
//! so control flow needs no phi nodes.

use std::collections::{HashMap, HashSet};

#[path = "colls.rs"]
mod colls;

#[path = "boundary.rs"]
mod boundary;
pub use boundary::TRAP_BOUNDARY_NULL;

/// Collection methods that change their receiver (for the temporaries pass, RFC-0012 4.5).
pub(crate) const MUTATING_METHODS: &[&str] = colls::MUTATING;

use super::Candidate;
use super::borrowck;
use super::parse::*;
use crate::Diag;
use crate::ir::{self, BinOp, CmpOp, Inst, Op, Overflow, Space, Term, Ty};

type R<T> = Result<T, Diag>;

fn err(line: usize, msg: impl Into<String>) -> Diag {
    Diag::new("type", line, msg)
}

/// `"rule": "const_of_views"` (RFC-0012 4.1, B4): a table of references is stored as offsets, so
/// no view of the table itself, and no whole use of it, may exist.
pub(crate) fn const_of_views(line: usize, what: &str) -> Diag {
    Diag::new("type", line, format!("{what} (RFC-0012 4.1)"))
        .with("rule", "const_of_views")
        .with("fix", "index it: `for i in 0..N { let s = NAMES[i]; … }`")
}

/// A `resource struct`: its IR type, field names and destructor.
#[derive(Clone)]
struct ResInfo {
    ty: Ty,
    fields: Vec<String>,
    drop: Option<String>,
    /// IR function that destroys a value of this type: the destructor itself, or `@drop.R`
    /// (destructor, then resource fields in declaration order) when it has resource fields.
    glue: Option<String>,
    /// The destroying function may be called from `cap(no_heap)` code.
    glue_no_heap: bool,
    /// A plain `struct` or `enum` whose members are all copyable (RFC-0004): copied, never moved.
    copy: bool,
    /// For an `enum` (RFC-0004): variant names and payload types. Its IR type is a `u32` tag slot
    /// followed by the payload slots of every variant in order.
    variants: Option<Vec<(String, Vec<Ty>)>>,
    /// For an `enum`: variants marked `#[from]` (RFC-0005 C3).
    from: Vec<String>,
}

thread_local! {
    // The `resource struct`s of the module being lowered (not plain structs or enums).
    static USER_RESOURCES: std::cell::RefCell<HashSet<String>> =
        std::cell::RefCell::new(HashSet::new());
}

thread_local! {
    // Test-only (RFC-0009 4.4 soundness check): emit every `bounds.check` that `for` would elide.
    static FORCE_BOUNDS_CHECKS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Test-only: when on, lowering on this thread keeps the `bounds.check`s that `for` loops
/// elide (RFC-0009 4.4), so elided and checked runs can be compared.
#[doc(hidden)]
pub fn force_bounds_checks(on: bool) {
    FORCE_BOUNDS_CHECKS.with(|f| f.set(on));
}

thread_local! {
    // Lowering a C library (`front::compile_library`, RFC-0014 §3.2): a host enters it
    // through its exports and owns the C memory and handles it passes in.
    static C_LIBRARY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {
    // The program has `#[export(jni = …)]` natives (`front::jni`, ADR-0031): its JNI handle
    // types are the interim structs whose `raw` field only `unsafe` code reads or sets.
    static JNI_PROGRAM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether `name` is an interim JNI handle type of the program being lowered (ADR-0031).
fn jni_handle(name: &str) -> bool {
    JNI_PROGRAM.with(|j| j.get()) && super::jni::is_opaque(name)
}

/// Whether `name` is `Env` or the `JavaVM` struct of the program being lowered (ADR-0031): the
/// natives and the generated `JNI_OnLoad` read through them, so only the JVM makes one.
fn jni_env(name: &str) -> bool {
    JNI_PROGRAM.with(|j| j.get()) && matches!(name, "Env" | "JniXVm")
}

fn jni_raw_unsafe(line: usize, name: &str) -> Diag {
    boundary::unsafe_required(
        line,
        format!(
            "`{name}` is a JNI handle (ADR-0031): its reference is read and a handle is made only inside `unsafe`, so safe code can neither forge one nor keep its bits",
            name = name
                .strip_prefix("JniXGlobal_")
                .map_or(name.to_string(), |h| format!("Global<{h}>"))
        ),
    )
}

/// Runs `f` with C-library lowering on (RFC-0014 §3.2), restoring the old mode after.
pub fn with_c_library<T>(f: impl FnOnce() -> T) -> T {
    // Restores the old mode also when `f` unwinds.
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            C_LIBRARY.with(|c| c.set(self.0));
        }
    }
    let _restore = Restore(C_LIBRARY.with(|c| c.replace(true)));
    f()
}

pub(super) fn c_library() -> bool {
    C_LIBRARY.with(|c| c.get())
}

/// A C result that C may use as a pointer or handle: a 64-bit integer or a raw pointer.
fn c_pointer_sized(t: &Ty) -> bool {
    matches!(t, Ty::Int { bits: 64, .. } | Ty::Ptr { .. })
}

/// RFC-0014 §3.2: in a C library, every `Volatile` read or write is written inside `unsafe`.
fn volatile_needs_unsafe(depth: usize, m: &str, line: usize) -> R<()> {
    if depth == 0 && c_library() {
        return Err(err(
            line,
            format!(
                "`Volatile::{m}` needs `unsafe` in a C library: the host may free the C memory it reaches (RFC-0014)"
            ),
        ));
    }
    Ok(())
}

thread_local! {
    // Lowering for candidate A (plain structs, enums and `match` are candidate A only).
    static CAND_A: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether `e` copies a stored view out of its field: `h.d`, also inside `unsafe { … }`. Such a
/// copy is a shared view, whatever the field's type: a `&mut` view field is never copied as a
/// `&mut` (syntax-v0 §6; RFC-0013 §5.3, M8-2), whether it is bound directly (`let t = h.d;`) or
/// through a block, `if`, `match` or `unsafe` value (`let t = { h.d };`).
fn copies_view_field(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Field(..) => true,
        ExprKind::UnsafeBlock(st, x) if st.is_empty() => copies_view_field(x),
        _ => false,
    }
}

/// Values of this type are copied, not moved (scalars, and arrays and structs of copyable parts).
fn is_copy(t: &Ty) -> bool {
    match t {
        Ty::Struct(..) if view_field(t).is_some_and(|(m, ..)| !m) => true,
        Ty::Struct(n, _) => resource(n).is_some_and(|i| i.copy),
        Ty::Array(e, _) => is_copy(e),
        Ty::Ptr { .. } => false,
        _ => true,
    }
}

/// A struct or resource field of type `()` holds nothing; v0 has unit only as a payload.
fn no_unit_field(t: &Ty, f: &str, line: usize) -> R<()> {
    if *t == Ty::Unit {
        return Err(err(
            line,
            format!(
                "field `{f}`: `()` carries no value; leave the field out (v0 uses `()` only as a payload, `Result<(), E>`)"
            ),
        ));
    }
    Ok(())
}

/// `()` used as a value anywhere but a `()` payload (v0 has no unit bindings or tuples).
fn unit_value(line: usize) -> Diag {
    err(
        line,
        "`()` is only a payload in v0: `Ok(())` for a `Result<(), E>` (a function without a result type returns with `return;`)",
    )
}

/// A `Result`, or a struct or enum that holds one: a value that must be used (RFC-0005 S4).
fn must_use(t: &Ty) -> bool {
    match t {
        // RFC-0007 4.3: `AllocError` stays must-use after it leaves its `Result`.
        Ty::Struct(n, _) if n == "AllocError" => true,
        Ty::Struct(_, slots) => is_result(t) || slots.iter().any(must_use),
        Ty::Array(e, _) => must_use(e),
        _ => false,
    }
}

fn is_result(t: &Ty) -> bool {
    matches!(t, Ty::Struct(n, _) if n.starts_with("Result<"))
}

/// The `unused_result` error (RFC-0005 section 4.4).
fn unused(line: usize, what: &str) -> Diag {
    Diag::new(
        "unused_result",
        line,
        format!("{what} is never used; a `Result` must be used"),
    )
    .with("fix", "use `?`, `match`, or `let _ =`")
}

/// The variants of an enum type.
fn variants_of(t: &Ty) -> Option<Vec<(String, Vec<Ty>)>> {
    match t {
        Ty::Struct(n, _) => resource(n)?.variants,
        _ => None,
    }
}

/// Index of the first payload slot of variant `k`.
fn payload_offset(vs: &[(String, Vec<Ty>)], k: usize) -> u32 {
    1 + vs[..k].iter().map(|(_, ps)| ps.len() as u32).sum::<u32>()
}

/// A type name for messages and built-in instance names (`Option<u32>`).
fn ty_name(t: &Ty) -> String {
    match t {
        Ty::Int { signed, bits } => format!("{}{bits}", if *signed { "i" } else { "u" }),
        Ty::Bool => "bool".into(),
        Ty::Float { bits } => format!("f{bits}"),
        Ty::Unit => "()".into(),
        Ty::Array(e, n) => format!("[{}; {n}]", ty_name(e)),
        Ty::Struct(n, _) => n.clone(),
        Ty::Ptr { pointee, .. } => format!("*{}", ty_name(pointee)),
        Ty::FnPtr(s) if !s.src.sig.is_empty() => boundary::fn_name(s),
        Ty::FnPtr(s) => format!(
            "fn({}) -> {}",
            s.params.iter().map(ty_name).collect::<Vec<_>>().join(", "),
            ty_name(&s.ret)
        ),
    }
}

/// The signatures a function body may call: the program's functions and externs, and the
/// function pointers being called (pushed for the call, RFC-0011 4.2).
struct SigMap<'a> {
    base: &'a HashMap<String, Sig>,
    extra: Vec<(String, Sig)>,
}

impl SigMap<'_> {
    fn get<Q: AsRef<str> + ?Sized>(&self, k: &Q) -> Option<&Sig> {
        let k = k.as_ref();
        self.extra
            .iter()
            .rev()
            .find(|(n, _)| n == k)
            .map(|(_, s)| s)
            .or_else(|| self.base.get(k))
    }
    fn base_has(&self, k: &str) -> bool {
        self.base.contains_key(k)
    }
    fn push(&mut self, k: &str, s: Sig) {
        self.extra.push((k.to_string(), s));
    }
    fn pop(&mut self, k: &str) {
        if let Some(i) = self.extra.iter().rposition(|(n, _)| n == k) {
            self.extra.remove(i);
        }
    }
}

impl<Q: AsRef<str> + ?Sized> std::ops::Index<&Q> for SigMap<'_> {
    type Output = Sig;
    fn index(&self, k: &Q) -> &Sig {
        self.get(k).expect("a known signature")
    }
}

/// A plain struct field or enum payload: plain values, arrays of them, structs, enums or resources.
fn check_member(t: &Ty, what: &str, line: usize) -> R<()> {
    let bad = match t {
        Ty::Ptr { .. } => "raw pointers and class objects",
        _ if contains_struct(t) && matches!(t, Ty::Array(..)) => "arrays of structs or enums",
        _ if holds_view(t) => "resources that hold a view",
        _ => return Ok(()),
    };
    Err(err(
        line,
        format!("{what}: {bad} are not supported here in v0"),
    ))
}

/// Register an enum (user or built-in instance) and give its IR type.
fn register_enum(name: &str, variants: Vec<(String, Vec<Ty>)>, from: Vec<String>) -> Ty {
    let mut slots = vec![u32t()];
    let (mut copy, mut glue, mut no_heap) = (true, false, true);
    for t in variants.iter().flat_map(|(_, ps)| ps) {
        copy &= is_copy(t);
        if let Ty::Struct(n, _) = t
            && let Some(i) = resource(n)
        {
            glue |= i.glue.is_some();
            no_heap &= i.glue_no_heap;
        }
        slots.push(t.clone());
    }
    let ty = Ty::Struct(name.to_string(), slots);
    let info = ResInfo {
        ty: ty.clone(),
        fields: Vec::new(),
        drop: None,
        glue: glue.then(|| format!("@drop.{name}")),
        glue_no_heap: no_heap,
        copy,
        variants: Some(variants),
        from,
    };
    RESOURCES.with(|r| r.borrow_mut().insert(name.to_string(), info));
    ty
}

/// `Option<T>` / `Result<T, E>`: one enum per instance, registered on first use.
fn builtin_enum(g: &str, args: &[&TyExpr], line: usize) -> R<Ty> {
    if !CAND_A.with(|c| c.get()) {
        return Err(err(line, format!("`{g}` is candidate A only in v0")));
    }
    // A shared view payload (`Option<&str>`, RFC-0006) is stored as pointer and length.
    let payload = |t: &TyExpr| match t {
        TyExpr::Ref(m, inner) => match view_target(inner, line)? {
            Some(_) if *m => Err(err(
                line,
                format!("`{g}` can hold a shared view in v0, not a `&mut` one"),
            )),
            Some((et, k)) => Ok(view_field_ty(false, et, k)),
            None => ir_ty(t, line),
        },
        t => ir_ty(t, line),
    };
    let ts: Vec<Ty> = args.iter().map(|t| payload(t)).collect::<R<_>>()?;
    for t in ts.iter().filter(|t| view_field(t).is_none()) {
        check_member(t, &format!("`{g}` payload"), line)?;
    }
    Ok(builtin_enum_ty(g, ts))
}

/// The `Option` (one type) or `Result` (two types) instance of checked payload types.
fn builtin_enum_ty(g: &str, ts: Vec<Ty>) -> Ty {
    let name = format!(
        "{g}<{}>",
        ts.iter().map(ty_name).collect::<Vec<_>>().join(", ")
    );
    if let Some(i) = resource(&name) {
        return i.ty;
    }
    let vs = if g == "Option" {
        vec![("Some".into(), ts), ("None".into(), Vec::new())]
    } else {
        vec![
            ("Ok".into(), vec![ts[0].clone()]),
            ("Err".into(), vec![ts[1].clone()]),
        ]
    };
    register_enum(&name, vs, Vec::new())
}

thread_local! {
    // Resource types of the module being lowered. Set once per `lower` call, so that the free
    // function `ir_ty` can resolve their names.
    static RESOURCES: std::cell::RefCell<HashMap<String, ResInfo>> = std::cell::RefCell::new(HashMap::new());
}

/// A candidate C `class`: field names and IR types (class-typed fields are class pointers).
#[derive(Clone)]
struct ClassInfo {
    fields: Vec<String>,
    tys: Vec<Ty>,
}

thread_local! {
    static CLASSES: std::cell::RefCell<HashMap<String, ClassInfo>> = std::cell::RefCell::new(HashMap::new());
    // Lowering code inside a `#![memory(rc)]` module (where class types may be named).
    static IN_RC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn class(name: &str) -> Option<ClassInfo> {
    CLASSES.with(|c| c.borrow().get(name).cloned())
}

/// The IR type of a class value: a pointer to its heap object. The pointee carries only the name
/// (`class:Name`); the object's full layout is `[count: u32, fields…]` (see `class_object`).
fn class_ptr(name: &str) -> Ty {
    ptr_to(Ty::Struct(format!("class:{name}"), Vec::new()))
}

/// The class name if `t` is a class value type.
fn class_of(t: &Ty) -> Option<String> {
    match t {
        Ty::Ptr { pointee, .. } => match pointee.as_ref() {
            Ty::Struct(n, _) => n.strip_prefix("class:").map(str::to_string),
            _ => None,
        },
        _ => None,
    }
}

fn class_object(name: &str) -> Ty {
    let info = class(name).expect("known class");
    let mut tys = vec![u32t()];
    tys.extend(info.tys);
    Ty::Struct(format!("class:{name}"), tys)
}

/// What a view shows (RFC-0006): elements, UTF-8 text (`str`) or a NUL-terminated C string
/// (`CStr`). Text and C-string views are bytes in memory but distinct types (S7).
#[derive(Clone, Copy, Debug, PartialEq)]
enum VKind {
    Elems,
    Str,
    CStr,
}

/// The source spelling of a view type, for messages and stored-view type names.
fn view_name(m: bool, et: &Ty, k: VKind) -> String {
    let inner = match k {
        VKind::Elems => format!("[{}]", ty_name(et)),
        VKind::Str => "str".into(),
        VKind::CStr => "CStr".into(),
    };
    format!("&{}{inner}", if m { "mut " } else { "" })
}

/// Candidate A: the IR type of a view stored in a resource field (`&[T]`, `&mut [T]`, `&str`, …)
/// or an `Option`/`Result` payload: element pointer and length. The names cannot be source names.
fn view_field_ty(m: bool, et: Ty, k: VKind) -> Ty {
    let name = match k {
        VKind::Elems if m => "&mut[]".to_string(),
        VKind::Elems => "&[]".to_string(),
        _ => view_name(m, &et, k),
    };
    Ty::Struct(name, vec![ptr_to(et), u32t()])
}

/// For a stored-view type: (mutable, element type, kind).
fn view_field(t: &Ty) -> Option<(bool, Ty, VKind)> {
    let Ty::Struct(n, fs) = t else { return None };
    let (m, k) = match n.as_str() {
        "&[]" => (false, VKind::Elems),
        "&mut[]" => (true, VKind::Elems),
        "&str" => (false, VKind::Str),
        "&mut str" => (true, VKind::Str),
        "&CStr" => (false, VKind::CStr),
        "&mut CStr" => (true, VKind::CStr),
        _ => return None,
    };
    match &fs[0] {
        Ty::Ptr { pointee, .. } => Some((m, (**pointee).clone(), k)),
        _ => None,
    }
}

/// The kind of view a `&T` names when `T` is a view type (`[T]`, `str`, `CStr`), with its element type.
fn view_target(t: &TyExpr, line: usize) -> R<Option<(Ty, VKind)>> {
    Ok(match t {
        TyExpr::Slice(et) => Some((ir_ty(et, line)?, VKind::Elems)),
        TyExpr::Named(n) if n == "str" => Some((u8t(), VKind::Str)),
        TyExpr::Named(n) if n == "CStr" => Some((u8t(), VKind::CStr)),
        _ => None,
    })
}

/// Whether `value` is a field of the same variable that `place` is a field of (`r.a` and `r.b`,
/// also through `*r`): a view copied between them stays in the holder that already keeps it.
fn same_holder(place: &Expr, value: &Expr) -> bool {
    fn root(e: &Expr) -> Option<&str> {
        match &e.kind {
            ExprKind::Var(n) => Some(n),
            ExprKind::Field(b, _) | ExprKind::Deref(b) => root(b),
            _ => None,
        }
    }
    matches!(value.kind, ExprKind::Field(..)) && root(place).is_some_and(|r| root(value) == Some(r))
}

/// Every expression in `stmts`, outermost first.
pub(super) fn each_expr<'e>(stmts: &'e [Stmt], f: &mut impl FnMut(&'e Expr)) {
    fn ex<'e>(e: &'e Expr, f: &mut impl FnMut(&'e Expr)) {
        f(e);
        match &e.kind {
            ExprKind::Int(..)
            | ExprKind::Float(..)
            | ExprKind::Bool(_)
            | ExprKind::Unit
            | ExprKind::Bytes(_)
            | ExprKind::Str(_)
            | ExprKind::Var(_) => {}
            ExprKind::Not(x)
            | ExprKind::Neg(x)
            | ExprKind::Cast(x, _)
            | ExprKind::ArrayRepeat(x, _)
            | ExprKind::ArrayRepeatN(x, _)
            | ExprKind::ConstText(_, x)
            | ExprKind::Inout(x)
            | ExprKind::MutBorrow(x)
            | ExprKind::Deref(x)
            | ExprKind::Field(x, _)
            | ExprKind::Try(x)
            | ExprKind::Await(x) => ex(x, f),
            ExprKind::Bin(_, a, b) | ExprKind::Index(a, b) | ExprKind::Span(a, b) => {
                ex(a, f);
                ex(b, f);
            }
            ExprKind::Range(a, b, c) => {
                ex(a, f);
                ex(b, f);
                ex(c, f);
            }
            ExprKind::Call(_, xs)
            | ExprKind::ArrayList(xs)
            | ExprKind::Static(_, _, xs)
            | ExprKind::Variant(_, _, xs) => xs.iter().for_each(|x| ex(x, f)),
            ExprKind::Method(r, _, xs) => {
                ex(r, f);
                xs.iter().for_each(|x| ex(x, f));
            }
            ExprKind::StructLit(_, fs) => fs.iter().for_each(|(_, x)| ex(x, f)),
            ExprKind::UnsafeBlock(st, x) => {
                each_expr(st, f);
                ex(x, f);
            }
            // RFC-0012 4.3: every branch of a joined value.
            ExprKind::Block(st, tail) => {
                each_expr(st, f);
                if let Some(t) = tail {
                    ex(t, f);
                }
            }
            ExprKind::If(c, t, els) => {
                ex(c, f);
                ex(t, f);
                if let Some(x) = els {
                    ex(x, f);
                }
            }
            ExprKind::Match(x, arms) => {
                ex(x, f);
                arms.iter().for_each(|(_, b)| ex(b, f));
            }
            ExprKind::Return(v) => {
                if let Some(v) = v {
                    ex(v, f);
                }
            }
            ExprKind::Break(_) | ExprKind::Continue(_) => {}
        }
    }
    for s in stmts {
        match s {
            Stmt::Let { init: e, .. }
            | Stmt::Expr(e)
            | Stmt::Tail(e)
            | Stmt::Return(Some(e), _) => ex(e, f),
            Stmt::Assign { target, value, .. } | Stmt::OpAssign { target, value, .. } => {
                ex(target, f);
                ex(value, f);
            }
            Stmt::If { cond, then, els } => {
                ex(cond, f);
                each_expr(then, f);
                each_expr(els, f);
            }
            Stmt::While { cond, body } => {
                ex(cond, f);
                each_expr(body, f);
            }
            Stmt::For {
                iter, end, body, ..
            } => {
                ex(iter, f);
                if let Some((e, _)) = end {
                    ex(e, f);
                }
                each_expr(body, f);
            }
            Stmt::Labeled(_, s) => each_expr(std::slice::from_ref(s), f),
            Stmt::Loop(b, _) | Stmt::Critical(b, _) | Stmt::Block(b) | Stmt::Unsafe(b) => {
                each_expr(b, f)
            }
            Stmt::Match { scrut, arms, .. } => {
                ex(scrut, f);
                arms.iter().for_each(|(_, b)| each_expr(b, f));
            }
            Stmt::Return(None, _) | Stmt::Break(..) | Stmt::Continue(..) | Stmt::Shared { .. } => {}
        }
    }
}

/// [`each_expr`] with each expression mutable: `f` sees an expression before its parts, and
/// what it leaves there is then walked.
pub(super) fn each_expr_mut(stmts: &mut [Stmt], f: &mut impl FnMut(&mut Expr)) {
    fn ex(e: &mut Expr, f: &mut impl FnMut(&mut Expr)) {
        f(e);
        match &mut e.kind {
            ExprKind::Int(..)
            | ExprKind::Float(..)
            | ExprKind::Bool(_)
            | ExprKind::Unit
            | ExprKind::Bytes(_)
            | ExprKind::Str(_)
            | ExprKind::Var(_) => {}
            ExprKind::Not(x)
            | ExprKind::Neg(x)
            | ExprKind::Cast(x, _)
            | ExprKind::ArrayRepeat(x, _)
            | ExprKind::ArrayRepeatN(x, _)
            | ExprKind::ConstText(_, x)
            | ExprKind::Inout(x)
            | ExprKind::MutBorrow(x)
            | ExprKind::Deref(x)
            | ExprKind::Field(x, _)
            | ExprKind::Try(x)
            | ExprKind::Await(x) => ex(x, f),
            ExprKind::Bin(_, a, b) | ExprKind::Index(a, b) | ExprKind::Span(a, b) => {
                ex(a, f);
                ex(b, f);
            }
            ExprKind::Range(a, b, c) => {
                ex(a, f);
                ex(b, f);
                ex(c, f);
            }
            ExprKind::Call(_, xs)
            | ExprKind::ArrayList(xs)
            | ExprKind::Static(_, _, xs)
            | ExprKind::Variant(_, _, xs) => xs.iter_mut().for_each(|x| ex(x, f)),
            ExprKind::Method(r, _, xs) => {
                ex(r, f);
                xs.iter_mut().for_each(|x| ex(x, f));
            }
            ExprKind::StructLit(_, fs) => fs.iter_mut().for_each(|(_, x)| ex(x, f)),
            ExprKind::UnsafeBlock(st, x) => {
                each_expr_mut(st, f);
                ex(x, f);
            }
            // RFC-0012 4.3: every branch of a joined value.
            ExprKind::Block(st, tail) => {
                each_expr_mut(st, f);
                if let Some(t) = tail {
                    ex(t, f);
                }
            }
            ExprKind::If(c, t, els) => {
                ex(c, f);
                ex(t, f);
                if let Some(x) = els {
                    ex(x, f);
                }
            }
            ExprKind::Match(x, arms) => {
                ex(x, f);
                arms.iter_mut().for_each(|(_, b)| ex(b, f));
            }
            ExprKind::Return(v) => {
                if let Some(v) = v {
                    ex(v, f);
                }
            }
            ExprKind::Break(_) | ExprKind::Continue(_) => {}
        }
    }
    for s in stmts {
        match s {
            Stmt::Let { init: e, .. }
            | Stmt::Expr(e)
            | Stmt::Tail(e)
            | Stmt::Return(Some(e), _) => ex(e, f),
            Stmt::Assign { target, value, .. } | Stmt::OpAssign { target, value, .. } => {
                ex(target, f);
                ex(value, f);
            }
            Stmt::If { cond, then, els } => {
                ex(cond, f);
                each_expr_mut(then, f);
                each_expr_mut(els, f);
            }
            Stmt::While { cond, body } => {
                ex(cond, f);
                each_expr_mut(body, f);
            }
            Stmt::For {
                iter, end, body, ..
            } => {
                ex(iter, f);
                if let Some((e, _)) = end {
                    ex(e, f);
                }
                each_expr_mut(body, f);
            }
            Stmt::Labeled(_, s) => each_expr_mut(std::slice::from_mut(&mut **s), f),
            Stmt::Loop(b, _) | Stmt::Critical(b, _) | Stmt::Block(b) | Stmt::Unsafe(b) => {
                each_expr_mut(b, f)
            }
            Stmt::Match { scrut, arms, .. } => {
                ex(scrut, f);
                arms.iter_mut().for_each(|(_, b)| each_expr_mut(b, f));
            }
            Stmt::Return(None, _) | Stmt::Break(..) | Stmt::Continue(..) | Stmt::Shared { .. } => {}
        }
    }
}

/// Every statement in `stmts`, nested ones included (not those of `unsafe { … }` value blocks).
pub(super) fn each_stmt<'e>(stmts: &'e [Stmt], f: &mut impl FnMut(&'e Stmt)) {
    for s in stmts {
        f(s);
        match s {
            Stmt::If { then, els, .. } => {
                each_stmt(then, f);
                each_stmt(els, f);
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => each_stmt(body, f),
            Stmt::Labeled(_, s) => each_stmt(std::slice::from_ref(s.as_ref()), f),
            Stmt::Loop(b, _) | Stmt::Critical(b, _) | Stmt::Block(b) | Stmt::Unsafe(b) => {
                each_stmt(b, f)
            }
            Stmt::Match { arms, .. } => arms.iter().for_each(|(_, b)| each_stmt(b, f)),
            _ => {}
        }
    }
}

/// The variable a place or view expression reaches into, by syntax alone (`G` for `G[i]`,
/// `G.as_slice()`, `&mut G[a..b]`, `s.f.as_str().as_bytes()`).
fn syn_root(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Var(n) => Some(n),
        ExprKind::Index(b, _)
        | ExprKind::Range(b, ..)
        | ExprKind::Field(b, _)
        | ExprKind::Deref(b)
        | ExprKind::Inout(b)
        | ExprKind::MutBorrow(b) => syn_root(b),
        ExprKind::Method(r, m, _)
            if matches!(
                m.as_str(),
                "as_slice" | "as_mut_slice" | "as_str" | "as_bytes" | "to_bytes" | "get"
            ) =>
        {
            syn_root(r)
        }
        ExprKind::UnsafeBlock(st, x) if st.is_empty() => syn_root(x),
        _ => None,
    }
}

/// What each function may do to the mutable `global var`s, itself or through any function it
/// calls: name them at all (`reads`), and change them (`writes`: assign into one, lend it
/// `&mut`, call a method that changes a collection, which includes dropping its elements).
/// A function that may drop a value of a resource type (it builds one, binds, takes or returns
/// a type that may contain one, calls a function whose signature has such a type, or names a
/// global of such a type) may run its destructor: a call edge, also listed in `drops`. A call
/// of anything else that is not an extern or a built-in (no body known here) may change any
/// global: `*`. Stage 1 has no function pointers, and inside `critical` no interrupt handler
/// runs, so these are all the call edges. A package is lowered whole at link, so all its
/// functions are known there; and a call into an imported module cannot change the importer's
/// globals anyway: a mutable global is never `pub` (RFC-0008 S1) and imports form a DAG (U2),
/// so an imported function can neither name them nor call back into the importer.
struct Touches {
    reads: HashMap<String, HashSet<String>>,
    writes: HashMap<String, HashSet<String>>,
    drops: HashMap<String, HashSet<String>>,
    /// Each resource type with a destructor (`#[drop(f)]`) and that destructor's name.
    dtors: Vec<(String, String)>,
    /// Every `global var` (`Atomic` ones included) a function may name, itself or through its
    /// calls: kernels name none (RFC-0012 §4.7.3, `global_in_kernel`).
    any: HashMap<String, HashSet<String>>,
    /// Functions that may call foreign code (B3): a user `extern fn`, or a call whose callee
    /// may. Foreign code may re-enter the program through an export during such a call. The
    /// runtime's own imports (`@rand_seed`, the allocator) never re-enter and are never
    /// declared in source, so they are not here.
    foreign: HashSet<String>,
    /// The globals an enterable root (an `#[export]`) may name, and may change: what foreign
    /// code can reach by re-entering the program (`*`: anything).
    entered_reads: HashSet<String>,
    entered_writes: HashSet<String>,
}

fn global_touches(
    items: &[Item],
    fns: &[&FnDecl],
    globals: &HashMap<String, GlobalInfo>,
    sigs: &HashMap<String, Sig>,
) -> Touches {
    let mentions = |t: &TyExpr, names: &HashSet<String>| {
        let d = format!("{t:?}");
        names.iter().any(|n| d.contains(&format!("\"{n}\"")))
    };
    // Each type declaration's member types, to find the types that may contain a resource.
    let mut members: Vec<(&str, Vec<&TyExpr>)> = Vec::new();
    let mut global_tys: HashMap<&str, &TyExpr> = HashMap::new();
    for it in items {
        match it {
            Item::Resource { name, fields, .. } | Item::Struct { name, fields, .. } => {
                members.push((name, fields.iter().map(|(_, t)| t).collect()));
            }
            Item::Enum { name, variants, .. } => {
                members.push((name, variants.iter().flat_map(|(_, ts)| ts).collect()));
            }
            Item::Global { name, ty, .. } => {
                global_tys.insert(name, ty);
            }
            _ => {}
        }
    }
    let known: HashMap<&str, &FnDecl> = fns.iter().map(|f| (f.name.as_str(), *f)).collect();
    let sig_mentions = |f: &FnDecl, names: &HashSet<String>| {
        f.params.iter().any(|p| mentions(&p.ty, names)) || mentions(&f.ret, names)
    };
    let mut drops: HashMap<String, HashSet<String>> = HashMap::new();
    for it in items {
        let Item::Resource {
            name,
            drop: Some(d),
            ..
        } = it
        else {
            continue;
        };
        if !known.contains_key(d.as_str()) {
            continue;
        }
        // The types whose values may hold a `name`.
        let mut names: HashSet<String> = HashSet::from([name.clone()]);
        loop {
            let more: Vec<String> = members
                .iter()
                .filter(|(n, ts)| !names.contains(*n) && ts.iter().any(|t| mentions(t, &names)))
                .map(|(n, _)| n.to_string())
                .collect();
            if more.is_empty() {
                break;
            }
            names.extend(more);
        }
        for f in fns {
            let mut may = sig_mentions(f, &names);
            each_expr(&f.body, &mut |e| match &e.kind {
                ExprKind::StructLit(n, _) | ExprKind::Variant(Some(n), ..) => {
                    may |= names.contains(n)
                }
                ExprKind::Static(t, ..) => may |= mentions(t, &names),
                ExprKind::Call(c, _) => {
                    may |= known
                        .get(c.as_str())
                        .is_some_and(|g| sig_mentions(g, &names))
                }
                ExprKind::Var(v) => {
                    may |= global_tys
                        .get(v.as_str())
                        .is_some_and(|t| mentions(t, &names))
                }
                _ => {}
            });
            let mut lets = |st: &[Stmt]| {
                each_stmt(st, &mut |s| {
                    if let Stmt::Let { ty: Some(t), .. } = s {
                        may |= mentions(t, &names);
                    }
                })
            };
            lets(&f.body);
            // Statements of `{ … }` branch values (RFC-0012 4.3) are not reached by `each_stmt`.
            let mut inner = Vec::new();
            each_expr(&f.body, &mut |e| {
                if let ExprKind::Block(st, _) = &e.kind {
                    inner.push(st);
                }
            });
            for st in inner {
                lets(st);
            }
            if may {
                drops.entry(f.name.clone()).or_default().insert(d.clone());
            }
        }
    }
    let is_global = |n: &str| globals.get(n).is_some_and(|i| i.mutable && !i.atomic);
    let write = |x: &Expr, w: &mut HashSet<String>| {
        if let Some(g) = syn_root(x).filter(|g| is_global(g)) {
            w.insert(g.to_string());
        }
    };
    let targets = |st: &[Stmt], w: &mut HashSet<String>| {
        each_stmt(st, &mut |s| match s {
            Stmt::Assign { target, .. } | Stmt::OpAssign { target, .. } => write(target, w),
            Stmt::For { iter, .. } => {
                if let ExprKind::MutBorrow(x) = &iter.kind {
                    write(x, w);
                }
            }
            _ => {}
        });
    };
    // The enterable roots (RFC-0012 §4.7.3 B3, RFC-0014 §4.3): foreign code may call back
    // into any export while an extern it was called through runs (in a C library: framework
    // and looper callbacks), and into every function whose C address it was given
    // (`export_addr`). A foreign-reaching call counts as what these may do (`entered_*`).
    let mut reentry: HashSet<String> = HashSet::new();
    // #161: a function used as a value (its address flows anywhere but a direct call) may
    // reach foreign code by routes the frontend cannot follow (a local, a call result, an
    // array element, a struct field, a raw pointer to it), so it is an enterable root: foreign
    // code may call it during an extern call, like an export. Rule B applies only at calls
    // that may reach foreign code, so a program without them is not affected.
    {
        for f in fns {
            if f.attrs.export.is_some() {
                reentry.insert(f.name.clone());
            }
            each_expr(&f.body, &mut |e| {
                if let ExprKind::Call(n, args) = &e.kind
                    && n == "export_addr"
                    && let [
                        Expr {
                            kind: ExprKind::Var(t),
                            ..
                        },
                    ] = args.as_slice()
                    && known.contains_key(t.as_str())
                {
                    reentry.insert(t.clone());
                }
                if let ExprKind::Var(t) = &e.kind
                    && known.contains_key(t.as_str())
                {
                    reentry.insert(t.clone());
                }
            });
        }
    }
    let mut reads: HashMap<String, HashSet<String>> = HashMap::new();
    let mut writes: HashMap<String, HashSet<String>> = HashMap::new();
    let mut any: HashMap<String, HashSet<String>> = HashMap::new();
    let mut calls: HashMap<String, HashSet<String>> = HashMap::new();
    let mut foreign: HashSet<String> = HashSet::new();
    for f in fns {
        let (mut r, mut w, mut c) = (HashSet::new(), HashSet::new(), HashSet::new());
        let (mut a, mut fo) = (HashSet::new(), false);
        each_expr(&f.body, &mut |e| match &e.kind {
            ExprKind::Var(n) if is_global(n) => {
                r.insert(n.clone());
                a.insert(n.clone());
            }
            ExprKind::Var(n) if globals.get(n).is_some_and(|i| i.mutable) => {
                a.insert(n.clone());
            }
            ExprKind::MutBorrow(x) | ExprKind::Inout(x) => write(x, &mut w),
            ExprKind::Method(x, m, _)
                if colls::MUTATING.contains(&m.as_str()) || m == "as_mut_slice" =>
            {
                write(x, &mut w)
            }
            ExprKind::UnsafeBlock(st, _) | ExprKind::Block(st, _) => targets(st, &mut w),
            ExprKind::Call(n, _) => {
                if known.contains_key(n.as_str()) {
                    c.insert(n.clone());
                } else if sigs.get(n).is_some_and(|s| s.ext) {
                    fo |= !runtime_import(n, &sigs[n]);
                } else if !is_builtin_call(n) {
                    w.insert("*".to_string());
                    // A task operation (`f::poll`) runs `f`'s body or drops its state.
                    match n.split_once("::").filter(|(t, _)| known.contains_key(t)) {
                        Some((t, _)) => {
                            c.insert(t.to_string());
                        }
                        None => fo = true,
                    }
                }
            }
            _ => {}
        });
        targets(&f.body, &mut w);
        c.extend(drops.get(&f.name).into_iter().flatten().cloned());
        reads.insert(f.name.clone(), r);
        writes.insert(f.name.clone(), w);
        any.insert(f.name.clone(), a);
        calls.insert(f.name.clone(), c);
        if fo {
            foreign.insert(f.name.clone());
        }
    }
    loop {
        let more: Vec<String> = fns
            .iter()
            .filter(|f| {
                !foreign.contains(&f.name) && calls[&f.name].iter().any(|c| foreign.contains(c))
            })
            .map(|f| f.name.clone())
            .collect();
        if more.is_empty() {
            break;
        }
        foreign.extend(more);
    }
    for map in [&mut reads, &mut writes, &mut any] {
        let mut changed = true;
        while changed {
            changed = false;
            for f in fns {
                let add: Vec<String> = calls[&f.name]
                    .iter()
                    .flat_map(|c| map[c].iter().cloned())
                    .filter(|g| !map[&f.name].contains(g))
                    .collect();
                if !add.is_empty() {
                    changed = true;
                    map.get_mut(&f.name).unwrap().extend(add);
                }
            }
        }
    }
    // What a function changes it also names.
    for (f, w) in &writes {
        reads.get_mut(f).unwrap().extend(w.iter().cloned());
    }
    // What foreign code may do when it re-enters the program during an extern call: what
    // the enterable roots may do (every export, and in a C library every `export_addr`
    // target; RFC-0012 §4.7.3 B3, RFC-0014 §4.3).
    let (mut entered_reads, mut entered_writes) = (HashSet::new(), HashSet::new());
    for f in &reentry {
        entered_reads.extend(reads[f].iter().cloned());
        entered_writes.extend(writes[f].iter().cloned());
    }
    let dtors = items
        .iter()
        .filter_map(|it| match it {
            Item::Resource {
                name,
                drop: Some(d),
                ..
            } => Some((name.clone(), d.clone())),
            _ => None,
        })
        .collect();
    Touches {
        reads,
        writes,
        drops,
        dtors,
        any,
        foreign,
        entered_reads,
        entered_writes,
    }
}

/// The imports the compiler adds to a module by itself, which no source item but the extern may
/// name (#168): `@rand_seed`, read by a seeded `Map`'s generated functions.
pub(crate) const GENERATED_IMPORTS: &[&str] = &["rand_seed"];

/// Whether an `extern fn` is one of the imports that Onuri's own runtimes define (the native runtimes of cg-x64, cg-a64 and
/// cg-thumb, and the interpreter's hosts for them): they call no program code, so they never
/// re-enter it and are not foreign-reaching (RFC-0012 §4.7.3, "runtime imports that cannot
/// re-enter"). `@rand_seed` and the allocator are generated, never declared in source. An
/// interrupt taken during `wfi` runs in interrupt context, which E8 covers. Every other
/// `extern fn` (a C library, `dom_*`, `ui_*`) is foreign-reaching, and so is one of these
/// names declared with another signature. In a C library (RFC-0014) none is exempt: each
/// extern of a `.so` is a host import.
fn runtime_import(name: &str, sig: &Sig) -> bool {
    // In a C library every extern is a real host import, which may call back (RFC-0014), and
    // so is an `#[import(c = …)]` in any program, whatever its name (RFC-0011 4.5).
    if c_library() || boundary::c_import(name) {
        return false;
    }
    let params: Option<Vec<Ty>> = sig
        .params
        .iter()
        .map(|p| match &p.pty {
            PTy::Val(t) if p.mode == Mode::Let => Some(t.clone()),
            _ => None,
        })
        .collect();
    params.is_some_and(|ps| runtime_import_types(name, &ps, &sig.ret))
}

/// [`runtime_import`] on an extern's IR types (the IR borrow check reads it from the module;
/// the caller decides whether the program is a C library, where none is exempt).
pub(crate) fn runtime_import_types(name: &str, params: &[Ty], ret: &Ty) -> bool {
    let i = Ty::Int {
        signed: true,
        bits: 32,
    };
    let (u, u64t) = (u32t(), u64t());
    let ptr = |t: Ty| Ty::Ptr {
        volatile: false,
        pointee: Box::new(t),
        space: Space::Private,
    };
    let want: (Vec<Ty>, Ty) = match name {
        "input_len" => (vec![], u.clone()),
        "input" => (vec![u.clone()], u.clone()),
        "output" | "uart_start" => (vec![u.clone()], Ty::Unit),
        "clock_now_ms" | "rand_seed" => (vec![], u64t.clone()),
        "net_accept" => (vec![], i.clone()),
        "net_recv" | "net_send" => (vec![i.clone(), ptr(u8t()), u.clone()], u.clone()),
        "net_try_recv" => (vec![i.clone(), ptr(u8t()), u.clone()], i.clone()),
        "net_emit" => (vec![i.clone(), u.clone(), u.clone()], Ty::Unit),
        "net_reject" | "net_close" => (vec![i.clone()], Ty::Unit),
        "net_wait" => (vec![ptr(i.clone()), u.clone(), u64t], u.clone()),
        "wfi" => (vec![], Ty::Unit),
        "timer_start" => (vec![u.clone(), u], Ty::Unit),
        _ => return false,
    };
    params == want.0.as_slice() && *ret == want.1
}

/// The entry guard word (RFC-0012 §4.7.3): nonzero while a foreign-reaching call runs under a
/// live borrow of a global. Zero-initialized static data; no init step (A6).
const GUARD: &str = "@guard.entry";

/// Trap code of `reentrant_entry`: a root entered while the guard is set (RFC-0005 §4.8 codes;
/// 1 is an `Err` returned from `#[entry]`).
pub const TRAP_REENTRANT_ENTRY: u32 = 2;

/// Brackets, in each function of `sites`, every call on one of its lines that may reach
/// foreign code (an extern not in `exempt`, or a function, generated method or destructor
/// that may call one) with the entry guard: the word is saved, set, and restored after the
/// call (RFC-0012 §4.7.3). Running on the IR, it sees the calls the frontend adds for drops at
/// scope ends and inside collection methods as well as the written ones.
fn guard_calls(m: &mut ir::Module, sites: &[(String, HashSet<usize>)], exempt: &HashSet<String>) {
    let mut foreign: HashSet<String> = m
        .fns
        .iter()
        .filter(|f| {
            f.blocks
                .iter()
                .flat_map(|b| &b.insts)
                .any(|i| matches!(&i.op, Op::CallExtern(e, _) if !exempt.contains(e)))
        })
        .map(|f| f.name.clone())
        .collect();
    loop {
        let more: Vec<String> = m
            .fns
            .iter()
            .filter(|f| !foreign.contains(&f.name))
            .filter(|f| {
                f.blocks
                    .iter()
                    .flat_map(|b| &b.insts)
                    .any(|i| matches!(&i.op, Op::Call(c, _) if foreign.contains(c)))
            })
            .map(|f| f.name.clone())
            .collect();
        if more.is_empty() {
            break;
        }
        foreign.extend(more);
    }
    let mut n = 0usize;
    for (name, lines) in sites {
        let Some(f) = m.fns.iter_mut().find(|f| &f.name == name) else {
            continue;
        };
        let mut added = Vec::new();
        for b in &mut f.blocks {
            let mut out = Vec::with_capacity(b.insts.len());
            for i in std::mem::take(&mut b.insts) {
                let reaches = match &i.op {
                    Op::Call(c, _) => foreign.contains(c),
                    Op::CallExtern(e, _) => !exempt.contains(e),
                    _ => false,
                };
                if !(reaches && lines.contains(&i.line)) {
                    out.push(i);
                    continue;
                }
                n += 1;
                let (p, old, one) = (
                    format!("%guard.p{n}"),
                    format!("%guard.old{n}"),
                    format!("%guard.one{n}"),
                );
                let line = i.line;
                let mk = |d: Option<&str>, op| Inst {
                    dest: d.map(str::to_string),
                    op,
                    line,
                };
                let before = [
                    mk(Some(&p), Op::GlobalAddr(GUARD.into())),
                    mk(Some(&old), Op::AtomicLoad(p.clone())),
                    mk(Some(&one), Op::Const(u32t(), ir::Lit::Int(1))),
                    mk(None, Op::AtomicStore(p.clone(), one.clone())),
                ];
                let after = mk(None, Op::AtomicStore(p, old));
                added.extend(before.iter().cloned());
                added.push(after.clone());
                out.extend(before);
                out.push(i);
                out.push(after);
            }
            b.insts = out;
        }
        borrowck::rewrote(name, added, []);
    }
}

/// Puts the entry guard's check at the start of every root in `roots` (RFC-0012 §4.7.3): when
/// the guard word is set, the root was entered during a foreign-reaching call that holds a
/// borrow of a global it touches, and it traps with `reentrant_entry` before running any code.
fn guard_roots(m: &mut ir::Module, roots: &[String]) {
    for f in m.fns.iter_mut().filter(|f| roots.contains(&f.name)) {
        let entry = &mut f.blocks[0];
        let (allocs, rest): (Vec<Inst>, Vec<Inst>) = std::mem::take(&mut entry.insts)
            .into_iter()
            .partition(|i| matches!(i.op, Op::StackAlloc(_)));
        let line = f.line;
        let inst = |d: &str, op| Inst {
            dest: Some(d.to_string()),
            op,
            line,
        };
        let mut insts = allocs;
        let check = [
            inst("%guard.p", Op::GlobalAddr(GUARD.into())),
            inst("%guard.v", Op::AtomicLoad("%guard.p".into())),
            inst("%guard.z", Op::Const(u32t(), ir::Lit::Int(0))),
            inst(
                "%guard.on",
                Op::Cmp(CmpOp::Ne, "%guard.v".into(), "%guard.z".into()),
            ),
        ];
        borrowck::rewrote(&f.name, check.iter().cloned(), []);
        insts.extend(check);
        let body = ir::Block {
            label: "guard.ok".into(),
            params: Vec::new(),
            insts: rest,
            term: std::mem::replace(
                &mut entry.term,
                Term::CondBr(
                    "%guard.on".into(),
                    ("guard.trap".into(), Vec::new()),
                    ("guard.ok".into(), Vec::new()),
                ),
            ),
            term_line: entry.term_line,
        };
        entry.insts = insts;
        let trap = ir::Block {
            label: "guard.trap".into(),
            params: Vec::new(),
            insts: Vec::new(),
            term: Term::Trap(Some(TRAP_REENTRANT_ENTRY)),
            term_line: line,
        };
        f.blocks.insert(1, trap);
        f.blocks.insert(2, body);
    }
}

/// B3 (RFC-0012 §4.7.3, RFC-0011 N9): a borrow of `g` live across a call that may run foreign
/// code, while an export that foreign code may call re-enters and uses `g`.
fn foreign_err(g: &str, line: usize, rule: &str) -> Diag {
    err(
        line,
        format!(
            "`{g}` is borrowed across a call that may run foreign code (an `extern fn`, or a function that calls one), and foreign code may re-enter the program through an `#[export]`, or a function whose address it was given, that uses `{g}`; end the borrow before the call, or copy what the call needs first"
        ),
    )
    .with("rule", rule)
}

/// What a scope-end drop's destructor may do to the `global var` `g`, for the message of a
/// scope-end drop rule (`for_body_drop`, `view_holder_drop`) or, under rule B, of
/// `foreign_call_under_global_borrow` (RFC-0012 §4.7.3 B3).
fn drop_how(rule: &str, g: &str) -> String {
    if rule == "foreign_call_under_global_borrow" {
        format!(
            "may run foreign code (an `extern fn`, or a function that calls one), which may re-enter the program through an `#[export]`, or a function whose address it was given, that may change `{g}`"
        )
    } else {
        format!("may change `{g}`")
    }
}

/// Every source line the statements `st` span: the lines of their expressions and of their
/// `break`, `continue` and `return` statements (where a scope's drops are emitted), nested
/// blocks and block values included. The entry guard brackets the foreign-reaching calls on
/// these lines (`guard_calls`).
fn stmt_lines(st: &[Stmt], out: &mut Vec<usize>) {
    each_stmt(st, &mut |s| match s {
        Stmt::Break(_, l) | Stmt::Continue(_, l) | Stmt::Return(_, l) => out.push(*l),
        _ => {}
    });
    let mut inner = Vec::new();
    each_expr(st, &mut |x| {
        out.push(x.line);
        if let ExprKind::Block(b, _) | ExprKind::UnsafeBlock(b, _) = &x.kind {
            inner.push(b);
        }
    });
    for b in inner {
        each_stmt(b, &mut |s| match s {
            Stmt::Break(_, l) | Stmt::Continue(_, l) | Stmt::Return(_, l) => out.push(*l),
            _ => {}
        });
    }
}

/// Assigning over a `global var` drops its old value in place; a destructor that run may not
/// touch that global (`rule`: `global_reentrant_drop`, or rule B's foreign form). ADR-0040.
fn global_assign_drop(g: &str, rule: &'static str, line: usize) -> Diag {
    let how = if rule == "global_reentrant_drop" {
        format!("may itself use `{g}`")
    } else {
        format!(
            "may run foreign code (an `extern fn`, or a function that calls one), which may re-enter the program through an `#[export]` that uses `{g}`"
        )
    };
    err(
        line,
        format!(
            "assigning over the `global var` `{g}` drops its old value in place, and a destructor of what it holds {how} (and so see elements already dropped, or drop them a second time); take the elements out first (`{g}.clear()`, or `pop`/`remove` in a loop) instead of assigning, or keep the destructor from using `{g}`"
        ),
    )
    .with("rule", rule)
}

/// B1 (RFC-0012 §4.7.1): a `global var` place of a movable type is never moved from.
fn move_out_of_global(n: &str, line: usize) -> Diag {
    err(
        line,
        format!(
            "cannot move `{n}` out of a global: a global is never left moved-from; empty it in place with `{n}.clear()` or `{n} = …::new()`, work on it with `match &mut {n} {{ … }}`, or take its value with `mem::take(&mut {n})` (leaving it empty) or `mem::replace(&mut {n}, v)`"
        ),
    )
    .with("rule", "move_out_of_global")
}

/// `&e` of a value that holds a view or reference (RFC-0012 4.5, pass 3 F2).
fn temp_holds_view(name: &str, ty: Option<&Ty>, line: usize) -> Diag {
    let src = super::temps::source_of(name).unwrap_or_default();
    let what = match ty {
        Some(t) => format!(
            "`{src}` gives a `{}`, which holds a view or reference",
            ty_name(t)
        ),
        None => format!("`{src}` gives a view or reference"),
    };
    err(
        line,
        format!(
            "{what}: `&` of it would make a temporary that holds a borrow nothing names, which stage 2 does not allow (RFC-0012 4.5). Bind it: `let v = {src};`, then use `v` (or `&v`)"
        ),
    )
    .with("rule", "temporary_holds_view")
}

/// Whether a resource type holds a view (directly).
fn holds_view(t: &Ty) -> bool {
    matches!(t, Ty::Struct(_, fs) if fs.iter().any(|f| view_field(f).is_some()))
}

/// Whether a value of type `t` can hold a view or reference anywhere inside it (a collection owns
/// its buffer: only its elements count).
fn holds_ref(t: &Ty) -> bool {
    if view_field(t).is_some() {
        return true;
    }
    if let Some(c) = colls::coll_of(t) {
        return holds_ref(&c.elem) || holds_ref(&c.key) || holds_ref(&c.val);
    }
    match t {
        Ty::Ptr { .. } => true,
        Ty::Struct(_, fs) => fs.iter().any(holds_ref),
        Ty::Array(e, _) => holds_ref(e),
        _ => false,
    }
}

/// The binding the borrow check records for a name of type `t` before it is lowered (only its
/// type is ever asked): a view, a reference (`ptr`, bound like its referent) or a value.
fn chk_binding(t: Ty, mutable: bool) -> Binding {
    let d = || "%chk".to_string();
    if let Some((m, et, k)) = view_field(&t) {
        return Binding::Slice(d(), et, d(), m, k);
    }
    let t = match t {
        Ty::Ptr { pointee, .. } => *pointee,
        t => t,
    };
    match t {
        t @ Ty::Struct(..) => Binding::Res {
            slot: d(),
            ty: t,
            mutable,
            owner: None,
        },
        t => Binding::Slot(d(), t, mutable),
    }
}

/// The types of the names `p` binds against a value of type `ty`, in `pat_names` order (`None`
/// where it cannot be told).
fn pat_tys(p: &Pat, ty: &Ty, out: &mut Vec<Option<Ty>>) {
    match p {
        Pat::Bind(_) => out.push(Some(ty.clone())),
        Pat::Wild | Pat::Unit => {}
        Pat::Variant(_, v, subs) => {
            let ts = variants_of(ty)
                .and_then(|vs| vs.into_iter().find(|(x, _)| x == v))
                .map(|(_, ts)| ts);
            for (k, s) in subs.iter().enumerate() {
                match ts.as_ref().and_then(|ts| ts.get(k)) {
                    Some(t) => pat_tys(s, t, out),
                    None => {
                        let mut n = Vec::new();
                        pat_names(s, &mut n);
                        out.extend(n.iter().map(|_| None));
                    }
                }
            }
        }
    }
}

thread_local! {
    // Distinct text literals of the module being lowered, in order: `@str.N` (RFC-0006).
    static TEXTS: std::cell::RefCell<Vec<Vec<u8>>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The consts lowered to read-only data (RFC-0012 4.1), by name: `None` for an array of
    /// scalars, `Some(n)` for a table of `n` texts.
    static CONST_TABLES: std::cell::RefCell<HashMap<String, Option<u64>>> = std::cell::RefCell::new(HashMap::new());
}

/// The read-only global holding text literal `bs`; identical literals share one.
fn text_global(bs: &[u8]) -> String {
    TEXTS.with(|t| {
        let mut t = t.borrow_mut();
        let k = t.iter().position(|x| x == bs).unwrap_or_else(|| {
            t.push(bs.to_vec());
            t.len() - 1
        });
        text_name(k)
    })
}

/// The name of the `rodata` global that holds the `k`-th distinct text literal.
fn text_name(k: usize) -> String {
    format!("@str.{k}")
}

/// `g` is the `rodata` global of a text literal of the module being lowered: one whose bytes
/// are registered (it is emitted with `bytes: Some(…)`).
fn is_text_rodata(g: &str) -> bool {
    TEXTS.with(|t| (0..t.borrow().len()).any(|k| text_name(k) == g))
        || g.strip_prefix('@').is_some_and(|n| {
            let n = n.strip_suffix(".text").unwrap_or(n);
            is_const_table(n)
        })
}

/// `n` names a const stored as read-only data (RFC-0012 4.1): an array of scalars or a table
/// of text. Like a text literal, it is static and never changes.
fn is_const_table(n: &str) -> bool {
    CONST_TABLES.with(|c| c.borrow().contains_key(n))
}

/// "expected `&str`, found `&[u8]`" with the conversion that S7 allows.
fn view_mismatch(line: usize, et: &Ty, k: VKind, ft: &Ty, fk: VKind) -> Diag {
    let hint = match (k, fk) {
        (VKind::Str, VKind::Elems) => "; bytes become text only through `text::from_utf8` (S7)",
        (VKind::Elems, VKind::Str) => "; use `s.as_bytes()` for the bytes of text",
        (VKind::Elems, VKind::CStr) => "; use `c.to_bytes()` for the bytes of a C string",
        (VKind::CStr, _) => "; make a `&CStr` with `CStr::from_bytes_with_nul`",
        _ => "",
    };
    err(
        line,
        format!(
            "expected `{}`, found `{}`{hint}",
            view_name(false, et, k),
            view_name(false, ft, fk)
        ),
    )
}

/// Built-ins that make views of bytes (RFC-0006); the other `text.*` functions are `text.onu`.
/// Built-in functions called by a bare name (`addr_of(x)`): lowering treats a call of one of
/// these names as the built-in, so no function, extern or exported symbol may take the name.
pub const BUILTIN_FNS: &[&str] = &[
    "addr_of",
    "export_addr",
    "jnix_register",
    "jnix_trap",
    "jnix_env_call",
];

/// `mem::take(&mut p)` and `mem::replace(&mut p, v)` (RFC-0012 §4.7.1): the only ways to take a
/// movable value out of a place that must stay whole, such as a `global var` (B1).
pub const MEM_FNS: &[&str] = &["mem::take", "mem::replace"];

/// Built-in types a program may define itself: lowering supplies one only when no item of
/// the program has its name. In a package the root's items keep bare IR names, so a root
/// type of such a name would replace the built-in in every module at link while each
/// module's own check still sees the built-in; `modules` rejects such a root type.
pub const BUILTIN_TYPES: &[&str] = &["Waker"];

/// Whether a call of `name` is lowered as a built-in rather than a call of an item.
pub fn is_builtin_call(name: &str) -> bool {
    BUILTIN_FNS.contains(&name)
        || name.starts_with("gpu::")
        || MEM_FNS.contains(&name)
        || TEXT_BUILTINS.contains(&name)
}

const TEXT_BUILTINS: &[&str] = &[
    "text.from_utf8",
    "text.from_utf8_unchecked",
    "CStr.from_bytes_with_nul",
];

/// `Option<&str>` / `Result<&str, Utf8Error>` / `Result<&CStr, CStrError>`.
fn text_enum(g: &str, k: VKind, line: usize) -> R<Ty> {
    let name = if k == VKind::Str { "str" } else { "CStr" };
    let view = TyExpr::Ref(false, Box::new(TyExpr::Named(name.into())));
    if g == "Option" {
        return builtin_enum(g, &[&view], line);
    }
    let e = TyExpr::Named(
        if k == VKind::Str {
            "Utf8Error"
        } else {
            "CStrError"
        }
        .into(),
    );
    builtin_enum(g, &[&view, &e], line)
}

/// A must-use result that was dropped (RFC-0005 S4).
fn text_unused(line: usize, what: &str) -> Diag {
    Diag::new(
        "unused_result",
        line,
        format!(
            "the result of {what} must be used (RFC-0005 S4): `match` it, `if let` it or bind it with `let`"
        ),
    )
}

fn resource(name: &str) -> Option<ResInfo> {
    RESOURCES.with(|r| r.borrow().get(name).cloned())
}

pub fn ir_ty(t: &TyExpr, line: usize) -> R<Ty> {
    let ty = ir_ty_of(t, line)?;
    fits_target(&ty, line)?;
    Ok(ty)
}

/// The largest object the targets hold: their sizes are 32-bit (RFC-0012 4.1).
const OBJECT_LIMIT: u64 = 1 << 31;

/// Size and alignment in bytes with natural alignment, pointers 8 bytes (the widest target),
/// as checked arithmetic: `None` past `u64`.
fn obj_size(t: &Ty) -> Option<(u64, u64)> {
    Some(match t {
        Ty::Int { bits, .. } | Ty::Float { bits } => ((*bits as u64) / 8, (*bits as u64) / 8),
        Ty::Bool => (1, 1),
        Ty::Unit => (0, 1),
        Ty::Ptr { .. } | Ty::FnPtr(_) => (8, 8),
        Ty::Array(e, n) => {
            let (s, a) = obj_size(e)?;
            (s.checked_mul(*n)?, a)
        }
        Ty::Struct(_, fs) => {
            let (mut at, mut al) = (0u64, 1u64);
            for f in fs {
                let (s, a) = obj_size(f)?;
                at = at.checked_next_multiple_of(a)?.checked_add(s)?;
                al = al.max(a);
            }
            (at.checked_next_multiple_of(al)?, al)
        }
    })
}

/// The most nodes an IR type may have (ADR-0042 decision 10): its scalars, arrays, structs,
/// pointers and function pointers, counted with every field written out, as IR spells a
/// struct type. A struct of two fields of the previous struct doubles at each level, so
/// twenty lines of source made a type of two million nodes, which every instruction that
/// names it copies. The largest type in the repository has 98 nodes; a type over the limit
/// is a compile error.
pub const TYPE_NODES_LIMIT: u64 = 1 << 14;

/// The nodes of `t`, counted until they pass `limit` (so the count costs at most that).
fn ty_nodes(t: &Ty, limit: u64) -> u64 {
    fn walk(t: &Ty, n: &mut u64, limit: u64) {
        *n += 1;
        if *n > limit {
            return;
        }
        match t {
            Ty::Array(e, _) => walk(e, n, limit),
            Ty::Struct(_, fs) => fs.iter().for_each(|f| walk(f, n, limit)),
            Ty::Ptr { pointee, .. } => walk(pointee, n, limit),
            Ty::FnPtr(sig) => {
                sig.params.iter().for_each(|p| walk(p, n, limit));
                walk(&sig.ret, n, limit);
            }
            _ => {}
        }
    }
    let mut n = 0;
    walk(t, &mut n, limit);
    n
}

/// An object of type `t` fits the targets' 32-bit sizes: at most 2^31 bytes, nested arrays,
/// struct fields (with padding) and fixed collections' inline storage counted in full. Its
/// type has at most [`TYPE_NODES_LIMIT`] nodes.
fn fits_target(t: &Ty, line: usize) -> R<()> {
    if ty_nodes(t, TYPE_NODES_LIMIT) > TYPE_NODES_LIMIT {
        return Err(err(
            line,
            format!(
                "`{}` is a type of more than {TYPE_NODES_LIMIT} parts (its fields, written out, as IR writes a struct type; ADR-0042): nest fewer structs by value",
                ty_name(t)
            ),
        )
        .with("rule", "type_too_large"));
    }
    match obj_size(t) {
        Some((s, _)) if s <= OBJECT_LIMIT => Ok(()),
        s => Err(err(
            line,
            format!(
                "`{}` takes {} bytes, more than a 32-bit target holds in one object (2^31 bytes; RFC-0012 4.1)",
                ty_name(t),
                s.map_or("more than 2^64".to_string(), |(s, _)| s.to_string())
            ),
        )
        .with("rule", "object_too_large")),
    }
}

fn ir_ty_of(t: &TyExpr, line: usize) -> R<Ty> {
    Ok(match t {
        TyExpr::Unit => Ty::Unit,
        TyExpr::Named(n) if n == "str" || n == "CStr" => {
            return Err(err(
                line,
                format!("`{n}` is unsized: use it behind a reference, `&{n}`"),
            ));
        }
        TyExpr::Named(n) => match crate::parse::ty(n, line) {
            Ok(t) => t,
            Err(_) => match resource(n) {
                Some(info) => info.ty,
                None if class(n).is_some() => {
                    if !IN_RC.with(|c| c.get()) {
                        return Err(err(
                            line,
                            format!(
                                "class `{n}` can only be used inside a `#![memory(rc)]` module"
                            ),
                        ));
                    }
                    class_ptr(n)
                }
                None => {
                    return Err(err(
                        line,
                        format!("type `{n}` is not supported by the v0 frontend yet"),
                    ));
                }
            },
        },
        // RFC-0012 4.1 (B4): `[&str; N]` is only the type of a `const`, read by index.
        TyExpr::Array(e, _) if matches!(**e, TyExpr::Ref(..)) => {
            return Err(const_of_views(
                line,
                "an array of references (`[&str; N]`) is only the type of a `const`, read by index",
            ));
        }
        TyExpr::ArrayN(_, n) | TyExpr::StdN(_, _, n) => {
            return Err(err(
                line,
                format!("`{n}` is not a `const`: a length is a number or a `u32` const"),
            ));
        }
        TyExpr::Array(e, n) => {
            let et = ir_ty(e, line)?;
            if class_of(&et).is_some() {
                return Err(err(line, "arrays of class objects are not supported in v0"));
            }
            Ty::Array(Box::new(et), *n)
        }
        TyExpr::Ptr(space, inner) => Ty::Ptr {
            volatile: false,
            pointee: Box::new(ir_ty(inner, line)?),
            space: *space,
        },
        TyExpr::Generic(g, inner) if g == "Volatile" => {
            let pointee = ir_ty(inner, line)?;
            if !matches!(pointee, Ty::Int { .. }) {
                return Err(err(line, "`Volatile<T>` registers hold integers in v0"));
            }
            Ty::Ptr {
                volatile: true,
                pointee: Box::new(pointee),
                space: Space::Private,
            }
        }
        TyExpr::Ref(..) => {
            return Err(err(
                line,
                "references are only parameter types in this version",
            ));
        }
        TyExpr::Slice(_) => {
            return Err(err(line, "a view `[T]` can only be a parameter type"));
        }
        TyExpr::Generic(g, inner) if g == "Option" => builtin_enum(g, &[inner], line)?,
        TyExpr::Fn {
            params,
            ret,
            unsafe_fn,
            no_heap,
            ui_thread,
        } => boundary::fn_ptr_ty(params, ret, *unsafe_fn, *no_heap, *ui_thread, line)?,
        TyExpr::Std(g, args, n) => colls::std_ty(g, args, *n, line)?,
        TyExpr::Result(a, b) => builtin_enum("Result", &[a, b], line)?,
        TyExpr::Generic(g, _) => {
            return Err(err(
                line,
                format!("`{g}<…>` is not supported here by the v0 frontend yet"),
            ));
        }
    })
}

/// How a parameter is passed (spec/syntax-v0.md section 6, candidate B).
#[derive(Clone, Debug, PartialEq)]
enum PTy {
    /// A scalar (by value for `let`/`sink`, by pointer for `inout`).
    Val(Ty),
    /// A fixed array, always passed by pointer (no copy).
    Arr(Ty),
    /// A slice view `[T]` (or `&str`, `&CStr`): pointer to the first element plus a u32 length.
    Slice(Ty, VKind),
    /// A resource, passed by pointer: lent for `let`/`inout`, moved for `sink`.
    Res(Ty),
}

/// RFC-0013 §5.1: how each IR parameter of a lowered function is passed (the kinds of the
/// call side table, seen from the callee), in IR parameter order, `%ret.out` and `%ret.len`
/// included. The IR check reads it for parameter loans, ties and the escape rule.
fn bk_param_kinds(fname: &str, sig: &Sig) -> Vec<borrowck::ArgKind> {
    use borrowck::ArgKind;
    let mut out = Vec::new();
    for ps in &sig.params {
        let inout = ps.mode == Mode::Inout;
        let refk = if inout {
            ArgKind::Unique
        } else {
            ArgKind::Shared
        };
        match &ps.pty {
            PTy::Val(_) if !inout => out.push(ArgKind::Value),
            PTy::Val(_) | PTy::Arr(_) => out.push(refk),
            PTy::Slice(..) => out.extend([refk, ArgKind::Value]),
            PTy::Res(t) => {
                let own_dtor = matches!(t, Ty::Struct(n, _)
                    if resource(n).and_then(|i| i.drop).as_deref() == Some(fname));
                if ps.mode == Mode::Sink && !ps.by_ref && !own_dtor {
                    out.push(if is_copy(t) {
                        ArgKind::Copy
                    } else {
                        ArgKind::Owned
                    });
                } else if own_dtor {
                    out.push(ArgKind::Unique);
                } else {
                    out.push(refk);
                }
            }
        }
    }
    if matches!(sig.ret, Ty::Struct(..)) {
        out.push(ArgKind::Out);
    }
    if sig.ret_view {
        out.push(ArgKind::Out);
    }
    out
}

#[derive(Clone, Debug)]
struct PSig {
    pty: PTy,
    mode: Mode,
    /// Candidate A: the parameter is a reference (`&T`/`&mut T`), so call sites pass `&x`/`&mut x`.
    by_ref: bool,
}

struct Sig {
    params: Vec<PSig>,
    ret: Ty,
    ext: bool,
    /// Candidate A: the function returns a reference (`Some(mutable)`), tied by elision to its
    /// single reference parameter. `ret` is then the pointer type.
    ret_ref: Option<bool>,
    /// Candidate A: the reference returned is a view `&[T]`: `ret` is the element pointer and the
    /// length goes through a hidden last argument (`ptr<u32>`).
    ret_view: bool,
    /// A `#[must_use]` extern (RFC-0005 S4).
    must_use: bool,
    /// What the returned view shows (`&str` vs `&[u8]`).
    ret_kind: VKind,
    /// RFC-0006 built-ins (`text::from_utf8`): the result is an `Option`/`Result` holding a view
    /// that borrows from the single reference parameter, like a returned reference.
    ret_holds: bool,
}

/// Check a candidate A reference return type and give its IR type (a pointer).
/// v0 elision: exactly one reference parameter, which the result borrows from.
fn ref_return(f: &FnDecl, params: &[PSig], m: bool, inner: &TyExpr, cand: Candidate) -> R<Ty> {
    if cand != Candidate::A {
        return Err(err(f.line, "candidate B has no reference types"));
    }
    let refs: Vec<&PSig> = params.iter().filter(|p| p.by_ref).collect();
    if refs.is_empty() && !m && matches!(view_target(inner, f.line)?, Some((_, VKind::Str))) {
        // `&'static str`: it can only return text literals (see `return_ref`).
        return Ok(ptr_to(u8t()));
    }
    let [src] = refs.as_slice() else {
        return Err(err(
            f.line,
            "a function returning a reference needs exactly one reference parameter in v0",
        ));
    };
    if matches!(src.pty, PTy::Val(_)) && src.mode == Mode::Let {
        return Err(err(
            f.line,
            "v0 cannot return a reference borrowed from a `&` scalar parameter",
        ));
    }
    if m && src.mode != Mode::Inout {
        return Err(err(f.line, "returning `&mut` needs a `&mut` parameter"));
    }
    match view_target(inner, f.line)? {
        Some((et, _)) => Ok(ptr_to(et)),
        None => Ok(ptr_to(ir_ty(inner, f.line)?)),
    }
}

fn u8t() -> Ty {
    Ty::Int {
        signed: false,
        bits: 8,
    }
}

fn u32t() -> Ty {
    Ty::Int {
        signed: false,
        bits: 32,
    }
}

fn u64t() -> Ty {
    Ty::Int {
        signed: false,
        bits: 64,
    }
}

fn i32t() -> Ty {
    Ty::Int {
        signed: true,
        bits: 32,
    }
}

fn ptr_to(t: Ty) -> Ty {
    Ty::Ptr {
        volatile: false,
        pointee: Box::new(t),
        space: Space::Private,
    }
}

fn param_sig(p: &Param, line: usize, cand: Candidate) -> R<PSig> {
    if matches!(&p.ty, TyExpr::Unit) || matches!(&p.ty, TyExpr::Ref(_, t) if **t == TyExpr::Unit) {
        return Err(err(
            line,
            format!(
                "parameter `{}`: `()` carries no value; leave the parameter out (v0 uses `()` only as a payload, `Result<(), E>`)",
                p.name
            ),
        ));
    }
    // Candidate A spells the mode with the type: `&T` is `let`, `&mut T` is `inout`, and a
    // by-value resource is `sink`. Then both candidates share the lowering below.
    let (ty, mode, by_ref) = match (cand, &p.ty) {
        (Candidate::B | Candidate::C, TyExpr::Ref(..)) => {
            return Err(err(
                line,
                "candidate B has no reference types; use a `let`/`inout` parameter",
            ));
        }
        (Candidate::A, _) if p.mode != Mode::Let => {
            return Err(err(
                line,
                "candidate A has no parameter modes; use `&T` or `&mut T`",
            ));
        }
        (Candidate::A, TyExpr::Slice(_)) => {
            return Err(err(
                line,
                "candidate A passes views as `&[T]` or `&mut [T]`",
            ));
        }
        (Candidate::A, TyExpr::Ref(m, inner)) => (
            inner.as_ref(),
            if *m { Mode::Inout } else { Mode::Let },
            true,
        ),
        (Candidate::A, t) => {
            let is_res = matches!(ir_ty(t, line), Ok(Ty::Struct(..)));
            (t, if is_res { Mode::Sink } else { Mode::Let }, false)
        }
        (Candidate::B | Candidate::C, t) => (t, p.mode, false),
    };
    if mode == Mode::Inout && matches!(ir_ty(ty, line), Ok(t) if class_of(&t).is_some()) {
        return Err(err(
            line,
            "`inout` class parameters are not supported in v0; class objects are shared, so pass the object and change its fields",
        ));
    }
    let p = &Param {
        name: p.name.clone(),
        ty: ty.clone(),
        mode,
    };
    let pty = match &p.ty {
        TyExpr::Slice(_) if p.mode == Mode::Sink => {
            return Err(err(
                line,
                "a view `[T]` is passed as `let` or `inout`, not `sink`",
            ));
        }
        TyExpr::Named(n) if by_ref && (n == "str" || n == "CStr") => {
            PTy::Slice(u8t(), view_target(&p.ty, line)?.unwrap().1)
        }
        TyExpr::Slice(e) => match ir_ty(e, line)? {
            // ponytail: elem.addr on a pointer to an array steps into it, so a view of rows would
            // address elements, not rows; allow `[[T; N]]` once the IR has an unambiguous row step.
            Ty::Array(..) => {
                return Err(err(
                    line,
                    "views of arrays of arrays (`[[T; N]]`) are not supported in v0",
                ));
            }
            t => PTy::Slice(t, VKind::Elems),
        },
        t @ TyExpr::Array(..) => PTy::Arr(ir_ty(t, line)?),
        // RFC-0011 section 10.7, C1: a raw pointer that a function receives may be null, and
        // IR `ptr` never is, so it is an address (`u64`).
        t @ TyExpr::Ptr(Space::Private, _) if !by_ref => PTy::Val(boundary::raw_word(t, line)?),
        t => match ir_ty(t, line)? {
            rt @ Ty::Struct(..) => PTy::Res(rt),
            t => PTy::Val(t),
        },
    };
    Ok(PSig {
        pty,
        mode: p.mode,
        by_ref,
    })
}

/// The variable a place or view is rooted in (`buf` for `buf[1..3]`).
fn root(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Var(n) => Some(n),
        ExprKind::Index(b, _)
        | ExprKind::Range(b, ..)
        | ExprKind::Inout(b)
        | ExprKind::Field(b, _)
        | ExprKind::Deref(b)
        | ExprKind::Method(b, ..)
        | ExprKind::MutBorrow(b) => root(b),
        _ => None,
    }
}

#[derive(Clone)]
enum Binding {
    Value(String, Ty),
    /// Stack slot holding the value; the bool is whether it may be assigned.
    Slot(String, Ty, bool),
    /// A view (slice parameter, `let` view): element pointer, element type, length value,
    /// assignable, kind.
    Slice(String, Ty, String, bool, VKind),
    /// A resource in memory at `slot`. `owner` is its ownership id when this binding owns it
    /// (it must be moved or dropped exactly once); `None` when it is lent (`let`/`inout` parameter).
    Res {
        slot: String,
        ty: Ty,
        mutable: bool,
        owner: Option<String>,
    },
    /// Candidate C: a local holding one counted share of a class object (`slot` holds the pointer).
    Class {
        slot: String,
        ty: Ty,
        mutable: bool,
    },
}

struct GlobalInfo {
    atomic: bool,
    mutable: bool,
    ty: Ty,
}

/// How `call_touches` counts a foreign-reaching call (B3, RFC-0012 §4.7.3).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ChkMode {
    /// As touching what the program's exports touch: foreign code may re-enter through them.
    Normal,
    /// As touching nothing: tells a callee's own use of a global from a re-entry.
    Plain,
    /// As changing every global: an entry the compiler cannot see (the entry guard).
    Unseen,
}

struct Fx<'a> {
    /// See [`ChkMode`]; `Normal` outside `rule_b`.
    chk_mode: std::cell::Cell<ChkMode>,
    /// Lines of foreign-reaching calls made while a borrow of a global is live, which the
    /// entry guard brackets, and the globals so borrowed.
    guard_lines: HashSet<usize>,
    guarded: HashSet<String>,
    /// The line the function's own end-of-body drops (its locals, then its by-value
    /// parameters) are emitted on: its declaration line.
    end_line: usize,
    sigs: SigMap<'a>,
    /// Lowering a `no_heap` function, and a `ui_thread` one (calls through pointers check
    /// both, RFC-0011 4.2).
    no_heap: bool,
    ui_thread: bool,
    /// The pointer a call being lowered goes through (`call_indirect`, RFC-0011 4.2).
    pending_indirect: Option<String>,
    /// Reaching an `Option` field of a `#[layout(c)]` struct to copy it whole (RFC-0011 4.1).
    c_copy: bool,
    globals: &'a HashMap<String, GlobalInfo>,
    /// The `global var`s each function may name or change, itself or through the functions and
    /// destructors it runs (see `global_touches`).
    touches: &'a Touches,
    /// The `global var`s a destructor this function may run directly may change: a drop in its
    /// body may change them.
    drop_writes: HashSet<String>,
    /// The destructors this function may run that may reach foreign code (B3).
    drop_foreign: Vec<String>,
    /// The parameters (name -> by reference) that no binding of the body shadows.
    params: HashMap<String, bool>,
    blocks: Vec<ir::Block>,
    label: String,
    insts: Vec<Inst>,
    n: usize,
    scopes: Vec<HashMap<String, Binding>>,
    /// Owned resources declared in each scope, in order: (owner id, slot, type name).
    scope_res: Vec<Vec<(String, String, String)>>,
    /// Owner ids that have been moved out.
    moved: std::collections::HashSet<String>,
    /// Owner id -> source name, for messages.
    owner_names: HashMap<String, String>,
    /// The current point is unreachable (after return/break/continue).
    diverged: bool,
    /// (continue target, break target, critical depth at loop entry, scope depth at loop entry,
    /// label)
    loops: Vec<(String, String, usize, usize, Option<String>)>,
    /// The label of the loop statement about to be lowered (`'l: while …`).
    pending_label: Option<String>,
    /// (index value, array or view binding) pairs a `for i in a..xs.len()` proved in bounds, so
    /// `xs[i]` needs no `bounds.check` (RFC-0009 4.4).
    elide: HashSet<(String, String)>,
    /// Per open loop: resources open at loop entry and the moved set at loop entry.
    loop_moves: Vec<(
        std::collections::HashSet<String>,
        std::collections::HashSet<String>,
    )>,
    ret: Ty,
    unsafe_depth: usize,
    /// Lowering a `cap(gpu)` function (GPU intrinsics and `shared var` allowed).
    gpu: bool,
    /// Lowering a `#[handler(kernel)]` function (`shared var` allowed).
    kernel: bool,
    cand: Candidate,
    /// Lowering the operand of `*r` (or a reborrowed reference argument), where a reference name may be read.
    reading_ref: bool,
    /// Candidate C: lowering a call whose class result is about to be bound (so it is not leaked).
    class_ctx: bool,
    /// Memory that the resource result of the call being lowered is written into.
    res_dest: Option<String>,
    /// Candidate A: names known to hold resources while borrows are checked (a bare use moves them).
    borrow_res: HashSet<String>,
    /// Candidate A: parameters declared with a reference type (they may be passed on without `&`).
    ref_params: std::collections::HashSet<String>,
    /// Candidate A: reference parameter this function's result borrows from, and whether it is `&mut`.
    ret_ref: Option<(bool, String)>,
    /// Candidate A: this function returns a view (see `Sig::ret_view`).
    ret_view: bool,
    /// What that view shows.
    ret_kind: VKind,
    /// Candidate A: for each reference name, the names it borrows from (transitively).
    ref_roots: HashMap<String, Vec<String>>,
    /// Candidate A: whether each reference name in `ref_roots` is a `&mut` borrow.
    ref_mut: HashMap<String, bool>,
    /// Candidate A: names bound in the block being borrow-checked whose type cannot be told
    /// before lowering (see `check_borrows_typed`).
    chk_unknown: HashSet<String>,
    /// `acc_moved` does not count a moved `&mut` reference name as a unique access (set only to
    /// tell such a move from a change in a diagnostic).
    no_ref_moves: std::cell::Cell<bool>,
    /// Per scope: reference parameter names shadowed in it (restored when it closes).
    shadowed_refs: Vec<Vec<String>>,
    /// Per scope: reference names bound with `let` in it (no longer references when it closes).
    scoped_refs: Vec<Vec<String>>,
    critical_depth: usize,
    /// Set by `place` when the place lies in collection storage that may be freed, moved or
    /// dropped while a pointer to it is held: a `Vec`/`Map` buffer, or the element of any
    /// collection whose elements are not plain data (RFC-0007 section 11, stage 1).
    in_storage: bool,
    /// Set when a place goes through `(*s.f)`, foreign C memory that is read by copy only
    /// and never borrowed (ADR-0024 decision 1).
    raw_place: bool,
    /// `stack.alloc`s hoisted to the entry block, so a slot is allocated once per call (not per loop iteration).
    entry_allocs: Vec<Inst>,
    /// RFC-0005 S4: owner ids that must be used before they go out of scope -> (what, line).
    must: HashMap<String, (String, usize)>,
    /// Owner ids in `must` that are used on every path so far.
    used: HashSet<String>,
    /// Owner ids of must-use scalars (results of `#[must_use]` externs), by SSA value or slot.
    val_owner: HashMap<String, String>,
    /// The moved set when the statement being lowered started (`?` may not follow a move in it).
    stmt_moved: HashSet<String>,
    /// Lowering the body of an `async fn` into its state machine (RFC-0003 a2).
    task: Option<TaskCx>,
    /// Depth of `match` arms being lowered (`await` is not allowed in one in this slice).
    in_match: usize,
    /// Depth of `for` bodies being lowered (likewise).
    in_for: usize,
    /// Depth of `if`/`match` expression branches being lowered (no `await` in them, RFC-0012 4.3).
    in_value: usize,
    /// A movable value was moved into a call argument or a literal earlier in the statement being
    /// lowered: an early exit (`?`, `return`, …) would leak it (RFC-0012 4.3, M1).
    stmt_owned: bool,
    /// Parameters of the block being built (the join block of an `if`/`match` expression).
    cur_params: Vec<(String, Ty)>,
    /// Scope depth outside each `if`/`match` expression being lowered (its branches' own
    /// bindings are deeper).
    join_depth: Vec<usize>,
    /// SSA value -> the source name it was last bound to (diagnostics on the lowered IR).
    val_names: HashMap<String, String>,
    /// Length value of a view -> the element pointers of the views bound with it, so a length
    /// is kept across an `await` only with views of text literals (`keep_across_await`).
    view_lens: HashMap<String, Vec<String>>,
    /// An export of a C library whose C result is pointer-sized: C may use the result as a
    /// pointer or handle, so each `return` produces it inside `unsafe` (RFC-0014 §3.2).
    c_ptr_result: bool,
    /// RFC-0013 §4.3: the side table of the markers emitted so far, indexed by site number.
    bk_sites: Vec<borrowck::Site>,
    /// RFC-0013 §4.3: each call's side-table entry, at (block label, index in that block).
    bk_calls: Vec<(String, usize, String, Vec<borrowck::ArgKind>)>,
    /// RFC-0013 §4.3: the marker and role the next view formed by `view` gets, set by a caller
    /// that stripped the `&`/`&mut` its kind comes from (`let s = &mut a[1..3];`).
    /// The text is the source of the whole marked expression.
    bk_want: Option<(borrowck::Marker, borrowck::Role, String)>,
    /// RFC-0013: the value a shared scalar reference was read into at its binding, and the
    /// pointer it borrows; each use of the binding marks that loan used again.
    bk_keep: HashMap<String, String>,
    /// Slots made by `slot` (a binding's own storage, unlike a reference's referent).
    bk_slots: HashSet<String>,
    /// By-value resource parameters the function owns (`own` bound them, the caller moved
    /// them): their slot is a root the function's scope ends. A reference parameter (`&T`,
    /// `&mut T`) is the caller's object and never gets `storage.dead`; nor does a copyable
    /// struct passed by value (lowering may pass the caller's slot), nor the destructor's own
    /// parameter, which is the caller's slot being destroyed.
    bk_owned_args: HashSet<String>,
    /// Per scope (parallel to `scopes`): the root slots bound in it, in order, with the name
    /// (shadowed bindings included); each gets `storage.dead` when the scope ends.
    bk_scope_slots: Vec<Vec<(String, String)>>,
    /// Slots made by the statements being lowered and bound to no name (temporaries: a byte
    /// literal, a scrutinee, a `?` operand, an argument copy): each gets `storage.dead` when
    /// its statement ends, or when its `let`'s scope ends (RFC-0012 §4.5 extension).
    bk_temps: Vec<(String, String)>,
    /// Per open loop (parallel to `loops`): `bk_temps.len()` at its start.
    bk_loop_temps: Vec<usize>,
    /// The line a scope ends on, for `storage.dead` at the end of a block.
    bk_close_line: usize,
}

/// An `async fn` being lowered to a state machine. Every local lives in a field of the state
/// struct (field 0 is the state tag), so nothing in SSA form has to survive a suspension.
struct TaskCx {
    /// Field types after the tag.
    fields: Vec<Ty>,
    /// Field pointer value -> field index.
    field_of: HashMap<String, u32>,
    /// One entry per state (tag = index + 1): the block that resumes it and the owned resources
    /// live there, in declaration order (field index, resource type name).
    states: Vec<(String, Vec<(u32, String)>)>,
}

/// A task type: an `async fn` with its pool of `#[tasks(N)]` slots.
#[derive(Clone)]
struct TaskInfo {
    slots: u64,
    /// The state struct, once the `async fn` is lowered.
    state: Option<Ty>,
}

thread_local! {
    static TASKS: std::cell::RefCell<HashMap<String, TaskInfo>> = std::cell::RefCell::new(HashMap::new());
}

fn task(name: &str) -> Option<TaskInfo> {
    TASKS.with(|t| t.borrow().get(name).cloned())
}

/// `await` is a keyword, so no variable has this name: `acc_stmt(s, AWAIT)` finds the `await`s
/// in a statement.
const AWAIT: &str = "await";

fn waker_ty() -> Ty {
    Ty::Struct("Waker".into(), vec![u32t(), u32t()])
}

fn has_ptr(t: &Ty) -> bool {
    match t {
        // A `Vec` or `Map` owns its buffer: its pointer borrows nothing, so a task may keep one
        // across `await` (RFC-0012 §4.7.2). Its elements may not hold a pointer either.
        Ty::Struct(..) if colls::coll_of(t).is_some_and(|c| c.heap()) => {
            let c = colls::coll_of(t).unwrap();
            [&c.elem, &c.key, &c.val].into_iter().any(has_ptr)
        }
        Ty::Ptr { .. } => true,
        Ty::Array(e, _) => has_ptr(e),
        Ty::Struct(_, fs) => fs.iter().any(has_ptr),
        _ => false,
    }
}

impl Fx<'_> {
    fn fresh(&mut self, p: &str) -> String {
        self.n += 1;
        format!("{p}{}", self.n)
    }
    fn emit(&mut self, op: Op, line: usize) -> String {
        let d = self.fresh("%t");
        self.insts.push(Inst {
            dest: Some(d.clone()),
            op,
            line,
        });
        d
    }
    fn emit_void(&mut self, op: Op, line: usize) {
        self.insts.push(Inst {
            dest: None,
            op,
            line,
        });
    }
    /// Allocate a call-scoped stack slot in the entry block. In an `async fn` it is a field of
    /// the task's state instead, so it survives suspension.
    fn slot(&mut self, t: Ty, line: usize) -> String {
        let d = self.fresh("%s");
        self.bk_slots.insert(d.clone());
        self.bk_temps.push((d.clone(), "a temporary".into()));
        if let Some(cx) = &mut self.task {
            cx.fields.push(t);
            let k = cx.fields.len() as u32;
            cx.field_of.insert(d.clone(), k);
            self.entry_allocs.push(Inst {
                dest: Some(d.clone()),
                op: Op::FieldAddr("%task.st".into(), k),
                line,
            });
            return d;
        }
        self.entry_allocs.push(Inst {
            dest: Some(d.clone()),
            op: Op::StackAlloc(t),
            line,
        });
        d
    }
    fn new_label(&mut self) -> String {
        self.fresh("b")
    }

    /// RFC-0013 §4.3: emit marker `m` on `operand` and record its side-table entry. A `borrow.*`
    /// marker returns the new value that carries the loan; lowering uses it in place of
    /// `operand`. With markers off (the byte-identical test) nothing is emitted and `operand`
    /// comes back.
    fn bk_mark(
        &mut self,
        m: borrowck::Marker,
        operand: Option<String>,
        role: borrowck::Role,
        text: String,
        line: usize,
    ) -> Option<String> {
        if !borrowck::emitting() || self.cand != Candidate::A {
            return operand;
        }
        let site = self.bk_sites.len();
        self.bk_sites.push(borrowck::Site {
            marker: m,
            role,
            line,
            text,
            resume: None,
        });
        let i = borrowck::marker_inst(m, site, operand.clone(), line);
        let d = i.dest.clone();
        self.insts.push(i);
        if m.is_borrow() { d } else { operand }
    }

    /// A `borrow.*` marker on `p` for the source expression `e`.
    fn bk_borrow(
        &mut self,
        m: borrowck::Marker,
        p: String,
        role: borrowck::Role,
        e: &Expr,
    ) -> String {
        let text = Self::bk_text(e);
        self.bk_mark(m, Some(p), role, text, e.line)
            .expect("a borrow marker has an operand")
    }

    /// A `move` marker: the resource at `p` is moved out.
    fn bk_move(&mut self, p: &str, role: borrowck::Role, text: String, line: usize) {
        self.bk_mark(
            borrowck::Marker::Move,
            Some(p.to_string()),
            role,
            text,
            line,
        );
    }

    /// The marker a view formed now gets: the one a caller asked for, else a shared loan used
    /// as a temporary.
    fn bk_form(
        &mut self,
        p: String,
        want: Option<(borrowck::Marker, borrowck::Role, String)>,
        e: &Expr,
    ) -> String {
        let (m, r, text) = want.unwrap_or_else(|| {
            (
                borrowck::Marker::Shared,
                borrowck::Role::Temporary,
                Self::bk_text(e),
            )
        });
        self.bk_mark(m, Some(p), r, text, e.line)
            .expect("a borrow marker has an operand")
    }

    /// `view(e)` with the marker the view gets if `e` forms one; `src` is the whole marked
    /// expression (`&mut a[1..3]` where `e` is `a[1..3]`).
    fn view_as(
        &mut self,
        e: &Expr,
        m: borrowck::Marker,
        role: borrowck::Role,
        src: &Expr,
    ) -> R<(String, Ty, String, bool, VKind)> {
        self.bk_want = Some((m, role, Self::bk_text(src)));
        let r = self.view(e);
        self.bk_want = None;
        r
    }

    /// `storage.dead` for every local slot bound in scopes `from..` (RFC-0013 §4.3): a
    /// binding's own slot, or the slot of an owned resource (a by-value parameter included).
    fn bk_scope_end(&mut self, from: usize, line: usize) {
        if !borrowck::emitting() || self.cand != Candidate::A {
            return;
        }
        let line = if self.bk_close_line != 0 {
            self.bk_close_line
        } else {
            line
        };
        let mut dead: Vec<(String, String)> = Vec::new();
        for sc in self.bk_scope_slots[from..].iter().rev() {
            for d in sc.iter().rev() {
                if !dead.iter().any(|(s, _)| *s == d.0) {
                    dead.push(d.clone());
                }
            }
        }
        self.bk_dead(dead, line);
    }

    /// `storage.dead` for each slot of `dead`.
    fn bk_dead(&mut self, dead: Vec<(String, String)>, line: usize) {
        // An edge lowering made with no line of its own: the line of the code just before it.
        let line = match line {
            0 => self
                .insts
                .iter()
                .rev()
                .map(|i| i.line)
                .find(|l| *l > 0)
                .unwrap_or(self.end_line),
            l => l,
        };
        for (slot, name) in dead {
            self.bk_mark(
                borrowck::Marker::StorageDead,
                Some(slot),
                borrowck::Role::ScopeEnd,
                name,
                line,
            );
        }
    }

    /// Whether `slot` is a root slot a binding owns: made by `slot`, or a by-value parameter.
    fn bk_root(&self, slot: &str) -> bool {
        self.bk_slots.contains(slot) || self.bk_owned_args.contains(slot)
    }

    /// `name` is bound to root slot `slot` in the current scope: its scope ends it, not its
    /// statement (RFC-0013 §4.3, `storage.dead`). Never a derived pointer.
    fn bk_bound(&mut self, slot: &str, name: &str) {
        if !self.bk_root(slot) {
            return;
        }
        self.bk_temps.retain(|(s, _)| s != slot);
        let sc = self.bk_scope_slots.last_mut().unwrap();
        if !sc.iter().any(|(s, _)| s == slot) {
            sc.push((slot.to_string(), name.to_string()));
        }
    }

    /// A statement whose temporaries are `bk_temps[mark..]` ended: a `let`'s live to the end
    /// of its scope (they may be borrowed by the binding), any other's end here.
    fn bk_stmt_end(&mut self, mark: usize, is_let: bool, line: usize) {
        if mark >= self.bk_temps.len() {
            return;
        }
        let temps: Vec<(String, String)> = self.bk_temps.drain(mark..).collect();
        if is_let {
            let sc = self.bk_scope_slots.last_mut().unwrap();
            for t in temps {
                if !sc.iter().any(|(s, _)| *s == t.0) {
                    sc.push(t);
                }
            }
        } else if !self.diverged {
            self.bk_dead(temps, line);
        }
    }

    /// An exit edge (`return`, `?`, `break`, `continue`) also ends the temporaries of the
    /// statements it leaves, `bk_temps[from..]`.
    fn bk_exit(&mut self, from: usize, line: usize) {
        let temps: Vec<(String, String)> = self.bk_temps[from.min(self.bk_temps.len())..]
            .iter()
            .rev()
            .cloned()
            .collect();
        self.bk_dead(temps, line);
    }

    /// The text of `e` for the side table: its source, or a rendering of a made expression.
    fn bk_text(e: &Expr) -> String {
        e.text
            .get()
            .map(str::to_string)
            .unwrap_or_else(|| super::temps::describe(e))
    }

    /// Record the side-table entry of the call about to be emitted (§4.3).
    fn bk_call(&mut self, callee: String, args: Vec<borrowck::ArgKind>) {
        if borrowck::emitting() && self.cand == Candidate::A {
            let at = (self.label.clone(), self.insts.len());
            self.bk_calls.push((at.0, at.1, callee, args));
        }
    }

    /// RFC-0013 §4.3: the markers of call argument `a` (its values are `vals[at..]`), and its
    /// kinds for the call's side-table entry. A place written `&p` or `&mut p` gets a
    /// `borrow.shared` or `borrow.two_phase` marker (a view got its marker when `view` formed
    /// it); a resource passed by value gets `move`.
    fn bk_arg(
        &mut self,
        a: &Expr,
        ps: &PSig,
        vals: &mut [String],
        at: usize,
        kinds: &mut Vec<borrowck::ArgKind>,
    ) {
        use borrowck::{ArgKind, Marker, Role};
        let inout = ps.mode == Mode::Inout;
        let written = matches!(a.kind, ExprKind::Inout(_) | ExprKind::MutBorrow(_));
        let refk = if inout {
            ArgKind::Unique
        } else {
            ArgKind::Shared
        };
        let mk = if inout {
            Marker::TwoPhase
        } else {
            Marker::Shared
        };
        match &ps.pty {
            PTy::Slice(..) => kinds.extend([refk, ArgKind::Value]),
            PTy::Val(_) if !inout => kinds.push(ArgKind::Value),
            PTy::Val(_) | PTy::Arr(_) => {
                if written && at < vals.len() {
                    vals[at] = self.bk_borrow(mk, vals[at].clone(), Role::Argument, a);
                }
                kinds.push(refk);
            }
            PTy::Res(t) => {
                if ps.mode == Mode::Sink && !ps.by_ref {
                    if is_copy(t) {
                        kinds.push(ArgKind::Copy);
                    } else {
                        if at < vals.len() {
                            let text = Self::bk_text(a);
                            self.bk_move(&vals[at].clone(), Role::MoveArgument, text, a.line);
                        }
                        kinds.push(ArgKind::Owned);
                    }
                } else {
                    if written && at < vals.len() {
                        vals[at] = self.bk_borrow(mk, vals[at].clone(), Role::Argument, a);
                    }
                    kinds.push(refk);
                }
            }
        }
    }

    /// The side table of the function, with each call's (label, index) turned into block and
    /// instruction indices of `self.blocks`. `shift` instructions were put before the first block's
    /// own (the hoisted `stack.alloc`s).
    fn bk_take(
        &mut self,
        first: &str,
        shift: usize,
    ) -> (Vec<borrowck::Site>, Vec<borrowck::CallSite>, Vec<String>) {
        let mut locals: Vec<String> = self
            .bk_scope_slots
            .iter()
            .flatten()
            .map(|(s, _)| s.clone())
            .chain(self.bk_slots.iter().cloned())
            .collect();
        let num = |s: &String| {
            s.trim_start_matches(|c: char| !c.is_ascii_digit())
                .parse::<u64>()
                .unwrap_or(0)
        };
        locals.sort_by(|a, b| (num(a), a).cmp(&(num(b), b)));
        locals.dedup();
        if self.bk_calls.is_empty() {
            return (std::mem::take(&mut self.bk_sites), Vec::new(), locals);
        }
        let idx: HashMap<String, usize> = self
            .blocks
            .iter()
            .enumerate()
            .map(|(i, b)| (b.label.clone(), i))
            .collect();
        let calls = std::mem::take(&mut self.bk_calls)
            .into_iter()
            .filter_map(|(l, k, callee, args)| {
                let b = *idx.get(&l)?;
                Some(borrowck::CallSite {
                    block: b,
                    inst: if l == first { k + shift } else { k },
                    callee,
                    args,
                })
            })
            .collect();
        (std::mem::take(&mut self.bk_sites), calls, locals)
    }
    fn finish(&mut self, term: Term, line: usize, next: String) {
        let insts = std::mem::take(&mut self.insts);
        let label = std::mem::replace(&mut self.label, next);
        let params = std::mem::take(&mut self.cur_params);
        self.blocks.push(ir::Block {
            label,
            params,
            insts,
            term,
            term_line: line,
        });
    }
    fn lookup(&self, name: &str) -> Option<Binding> {
        self.scopes.iter().rev().find_map(|s| s.get(name).cloned())
    }
    fn bind(&mut self, name: &str, b: Binding) {
        // A new binding shadows any reference parameter of the same name until its scope ends.
        // Only a reference from an enclosing scope is restored later; a `let` reference of this
        // same scope that is bound again just stops being one.
        let same_scope = self
            .scoped_refs
            .last()
            .is_some_and(|v| v.iter().any(|n| n == name));
        if self.ref_params.remove(name) && !same_scope {
            self.shadowed_refs
                .last_mut()
                .unwrap()
                .push(name.to_string());
        }
        match &b {
            Binding::Slot(s, ..) | Binding::Res { slot: s, .. } => {
                let s = s.clone();
                self.bk_bound(&s, name);
            }
            _ => {}
        }
        match &b {
            Binding::Value(v, _) => {
                self.val_names.insert(v.clone(), name.to_string());
            }
            Binding::Slice(p, _, len, ..) => {
                self.val_names.insert(p.clone(), name.to_string());
                self.val_names.insert(len.clone(), name.to_string());
                self.view_lens
                    .entry(len.clone())
                    .or_default()
                    .push(p.clone());
            }
            _ => {}
        }
        self.scopes.last_mut().unwrap().insert(name.to_string(), b);
    }

    /// Candidate A: `x` names a reference parameter (in scope, not shadowed).
    fn is_ref(&self, e: &Expr) -> bool {
        matches!(&e.kind, ExprKind::Var(n) if self.ref_params.contains(n))
    }

    /// `*r` is only allowed on a reference parameter `r`.
    fn deref_target<'e>(&self, x: &'e Expr, line: usize) -> R<&'e Expr> {
        if self.cand != Candidate::A {
            return Err(err(line, "candidate B has no references to dereference"));
        }
        if self.raw_deref_struct(x).is_some() {
            return Err(err(
                line,
                "`*` of a raw pointer reads one field at a time in v0, `(*p).f`, and is never borrowed (ADR-0024)",
            ));
        }
        if !self.is_ref(x) {
            return Err(err(line, "`*` needs a reference parameter"));
        }
        Ok(x)
    }
    fn konst(&mut self, ty: Ty, v: i128, line: usize) -> String {
        self.emit(Op::Const(ty, ir::Lit::Int(v)), line)
    }

    /// Lower an expression. Returns its value (None for unit) and type.
    fn expr(&mut self, e: &Expr, want: Option<&Ty>) -> R<(Option<String>, Ty)> {
        let line = e.line;
        Ok(match &e.kind {
            ExprKind::Float(v, vf, suffix) => {
                let ty = match (suffix, want) {
                    (Some(s), _) => crate::parse::ty(s, line)
                        .map_err(|_| err(line, format!("bad suffix `{s}`")))?,
                    (None, Some(t @ Ty::Float { .. })) => t.clone(),
                    _ => Ty::Float { bits: 64 },
                };
                if !matches!(ty, Ty::Float { .. }) {
                    return Err(err(line, "a literal with a fraction needs a float type"));
                }
                (
                    Some(self.emit(Op::Const(ty.clone(), ir::Lit::Float(*v, *vf)), line)),
                    ty,
                )
            }
            ExprKind::Int(_, None) if matches!(want, Some(Ty::Float { .. })) => {
                return Err(err(
                    line,
                    "an integer literal is not a float; write it with a fraction, like `2.0`",
                ));
            }
            ExprKind::Int(v, suffix) => {
                let ty = match (suffix, want) {
                    (Some(s), _) => crate::parse::ty(s, line)
                        .map_err(|_| err(line, format!("bad suffix `{s}`")))?,
                    (None, Some(t @ Ty::Int { .. })) => t.clone(),
                    _ => Ty::Int {
                        signed: true,
                        bits: 32,
                    },
                };
                let Ty::Int { signed, bits } = ty else {
                    return Err(err(line, "integer literal needs an integer type"));
                };
                let ok = if signed {
                    *v >= -(1i128 << (bits - 1)) && *v < (1i128 << (bits - 1))
                } else {
                    *v >= 0 && *v < (1i128 << bits)
                };
                if !ok {
                    return Err(err(
                        line,
                        format!(
                            "{v} does not fit in {}{bits}",
                            if signed { "i" } else { "u" }
                        ),
                    ));
                }
                (Some(self.konst(ty.clone(), *v, line)), ty)
            }
            ExprKind::Bool(b) => (
                Some(self.emit(Op::Const(Ty::Bool, ir::Lit::Bool(*b)), line)),
                Ty::Bool,
            ),
            ExprKind::Unit => return Err(unit_value(line)),
            ExprKind::Var(n)
                if self.lookup(n).is_none()
                    && !self.globals.contains_key(n)
                    && boundary::fn_item(n).is_some() =>
            {
                self.fn_value(n, line)?
            }
            ExprKind::Var(n)
                if self.cand == Candidate::A
                    && self.ref_params.contains(n)
                    && !self.reading_ref
                    && matches!(self.lookup(n), Some(Binding::Value(..) | Binding::Slot(..))) =>
            {
                return Err(err(
                    line,
                    format!("`{n}` is a reference; read the value with `*{n}`"),
                ));
            }
            ExprKind::Var(n) => match self.lookup(n) {
                // A `()` binding (a unit payload, `Err(x)` of `Result<(), ()>`) has no value.
                Some(Binding::Value(_, Ty::Unit)) => (None, Ty::Unit),
                Some(Binding::Value(v, t)) => {
                    // A use of a scalar `&` binding: a use of its loan (see `bind_ref_ptr`).
                    if let Some(p) = self.bk_keep.get(&v).cloned() {
                        self.bk_mark(
                            borrowck::Marker::Shared,
                            Some(p),
                            borrowck::Role::Temporary,
                            n.clone(),
                            line,
                        );
                    }
                    (Some(v), t)
                }
                Some(Binding::Slot(_, Ty::Array(..), _)) => {
                    return Err(err(line, format!("`{n}` is an array; use `{n}[i]`")));
                }
                Some(Binding::Slice(..)) => {
                    return Err(err(
                        line,
                        format!("`{n}` is a view; index it or pass it on"),
                    ));
                }
                Some(Binding::Class { slot, ty, .. }) => {
                    (Some(self.emit(Op::Load(slot), line)), ty)
                }
                Some(Binding::Res { ty, .. }) if is_copy(&ty) => {
                    return Err(err(
                        line,
                        format!(
                            "`{n}` is a `{}` (plain data, copied): bind it with `let`, pass it, read a field or `match` it",
                            ty_name(&ty)
                        ),
                    ));
                }
                Some(Binding::Res { ty, .. }) => {
                    return Err(err(
                        line,
                        format!(
                            "`{n}` is a resource (`{}`, moved): move it with `let`, pass it, read a field or `match` it",
                            ty_name(&ty)
                        ),
                    ));
                }
                Some(Binding::Slot(s, t, _)) => (Some(self.emit(Op::Load(s), line)), t),
                None => {
                    let g = self
                        .globals
                        .get(n)
                        .ok_or_else(|| err(line, format!("unknown name `{n}`")))?;
                    if g.atomic {
                        return Err(err(
                            line,
                            format!("`{n}` is atomic; read it with `{n}.load()`"),
                        ));
                    }
                    if matches!(g.ty, Ty::Array(..)) {
                        return Err(err(
                            line,
                            "cannot use a whole array as a value; index it further",
                        ));
                    }
                    // A whole global collection (or any movable global) is never moved or
                    // copied out as a value (`let w = G;`, a branch or block value, `let _ = G;`):
                    // the global would keep its elements too, so a resource would have two owners
                    // and the copy would alias its storage (B1, RFC-0012 §4.7; #121's
                    // `global_whole_value` programs). Its value is taken with `mem::take` or
                    // `mem::replace`; a plain-data struct is copied by `let` or a field read.
                    if matches!(g.ty, Ty::Struct(..)) {
                        if !is_copy(&g.ty) {
                            return Err(move_out_of_global(n, line));
                        }
                        return Err(err(
                            line,
                            format!(
                                "`{n}` is a `{}` (plain data, copied): bind it with `let`, pass it or read a field",
                                ty_name(&g.ty)
                            ),
                        ));
                    }
                    let ty = g.ty.clone();
                    let p = self.emit(Op::GlobalAddr(format!("@{n}")), line);
                    (Some(self.emit(Op::Load(p), line)), ty)
                }
            },
            ExprKind::Not(a) => {
                let (v, t) = self.value(a, want)?;
                (Some(self.emit(Op::Not(v), line)), t)
            }
            ExprKind::Neg(a) if matches!(a.kind, ExprKind::Float(..)) => {
                let ExprKind::Float(v, vf, s) = &a.kind else {
                    unreachable!()
                };
                let lit = Expr {
                    kind: ExprKind::Float(-v, -vf, s.clone()),
                    line,
                    text: Default::default(),
                };
                return self.expr(&lit, want);
            }
            ExprKind::Neg(a) if matches!(a.kind, ExprKind::Int(..)) => {
                // `-128i8` is one literal, so the minimum value is writable.
                let ExprKind::Int(v, s) = &a.kind else {
                    unreachable!()
                };
                let lit = Expr {
                    kind: ExprKind::Int(-v, s.clone()),
                    line,
                    text: Default::default(),
                };
                return self.expr(&lit, want);
            }
            ExprKind::Neg(a) => {
                let (v, t) = self.value(a, want)?;
                if matches!(t, Ty::Float { .. }) {
                    return Ok((Some(self.emit(Op::FNeg(v), line)), t));
                }
                if !matches!(t, Ty::Int { signed: true, .. }) {
                    return Err(err(line, "negation needs a signed integer"));
                }
                let z = self.konst(t.clone(), 0, line);
                (
                    Some(self.emit(Op::Bin(BinOp::Sub, Some(Overflow::Trap), z, v), line)),
                    t,
                )
            }
            ExprKind::Bin(op @ ("&&" | "||"), a, b) => {
                let slot = self.slot(Ty::Bool, line);
                let (av, _) = self.typed(a, &Ty::Bool)?;
                self.emit_void(Op::Store(slot.clone(), av.clone()), line);
                let (rhs, end) = (self.new_label(), self.new_label());
                let term = if *op == "&&" {
                    Term::CondBr(av, (rhs.clone(), vec![]), (end.clone(), vec![]))
                } else {
                    Term::CondBr(av, (end.clone(), vec![]), (rhs.clone(), vec![]))
                };
                self.finish(term, line, rhs);
                let before = self.moved.clone();
                let (bv, _) = self.typed(b, &Ty::Bool)?;
                if self.moved != before {
                    return Err(err(
                        line,
                        format!(
                            "a resource cannot be moved on the right of `{op}` (it runs only sometimes)"
                        ),
                    ));
                }
                self.emit_void(Op::Store(slot.clone(), bv), line);
                self.finish(Term::Br(end.clone(), vec![]), line, end);
                (Some(self.emit(Op::Load(slot), line)), Ty::Bool)
            }
            ExprKind::Bin(op @ ("==" | "!="), a, b)
                if self.view_kind(a).is_some() || self.view_kind(b).is_some() =>
            {
                let (ka, kb) = (self.view_kind(a), self.view_kind(b));
                if ka != Some(VKind::Str) || kb != Some(VKind::Str) {
                    return Err(err(
                        line,
                        if ka == Some(VKind::Str) || kb == Some(VKind::Str) {
                            "`==` compares text only with text: text and bytes are different types (S7); validate bytes with `text::from_utf8`, or compare `s.as_bytes()` element by element"
                        } else {
                            "`==` on views compares text (`&str`) only in v0; compare the elements"
                        },
                    ));
                }
                // Byte-exact (RFC-0006 4.5): no normalization.
                let (pa, _, la, ..) = self.view(a)?;
                let (pb, _, lb, ..) = self.view(b)?;
                let eq = self.emit(
                    Op::Call("@text.bytes_eq".into(), vec![pa, la, pb, lb]),
                    line,
                );
                let r = if *op == "==" {
                    eq
                } else {
                    self.emit(Op::Not(eq), line)
                };
                (Some(r), Ty::Bool)
            }
            ExprKind::Bin(op, a, b) => {
                // An untyped literal expression on the left takes its type from the right.
                let lit_left = untyped(a) && !untyped(b);
                let (av, bv, t) = if lit_left {
                    let (bv, t) = self.value(b, want)?;
                    let (av, _) = self.typed(a, &t)?;
                    (av, bv, t)
                } else {
                    let (av, t) = self.value(a, if is_cmp(op) { None } else { want })?;
                    let (bv, _) = self.typed(b, &t)?;
                    (av, bv, t)
                };
                if matches!(t, Ty::Float { .. }) && !is_cmp(op) {
                    let f = match *op {
                        "+" => ir::FOp::Add,
                        "-" => ir::FOp::Sub,
                        "*" => ir::FOp::Mul,
                        "/" => ir::FOp::Div,
                        other => {
                            return Err(err(line, format!("`{other}` cannot be used on floats")));
                        }
                    };
                    return Ok((Some(self.emit(Op::FBin(f, av, bv), line)), t));
                }
                let arith = |b: BinOp, o: Overflow| Op::Bin(b, Some(o), av.clone(), bv.clone());
                let (op_ir, rt) = match *op {
                    "+" => (arith(BinOp::Add, Overflow::Trap), t.clone()),
                    "-" => (arith(BinOp::Sub, Overflow::Trap), t.clone()),
                    "*" => (arith(BinOp::Mul, Overflow::Trap), t.clone()),
                    "+%" => (arith(BinOp::Add, Overflow::Wrap), t.clone()),
                    "-%" => (arith(BinOp::Sub, Overflow::Wrap), t.clone()),
                    "*%" => (arith(BinOp::Mul, Overflow::Wrap), t.clone()),
                    "&" => (Op::Bin(BinOp::And, None, av, bv), t.clone()),
                    "|" => (Op::Bin(BinOp::Or, None, av, bv), t.clone()),
                    "^" => (Op::Bin(BinOp::Xor, None, av, bv), t.clone()),
                    "/" => (arith(BinOp::Div, Overflow::Trap), t.clone()),
                    "%" => (arith(BinOp::Rem, Overflow::Trap), t.clone()),
                    "<<" => (Op::Bin(BinOp::Shl, None, av, bv), t.clone()),
                    ">>" => (Op::Bin(BinOp::Shr, None, av, bv), t.clone()),
                    "==" => (Op::Cmp(CmpOp::Eq, av, bv), Ty::Bool),
                    "!=" => (Op::Cmp(CmpOp::Ne, av, bv), Ty::Bool),
                    "<" => (Op::Cmp(CmpOp::Lt, av, bv), Ty::Bool),
                    "<=" => (Op::Cmp(CmpOp::Le, av, bv), Ty::Bool),
                    ">" => (Op::Cmp(CmpOp::Gt, av, bv), Ty::Bool),
                    ">=" => (Op::Cmp(CmpOp::Ge, av, bv), Ty::Bool),
                    other => {
                        return Err(err(
                            line,
                            format!("operator `{other}` is not supported by the v0 frontend yet"),
                        ));
                    }
                };
                // Operand types: arithmetic and shifts need integers; `& | ^` integers or bools;
                // ordering needs integers; `== !=` integers or bools (not pointers).
                let ok = match &op_ir {
                    Op::Bin(BinOp::And | BinOp::Or | BinOp::Xor, ..) => {
                        matches!(t, Ty::Int { .. } | Ty::Bool)
                    }
                    Op::Bin(..) => matches!(t, Ty::Int { .. }),
                    Op::Cmp(CmpOp::Eq | CmpOp::Ne, ..) => {
                        matches!(t, Ty::Int { .. } | Ty::Bool | Ty::Float { .. })
                    }
                    Op::Cmp(..) => matches!(t, Ty::Int { .. } | Ty::Float { .. }),
                    _ => true,
                };
                if !ok {
                    return Err(err(line, format!("`{op}` cannot be used on {t:?}")));
                }
                (Some(self.emit(op_ir, line)), rt)
            }
            ExprKind::Call(name, args) if name.starts_with("gpu::") => {
                if !self.gpu {
                    return Err(err(
                        line,
                        format!("`{name}` is only allowed in `cap(gpu)` functions"),
                    ));
                }
                match (name.as_str(), args.as_slice()) {
                    (
                        "gpu::local_id" | "gpu::workgroup_id",
                        [
                            Expr {
                                kind: ExprKind::Int(d @ (0 | 1), None),
                                ..
                            },
                        ],
                    ) => {
                        let op = if name == "gpu::local_id" {
                            Op::GpuLocalId(*d as u8)
                        } else {
                            Op::GpuWorkgroupId(*d as u8)
                        };
                        (Some(self.emit(op, line)), u32t())
                    }
                    ("gpu::barrier", []) => {
                        self.emit_void(Op::GpuBarrier, line);
                        (None, Ty::Unit)
                    }
                    ("gpu::atomic_add", [place, v, order, scope]) => {
                        let word = |e: &Expr, ok: &[&str], what: &str| match &e.kind {
                            ExprKind::Var(w) if ok.contains(&w.as_str()) => Ok(w.clone()),
                            _ => Err(err(e.line, format!("expected a {what}: {}", ok.join(", ")))),
                        };
                        let order = word(
                            order,
                            &["relaxed", "acquire", "release", "acq_rel", "seq_cst"],
                            "memory order",
                        )?;
                        let scope = word(scope, &["workgroup", "device", "system"], "scope")?;
                        let (ptr, t, mutable) = self.place(place)?;
                        if !mutable {
                            return Err(err(
                                line,
                                "`gpu::atomic_add` needs a mutable place (a `&mut` buffer element, `var` or `shared var`)",
                            ));
                        }
                        if !matches!(t, Ty::Int { .. } | Ty::Float { .. }) {
                            return Err(err(
                                line,
                                format!("`gpu::atomic_add` needs an integer or float, found {t:?}"),
                            ));
                        }
                        let (val, _) = self.typed(v, &t)?;
                        let op = Op::AtomicAdd {
                            ptr,
                            val,
                            order,
                            scope,
                        };
                        (Some(self.emit(op, line)), t)
                    }
                    _ => {
                        return Err(err(
                            line,
                            format!(
                                "unknown GPU intrinsic `{name}` (local_id(0|1), workgroup_id(0|1), barrier(), atomic_add(place, v, order, scope))"
                            ),
                        ));
                    }
                }
            }
            ExprKind::Call(name, args) if name == BUILTIN_FNS[1] => {
                // The C address of an exported function, for a foreign callback table
                // (spec/syntax-v0.md section 5; IR `func.addr`).
                let [
                    Expr {
                        kind: ExprKind::Var(f),
                        ..
                    },
                ] = args.as_slice()
                else {
                    return Err(err(
                        line,
                        "`export_addr` takes the name of an `#[export]` function",
                    ));
                };
                if self.name_ty(f).is_some() {
                    return Err(err(
                        line,
                        format!("`export_addr({f})`: `{f}` is a local, not a function"),
                    ));
                }
                if !self.sigs.get(f.as_str()).is_some_and(|s| !s.ext) {
                    return Err(err(
                        line,
                        format!("`export_addr({f})`: `{f}` is not a function"),
                    ));
                }
                if !matches!(
                    boundary::fn_item(f),
                    Some(boundary::FnItem::Fn(Err(("export_address", _))))
                ) {
                    return Err(err(
                        line,
                        format!(
                            "`export_addr` needs an `#[export(\"sym\")]` function, and `{f}` is not exported: foreign code calls it by the C ABI (RFC-0008 9.1); for a plain function, use it as a function pointer value (RFC-0011 4.2)"
                        ),
                    ));
                }
                (Some(self.emit(Op::FuncAddr(format!("@{f}")), line)), u64t())
            }
            ExprKind::Call(name, args) if MEM_FNS.contains(&name.as_str()) => {
                let t = self.lower_mem(name, args, line)?;
                (None, t)
            }
            ExprKind::Call(name, _)
                if BUILTIN_FNS[2..].contains(&name.as_str()) && !JNI_PROGRAM.with(|j| j.get()) =>
            {
                // These make a pointer from an integer or end the program: only the JNI glue
                // of a program with a native calls them (`front::jni` refuses the names there).
                return Err(Diag::new(
                    "private_item",
                    line,
                    format!(
                        "`{name}` is generated JNI glue (ADR-0031): user code does not name it"
                    ),
                ));
            }
            ExprKind::Call(name, args) if name == BUILTIN_FNS[2] => {
                (Some(self.jni_register(args, line)?), i32t())
            }
            ExprKind::Call(name, args) if name == BUILTIN_FNS[3] => {
                // `jnix_trap(N)`, made only by `std::jni` (ADR-0037): IR `trap N`. What
                // follows is never reached; the value is there for `let _ = jnix_trap(N);`.
                let [
                    Expr {
                        kind: ExprKind::Int(n, _),
                        ..
                    },
                ] = args.as_slice()
                else {
                    return Err(err(line, "`jnix_trap` takes a trap code"));
                };
                let next = self.new_label();
                self.finish(Term::Trap(Some(*n as u32)), line, next);
                (Some(self.konst(i32t(), 0, line)), i32t())
            }
            ExprKind::Call(name, args) if name == BUILTIN_FNS[4] => {
                (Some(self.jni_env_call(args, line)?), i32t())
            }
            ExprKind::Call(name, args) if name == BUILTIN_FNS[0] => {
                if self.unsafe_depth == 0 {
                    return Err(err(line, "`addr_of` needs `unsafe`"));
                }
                let [a] = args.as_slice() else {
                    return Err(err(line, "`addr_of` takes one place"));
                };
                let (p, t, mutable) = self.place(a)?;
                if !mutable {
                    // The pointer may be written through (e.g. by a host), so the place must be `var`.
                    return Err(err(line, "`addr_of` needs a place declared with `var`"));
                }
                let pt = Ty::Ptr {
                    volatile: false,
                    pointee: Box::new(t),
                    space: Space::Private,
                };
                (Some(p), pt)
            }
            ExprKind::Field(..) => {
                let (p, t, _) = self.place(e)?;
                if view_field(&t).is_some() {
                    return Err(err(
                        line,
                        "use a stored view through its field: `r.f[i]`, `r.f.len()` or `&r.f[a..b]`",
                    ));
                }
                if matches!(t, Ty::Struct(..)) {
                    return Err(err(
                        line,
                        "cannot move a resource out of a field in v0; lend it with a `let`/`inout` parameter",
                    ));
                }
                if matches!(t, Ty::Array(..)) {
                    return Err(err(line, "cannot use a whole array field as a value"));
                }
                (Some(self.emit(Op::Load(p), line)), t)
            }
            ExprKind::StructLit(..) => {
                return Err(err(
                    line,
                    "a resource or class literal can only initialize a `let`/`var` binding",
                ));
            }
            ExprKind::Variant(..) => {
                return Err(err(
                    line,
                    "an enum value can only initialize a binding or field, be returned, or be passed by value",
                ));
            }
            ExprKind::Index(..) => {
                let (p, t, _) = self.elem_place(e)?;
                // A copy of a movable element would be a second owner (a resource struct, a
                // `Vec` header): dropped twice, or used after the collection dropped it.
                if matches!(t, Ty::Struct(..)) && !is_copy(&t) {
                    return Err(err(
                        line,
                        "cannot move a resource out of an index; use remove/pop/swap_remove (stage 1 has no references into collection storage, RFC-0007 section 11)",
                    ));
                }
                if matches!(t, Ty::Array(..)) {
                    return Err(err(
                        line,
                        "cannot use a whole array as a value; index it further",
                    ));
                }
                (Some(self.emit(Op::Load(p), line)), t)
            }
            ExprKind::Range(..) => {
                return Err(err(
                    line,
                    "a projection `a[lo..hi]` can only be passed as an argument",
                ));
            }
            ExprKind::Inout(..) | ExprKind::MutBorrow(..) => {
                return Err(err(
                    line,
                    "`&` and `&mut` are only allowed on call arguments in this version",
                ));
            }
            ExprKind::Deref(x) => {
                let x = self.deref_target(x, line)?;
                self.reading_ref = true;
                let r = self.expr(x, want);
                self.reading_ref = false;
                return r;
            }
            ExprKind::Bytes(_) => {
                return Err(err(
                    line,
                    "a byte string can only initialize a binding or be passed as a view",
                ));
            }
            ExprKind::Str(_) if self.cand != Candidate::A => {
                return Err(err(line, "text (RFC-0006) is candidate A only in v0"));
            }
            ExprKind::Str(_) | ExprKind::ConstText(..) => {
                return Err(err(
                    line,
                    "a text literal is a `&str` view: bind it with `let`, pass it, compare it or store it in a `&str` field",
                ));
            }
            ExprKind::Span(..) => {
                return Err(err(
                    line,
                    "a range `a..b` is only an argument of `get` in v0",
                ));
            }
            ExprKind::Call(name, args) if TEXT_BUILTINS.contains(&name.as_str()) => {
                self.text_builtin(name, args, line)?
            }
            ExprKind::ArrayRepeat(..) | ExprKind::ArrayList(_) | ExprKind::ArrayRepeatN(..) => {
                return Err(err(
                    line,
                    "an array literal can only initialize a `let`/`var` binding, a field or a `const`, or be passed to an array parameter",
                ));
            }
            ExprKind::Await(_) => {
                return Err(err(
                    line,
                    "`await` is written as a statement in this slice: `let x = await f(…);` or `await f(…);`",
                ));
            }
            ExprKind::Call(name, _) if task(name).is_some() => {
                return Err(err(
                    line,
                    format!(
                        "`{name}` is an `async fn`: start it in a slot of its pool with `{name}::start(slot, …)`; an async call is not a value in this slice"
                    ),
                ));
            }
            ExprKind::Call(name, args)
                if name
                    .split_once("::")
                    .is_some_and(|(t, op)| task(t).is_some() && op == "state_bytes") =>
            {
                if !args.is_empty() {
                    return Err(err(line, format!("`{name}` takes no arguments")));
                }
                let t = name.split_once("::").unwrap().0;
                let Some(st) = task(t).unwrap().state else {
                    return Err(err(
                        line,
                        format!("`{name}` is not known inside an `async fn`"),
                    ));
                };
                let n = st.size().expect("verified sizes");
                (Some(self.konst(u32t(), n as i128, line)), u32t())
            }
            ExprKind::Call(name, _)
                if self.pending_indirect.is_none() && self.fn_ptr_local(name).is_some() =>
            {
                let s = self.fn_ptr_local(name).unwrap();
                let p = self.indirect_callee(name, &s, line)?;
                self.pending_indirect = Some(p);
                let r = self.expr(e, want);
                self.pending_indirect = None;
                self.sigs.pop(name);
                r?
            }
            ExprKind::Call(name, args) => {
                // A call through a function pointer (set just above).
                let indirect = self.pending_indirect.take();
                if self.gpu && name.contains("::") {
                    return Err(Diag::new(
                        "capability",
                        line,
                        format!("`{name}`: async tasks cannot be used under `cap(gpu)` (RFC-0003 decision 12)"),
                    )
                    .with("cap", "gpu"));
                }
                let dest = self.res_dest.take();
                // Calling a destructor directly would skip destroying the value's resource fields.
                let skips_fields = RESOURCES.with(|r| {
                    r.borrow().iter().any(|(rn, i)| {
                        i.drop.as_deref() == Some(name.as_str())
                            && i.glue.as_deref() == Some(format!("@drop.{rn}").as_str())
                    })
                });
                if skips_fields {
                    return Err(err(
                        line,
                        format!(
                            "`{name}` is a destructor of a resource with resource fields; let the value go out of scope instead of calling it"
                        ),
                    ));
                }
                let sig = self
                    .sigs
                    .get(name)
                    .ok_or_else(|| err(line, format!("unknown function `{name}`")))?;
                if sig.params.len() != args.len() {
                    return Err(err(
                        line,
                        format!(
                            "`{name}` takes {} argument(s), got {}",
                            sig.params.len(),
                            args.len()
                        ),
                    ));
                }
                let (psigs, ret, ext) = (sig.params.clone(), sig.ret.clone(), sig.ext);
                if ext && self.unsafe_depth == 0 && boundary::c_import(name) {
                    // RFC-0011 4.10 and N1: a C import is a trust point. The declaration's
                    // signature is the program's claim about foreign code, and C trusts every
                    // argument, so each call states its invariant inside `unsafe`.
                    return Err(boundary::unsafe_required(
                        line,
                        format!(
                            "calling the C import `{name}` needs `unsafe`: the compiler cannot check a C function's signature or what it does with its arguments (RFC-0011 4.10, N1)"
                        ),
                    )
                    .with(
                        "fix",
                        format!("write `unsafe {{ {name}(…) }}` and state the invariant the call relies on"),
                    ));
                }
                if ext
                    && self.unsafe_depth == 0
                    && psigs.iter().any(|p| {
                        matches!(
                            p.pty,
                            PTy::Val(Ty::Ptr {
                                volatile: false,
                                ..
                            })
                        )
                    })
                {
                    return Err(err(
                        line,
                        format!("calling `{name}` passes a raw pointer and needs `unsafe`"),
                    ));
                }
                if ext && self.unsafe_depth == 0 && c_library() {
                    // C trusts every argument: a handle or code address passed as an integer
                    // is a pointer to it (RFC-0014 §3.2, RFC-0011 N1).
                    return Err(err(
                        line,
                        format!(
                            "calling the C function `{name}` needs `unsafe` in a C library: C trusts its arguments, handles and code addresses included (RFC-0014)"
                        ),
                    ));
                }
                // Only this call's own result may be bound by the caller; class results of calls in
                // its arguments would be temporaries.
                let outer_ctx = std::mem::replace(&mut self.class_ctx, false);
                // Candidate C: class arguments hold a share for the duration of the call, so the
                // callee cannot free an object the caller passed (e.g. through an aliased field).
                let mut held: Vec<(String, String)> = Vec::new();
                let mut vals = Vec::new();
                // (root variable, passed as inout) for every argument passed by place.
                let mut places: Vec<(String, bool)> = Vec::new();
                // Where each argument's entries in `places` start.
                let mut starts: Vec<usize> = Vec::new();
                // RFC-0013 §4.3: each argument's markers go right after its evaluation (O1, O5),
                // which is where the next argument starts; the call's side-table entry.
                let mut bk_kinds: Vec<borrowck::ArgKind> = Vec::new();
                let mut bk_prev: Option<(usize, usize)> = None;
                for (ai, (a, ps)) in args.iter().zip(&psigs).enumerate() {
                    if let Some((k, at)) = bk_prev.take() {
                        self.bk_arg(&args[k], &psigs[k], &mut vals, at, &mut bk_kinds);
                    }
                    bk_prev = Some((ai, vals.len()));
                    starts.push(places.len());
                    let inout = ps.mode == Mode::Inout;
                    self.no_raw_borrow(a)?;
                    let inner = self.call_arg(a, ps)?;
                    match &ps.pty {
                        PTy::Res(t) => {
                            let inner = match &inner.kind {
                                ExprKind::Deref(x) => self.deref_target(x, a.line)?,
                                _ => inner,
                            };
                            let copy = is_copy(t);
                            // A by-value temporary (literal, enum value, call result, `if`/`match`
                            // value): the callee owns it.
                            let joined = matches!(
                                inner.kind,
                                ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..)
                            );
                            if joined && inout {
                                return Err(err(
                                    a.line,
                                    "an `inout` argument must be a place; bind the `if`/`match` value with `var` first",
                                ));
                            }
                            if (ps.mode == Mode::Sink || joined)
                                && matches!(
                                    inner.kind,
                                    ExprKind::StructLit(..)
                                        | ExprKind::Variant(..)
                                        | ExprKind::Call(..)
                                        | ExprKind::Try(..)
                                        | ExprKind::Method(..)
                                        | ExprKind::If(..)
                                        | ExprKind::Match(..)
                                        | ExprKind::Block(..)
                                )
                            {
                                // A literal or call result holding views lends what they borrow
                                // for the call, like a holder passed by name.
                                if self.cand == Candidate::A && holds_ref(t) {
                                    let bs = self.borrows(inner, name, a.line)?;
                                    places.extend(bs.into_iter().map(|(r, m)| (r.to_string(), m)));
                                }
                                let tmp = self.slot(t.clone(), a.line);
                                let before = self.moved.clone();
                                self.move_into(&tmp, inner, t)?;
                                vals.push(tmp);
                                // What the temporary moved in may not be lent by another argument.
                                for o in self.moved.difference(&before) {
                                    places.push((self.owner_names[o].clone(), true));
                                }
                                continue;
                            }
                            // A plain-data element (`f(ps[0])`, `f(ps[i].p)`) is passed as a copy
                            // taken now, like `let q = ps[0]`: no pointer into collection storage
                            // outlives this argument (RFC-0007 section 11).
                            if copy
                                && !inout
                                && matches!(inner.kind, ExprKind::Index(..) | ExprKind::Field(..))
                                && !plain_path(inner)
                            {
                                let tmp = self.slot(t.clone(), a.line);
                                self.move_into(&tmp, inner, t)?;
                                vals.push(tmp);
                                continue;
                            }
                            if let ExprKind::Field(..) = &inner.kind {
                                // A resource held in a field is lent, never moved out.
                                if ps.mode == Mode::Sink && !copy {
                                    return Err(err(
                                        a.line,
                                        "cannot move a resource out of a field in v0",
                                    ));
                                }
                                let (p, ty, m) = self.ref_place(inner)?;
                                if &ty != t {
                                    return Err(err(
                                        a.line,
                                        format!("expected {t:?}, found {ty:?}"),
                                    ));
                                }
                                if inout && !m {
                                    return Err(err(
                                        a.line,
                                        "an `inout` argument must be declared with `var` (or be `inout` itself)",
                                    ));
                                }
                                vals.push(p);
                                places.extend(self.arg_root(inner).map(|r| (r.to_string(), inout)));
                                continue;
                            }
                            let ExprKind::Var(n) = &inner.kind else {
                                return Err(self.not_borrowable(inner, a.line));
                            };
                            let Some(Binding::Res {
                                slot,
                                ty,
                                mutable,
                                owner,
                            }) = self.lookup(n)
                            else {
                                if self.lookup(n).is_none()
                                    && let Some(g) = self.globals.get(n).filter(|g| !g.atomic)
                                {
                                    // A global is lent by reference (`&G`, `&mut G`), never
                                    // moved out (RFC-0012 §4.7.1, B1); rule B checks the loan.
                                    if &g.ty != t {
                                        return Err(err(
                                            a.line,
                                            format!("expected {t:?}, found {:?}", g.ty),
                                        ));
                                    }
                                    if ps.mode == Mode::Sink && !copy {
                                        return Err(move_out_of_global(n, a.line));
                                    }
                                    if inout && !g.mutable {
                                        return Err(err(
                                            a.line,
                                            format!(
                                                "`{n}` is not a `global var`, so it cannot be lent with `&mut`"
                                            ),
                                        ));
                                    }
                                    let p = self.emit(Op::GlobalAddr(format!("@{n}")), a.line);
                                    vals.push(p);
                                    places.push((n.clone(), inout));
                                    continue;
                                }
                                return Err(err(a.line, format!("`{n}` is not a resource")));
                            };
                            self.live(n, &owner, a.line)?;
                            if &ty != t {
                                return Err(err(a.line, format!("expected {t:?}, found {ty:?}")));
                            }
                            if inout && !mutable {
                                return Err(err(
                                    a.line,
                                    "an `inout` argument must be declared with `var` (or be `inout` itself)",
                                ));
                            }
                            if ps.mode == Mode::Sink && !copy {
                                let Some(o) = owner else {
                                    return Err(err(
                                        a.line,
                                        format!(
                                            "cannot move `{n}`: it is lent to this function, not owned"
                                        ),
                                    ));
                                };
                                self.moved.insert(o);
                            }
                            vals.push(slot);
                            // A moved or mutably lent resource must not appear in any other argument.
                            places.push((n.clone(), inout || (ps.mode == Mode::Sink && !copy)));
                        }
                        PTy::Val(t) if !inout => {
                            self.reading_ref = ps.by_ref && self.is_ref(inner);
                            let r = self.typed(inner, t);
                            self.reading_ref = false;
                            let v = r?.0;
                            if let Some(cn) = class_of(t) {
                                self.inc(&v, a.line);
                                held.push((v.clone(), cn));
                            }
                            vals.push(v);
                            if ps.by_ref {
                                places.extend(self.arg_roots(inner).map(|r| (r, false)));
                            }
                        }
                        // An array literal passed to an array parameter (RFC-0012 4.2): a new
                        // stack array that the callee reads.
                        PTy::Arr(t)
                            if !inout
                                && matches!(
                                    inner.kind,
                                    ExprKind::ArrayList(_) | ExprKind::ArrayRepeat(..)
                                ) =>
                        {
                            let tmp = self.slot(t.clone(), a.line);
                            self.init_field(&tmp, inner, t)?;
                            vals.push(tmp);
                        }
                        PTy::Val(t) | PTy::Arr(t) => {
                            let (p, pt, m) = self.ref_place(inner)?;
                            if &pt != t {
                                return Err(err(a.line, format!("expected {t:?}, found {pt:?}")));
                            }
                            if inout && !m {
                                return Err(err(
                                    a.line,
                                    "an `inout` argument must be declared with `var` (or be `inout` itself)",
                                ));
                            }
                            vals.push(p);
                            places.extend(self.arg_roots(inner).map(|r| (r, inout)));
                        }
                        PTy::Slice(et, k) => {
                            let mk = match (&a.kind, inout) {
                                (ExprKind::MutBorrow(_), _) => borrowck::Marker::TwoPhase,
                                _ => borrowck::Marker::Shared,
                            };
                            let (p, t, len, m, vk) =
                                self.view_as(inner, mk, borrowck::Role::Argument, a)?;
                            if vk != *k {
                                return Err(view_mismatch(a.line, et, *k, &t, vk));
                            }
                            if &t != et {
                                return Err(err(
                                    a.line,
                                    format!("expected a view of {et:?}, found {t:?}"),
                                ));
                            }
                            if inout && !m {
                                return Err(err(
                                    a.line,
                                    "an `inout` argument must be declared with `var` (or be `inout` itself)",
                                ));
                            }
                            vals.push(p);
                            vals.push(len);
                            places.extend(self.arg_roots(inner).map(|r| (r, inout)));
                        }
                    }
                }
                if let Some((k, at)) = bk_prev.take() {
                    self.bk_arg(&args[k], &psigs[k], &mut vals, at, &mut bk_kinds);
                }
                // Candidate B: an `inout` argument may not overlap any other argument.
                for (k, (r, io)) in places.iter().enumerate() {
                    if *io
                        && !borrowck::old_checker_off()
                        && places
                            .iter()
                            .enumerate()
                            .any(|(j, (r2, _))| j != k && r2 == r)
                    {
                        return Err(err(
                            line,
                            if self.cand == Candidate::A {
                                format!(
                                    "`{r}` is borrowed with `&mut` or moved, and also used by another argument (overlapping access; a whole array is one place)"
                                )
                            } else {
                                format!(
                                    "`{r}` is passed as `inout` or moved, and also as another argument (overlapping access; even disjoint ranges of one array count)"
                                )
                            },
                        ));
                    }
                }
                // A later argument must not change what an earlier one lends (a view or `&v[i]`
                // into a `Vec` it grows, a field it moves out), wherever inside that argument
                // the `&mut`, the move or the mutating method sits: the earlier pointer would
                // dangle when the call runs.
                for (k, (r, _)) in places.iter().enumerate() {
                    if borrowck::old_checker_off() {
                        continue;
                    }
                    let ak = starts.iter().rposition(|&s| s <= k).unwrap_or(0);
                    if let Some(b) = args.iter().skip(ak + 1).find(|b| self.acc_expr(b, r) > 1) {
                        return Err(err(
                            b.line,
                            format!(
                                "`{r}` is lent to an earlier argument and changed by a later one (overlapping access); bind the later argument with `let` first"
                            ),
                        ));
                    }
                }
                // Through a pointer, the callee may be any address-taken function or foreign
                // code: no `global var` may be lent to it (RFC-0011 N9, RFC-0012 rule B).
                if indirect.is_some()
                    && let Some((g, _)) = places.iter().find(|(r, _)| {
                        self.mut_global(r)
                            || self
                                .ref_roots
                                .get(r)
                                .is_some_and(|rs| rs.iter().any(|g| self.mut_global(g)))
                    })
                {
                    return Err(err(
                        line,
                        format!(
                            "`{g}` lends a `global var` to a call through the function pointer `{name}`, which may reach any address-taken function or foreign code that changes it; copy what it needs out first"
                        ),
                    )
                    .with("rule", "global_borrow_call"));
                }
                // A `global var` lent to a callee that may itself reach that global (directly or
                // through its calls and destructors) could change under the loan: a view of a
                // `FixedVec` would keep its old length after a `clear` (ADR-0007 principle 2).
                // A shared loan conflicts with a change only; a `&mut` one with any use.
                if !ext {
                    let call = [Stmt::Expr(e.clone())];
                    for (r, io) in &places {
                        let mut roots = vec![r.clone()];
                        roots.extend(self.ref_roots.get(r).cloned().unwrap_or_default());
                        let m = *io || self.ref_mut.get(r).copied().unwrap_or(false);
                        roots.retain(|g| self.mut_global(g));
                        for g in &roots {
                            let rule =
                                self.rule_b(g, |fx| fx.call_touches(name, g) > u8::from(!m), &call);
                            let through = if g == r {
                                String::new()
                            } else {
                                format!(" (through `{r}`)")
                            };
                            match rule {
                                Some("global_borrow_call") => {
                                    return Err(err(
                                        line,
                                        format!(
                                            "`{g}` is a `global var` lent to `{name}`{through}, which may itself change `{g}` (or read it, under a `&mut` loan) directly, through a call or a destructor while the loan is in use; copy what it needs out first, or pass an index and let it use `{g}` directly"
                                        ),
                                    )
                                    .with("rule", "global_borrow_call"));
                                }
                                Some(rule) => return Err(foreign_err(g, line, rule)),
                                None => {}
                            }
                        }
                    }
                }
                if class_of(&ret).is_some() && !outer_ctx {
                    return Err(err(
                        line,
                        format!("`{name}` returns a class object; bind the result with `let`"),
                    ));
                }
                if self.sigs[name].ret_view {
                    let Some(d) = dest else {
                        return Err(err(
                            line,
                            format!("`{name}` returns a view; bind it with `let` or pass it on"),
                        ));
                    };
                    vals.push(d);
                    bk_kinds.push(borrowck::ArgKind::Out);
                } else if matches!(ret, Ty::Struct(..)) {
                    // The caller's memory receives the result (hidden last argument).
                    let Some(d) = dest else {
                        return Err(err(
                            line,
                            format!("`{name}` returns a resource; bind the result with `let`"),
                        ));
                    };
                    vals.push(d);
                    bk_kinds.push(borrowck::ArgKind::Out);
                }
                self.bk_call(super::modules::src_names(name), bk_kinds);
                let foreign = ext || indirect.is_some();
                let op = if let Some(p) = indirect {
                    Op::CallIndirect(p, vals)
                } else if ext {
                    Op::CallExtern(format!("@{name}"), vals)
                } else {
                    Op::Call(format!("@{}", name.replace("::", ".")), vals)
                };
                let result = if matches!(ret, Ty::Unit | Ty::Struct(..)) {
                    self.emit_void(op, line);
                    None
                } else {
                    Some(self.emit(op, line))
                };
                // A function pointer that foreign code (or a pointer from it) returned is
                // checked for null, unless its type is an `Option` (N2b, N2d).
                if foreign
                    && matches!(ret, Ty::FnPtr(_))
                    && let Some(v) = &result
                {
                    self.null_check(v, line);
                }
                for (p, cn) in held {
                    self.release(p, &cn, line);
                }
                (result, if ret == Ty::Unit { Ty::Unit } else { ret })
            }
            ExprKind::Method(recv, m, args) => self.method(recv, m, args, line)?,
            ExprKind::Try(x) => self.lower_try(x, line)?,
            ExprKind::Static(TyExpr::Generic(g, inner), f, args)
                if g == "Volatile" && f == "at" =>
            {
                if self.unsafe_depth == 0 {
                    return Err(err(line, "`Volatile::at` needs `unsafe`"));
                }
                let [a] = args.as_slice() else {
                    return Err(err(line, "`Volatile::at` takes one address"));
                };
                let (addr, _) = self.typed(
                    a,
                    &Ty::Int {
                        signed: false,
                        bits: 64,
                    },
                )?;
                // Same rules as the `Volatile<T>` type (integer registers only).
                let pt = ir_ty(&TyExpr::Generic("Volatile".into(), inner.clone()), line)?;
                (Some(self.emit(Op::IntToPtr(addr, pt.clone()), line)), pt)
            }
            ExprKind::Static(t, f, _) => {
                return Err(err(
                    line,
                    format!("`{t:?}::{f}` is not supported by the v0 frontend yet"),
                ));
            }
            ExprKind::Cast(a, t) if matches!(ir_ty(t, line), Ok(Ty::Float { .. })) => {
                let to = ir_ty(t, line)?;
                if let ExprKind::Float(_, _, None) = a.kind {
                    return self.expr(a, Some(&to));
                }
                let (v, from) = self.value(a, None)?;
                if from == to {
                    return Ok((Some(v), to));
                }
                if !matches!(from, Ty::Int { .. } | Ty::Float { .. }) {
                    return Err(err(line, format!("cannot cast {from:?} to a float")));
                }
                (Some(self.emit(Op::FCvt(to.clone(), v), line)), to)
            }
            ExprKind::Cast(a, t) => {
                let to = ir_ty(t, line)?;
                let Ty::Int { bits: tb, .. } = to else {
                    return Err(err(line, "`as` converts only to integer types in v0"));
                };
                if let ExprKind::Int(_, None) = a.kind {
                    return self.expr(a, Some(&to));
                }
                let (v, from) = self.value(a, None)?;
                if from == to {
                    return Ok((Some(v), to));
                }
                let op = match from {
                    // Truncates toward zero; traps on NaN or out of range.
                    Ty::Float { .. } => Op::FCvt(to.clone(), v),
                    Ty::Bool => Op::Zext(to.clone(), v),
                    Ty::Int { signed, bits } if bits < tb && signed => Op::Sext(to.clone(), v),
                    Ty::Int { bits, .. } if bits < tb => Op::Zext(to.clone(), v),
                    Ty::Int { bits, .. } if bits > tb => Op::Trunc(to.clone(), v),
                    Ty::Int { .. } => Op::Zext(to.clone(), v),
                    other => return Err(err(line, format!("cannot cast {other:?} with `as`"))),
                };
                (Some(self.emit(op, line)), to)
            }
            ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..) => {
                let sink = self.value_join(
                    e,
                    Sink::Val {
                        want: want.cloned(),
                        got: None,
                    },
                )?;
                let Sink::Val { want, got } = sink.0 else {
                    unreachable!()
                };
                match got.map(|g| g.0).or(want) {
                    None | Some(Ty::Unit) => (None, Ty::Unit),
                    Some(t) => (sink.1.into_iter().next(), t),
                }
            }
            ExprKind::Return(_) | ExprKind::Break(_) | ExprKind::Continue(_) => {
                return Err(err(
                    line,
                    "`return`, `break` and `continue` are statements, or a whole branch of an `if`/`match` expression (`None => return 0,`), in v0",
                ));
            }
            ExprKind::UnsafeBlock(stmts, e) => {
                if self.cand == Candidate::A {
                    let mut all = stmts.clone();
                    all.push(Stmt::Expr((**e).clone()));
                    self.check_borrows(&all)?;
                }
                self.unsafe_depth += 1;
                self.push_scope();
                self.stmts(stmts)?;
                let r = self.expr(e, want);
                if !self.scope_res.last().unwrap().is_empty() {
                    return Err(err(
                        line,
                        "resources cannot be declared inside an `unsafe { … }` value block",
                    ));
                }
                if r.is_ok() && !self.diverged {
                    let depth = self.scopes.len() - 1;
                    self.bk_scope_end(depth, line);
                }
                self.pop_scope();
                self.unsafe_depth -= 1;
                r?
            }
        })
    }

    fn method(
        &mut self,
        recv: &Expr,
        m: &str,
        args: &[Expr],
        line: usize,
    ) -> R<(Option<String>, Ty)> {
        if let ExprKind::Var(n) = &recv.kind
            && self.lookup(n).is_none()
            && let Some(g) = self.globals.get(n).filter(|g| g.atomic)
        {
            let ty = g.ty.clone();
            let p = self.emit(Op::GlobalAddr(format!("@{n}")), line);
            return match (m, args) {
                ("load", []) => Ok((Some(self.emit(Op::AtomicLoad(p), line)), ty)),
                ("store", [v]) => {
                    let (v, _) = self.typed(v, &ty)?;
                    self.emit_void(Op::AtomicStore(p, v), line);
                    Ok((None, Ty::Unit))
                }
                _ => Err(err(
                    line,
                    format!("atomic `{n}` has `load()` and `store(v)`, not `{m}`"),
                )),
            };
        }
        if let Some(k) = self.view_kind(recv).filter(|k| *k != VKind::Elems) {
            return self.text_method(recv, k, m, args, line);
        }
        if self.coll_of_expr(recv).is_some() {
            return self.std_method(recv, m, args, line);
        }
        if let (ExprKind::Var(n), "len", []) = (&recv.kind, m, args)
            && let Some(Binding::Slice(_, _, len, ..)) = self.lookup(n)
        {
            return Ok((Some(len), u32t()));
        }
        if let (ExprKind::Call(..) | ExprKind::Field(..) | ExprKind::Method(..), "len", []) =
            (&recv.kind, m, args)
            && self.is_slice(recv)
        {
            let (_, _, len, ..) = self.view(recv)?;
            return Ok((Some(len), u32t()));
        }
        if let (ExprKind::Var(_) | ExprKind::Index(..), "len", []) = (&recv.kind, m, args)
            && let Ok((_, Ty::Array(_, len), _)) = self.place(recv)
        {
            let u32t = Ty::Int {
                signed: false,
                bits: 32,
            };
            return Ok((Some(self.konst(u32t.clone(), len as i128, line)), u32t));
        }
        if let Some(t) = self
            .recv_ty(recv)
            .filter(|t| matches!(t, Ty::Struct(..)) && view_field(t).is_none())
        {
            return self.enum_method(recv, &t, m, args, line);
        }
        let (p, t) = self.value(recv, None)?;
        match (&t, m, args) {
            (
                Ty::Ptr {
                    volatile: true,
                    pointee,
                    ..
                },
                "read",
                [],
            ) => {
                volatile_needs_unsafe(self.unsafe_depth, "read", line)?;
                let pt = (**pointee).clone();
                Ok((Some(self.emit(Op::VolatileLoad(p), line)), pt))
            }
            (
                Ty::Ptr {
                    volatile: true,
                    pointee,
                    ..
                },
                "write",
                [v],
            ) => {
                volatile_needs_unsafe(self.unsafe_depth, "write", line)?;
                let pt = (**pointee).clone();
                let (v, _) = self.typed(v, &pt)?;
                self.emit_void(Op::VolatileStore(p, v), line);
                Ok((None, Ty::Unit))
            }
            _ => Err(err(line, format!("no method `{m}` on {t:?}"))),
        }
    }

    /// Methods on a struct or enum value. `Option` has `is_some()` and `is_none()`, which read
    /// the tag in place and consume nothing, so they work on movable payloads too.
    fn enum_method(
        &mut self,
        recv: &Expr,
        t: &Ty,
        m: &str,
        args: &[Expr],
        line: usize,
    ) -> R<(Option<String>, Ty)> {
        self.enum_method_check(t, m, args, line)?;
        let name = ty_name(t);
        let p = match &recv.kind {
            ExprKind::Call(..) | ExprKind::Method(..) => {
                if !is_copy(t) {
                    return Err(err(
                        line,
                        format!(
                            "`{m}()` on a call would drop its `{name}` (not plain data): bind it with `let` first"
                        ),
                    ));
                }
                let tmp = self.slot(t.clone(), line);
                self.move_into(&tmp, recv, t)?;
                tmp
            }
            _ => {
                let (p, _, _) = self.place(recv)?;
                self.in_storage = false;
                p
            }
        };
        Ok((Some(self.option_test(p, t, m, line)), Ty::Bool))
    }

    /// The type of a method receiver that is a call or a place (names, fields, elements of
    /// arrays and collections), before lowering it.
    fn recv_ty(&self, e: &Expr) -> Option<Ty> {
        match &e.kind {
            ExprKind::Index(b, _) => match self.coll_of_expr(b) {
                Some(c) => Some(c.elem),
                None => match self.recv_ty(b)? {
                    Ty::Array(t, _) => Some(*t),
                    _ => None,
                },
            },
            ExprKind::Field(b, f) => {
                let Ty::Struct(name, fts) = self.recv_ty(b)? else {
                    return None;
                };
                let k = resource(&name)?.fields.iter().position(|x| x == f)?;
                fts.get(k).cloned()
            }
            _ => self.try_operand_ty(e),
        }
    }

    /// `is_some()` / `is_none()` of the `Option` at `p`: a tag comparison.
    fn option_test(&mut self, p: String, t: &Ty, m: &str, line: usize) -> String {
        let tp = self.emit(Op::FieldAddr(p, 0), line);
        let tag = self.emit(Op::Load(tp), line);
        let k = variants_of(t)
            .unwrap()
            .iter()
            .position(|(v, _)| v == "Some")
            .unwrap();
        let kv = self.konst(u32t(), k as i128, line);
        let op = if m == "is_some" { CmpOp::Eq } else { CmpOp::Ne };
        self.emit(Op::Cmp(op, tag, kv), line)
    }

    /// The methods a struct or enum value has: only `Option`'s `is_some()` and `is_none()`.
    fn enum_method_check(&self, t: &Ty, m: &str, args: &[Expr], line: usize) -> R<()> {
        let name = ty_name(t);
        if name.starts_with("Option<") && matches!(m, "is_some" | "is_none") && args.is_empty() {
            return Ok(());
        }
        let hint = if name.starts_with("Option<") {
            "it has `is_some()` and `is_none()`; read the payload with `match` or `if let`"
        } else if name.starts_with("Result<") {
            "read it with `match`, `if let` or `?`"
        } else if variants_of(t).is_some() {
            "read it with `match` or `if let`"
        } else {
            "read its fields (`x.f`)"
        };
        let dots = if args.is_empty() { "" } else { "…" };
        Err(err(
            line,
            format!("`{name}` has no method `{m}({dots})`: {hint}"),
        ))
    }

    /// Methods of text (`&str`) and C-string (`&CStr`) views (RFC-0006). Text has no bare
    /// `len()` (L2): every length says what it counts.
    fn text_method(
        &mut self,
        recv: &Expr,
        k: VKind,
        m: &str,
        args: &[Expr],
        line: usize,
    ) -> R<(Option<String>, Ty)> {
        match (k, m, args) {
            (VKind::Str, "byte_len", []) => {
                let (_, _, len, ..) = self.view(recv)?;
                Ok((Some(len), u32t()))
            }
            (VKind::Str, "count_scalars", []) => {
                let (p, _, len, ..) = self.view(recv)?;
                let n = self.emit(Op::Call("@text.count_scalars".into(), vec![p, len]), line);
                Ok((Some(n), u32t()))
            }
            (VKind::Str, "get", [range]) => {
                let ExprKind::Span(lo, hi) = &range.kind else {
                    return Err(err(line, "`get` takes a byte range: `s.get(a..b)`"));
                };
                self.view_first(recv, &[lo, hi], "range of `get`", "slices")?;
                let Some(dst) = self.res_dest.take() else {
                    return Err(text_unused(line, "`get`"));
                };
                let (p, _, len, ..) = self.view(recv)?;
                let (lo, _) = self.typed(lo, &u32t())?;
                let (hi, _) = self.typed(hi, &u32t())?;
                // `Some(&s[lo..hi])` when the range is valid text, else `None`; never traps.
                let ok = self.emit(
                    Op::Call(
                        "@text.range_ok".into(),
                        vec![p.clone(), len, lo.clone(), hi.clone()],
                    ),
                    line,
                );
                // The start is computed even when it is out of range, but then never read.
                let start = self.emit(Op::ElemAddr(p, lo.clone()), line);
                let n = self.emit(Op::Bin(BinOp::Sub, Some(Overflow::Wrap), hi, lo), line);
                self.store_holder(&dst, ok, start, n, line);
                Ok((None, text_enum("Option", VKind::Str, line)?))
            }
            (VKind::Str, "len", _) => Err(err(
                line,
                "text has no `len()`: say what to count with `byte_len()` or `count_scalars()` (RFC-0006 L2)",
            )),
            (VKind::CStr, "len", _) => Err(err(
                line,
                "a `&CStr` has no `len()`; use `c.to_bytes().len()`",
            )),
            (VKind::Str, "as_bytes", []) | (VKind::CStr, "to_bytes", []) => Err(err(
                line,
                format!("`{m}()` gives a view: bind it with `let`, index it or pass it on"),
            )),
            _ => Err(err(
                line,
                format!("no method `{m}` on `{}`", view_name(false, &u8t(), k)),
            )),
        }
    }

    /// Fill the `Option`/`Result` holding a view at `dst`: variant 0 (`Some`/`Ok`) with the view
    /// `p`, `len` when `ok`, else variant 1 (its payload is filled by the caller).
    fn store_holder(&mut self, dst: &str, ok: String, p: String, len: String, line: usize) {
        let bad = self.emit(Op::Not(ok), line);
        let tag = self.emit(Op::Zext(u32t(), bad), line);
        let tp = self.emit(Op::FieldAddr(dst.to_string(), 0), line);
        self.emit_void(Op::Store(tp, tag), line);
        let v = self.emit(Op::FieldAddr(dst.to_string(), 1), line);
        let vp = self.emit(Op::FieldAddr(v.clone(), 0), line);
        self.emit_void(Op::Store(vp, p), line);
        let vl = self.emit(Op::FieldAddr(v, 1), line);
        self.emit_void(Op::Store(vl, len), line);
    }

    /// RFC-0006 built-ins: `text::from_utf8`, `text::from_utf8_unchecked` (`unsafe`) and
    /// `CStr::from_bytes_with_nul`. Each takes a byte view and gives a view of the same bytes.
    fn text_builtin(&mut self, name: &str, args: &[Expr], line: usize) -> R<(Option<String>, Ty)> {
        let dest = self.res_dest.take();
        let shown = name.replace('.', "::");
        let [a] = args else {
            return Err(err(line, format!("`{shown}` takes one byte view")));
        };
        let ps = self.sigs[name].params[0].clone();
        let inner = self.call_arg(a, &ps)?;
        let unchecked = name == "text.from_utf8_unchecked";
        if unchecked && self.unsafe_depth == 0 {
            return Err(err(
                line,
                "`text::from_utf8_unchecked` skips validation and needs `unsafe`; use `text::from_utf8` (S7)",
            ));
        }
        let (p, et, len, _, k) = self.view(inner)?;
        if k != VKind::Elems || et != u8t() {
            return Err(view_mismatch(a.line, &u8t(), VKind::Elems, &et, k));
        }
        if unchecked {
            let Some(d) = dest else {
                return Err(err(
                    line,
                    format!("`{shown}` returns a view; bind it with `let` or pass it on"),
                ));
            };
            self.emit_void(Op::Store(d, len), line);
            return Ok((Some(p), ptr_to(u8t())));
        }
        let Some(dst) = dest else {
            return Err(text_unused(line, &format!("`{shown}`")));
        };
        let ty = self.sigs[name].ret.clone();
        // The error payload of variant 1 (`Err`) starts at slot 2.
        let ep = self.emit(Op::FieldAddr(dst.clone(), 2), line);
        if name == "text.from_utf8" {
            let ok = self.emit(
                Op::Call("@text.validate".into(), vec![p.clone(), len.clone(), ep]),
                line,
            );
            self.store_holder(&dst, ok, p, len, line);
        } else {
            // Exactly one NUL, at the end: the first NUL is at `len - 1`.
            let nul = self.emit(
                Op::Call("@text.nul_at".into(), vec![p.clone(), len.clone()]),
                line,
            );
            let one = self.konst(u32t(), 1, line);
            let end = self.emit(
                Op::Bin(BinOp::Add, Some(Overflow::Wrap), nul.clone(), one),
                line,
            );
            let ok = self.emit(Op::Cmp(CmpOp::Eq, end, len.clone()), line);
            // `CStrError::NoNul` (0) when there is no NUL, else `InteriorNul(at)` (1).
            let some = self.emit(Op::Cmp(CmpOp::Ne, nul.clone(), len.clone()), line);
            let etag = self.emit(Op::Zext(u32t(), some), line);
            let tp = self.emit(Op::FieldAddr(ep.clone(), 0), line);
            self.emit_void(Op::Store(tp, etag), line);
            let at = self.emit(Op::FieldAddr(ep, 1), line);
            self.emit_void(Op::Store(at, nul), line);
            self.store_holder(&dst, ok, p, len, line);
        }
        Ok((None, ty))
    }

    /// The type of an `Option`/`Result` holding a view made by a text built-in, if `e` is one.
    fn holder_ty(&self, e: &Expr) -> Option<Ty> {
        match &e.kind {
            ExprKind::Call(f, _) => self
                .sigs
                .get(f)
                .filter(|s| s.ret_holds)
                .map(|s| s.ret.clone()),
            ExprKind::Method(r, m, _) if m == "get" && self.view_kind(r) == Some(VKind::Str) => {
                text_enum("Option", VKind::Str, e.line).ok()
            }
            _ => None,
        }
    }

    /// A stack array holding `bs` (stored byte by byte).
    fn bytes_array(&mut self, bs: &[u8], line: usize) -> (String, Ty) {
        let at = Ty::Array(Box::new(u8t()), bs.len() as u64);
        let slot = self.slot(at.clone(), line);
        for (k, b) in bs.iter().enumerate() {
            let i = self.konst(u32t(), k as i128, line);
            let p = self.emit(Op::ElemAddr(slot.clone(), i), line);
            let v = self.konst(u8t(), *b as i128, line);
            self.emit_void(Op::Store(p, v), line);
        }
        (slot, at)
    }

    /// Fill the array of type `t` at `p` from a literal `[[e; M]; N]` whose shape must match `t`.
    fn fill_array_lit(&mut self, p: &str, e: &Expr, t: &Ty) -> R<()> {
        let (mut scalar, mut ty, mut total, mut depth) = (e, t, 1u64, 0);
        while let ExprKind::ArrayRepeat(inner, n) = &scalar.kind {
            let Ty::Array(et, tn) = ty else {
                return Err(err(
                    e.line,
                    format!("expected {t:?}, found an array literal"),
                ));
            };
            if tn != n {
                return Err(err(
                    e.line,
                    format!("expected {t:?}, found an array of {n}"),
                ));
            }
            (scalar, ty, total, depth) = (inner, et, total * n, depth + 1);
        }
        let elem = ty.clone();
        let (v, _) = self.typed(scalar, &elem)?;
        let mut first = p.to_string();
        for _ in 1..depth {
            let z = self.konst(u32t(), 0, e.line);
            first = self.emit(Op::ElemAddr(first, z), e.line);
        }
        self.fill(&first, &v, total, e.line);
        Ok(())
    }

    /// Fill the array of `n` elements of type `et` at `p` from the list literal `es` (RFC-0012
    /// 4.2), left to right. Elements are plain data: no reference or view (B4), and no
    /// resource (v0 stores no resource in an array).
    fn fill_list(&mut self, p: &str, es: &[Expr], et: &Ty, n: u64, line: usize) -> R<()> {
        if es.len() as u64 != n {
            return Err(err(
                line,
                format!("expected an array of {n} elements, found {}", es.len()),
            ));
        }
        list_elem(et, line)?;
        for (k, x) in es.iter().enumerate() {
            if matches!(x.kind, ExprKind::Str(_)) {
                return Err(const_of_views(
                    x.line,
                    "an array element may not be a reference or view: `[\"a\", \"b\"]` is only a `const` initializer",
                ));
            }
            let i = self.konst(u32t(), k as i128, line);
            let q = self.emit(Op::ElemAddr(p.to_string(), i), line);
            self.init_field(&q, x, et)?;
        }
        Ok(())
    }

    /// Store `v` into all `n` elements of the array at `arr` (a counted loop).
    fn fill(&mut self, arr: &str, v: &str, n: u64, line: usize) {
        let u32t = Ty::Int {
            signed: false,
            bits: 32,
        };
        let i = self.slot(u32t.clone(), line);
        let zero = self.konst(u32t.clone(), 0, line);
        self.emit_void(Op::Store(i.clone(), zero), line);
        let (head, body, exit) = (self.new_label(), self.new_label(), self.new_label());
        self.finish(Term::Br(head.clone(), vec![]), line, head.clone());
        let iv = self.emit(Op::Load(i.clone()), line);
        let len = self.konst(u32t.clone(), n as i128, line);
        let more = self.emit(Op::Cmp(CmpOp::Lt, iv.clone(), len), line);
        self.finish(
            Term::CondBr(more, (body.clone(), vec![]), (exit.clone(), vec![])),
            line,
            body,
        );
        let p = self.emit(Op::ElemAddr(arr.to_string(), iv.clone()), line);
        self.emit_void(Op::Store(p, v.to_string()), line);
        let one = self.konst(u32t, 1, line);
        let next = self.emit(Op::Bin(BinOp::Add, Some(Overflow::Wrap), iv, one), line);
        self.emit_void(Op::Store(i, next), line);
        self.finish(Term::Br(head, vec![]), line, exit);
    }

    fn is_slice(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..) => {
                let mut vs = Vec::new();
                branch_values(e, false, &mut vs);
                vs.iter().any(|(v, _)| match &v.kind {
                    ExprKind::Inout(x) | ExprKind::MutBorrow(x) => {
                        matches!(x.kind, ExprKind::Range(..)) || self.is_slice(x)
                    }
                    _ => self.is_slice(v),
                })
            }
            ExprKind::Deref(x) => self.is_slice(x),
            ExprKind::Var(n) => matches!(self.lookup(n), Some(Binding::Slice(..))),
            ExprKind::Call(f, _) => self.sigs.get(f).is_some_and(|s| s.ret_view),
            ExprKind::Field(..) => self.field_type(e).is_some_and(|t| view_field(&t).is_some()),
            ExprKind::Str(_)
            | ExprKind::ConstText(..)
            | ExprKind::Method(..)
            | ExprKind::UnsafeBlock(..)
            | ExprKind::Try(..) => self.view_kind(e).is_some(),
            _ => false,
        }
    }

    /// The kind of view `e` is, if it is one (without lowering it). Arrays and byte strings are
    /// not views here: they are bytes, never text.
    fn view_kind(&self, e: &Expr) -> Option<VKind> {
        match &e.kind {
            ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..) => {
                let mut vs = Vec::new();
                branch_values(e, false, &mut vs);
                vs.iter().find_map(|(v, _)| {
                    self.view_kind(v)
                        .or_else(|| Some(view_field(&self.chk_ty(v)?)?.2))
                })
            }
            ExprKind::Str(_) | ExprKind::ConstText(..) => Some(VKind::Str),
            ExprKind::Var(n) => match self.lookup(n)? {
                Binding::Slice(.., k) => Some(k),
                _ => None,
            },
            ExprKind::Deref(x) | ExprKind::Inout(x) | ExprKind::MutBorrow(x) => self.view_kind(x),
            ExprKind::Range(b, ..) => self.view_kind(b),
            ExprKind::Field(..) => Some(view_field(&self.field_type(e)?)?.2),
            ExprKind::Call(f, _) => self.sigs.get(f).filter(|s| s.ret_view).map(|s| s.ret_kind),
            // RFC-0007: `v.as_slice()` / `v.as_mut_slice()` of a `Vec` or `FixedVec`, and
            // `s.as_str()` of a `FixedString`.
            ExprKind::Method(r, m, a)
                if a.is_empty()
                    && matches!(m.as_str(), "as_slice" | "as_mut_slice" | "as_str")
                    && self.coll_of_expr(r).is_some() =>
            {
                Some(if m == "as_str" {
                    VKind::Str
                } else {
                    VKind::Elems
                })
            }
            ExprKind::Method(r, m, a) if a.is_empty() => match (self.view_kind(r)?, m.as_str()) {
                (VKind::Str, "as_bytes") | (VKind::CStr, "to_bytes") => Some(VKind::Elems),
                _ => None,
            },
            ExprKind::UnsafeBlock(st, x) if st.is_empty() => self.view_kind(x),
            // `text::from_utf8(b)?` (RFC-0005): the `Ok` payload is a view.
            ExprKind::Try(x) => Some(view_field(&self.try_ty(x)?)?.2),
            _ => None,
        }
    }

    /// `NAMES[i]` of a const table of text (RFC-0012 4.1): bounds-check `i`, then read its
    /// offset and length from `@NAMES` (a `[u32; 2N]`) and view the bytes in `@NAMES.text`.
    fn const_text(
        &mut self,
        n: &str,
        i: &Expr,
        line: usize,
    ) -> R<(String, Ty, String, bool, VKind)> {
        let count = CONST_TABLES
            .with(|c| c.borrow().get(n).copied().flatten())
            .ok_or_else(|| err(line, format!("`{n}` is not a const table of text")))?;
        let (iv, _) = self.typed(i, &u32t())?;
        let len = self.konst(u32t(), count as i128, line);
        self.emit_void(Op::BoundsCheck(iv.clone(), len), line);
        let tbl = self.emit(Op::GlobalAddr(format!("@{n}")), line);
        let two = self.konst(u32t(), 2, line);
        let k = self.emit(Op::Bin(BinOp::Mul, Some(Overflow::Wrap), iv, two), line);
        let po = self.emit(Op::ElemAddr(tbl.clone(), k.clone()), line);
        let off = self.emit(Op::Load(po), line);
        let one = self.konst(u32t(), 1, line);
        let k1 = self.emit(Op::Bin(BinOp::Add, Some(Overflow::Wrap), k, one), line);
        let pl = self.emit(Op::ElemAddr(tbl, k1), line);
        let n_bytes = self.emit(Op::Load(pl), line);
        let blob = self.emit(Op::GlobalAddr(format!("@{n}.text")), line);
        let first = self.emit(Op::ElemAddr(blob, off), line);
        Ok((first, u8t(), n_bytes, false, VKind::Str))
    }

    /// A view of consecutive elements: element pointer, element type, length, assignable, kind.
    /// Accepts an array place, a view (parameter, binding, field, call result, text literal), or a
    /// projection `a[lo..hi]` of either.
    fn view(&mut self, e: &Expr) -> R<(String, Ty, String, bool, VKind)> {
        let line = e.line;
        // RFC-0013 §4.3: the marker of the view formed here (O3: at its base), if any.
        let want = self.bk_want.take();
        if matches!(
            e.kind,
            ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..)
        ) {
            return self.view_join(e);
        }
        if let ExprKind::Inout(x) = &e.kind {
            // `&v` / `&v[a..b]` as an operand (`&s[0..2] == "ab"`): a shared view.
            let (role, text) = want.map_or_else(
                || (borrowck::Role::Temporary, Self::bk_text(e)),
                |w| (w.1, w.2),
            );
            self.bk_want = Some((borrowck::Marker::Shared, role, text));
            let (p, t, len, _, k) = self.view(x)?;
            return Ok((p, t, len, false, k));
        }
        if let ExprKind::Deref(x) = &e.kind {
            let x = self.deref_target(x, line)?;
            self.bk_want = want;
            return self.view(x);
        }
        if let ExprKind::Bytes(bs) = &e.kind {
            // A read-only view of constant bytes.
            let (slot, _) = self.bytes_array(bs, line);
            let slot = self.bk_form(slot, want, e);
            let zero = self.konst(u32t(), 0, line);
            let first = self.emit(Op::ElemAddr(slot, zero), line);
            let len = self.konst(u32t(), bs.len() as i128, line);
            return Ok((first, u8t(), len, false, VKind::Elems));
        }
        if let ExprKind::ConstText(n, i) = &e.kind {
            return self.const_text(n, i, line);
        }
        if let ExprKind::Str(t) = &e.kind {
            // A text literal: static read-only bytes, one copy per distinct literal.
            if self.cand != Candidate::A {
                return Err(err(line, "text (RFC-0006) is candidate A only in v0"));
            }
            let g = text_global(t.as_bytes());
            let p = self.emit(Op::GlobalAddr(g), line);
            let p = self.bk_form(p, want, e);
            let zero = self.konst(u32t(), 0, line);
            let first = self.emit(Op::ElemAddr(p, zero), line);
            let len = self.konst(u32t(), t.len() as i128, line);
            return Ok((first, u8t(), len, false, VKind::Str));
        }
        if let ExprKind::UnsafeBlock(st, x) = &e.kind
            && st.is_empty()
        {
            self.unsafe_depth += 1;
            self.bk_want = want;
            let r = self.view(x);
            self.unsafe_depth -= 1;
            return r;
        }
        if let ExprKind::Try(x) = &e.kind
            && let Some(t) = self.try_ty(x).filter(|t| view_field(t).is_some())
        {
            // `?` copies the `Ok` view into a slot; read its pointer and length back.
            let (_, et, k) = view_field(&t).unwrap();
            let slot = self.slot(t.clone(), line);
            self.res_dest = Some(slot.clone());
            let r = self.expr(e, None);
            self.res_dest = None;
            r?;
            let a = self.emit(Op::FieldAddr(slot.clone(), 0), line);
            let p = self.emit(Op::Load(a), line);
            let b = self.emit(Op::FieldAddr(slot, 1), line);
            let len = self.emit(Op::Load(b), line);
            return Ok((p, et, len, false, k));
        }
        if let ExprKind::Method(r, m, args) = &e.kind
            && self.coll_of_expr(r).is_none()
        {
            self.bk_want = want;
            let (p, et, len, _, k) = self.view(r)?;
            return match (k, m.as_str(), args.as_slice()) {
                // Text to bytes is free, and always read-only: safe code never gets `&mut [u8]`
                // of text (S7).
                (VKind::Str, "as_bytes", []) => Ok((p, et, len, false, VKind::Elems)),
                // The bytes before the NUL (a `&CStr` always ends in exactly one).
                (VKind::CStr, "to_bytes", []) => {
                    let one = self.konst(u32t(), 1, line);
                    let n = self.emit(Op::Bin(BinOp::Sub, Some(Overflow::Trap), len, one), line);
                    Ok((p, et, n, false, VKind::Elems))
                }
                _ => Err(err(line, format!("`{m}` does not give a view"))),
            };
        }
        if let ExprKind::Var(n) = &e.kind
            && let Some(Binding::Slice(p, t, len, m, k)) = self.lookup(n)
        {
            // RFC-0013: a `&mut` view name copied into a holder field or a binding, or the
            // base of a view formed from it there, is a reborrow (syntax-v0 §6, "Copying a
            // `&mut` view name is a reborrow"; O3): a new loan derived from it, of the kind
            // the holder field or the view asks for.
            if m && let Some((mk, role @ (borrowck::Role::Holder | borrowck::Role::Let), text)) =
                want
            {
                let p = self
                    .bk_mark(mk, Some(p), role, text, line)
                    .expect("a borrow marker has an operand");
                return Ok((p, t, len, m, k));
            }
            return Ok((p, t, len, m, k));
        }
        if let ExprKind::Field(..) = &e.kind
            && self.is_slice(e)
        {
            let (fp, t, pm) = self.place(e)?;
            let (fm, et, k) = view_field(&t).expect("checked by is_slice");
            let a = self.emit(Op::FieldAddr(fp.clone(), 0), line);
            let p = self.emit(Op::Load(a), line);
            let b = self.emit(Op::FieldAddr(fp, 1), line);
            let len = self.emit(Op::Load(b), line);
            return Ok((p, et, len, fm && pm, k));
        }
        if let ExprKind::Call(f, _) = &e.kind
            && self.sigs.get(f).is_some_and(|s| s.ret_view)
        {
            // Candidate A: a call returning a view; its length comes back through a slot.
            let (m, k) = (self.sigs[f].ret_ref.unwrap(), self.sigs[f].ret_kind);
            let slot = self.slot(u32t(), line);
            self.res_dest = Some(slot.clone());
            let r = self.value(e, None);
            self.res_dest = None;
            let (p, t) = r?;
            let Ty::Ptr { pointee, .. } = t else {
                unreachable!()
            };
            let len = self.emit(Op::Load(slot), line);
            return Ok((p, *pointee, len, m, k));
        }
        if let ExprKind::Range(base, lo, hi) = &e.kind {
            self.view_first(base, &[lo, hi], "range bound", "slices")?;
            self.bk_want = want;
            let (p, t, len, m, k) = self.view(base)?;
            if k == VKind::CStr {
                return Err(err(
                    line,
                    "a `&CStr` is not sliced; slice `c.to_bytes()` instead",
                ));
            }
            let (lo, _) = self.typed(lo, &u32t())?;
            let (hi, _) = self.typed(hi, &u32t())?;
            // lo <= hi <= len, as two strict checks: hi < len + 1 and lo < hi + 1.
            let one = self.konst(u32t(), 1, line);
            let len1 = self.emit(
                Op::Bin(BinOp::Add, Some(Overflow::Trap), len.clone(), one.clone()),
                line,
            );
            self.emit_void(Op::BoundsCheck(hi.clone(), len1), line);
            let hi1 = self.emit(
                Op::Bin(BinOp::Add, Some(Overflow::Trap), hi.clone(), one),
                line,
            );
            self.emit_void(Op::BoundsCheck(lo.clone(), hi1), line);
            if k == VKind::Str {
                // RFC-0006 X1: both ends must be on character boundaries, or it traps.
                let ok = self.emit(
                    Op::Call(
                        "@text.range_ok".into(),
                        vec![p.clone(), len, lo.clone(), hi.clone()],
                    ),
                    line,
                );
                let (good, bad) = (self.new_label(), self.new_label());
                self.finish(
                    Term::CondBr(ok, (good.clone(), vec![]), (bad.clone(), vec![])),
                    line,
                    bad,
                );
                self.finish(Term::Trap(None), line, good);
            }
            let start = self.emit(Op::ElemAddr(p, lo.clone()), line);
            let n = self.emit(Op::Bin(BinOp::Sub, Some(Overflow::Trap), hi, lo), line);
            return Ok((start, t, n, m, k));
        }
        if let ExprKind::Method(r, mn, a) = &e.kind
            && matches!(mn.as_str(), "as_slice" | "as_mut_slice" | "as_str")
            && let Some(c) = self.coll_of_expr(r)
        {
            if !a.is_empty() {
                return Err(err(line, format!("`{mn}` takes no arguments")));
            }
            let text = c.kind == colls::Kind::FixedString;
            if text != (mn == "as_str") {
                return Err(err(
                    line,
                    if text {
                        format!(
                            "{} has no `{mn}`; use `as_str()` (RFC-0006: text is not bytes)",
                            c.name
                        )
                    } else {
                        format!("{} has no `{mn}`", c.name)
                    },
                ));
            }
            if c.kind == colls::Kind::Ring || c.is_map() {
                return Err(err(line, format!("{} has no `{mn}`", c.name)));
            }
            no_storage_view(&c, mn, line)?;
            let role = want.map_or(borrowck::Role::Temporary, |w| w.1);
            if text {
                // A shared, read-only view: safe code never gets `&mut str` bytes (S7).
                let (p, _, _) = self.ref_place(r)?;
                let p = self.bk_borrow(borrowck::Marker::Shared, p, role, e);
                let (first, et, len) = self.coll_view(&p, &c, line);
                return Ok((first, et, len, false, VKind::Str));
            }
            let (p, _, pm) = self.ref_place(r)?;
            let m = mn == "as_mut_slice";
            let mk = if m {
                borrowck::Marker::Unique
            } else {
                borrowck::Marker::Shared
            };
            let p = self.bk_borrow(mk, p, role, e);
            if m && !pm {
                return Err(err(
                    line,
                    "cannot borrow this mutably; it is not declared with `var` (or `&mut`)",
                ));
            }
            let (first, et, len) = self.coll_view(&p, &c, line);
            return Ok((first, et, len, m, VKind::Elems));
        }
        let (p, t, m) = self.ref_place(e)?;
        let p = self.bk_form(p, want, e);
        if let Some(c) = colls::coll_of(&t) {
            no_storage_view(&c, "", line)?;
            if c.kind == colls::Kind::Ring {
                return Err(err(line, "`Ring` is not iterable; `pop` its elements"));
            }
            if c.kind == colls::Kind::FixedString {
                return Err(err(
                    line,
                    format!(
                        "{} is text: iterate `s.as_str().chars()` or `s.as_str().as_bytes()`",
                        c.name
                    ),
                ));
            }
            let (first, et, len) = self.coll_view(&p, &c, line);
            // A map's keys index its table: its entries are never lent mutably.
            return Ok((first, et, len, m && !c.is_map(), VKind::Elems));
        }
        let Ty::Array(et, n) = t else {
            return Err(err(
                line,
                format!("expected an array or a view, found {t:?}"),
            ));
        };
        if matches!(*et, Ty::Array(..)) {
            return Err(err(
                line,
                "views of arrays of arrays are not supported in v0",
            ));
        }
        let zero = self.konst(u32t(), 0, line);
        let first = self.emit(Op::ElemAddr(p, zero), line);
        let len = self.konst(u32t(), n as i128, line);
        Ok((first, *et, len, m, VKind::Elems))
    }

    /// Candidate C: the innermost class object a place lies in (`t.p` for `t.p.a` or `t.p.xs[i]`).
    fn class_holder<'e>(&self, place: &'e Expr) -> Option<&'e Expr> {
        match &place.kind {
            ExprKind::Field(b, _) if self.class_type_of(b).is_some() => Some(b),
            ExprKind::Field(b, _) | ExprKind::Index(b, _) => self.class_holder(b),
            _ => None,
        }
    }

    /// Candidate C: the class an expression evaluates to, if any (without emitting code).
    fn class_type_of(&self, e: &Expr) -> Option<String> {
        match &e.kind {
            ExprKind::StructLit(n, _) if class(n).is_some() => Some(n.clone()),
            ExprKind::Var(n) => match self.lookup(n) {
                Some(Binding::Class { ty, .. } | Binding::Value(_, ty)) => class_of(&ty),
                _ => None,
            },
            ExprKind::Field(b, f) => {
                let info = class(&self.class_type_of(b)?)?;
                let k = info.fields.iter().position(|x| x == f)?;
                class_of(&info.tys[k])
            }
            ExprKind::Call(f, _) => self.sigs.get(f).and_then(|s| class_of(&s.ret)),
            _ => None,
        }
    }

    /// Candidate C: evaluate a class expression to (pointer, type, owned). An owned value already
    /// holds one share (a new object or a call result); a borrowed one does not.
    fn class_value(&mut self, e: &Expr) -> R<(String, Ty, bool)> {
        let line = e.line;
        if !IN_RC.with(|c| c.get()) {
            return Err(err(
                line,
                "class objects can only be used inside a `#![memory(rc)]` module",
            ));
        }
        match &e.kind {
            ExprKind::StructLit(n, inits) if class(n).is_some() => {
                let info = class(n).unwrap();
                let p = self.emit(Op::HeapAlloc(class_object(n)), line);
                let count = self.emit(Op::FieldAddr(p.clone(), 0), line);
                let one = self.konst(u32t(), 1, line);
                self.emit_void(Op::Store(count, one), line);
                for (k, f) in info.fields.iter().enumerate() {
                    let mut found = inits.iter().filter(|(x, _)| x == f);
                    let Some((_, fe)) = found.next() else {
                        return Err(err(line, format!("missing field `{f}` of `{n}`")));
                    };
                    if found.next().is_some() {
                        return Err(err(line, format!("field `{f}` is given twice")));
                    }
                    let fp = self.emit(Op::FieldAddr(p.clone(), (k + 1) as u32), line);
                    let ft = info.tys[k].clone();
                    if let Some(cn) = class_of(&ft) {
                        self.assign_new_class(&fp, &cn, fe)?;
                    } else if let ExprKind::ArrayRepeat(..) = &fe.kind {
                        self.fill_array_lit(&fp, fe, &ft)?;
                    } else {
                        let (v, _) = self.typed(fe, &ft)?;
                        self.emit_void(Op::Store(fp, v), line);
                    }
                }
                if let Some((x, _)) = inits.iter().find(|(x, _)| !info.fields.contains(x)) {
                    return Err(err(line, format!("`{n}` has no field `{x}`")));
                }
                Ok((p, class_ptr(n), true))
            }
            ExprKind::Call(..) => {
                self.class_ctx = true;
                let r = self.value(e, None);
                self.class_ctx = false;
                let (v, t) = r?;
                Ok((v, t, true))
            }
            ExprKind::Var(_) => {
                let (v, t) = self.value(e, None)?;
                Ok((v, t, false))
            }
            ExprKind::Field(..) => {
                let (p, t, _) = self.place(e)?;
                Ok((self.emit(Op::Load(p), line), t, false))
            }
            _ => Err(err(line, "expected a class object")),
        }
    }

    /// Candidate C: store a share of a class value into a fresh field (no old value to release).
    fn assign_new_class(&mut self, at: &str, cname: &str, value: &Expr) -> R<()> {
        let (q, t, owned) = self.class_value(value)?;
        if class_of(&t).as_deref() != Some(cname) {
            return Err(err(
                value.line,
                format!("expected class `{cname}`, found {t:?}"),
            ));
        }
        if !owned {
            self.inc(&q, value.line);
        }
        self.emit_void(Op::Store(at.to_string(), q), value.line);
        Ok(())
    }

    /// Candidate C: replace the share stored at `at`: take the new share first, then release the old
    /// one (so `a = a` is safe).
    fn assign_class(&mut self, at: &str, cname: &str, value: &Expr, line: usize) -> R<()> {
        // Evaluate the new value first: a call on the right may itself change what `at` holds.
        let (q, t, owned) = self.class_value(value)?;
        if class_of(&t).as_deref() != Some(cname) {
            return Err(err(
                value.line,
                format!("expected class `{cname}`, found {t:?}"),
            ));
        }
        if !owned {
            self.inc(&q, line);
        }
        let old = self.emit(Op::Load(at.to_string()), line);
        self.emit_void(Op::Store(at.to_string(), q), line);
        self.release(old, cname, line);
        Ok(())
    }

    /// Candidate C: one more share (a visible, non-atomic count update).
    fn inc(&mut self, p: &str, line: usize) {
        let c = self.emit(Op::FieldAddr(p.to_string(), 0), line);
        let n = self.emit(Op::Load(c.clone()), line);
        let one = self.konst(u32t(), 1, line);
        let m = self.emit(Op::Bin(BinOp::Add, Some(Overflow::Wrap), n, one), line);
        self.emit_void(Op::Store(c, m), line);
    }

    /// Candidate C: give up one share; the object is freed (and its class fields released) at zero.
    fn release(&mut self, p: String, cname: &str, line: usize) {
        self.emit_void(Op::Call(release_fn(cname), vec![p]), line);
    }

    /// Candidate A: does this `let` initializer produce a reference?
    fn is_ref_init(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..) => {
                let mut vs = Vec::new();
                branch_values(e, false, &mut vs);
                vs.iter().any(|(v, _)| self.is_ref_init(v))
            }
            ExprKind::Inout(_) | ExprKind::MutBorrow(_) => true,
            ExprKind::Str(_)
            | ExprKind::ConstText(..)
            | ExprKind::Method(..)
            | ExprKind::UnsafeBlock(..)
            | ExprKind::Try(..)
            | ExprKind::Field(..) => self.view_kind(e).is_some(),
            ExprKind::Call(f, _) => self.sigs.get(f).is_some_and(|s| s.ret_ref.is_some()),
            ExprKind::Var(n) => self.ref_params.contains(n),
            _ => false,
        }
    }

    /// Candidate A: lower a reference initializer to a binding (no copy of the referent).
    fn ref_binding(&mut self, e: &Expr) -> R<Binding> {
        let line = e.line;
        if matches!(
            e.kind,
            ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..)
        ) {
            if self.is_slice(e) {
                let (p, et, len, m, k) = self.view_join(e)?;
                return Ok(Binding::Slice(p, et, len, m, k));
            }
            let (sink, ps) = self.value_join(e, Sink::Ref { got: None, m: true })?;
            let Sink::Ref {
                got: Some((t, _)),
                m,
            } = sink
            else {
                return Err(err(
                    line,
                    "every branch of this `if`/`match` leaves early: it gives no reference",
                ));
            };
            return Ok(self.bind_ref_ptr(ps[0].clone(), t, m, line));
        }
        let (x, m) = match &e.kind {
            ExprKind::Var(n) => {
                let b = self
                    .lookup(n)
                    .ok_or_else(|| err(line, format!("`{n}` is not a reference")))?;
                // RFC-0013: `let q = r;` of a `&mut` reference or view name is a reborrow
                // (syntax-v0 §6): `q` is a new unique loan derived from `r`.
                let reborrow = |fx: &mut Self, p: String| {
                    fx.bk_mark(
                        borrowck::Marker::Unique,
                        Some(p),
                        borrowck::Role::Let,
                        Self::bk_text(e),
                        line,
                    )
                    .expect("a borrow marker has an operand")
                };
                return Ok(match b {
                    Binding::Slice(p, et, len, true, k) => {
                        Binding::Slice(reborrow(self, p), et, len, true, k)
                    }
                    Binding::Slot(p, t, true) if !matches!(t, Ty::Struct(..)) => {
                        Binding::Slot(reborrow(self, p), t, true)
                    }
                    b => b,
                });
            }
            ExprKind::Call(f, _) if self.sigs[f].ret_view => {
                let m = self.sigs[f].ret_ref.unwrap();
                let (p, et, len, _, k) = self.view(e)?;
                return Ok(Binding::Slice(p, et, len, m, k));
            }
            ExprKind::Str(_)
            | ExprKind::ConstText(..)
            | ExprKind::Method(..)
            | ExprKind::UnsafeBlock(..)
            | ExprKind::Try(..) => {
                let (p, et, len, m, k) =
                    self.view_as(e, borrowck::Marker::Shared, borrowck::Role::Let, e)?;
                // `unsafe { h.d }` copies the stored view as `h.d` does: shared.
                return Ok(Binding::Slice(p, et, len, m && !copies_view_field(e), k));
            }
            // A stored view copied out of its field (`let t = tok.text;`) is shared.
            ExprKind::Field(..) => {
                let (p, et, len, _, k) = self.view(e)?;
                return Ok(Binding::Slice(p, et, len, false, k));
            }
            ExprKind::Call(f, _) => {
                let m = self.sigs[f].ret_ref.unwrap();
                let (p, t) = self.value(e, None)?;
                let Ty::Ptr { pointee, .. } = t else {
                    unreachable!()
                };
                return Ok(self.bind_ref_ptr(p, *pointee, m, line));
            }
            ExprKind::Inout(x) => (x.as_ref(), false),
            ExprKind::MutBorrow(x) => (x.as_ref(), true),
            _ => unreachable!(),
        };
        self.no_raw_borrow(e)?;
        let mk = if m {
            borrowck::Marker::Unique
        } else {
            borrowck::Marker::Shared
        };
        if matches!(x.kind, ExprKind::Range(..)) || self.is_slice(x) {
            let (p, et, len, vm, k) = self.view_as(x, mk, borrowck::Role::Let, e)?;
            if m && !vm {
                return Err(err(
                    line,
                    "cannot borrow this mutably; it is not declared with `var` (or `&mut`)",
                ));
            }
            return Ok(Binding::Slice(p, et, len, m, k));
        }
        let (p, t, pm) = self.ref_place(x)?;
        if m && !pm {
            return Err(err(
                line,
                "cannot borrow this mutably; it is not declared with `var` (or `&mut`)",
            ));
        }
        let p = self.bk_borrow(mk, p, borrowck::Role::Let, e);
        Ok(self.bind_ref_ptr(p, t, m, line))
    }

    /// A reference to `t` at pointer `p`. A shared scalar reference reads the value once: the
    /// borrow rules forbid changing it while the reference is in use.
    fn bind_ref_ptr(&mut self, p: String, t: Ty, m: bool, line: usize) -> Binding {
        match t {
            t @ Ty::Struct(..) => Binding::Res {
                slot: p,
                ty: t,
                mutable: m,
                owner: None,
            },
            t @ Ty::Array(..) => Binding::Slot(p, t, m),
            t if m => Binding::Slot(p, t, true),
            t => {
                let v = self.emit(Op::Load(p.clone()), line);
                // RFC-0013: the value is read once here, but the reference is still a loan
                // until its last use (syntax-v0 §6: the place is not changed while a `&` is
                // live). Each use re-marks it (see `bk_keep`), so the IR check sees the loan.
                if borrowck::emitting() && self.cand == Candidate::A {
                    self.bk_keep.insert(v.clone(), p);
                }
                Binding::Value(v, t)
            }
        }
    }

    /// Candidate A: lower `return &…` in a function that returns a reference.
    fn return_ref(&mut self, e: &Expr) -> R<String> {
        let (m, src) = self.ret_ref.clone().unwrap();
        if let ExprKind::Str(_) | ExprKind::ConstText(..) = &e.kind
            && self.ret_view
            && !m
        {
            // A text literal is static: it borrows nothing.
            let (p, et, len, _, k) = self.view(e)?;
            if k != self.ret_kind {
                return Err(view_mismatch(e.line, &et, self.ret_kind, &et, k));
            }
            self.emit_void(Op::Store("%ret.len".into(), len), e.line);
            return Ok(p);
        }
        if src.is_empty() {
            return Err(err(
                e.line,
                "a function without reference parameters can only return text literals (`&'static str`)",
            ));
        }
        self.no_raw_borrow(e)?;
        let (x, em) = match &e.kind {
            ExprKind::Inout(x) => (x.as_ref(), false),
            ExprKind::MutBorrow(x) => (x.as_ref(), true),
            ExprKind::Method(..) if self.view_kind(e).is_some() => (e, false),
            ExprKind::Var(n) if *n == src => (e, m),
            _ => {
                return Err(err(
                    e.line,
                    format!("return a borrow of `{src}`, like `&{src}[i]`"),
                ));
            }
        };
        if m && !em {
            return Err(err(e.line, "this function returns `&mut`; return `&mut …`"));
        }
        // By name and by binding: a local that shadows the parameter must not pass.
        let param = format!("%arg.{src}");
        let own = match self.lookup(&src) {
            Some(
                Binding::Slot(p, ..)
                | Binding::Slice(p, ..)
                | Binding::Value(p, _)
                | Binding::Res { slot: p, .. },
            ) => p == param,
            Some(Binding::Class { .. }) | None => false,
        };
        // RFC-0013 test mode: the IR check's return rule (§5.7) decides.
        if (root(x) != Some(src.as_str()) || !own) && !borrowck::old_checker_off() {
            return Err(err(
                e.line,
                format!("a returned reference must borrow from the parameter `{src}`"),
            ));
        }
        let Ty::Ptr { pointee, .. } = self.ret.clone() else {
            unreachable!()
        };
        if self.ret_view {
            let (p, et, len, vm, k) = self.view(x)?;
            if k != self.ret_kind {
                return Err(view_mismatch(e.line, &et, self.ret_kind, &et, k));
            }
            if et != *pointee {
                return Err(err(
                    e.line,
                    format!("expected a view of {pointee:?}, found a view of {et:?}"),
                ));
            }
            if m && !vm {
                return Err(err(
                    e.line,
                    "cannot return `&mut` to something that is not mutable",
                ));
            }
            self.emit_void(Op::Store("%ret.len".into(), len), e.line);
            return Ok(p);
        }
        let (p, t, pm) = self.ref_place(x)?;
        if t != *pointee {
            return Err(err(
                e.line,
                format!("expected a reference to {pointee:?}, found {t:?}"),
            ));
        }
        if m && !pm {
            return Err(err(
                e.line,
                "cannot return `&mut` to something that is not mutable",
            ));
        }
        Ok(p)
    }

    // ponytail: `ref_roots` is one map per function, so a later shadowing `let r = …` replaces the
    // roots seen by inner blocks checked afterwards. Safe because each outer statement is checked
    // whole: a nested borrow that goes through `r` makes the statement holding it a use of the
    // outer `r`, so the outer check sees any conflict in it. Give each block its own map if a
    // holder can ever be rebound to new views.
    /// Candidate A borrow check for one block, before lowering it. A reference bound with `let`
    /// is live from its statement to the last statement of the block that mentions that binding
    /// (whole statements; a loop that mentions it counts entirely; a later `let` of the same name
    /// ends it). While it is live, a statement may not use what it borrows from if it is `&mut`,
    /// and may not change it if it is `&`.
    fn check_borrows(&mut self, stmts: &[Stmt]) -> R<()> {
        self.check_borrows_typed(stmts, &[])
    }

    /// `check_borrows` where the first `pre.len()` statements are `let`s of the given types, or of
    /// a type not known (`None`): the names a `match` pattern binds, whose initializer is the
    /// scrutinee.
    fn check_borrows_typed(&mut self, stmts: &[Stmt], pre: &[Option<Ty>]) -> R<()> {
        // RFC-0013 §11.10 (B F12): the test mode with the syntactic loan pass off, so the IR
        // check alone decides (never reachable from a build).
        if borrowck::old_checker_off() {
            return Ok(());
        }
        // The names this block binds are not lowered yet: the check keeps its own scope, filled
        // statement by statement with the type each `let` gets (see `chk_binding`), so every type
        // question about them (`view_kind`, `field_type`, …) is answered as lowering will.
        self.scopes.push(HashMap::new());
        let unknown = std::mem::take(&mut self.chk_unknown);
        let r = self.check_borrows_in(stmts, pre);
        self.chk_unknown = unknown;
        self.scopes.pop();
        r
    }

    fn check_borrows_in(&mut self, stmts: &[Stmt], pre: &[Option<Ty>]) -> R<()> {
        // Holders with a destructor bound so far in this block, and the globals they view.
        let mut holders: Vec<(String, Vec<String>)> = Vec::new();
        // Resource bindings of this block are not lowered yet: find them from their initializers.
        for s in stmts {
            if let Stmt::Let { name, init, .. } = s {
                let res = match &init.kind {
                    ExprKind::StructLit(n, _) => resource(n).is_some_and(|i| !i.copy),
                    ExprKind::Call(f, _) if MEM_FNS.contains(&f.as_str()) => {
                        self.mem_ty(init).is_some_and(|t| !is_copy(&t))
                    }
                    ExprKind::Call(f, _) => self
                        .sigs
                        .get(f)
                        .is_some_and(|g| matches!(g.ret, Ty::Struct(..)) && !is_copy(&g.ret)),
                    ExprKind::Variant(Some(g), ..) if STD_TYPES.contains(&g.as_str()) => true,
                    ExprKind::Variant(Some(n), ..) => resource(n).is_some_and(|i| !i.copy),
                    ExprKind::Variant(None, ..) => s_ty(s).is_some_and(|t| !is_copy(&t)),
                    ExprKind::Method(r, m, _) => self
                        .method_ty(r, m)
                        .is_some_and(|t| matches!(t, Ty::Struct(..)) && !is_copy(&t)),
                    ExprKind::Var(n) => self.is_res_name(n),
                    ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..) => self
                        .chk_ty(init)
                        .is_some_and(|t| matches!(t, Ty::Struct(..)) && !is_copy(&t)),
                    _ => false,
                };
                if res {
                    self.borrow_res.insert(name.clone());
                }
            }
        }
        for (i, s) in stmts.iter().enumerate() {
            // RFC-0012 4.5 (pass 3, F2): no temporary holds a view or reference in stage 2.
            if let Stmt::Let {
                name, init, line, ..
            } = s
                && super::temps::is_temp(name)
                && let Some(t) = self.chk_ty(init).filter(holds_ref)
            {
                return Err(temp_holds_view(name, Some(&t), *line));
            }
            match s {
                Stmt::Let { init: e, .. }
                | Stmt::Expr(e)
                | Stmt::Tail(e)
                | Stmt::Return(Some(e), _)
                | Stmt::If { cond: e, .. }
                | Stmt::While { cond: e, .. }
                | Stmt::Match { scrut: e, .. } => self.expr_loans(e)?,
                Stmt::Assign { target, value, .. } | Stmt::OpAssign { target, value, .. } => {
                    // `G[i] = e`, `G[i] op= e`, `G[i].f = e` on a global collection.
                    let mut t = target;
                    while let ExprKind::Field(b, _) = &t.kind {
                        t = b;
                    }
                    if let ExprKind::Index(b, i) = &t.kind
                        && let ExprKind::Var(g) = &b.kind
                    {
                        self.coll_access(g, &[i, value])?;
                    }
                    self.expr_loans(target)?;
                    self.expr_loans(value)?;
                }
                Stmt::For { iter, end, .. } => {
                    self.expr_loans(iter)?;
                    if let Some((e, _)) = end {
                        self.expr_loans(e)?;
                    }
                }
                _ => {}
            }
            let Stmt::Let {
                mutable,
                name,
                ty,
                init,
                line,
            } = s
            else {
                continue;
            };
            let bases = self.borrows(init, name, *line)?;
            // RFC-0012 10.8: a holder bound earlier in this block is dropped after this binding
            // (latest first), and its destructor reads its views then. This binding's drop may
            // not change a `global var` they view (with a type not known, any destructor this
            // function may run counts). A reference owns nothing.
            if name != "_" && !holders.is_empty() {
                let owned = match pre.get(i) {
                    Some(t) => t.clone(),
                    None => match (ty.as_ref(), &init.kind) {
                        (Some(t), _) => ir_ty(t, *line).ok(),
                        (None, ExprKind::Inout(_) | ExprKind::MutBorrow(_)) => Some(Ty::Unit),
                        (None, _) => self.chk_ty(init),
                    },
                };
                let changes = |fx: &Self, g: &str| match &owned {
                    Some(Ty::Struct(n, _)) => fx.drop_changes(n, g),
                    Some(_) => false,
                    None => fx.drops_touch(g),
                };
                // It is dropped at the scope's end or at an early exit after it (rule B: the
                // entry guard brackets a foreign-reaching destructor there).
                let pairs: Vec<(String, String)> = holders
                    .iter()
                    .flat_map(|(h, gs)| gs.iter().map(move |g| (h.clone(), g.clone())))
                    .collect();
                for (h, g) in pairs {
                    let Some(rule) =
                        self.rule_b_as(&g, |fx| changes(fx, &g), &stmts[i..], "view_holder_drop")
                    else {
                        continue;
                    };
                    return Err(err(
                        *line,
                        format!(
                            "`{g}` is changed while `{h}` borrows it: `{name}` is bound after `{h}`, which holds a view of `{g}`, so it is dropped first at the end of their scope, and its destructor {} before `{h}`'s destructor runs with that view. Fix: bind `{name}` before `{h}`",
                            drop_how(rule, &g)
                        ),
                    )
                    .with("rule", rule));
                }
            }
            // Only now is the name bound: its initializer still sees an earlier binding of it.
            let b = match pre.get(i) {
                Some(t) => t.clone().map(|t| chk_binding(t, false)),
                None => self.chk_let(ty.as_ref(), init, *mutable, *line),
            };
            match b {
                Some(b) => {
                    self.chk_unknown.remove(name);
                    self.scopes.last_mut().unwrap().insert(name.clone(), b);
                }
                None => {
                    self.chk_unknown.insert(name.clone());
                    let b = Binding::Value("%chk".into(), Ty::Unit);
                    self.scopes.last_mut().unwrap().insert(name.clone(), b);
                }
            }
            // A view that borrows nothing (a text literal, a `&'static str`) is still a pointer
            // SSA value: `keep_across_await` keeps one used after an `await` or rejects it.
            if bases.is_empty() {
                // This binding of the name is no reference, whatever an earlier one was.
                self.ref_roots.remove(name);
                self.ref_mut.remove(name);
                continue;
            }
            let mutable = bases.iter().any(|(_, m)| *m);
            let mut roots = Vec::new();
            for (b, _) in &bases {
                roots.push(b.to_string());
                if let Some(more) = self.ref_roots.get(*b) {
                    roots.extend(more.iter().cloned());
                }
            }
            roots.sort();
            roots.dedup();
            self.ref_roots.insert(name.clone(), roots.clone());
            self.ref_mut.insert(name.clone(), mutable);
            // This binding ends where the name is bound again (whose initializer may still use it).
            let end = (i + 1..stmts.len())
                .find(|&j| matches!(&stmts[j], Stmt::Let { name: n, .. } if n == name))
                .unwrap_or(stmts.len() - 1);
            // A holder with a destructor uses its views again when it is dropped (end of block).
            let holder = match &init.kind {
                ExprKind::StructLit(n, _) => Some(n.clone()),
                _ => match self.chk_ty(init) {
                    Some(Ty::Struct(n, _)) => Some(n),
                    _ => None,
                },
            }
            .filter(|n| resource(n).is_some_and(|r| r.glue.is_some()));
            // RFC-0012 10.8: the drop lends the views to the destructor, as a move into a call
            // would. One that changes a `global var` they view would read it stale.
            // Under rule B a destructor that may reach foreign code changes what foreign code
            // re-entering the program may change; the entry guard brackets it where it is
            // dropped (the scope's end, an early exit, or a call it is moved into) when only an
            // entry the compiler cannot see could.
            if let Some(t) = &holder {
                let gs: Vec<String> = roots
                    .iter()
                    .filter(|r| *r != name && self.mut_global(r))
                    .cloned()
                    .collect();
                for g in gs {
                    let Some(rule) = self.rule_b_as(
                        &g,
                        |fx| fx.drop_changes(t, &g),
                        &stmts[i..],
                        "view_holder_drop",
                    ) else {
                        continue;
                    };
                    return Err(err(
                        *line,
                        format!(
                            "`{g}` is changed while `{name}` borrows it: `{name}` holds a view of `{g}`, and its destructor, which runs with that view when `{name}` is dropped, {}. Fix: change `{g}` outside the destructor, or keep an index into `{g}` in `{name}` instead of a view",
                            drop_how(rule, &g)
                        ),
                    )
                    .with("rule", rule));
                }
            }
            let dtor = holder.is_some();
            if dtor {
                let gs: Vec<String> = roots
                    .iter()
                    .filter(|r| *r != name && self.mut_global(r))
                    .cloned()
                    .collect();
                if !gs.is_empty() {
                    holders.push((name.clone(), gs));
                }
            }
            let last = if dtor {
                Some(stmts.len() - 1)
            } else {
                (i + 1..=end)
                    .rev()
                    .find(|&j| self.acc_stmt(&stmts[j], name) > 0)
            };
            let Some(last) = last else { continue };
            if last <= i {
                continue;
            }
            // RFC-0003 a2: a task never holds a borrow across a suspension (its state would point
            // into itself). A view that borrows only views of text literals (`&s[a..b]`,
            // `s.as_bytes()`) borrows nothing of the task: `keep_across_await` decides on the
            // lowered code whether it can be kept.
            if self.task.is_some()
                && stmts[i + 1..=last]
                    .iter()
                    .any(|s2| self.acc_stmt(s2, AWAIT) > 0)
                && !roots
                    .iter()
                    .filter(|r| *r != name)
                    .all(|r| self.literal_view(stmts, i, r))
            {
                if let Some(g) = roots.iter().find(|r| *r != name && self.mut_global(r)) {
                    return Err(err(
                        *line,
                        format!(
                            "`{name}` borrows the `global var` `{g}` and is still in use after an `await`, where another task or entry may change `{g}` (RFC-0012 §4.7.3); copy what you need, or take the borrow again after the `await`"
                        ),
                    )
                    .with("rule", "global_borrow_escapes"));
                }
                return Err(err(
                    *line,
                    format!(
                        "`{name}` borrows `{}` and is still in use after an `await`; an async task cannot keep a borrow of its own locals across `await` (RFC-0003 a2). Keep the bytes in a pool slot indexed by the task and pass the index, or end the borrow before the `await`",
                        roots.iter().find(|r| *r != name).unwrap_or(&roots[0])
                    ),
                )
                .with("rule", "a2_borrow_across_await"));
            }
            for s2 in &stmts[i + 1..=last] {
                for r in roots.iter().filter(|r| *r != name) {
                    if self.mut_global(r) {
                        let in_task = self.task.is_some() && self.acc_stmt(s2, AWAIT) > 0;
                        let rule = self.rule_b(
                            r,
                            |fx| fx.acc_stmt(s2, r) > u8::from(!mutable),
                            std::slice::from_ref(s2),
                        );
                        let msg = if mutable {
                            format!(
                                "`{r}` is used while `{name}` (a `&mut` borrow of it) is still in use"
                            )
                        } else {
                            format!("`{r}` is changed while `{name}` borrows it")
                        };
                        match rule {
                            // Another task may run at the `await` (RFC-0012 §4.7.3).
                            Some("global_borrow_call") if in_task => {
                                return Err(err(
                                    *line,
                                    format!(
                                        "{msg}: a borrow of a `global var` may not be live across `await`, where another entry may run"
                                    ),
                                )
                                .with("rule", "global_borrow_escapes"));
                            }
                            Some("global_borrow_call") => {
                                return Err(err(*line, msg).with("rule", "global_borrow_call"));
                            }
                            Some(rule) => return Err(foreign_err(r, *line, rule)),
                            None => continue,
                        }
                    }
                    let a = self.acc_stmt(s2, r);
                    if mutable && a > 0 {
                        return Err(err(
                            *line,
                            format!(
                                "`{r}` is used while `{name}` (a `&mut` borrow of it) is still in use"
                            ),
                        ));
                    }
                    if !mutable && a > 1 {
                        // A move of a `&mut` loan this one derives from (Rust's E0505).
                        let moved = self.mut_ref_name(r) && {
                            self.no_ref_moves.set(true);
                            let plain = self.acc_stmt(s2, r);
                            self.no_ref_moves.set(false);
                            plain < 2
                        };
                        if moved {
                            return Err(err(
                                *line,
                                format!(
                                    "`{r}` is moved while `{name}` borrows from it: `{r}` is a `&mut` loan, and moving it (into a holder, another binding or a value) is a unique access, so the new owner and `{name}` would alias with one of them writable. End the use of `{name}` before the move, or borrow `{name}` from the new owner"
                                ),
                            )
                            .with("rule", "move_while_borrowed"));
                        }
                        return Err(err(
                            *line,
                            format!("`{r}` is changed while `{name}` borrows it"),
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// The binding `let name[: ty] = init` will make, found without lowering it; `None` when its
    /// type cannot be told up front (the borrow check is then conservative about it).
    fn chk_let(
        &self,
        ty: Option<&TyExpr>,
        init: &Expr,
        mutable: bool,
        line: usize,
    ) -> Option<Binding> {
        if let Some(TyExpr::Ref(false, inner)) = ty
            && let Ok(Some((et, k))) = view_target(inner, line)
        {
            return Some(chk_binding(view_field_ty(false, et, k), false));
        }
        if let Some(t) = ty {
            return ir_ty(t, line).ok().map(|t| chk_binding(t, mutable));
        }
        match &init.kind {
            ExprKind::Inout(x) | ExprKind::MutBorrow(x)
                if matches!(x.kind, ExprKind::Range(..)) || self.is_slice(x) =>
            {
                let m = matches!(init.kind, ExprKind::MutBorrow(_));
                let (_, et, k) = view_field(&self.chk_ty(x)?)?;
                Some(chk_binding(view_field_ty(m, et, k), false))
            }
            ExprKind::Inout(x) | ExprKind::MutBorrow(x) => {
                let m = matches!(init.kind, ExprKind::MutBorrow(_));
                Some(chk_binding(ptr_to(self.place_ty(x)?), m))
            }
            _ => self.chk_ty(init).map(|t| chk_binding(t, mutable)),
        }
    }

    /// The type of the binding `n` (views in their stored form), if it can be told.
    fn name_ty(&self, n: &str) -> Option<Ty> {
        if self.chk_unknown.contains(n) {
            return None;
        }
        match self.lookup(n) {
            Some(
                Binding::Value(_, t)
                | Binding::Slot(_, t, _)
                | Binding::Res { ty: t, .. }
                | Binding::Class { ty: t, .. },
            ) => Some(t),
            Some(Binding::Slice(_, et, _, m, k)) => Some(view_field_ty(m, et, k)),
            None => self
                .globals
                .get(n)
                .filter(|g| !g.atomic)
                .map(|g| g.ty.clone()),
        }
    }

    /// The type of the value of `e`, without lowering it: a view is its stored form
    /// (`view_field_ty`), a returned reference a pointer. `None` when it cannot be told.
    fn chk_ty(&self, e: &Expr) -> Option<Ty> {
        let view = |m: bool, et: Ty, k: VKind| Some(view_field_ty(m, et, k));
        match &e.kind {
            ExprKind::Int(_, s) => Some(match s.as_deref() {
                Some(s) => ir_ty(&TyExpr::Named(s.to_string()), e.line).ok()?,
                None => u32t(),
            }),
            ExprKind::Float(..) => Some(Ty::Float { bits: 64 }),
            ExprKind::Bool(_) | ExprKind::Not(_) => Some(Ty::Bool),
            ExprKind::Unit => Some(Ty::Unit),
            ExprKind::Neg(x) => self.chk_ty(x),
            ExprKind::Bin(op, a, _) => {
                if matches!(*op, "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||") {
                    Some(Ty::Bool)
                } else {
                    self.chk_ty(a)
                        .filter(|t| matches!(t, Ty::Int { .. } | Ty::Float { .. }))
                }
            }
            ExprKind::Cast(_, t) => ir_ty(t, e.line).ok(),
            ExprKind::Str(_) | ExprKind::ConstText(..) => view(false, u8t(), VKind::Str),
            ExprKind::Bytes(bs) => Some(Ty::Array(Box::new(u8t()), bs.len() as u64)),
            ExprKind::ArrayRepeat(x, n) => Some(Ty::Array(Box::new(self.chk_ty(x)?), *n)),
            // The first element whose type is written gives the element type (RFC-0012 4.2).
            ExprKind::ArrayList(xs) => {
                let first = xs.iter().find(|x| !untyped(x)).unwrap_or(&xs[0]);
                Some(Ty::Array(Box::new(self.chk_ty(first)?), xs.len() as u64))
            }
            ExprKind::ArrayRepeatN(..) => None,
            ExprKind::Var(n) => self.name_ty(n),
            ExprKind::Call(f, _) if f == BUILTIN_FNS[1] => Some(u64t()),
            ExprKind::Call(f, _) if BUILTIN_FNS[2..].contains(&f.as_str()) => Some(i32t()),
            ExprKind::Call(f, _) if MEM_FNS.contains(&f.as_str()) => self.mem_ty(e),
            ExprKind::Call(f, _) => {
                let s = self.sigs.get(f)?;
                if s.ret_view {
                    let Ty::Ptr { pointee, .. } = &s.ret else {
                        return None;
                    };
                    return view(s.ret_ref.unwrap_or(false), (**pointee).clone(), s.ret_kind);
                }
                Some(s.ret.clone())
            }
            ExprKind::Await(x) => self.chk_ty(x),
            ExprKind::Method(r, m, args) => {
                if let Some(c) = self.coll_of_expr(r) {
                    return match m.as_str() {
                        "as_slice" | "as_mut_slice" => {
                            view(m == "as_mut_slice", c.elem.clone(), VKind::Elems)
                        }
                        "as_str" => view(false, u8t(), VKind::Str),
                        "push" | "clear" | "truncate" | "reserve" => self.method_ty(r, m),
                        _ => self.method_ty(r, m).filter(|t| *t != Ty::Unit),
                    };
                }
                // `o.is_some()` gives a `bool` that borrows nothing.
                if matches!(m.as_str(), "is_some" | "is_none")
                    && args.is_empty()
                    && self
                        .recv_ty(r)
                        .is_some_and(|t| ty_name(&t).starts_with("Option<"))
                {
                    return Some(Ty::Bool);
                }
                match (self.view_kind(r)?, m.as_str(), args.len()) {
                    (VKind::Str, "as_bytes", 0) | (VKind::CStr, "to_bytes", 0) => {
                        view(false, u8t(), VKind::Elems)
                    }
                    (VKind::Str, "get", 1) => self.holder_ty(e),
                    (_, "len" | "byte_len" | "count_scalars", 0) => Some(u32t()),
                    _ => None,
                }
            }
            ExprKind::Field(..) | ExprKind::Index(..) => {
                self.place_ty(e).or_else(|| self.field_type(e))
            }
            ExprKind::Range(b, ..) => {
                let (m, et, k) = match self.chk_ty(b)? {
                    Ty::Array(et, _) => (false, *et, VKind::Elems),
                    t => view_field(&t)?,
                };
                view(m, et, k)
            }
            ExprKind::Inout(x) | ExprKind::MutBorrow(x) => match self.chk_ty(x)? {
                t if view_field(&t).is_some() => Some(t),
                t => Some(ptr_to(t)),
            },
            ExprKind::Deref(x) => match self.chk_ty(x)? {
                Ty::Ptr { pointee, .. } => Some(*pointee),
                t => Some(t),
            },
            ExprKind::StructLit(n, _) => resource(n).map(|i| i.ty),
            ExprKind::Variant(Some(n), ..) if !STD_TYPES.contains(&n.as_str()) => {
                resource(n).filter(|i| i.variants.is_some()).map(|i| i.ty)
            }
            ExprKind::Try(x) => self.try_ty(x),
            ExprKind::UnsafeBlock(st, x) if st.is_empty() => self.chk_ty(x),
            // The type of the first branch whose value can be told without its own bindings.
            ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..) => {
                let mut vs = Vec::new();
                branch_values(e, false, &mut vs);
                vs.iter()
                    .filter(|(v, local)| !local || names_free(v))
                    .find_map(|(v, _)| self.chk_ty(v))
            }
            ExprKind::Return(_) | ExprKind::Break(_) | ExprKind::Continue(_) => None,
            ExprKind::Variant(..)
            | ExprKind::UnsafeBlock(..)
            | ExprKind::Static(..)
            | ExprKind::Span(..) => None,
        }
    }

    /// Candidate A: the variables that the value of `e` borrows when it is stored in `holder`
    /// (a `let` binding, or a resource that keeps views), each with whether the borrow is
    /// `&mut`. A value whose type cannot hold a view or reference borrows nothing. Otherwise the
    /// forms that are understood exactly are `&x`, `&mut x`, `&x[a..b]`, reference names, view
    /// methods (`as_slice`, `as_str`, `as_bytes`, …), calls returning references or view holders
    /// (through any nesting, like `id(&mut v)`), fields, `?`, `unsafe { … }`, and struct / enum
    /// literals, whose components borrow together and are checked against each other like the
    /// arguments of one call. Anything else that may hold a borrow, or whose type cannot be told
    /// before lowering, borrows every variable it mentions (conservative, never permissive).
    fn borrows<'e>(&self, e: &'e Expr, holder: &str, line: usize) -> R<Vec<(&'e str, bool)>> {
        // A reference name borrows what it borrows, whatever it refers to.
        if let ExprKind::Var(n) = &e.kind
            && self.ref_roots.contains_key(n)
        {
            return Ok(vec![(
                n.as_str(),
                self.ref_mut.get(n).copied().unwrap_or(true),
            )]);
        }
        let reference = matches!(e.kind, ExprKind::Inout(_) | ExprKind::MutBorrow(_))
            || self.joins_reference(e);
        if !reference && self.chk_ty(e).is_some_and(|t| !holds_ref(&t)) {
            return Ok(Vec::new());
        }
        // A statement value with temporaries (RFC-0012 4.5): `{ let temp.1 = f(); g(&temp.1) }`
        // whose tail cannot hold a borrow borrows nothing (the hidden names are its own).
        if !reference
            && let ExprKind::Block(st, Some(t)) = &e.kind
            && st
                .iter()
                .all(|s| matches!(s, Stmt::Let { name, .. } if super::temps::is_hidden(name)))
            && (self.chk_ty(t).is_some_and(|t| !holds_ref(&t))
                // An operator, a cast or a literal gives a scalar, whatever its operands are.
                || matches!(
                    t.kind,
                    ExprKind::Bin(..)
                        | ExprKind::Not(_)
                        | ExprKind::Neg(_)
                        | ExprKind::Cast(..)
                        | ExprKind::Int(..)
                        | ExprKind::Float(..)
                        | ExprKind::Bool(_)
                ))
        {
            return Ok(Vec::new());
        }
        if let Some(bs) = self.borrows_exact(e, holder, line)? {
            return Ok(bs);
        }
        let mut out = Vec::new();
        self.mentioned(e, &mut out);
        out.sort();
        out.dedup();
        Ok(out)
    }

    /// An `if`/`match`/block some branch of which gives a reference (`&x`, `&mut x`, or a
    /// reference name such as a reference parameter): its checking type is the referent's
    /// (`P`, not `&mut P`), so the type alone does not tell that it borrows (review of #105).
    fn joins_reference(&self, e: &Expr) -> bool {
        if !matches!(
            e.kind,
            ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..)
        ) {
            return false;
        }
        let mut vs = Vec::new();
        branch_values(e, false, &mut vs);
        vs.iter().any(|(v, _)| match &v.kind {
            ExprKind::Inout(_) | ExprKind::MutBorrow(_) => true,
            ExprKind::Var(n) => self.ref_roots.contains_key(n),
            _ => false,
        })
    }

    /// The forms `borrows` understands exactly; `None` for any other.
    fn borrows_exact<'e>(
        &self,
        e: &'e Expr,
        holder: &str,
        line: usize,
    ) -> R<Option<Vec<(&'e str, bool)>>> {
        let shared = |bs: Vec<(&'e str, bool)>| bs.into_iter().map(|(r, _)| (r, false)).collect();
        Ok(match &e.kind {
            // Text literals and the text of a const table are static: they borrow nothing.
            ExprKind::Str(_) | ExprKind::ConstText(..) => Some(Vec::new()),
            ExprKind::Inout(x) => self.arg_root(x).map(|r| vec![(r, false)]),
            ExprKind::MutBorrow(x) => self.arg_root(x).map(|r| vec![(r, true)]),
            ExprKind::Call(f, args)
                if self
                    .sigs
                    .get(f)
                    .is_some_and(|s| s.ret_ref.is_some() || s.ret_holds) =>
            {
                // No reference parameter: a `&'static str` that borrows nothing.
                let sig = &self.sigs[f];
                let Some(a) = sig
                    .params
                    .iter()
                    .position(|p| p.by_ref)
                    .and_then(|k| args.get(k))
                else {
                    return Ok(Some(Vec::new()));
                };
                let mut bs = self.borrows(a, holder, line)?;
                if bs.is_empty() {
                    bs = self
                        .arg_root(a)
                        .map(|r| vec![(r, false)])
                        .unwrap_or_default();
                }
                // Conservatively, the result also borrows what any other reference or view
                // argument reaches (elision names one, but a view argument still lends).
                for (x, p) in args.iter().zip(&sig.params) {
                    if !std::ptr::eq(x, a) && (p.by_ref || matches!(p.pty, PTy::Slice(..))) {
                        let mut roots = Vec::new();
                        self.loan_roots(x, &mut roots);
                        bs.extend(roots.into_iter().map(|r| (r, false)));
                    }
                }
                // The result is as mutable as the returned reference says.
                if let Some(m) = sig.ret_ref {
                    for b in &mut bs {
                        b.1 = m;
                    }
                }
                Some(bs)
            }
            // A view of the receiver's own elements: it borrows the place.
            ExprKind::Method(r, m, _)
                if matches!(m.as_str(), "as_slice" | "as_mut_slice" | "as_str") =>
            {
                self.arg_root(r).map(|x| vec![(x, m == "as_mut_slice")])
            }
            // Views of text (RFC-0006): `s.as_bytes()`, `c.to_bytes()`, `s.get(a..b)` of a view
            // `s` borrow what `s` borrows.
            ExprKind::Method(r, m, _)
                if matches!(m.as_str(), "as_bytes" | "to_bytes" | "get")
                    && self.chk_ty(r).is_some_and(|t| view_field(&t).is_some()) =>
            {
                Some(shared(self.borrows(r, holder, line)?))
            }
            // A part copied out of a value borrows what that value does (a view field copied out
            // is shared).
            ExprKind::Field(..) => self.arg_root(e).map(|r| vec![(r, false)]),
            ExprKind::UnsafeBlock(st, x) if st.is_empty() => Some(self.borrows(x, holder, line)?),
            // RFC-0012 4.3 (pass 3, F2): a joined value borrows everything any branch's value
            // borrows. A branch that names its own bindings is not understood exactly.
            ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..) => {
                let mut vs = Vec::new();
                branch_values(e, false, &mut vs);
                if vs.iter().any(|(_, local)| *local) {
                    return Ok(None);
                }
                let mut out = Vec::new();
                for (v, _) in vs {
                    out.extend(self.borrows(v, holder, line)?);
                }
                out.sort();
                out.dedup();
                Some(out)
            }
            ExprKind::Try(x) => Some(shared(self.borrows(x, holder, line)?)),
            ExprKind::StructLit(_, fs) => {
                let parts: Vec<&Expr> = fs.iter().map(|(_, x)| x).collect();
                Some(self.borrows_together(&parts, holder, line)?)
            }
            ExprKind::Variant(_, _, xs) => {
                let parts: Vec<&Expr> = xs.iter().collect();
                Some(self.borrows_together(&parts, holder, line)?)
            }
            _ => None,
        })
    }

    /// The conservative answer of `borrows`: every variable `e` mentions that is not a plain
    /// scalar, `&mut` when it is reached through `&mut` or `as_mut_slice`.
    fn mentioned<'e>(&self, e: &'e Expr, out: &mut Vec<(&'e str, bool)>) {
        let sub = |x: &'e Expr, out: &mut Vec<(&'e str, bool)>| self.mentioned(x, out);
        match &e.kind {
            ExprKind::Var(n) => {
                let scalar = !self.ref_roots.contains_key(n)
                    && matches!(
                        self.name_ty(n),
                        Some(Ty::Int { .. } | Ty::Bool | Ty::Float { .. })
                    );
                if !scalar {
                    out.push((n.as_str(), false));
                }
            }
            ExprKind::Int(..)
            | ExprKind::Float(..)
            | ExprKind::Bool(_)
            | ExprKind::Unit
            | ExprKind::Bytes(_)
            | ExprKind::Str(_) => {}
            ExprKind::Inout(x) => {
                out.extend(self.arg_root(x).map(|r| (r, false)));
                sub(x, out);
            }
            ExprKind::MutBorrow(x) => {
                out.extend(self.arg_root(x).map(|r| (r, true)));
                sub(x, out);
            }
            ExprKind::Method(r, k, xs) => {
                if k == "as_mut_slice" {
                    out.extend(self.arg_root(r).map(|x| (x, true)));
                }
                sub(r, out);
                xs.iter().for_each(|x| sub(x, out));
            }
            ExprKind::Span(a, b) | ExprKind::Bin(_, a, b) | ExprKind::Index(a, b) => {
                sub(a, out);
                sub(b, out);
            }
            ExprKind::Range(a, b, c) => {
                sub(a, out);
                sub(b, out);
                sub(c, out);
            }
            ExprKind::Not(x)
            | ExprKind::Neg(x)
            | ExprKind::Cast(x, _)
            | ExprKind::Deref(x)
            | ExprKind::Field(x, _)
            | ExprKind::ArrayRepeat(x, _)
            | ExprKind::ArrayRepeatN(x, _)
            | ExprKind::ConstText(_, x)
            | ExprKind::Try(x)
            | ExprKind::Await(x) => sub(x, out),
            ExprKind::Call(_, xs)
            | ExprKind::ArrayList(xs)
            | ExprKind::Static(_, _, xs)
            | ExprKind::Variant(_, _, xs) => xs.iter().for_each(|x| sub(x, out)),
            ExprKind::StructLit(_, fs) => fs.iter().for_each(|(_, x)| sub(x, out)),
            ExprKind::UnsafeBlock(st, x) => {
                // The value may come from a `let` of the block: everything its statements mention.
                for s in st {
                    match s {
                        Stmt::Let { init: y, .. } | Stmt::Expr(y) | Stmt::Tail(y) => sub(y, out),
                        Stmt::Assign { target, value, .. }
                        | Stmt::OpAssign { target, value, .. } => {
                            sub(target, out);
                            sub(value, out);
                        }
                        _ => {}
                    }
                }
                sub(x, out);
            }
            ExprKind::Block(..)
            | ExprKind::If(..)
            | ExprKind::Match(..)
            | ExprKind::Return(_)
            | ExprKind::Break(_)
            | ExprKind::Continue(_) => {
                let mut all = Vec::new();
                sub_exprs(e, &mut all);
                for x in all {
                    sub(x, out);
                }
            }
        }
    }

    /// What the parts of one literal borrow. Each part is evaluated while the borrows of the
    /// others are being stored, so they may not overlap (the rule for the arguments of a call).
    /// A part that stores a loan held by an earlier `let` (`H { a: a, b: b }` after
    /// `let b = &a[0..2];`) uses what that loan borrows: shared for a `&` loan, unique for a
    /// `&mut` one.
    fn borrows_together<'e>(
        &self,
        parts: &[&'e Expr],
        holder: &str,
        line: usize,
    ) -> R<Vec<(&'e str, bool)>> {
        let mut out = Vec::new();
        let stored: Vec<Vec<(&'e str, bool)>> = parts
            .iter()
            .map(|y| self.borrows(y, holder, line))
            .collect::<R<_>>()?;
        for (i, bs) in stored.iter().enumerate() {
            for &(r, m) in bs {
                for (j, y) in parts.iter().enumerate() {
                    let held = stored[j]
                        .iter()
                        .filter(|(n, _)| {
                            *n != r
                                && self
                                    .ref_roots
                                    .get(*n)
                                    .is_some_and(|rs| rs.iter().any(|x| x == r))
                        })
                        .map(|&(_, m2)| 1 + u8::from(m2))
                        .max()
                        .unwrap_or(0);
                    let a = self.acc_moved(y, r).max(held);
                    if j != i && ((m && a > 0) || (!m && a > 1)) {
                        return Err(err(
                            line,
                            format!(
                                "`{r}` is borrowed by one part of `{holder}` and used in a conflicting way by another"
                            ),
                        ));
                    }
                }
            }
            out.extend(bs);
        }
        Ok(out)
    }

    /// How a statement touches `name`: 0 not at all, 1 reads, 2 changes, moves or borrows mutably.
    fn acc_stmt(&self, s: &Stmt, name: &str) -> u8 {
        // A nested scope drops what it owns at its end, `let _ = x;` and `x;` drop `x`; a
        // destructor may change a global.
        let scope = !matches!(
            s,
            Stmt::Let { .. }
                | Stmt::Assign { .. }
                | Stmt::OpAssign { .. }
                | Stmt::Expr(_)
                | Stmt::Return(..)
                | Stmt::Break(..)
                | Stmt::Continue(..)
                | Stmt::Shared { .. }
        ) || matches!(s, Stmt::Let { name, .. } if name == "_")
            || matches!(
                s,
                Stmt::Expr(Expr {
                    kind: ExprKind::Var(_),
                    ..
                })
            );
        let dl = if scope && self.mut_global(name) {
            self.drop_level(name)
        } else {
            0
        };
        // Assigning over a `global var` drops its old value in place: the destructors of what
        // it holds run there, and may change another global (#187, ADR-0040).
        let dl = match s {
            Stmt::Assign {
                target:
                    Expr {
                        kind: ExprKind::Var(t),
                        ..
                    },
                ..
            } if self.mut_global(name) && self.mut_global(t) => {
                dl.max(self.drop_of_level(&self.globals[t].ty, name))
            }
            _ => dl,
        };
        if dl == 2 {
            return 2;
        }
        let block = |b: &[Stmt]| b.iter().map(|s| self.acc_stmt(s, name)).max().unwrap_or(0);
        dl.max(match s {
            Stmt::Let { init, .. } => self.acc_moved(init, name),
            Stmt::Assign { target, value, .. } | Stmt::OpAssign { target, value, .. } => {
                let t = if self.arg_root(target) == Some(name) {
                    2
                } else {
                    self.acc_expr(target, name)
                };
                t.max(self.acc_moved(value, name))
            }
            Stmt::Expr(e) | Stmt::Tail(e) => self.acc_expr(e, name),
            Stmt::If { cond, then, els } => {
                self.acc_expr(cond, name).max(block(then)).max(block(els))
            }
            Stmt::While { cond, body } => self.acc_expr(cond, name).max(block(body)),
            Stmt::For {
                iter, end, body, ..
            } => {
                let e = end.as_ref().map_or(0, |(e, _)| self.acc_expr(e, name));
                self.acc_expr(iter, name).max(e).max(block(body))
            }
            Stmt::Labeled(_, s) => self.acc_stmt(s, name),
            Stmt::Loop(b, _) | Stmt::Critical(b, _) | Stmt::Block(b) | Stmt::Unsafe(b) => block(b),
            Stmt::Return(Some(e), _) => self.acc_moved(e, name),
            Stmt::Return(None, _) | Stmt::Break(..) | Stmt::Continue(..) | Stmt::Shared { .. } => 0,
            Stmt::Match { scrut, arms, .. } => arms
                .iter()
                .map(|(_, b)| block(b))
                .fold(self.acc_moved(scrut, name), u8::max),
        })
    }

    /// Loans of a `global var` inside one expression: a view of it formed as an index base, a
    /// range base or a method receiver is held while the index, the bounds or the arguments
    /// are evaluated, so none of those may change it (or, for a `&mut` view, use it). A view
    /// lent to a call is checked at the call; one bound with `let` by `check_borrows`.
    /// An access that changes a global collection (`G.push(a)`, `G[i] = e`) borrows it for the
    /// whole statement part, from the receiver or index to the store or the method's return
    /// (RFC-0012 §4.7.3, soundness finding 4). A checking span only: the right side and the
    /// arguments still run first (M4). Inside it, a call that may name `G`, a change of `G`,
    /// and a method of `G` other than the closed read-only list are rule-B errors.
    fn coll_access(&mut self, g: &str, parts: &[&Expr]) -> R<()> {
        if !self.mut_global(g)
            || !self
                .globals
                .get(g)
                .is_some_and(|i| colls::coll_of(&i.ty).is_some())
        {
            return Ok(());
        }
        const READS: &[&str] = &[
            "len",
            "capacity",
            "byte_len",
            "is_empty",
            "contains_key",
            "get",
        ];
        for x in parts {
            let part = [Stmt::Expr((*x).clone())];
            let bad = |fx: &Self| {
                let mut b = fx.acc_expr(x, g) > 1;
                each_expr(&part, &mut |y| match &y.kind {
                    ExprKind::Call(f, _) => b |= fx.call_touches(f, g) > 0,
                    ExprKind::Method(r, m, _)
                        if matches!(&r.kind, ExprKind::Var(n) if n == g)
                            && !READS.contains(&m.as_str()) =>
                    {
                        b = true
                    }
                    _ => {}
                });
                b
            };
            match self.rule_b(g, bad, &part) {
                Some("global_borrow_call") => {
                    return Err(err(
                        x.line,
                        format!(
                            "`{g}` is borrowed for this whole access, and this part may name or change it (a call that reaches `{g}`, or a method of `{g}` other than `len`, `capacity`, `byte_len`, `is_empty`, `contains_key` or `get`); bind the value first: `let x = …;` then use `x`"
                        ),
                    )
                    .with("rule", "global_borrow_call"));
                }
                Some(rule) => return Err(foreign_err(g, x.line, rule)),
                None => {}
            }
        }
        Ok(())
    }

    fn loan_held(&mut self, base: &Expr, later: &[&Expr]) -> R<()> {
        let mut roots = Vec::new();
        self.loan_roots(base, &mut roots);
        let Some(g) = roots
            .into_iter()
            .find(|g| self.mut_global(g))
            .map(str::to_string)
        else {
            return Ok(());
        };
        let mut_view = {
            let mut m = false;
            each_expr(std::slice::from_ref(&Stmt::Expr(base.clone())), &mut |x| {
                m |= matches!(&x.kind, ExprKind::MutBorrow(_))
                    || matches!(&x.kind, ExprKind::Method(_, k, _) if k == "as_mut_slice");
            });
            m
        };
        for x in later {
            let part = [Stmt::Expr((*x).clone())];
            match self.rule_b(&g, |fx| fx.acc_expr(x, &g) > u8::from(!mut_view), &part) {
                Some("global_borrow_call") => {
                    return Err(err(
                        x.line,
                        format!(
                            "`{g}` is a `global var` viewed here, and a later part of the same expression may change it{} while the view is in use (it would keep the old length); bind that part with `let` first",
                            if mut_view { " or use it" } else { "" }
                        ),
                    )
                    .with("rule", "global_borrow_call"));
                }
                Some(rule) => return Err(foreign_err(&g, x.line, rule)),
                None => {}
            }
        }
        Ok(())
    }

    fn expr_loans(&mut self, e: &Expr) -> R<()> {
        match &e.kind {
            ExprKind::Int(..)
            | ExprKind::Float(..)
            | ExprKind::Bool(_)
            | ExprKind::Unit
            | ExprKind::Bytes(_)
            | ExprKind::Str(_)
            | ExprKind::Var(_) => Ok(()),
            // A plain place (`G[i]`) has its index evaluated before its address is taken.
            ExprKind::Index(b, i) => {
                if !plain_path(b) {
                    self.loan_held(b, &[i])?;
                }
                self.expr_loans(b)?;
                self.expr_loans(i)
            }
            ExprKind::Range(b, lo, hi) => {
                self.loan_held(b, &[lo, hi])?;
                self.expr_loans(b)?;
                self.expr_loans(lo)?;
                self.expr_loans(hi)
            }
            ExprKind::Method(r, m, xs) => {
                if let ExprKind::Var(g) = &r.kind
                    && colls::MUTATING.contains(&m.as_str())
                {
                    self.coll_access(g, &xs.iter().collect::<Vec<_>>())?;
                }
                self.loan_held(r, &xs.iter().collect::<Vec<_>>())?;
                self.expr_loans(r)?;
                xs.iter().try_for_each(|x| self.expr_loans(x))
            }
            ExprKind::Not(x)
            | ExprKind::Neg(x)
            | ExprKind::Cast(x, _)
            | ExprKind::ArrayRepeat(x, _)
            | ExprKind::ArrayRepeatN(x, _)
            | ExprKind::ConstText(_, x)
            | ExprKind::Inout(x)
            | ExprKind::MutBorrow(x)
            | ExprKind::Deref(x)
            | ExprKind::Field(x, _)
            | ExprKind::Try(x)
            | ExprKind::Await(x) => self.expr_loans(x),
            ExprKind::Bin(_, a, b) | ExprKind::Span(a, b) => {
                self.expr_loans(a)?;
                self.expr_loans(b)
            }
            ExprKind::Call(_, xs)
            | ExprKind::ArrayList(xs)
            | ExprKind::Static(_, _, xs)
            | ExprKind::Variant(_, _, xs) => xs.iter().try_for_each(|x| self.expr_loans(x)),
            ExprKind::StructLit(_, fs) => fs.iter().try_for_each(|(_, x)| self.expr_loans(x)),
            // Its statements are checked as a block of their own.
            ExprKind::UnsafeBlock(_, x) => self.expr_loans(x),
            // RFC-0012 4.3: the condition, the scrutinee and each branch's value; a branch's
            // statements are checked as a block of their own when the branch is lowered.
            ExprKind::If(c, t, els) => {
                self.expr_loans(c)?;
                self.expr_loans(t)?;
                els.as_deref().map_or(Ok(()), |x| self.expr_loans(x))
            }
            ExprKind::Match(x, arms) => {
                self.expr_loans(x)?;
                arms.iter().try_for_each(|(_, b)| self.expr_loans(b))
            }
            ExprKind::Block(_, tail) => tail.as_deref().map_or(Ok(()), |t| self.expr_loans(t)),
            ExprKind::Return(v) => v.as_deref().map_or(Ok(()), |v| self.expr_loans(v)),
            ExprKind::Break(_) | ExprKind::Continue(_) => Ok(()),
        }
    }

    /// The places an argument lends: `view_roots`, and for a joined `if`/`match`/block also
    /// every variable any branch reaches into (`loan_roots`), so the argument checks see them all.
    fn arg_roots(&self, e: &Expr) -> impl Iterator<Item = String> {
        let mut rs = self.view_roots(e);
        if matches!(
            e.kind,
            ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..)
        ) {
            self.loan_roots(e, &mut rs);
        }
        let mut out: Vec<String> = rs.into_iter().map(str::to_string).collect();
        out.sort();
        out.dedup();
        out.into_iter()
    }

    /// A view (its pointer and length) is made before the `parts` that use it run (an index,
    /// range bounds, the range of text `get`): none of them may change what the view borrows
    /// (`v.as_slice()[pushr(&mut v)]`, `&v[0..pushr(&mut v)]`, `{ v.as_slice() }[…]`), or the
    /// bounds would be checked against the old length (ADR-0007 principle 2).
    fn view_first(&self, base: &Expr, parts: &[&Expr], what: &str, verb: &str) -> R<()> {
        for r in self.view_roots(base) {
            let mut roots = vec![r.to_string()];
            roots.extend(self.ref_roots.get(r).cloned().unwrap_or_default());
            for g in &roots {
                // RFC-0013 test mode: the IR check decides this loan of a local (§11.10).
                if borrowck::old_checker_off() {
                    continue;
                }
                if let Some(x) = parts.iter().find(|x| self.acc_expr(x, g) > 1) {
                    return Err(err(
                        x.line,
                        format!(
                            "the {what} changes `{g}`, which the view it {verb} borrows; bind the {what} with `let` first"
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    /// The variables a view, reference or place expression lends: what `arg_root` gives, and
    /// through a value scope (the value of a block, `if` or `match`, RFC-0012 4.3) the union
    /// over its result-producing branches, wherever it sits among the forms `arg_root` looks
    /// through (`idv({ v.as_slice() })`, `{ if c { a.as_slice() } else { b.as_slice() } }`).
    /// A value scope with a branch that may name a binding of its own, and an `unsafe` block
    /// with statements, lend every variable they mention (conservative, never permissive). The
    /// fuzzer of PR #133 found `for` iterables and arguments of view-returning calls that went
    /// through `arg_root` alone, so a value scope there lent nothing (ADR-0007 principle 2).
    fn view_roots<'e>(&self, e: &'e Expr) -> Vec<&'e str> {
        let mut out = Vec::new();
        self.view_roots_into(e, &mut out);
        out.sort();
        out.dedup();
        out
    }

    fn view_roots_into<'e>(&self, e: &'e Expr, out: &mut Vec<&'e str>) {
        let mentioned = |out: &mut Vec<&'e str>| {
            let mut ms = Vec::new();
            self.mentioned(e, &mut ms);
            out.extend(ms.into_iter().map(|(n, _)| n));
        };
        match &e.kind {
            ExprKind::Var(n) => out.push(n),
            ExprKind::Index(b, _)
            | ExprKind::Range(b, ..)
            | ExprKind::Inout(b)
            | ExprKind::Field(b, _)
            | ExprKind::Deref(b)
            | ExprKind::MutBorrow(b)
            | ExprKind::Try(b) => self.view_roots_into(b, out),
            ExprKind::Method(r, m, _)
                if matches!(
                    m.as_str(),
                    "as_slice" | "as_mut_slice" | "as_str" | "as_bytes" | "to_bytes" | "get"
                ) =>
            {
                self.view_roots_into(r, out)
            }
            ExprKind::Call(f, args) => {
                if let Some(a) = self
                    .sigs
                    .get(f)
                    .filter(|s| s.ret_ref.is_some() || s.ret_holds)
                    .and_then(|s| s.params.iter().position(|p| p.by_ref))
                    .and_then(|k| args.get(k))
                {
                    self.view_roots_into(a, out);
                }
            }
            ExprKind::UnsafeBlock(st, x) => {
                if !st.is_empty() {
                    mentioned(out);
                }
                self.view_roots_into(x, out);
            }
            ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..) => {
                let mut vs = Vec::new();
                branch_bindings(e, &Bound::default(), &mut vs);
                for (v, bound) in vs {
                    let mut rs = Vec::new();
                    self.view_roots_into(v, &mut rs);
                    if self.lends_own(v, &bound, &rs) {
                        mentioned(out);
                    }
                    out.extend(rs);
                }
            }
            _ => {}
        }
    }

    /// Whether the value `v` of a value-scope branch may lend from a binding of its own branch
    /// (`bound`), so that the branch is not understood exactly. Only a binding the value
    /// mentions counts (`{ let n = w.len(); a.as_slice() }` lends `a` alone), and a pattern
    /// binding the value only uses outside the place it views (a scalar range bound, `&a[0..k]`)
    /// does not lend; a `let` binding the value mentions always counts (review of #139,
    /// ADR-0007 principle 3).
    fn lends_own(&self, v: &Expr, bound: &Bound, roots: &[&str]) -> bool {
        // Every name the value mentions, scalars included (an own binding may shadow an outer
        // scalar of the same name).
        let mut own: Vec<String> = Vec::new();
        let st = [Stmt::Expr(v.clone())];
        each_expr(&st, &mut |x| {
            if let ExprKind::Var(n) = &x.kind
                && bound.lets.iter().chain(&bound.pats).any(|b| b == n)
            {
                own.push(n.clone());
            }
        });
        if own.is_empty() {
            return false;
        }
        let only_pats = own.iter().all(|n| !bound.lets.iter().any(|b| b == n));
        !(only_pats && !roots.is_empty() && !roots.iter().any(|r| own.iter().any(|n| n == r)))
    }

    /// The variables a place, view or reference expression may reach into: like `arg_root`,
    /// and through a call returning a reference or a view (`sels(G.as_slice())`,
    /// `pass(S.as_str())`), into every reference or view argument of that call, recursively.
    fn loan_roots<'e>(&self, e: &'e Expr, out: &mut Vec<&'e str>) {
        match &e.kind {
            ExprKind::Var(n) => out.push(n),
            ExprKind::Index(b, _)
            | ExprKind::Range(b, ..)
            | ExprKind::Inout(b)
            | ExprKind::Field(b, _)
            | ExprKind::Deref(b)
            | ExprKind::MutBorrow(b)
            | ExprKind::Try(b) => self.loan_roots(b, out),
            ExprKind::Method(r, m, _)
                if matches!(
                    m.as_str(),
                    "as_slice" | "as_mut_slice" | "as_str" | "as_bytes" | "to_bytes" | "get"
                ) =>
            {
                self.loan_roots(r, out)
            }
            ExprKind::UnsafeBlock(st, x) if st.is_empty() => self.loan_roots(x, out),
            // RFC-0012 4.3: a joined view or reference reaches into whatever any branch does.
            // A branch whose value may lend from a binding of its own reaches into anything
            // the value scope mentions (as in `view_roots`).
            ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..) => {
                let mut vs = Vec::new();
                branch_bindings(e, &Bound::default(), &mut vs);
                for (v, bound) in vs {
                    let mut rs = Vec::new();
                    self.loan_roots(v, &mut rs);
                    if self.lends_own(v, &bound, &rs) {
                        let mut ms = Vec::new();
                        self.mentioned(e, &mut ms);
                        out.extend(ms.into_iter().map(|(n, _)| n));
                    }
                    out.extend(rs);
                }
            }
            ExprKind::Call(f, args) => {
                let Some(sig) = self.sigs.get(f) else { return };
                if sig.ret_ref.is_some() || sig.ret_view || sig.ret_holds {
                    for (a, p) in args.iter().zip(&sig.params) {
                        if p.by_ref || matches!(p.pty, PTy::Slice(..)) {
                            self.loan_roots(a, out);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// `place = value` copies a shared view the caller provided (a view field of a parameter
    /// that no binding shadows) into a holder this frame owns (a local or by-value holder, not
    /// reached through a reference): what the view borrows outlives this frame, so it outlives
    /// the holder. A `&mut` view would be copied into a second `&mut` alias, so it is not.
    fn view_of_caller(&self, place: &Expr, value: &Expr, t: &Ty) -> bool {
        fn root(e: &Expr) -> Option<(&str, bool)> {
            match &e.kind {
                ExprKind::Var(n) => Some((n, false)),
                ExprKind::Field(b, _) => root(b),
                ExprKind::Deref(b) => root(b).map(|(n, _)| (n, true)),
                _ => None,
            }
        }
        let shared = view_field(t).is_some_and(|(m, ..)| !m);
        let Some((v, _)) = root(value).filter(|_| matches!(value.kind, ExprKind::Field(..))) else {
            return false;
        };
        let Some((p, deref)) = root(place) else {
            return false;
        };
        let owned = !deref
            && !self.ref_params.contains(p)
            && !self.params.get(p).copied().unwrap_or(false)
            && matches!(self.lookup(p), Some(Binding::Res { owner: Some(_), .. }));
        shared && owned && self.params.contains_key(v)
    }

    /// `n` names a mutable, non-atomic `global var` here (no local of that name).
    fn mut_global(&self, n: &str) -> bool {
        self.lookup(n).is_none() && self.globals.get(n).is_some_and(|g| g.mutable && !g.atomic)
    }

    /// A call of `f` may run foreign code (B3): a user `extern fn` other than the runtime's own
    /// imports, or a function that may call one.
    fn foreign_reaching(&self, f: &str) -> bool {
        self.touches.foreign.contains(f)
            || self
                .sigs
                .get(f)
                .is_some_and(|s| s.ext && !runtime_import(f, s))
    }

    /// What a call of `f` may do to the `global var` `g` (see `global_touches`): 0 nothing,
    /// 1 read it, 2 change it.
    fn call_touches(&self, f: &str, g: &str) -> u8 {
        if is_builtin_call(f) {
            return 0;
        }
        let ext = self.sigs.get(f).is_some_and(|s| s.ext);
        // B3: foreign code reached during the call may re-enter the program through an
        // enterable root, which may then name or change `g` (RFC-0012 §4.7.3).
        let foreign = self.foreign_level(f, g);
        if ext {
            return foreign;
        }
        let has = |m: &HashMap<String, HashSet<String>>| {
            m.get(f).is_none_or(|t| t.contains(g) || t.contains("*"))
        };
        let own = if has(&self.touches.writes) {
            2
        } else {
            u8::from(has(&self.touches.reads))
        };
        own.max(foreign)
    }

    /// Dropping a value of type `t` may run a destructor that changes the `global var` `g`:
    /// `t` holds (anywhere inside it) a resource whose `#[drop(f)]` changes `g`, itself, through
    /// what it calls (a body not known here may change anything) or, under rule B, through
    /// foreign code it reaches re-entering the program (`call_touches`).
    fn drop_of_touches(&self, t: &Ty, g: &str) -> bool {
        self.drop_of_level(t, g) == 2
    }

    /// What dropping a value of type `t` may do to the `global var` `g` through the
    /// destructors it may run (0 nothing, 1 read it, 2 change it; see `drop_of_touches`).
    fn drop_of_level(&self, t: &Ty, g: &str) -> u8 {
        let d = format!("{t:?}");
        self.touches
            .dtors
            .iter()
            .filter(|(ty, _)| d.contains(&format!("\"{ty}\"")))
            .map(|(_, f)| self.call_touches(f, g))
            .max()
            .unwrap_or(0)
    }

    /// A drop in this function may run a destructor that changes the `global var` `g` (by
    /// name, or through foreign code re-entering the program: `drop_level`).
    fn drops_touch(&self, g: &str) -> bool {
        self.drop_level(g) == 2
    }

    /// Runs a conflict check `bad` for the `global var` `g` under rule B (RFC-0012 §4.7.3) and
    /// names the rule that it breaks: `global_borrow_call` when a call (or destructor) may name
    /// `g` itself, `foreign_call_under_global_borrow` when only foreign code re-entering the
    /// program through an export could. When the check passes, but would fail if an entry the
    /// compiler cannot see re-entered during a foreign-reaching call, those calls (`calls`:
    /// the code they sit in) are guarded (the precise entry guard).
    fn rule_b(
        &mut self,
        g: &str,
        bad: impl Fn(&Self) -> bool,
        calls: &[Stmt],
    ) -> Option<&'static str> {
        self.rule_b_as(g, bad, calls, "global_borrow_call")
    }

    /// `rule_b` for a check whose own breach has its own rule name (`own`): the scope-end drop
    /// rules (`for_body_drop`, `view_holder_drop`) give `own` when a destructor changes `g` by
    /// name, and `foreign_call_under_global_borrow` when only foreign code it reaches could.
    fn rule_b_as(
        &mut self,
        g: &str,
        bad: impl Fn(&Self) -> bool,
        calls: &[Stmt],
        own_rule: &'static str,
    ) -> Option<&'static str> {
        self.chk_mode.set(ChkMode::Normal);
        if bad(self) {
            self.chk_mode.set(ChkMode::Plain);
            let own = bad(self);
            self.chk_mode.set(ChkMode::Normal);
            return Some(if own {
                own_rule
            } else {
                "foreign_call_under_global_borrow"
            });
        }
        self.chk_mode.set(ChkMode::Unseen);
        let unseen = bad(self);
        self.chk_mode.set(ChkMode::Normal);
        if unseen {
            // Every line of the code the borrow spans: a foreign-reaching call, a destructor
            // run at a scope end or a collection method that drops elements may sit on any of
            // them. The IR pass `guard_calls` brackets the foreign-reaching calls among them.
            let mut lines = Vec::new();
            stmt_lines(calls, &mut lines);
            // The drops at the end of a nested block carry no line (0): guard those too when a
            // destructor this function may run reaches foreign code (conservative). A view
            // holder (and what is bound after it) lives to its scope's end, which may be the
            // function body's, whose drops carry the declaration line.
            if !self.drop_foreign.is_empty() {
                lines.push(0);
                if own_rule == "view_holder_drop" {
                    lines.push(self.end_line);
                }
            }
            self.guard_lines.extend(lines);
            self.guarded.insert(g.to_string());
        }
        None
    }

    /// What a drop in this function may do to the `global var` `g` through the destructors it
    /// may run (0 nothing, 1 read, 2 change): what they change by name, and, when a destructor
    /// may reach foreign code, what foreign code re-entering the program may do (B3, as for a
    /// call: `call_touches`).
    fn drop_level(&self, g: &str) -> u8 {
        if self.drop_writes.contains(g) || self.drop_writes.contains("*") {
            return 2;
        }
        if self.drop_foreign.is_empty() {
            return 0;
        }
        self.drop_foreign
            .iter()
            .map(|d| self.foreign_level(d, g))
            .max()
            .unwrap_or(0)
    }

    /// What foreign code reached by a call of `f` may do to `g` on re-entry (0 when the call
    /// reaches no foreign code), under the current `ChkMode`.
    fn foreign_level(&self, f: &str, g: &str) -> u8 {
        match self.chk_mode.get() {
            ChkMode::Plain => 0,
            _ if !self.foreign_reaching(f) => 0,
            ChkMode::Unseen => 2,
            ChkMode::Normal => {
                let e = |t: &HashSet<String>| t.contains(g) || t.contains("*");
                if e(&self.touches.entered_writes) {
                    2
                } else {
                    u8::from(e(&self.touches.entered_reads))
                }
            }
        }
    }

    /// Whether `n` holds a resource (bound already, or found by `check_borrows`).
    fn is_res_name(&self, n: &str) -> bool {
        self.borrow_res.contains(n)
            || matches!(self.lookup(n), Some(Binding::Res { ty, .. }) if !is_copy(&ty))
    }

    /// Like `acc_expr` for an expression in a place that moves a bare resource name or a bare
    /// `&mut` reference name. Moving a `&mut` loan (into a holder, another binding, a branch
    /// value, ...) is a unique access to what it borrows, like Rust's E0505: a loan derived
    /// from it (`let b = &a[0..2];`) may not be live across the move, or the new owner and `b`
    /// would alias with one of them writable.
    fn acc_moved(&self, e: &Expr, name: &str) -> u8 {
        match &e.kind {
            ExprKind::Var(n)
                if n == name
                    && (self.is_res_name(n)
                        || (self.mut_ref_name(n) && !self.no_ref_moves.get())) =>
            {
                2
            }
            _ => self.acc_expr(e, name),
        }
    }

    /// `n` is a reference name (a `let`-bound reference or a reference parameter) whose loan is
    /// `&mut`.
    fn mut_ref_name(&self, n: &str) -> bool {
        self.ref_roots.contains_key(n) && self.ref_mut.get(n).copied().unwrap_or(false)
    }

    fn acc_expr(&self, e: &Expr, name: &str) -> u8 {
        // Code run from here may change a `global var` without naming it: a call whose callee
        // (or a destructor it runs) names it, a collection method that drops elements (or gives
        // back a value then dropped) whose destructor names it, another task at an `await`.
        let runs = match &e.kind {
            ExprKind::Call(f, _) => self.call_touches(f, name),
            ExprKind::Await(_) => 2,
            ExprKind::Method(_, m, _) if colls::MUTATING.contains(&m.as_str()) => {
                self.drop_level(name)
            }
            _ => 0,
        };
        if runs == 2 && self.mut_global(name) {
            return 2;
        }
        // An `if`/`match`/block value (and `unsafe { … }` with statements) is a scope: at its end
        // (and at the end of each branch or arm) it drops what it owns, its bindings and the
        // resources its arms consume, and a destructor may change a global. The rule `acc_stmt`
        // applies to the statement forms (RFC-0012 4.3; review of #105).
        let scope = match &e.kind {
            ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..) => true,
            ExprKind::UnsafeBlock(st, _) => !st.is_empty(),
            _ => false,
        };
        let dl = if scope && self.mut_global(name) {
            self.drop_level(name)
        } else {
            0
        };
        if dl == 2 {
            return 2;
        }
        let runs = if self.mut_global(name) {
            runs.max(dl)
        } else {
            0
        };
        runs.max(self.acc_expr_parts(e, name))
    }

    /// `acc_expr` by the form of `e` and its parts.
    fn acc_expr_parts(&self, e: &Expr, name: &str) -> u8 {
        let sub = |x: &Expr| self.acc_expr(x, name);
        let all = |xs: &[Expr]| xs.iter().map(|x| self.acc_expr(x, name)).max().unwrap_or(0);
        match &e.kind {
            ExprKind::Var(n) => u8::from(n == name),
            ExprKind::Int(..)
            | ExprKind::Float(..)
            | ExprKind::Bool(_)
            | ExprKind::Unit
            | ExprKind::Bytes(_)
            | ExprKind::Str(_) => 0,
            ExprKind::Span(a, b) => sub(a).max(sub(b)),
            ExprKind::MutBorrow(x) => {
                if self.arg_root(x) == Some(name) {
                    2
                } else {
                    sub(x)
                }
            }
            ExprKind::Call(f, args) if f == BUILTIN_FNS[0] => {
                if args.iter().any(|a| self.arg_root(a) == Some(name)) {
                    2
                } else {
                    all(args)
                }
            }
            ExprKind::Call(f, args) => {
                let mut a = all(args);
                if let Some(sig) = self.sigs.get(f) {
                    for (arg, p) in args.iter().zip(&sig.params) {
                        if self.arg_root(arg) == Some(name) && p.mode != Mode::Let {
                            a = 2;
                        }
                    }
                }
                a
            }
            ExprKind::Inout(x)
            | ExprKind::Deref(x)
            | ExprKind::Not(x)
            | ExprKind::Neg(x)
            | ExprKind::Cast(x, _) => sub(x),
            ExprKind::Field(x, _)
            | ExprKind::ArrayRepeat(x, _)
            | ExprKind::ArrayRepeatN(x, _)
            | ExprKind::ConstText(_, x) => sub(x),
            // Elements are moved in (RFC-0012 4.2).
            ExprKind::ArrayList(xs) => xs
                .iter()
                .map(|x| self.acc_moved(x, name))
                .max()
                .unwrap_or(0),
            ExprKind::Bin(_, a, b) | ExprKind::Index(a, b) => sub(a).max(sub(b)),
            ExprKind::Range(a, b, c) => sub(a).max(sub(b)).max(sub(c)),
            // RFC-0007 rule A: a method that changes a collection writes it.
            ExprKind::Method(r, m, args)
                if colls::MUTATING.contains(&m.as_str()) && self.arg_root(r) == Some(name) =>
            {
                2
            }
            ExprKind::Method(r, _, args) => sub(r).max(all(args)),
            ExprKind::Static(_, _, args) => all(args),
            ExprKind::StructLit(_, fs) => fs
                .iter()
                .map(|(_, x)| self.acc_moved(x, name))
                .max()
                .unwrap_or(0),
            ExprKind::Variant(_, _, xs) => xs
                .iter()
                .map(|x| self.acc_moved(x, name))
                .max()
                .unwrap_or(0),
            ExprKind::Try(x) => self.acc_moved(x, name),
            ExprKind::UnsafeBlock(stmts, x) => stmts
                .iter()
                .map(|s| self.acc_stmt(s, name))
                .max()
                .unwrap_or(0)
                .max(sub(x)),
            ExprKind::Await(x) => u8::from(name == AWAIT).max(sub(x)),
            // A branch value is moved out of its branch (RFC-0012 4.3).
            ExprKind::Block(stmts, tail) => stmts
                .iter()
                .map(|s| self.acc_stmt(s, name))
                .max()
                .unwrap_or(0)
                .max(tail.as_ref().map_or(0, |t| self.acc_moved(t, name))),
            ExprKind::If(c, t, els) => sub(c)
                .max(self.acc_moved(t, name))
                .max(els.as_ref().map_or(0, |x| self.acc_moved(x, name))),
            ExprKind::Match(x, arms) => arms
                .iter()
                .map(|(_, b)| self.acc_moved(b, name))
                .fold(self.acc_moved(x, name), u8::max),
            ExprKind::Return(v) => v.as_ref().map_or(0, |v| self.acc_moved(v, name)),
            ExprKind::Break(_) | ExprKind::Continue(_) => 0,
        }
    }

    /// `r`, as statement `i` of the block `stmts` sees it, is a view of a text literal: bound in
    /// this block by an earlier `let` to a literal or to a view of one, or bound before the block
    /// to a view whose lowered pointer is the address of a literal. Anything else (a call result,
    /// a parameter, a local's bytes) is not, whatever it may hold.
    fn literal_view(&self, stmts: &[Stmt], i: usize, r: &str) -> bool {
        let earlier = (0..i).rev().find_map(|j| match &stmts[j] {
            Stmt::Let { name, init, .. } if name == r => Some((j, init)),
            _ => None,
        });
        if let Some((j, init)) = earlier {
            return match &init.kind {
                ExprKind::Str(_) | ExprKind::ConstText(..) => true,
                ExprKind::Var(n) => self.literal_view(stmts, j, n),
                ExprKind::Inout(_) | ExprKind::UnsafeBlock(..) => self
                    .arg_root(init)
                    .is_some_and(|b| self.literal_view(stmts, j, b)),
                ExprKind::Method(_, m, _) if matches!(m.as_str(), "as_bytes" | "get") => self
                    .arg_root(init)
                    .is_some_and(|b| self.literal_view(stmts, j, b)),
                _ => false,
            };
        }
        match self.lookup(r) {
            Some(Binding::Slice(p, ..)) => self.literal_value(&p),
            // A const array is static read-only data, like a literal (RFC-0012 4.1).
            None => is_const_table(r),
            _ => false,
        }
    }

    /// The lowered value `v` is the address of a text literal or derived from one (see
    /// `literal_addr`).
    fn literal_value(&self, v: &str) -> bool {
        literal_addr(v, &|v: &str| {
            self.blocks
                .iter()
                .flat_map(|b| &b.insts)
                .chain(&self.insts)
                .find(|i| i.dest.as_deref() == Some(v))
                .map(|i| &i.op)
        })
    }

    /// The variable an argument reaches into; for a call returning a reference, what that
    /// reference borrows from (its reference argument).
    fn arg_root<'e>(&self, e: &'e Expr) -> Option<&'e str> {
        match &e.kind {
            ExprKind::Var(n) => Some(n),
            ExprKind::Index(b, _)
            | ExprKind::Range(b, ..)
            | ExprKind::Inout(b)
            | ExprKind::Field(b, _)
            | ExprKind::Deref(b)
            | ExprKind::MutBorrow(b) => self.arg_root(b),
            ExprKind::Method(r, m, _)
                if matches!(m.as_str(), "as_slice" | "as_mut_slice" | "as_str") =>
            {
                self.arg_root(r)
            }
            ExprKind::Call(f, args) => {
                let sig = self
                    .sigs
                    .get(f)
                    .filter(|s| s.ret_ref.is_some() || s.ret_holds)?;
                let k = sig.params.iter().position(|p| p.by_ref)?;
                self.arg_root(args.get(k)?)
            }
            ExprKind::Method(b, m, _) if matches!(m.as_str(), "as_bytes" | "to_bytes" | "get") => {
                self.arg_root(b)
            }
            ExprKind::UnsafeBlock(st, x) if st.is_empty() => self.arg_root(x),
            ExprKind::Try(x) => self.arg_root(x),
            _ => None,
        }
    }

    /// Check how one call argument is passed and return the expression for the value or place.
    fn call_arg<'e>(&self, a: &'e Expr, ps: &PSig) -> R<&'e Expr> {
        let inout = ps.mode == Mode::Inout;
        match self.cand {
            Candidate::B | Candidate::C => match (&a.kind, inout) {
                (ExprKind::MutBorrow(_), _) => Err(err(
                    a.line,
                    "candidate B has no `&mut`; pass `&x` to an `inout` parameter",
                )),
                (ExprKind::Inout(x), true) => Ok(x),
                (ExprKind::Inout(_), false) => Err(err(
                    a.line,
                    "`&` marks an `inout` argument, but this parameter is not `inout`",
                )),
                (_, true) => Err(err(a.line, "an `inout` argument must be written `&place`")),
                _ => Ok(a),
            },
            Candidate::A => match (&a.kind, ps.by_ref, inout) {
                (ExprKind::MutBorrow(x), true, _) => Ok(x),
                (ExprKind::Inout(x), true, false) => Ok(x),
                (ExprKind::Inout(_), true, true) => {
                    Err(err(a.line, "this parameter is `&mut`; pass `&mut x`"))
                }
                (ExprKind::Var(n), true, _) if self.ref_params.contains(n) => Ok(a),
                // A text literal, `s.as_bytes()` or `c.to_bytes()` is already a shared view (RFC-0006).
                (
                    ExprKind::Str(_)
                    | ExprKind::ConstText(..)
                    | ExprKind::Method(..)
                    | ExprKind::UnsafeBlock(..)
                    | ExprKind::If(..)
                    | ExprKind::Match(..)
                    | ExprKind::Block(..),
                    true,
                    m,
                )
                | (ExprKind::Field(..), true, m @ false)
                    if matches!(ps.pty, PTy::Slice(..)) && self.view_kind(a).is_some() =>
                {
                    if m {
                        return Err(err(
                            a.line,
                            "this parameter is `&mut`, and this view is read-only (text never gives `&mut [u8]`, S7)",
                        ));
                    }
                    Ok(a)
                }
                // A call that returns a view passes it straight on (`&mut` only from a `&mut` view).
                (ExprKind::Call(f, _), true, m)
                    if matches!(ps.pty, PTy::Slice(..))
                        && self
                            .sigs
                            .get(f)
                            .is_some_and(|s| s.ret_view && (s.ret_ref == Some(true) || !m)) =>
                {
                    Ok(a)
                }
                (ExprKind::Method(_, mn, _), true, m)
                    if matches!(ps.pty, PTy::Slice(_, VKind::Elems))
                        && (mn == "as_mut_slice" || (mn == "as_slice" && !m)) =>
                {
                    Ok(a)
                }
                (_, true, m) => Err(err(
                    a.line,
                    format!(
                        "this parameter is a reference; pass `{}x`",
                        if m { "&mut " } else { "&" }
                    ),
                )),
                (ExprKind::Inout(_) | ExprKind::MutBorrow(_), false, _) => {
                    Err(err(a.line, "this parameter takes a value, not a reference"))
                }
                _ => Ok(a),
            },
        }
    }

    /// A by-reference argument that is neither a place nor a value `&` can borrow a temporary
    /// of: say what the expression is, and how to bind it (RFC-0012 4.5).
    fn not_borrowable(&self, e: &Expr, line: usize) -> Diag {
        let src = super::temps::describe(e);
        let what = match &e.kind {
            ExprKind::Call(..) | ExprKind::Method(..) | ExprKind::Static(..) => "a call",
            ExprKind::Index(..) => "an element",
            ExprKind::Field(..) => "a field of a value",
            ExprKind::Deref(..) => "a dereference",
            ExprKind::UnsafeBlock(..) => "an `unsafe` block",
            _ => "an expression",
        };
        let ty = match self.chk_ty(e) {
            Some(t) if holds_ref(&t) => {
                format!(" that gives `{}`, which holds a view", ty_name(&t))
            }
            Some(t) => format!(" that gives `{}`", ty_name(&t)),
            None => String::new(),
        };
        let fix = if matches!(e.kind, ExprKind::Index(..) | ExprKind::Deref(..)) {
            String::new()
        } else {
            format!("; or bind it first: `let v = {src};`, then pass `&v`")
        };
        err(
            line,
            format!(
                "`{src}` is {what}{ty}: pass a resource by its name or field{fix} (RFC-0012 4.5)"
            ),
        )
    }

    /// Address of a place (`name` bound to a slot, or `a[i]`): pointer, type, assignable.
    fn place(&mut self, e: &Expr) -> R<(String, Ty, bool)> {
        let line = e.line;
        match &e.kind {
            ExprKind::Var(n) => match self.lookup(n) {
                Some(Binding::Slot(s, t, m)) => {
                    self.in_storage = false;
                    Ok((s, t, m))
                }
                Some(Binding::Res {
                    slot,
                    ty,
                    mutable,
                    owner,
                }) => {
                    self.live(n, &owner, line)?;
                    self.in_storage = false;
                    Ok((slot, ty, mutable))
                }
                None if self.globals.get(n).is_some_and(|g| !g.atomic) => {
                    let g = &self.globals[n];
                    let (ty, m) = (g.ty.clone(), g.mutable);
                    // Whether another context shares it is decided on the whole program (rule S,
                    // RFC-0012 §4.7.3): `check` requires `critical` or atomics for a global an
                    // interrupt handler shares (E8) and `Atomic<T>` for one the any-thread
                    // context touches. Hidden aliases through calls are rule B (`borrows`).
                    self.in_storage = false;
                    Ok((self.emit(Op::GlobalAddr(format!("@{n}")), line), ty, m))
                }
                _ => Err(err(
                    line,
                    format!("`{n}` is not a place in memory (declare it with `var`)"),
                )),
            },
            ExprKind::Deref(x) => {
                if let Some(n) = self.raw_deref_struct(x) {
                    return self.raw_deref_place(x, &n, line);
                }
                let x = self.deref_target(x, line)?;
                self.place(x)
            }
            ExprKind::Field(base, f) if self.class_type_of(base).is_some() => {
                // Class fields are reached through the object pointer; any share may change them.
                let cname = self.class_type_of(base).unwrap();
                let (bp, _, owned) = self.class_value(base)?;
                if owned {
                    return Err(err(
                        line,
                        "bind the class object with `let` before using its fields",
                    ));
                }
                let info = class(&cname).expect("known class");
                let k = info
                    .fields
                    .iter()
                    .position(|x| x == f)
                    .ok_or_else(|| err(line, format!("`{cname}` has no field `{f}`")))?;
                self.in_storage = false;
                Ok((
                    self.emit(Op::FieldAddr(bp, (k + 1) as u32), line),
                    info.tys[k].clone(),
                    true,
                ))
            }
            ExprKind::Field(base, f) => {
                let copy = std::mem::take(&mut self.c_copy);
                let (bp, bt, m) = self.place(base)?;
                let Ty::Struct(name, fts) = &bt else {
                    return Err(err(line, format!("{bt:?} has no field `{f}`")));
                };
                let info = resource(name).expect("struct types come from resource declarations");
                let k = info
                    .fields
                    .iter()
                    .position(|x| x == f && !x.starts_with('.'))
                    .ok_or_else(|| err(line, format!("`{name}` has no field `{f}`")))?;
                if jni_handle(name) && self.unsafe_depth == 0 {
                    return Err(jni_raw_unsafe(line, name));
                }
                match boundary::c_field(name, k) {
                    Some(boundary::CField::Raw(_)) if self.unsafe_depth == 0 => {
                        return Err(boundary::unsafe_required(
                            line,
                            format!(
                                "`{f}` is a raw-pointer field of the `#[layout(c)]` struct `{name}`: its address is a `u64` read and written only inside `unsafe` (RFC-0011 section 10.7, I3)"
                            ),
                        ));
                    }
                    Some(boundary::CField::OptRef | boundary::CField::OptFn(_)) if !copy => {
                        return Err(boundary::option_borrow(line, f));
                    }
                    _ => {}
                }
                let ft = fts[k].clone();
                Ok((self.emit(Op::FieldAddr(bp, k as u32), line), ft, m))
            }
            ExprKind::Index(base, idx) if self.coll_of_expr(base).is_some() => {
                let c = self.coll_of_expr(base).unwrap();
                // The base's address comes first: the index must not change what it lives in.
                if let Some(r) = self
                    .view_roots(base)
                    .into_iter()
                    .filter(|_| !borrowck::old_checker_off())
                    .find(|r| self.acc_expr(idx, r) > 1)
                {
                    return Err(err(
                        idx.line,
                        format!(
                            "the index changes `{r}`, which it indexes into; bind the index with `let` first"
                        ),
                    ));
                }
                // RFC-0007 section 11: when the base is a plain path (a name, its fields, or a
                // reference), the index runs first and the base's buffer is read after it, so
                // nothing the index does can leave the element address dangling. Otherwise the
                // base already points into collection storage, and the index must be a simple
                // expression that changes nothing.
                let (bp, m, i) = if plain_path(base) {
                    let (i, _) = self.typed(idx, &u32t())?;
                    let (bp, _, m) = self.place(base)?;
                    (bp, m, i)
                } else {
                    let (bp, _, m) = self.place(base)?;
                    let inner = self.in_storage;
                    if inner && !self.pure(idx) {
                        return Err(storage_order(idx.line, "index"));
                    }
                    let i = self.typed(idx, &u32t());
                    self.in_storage = inner;
                    (bp, m, i?.0)
                };
                let inner = self.in_storage;
                let (p, t) = self.coll_index(&bp, &c, &i, line)?;
                self.in_storage = inner || c.heap() || !is_copy(&c.elem);
                Ok((p, t, m))
            }
            ExprKind::Index(base, idx) if self.is_slice(base) => {
                // The view (its pointer and length) is made before the index runs: the index
                // must not change what it views (`v.as_slice()[pushr(&mut v)]`,
                // `{ v.as_slice() }[…]`), or the bounds check would use the old length.
                self.view_first(base, &[idx], "index", "indexes")?;
                let (sp, et, len, m, k) = self.view(base)?;
                if k != VKind::Elems {
                    return Err(err(
                        line,
                        match k {
                            VKind::Str => {
                                "text cannot be indexed: a byte is not a character; use `s.as_bytes()[i]` (RFC-0006)"
                            }
                            _ => "a `&CStr` cannot be indexed; use `c.to_bytes()[i]`",
                        },
                    ));
                }
                let (i, _) = self.typed(idx, &u32t())?;
                if !self.elided(base, idx) {
                    self.emit_void(Op::BoundsCheck(i.clone(), len), line);
                }
                // `view` never gives a view into collection storage that may be freed.
                self.in_storage = false;
                Ok((self.emit(Op::ElemAddr(sp, i), line), et, m))
            }
            ExprKind::Index(base, idx) => {
                let (bp, bt, m) = self.place(base)?;
                let Ty::Array(elem, n) = bt else {
                    return Err(err(line, format!("cannot index {bt:?}")));
                };
                let inner = self.in_storage;
                if inner && !self.pure(idx) {
                    return Err(storage_order(idx.line, "index"));
                }
                let u32t = Ty::Int {
                    signed: false,
                    bits: 32,
                };
                let i = self.typed(idx, &u32t);
                self.in_storage = inner;
                let (i, _) = i?;
                if !self.elided(base, idx) {
                    let len = self.konst(u32t, n as i128, line);
                    self.emit_void(Op::BoundsCheck(i.clone(), len), line);
                }
                Ok((self.emit(Op::ElemAddr(bp, i), line), *elem, m))
            }
            _ => Err(err(line, "expected a place (a name or `a[i]`)")),
        }
    }

    /// `place` for a reference or view that outlives the expression step: never into collection
    /// storage that may be freed, moved or dropped (RFC-0007 section 11, stage 1).
    /// `&x` / `&mut x` where `x` goes through `(*s.f)`: foreign C memory is read by copy only
    /// (ADR-0024 decision 1), even where v0 passes a shared scalar reference by value.
    fn no_raw_borrow(&self, e: &Expr) -> R<()> {
        let mut x: &Expr = match &e.kind {
            ExprKind::Inout(x) | ExprKind::MutBorrow(x) => x,
            _ => return Ok(()),
        };
        loop {
            match &x.kind {
                ExprKind::Deref(b) if self.raw_deref_struct(b).is_some() => {
                    return Err(boundary::raw_borrow(e.line));
                }
                ExprKind::Field(b, _)
                | ExprKind::Index(b, _)
                | ExprKind::Range(b, ..)
                | ExprKind::Deref(b) => x = b,
                _ => return Ok(()),
            }
        }
    }

    fn ref_place(&mut self, e: &Expr) -> R<(String, Ty, bool)> {
        self.in_storage = false;
        self.raw_place = false;
        let r = self.place(e)?;
        if std::mem::take(&mut self.raw_place) {
            return Err(boundary::raw_borrow(e.line));
        }
        if std::mem::take(&mut self.in_storage) {
            return Err(storage_ref(e.line));
        }
        Ok(r)
    }

    /// An expression whose evaluation changes nothing and calls no user code: literals, names,
    /// `&x`, `*x`, fields, element reads, arithmetic, comparisons, casts, `len()`/`capacity()`/
    /// `byte_len()`, struct literals and enum variants of such parts, and the constructors of an
    /// empty collection (`Vec::new()`, `FixedVec::new()`, `Map::new_unseeded()`, …), which write
    /// only the new value (RFC-0007 section 11).
    fn pure(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::StructLit(_, fs) => fs.iter().all(|(_, x)| self.pure(x)),
            ExprKind::Variant(Some(g), f, args) if STD_TYPES.contains(&g.as_str()) => {
                match args.as_slice() {
                    [] => matches!(f.as_str(), "new" | "new_unseeded"),
                    [h] => f == "new_in" && matches!(&h.kind, ExprKind::Var(n) if n == "Heap"),
                    _ => false,
                }
            }
            ExprKind::Variant(_, _, args) => args.iter().all(|x| self.pure(x)),
            ExprKind::ArrayList(xs) => xs.iter().all(|x| self.pure(x)),
            ExprKind::ConstText(_, i) => self.pure(i),
            ExprKind::Int(..)
            | ExprKind::Float(..)
            | ExprKind::Bool(_)
            | ExprKind::Unit
            | ExprKind::Str(_)
            | ExprKind::Var(_) => true,
            // `&k` only reads `k` (a map key argument is copied).
            ExprKind::Not(x)
            | ExprKind::Neg(x)
            | ExprKind::Cast(x, _)
            | ExprKind::Field(x, _)
            | ExprKind::Deref(x)
            | ExprKind::Inout(x) => self.pure(x),
            ExprKind::Bin(_, a, b) | ExprKind::Index(a, b) => self.pure(a) && self.pure(b),
            ExprKind::Method(r, m, a) => {
                a.is_empty()
                    && matches!(m.as_str(), "len" | "capacity" | "byte_len")
                    && self.pure(r)
            }
            _ => false,
        }
    }

    /// `xs[i]` inside `for i in a..xs.len()`, with `i` and `xs` still those bindings (RFC-0009 4.4).
    fn elided(&self, base: &Expr, idx: &Expr) -> bool {
        let (ExprKind::Var(b), ExprKind::Var(i)) = (&base.kind, &idx.kind) else {
            return false;
        };
        let (Some(Binding::Value(iv, _)), Some(key)) = (self.lookup(i), self.len_key(b)) else {
            return false;
        };
        !FORCE_BOUNDS_CHECKS.with(|f| f.get()) && self.elide.contains(&(iv, key))
    }

    /// Identity of a local array or view binding whose length cannot change while it is bound.
    fn len_key(&self, n: &str) -> Option<String> {
        match self.lookup(n)? {
            Binding::Slice(p, ..) | Binding::Slot(p, Ty::Array(..), _) => Some(p),
            _ => None,
        }
    }

    /// `place` for an element read or written at once.
    fn elem_place(&mut self, e: &Expr) -> R<(String, Ty, bool)> {
        self.place(e)
    }

    fn value(&mut self, e: &Expr, want: Option<&Ty>) -> R<(String, Ty)> {
        match self.expr(e, want)? {
            (Some(v), t) => Ok((v, t)),
            (None, _) => Err(err(e.line, "this expression has no value")),
        }
    }

    fn typed(&mut self, e: &Expr, t: &Ty) -> R<(String, Ty)> {
        let (v, got) = self.value(e, Some(t))?;
        if let (Ty::FnPtr(a), Ty::FnPtr(b)) = (&got, t)
            && a != b
        {
            let v = self.coerce_fn(v, a, b, e.line)?;
            return Ok((v, t.clone()));
        }
        if &got != t {
            return Err(err(e.line, format!("expected {t:?}, found {got:?}")));
        }
        Ok((v, got))
    }

    /// Error if the resource bound to `name` has been moved out.
    fn live(&self, name: &str, owner: &Option<String>, line: usize) -> R<()> {
        match owner {
            Some(o) if self.moved.contains(o) => {
                Err(err(line, format!("`{name}` was moved and cannot be used")))
            }
            _ => Ok(()),
        }
    }

    fn push_scope(&mut self) {
        self.scoped_refs.push(Vec::new());
        self.shadowed_refs.push(Vec::new());
        self.scopes.push(HashMap::new());
        self.scope_res.push(Vec::new());
        self.bk_scope_slots.push(Vec::new());
    }

    fn pop_scope(&mut self) {
        for n in self.scoped_refs.pop().unwrap() {
            self.ref_params.remove(&n);
        }
        let restored = self.shadowed_refs.pop().unwrap();
        self.ref_params.extend(restored);
        self.scopes.pop();
        self.scope_res.pop();
        self.bk_scope_slots.pop();
    }

    /// Call the destructor of every live owned resource in scopes `from..`, innermost and latest
    /// first. A must-use value that would be dropped unused is an error instead (RFC-0005 S4).
    fn emit_drops(&mut self, from: usize, line: usize) -> R<()> {
        let pending: Vec<(String, String, String)> = self.scope_res[from..]
            .iter()
            .rev()
            .flat_map(|s| s.iter().rev().cloned())
            .collect();
        for (owner, slot, tyname) in pending {
            if self.moved.contains(&owner) {
                continue;
            }
            if let Some((what, at)) = self.must.get(&owner)
                && !self.used.contains(&owner)
            {
                return Err(unused(*at, what));
            }
            if let Some(cname) = tyname.strip_prefix("class:") {
                let p = self.emit(Op::Load(slot), line);
                self.release(p, cname, line);
            } else if let Some(g) = resource(&tyname).and_then(|i| i.glue) {
                self.emit_void(Op::Call(g, vec![slot]), line);
            }
        }
        self.bk_scope_end(from, line);
        Ok(())
    }

    /// RFC-0012 10.8 (value scopes): a block, `if` branch or `match` arm whose value holds a view
    /// or reference may not drop a resource at its own end. The drop would run after the value is
    /// built, and a destructor that changes a `global var` would leave the view stale (ADR-0007
    /// principle 2). Callers check the value's type (`Sink::holds_ref`). `where_` names the scope ("block", "`match` or `if let` arm"). Statement scopes and
    /// class releases (which run no user code) are not affected; a must-use value dropped
    /// unused is left to `emit_drops`, which reports it.
    fn value_scope_end(&self, from: usize, where_: &str, line: usize) -> R<()> {
        if let Some((owner, _)) = self.scope_drops(from).next() {
            let name = &self.owner_names[owner];
            if super::temps::is_temp(name) {
                let src = super::temps::source_of(name).unwrap_or_default();
                return Err(err(
                    line,
                    format!(
                        "the temporary `{src}` is a resource dropped at the end of its statement, after the statement's value is built, and that value holds a view or reference: its destructor could change what the value views (RFC-0012 4.5). Fix: bind it with `let` before the statement: `let t = {src};`, then borrow `t`"
                    ),
                )
                .with("rule", "value_scope_drop"));
            }
            let (what, fix) = if name == "_" && where_ == "block" {
                (
                    "the value bound by `let _ =`".to_string(),
                    "call its destructor before the block's value, or bind it outside the block"
                        .to_string(),
                )
            } else if name == "_" {
                (
                    "the value matched by `_`".to_string(),
                    "bind the scrutinee with `let` before the `match` and match on a reference to it, or bind it by name and move it out in the arm".to_string(),
                )
            } else if where_ == "block" {
                (
                    format!("`{name}`"),
                    format!(
                        "bind `{name}` outside the block, or move it out before the block's value"
                    ),
                )
            } else {
                (
                    format!("`{name}`"),
                    format!(
                        "bind the scrutinee with `let` before the `match` and match on a reference to it, or move `{name}` out in the arm before its value"
                    ),
                )
            };
            return Err(err(
                line,
                format!(
                    "{what} is a resource dropped at the end of this {where_}, whose value holds a view or reference: its destructor would run after the value is built and could change what the value views. Fix: {fix}"
                ),
            )
            .with("rule", "value_scope_drop"));
        }
        Ok(())
    }

    /// The resources the scopes `from..` still own, as (owner id, type name): what their end
    /// drops by running user code (a destructor). Moved values, plain data and class releases
    /// (which run no user code) are left out, and so is a must-use value dropped unused, which
    /// `emit_drops` reports. Shared by the scope-end rules of RFC-0012 10.8: `value_scope_drop`
    /// (a value scope's end) and `for_body_drop` (a `for` body's end, each iteration).
    fn scope_drops(&self, from: usize) -> impl Iterator<Item = (&String, &String)> {
        self.scope_res[from..]
            .iter()
            .flatten()
            .filter(|(owner, _, tyname)| {
                !(self.moved.contains(owner)
                    || tyname.starts_with("class:")
                    // A value whose drop runs nothing (plain data) cannot change what a view sees.
                    || resource(tyname).and_then(|i| i.glue).is_none()
                    || (self.must.contains_key(owner) && !self.used.contains(owner)))
            })
            .map(|(owner, _, tyname)| (owner, tyname))
    }

    /// Dropping a value of the resource type `tyname` may change the `global var` `g`: its
    /// destructor changes it, by name or, when it may reach foreign code, through an enterable
    /// root that foreign code may re-enter (rule B, RFC-0012 §4.7.3 B3: every export and
    /// `export_addr` target; in a C library the host callbacks of RFC-0014 §4 item 3), as
    /// `call_touches` counts it under the current `ChkMode`. A type whose drop glue runs more
    /// than one destructor (resource fields, an enum payload) counts every destructor this
    /// function may run (`drops_touch`). Callers run it through `rule_b_as`, which names the
    /// breach and places the entry guard.
    fn drop_changes(&self, tyname: &str, g: &str) -> bool {
        let Some(i) = resource(tyname) else {
            return false;
        };
        let Some(glue) = &i.glue else {
            return false;
        };
        match &i.drop {
            Some(d) if *glue == format!("@{d}") => self.call_touches(d, g) == 2,
            _ => self.drops_touch(g),
        }
    }

    /// Owner ids of resources declared in the scopes that are open right now.
    fn open_owners(&self) -> std::collections::HashSet<String> {
        self.scope_res
            .iter()
            .flatten()
            .map(|(o, ..)| o.clone())
            .collect()
    }

    fn own(&mut self, name: &str, slot: &str, ty: &Ty, mutable: bool) -> Binding {
        let owner = self.fresh("res");
        let Ty::Struct(tyname, _) = ty else {
            unreachable!()
        };
        self.scope_res
            .last_mut()
            .unwrap()
            .push((owner.clone(), slot.to_string(), tyname.clone()));
        self.owner_names.insert(owner.clone(), name.to_string());
        // A copyable struct passed by value may be the caller's own slot (§5.4, B F11): only
        // a moved resource is the callee's to end.
        if slot.starts_with("%arg.") && !is_copy(ty) {
            self.bk_owned_args.insert(slot.to_string());
        }
        self.bk_bound(slot, name);
        Binding::Res {
            slot: slot.to_string(),
            ty: ty.clone(),
            mutable,
            owner: Some(owner),
        }
    }

    /// `match` (and `if let`), RFC-0004. By value (`match x`, `match f()`), a non-copyable
    /// scrutinee is consumed and its payloads move into the arm's bindings. By reference
    /// (`match &x`, `match &mut x`, or a reference name) the bindings borrow the payloads.
    ///
    /// Arms are statements (`Body::Stmts`, the statement form) or values that go to `sink`
    /// (the expression form, RFC-0012 4.3). Every arm that finishes jumps to `end`.
    fn lower_match(
        &mut self,
        scrut: &Expr,
        arms: &[(&Pat, Body)],
        line: usize,
        mut sink: Option<&mut Sink>,
        end: &str,
    ) -> R<()> {
        if self.cand != Candidate::A {
            return Err(err(
                line,
                "`match` and `if let` are candidate A only in v0 (RFC-0004)",
            ));
        }
        let res = |b: Option<Binding>| match b {
            Some(Binding::Res {
                slot,
                ty,
                mutable,
                owner,
            }) => Some((slot, ty, mutable, owner)),
            _ => None,
        };
        // (scrutinee pointer, type, reference mode, the `&…` that reference bindings stand for)
        let (sp, ty, by_ref, borrow) = match &scrut.kind {
            ExprKind::Inout(x) | ExprKind::MutBorrow(x) => {
                let m = matches!(scrut.kind, ExprKind::MutBorrow(_));
                let (p, t, pm) = self.ref_place(x)?;
                if m && !pm {
                    return Err(err(
                        line,
                        "cannot borrow this mutably; it is not declared with `var` (or `&mut`)",
                    ));
                }
                // RFC-0013 §4.3: `match &x` / `if let … = &mut x` borrow `x` for the match.
                let mk = if m {
                    borrowck::Marker::Unique
                } else {
                    borrowck::Marker::Shared
                };
                let p = self.bk_borrow(mk, p, borrowck::Role::Temporary, scrut);
                (p, t, Some(m), Some(scrut.clone()))
            }
            ExprKind::Var(n) if self.ref_params.contains(n) && res(self.lookup(n)).is_some() => {
                let (slot, ty, m, _) = res(self.lookup(n)).unwrap();
                let b = Box::new(scrut.clone());
                let kind = if m {
                    ExprKind::MutBorrow(b)
                } else {
                    ExprKind::Inout(b)
                };
                (
                    slot,
                    ty,
                    Some(m),
                    Some(Expr {
                        kind,
                        line,
                        text: Default::default(),
                    }),
                )
            }
            ExprKind::Var(n) if res(self.lookup(n)).is_some() => {
                let (slot, ty, _, owner) = res(self.lookup(n)).unwrap();
                self.live(n, &owner, line)?;
                if !is_copy(&ty) {
                    let Some(o) = owner else {
                        return Err(err(
                            line,
                            format!(
                                "cannot move `{n}`: it is lent to this function; match on `&{n}`"
                            ),
                        ));
                    };
                    self.moved.insert(o);
                    self.bk_move(&slot, borrowck::Role::MoveValue, n.clone(), line);
                }
                (slot, ty, None, None)
            }
            ExprKind::Field(..) | ExprKind::Deref(..) | ExprKind::Index(..) => {
                let (p, t, _) = self.place(scrut)?;
                let stored = std::mem::take(&mut self.in_storage);
                if !is_copy(&t) {
                    return Err(err(line, move_out_of_place(scrut, &t, stored)));
                }
                // Plain data in an element (or anywhere in collection storage) is matched on a
                // copy: the arms may change the collection, and nothing may point into it
                // (RFC-0007 section 11).
                if stored || matches!(scrut.kind, ExprKind::Index(..)) {
                    let tmp = self.slot(t.clone(), line);
                    if crate::interp::slots(&t) > 0 {
                        let c = self.konst(u32t(), crate::interp::slots(&t) as i128, line);
                        self.emit_void(Op::CopyBytes(tmp.clone(), p, c), line);
                    }
                    (tmp, t, None, None)
                } else {
                    (p, t, None, None)
                }
            }
            ExprKind::Method(r, m, _) if matches!(self.method_ty(r, m), Some(Ty::Struct(..))) => {
                let t = self.method_ty(r, m).unwrap();
                let tmp = self.slot(t.clone(), line);
                self.move_into(&tmp, scrut, &t)?;
                (tmp, t, None, None)
            }
            ExprKind::Call(f, _)
                if self
                    .sigs
                    .get(f)
                    .is_some_and(|s| matches!(s.ret, Ty::Struct(..))) =>
            {
                let t = self.sigs[f].ret.clone();
                let tmp = self.slot(t.clone(), line);
                self.move_into(&tmp, scrut, &t)?;
                (tmp, t, None, None)
            }
            ExprKind::Method(..) if self.holder_ty(scrut).is_some() => {
                let t = self.holder_ty(scrut).unwrap();
                let tmp = self.slot(t.clone(), line);
                self.move_into(&tmp, scrut, &t)?;
                (tmp, t, None, None)
            }
            _ => {
                return Err(err(
                    line,
                    "`match` takes an enum: a name, a field, an element `v[i]`, `&x`, `&mut x` or a call",
                ));
            }
        };
        if variants_of(&ty).is_none() {
            return Err(err(
                line,
                format!("`match` needs an enum value, found {}", ty_name(&ty)),
            ));
        }
        for (k, (p, _)) in arms.iter().enumerate() {
            self.check_pat(p, &ty, line, true)?;
            let mut names = Vec::new();
            pat_names(p, &mut names);
            names.sort();
            if let Some(w) = names.windows(2).find(|w| w[0] == w[1]) {
                return Err(err(
                    line,
                    format!("`{}` is bound twice in one pattern", w[0]),
                ));
            }
            let earlier = arms[..k].iter().map(|(q, _)| vec![*q]).collect();
            if !useful(earlier, vec![*p], std::slice::from_ref(&ty)) {
                return Err(err(
                    line,
                    format!(
                        "arm {} of this `match` is unreachable: the arms before it already match everything it matches",
                        k + 1
                    ),
                ));
            }
        }
        let rows = arms.iter().map(|(p, _)| vec![*p]).collect();
        if let Some(w) = missing(rows, std::slice::from_ref(&ty)) {
            return Err(err(
                line,
                format!(
                    "non-exhaustive `match`: `{}` is not covered; add an arm for it or a `_` arm",
                    w[0]
                ),
            ));
        }
        // A value holding a view (RFC-0006: `match text::from_utf8(&b)`): its view bindings
        // borrow what the value borrows, like reference bindings.
        let holder = (borrow.is_none() && holds_view(&ty)).then(|| scrut.clone());
        let end = end.to_string();
        let (outer, before) = (self.open_owners(), self.moved.clone());
        let used_before = self.used.clone();
        let mut used_outs: Vec<HashSet<String>> = Vec::new();
        let mut outs: Vec<HashSet<String>> = Vec::new();
        for &(pat, ref body) in arms {
            let fail = self.new_label();
            self.pat_test(&sp, &ty, pat, &fail, line);
            if let Some(b) = borrow.as_ref().or(holder.as_ref()) {
                // Reference bindings borrow the scrutinee for as long as the arm uses them.
                let mut names = Vec::new();
                pat_names(pat, &mut names);
                let mut tys = Vec::new();
                pat_tys(pat, &ty, &mut tys);
                let mut all: Vec<Stmt> = names
                    .into_iter()
                    .map(|name| Stmt::Let {
                        mutable: false,
                        name,
                        ty: None,
                        init: b.clone(),
                        line,
                    })
                    .collect();
                all.extend(body.stmts());
                self.check_borrows_typed(&all, &tys)?;
            }
            self.push_scope();
            if by_ref.is_none() && !is_copy(&ty) && *pat == Pat::Wild {
                // `_` takes the whole consumed value; it is dropped at the end of the arm.
                self.own("_", &sp, &ty, false);
            }
            self.pat_bind(&sp, &ty, pat, by_ref, line)?;
            let args = match (body, sink.as_deref_mut()) {
                (Body::Stmts(b), _) => {
                    self.block(b)?;
                    Vec::new()
                }
                (Body::Value(v), Some(sink)) => self.branch(v, sink)?.unwrap_or_default(),
                (Body::Value(_), None) => unreachable!("a value arm has a sink"),
            };
            if !self.diverged {
                let depth = self.scope_res.len() - 1;
                if matches!(body, Body::Value(_)) && sink.as_deref().is_some_and(Sink::holds_ref) {
                    self.value_scope_end(depth, "`match` or `if let` arm", line)?;
                }
                self.emit_drops(depth, line)?;
            }
            self.pop_scope();
            let m = std::mem::replace(&mut self.moved, before.clone());
            let u = std::mem::replace(&mut self.used, used_before.clone());
            if !self.diverged {
                outs.push(m);
                used_outs.push(u);
            }
            // A value arm that cannot finish ends in a block nothing reaches.
            let term = if self.diverged && matches!(body, Body::Value(_)) {
                Term::Trap(None)
            } else {
                Term::Br(end.clone(), args)
            };
            self.diverged = false;
            self.finish(term, line, fail);
        }
        // Unreachable: the arms are exhaustive.
        self.finish(Term::Trap(None), line, end);
        let Some(first) = outs.first().cloned() else {
            self.diverged = true;
            return Ok(());
        };
        if let Some(o) = outer
            .iter()
            .find(|o| outs.iter().any(|m| m.contains(*o) != first.contains(*o)))
        {
            return Err(err(
                line,
                format!(
                    "`{}` is moved in only some arms; move it in all or in none",
                    self.owner_names[o]
                ),
            ));
        }
        self.moved = first;
        // RFC-0005 S4: used after the `match` only if used in every arm that goes on.
        self.used = used_outs
            .into_iter()
            .reduce(|a, b| a.intersection(&b).cloned().collect())
            .unwrap();
        Ok(())
    }

    /// Lower the `if`, `match` or block expression `e`, whose branch values go to `sink`, and
    /// continue in the block where the branches join. Returns the sink and the join's values.
    fn value_join(&mut self, e: &Expr, mut sink: Sink) -> R<(Sink, Vec<String>)> {
        // M1 (RFC-0012 4.3): an early exit from a branch would leak what this statement already
        // moved into an unfinished call or literal.
        if let Some(how) = exits(e, &mut Vec::new()) {
            let what = match &e.kind {
                ExprKind::If(..) => "`if`",
                ExprKind::Match(..) => "`match`",
                _ => "block",
            };
            if let Some(o) = self.moved.difference(&self.stmt_moved).next() {
                return Err(err(
                    e.line,
                    format!(
                        "this {what} can leave early (`{how}`) after `{}` was moved earlier in the same statement; the early exit would leak it. Bind the {what} with `let` first",
                        self.owner_names[o]
                    ),
                )
                .with("rule", "diverge_after_move"));
            }
            if self.stmt_owned {
                return Err(err(
                    e.line,
                    format!(
                        "this {what} can leave early (`{how}`) after a value was moved into a call argument or a literal earlier in the same statement; the early exit would leak it. Bind the {what} with `let` first"
                    ),
                )
                .with("rule", "diverge_after_move"));
            }
        }
        if let Sink::Val { want: None, got } = &mut sink {
            // An untyped literal takes its type from another branch that has one.
            let mut vs = Vec::new();
            branch_values(e, false, &mut vs);
            *got = vs
                .iter()
                .filter(|(v, local)| !local && !untyped(v))
                .find_map(|(v, _)| {
                    self.chk_ty(v)
                        .filter(|t| matches!(t, Ty::Int { .. } | Ty::Float { .. } | Ty::Bool))
                        .map(|t| (t, v.line))
                });
        }
        let depth = self.scopes.len();
        self.in_value += 1;
        let end = self.new_label();
        let r = self.branches(e, &mut sink, &end, depth);
        self.in_value -= 1;
        let ps = r?;
        Ok((sink, ps))
    }

    /// A view joined from the branches of `e`: pointer, element type, length, mutable, kind.
    fn view_join(&mut self, e: &Expr) -> R<(String, Ty, String, bool, VKind)> {
        let sink = Sink::View {
            got: None,
            m: true,
            lit: None,
        };
        let (sink, ps) = self.value_join(e, sink)?;
        let Sink::View { got, m, lit } = sink else {
            unreachable!()
        };
        // The same text literal on every path stays a literal view (computed again after an
        // `await`); any other join is a plain view (RFC-0012 4.3, a2).
        if let Some(Some(t)) = lit {
            let x = Expr {
                kind: ExprKind::Str(t),
                line: e.line,
                text: Default::default(),
            };
            return self.view(&x);
        }
        let Some((et, k, _)) = got else {
            // Every branch left early: a view nothing reads.
            let (p, et, len, _, k) = self.view(&Expr {
                kind: ExprKind::Str(String::new()),
                line: e.line,
                text: Default::default(),
            })?;
            return Ok((p, et, len, false, k));
        };
        Ok((ps[0].clone(), et, ps[1].clone(), m, k))
    }

    /// The branches of `e` into `sink`, joined at `end`, which becomes the current block (with
    /// the join's parameters, returned). `depth` is the scope depth outside the expression.
    fn branches(&mut self, e: &Expr, sink: &mut Sink, end: &str, depth: usize) -> R<Vec<String>> {
        let line = e.line;
        match &e.kind {
            ExprKind::If(c, t, els) => {
                let Some(els) = els else {
                    return Err(err(
                        line,
                        "this `if` gives a value, so it needs an `else` branch (`if c { a } else { b }`)",
                    ));
                };
                let (cv, _) = self.typed(c, &Ty::Bool)?;
                let (tl, el) = (self.new_label(), self.new_label());
                self.finish(
                    Term::CondBr(cv, (tl.clone(), vec![]), (el.clone(), vec![])),
                    c.line,
                    tl,
                );
                let (outer, before) = (self.open_owners(), self.moved.clone());
                let used_before = self.used.clone();
                let a = self.branch_at(t, sink, depth)?;
                let (moved_t, div_t) = (std::mem::replace(&mut self.moved, before), self.diverged);
                let used_t = std::mem::replace(&mut self.used, used_before);
                self.diverged = false;
                self.finish(join_term(div_t, end, a), line, el);
                let a = self.branch_at(els, sink, depth)?;
                let (moved_e, div_e) = (std::mem::take(&mut self.moved), self.diverged);
                let used_e = std::mem::take(&mut self.used);
                self.finish(join_term(div_e, end, a), line, end.to_string());
                self.used = match (div_t, div_e) {
                    (true, _) => used_e,
                    (false, true) => used_t,
                    (false, false) => used_t.intersection(&used_e).cloned().collect(),
                };
                self.moved = match (div_t, div_e) {
                    (true, _) => moved_e,
                    (false, true) => moved_t,
                    (false, false) => {
                        if let Some(o) = outer
                            .iter()
                            .find(|o| moved_t.contains(*o) != moved_e.contains(*o))
                        {
                            return Err(err(
                                line,
                                format!(
                                    "`{}` is moved in only one branch; move it in both or in neither",
                                    self.owner_names[o]
                                ),
                            ));
                        }
                        moved_t
                    }
                };
                self.diverged = div_t && div_e;
            }
            ExprKind::Match(scrut, arms) => {
                let arms: Vec<(&Pat, Body)> =
                    arms.iter().map(|(p, b)| (p, Body::Value(b))).collect();
                self.join_depth.push(depth);
                let r = self.lower_match(scrut, &arms, line, Some(sink), end);
                self.join_depth.pop();
                r?;
            }
            _ => {
                let a = self.branch_at(e, sink, depth)?;
                let div = self.diverged;
                self.finish(join_term(div, end, a), line, end.to_string());
                self.diverged = div;
            }
        }
        let ps = sink.params(self);
        self.cur_params = ps.clone();
        Ok(ps.into_iter().map(|(p, _)| p).collect())
    }

    fn branch_at(&mut self, b: &Expr, sink: &mut Sink, depth: usize) -> R<Option<Vec<String>>> {
        self.join_depth.push(depth);
        let r = self.branch(b, sink);
        self.join_depth.pop();
        r
    }

    /// Lower one branch `b` (a block, a nested `if`/`match`, a diverging form or a value) and
    /// give the values its jump to the join passes; `None` when it cannot finish.
    fn branch(&mut self, b: &Expr, sink: &mut Sink) -> R<Option<Vec<String>>> {
        // What the statement moved before this branch was checked when the expression began
        // (`value_join`); inside the branch, statements own what they move.
        let outer = std::mem::replace(&mut self.stmt_moved, self.moved.clone());
        let owned = std::mem::replace(&mut self.stmt_owned, false);
        let r = self.branch_inner(b, sink);
        self.stmt_moved = outer;
        self.stmt_owned = owned;
        r
    }

    fn branch_inner(&mut self, b: &Expr, sink: &mut Sink) -> R<Option<Vec<String>>> {
        let line = b.line;
        match &b.kind {
            ExprKind::Block(stmts, tail) => {
                if self.cand == Candidate::A {
                    let mut all = stmts.clone();
                    all.extend(tail.iter().map(|t| Stmt::Expr((**t).clone())));
                    self.check_borrows(&all)?;
                }
                self.push_scope();
                let r = (|| {
                    self.stmts(stmts)?;
                    if self.diverged {
                        return Ok(None);
                    }
                    match tail {
                        Some(t) => self.branch(t, sink),
                        None => sink.unit(line).map(Some),
                    }
                })();
                let r = match r {
                    Ok(a) if !self.diverged => {
                        let depth = self.scope_res.len() - 1;
                        let r = if sink.holds_ref() {
                            self.value_scope_end(depth, "block", line)
                        } else {
                            Ok(())
                        };
                        r.and_then(|_| self.emit_drops(depth, line)).map(|_| a)
                    }
                    r => r,
                };
                self.pop_scope();
                r
            }
            ExprKind::If(..) | ExprKind::Match(..) => {
                // A nested `if`/`match` value reads its condition or scrutinee here (S4: a
                // `match &t { … }` that ends a block uses `t`, as at statement level).
                self.mark_used(b);
                let end = self.new_label();
                let depth = *self.join_depth.last().expect("inside a join");
                let ps = self.branches(b, sink, &end, depth)?;
                Ok((!self.diverged).then_some(ps))
            }
            ExprKind::Return(_) | ExprKind::Break(_) | ExprKind::Continue(_) => {
                self.stmt(&super::parse::to_stmt(b.clone()))?;
                Ok(None)
            }
            _ => self.deliver(b, sink).map(Some),
        }
    }

    /// Lower the value `e` of one branch into `sink`; the values its jump passes.
    fn deliver(&mut self, e: &Expr, sink: &mut Sink) -> R<Vec<String>> {
        let line = e.line;
        self.mark_used(e);
        let both = |t1: &Ty, l1: usize, t2: &Ty, l2: usize| {
            err(
                l2,
                format!(
                    "the branches have different types: {} (line {l1}) and {} (line {l2})",
                    ty_name(t1),
                    ty_name(t2)
                ),
            )
            .with("rule", "branch_type_mismatch")
        };
        match sink {
            Sink::Val { want, got } => {
                let hint = got.as_ref().map(|g| g.0.clone()).or(want.clone());
                if matches!(hint, Some(Ty::Struct(..)))
                    || self.let_agg(e, None, "_", line).is_ok_and(|t| t.is_some())
                {
                    return Err(err(
                        line,
                        "this `if`/`match` gives a struct or enum: bind it with `let` and write its type (`let x: T = if …`), return it, or pass it by value",
                    ));
                }
                let (mut v, mut t) = self.expr(e, hint.as_ref())?;
                // A function pointer coerces by value in a branch too (RFC-0011 4.2): to the
                // written type, else to the type of the first branch.
                let to = want.as_ref().or(got.as_ref().map(|(g, _)| g)).cloned();
                if let (Some(Ty::FnPtr(to)), Ty::FnPtr(from), Some(pv)) = (&to, &t, &v)
                    && to != from
                {
                    v = Some(self.coerce_fn(pv.clone(), from, to, line)?);
                    t = Ty::FnPtr(to.clone());
                }
                match (got.as_ref(), want.as_ref()) {
                    (Some((g, gl)), _) if *g != t => return Err(both(g, *gl, &t, line)),
                    (None, Some(w)) if *w != t => {
                        return Err(err(
                            line,
                            format!("expected {}, found {}", ty_name(w), ty_name(&t)),
                        ));
                    }
                    _ => {}
                }
                if got.is_none() {
                    *got = Some((t, line));
                }
                Ok(v.into_iter().collect())
            }
            Sink::Mem { dst, ty, first } => {
                if holds_ref(ty) {
                    self.no_escape(e)?;
                }
                let (dst, ty) = (dst.clone(), ty.clone());
                self.move_into(&dst, e, &ty).map_err(|d| match first {
                    Some(l) if d.msg.starts_with("expected") => {
                        let msg =
                            format!("{} (the branch at line {l} gives {})", d.msg, ty_name(&ty));
                        Diag { msg, ..d }.with("rule", "branch_type_mismatch")
                    }
                    _ => d,
                })?;
                first.get_or_insert(line);
                Ok(Vec::new())
            }
            Sink::View { got, m, lit } => {
                self.no_escape(e)?;
                let (p, et, len, vm, k) = match &e.kind {
                    ExprKind::MutBorrow(x) => {
                        self.view_as(x, borrowck::Marker::Unique, borrowck::Role::Temporary, e)?
                    }
                    _ => self.view(e)?,
                };
                // A stored view copied out of its field is shared, as `let t = h.d;` is: a
                // `&mut` view field is never copied as a `&mut` (RFC-0013 §5.3, M8-2).
                *m &= vm && !matches!(e.kind, ExprKind::Inout(_)) && !copies_view_field(e);
                match got {
                    Some((gt, gk, gl)) if *gt != et || *gk != k => {
                        return Err(err(
                            line,
                            format!(
                                "the branches give different views: {} (line {gl}) and {} (line {line})",
                                ty_name(&view_field_ty(false, gt.clone(), *gk)),
                                ty_name(&view_field_ty(false, et, k))
                            ),
                        )
                        .with("rule", "branch_type_mismatch"));
                    }
                    Some(_) => {}
                    None => *got = Some((et, k, line)),
                }
                *lit = match (lit.take(), &e.kind) {
                    (None, ExprKind::Str(t)) => Some(Some(t.clone())),
                    (Some(Some(a)), ExprKind::Str(t)) if a == *t => Some(Some(a)),
                    _ => Some(None),
                };
                Ok(vec![p, len])
            }
            Sink::Ref { got, m } => {
                self.no_escape(e)?;
                let (p, t, pm) = match &e.kind {
                    ExprKind::Inout(x) => {
                        let (p, t, _) = self.ref_place(x)?;
                        (p, t, false)
                    }
                    ExprKind::MutBorrow(x) => {
                        let (p, t, pm) = self.ref_place(x)?;
                        if !pm {
                            return Err(err(
                                line,
                                "cannot borrow this mutably; it is not declared with `var` (or `&mut`)",
                            ));
                        }
                        (p, t, true)
                    }
                    ExprKind::Var(n) if self.ref_params.contains(n) => match self.lookup(n) {
                        Some(Binding::Res {
                            slot, ty, mutable, ..
                        }) => (slot, ty, mutable),
                        Some(Binding::Slot(p, t, mm)) => (p, t, mm),
                        _ => {
                            return Err(err(
                                line,
                                format!(
                                    "v0 joins references to places: write `&*{n}`'s place (`&x`) in each branch"
                                ),
                            ));
                        }
                    },
                    _ => {
                        return Err(err(
                            line,
                            "every branch of a reference-valued `if`/`match` gives a borrow (`&x`, `&mut x`, `&x[a..b]`) or a reference name",
                        ));
                    }
                };
                *m &= pm;
                match got {
                    Some((gt, gl)) if *gt != t => {
                        return Err(err(
                            line,
                            format!(
                                "the branches borrow different types: {} (line {gl}) and {} (line {line})",
                                ty_name(gt),
                                ty_name(&t)
                            ),
                        )
                        .with("rule", "branch_type_mismatch"));
                    }
                    Some(_) => {}
                    None => *got = Some((t, line)),
                }
                Ok(vec![p])
            }
        }
    }

    /// A branch value that borrows must not borrow a binding of its own branch: that binding
    /// ends with the branch (RFC-0012 4.3).
    fn no_escape(&self, e: &Expr) -> R<()> {
        let depth = *self.join_depth.last().expect("inside a join");
        for (n, _) in self.borrows(e, "the value", e.line)? {
            let mut roots = vec![n.to_string()];
            roots.extend(self.ref_roots.get(n).cloned().unwrap_or_default());
            for r in roots {
                let inner = self.scopes[depth.min(self.scopes.len())..]
                    .iter()
                    .any(|s| s.contains_key(&r));
                if inner && !self.ref_params.contains(&r) && super::temps::is_temp(&r) {
                    let src = super::temps::source_of(&r).unwrap_or_default();
                    return Err(err(
                        e.line,
                        format!(
                            "this value borrows the temporary `{src}`, which is dropped at the end of its statement (RFC-0012 4.5; only `let r = &e;` keeps a temporary longer); bind it with `let` first: `let t = {src};`, then borrow `t`"
                        ),
                    )
                    .with("rule", "temporary_escapes"));
                }
                if inner && !self.ref_params.contains(&r) {
                    return Err(err(
                        e.line,
                        format!(
                            "this branch's value borrows `{r}`, which is declared inside the branch and ends with it; declare `{r}` before the `if`/`match`"
                        ),
                    )
                    .with("rule", "branch_borrow_escapes"));
                }
            }
        }
        Ok(())
    }

    /// The aggregate type a `let` of the joined value `e` builds: the written type, or the
    /// first branch value that tells it.
    fn join_agg(&self, e: &Expr, want: Option<&Ty>, name: &str, line: usize) -> R<Option<Ty>> {
        if let Some(w @ Ty::Struct(..)) = want {
            return Ok(Some(w.clone()));
        }
        if want.is_some() {
            return Ok(None);
        }
        let mut vs = Vec::new();
        branch_values(e, false, &mut vs);
        let mut first_err = None;
        for (v, _) in vs {
            if let ExprKind::Var(n) = &v.kind
                && let Some(Binding::Res { ty, .. }) = self.lookup(n)
            {
                return Ok(Some(ty));
            }
            match self.let_agg(v, None, name, line) {
                Ok(Some(t)) => return Ok(Some(t)),
                Ok(None) => {}
                Err(d) => {
                    first_err.get_or_insert(d);
                }
            }
        }
        match first_err {
            Some(d) => Err(d),
            None => Ok(None),
        }
    }

    /// Check a pattern against type `ty`: known variants, right number of payloads.
    fn check_pat(&self, p: &Pat, ty: &Ty, line: usize, top: bool) -> R<()> {
        match p {
            Pat::Wild => Ok(()),
            Pat::Unit if *ty == Ty::Unit => Ok(()),
            Pat::Unit => Err(err(line, format!("expected {}, found `()`", ty_name(ty)))),
            Pat::Bind(n) if top => Err(err(
                line,
                format!("a `match` arm starts with a variant or `_`, not a name (`{n}`)"),
            )),
            Pat::Bind(_) => Ok(()),
            Pat::Variant(q, v, subs) => {
                let k = self.variant_index(q, v, ty, line)?;
                let ps = variants_of(ty).unwrap().swap_remove(k).1;
                if ps.len() != subs.len() {
                    return Err(err(
                        line,
                        format!(
                            "`{}` has {} value(s), the pattern has {}",
                            variant_name(ty, v),
                            ps.len(),
                            subs.len()
                        ),
                    ));
                }
                for (s, t) in subs.iter().zip(&ps) {
                    self.check_pat(s, t, line, false)?;
                }
                Ok(())
            }
        }
    }

    /// Branch to `fail` unless the value at `p` matches `pat` (tags checked outside in).
    fn pat_test(&mut self, p: &str, ty: &Ty, pat: &Pat, fail: &str, line: usize) {
        let Pat::Variant(_, v, subs) = pat else {
            return;
        };
        let vs = variants_of(ty).unwrap();
        let k = vs.iter().position(|(x, _)| x == v).unwrap();
        let tp = self.emit(Op::FieldAddr(p.to_string(), 0), line);
        let tag = self.emit(Op::Load(tp), line);
        let kv = self.konst(u32t(), k as i128, line);
        let c = self.emit(Op::Cmp(CmpOp::Eq, tag, kv), line);
        let ok = self.new_label();
        self.finish(
            Term::CondBr(c, (ok.clone(), vec![]), (fail.to_string(), vec![])),
            line,
            ok,
        );
        let off = payload_offset(&vs, k);
        for (j, sub) in subs.iter().enumerate() {
            if matches!(sub, Pat::Variant(..)) {
                let pp = self.emit(Op::FieldAddr(p.to_string(), off + j as u32), line);
                self.pat_test(&pp, &vs[k].1[j], sub, fail, line);
            }
        }
    }

    /// Bind the names in `pat` to the payloads of the value at `p`: borrowed (`by_ref` is
    /// `Some(mutable)`), copied (copyable payloads) or moved out of the consumed value.
    fn pat_bind(
        &mut self,
        p: &str,
        ty: &Ty,
        pat: &Pat,
        by_ref: Option<bool>,
        line: usize,
    ) -> R<()> {
        let Pat::Variant(_, v, subs) = pat else {
            return Ok(());
        };
        let vs = variants_of(ty).unwrap();
        let k = vs.iter().position(|(x, _)| x == v).unwrap();
        let off = payload_offset(&vs, k);
        for (j, (sub, t)) in subs.iter().zip(&vs[k].1).enumerate() {
            if *sub == Pat::Unit {
                continue;
            }
            if *sub == Pat::Wild {
                if by_ref.is_none() && !is_copy(t) {
                    return Err(err(
                        line,
                        format!(
                            "this payload of `{}` is not copyable and the value is consumed: bind it with a name, or match on `&…`",
                            variant_name(ty, v)
                        ),
                    ));
                }
                continue;
            }
            let pp = self.emit(Op::FieldAddr(p.to_string(), off + j as u32), line);
            let n = match sub {
                Pat::Bind(n) => n,
                _ => {
                    self.pat_bind(&pp, t, sub, by_ref, line)?;
                    continue;
                }
            };
            let b = match (by_ref, t) {
                // A view payload (RFC-0006) binds a shared view, by value or by reference alike.
                (_, t) if view_field(t).is_some() => {
                    let (_, et, k) = view_field(t).unwrap();
                    let a = self.emit(Op::FieldAddr(pp.clone(), 0), line);
                    let vp = self.emit(Op::Load(a), line);
                    let b = self.emit(Op::FieldAddr(pp, 1), line);
                    let len = self.emit(Op::Load(b), line);
                    self.bind(n, Binding::Slice(vp, et, len, false, k));
                    self.ref_params.insert(n.clone());
                    self.scoped_refs.last_mut().unwrap().push(n.clone());
                    continue;
                }
                (Some(m), _) => {
                    let b = self.bind_ref_ptr(pp, t.clone(), m, line);
                    self.bind(n, b);
                    self.ref_params.insert(n.clone());
                    self.scoped_refs.last_mut().unwrap().push(n.clone());
                    continue;
                }
                (None, _) if !is_copy(t) => self.own(n, &pp, t, false),
                (None, Ty::Struct(..) | Ty::Array(..)) => {
                    let s = self.slot(t.clone(), line);
                    // A zero-sized payload (`AllocError`) has nothing to copy.
                    if crate::interp::slots(t) > 0 {
                        let c = self.konst(u32t(), crate::interp::slots(t) as i128, line);
                        self.emit_void(Op::CopyBytes(s.clone(), pp, c), line);
                    }
                    if matches!(t, Ty::Array(..)) {
                        Binding::Slot(s, t.clone(), false)
                    } else if must_use(t) {
                        self.own(n, &s, t, false)
                    } else {
                        Binding::Res {
                            slot: s,
                            ty: t.clone(),
                            mutable: false,
                            owner: None,
                        }
                    }
                }
                // A `()` payload is nothing to load (no backend stores a unit value).
                (None, Ty::Unit) => Binding::Value("%unit".into(), Ty::Unit),
                (None, _) => Binding::Value(self.emit(Op::Load(pp), line), t.clone()),
            };
            // RFC-0005 S4: a must-use payload taken out of the value must be used in turn. An
            // `AllocError` bound by `Err(e)` is the error being handled by this arm, not a new
            // obligation (RFC-0007 4.3: it is must-use so it is never dropped unmatched).
            if let Binding::Res { owner: Some(o), .. } = &b
                && must_use(t)
                && !matches!(t, Ty::Struct(n, _) if n == "AllocError")
            {
                self.must.insert(o.clone(), (format!("`{n}`"), line));
            }
            self.bind(n, b);
        }
        Ok(())
    }

    /// `dst = value` for a copyable struct or enum. The value is built in a temporary first, so
    /// it may read the old value (`p = P { x: p.y, y: p.x }`).
    fn copy_assign(&mut self, dst: &str, value: &Expr, ty: &Ty) -> R<()> {
        let tmp = self.slot(ty.clone(), value.line);
        self.move_into(&tmp, value, ty)?;
        let k = self.konst(u32t(), crate::interp::slots(ty) as i128, value.line);
        self.emit_void(Op::CopyBytes(dst.to_string(), tmp, k), value.line);
        Ok(())
    }

    /// Build the resource literal `tyname { inits }` in the memory at `dst`.
    fn construct(
        &mut self,
        dst: &str,
        tyname: &str,
        inits: &[(String, Expr)],
        line: usize,
    ) -> R<()> {
        let info = resource(tyname)
            .ok_or_else(|| err(line, format!("unknown resource type `{tyname}`")))?;
        if jni_handle(tyname) && self.unsafe_depth == 0 {
            return Err(jni_raw_unsafe(line, tyname));
        }
        if jni_env(tyname) && self.unsafe_depth == 0 {
            return Err(boundary::unsafe_required(
                line,
                format!(
                    "`{tyname}` is the JVM's own pointer (ADR-0031): safe code gets one from the JVM and never makes one, a null one included"
                ),
            ));
        }
        if let Some(l) = boundary::layout_c(tyname) {
            return self.construct_c(dst, tyname, &info, &l, inits, line);
        }
        let Ty::Struct(_, fts) = &info.ty else {
            unreachable!()
        };
        if let Some((n, _)) = inits.iter().find(|(n, _)| !info.fields.contains(n)) {
            return Err(err(line, format!("`{tyname}` has no field `{n}`")));
        }
        for (k, f) in info.fields.iter().enumerate() {
            let mut found = inits.iter().filter(|(n, _)| n == f);
            let Some((_, e)) = found.next() else {
                return Err(err(line, format!("missing field `{f}` of `{tyname}`")));
            };
            if found.next().is_some() {
                return Err(err(line, format!("field `{f}` is given twice")));
            }
            let p = self.emit(Op::FieldAddr(dst.to_string(), k as u32), line);
            self.init_field(&p, e, &fts[k])?;
        }
        Ok(())
    }

    /// Initialize the field or payload of type `t` at `p` from `e`.
    fn init_field(&mut self, p: &str, e: &Expr, t: &Ty) -> R<()> {
        match (&e.kind, t) {
            (_, t) if view_field(t).is_some() => self.store_view(p, e, t),
            (_, t @ Ty::Struct(..)) => self.move_into(p, e, t),
            (ExprKind::ArrayRepeat(..), t) => self.fill_array_lit(p, e, t),
            (ExprKind::ArrayList(es), Ty::Array(et, n)) => self.fill_list(p, es, et, *n, e.line),
            (ExprKind::ArrayList(_), t) => Err(err(
                e.line,
                format!("expected {}, found an array literal", ty_name(t)),
            )),
            (_, t) => {
                let (v, _) = self.typed(e, t)?;
                self.emit_void(Op::Store(p.to_string(), v), e.line);
                Ok(())
            }
        }
    }

    /// Build the enum value `q::v(args)` of type `ty` in the memory at `dst`: tag, then payloads.
    fn construct_variant(
        &mut self,
        dst: &str,
        q: &Option<String>,
        v: &str,
        args: &[Expr],
        ty: &Ty,
        line: usize,
    ) -> R<()> {
        let k = self.variant_index(q, v, ty, line)?;
        let vs = variants_of(ty).unwrap();
        let ps = &vs[k].1;
        if ps.len() != args.len() {
            return Err(err(
                line,
                format!(
                    "`{}` takes {} value(s), got {}",
                    variant_name(ty, v),
                    ps.len(),
                    args.len()
                ),
            ));
        }
        let tp = self.emit(Op::FieldAddr(dst.to_string(), 0), line);
        let tag = self.konst(u32t(), k as i128, line);
        self.emit_void(Op::Store(tp, tag), line);
        let off = payload_offset(&vs, k);
        for (j, (a, t)) in args.iter().zip(ps).enumerate() {
            // A `()` payload (`Ok(())`) has a slot of type `()`, which holds nothing.
            match (&a.kind, t) {
                (ExprKind::Unit, Ty::Unit) => continue,
                (ExprKind::Unit, t) => {
                    return Err(err(a.line, format!("expected {}, found `()`", ty_name(t))));
                }
                (_, Ty::Unit) => {
                    return Err(err(
                        a.line,
                        format!("`{}` holds `()`: write `{v}(())`", variant_name(ty, v)),
                    ));
                }
                _ => {}
            }
            if view_field(t).is_some()
                && !matches!(a.kind, ExprKind::Str(_) | ExprKind::ConstText(..))
            {
                // ponytail: only static literals, so no borrow needs tracking; allow `Some(&x[..])`
                // when the borrow checker follows views stored in enum literals.
                return Err(err(
                    a.line,
                    "v0 builds an `Option`/`Result` holding a view only from a text literal or a text function (`text::from_utf8`, `s.get(a..b)`)",
                ));
            }
            let p = self.emit(Op::FieldAddr(dst.to_string(), off + j as u32), line);
            self.init_field(&p, a, t)?;
        }
        Ok(())
    }

    /// The index of variant `v` (written with enum name `q`, or none for built-ins) of `ty`.
    fn variant_index(&self, q: &Option<String>, v: &str, ty: &Ty, line: usize) -> R<usize> {
        if self.cand != Candidate::A {
            return Err(err(line, "enums are candidate A only in v0 (RFC-0004)"));
        }
        let Some(vs) = variants_of(ty) else {
            return Err(err(
                line,
                format!("expected {}, found an enum variant", ty_name(ty)),
            ));
        };
        let name = ty_name(ty);
        let fits = match q {
            Some(e) => *e == name,
            None => {
                let g = if matches!(v, "Some" | "None") {
                    "Option<"
                } else {
                    "Result<"
                };
                name.starts_with(g)
            }
        };
        if !fits {
            let found = match q {
                Some(e) => format!("{e}::{v}"),
                None => v.to_string(),
            };
            return Err(err(line, format!("expected {name}, found `{found}`")));
        }
        vs.iter()
            .position(|(x, _)| x == v)
            .ok_or_else(|| err(line, format!("`{name}` has no variant `{v}`")))
    }

    /// Candidate A: store the view `e` (`&x[a..b]`, `&mut x`, a view name or a call returning a
    /// view) into the stored-view field at `dst` of type `t`.
    fn store_view(&mut self, dst: &str, e: &Expr, t: &Ty) -> R<()> {
        let line = e.line;
        let (fm, fet, fk) = view_field(t).expect("a view field");
        let (inner, m) = match &e.kind {
            ExprKind::Inout(x) => (x.as_ref(), false),
            ExprKind::MutBorrow(x) => (x.as_ref(), true),
            ExprKind::Var(n) if self.ref_params.contains(n) && self.is_slice(e) => {
                // A `&mut` view name stored in a `&` field is a shared reborrow.
                let m = matches!(self.lookup(n), Some(Binding::Slice(_, _, _, true, _)));
                (e, m && fm)
            }
            ExprKind::Str(_) | ExprKind::ConstText(..) | ExprKind::Method(..)
                if self.view_kind(e).is_some() =>
            {
                (e, false)
            }
            ExprKind::Call(f, _) if self.sigs.get(f).is_some_and(|s| s.ret_view) => {
                (e, self.sigs[f].ret_ref == Some(true))
            }
            ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..) if self.is_slice(e) => {
                (e, true)
            }
            _ => {
                return Err(err(
                    line,
                    "a view field takes a borrow, like `&buf` or `&buf[a..b]`",
                ));
            }
        };
        let mk = if m {
            borrowck::Marker::Unique
        } else {
            borrowck::Marker::Shared
        };
        let (p, et, len, vm, k) = self.view_as(inner, mk, borrowck::Role::Holder, e)?;
        // RFC-0013 §4.3: a view joined from the branches of an `if`, a `match` or a block has
        // no marker of its own. Stored in a `&` field it is a shared reborrow of whatever the
        // branches gave, like a `&mut` view name stored there; without the marker the store
        // would read as a move of the branches' unique parents (§5.5, "Moving a unique loan").
        let p = if !fm
            && matches!(
                e.kind,
                ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..)
            ) {
            self.bk_mark(
                borrowck::Marker::Shared,
                Some(p),
                borrowck::Role::Holder,
                Self::bk_text(e),
                line,
            )
            .expect("a borrow marker has an operand")
        } else {
            p
        };
        if k != fk {
            return Err(view_mismatch(line, &fet, fk, &et, k));
        }
        if et != fet {
            return Err(err(
                line,
                format!("expected a view of {fet:?}, found a view of {et:?}"),
            ));
        }
        if fm && !(m && vm) {
            return Err(err(
                line,
                "this field is `&mut [T]`; store `&mut …` of something mutable",
            ));
        }
        let a = self.emit(Op::FieldAddr(dst.to_string(), 0), line);
        self.emit_void(Op::Store(a, p), line);
        let b = self.emit(Op::FieldAddr(dst.to_string(), 1), line);
        self.emit_void(Op::Store(b, len), line);
        Ok(())
    }

    /// The type of a field access chain, without lowering it (for deciding how to treat it).
    fn field_type(&self, e: &Expr) -> Option<Ty> {
        match &e.kind {
            ExprKind::Var(n) => match self.lookup(n)? {
                Binding::Res { ty, .. } | Binding::Slot(_, ty, _) => Some(ty),
                _ => None,
            },
            ExprKind::Deref(x) => match self.raw_deref_struct(x) {
                Some(n) => resource(&n).map(|r| r.ty),
                None => self.field_type(x),
            },
            ExprKind::Field(b, f) => {
                let Ty::Struct(name, fts) = self.field_type(b)? else {
                    return None;
                };
                let k = resource(&name)?.fields.iter().position(|x| x == f)?;
                fts.get(k).cloned()
            }
            _ => None,
        }
    }

    /// For a place whose address is computed before `value` is evaluated: reject a `value` that
    /// changes (grows, clears, lends `&mut`) a collection the place reaches into, since the
    /// address would then point into a freed buffer.
    fn assign_order(&self, place: &Expr, value: &Expr) -> R<()> {
        let mut e = place;
        loop {
            match &e.kind {
                ExprKind::Index(b, _) if self.coll_of_expr(b).is_some() || self.is_slice(b) => {
                    if let Some(r) = self
                        .view_roots(b)
                        .into_iter()
                        .find(|r| self.acc_expr(value, r) > 1)
                    {
                        return Err(err(
                            value.line,
                            format!(
                                "the right side changes `{r}`, which the place on the left reaches into; bind the right side with `let` first"
                            ),
                        ));
                    }
                    e = b;
                }
                ExprKind::Index(b, _) | ExprKind::Field(b, _) | ExprKind::Deref(b) => e = b,
                _ => return Ok(()),
            }
        }
    }

    /// The type of the place `e` (what `place` would give), without lowering it. `None` when it
    /// cannot be told up front; assignment then computes the place first (see `assign_order`).
    fn place_ty(&self, e: &Expr) -> Option<Ty> {
        match &e.kind {
            ExprKind::Var(n) => match self.lookup(n) {
                Some(Binding::Slot(_, t, _) | Binding::Res { ty: t, .. }) => Some(t),
                Some(_) => None,
                None => self
                    .globals
                    .get(n)
                    .filter(|g| !g.atomic)
                    .map(|g| g.ty.clone()),
            },
            ExprKind::Deref(x) => match self.raw_deref_struct(x) {
                Some(n) => resource(&n).map(|r| r.ty),
                None => self.place_ty(x),
            },
            ExprKind::Field(b, f) if self.class_type_of(b).is_some() => {
                let info = class(&self.class_type_of(b)?)?;
                let k = info.fields.iter().position(|x| x == f)?;
                Some(info.tys[k].clone())
            }
            ExprKind::Field(b, f) => {
                let Ty::Struct(name, fts) = self.place_ty(b)? else {
                    return None;
                };
                let k = resource(&name)?.fields.iter().position(|x| x == f)?;
                fts.get(k).cloned()
            }
            ExprKind::Index(b, _) => {
                if let Some(c) = self.coll_of_expr(b) {
                    return matches!(c.kind, colls::Kind::Vec | colls::Kind::FixedVec)
                        .then_some(c.elem);
                }
                if let ExprKind::Var(n) = &b.kind
                    && let Some(Binding::Slice(_, et, _, _, VKind::Elems)) = self.lookup(n)
                {
                    return Some(et);
                }
                match self.place_ty(b)? {
                    Ty::Array(et, _) => Some(*et),
                    t => match view_field(&t)? {
                        (_, et, VKind::Elems) => Some(et),
                        _ => None,
                    },
                }
            }
            _ => None,
        }
    }

    /// Move the resource value `e` of type `ty` into the memory at `dst`: build a literal there,
    /// let a call write its result there, or copy an owned binding there and mark it moved.
    fn move_into(&mut self, dst: &str, e: &Expr, ty: &Ty) -> R<()> {
        if matches!(
            e.kind,
            ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..)
        ) {
            let sink = Sink::Mem {
                dst: dst.to_string(),
                ty: ty.clone(),
                first: None,
            };
            self.value_join(e, sink)?;
        } else {
            self.move_into_one(dst, e, ty)?;
        }
        // M1: an early exit later in this statement would leak what was just moved here.
        if !is_copy(ty) {
            self.stmt_owned = true;
        }
        Ok(())
    }

    fn move_into_one(&mut self, dst: &str, e: &Expr, ty: &Ty) -> R<()> {
        let line = e.line;
        match &e.kind {
            ExprKind::StructLit(n, inits) => {
                let t = resource(n)
                    .ok_or_else(|| err(line, format!("unknown resource type `{n}`")))?
                    .ty;
                if &t != ty {
                    return Err(err(line, format!("expected {ty:?}, found `{n}`")));
                }
                self.construct(dst, n, inits, line)
            }
            ExprKind::Variant(Some(g), f, args) if STD_TYPES.contains(&g.as_str()) => {
                self.std_new(dst, ty, g, f, args, line)
            }
            ExprKind::Call(..) | ExprKind::Try(..) | ExprKind::Method(..) => {
                self.res_dest = Some(dst.to_string());
                let r = self.expr(e, None);
                self.res_dest = None;
                let (_, t) = r?;
                if &t != ty {
                    return Err(err(line, format!("expected {ty:?}, found {t:?}")));
                }
                Ok(())
            }
            ExprKind::Variant(q, v, args) => self.construct_variant(dst, q, v, args, ty, line),
            ExprKind::Deref(x) => {
                // ADR-0034 (issue #177 item 1): a `JNIEnv` or `JavaVM` copied to another
                // address is not one. Neither is ever read out of its reference.
                if let Ty::Struct(n, _) = ty
                    && jni_env(n)
                {
                    return Err(Diag::new(
                        "type",
                        line,
                        format!(
                            "`*` of a `&{n}`: the JVM's `{n}` is valid only at the address the JVM gave; pass the `&{n}` on instead of copying it (RFC-0011 4.4, ADR-0034)"
                        ),
                    )
                    .with("rule", "boundary_type"));
                }
                let x = self.deref_target(x, line)?;
                self.move_into(dst, x, ty)
            }
            // A plain-data value copied out of a field or an element (`v[i]`, RFC-0007 stage 1).
            ExprKind::Field(..) | ExprKind::Index(..) if is_copy(ty) => {
                let (p, t, _) = self.elem_place(e)?;
                if &t != ty {
                    return Err(err(line, format!("expected {ty:?}, found {t:?}")));
                }
                let k = self.konst(u32t(), crate::interp::slots(ty) as i128, line);
                self.emit_void(Op::CopyBytes(dst.to_string(), p, k), line);
                Ok(())
            }
            ExprKind::Var(n) => {
                let Some(Binding::Res {
                    slot, ty: t, owner, ..
                }) = self.lookup(n)
                else {
                    if self.lookup(n).is_none()
                        && let Some(g) = self.globals.get(n).filter(|g| !g.atomic && &g.ty == ty)
                    {
                        if !is_copy(ty) {
                            return Err(move_out_of_global(n, line));
                        }
                        let p = self.emit(Op::GlobalAddr(format!("@{n}")), line);
                        let k = self.konst(u32t(), crate::interp::slots(&g.ty) as i128, line);
                        self.emit_void(Op::CopyBytes(dst.to_string(), p, k), line);
                        return Ok(());
                    }
                    return Err(err(line, format!("expected {ty:?}, found `{n}`")));
                };
                self.live(n, &owner, line)?;
                if &t != ty {
                    return Err(err(line, format!("expected {ty:?}, found {t:?}")));
                }
                if is_copy(ty) {
                    let k = self.konst(u32t(), crate::interp::slots(ty) as i128, line);
                    self.emit_void(Op::CopyBytes(dst.to_string(), slot, k), line);
                    return Ok(());
                }
                let Some(o) = owner else {
                    return Err(err(
                        line,
                        format!("cannot move `{n}`: it is lent to this function, not owned"),
                    ));
                };
                self.moved.insert(o);
                self.bk_move(&slot, borrowck::Role::MoveValue, n.clone(), line);
                let k = self.konst(u32t(), crate::interp::slots(ty) as i128, line);
                self.emit_void(Op::CopyBytes(dst.to_string(), slot, k), line);
                Ok(())
            }
            ExprKind::Field(..) => Err(err(
                line,
                "cannot move a resource out of a field in v0; lend it with a `let`/`inout` parameter",
            )),
            _ => Err(err(
                line,
                format!("expected a resource of type {ty:?}: a literal, a call or an owned name"),
            )),
        }
    }

    /// The type of the place `mem::take(&mut p)` / `mem::replace(&mut p, v)` works on.
    fn mem_ty(&self, e: &Expr) -> Option<Ty> {
        match &e.kind {
            ExprKind::Call(f, args) if MEM_FNS.contains(&f.as_str()) => match args.first() {
                Some(Expr {
                    kind: ExprKind::MutBorrow(x),
                    ..
                }) => self.place_ty(x),
                _ => None,
            },
            _ => None,
        }
    }

    /// `mem::take(&mut p)`: move `p`'s value into the destination and leave the type's empty
    /// value behind (a closed list: the std collections and `Option`; a `Map` keeps its
    /// `unseeded` flag). `mem::replace(&mut p, v)`: move the old value out and `v` in, for any
    /// movable type. Neither applies to a type holding a reference or view in stage 2.
    fn lower_mem(&mut self, name: &str, args: &[Expr], line: usize) -> R<Ty> {
        let take = name == "mem::take";
        let n = if take { 1 } else { 2 };
        if args.len() != n {
            return Err(err(
                line,
                format!("`{name}` takes {n} argument(s), got {}", args.len()),
            ));
        }
        let ExprKind::MutBorrow(x) = &args[0].kind else {
            return Err(err(
                line,
                format!("`{name}` takes the place to change as `&mut p`"),
            ));
        };
        let Some(dst) = self.res_dest.take() else {
            return Err(err(
                line,
                format!(
                    "`{name}` returns the old value; bind it with `let` (to empty a collection in place, call `clear()`)"
                ),
            ));
        };
        let ty = self
            .place_ty(x)
            .ok_or_else(|| err(line, format!("`{name}` takes a place: `&mut v`, `&mut G`")))?;
        if holds_ref(&ty) || class_of(&ty).is_some() {
            return Err(err(
                line,
                format!(
                    "`{name}` cannot take a value of {} in stage 2: it holds a reference or view, and the moved value would lose what it borrows (RFC-0012 §4.7.1)",
                    ty_name(&ty)
                ),
            ));
        }
        let opt = matches!(&ty, Ty::Struct(n, _) if n.starts_with("Option<"));
        let coll = colls::coll_of(&ty);
        if take && coll.is_none() && !opt {
            return Err(err(
                line,
                format!(
                    "`mem::take` needs a type with an empty value (`Vec`, `Map`, `FixedVec`, `FixedMap`, `FixedString`, `Ring`, `Option`), not {}; use `mem::replace(&mut p, v)`",
                    ty_name(&ty)
                ),
            ));
        }
        // The new value is built before the place is touched.
        let new = if take {
            None
        } else {
            let tmp = self.slot(ty.clone(), line);
            if is_copy(&ty) {
                let (v, _) = self.typed(&args[1], &ty)?;
                self.emit_void(Op::Store(tmp.clone(), v), line);
            } else {
                self.move_into(&tmp, &args[1], &ty)?;
            }
            Some(tmp)
        };
        let (p, pt, m) = self.place(x)?;
        if !m {
            return Err(err(
                line,
                format!("`{name}` changes the place, so it must be declared with `var`"),
            ));
        }
        if pt != ty {
            return Err(err(line, format!("expected {ty:?}, found {pt:?}")));
        }
        let k = self.konst(u32t(), crate::interp::slots(&ty) as i128, line);
        self.emit_void(Op::CopyBytes(dst.clone(), p.clone(), k.clone()), line);
        match new {
            Some(tmp) => self.emit_void(Op::CopyBytes(p, tmp, k), line),
            None => match coll {
                Some(c) => {
                    let g = c.name.split('<').next().unwrap().to_string();
                    self.std_new(&p, &ty, &g, "new", &[], line)?;
                    if c.heap() && c.is_map() {
                        let a = self.emit(Op::FieldAddr(dst.clone(), 4), line);
                        let u = self.emit(Op::Load(a), line);
                        let b = self.emit(Op::FieldAddr(p, 4), line);
                        self.emit_void(Op::Store(b, u), line);
                    }
                }
                None => self.construct_variant(&p, &None, "None", &[], &ty, line)?,
            },
        }
        Ok(ty)
    }

    /// The type of the operand of `?`, before lowering it.
    fn try_operand_ty(&self, e: &Expr) -> Option<Ty> {
        match &e.kind {
            ExprKind::Call(f, _) => self.sigs.get(f).map(|s| s.ret.clone()),
            ExprKind::Method(r, m, _) => self.method_ty(r, m),
            _ => self.field_type(e),
        }
    }

    /// The type `e?` gives (the `Ok` payload), before lowering it.
    fn try_ty(&self, e: &Expr) -> Option<Ty> {
        let t = self.try_operand_ty(e)?;
        is_result(&t).then(|| variants_of(&t).unwrap()[0].1[0].clone())
    }

    /// `e?` (RFC-0005 P1 + C3): on `Err(x)` return `Err(x)`, or `Err(E2::V(x))` through the one
    /// `#[from]` variant of the function's error enum that takes `x`'s type, after the same drops
    /// as `return`; on `Ok(v)` give `v`. Lowers to a tag test, `cond_br`, copies and `ret`.
    fn lower_try(&mut self, inner: &Expr, line: usize) -> R<(Option<String>, Ty)> {
        let dest = self.res_dest.take();
        if self.critical_depth > 0 {
            return Err(err(line, "`?` cannot leave a `critical` block"));
        }
        // The early return would skip the call or literal that owns what was moved into it.
        if let Some(o) = self.moved.difference(&self.stmt_moved).next() {
            return Err(err(
                line,
                format!(
                    "`?` cannot follow the move of `{}` in the same statement in v0 (the early return would leak it); bind the `?` result with `let` first",
                    self.owner_names[o]
                ),
            ));
        }
        if self.stmt_owned {
            return Err(err(
                line,
                "`?` cannot follow a value moved into a call argument or a literal earlier in the same statement (the early return would leak it); bind the `?` result with `let` first",
            ));
        }
        let ty = self
            .try_operand_ty(inner)
            .ok_or_else(|| err(line, "`?` takes a name, a field or a call"))?;
        if !is_result(&ty) {
            return Err(err(
                line,
                if matches!(&ty, Ty::Struct(n, _) if n.starts_with("Option<")) {
                    "`?` on `Option` is not in v0 (RFC-0005 section 9, item 3); use `match`".into()
                } else {
                    format!("`?` needs a `Result`, found {}", ty_name(&ty))
                },
            ));
        }
        if !is_result(&self.ret) {
            return Err(err(
                line,
                format!(
                    "`?` returns `Err` early, so the function must return `Result<_, _>`, not {}",
                    ty_name(&self.ret)
                ),
            ));
        }
        let (vs, rvs) = (variants_of(&ty).unwrap(), variants_of(&self.ret).unwrap());
        let (t_ok, e1, e2) = (vs[0].1[0].clone(), vs[1].1[0].clone(), rvs[1].1[0].clone());
        // C3: the same error type, or exactly one `#[from]` variant of E2 that takes E1.
        let wrap = if e1 == e2 {
            None
        } else {
            let Ty::Struct(e2n, _) = &e2 else {
                return Err(err(
                    line,
                    format!(
                        "`?` cannot convert {} to {}: they differ and {} is not an enum with a `#[from]` variant",
                        ty_name(&e1),
                        ty_name(&e2),
                        ty_name(&e2)
                    ),
                ));
            };
            let info = resource(e2n).unwrap();
            let evs = info.variants.clone().unwrap_or_default();
            let k = evs
                .iter()
                .position(|(v, ps)| info.from.contains(v) && ps.as_slice() == [e1.clone()])
                .ok_or_else(|| {
                    err(
                        line,
                        format!(
                            "`?` cannot convert {} to {}: add a `#[from]` variant `{}::V({})`",
                            ty_name(&e1),
                            ty_name(&e2),
                            ty_name(&e2),
                            ty_name(&e1)
                        ),
                    )
                })?;
            Some((k, evs))
        };
        // The operand: a call result in a temporary, or a name or field (consumed).
        let sp = match &inner.kind {
            ExprKind::Call(..) | ExprKind::Method(..) => {
                let tmp = self.slot(ty.clone(), line);
                self.move_into(&tmp, inner, &ty)?;
                tmp
            }
            ExprKind::Var(n) => {
                let Some(Binding::Res { slot, owner, .. }) = self.lookup(n) else {
                    return Err(err(line, format!("`{n}` is not a `Result`")));
                };
                self.live(n, &owner, line)?;
                if !is_copy(&ty) {
                    let Some(o) = owner else {
                        return Err(err(
                            line,
                            format!("cannot move `{n}`: it is lent to this function"),
                        ));
                    };
                    self.moved.insert(o);
                    self.bk_move(&slot, borrowck::Role::MoveValue, n.clone(), line);
                }
                slot
            }
            _ => {
                let (p, _, _) = self.place(inner)?;
                if !is_copy(&ty) {
                    return Err(err(
                        line,
                        "cannot move a value out of a field or reference in v0; use `match` on `&…`",
                    ));
                }
                p
            }
        };
        let tp = self.emit(Op::FieldAddr(sp.clone(), 0), line);
        let tag = self.emit(Op::Load(tp), line);
        let zero = self.konst(u32t(), 0, line);
        let is_ok = self.emit(Op::Cmp(CmpOp::Eq, tag, zero), line);
        let (okl, errl) = (self.new_label(), self.new_label());
        self.finish(
            Term::CondBr(is_ok, (okl.clone(), vec![]), (errl.clone(), vec![])),
            line,
            errl,
        );
        // Err: build the result in the caller's memory, drop as for `return`, return.
        let out = "%ret.out".to_string();
        let src = self.emit(Op::FieldAddr(sp.clone(), payload_offset(&vs, 1)), line);
        let rt = self.emit(Op::FieldAddr(out.clone(), 0), line);
        let one = self.konst(u32t(), 1, line);
        self.emit_void(Op::Store(rt, one), line);
        let mut dst = self.emit(Op::FieldAddr(out, payload_offset(&rvs, 1)), line);
        if let Some((k, evs)) = wrap {
            let et = self.emit(Op::FieldAddr(dst.clone(), 0), line);
            let kv = self.konst(u32t(), k as i128, line);
            self.emit_void(Op::Store(et, kv), line);
            dst = self.emit(Op::FieldAddr(dst, payload_offset(&evs, k)), line);
        }
        self.copy_val(&dst, &src, &e1, line);
        let (moved, used) = (self.moved.clone(), self.used.clone());
        self.emit_drops(0, line)?;
        self.bk_exit(0, line);
        (self.moved, self.used) = (moved, used);
        self.finish(Term::Ret(None), line, okl);
        // Ok: the payload.
        let src = self.emit(Op::FieldAddr(sp, 1), line);
        Ok(match &t_ok {
            Ty::Unit => (None, Ty::Unit),
            Ty::Struct(..) => {
                let Some(d) = dest else {
                    return Err(err(
                        line,
                        format!("`?` gives a {} here; bind it with `let`", ty_name(&t_ok)),
                    ));
                };
                self.copy_val(&d, &src, &t_ok, line);
                (None, t_ok)
            }
            _ => (Some(self.emit(Op::Load(src), line)), t_ok),
        })
    }

    /// The aggregate type (struct, enum, resource) `let name = init;` builds in a new slot, if it
    /// builds one; `want` is the written type.
    fn let_agg(&self, init: &Expr, want: Option<&Ty>, name: &str, line: usize) -> R<Option<Ty>> {
        Ok(match &init.kind {
            ExprKind::StructLit(tyname, _) => Some(
                resource(tyname)
                    .ok_or_else(|| err(line, format!("unknown resource type `{tyname}`")))?
                    .ty,
            ),
            ExprKind::Call(f, _) if MEM_FNS.contains(&f.as_str()) => self.mem_ty(init),
            ExprKind::Call(f, _) => self
                .sigs
                .get(f)
                .map(|s| s.ret.clone())
                .filter(|t| matches!(t, Ty::Struct(..))),
            ExprKind::Variant(Some(g), ..) if STD_TYPES.contains(&g.as_str()) => {
                Some(want.cloned().ok_or_else(|| {
                    err(
                        line,
                        format!("write the type of `{name}`: `let {name}: {g}<…> = {g}::…`"),
                    )
                })?)
            }
            ExprKind::Method(r, m, _) => self
                .method_ty(r, m)
                .filter(|t| matches!(t, Ty::Struct(..)))
                .or_else(|| self.holder_ty(init)),
            ExprKind::Variant(Some(e), ..) => Some(
                resource(e)
                    .filter(|i| i.variants.is_some())
                    .ok_or_else(|| err(line, format!("unknown enum `{e}`")))?
                    .ty,
            ),
            ExprKind::Variant(None, v, _) => Some(want.cloned().ok_or_else(|| {
                err(
                    line,
                    format!(
                        "write the type of `{name}`: `let {name}: {}<…> = {v}…`",
                        if matches!(v.as_str(), "Some" | "None") {
                            "Option"
                        } else {
                            "Result"
                        }
                    ),
                )
            })?),
            ExprKind::Field(..) | ExprKind::Deref(..) => self
                .field_type(init)
                .filter(|t| matches!(t, Ty::Struct(..)) && view_field(t).is_none()),
            // A copy of a plain-data struct element (RFC-0007 stage 1: elements are read
            // by copy, never borrowed).
            ExprKind::Index(..) => self
                .place_ty(init)
                .filter(|t| matches!(t, Ty::Struct(..)) && is_copy(t)),
            ExprKind::Try(x) => self.try_ty(x).filter(|t| matches!(t, Ty::Struct(..))),
            ExprKind::Var(n) => match self.lookup(n) {
                Some(Binding::Res { ty, .. }) if is_copy(&ty) => Some(ty),
                // A global of a struct type: copied when plain data, else B1's error.
                None => self
                    .globals
                    .get(n)
                    .filter(|g| !g.atomic && matches!(g.ty, Ty::Struct(..)))
                    .map(|g| g.ty.clone()),
                _ => None,
            },
            ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..) => {
                self.join_agg(init, want, name, line)?
            }
            _ => None,
        })
    }

    /// Copy one value of type `t` from `src` to `dst` (both pointers).
    fn copy_val(&mut self, dst: &str, src: &str, t: &Ty, line: usize) {
        if matches!(t, Ty::Struct(..) | Ty::Array(..)) {
            let k = self.konst(u32t(), crate::interp::slots(t) as i128, line);
            self.emit_void(Op::CopyBytes(dst.to_string(), src.to_string(), k), line);
        } else if *t != Ty::Unit {
            let v = self.emit(Op::Load(src.to_string()), line);
            self.emit_void(Op::Store(dst.to_string(), v), line);
        }
    }

    /// RFC-0005 S4: what a value of expression `e` is, when it must be used.
    fn expr_must_use(&self, e: &Expr) -> Option<String> {
        let t = match &e.kind {
            ExprKind::Call(f, _) => {
                let s = self.sigs.get(f)?;
                if s.must_use {
                    return Some(format!("the result of `#[must_use]` extern `{f}`"));
                }
                s.ret.clone()
            }
            ExprKind::Variant(None, v, _) if v == "Ok" || v == "Err" => {
                return Some(format!("this `{v}(…)`"));
            }
            ExprKind::Variant(Some(n), ..) => resource(n)?.ty,
            ExprKind::Method(r, m, _) => self.method_ty(r, m)?,
            ExprKind::Try(x) => self.try_ty(x)?,
            ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..) => self.chk_ty(e)?,
            _ => self.field_type(e)?,
        };
        must_use(&t).then(|| format!("a value of type {}", ty_name(&t)))
    }

    /// RFC-0005 S4: every name an expression reads counts as used (matched, propagated,
    /// returned, passed, stored or copied).
    fn mark_used(&mut self, e: &Expr) {
        let mut names = Vec::new();
        self.use_names(e, &mut names);
        for n in names {
            let o = match self.lookup(&n) {
                Some(Binding::Res { owner: Some(o), .. }) => Some(o),
                Some(Binding::Value(v, _) | Binding::Slot(v, ..)) => {
                    self.val_owner.get(&v).cloned()
                }
                _ => None,
            };
            if let Some(o) = o {
                self.used.insert(o);
            }
        }
    }

    /// RFC-0005 S4: the names whose must-use value `e` uses. Reading a part of a struct that is
    /// not itself must-use (`p.a`) is not a use, and neither is borrowing (`&r`, `&mut r`); the
    /// index expressions inside them are still read.
    fn use_names(&self, e: &Expr, out: &mut Vec<String>) {
        match &e.kind {
            ExprKind::Field(..) => {
                if self.field_type(e).is_some_and(|t| must_use(&t)) {
                    out.extend(root(e).map(str::to_string));
                }
                self.index_names(e, out);
            }
            ExprKind::Inout(x) | ExprKind::MutBorrow(x) => self.index_names(x, out),
            ExprKind::Var(n) => out.push(n.clone()),
            ExprKind::Int(..)
            | ExprKind::Float(..)
            | ExprKind::Bool(_)
            | ExprKind::Unit
            | ExprKind::Bytes(_)
            | ExprKind::Str(_) => {}
            ExprKind::Span(a, b) | ExprKind::Bin(_, a, b) | ExprKind::Index(a, b) => {
                self.use_names(a, out);
                self.use_names(b, out);
            }
            ExprKind::Range(a, b, c) => {
                self.use_names(a, out);
                self.use_names(b, out);
                self.use_names(c, out);
            }
            ExprKind::Not(x)
            | ExprKind::Neg(x)
            | ExprKind::Cast(x, _)
            | ExprKind::Deref(x)
            | ExprKind::ArrayRepeat(x, _)
            | ExprKind::ArrayRepeatN(x, _)
            | ExprKind::ConstText(_, x)
            | ExprKind::Try(x)
            | ExprKind::Await(x)
            | ExprKind::UnsafeBlock(_, x) => self.use_names(x, out),
            ExprKind::Method(r, _, xs) => {
                self.use_names(r, out);
                xs.iter().for_each(|x| self.use_names(x, out));
            }
            ExprKind::Call(_, xs)
            | ExprKind::ArrayList(xs)
            | ExprKind::Static(_, _, xs)
            | ExprKind::Variant(_, _, xs) => xs.iter().for_each(|x| self.use_names(x, out)),
            ExprKind::StructLit(_, fs) => fs.iter().for_each(|(_, x)| self.use_names(x, out)),
            // Branch values are used where their branch is lowered (S4: on that path only).
            ExprKind::If(c, ..) => self.use_names(c, out),
            ExprKind::Match(x, _) => match &x.kind {
                ExprKind::Inout(y) | ExprKind::MutBorrow(y) => self.use_names(y, out),
                _ => self.use_names(x, out),
            },
            ExprKind::Block(..)
            | ExprKind::Return(_)
            | ExprKind::Break(_)
            | ExprKind::Continue(_) => {}
        }
    }

    /// The names read by the index expressions of a place (`a[i].f` reads `i`).
    fn index_names(&self, e: &Expr, out: &mut Vec<String>) {
        match &e.kind {
            ExprKind::Index(a, i) => {
                self.use_names(i, out);
                self.index_names(a, out);
            }
            ExprKind::Range(a, lo, hi) => {
                self.use_names(lo, out);
                self.use_names(hi, out);
                self.index_names(a, out);
            }
            ExprKind::Field(x, _) | ExprKind::Deref(x) => self.index_names(x, out),
            _ => {}
        }
    }

    /// RFC-0005 S4: `e` is a must-use scalar: a `#[must_use]` extern's result, or a copy of one.
    fn scalar_must_use(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Call(f, _) => self.sigs.get(f).is_some_and(|s| s.must_use),
            // `unsafe { f(…) }`: the value of the block is the call's (externs that take raw
            // pointers need `unsafe`).
            ExprKind::UnsafeBlock(stmts, x) if stmts.is_empty() => self.scalar_must_use(x),
            ExprKind::Var(n) => matches!(self.lookup(n),
                Some(Binding::Value(v, _) | Binding::Slot(v, ..)) if self.val_owner.contains_key(&v)),
            _ => false,
        }
    }

    /// Track the must-use scalar stored at `v` (named `name`) in the current scope.
    fn oblige_scalar(&mut self, name: &str, v: String, line: usize) {
        let o = self.fresh("res");
        self.scope_res
            .last_mut()
            .unwrap()
            .push((o.clone(), v.clone(), "must_use".into()));
        self.owner_names.insert(o.clone(), name.to_string());
        self.val_owner.insert(v, o.clone());
        self.must.insert(o, (format!("`{name}`"), line));
    }

    /// RFC-0005 S4: after `let name = init;`, a must-use binding is an obligation. `scalar` is
    /// whether `init` was a must-use scalar (decided before the binding could shadow it).
    fn oblige(&mut self, name: &str, scalar: bool, line: usize) {
        if name == "_" {
            return;
        }
        let what = format!("`{name}`");
        match self.lookup(name) {
            Some(Binding::Res {
                owner: Some(o), ty, ..
            }) if must_use(&ty) => {
                self.must.insert(o, (what, line));
            }
            Some(Binding::Value(v, _) | Binding::Slot(v, ..)) if scalar => {
                self.oblige_scalar(name, v, line);
            }
            _ => {}
        }
    }

    fn block(&mut self, stmts: &[Stmt]) -> R<()> {
        self.block_then(stmts, |_, _| Ok(()))
    }

    /// `block`, with `end` called on the block's own scope (its depth in `scope_res`) once its
    /// statements are lowered, before its end-of-scope drops: also when it ends diverged, as
    /// the drops of a `continue` are those of its end.
    fn block_then(&mut self, stmts: &[Stmt], end: impl FnOnce(&mut Self, usize) -> R<()>) -> R<()> {
        if self.cand == Candidate::A {
            self.check_borrows(stmts)?;
        }
        self.push_scope();
        let r = self
            .stmts(stmts)
            .and_then(|_| end(self, self.scope_res.len() - 1));
        let r = match r {
            Ok(()) if !self.diverged => {
                let depth = self.scope_res.len() - 1;
                // The drops keep line 0 (stage 1's IR); `storage.dead` names the block's end.
                self.bk_close_line = stmts.last().map_or(0, bk_stmt_line);
                let r = self.emit_drops(depth, 0);
                self.bk_close_line = 0;
                r
            }
            r => r,
        };
        self.pop_scope();
        r
    }

    /// Lower a loop body. Resources declared outside the loop may not be moved inside it
    /// (the next iteration would use them again).
    fn loop_body(&mut self, body: &[Stmt], line: usize) -> R<()> {
        self.loop_body_then(body, line, |_, _| Ok(()))
    }

    /// `loop_body`, with `end` run on the body's scope as `block_then` does.
    fn loop_body_then(
        &mut self,
        body: &[Stmt],
        line: usize,
        end: impl FnOnce(&mut Self, usize) -> R<()>,
    ) -> R<()> {
        let (outer, before) = (self.open_owners(), self.moved.clone());
        let used_before = self.used.clone();
        self.loop_moves.push((outer.clone(), before.clone()));
        let r = self.block_then(body, end);
        self.loop_moves.pop();
        r?;
        // A body that ends diverged leaves only through `break`/`continue`/`return`, and each
        // `break`/`continue` already checked the loop it leaves (so `break 'outer` may follow a
        // move of something declared between the loops).
        if !self.diverged
            && let Some(o) = outer
                .iter()
                .find(|o| self.moved.contains(*o) && !before.contains(*o))
        {
            return Err(err(
                line,
                format!("`{}` is moved inside a loop", self.owner_names[o]),
            ));
        }
        self.moved = before;
        // The body may run zero times (or leave before a use): uses inside it do not count after.
        self.used = used_before;
        self.diverged = false;
        Ok(())
    }

    /// RFC-0012 10.8 (`for` bodies): the body is a scope, so what it owns at its end is dropped
    /// at the end of every iteration (and at each `continue`), while the loop still holds its
    /// view of the `global var`s in `held`. A destructor that changes one of them would leave the
    /// view stale for the next iteration (ADR-0007 principle 2), as a nested block's drops would
    /// (`acc_stmt`); the borrow check before lowering cannot see the body's own bindings. Under
    /// rule B (RFC-0012 §4.7.3) a destructor that may reach foreign code changes what foreign
    /// code re-entering the program may change (`foreign_call_under_global_borrow`), and one that
    /// an entry the compiler cannot see could make change it is guarded (`rule_b_as`).
    fn for_body_end(&mut self, depth: usize, held: &[String], body: &[Stmt], line: usize) -> R<()> {
        let drops: Vec<(String, String)> = self
            .scope_drops(depth)
            .map(|(o, t)| (o.clone(), t.clone()))
            .collect();
        for (owner, tyname) in drops {
            for g in held {
                let Some(rule) =
                    self.rule_b_as(g, |fx| fx.drop_changes(&tyname, g), body, "for_body_drop")
                else {
                    continue;
                };
                let name = &self.owner_names[&owner];
                let what = if name == "_" {
                    "the value bound by `let _ =`".to_string()
                } else {
                    format!("`{name}`")
                };
                let how = drop_how(rule, g);
                return Err(err(
                    line,
                    format!(
                        "`{g}` is borrowed by this `for` loop for the whole loop, and {what} is a resource dropped at the end of each iteration whose destructor {how} (the loop would go on with a stale view). Fix: iterate `0..n` by index instead, or keep the resource outside the loop"
                    ),
                )
                .with("rule", rule));
            }
        }
        Ok(())
    }

    /// RFC-0009 `for`: a counted loop over an integer range or a view, evaluated once. View
    /// elements are read without `bounds.check` (the counter stays below the length), and so is
    /// `xs[i]` in `for i in a..xs.len()`. `a..=b` tests for the last value before it increments,
    /// so it never overflows at the type's upper limit.
    fn lower_for(
        &mut self,
        var: &str,
        iter: &Expr,
        end: Option<&(Expr, bool)>,
        body: &[Stmt],
        line: usize,
    ) -> R<()> {
        let label = self.pending_label.take();
        let force = FORCE_BOUNDS_CHECKS.with(|f| f.get());
        // The `global var`s the loop's view borrows for the whole loop.
        let mut held: Vec<String> = Vec::new();
        // (counter type, start, end, inclusive, the view (first element, element type, mutable))
        let (t, lo, hi, incl, view, elide) = match end {
            Some((e, incl)) => {
                let (lo, hi, t) = if untyped(iter) && !untyped(e) {
                    let (hi, t) = self.value(e, None)?;
                    (self.typed(iter, &t)?.0, hi, t)
                } else {
                    let (lo, t) = self.value(iter, None)?;
                    (lo, self.typed(e, &t)?.0, t)
                };
                if !matches!(t, Ty::Int { .. }) {
                    return Err(err(line, format!("a range needs integers, found {t:?}")));
                }
                // `a..xs.len()` over a local array or view: `xs[i]` is in bounds (form 2).
                let elide = match &e.kind {
                    ExprKind::Method(r, m, args) if m == "len" && args.is_empty() && !incl => {
                        match &r.kind {
                            ExprKind::Var(n) => self.len_key(n),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                (t, lo, hi, *incl, None, elide)
            }
            None => {
                // `for c in s.chars()` (RFC-0006): the view `s`, stepping one scalar at a time.
                let chars = match &iter.kind {
                    ExprKind::Method(r, m, a)
                        if m == "chars"
                            && a.is_empty()
                            && self.view_kind(r) == Some(VKind::Str) =>
                    {
                        Some(r.as_ref())
                    }
                    _ => None,
                };
                let (inner, form) = match &iter.kind {
                    _ if chars.is_some() => (chars.unwrap(), Some(false)),
                    ExprKind::Inout(x) => (x.as_ref(), Some(false)),
                    ExprKind::MutBorrow(x) => (x.as_ref(), Some(true)),
                    _ if self.is_slice(iter) => (iter, None),
                    _ => {
                        return Err(err(
                            line,
                            "not_iterable: `for` iterates a range (`a..b`, `a..=b`), a view (`&arr`, `&mut arr`, `&arr[a..b]`, a `&[T]` name) or a fixed collection of plain data (`&v`, `&mut v`, `&m` for `FixedVec`, `FixedMap`; a `Vec` or `Map` by position: `for i in 0..v.len()`); use `while` for anything else",
                        ));
                    }
                };
                if self.cand != Candidate::A {
                    return Err(err(
                        line,
                        "`for` over a view needs candidate A (references); iterate `0..n` instead",
                    ));
                }
                let mk = if form == Some(true) {
                    borrowck::Marker::Unique
                } else {
                    borrowck::Marker::Shared
                };
                let (p, et, len, vm, k) = self.view_as(inner, mk, borrowck::Role::Loop, iter)?;
                if k != VKind::Elems && chars.is_none() {
                    return Err(err(
                        line,
                        "not_iterable: iterate text with `s.chars()` (scalar values) or `s.as_bytes()` (bytes)",
                    ));
                }
                let m = form.unwrap_or(vm);
                if m && !vm {
                    return Err(err(
                        line,
                        "cannot borrow this mutably; it is not declared with `var` (or `&mut`)",
                    ));
                }
                if m && self.kernel {
                    return Err(err(
                        line,
                        "`for` over a `&mut` view is not allowed in a kernel yet (kernel aliasing rule, RFC-0009 4.5)",
                    ));
                }
                // The loop holds its borrow for the whole loop (RFC-0009 4.3), of every place
                // its view may come from (a value scope's: each branch's, `view_roots`).
                for r in self.view_roots(inner) {
                    let mut roots = vec![r.to_string()];
                    roots.extend(self.ref_roots.get(r).cloned().unwrap_or_default());
                    held.extend(roots.iter().filter(|r| self.mut_global(r)).cloned());
                    for r in &roots {
                        // RFC-0013 test mode: the IR check decides this loan of a local.
                        if borrowck::old_checker_off() {
                            continue;
                        }
                        let a = body.iter().map(|s| self.acc_stmt(s, r)).max().unwrap_or(0);
                        if (m && a > 0) || a > 1 {
                            return Err(err(
                                line,
                                format!(
                                    "`{r}` is borrowed{} by this `for` loop for the whole loop, so the body may not {} it; iterate `0..n` by index instead",
                                    if m { " with `&mut`" } else { "" },
                                    if m { "use" } else { "change" }
                                ),
                            ));
                        }
                    }
                }
                let zero = self.konst(u32t(), 0, line);
                let view = Some((p, et, m, chars.is_some().then_some(len.clone())));
                (u32t(), zero, len, false, view, None)
            }
        };
        let ctr = self.slot(t.clone(), line);
        self.emit_void(Op::Store(ctr.clone(), lo.clone()), line);
        let go = if incl {
            let g = self.slot(Ty::Bool, line);
            let c = self.emit(Op::Cmp(CmpOp::Le, lo, hi.clone()), line);
            self.emit_void(Op::Store(g.clone(), c), line);
            Some(g)
        } else {
            None
        };
        let (head, bodyl, exit) = (self.new_label(), self.new_label(), self.new_label());
        self.finish(Term::Br(head.clone(), vec![]), line, head.clone());
        let more = match &go {
            Some(g) => self.emit(Op::Load(g.clone()), line),
            None => {
                let iv = self.emit(Op::Load(ctr.clone()), line);
                self.emit(Op::Cmp(CmpOp::Lt, iv, hi.clone()), line)
            }
        };
        self.finish(
            Term::CondBr(more, (bodyl.clone(), vec![]), (exit.clone(), vec![])),
            line,
            bodyl,
        );
        // Step first, so `continue` can go straight to the head. The wrapped value after the
        // last `a..=b` step is never used: `go` is false by then.
        let iv = self.emit(Op::Load(ctr.clone()), line);
        // `chars()`: the counter is a byte offset and steps over one scalar value.
        let scalar = match &view {
            Some((p, _, _, Some(len))) => {
                let args = vec![p.clone(), len.clone(), iv.clone()];
                Some(self.emit(Op::Call("@text.decode".into(), args), line))
            }
            _ => None,
        };
        let one = match &scalar {
            Some(c) => self.emit(Op::Call("@text.width".into(), vec![c.clone()]), line),
            None => self.konst(t.clone(), 1, line),
        };
        let next = self.emit(
            Op::Bin(BinOp::Add, Some(Overflow::Wrap), iv.clone(), one),
            line,
        );
        self.emit_void(Op::Store(ctr, next), line);
        if let Some(g) = &go {
            let more = self.emit(Op::Cmp(CmpOp::Ne, iv.clone(), hi.clone()), line);
            self.emit_void(Op::Store(g.clone(), more), line);
        }
        self.bk_loop_temps.push(self.bk_temps.len());
        self.loops.push((
            head.clone(),
            exit.clone(),
            self.critical_depth,
            self.scope_res.len(),
            label,
        ));
        self.push_scope();
        let b = match view {
            Some((_, _, _, Some(_))) => Binding::Value(scalar.unwrap(), u32t()),
            Some((p, et, m, None)) => {
                // Over memory that holds a function pointer the verifier steps the element
                // pointer only under a `bounds.check` against the length (RFC-0011 4.2, #228):
                // over an array field the check is against its constant length.
                if force || et.has_fnptr() {
                    self.emit_void(Op::BoundsCheck(iv.clone(), hi), line);
                }
                let ep = self.emit(Op::ElemAddr(p, iv), line);
                // Scalars by copy; structs and resources as a borrowed `&T` / `&mut T` place.
                self.bind_ref_ptr(ep, et, m, line)
            }
            None => {
                if let Some(key) = elide {
                    self.elide.insert((iv.clone(), key));
                }
                Binding::Value(iv, t)
            }
        };
        let is_ref = !matches!(b, Binding::Value(..));
        if var != "_" {
            self.bind(var, b);
            if is_ref {
                // An element reference, live for one iteration only.
                self.ref_params.insert(var.to_string());
                self.scoped_refs.last_mut().unwrap().push(var.to_string());
            }
        }
        let r = self.loop_body_then(body, line, |fx: &mut Self, depth| {
            fx.for_body_end(depth, &held, body, line)
        });
        self.pop_scope();
        self.loops.pop();
        self.bk_loop_temps.pop();
        r?;
        self.finish(Term::Br(head, vec![]), line, exit);
        Ok(())
    }

    /// `place op= value` (RFC-0009 C2): the place is evaluated once, then read, then `value`
    /// runs; `op` traps or wraps exactly like the binary operator.
    fn op_assign(&mut self, op: &'static str, target: &Expr, value: &Expr, line: usize) -> R<()> {
        if let ExprKind::Var(n) = &target.kind {
            let atomic = self.lookup(n).is_none() && self.globals.get(n).is_some_and(|g| g.atomic);
            let volatile = matches!(
                self.lookup(n),
                Some(
                    Binding::Value(_, Ty::Ptr { volatile: true, .. })
                        | Binding::Slot(_, Ty::Ptr { volatile: true, .. }, _)
                )
            );
            if atomic || volatile {
                return Err(err(
                    line,
                    format!(
                        "`{op}=` on {} `{n}` would be a read and a separate write; use its explicit methods ({})",
                        if atomic { "atomic" } else { "volatile" },
                        if atomic {
                            "`load()`, `store(v)`"
                        } else {
                            "`read()`, `write(v)`"
                        }
                    ),
                ));
            }
        }
        let bin = |a: Expr| Expr {
            kind: ExprKind::Bin(op, Box::new(a), Box::new(value.clone())),
            line,
            text: Default::default(),
        };
        // Without an index, naming the place again has no effect: reuse plain assignment.
        if !has_index(target) {
            return self.stmt(&Stmt::Assign {
                target: target.clone(),
                value: bin(target.clone()),
                line,
            });
        }
        // Candidate C: hold the object that contains the target, as plain assignment does.
        let holder = match self.class_holder(target) {
            Some(obj) => {
                let (h, ht, _) = self.class_value(obj)?;
                self.inc(&h, line);
                Some((h, class_of(&ht).unwrap()))
            }
            None => None,
        };
        let scalar = |t: &Ty| -> R<()> {
            if !matches!(t, Ty::Int { .. } | Ty::Float { .. } | Ty::Bool) {
                return Err(err(line, format!("`{op}=` cannot be used on {t:?}")));
            }
            Ok(())
        };
        // As for `=`: the right side first, then the place (syntax-v0 section 5), so a call on
        // the right that grows the collection cannot leave the address dangling.
        let rhs = match self.place_ty(target) {
            Some(t) if holder.is_none() => {
                scalar(&t)?;
                let (v, _) = self.typed(value, &t)?;
                // `#rhs` cannot be written in source either.
                self.bind("#rhs", Binding::Value(v, t.clone()));
                Some(Expr {
                    kind: ExprKind::Var("#rhs".into()),
                    line,
                    text: Default::default(),
                })
            }
            _ => {
                self.assign_order(target, value)?;
                None
            }
        };
        self.in_storage = false;
        let (p, t, m) = self.elem_place(target)?;
        // RFC-0007 section 11: the place was computed first, so the right side must not be able
        // to change the collection storage it points into.
        if std::mem::take(&mut self.in_storage) && rhs.is_none() && !self.pure(value) {
            return Err(storage_order(value.line, "right side"));
        }
        if !m {
            return Err(err(
                line,
                "cannot assign here: an array declared with `let` (use `var`) or a shared `&` view",
            ));
        }
        scalar(&t)?;
        let cur = self.emit(Op::Load(p.clone()), line);
        // `#cur` cannot be written in source, so it names the loaded value safely.
        self.bind("#cur", Binding::Value(cur, t.clone()));
        let lhs = Expr {
            kind: ExprKind::Var("#cur".into()),
            line,
            text: Default::default(),
        };
        let (v, _) = self.typed(
            &match rhs {
                Some(r) => Expr {
                    kind: ExprKind::Bin(op, Box::new(lhs), Box::new(r)),
                    line,
                    text: Default::default(),
                },
                None => bin(lhs),
            },
            &t,
        )?;
        self.emit_void(Op::Store(p, v), line);
        if let Some((h, cn)) = holder {
            self.release(h, &cn, line);
        }
        Ok(())
    }

    /// How a function body ends after its drops. A task marks its slot empty and reports that it
    /// is done (`true`).
    fn ret_term(&mut self, r: Option<String>, line: usize) -> Term {
        if self.task.is_none() {
            return Term::Ret(r);
        }
        let z = self.konst(u32t(), 0, line);
        self.emit_void(Op::Store("%task.tag".into(), z), line);
        Term::Ret(Some(
            self.emit(Op::Const(Ty::Bool, ir::Lit::Bool(true)), line),
        ))
    }

    /// Owned resources live right now, in declaration order, as (state field, type name).
    fn live_state(&self) -> Vec<(u32, String)> {
        let cx = self.task.as_ref().unwrap();
        self.scope_res
            .iter()
            .flatten()
            .filter(|(o, ..)| !self.moved.contains(o))
            .map(|(_, slot, t)| (cx.field_of[slot], t.clone()))
            .collect()
    }

    /// `await f(args)` (RFC-0003 a2): `f` is a leaf future, a plain `fn f(w: Waker, …) ->
    /// Option<T>` that returns `None` until it is ready (after arranging for `w` to be woken)
    /// and then `Some(v)`. The arguments are evaluated once into the task state; each poll
    /// calls `f` again, and `None` suspends the task: it records the resume state and returns
    /// `false` (pending). Gives `v`.
    fn lower_await(&mut self, call: &Expr, line: usize) -> R<(String, Ty)> {
        if self.task.is_none() {
            return Err(err(line, "`await` is only allowed inside an `async fn`"));
        }
        let place = if self.in_value > 0 {
            Some(
                "a branch of an `if` or `match` expression (RFC-0012 4.3); bind the awaited value with `let` before it",
            )
        } else if self.in_match > 0 {
            Some("a `match` arm")
        } else if self.in_for > 0 {
            Some("a `for` loop (use `while`)")
        } else if self.critical_depth > 0 {
            Some("a `critical` block")
        } else if self.unsafe_depth > 0 {
            Some("an `unsafe` block")
        } else {
            None
        };
        if let Some(p) = place {
            return Err(err(
                line,
                format!("`await` cannot be inside {p} in this slice"),
            ));
        }
        let leaf_msg = "`await` takes a call of a leaf future: `fn f(w: Waker, …) -> Option<T>` with plain-value parameters and a scalar `T` (awaiting another `async fn` is not in this slice)";
        let ExprKind::Call(f, args) = &call.kind else {
            return Err(err(line, leaf_msg));
        };
        let sig = self
            .sigs
            .get(f)
            .ok_or_else(|| err(line, format!("unknown function `{f}`")))?;
        let payload = match &sig.ret {
            Ty::Struct(n, fs) if n.starts_with("Option<") && fs.len() == 2 => fs[1].clone(),
            _ => return Err(err(line, leaf_msg)),
        };
        let ok = !sig.ext
            && matches!(sig.params.first(), Some(PSig { pty: PTy::Res(t), .. }) if *t == waker_ty())
            && sig.params[1..]
                .iter()
                .all(|p| matches!(p.pty, PTy::Val(_)) && !p.by_ref)
            && !matches!(payload, Ty::Struct(..) | Ty::Array(..) | Ty::Ptr { .. });
        if !ok {
            return Err(err(line, leaf_msg));
        }
        if sig.params.len() != args.len() + 1 {
            return Err(err(
                line,
                format!(
                    "`{f}` takes {} argument(s) after its waker, got {}",
                    sig.params.len() - 1,
                    args.len()
                ),
            ));
        }
        let (ptys, ret) = (sig.params[1..].to_vec(), sig.ret.clone());
        let mut kept = Vec::new();
        for (a, p) in args.iter().zip(&ptys) {
            let PTy::Val(t) = &p.pty else { unreachable!() };
            let (v, t) = self.typed(a, t)?;
            let s = self.slot(t.clone(), line);
            self.emit_void(Op::Store(s.clone(), v), line);
            kept.push(s);
        }
        // Poll: the straight-line path and the resume path of this state both start here.
        let poll = self.new_label();
        self.finish(Term::Br(poll.clone(), vec![]), line, poll.clone());
        let live = self.live_state();
        let cx = self.task.as_mut().unwrap();
        cx.states.push((poll, live));
        let tag = cx.states.len() as i128;
        let out = self.fresh("%s");
        self.entry_allocs.push(Inst {
            dest: Some(out.clone()),
            op: Op::StackAlloc(ret),
            line,
        });
        let mut vals = vec!["%task.w".to_string()];
        for k in kept {
            vals.push(self.emit(Op::Load(k), line));
        }
        vals.push(out.clone());
        self.emit_void(Op::Call(format!("@{f}"), vals), line);
        let tp = self.emit(Op::FieldAddr(out.clone(), 0), line);
        let tv = self.emit(Op::Load(tp), line);
        let some = self.konst(u32t(), 0, line);
        let is_some = self.emit(Op::Cmp(ir::CmpOp::Eq, tv, some), line);
        let (ready, pending) = (self.new_label(), self.new_label());
        self.finish(
            Term::CondBr(is_some, (ready.clone(), vec![]), (pending.clone(), vec![])),
            line,
            pending,
        );
        let k = self.konst(u32t(), tag, line);
        self.emit_void(Op::Store("%task.tag".into(), k), line);
        let no = self.emit(Op::Const(Ty::Bool, ir::Lit::Bool(false)), line);
        // RFC-0013 §4.3: the poll returns `Pending` here; the task resumes at `poll`.
        let resume = self.task.as_ref().unwrap().states.last().unwrap().0.clone();
        let text = format!("await {f}(…)");
        if self
            .bk_mark(
                borrowck::Marker::Suspend,
                None,
                borrowck::Role::Await,
                text,
                line,
            )
            .is_none()
            && let Some(site) = self.bk_sites.last_mut()
            && site.marker == borrowck::Marker::Suspend
            && site.resume.is_none()
        {
            site.resume = Some(resume);
        }
        self.finish(Term::Ret(Some(no)), line, ready);
        let vp = self.emit(Op::FieldAddr(out, 1), line);
        Ok((self.emit(Op::Load(vp), line), payload))
    }

    fn stmts(&mut self, stmts: &[Stmt]) -> R<()> {
        for s in stmts {
            self.stmt(s)?;
        }
        Ok(())
    }

    fn stmt(&mut self, s: &Stmt) -> R<()> {
        let mark = self.bk_temps.len();
        let r = self.stmt_body(s);
        if r.is_ok() {
            let line = match bk_stmt_line(s) {
                0 => self.insts.last().map_or(0, |i| i.line),
                l => l,
            };
            self.bk_stmt_end(mark, matches!(s, Stmt::Let { .. }), line);
        } else {
            self.bk_temps.truncate(mark);
        }
        r
    }

    fn stmt_body(&mut self, s: &Stmt) -> R<()> {
        // RFC-0005 S4: names this statement reads are used (nested blocks mark their own).
        match s {
            Stmt::Let { init: e, .. }
            | Stmt::Expr(e)
            | Stmt::Tail(e)
            | Stmt::Return(Some(e), _)
            | Stmt::If { cond: e, .. }
            | Stmt::While { cond: e, .. } => self.mark_used(e),
            // Matching counts as a use, by value or by reference.
            Stmt::Match { scrut, .. } => match &scrut.kind {
                ExprKind::Inout(x) | ExprKind::MutBorrow(x) => self.mark_used(x),
                _ => self.mark_used(scrut),
            },
            // `p op= v` reads `p` as well as `v`.
            Stmt::OpAssign { target, value, .. } => {
                self.mark_used(target);
                self.mark_used(value);
            }
            Stmt::For { iter, end, .. } => {
                self.mark_used(iter);
                if let Some((e, _)) = end {
                    self.mark_used(e);
                }
            }
            // Writing a place is not a use of it.
            Stmt::Assign { target, value, .. } => {
                self.mark_used(value);
                let mut names = Vec::new();
                self.index_names(target, &mut names);
                for n in names {
                    self.mark_used(&Expr {
                        kind: ExprKind::Var(n),
                        line: target.line,
                        text: Default::default(),
                    });
                }
            }
            _ => {}
        }
        if let Stmt::Assign {
            target:
                t @ Expr {
                    kind: ExprKind::Field(..) | ExprKind::Index(..) | ExprKind::Deref(..),
                    ..
                },
            line,
            ..
        } = s
            && self.field_type(t).is_some_and(|t| must_use(&t))
        {
            return Err(err(
                *line,
                "cannot assign over a `Result` part in v0: the old value would be dropped unused (RFC-0005 S4)",
            ));
        }
        if let Stmt::Expr(e) | Stmt::Tail(e) = s
            && let Some(what) = self.expr_must_use(e)
        {
            return Err(unused(e.line, &what));
        }
        // Overwriting an unused must-use value drops it unused; the new value is not used yet.
        if let Stmt::Assign {
            target: Expr {
                kind: ExprKind::Var(t),
                ..
            },
            line,
            ..
        } = s
        {
            let o = match self.lookup(t) {
                Some(Binding::Res { owner: Some(o), .. }) => Some(o),
                Some(Binding::Slot(v, ..)) => self.val_owner.get(&v).cloned(),
                _ => None,
            };
            if let Some(o) = o
                && let Some((what, _)) = self.must.get(&o)
            {
                if !self.used.contains(&o) {
                    return Err(unused(*line, what));
                }
                self.stmt_inner(s)?;
                self.used.remove(&o);
                return Ok(());
            }
            // A must-use scalar copied into a plain `var` carries its obligation along.
            if let (Some(Binding::Slot(v, ..)), Stmt::Assign { value, .. }) = (self.lookup(t), s)
                && self.scalar_must_use(value)
            {
                self.stmt_inner(s)?;
                self.oblige_scalar(t, v, *line);
                return Ok(());
            }
        }
        let scalar = matches!(s, Stmt::Let { init, .. } if self.scalar_must_use(init));
        // RFC-0012 4.5 (pass 3, F2): no temporary holds a view or reference in stage 2.
        let temp = match s {
            Stmt::Let {
                name, init, line, ..
            } if super::temps::is_temp(name) => {
                if let Some(t) = self.chk_ty(init).filter(holds_ref) {
                    return Err(temp_holds_view(name, Some(&t), *line));
                }
                Some((name, *line))
            }
            _ => None,
        };
        let outer = std::mem::replace(&mut self.stmt_moved, self.moved.clone());
        let owned = std::mem::replace(&mut self.stmt_owned, false);
        let r = self.stmt_inner(s);
        self.stmt_moved = outer;
        self.stmt_owned = owned;
        r?;
        if let Some((name, line)) = temp {
            let ty = match self.lookup(name) {
                Some(Binding::Slice(..)) => return Err(temp_holds_view(name, None, line)),
                Some(
                    Binding::Res { ty, .. }
                    | Binding::Slot(_, ty, _)
                    | Binding::Value(_, ty)
                    | Binding::Class { ty, .. },
                ) => Some(ty),
                None => None,
            };
            if self.ref_params.contains(name) || ty.as_ref().is_some_and(holds_ref) {
                return Err(temp_holds_view(name, ty.as_ref(), line));
            }
        }
        if let Stmt::Let { name, line, .. } = s {
            self.oblige(name, scalar, *line);
        }
        Ok(())
    }

    fn stmt_inner(&mut self, s: &Stmt) -> R<()> {
        match s {
            // An `Option` field of a `#[layout(c)]` struct is copied out or written whole,
            // converting between the C layout and Onuri's (RFC-0011 4.1).
            Stmt::Let {
                mutable,
                name,
                ty,
                init,
                line,
            } if matches!(
                self.c_field_of(init),
                Some(boundary::CField::OptFn(_) | boundary::CField::OptRef)
            ) =>
            {
                let want = ty.as_ref().map(|t| ir_ty(t, *line)).transpose()?;
                let (slot, t) = self.c_option_read(init, want.as_ref())?;
                let b = self.own(name, &slot, &t, *mutable);
                self.bind(name, b);
            }
            Stmt::Assign { target, value, .. }
                if matches!(
                    self.c_field_of(target),
                    Some(boundary::CField::OptFn(_) | boundary::CField::OptRef)
                ) =>
            {
                let k = self.c_field_of(target).unwrap();
                self.c_option_assign(target, &k, value)?;
            }
            Stmt::Let {
                mutable,
                name,
                ty,
                init,
                line,
            } if matches!(init.kind, ExprKind::Await(_)) => {
                let ExprKind::Await(call) = &init.kind else {
                    unreachable!()
                };
                let (v, t) = self.lower_await(call, *line)?;
                if let Some(want) = ty
                    && ir_ty(want, *line)? != t
                {
                    return Err(err(
                        *line,
                        format!("expected {:?}, found {t:?}", ir_ty(want, *line)?),
                    ));
                }
                let slot = self.slot(t.clone(), *line);
                self.emit_void(Op::Store(slot.clone(), v), *line);
                self.bind(name, Binding::Slot(slot, t, *mutable));
            }
            Stmt::Let {
                mutable,
                name,
                ty,
                init,
                line,
            } => {
                // `let t: &str = …` (RFC-0006): the annotation must match the view's kind (S7).
                let mut view_ty = false;
                if self.cand == Candidate::A
                    && let Some(TyExpr::Ref(false, inner)) = ty
                    && let Some((et, k)) = view_target(inner, *line)?
                {
                    let found = self.view_kind(init).unwrap_or(VKind::Elems);
                    if found != k || !self.is_ref_init(init) {
                        return Err(view_mismatch(*line, &et, k, &u8t(), found));
                    }
                    view_ty = true;
                }
                if self.cand == Candidate::A && self.is_ref_init(init) {
                    if *mutable {
                        return Err(err(*line, "bind references with `let`, not `var`"));
                    }
                    if ty.is_some() && !view_ty {
                        return Err(err(
                            *line,
                            "leave out the type of a reference binding in v0",
                        ));
                    }
                    let b = self.ref_binding(init)?;
                    self.bind(name, b);
                    self.ref_params.insert(name.clone());
                    self.scoped_refs.last_mut().unwrap().push(name.clone());
                    return Ok(());
                }
                let want = ty.as_ref().map(|t| ir_ty(t, *line)).transpose()?;
                if let Some(cname) = self.class_type_of(init) {
                    if want
                        .as_ref()
                        .is_some_and(|w| class_of(w).as_deref() != Some(cname.as_str()))
                    {
                        return Err(err(
                            *line,
                            format!("expected {:?}, found class `{cname}`", want.unwrap()),
                        ));
                    }
                    let (p, t, owned) = self.class_value(init)?;
                    if !owned {
                        self.inc(&p, *line);
                    }
                    let slot = self.slot(t.clone(), *line);
                    self.emit_void(Op::Store(slot.clone(), p), *line);
                    let owner = self.fresh("res");
                    self.scope_res.last_mut().unwrap().push((
                        owner.clone(),
                        slot.clone(),
                        format!("class:{cname}"),
                    ));
                    self.owner_names.insert(owner, name.clone());
                    self.bind(
                        name,
                        Binding::Class {
                            slot,
                            ty: t,
                            mutable: *mutable,
                        },
                    );
                    return Ok(());
                }
                // A struct, enum or resource value built or copied into a new slot.
                let agg = self.let_agg(init, want.as_ref(), name, *line)?;
                if let Some(rt) = agg {
                    if *mutable && holds_view(&rt) && variants_of(&rt).is_some() {
                        return Err(err(
                            *line,
                            "an `Option`/`Result` holding a view is bound with `let` in v0, not `var`",
                        ));
                    }
                    if want.as_ref().is_some_and(|w| *w != rt) {
                        return Err(err(
                            *line,
                            format!("expected {:?}, found {rt:?}", want.unwrap()),
                        ));
                    }
                    let slot = self.slot(rt.clone(), *line);
                    self.move_into(&slot, init, &rt)?;
                    let b = self.own(name, &slot, &rt, *mutable);
                    self.bind(name, b);
                    return Ok(());
                }
                if let ExprKind::Var(src) = &init.kind
                    && let Some(Binding::Res {
                        slot,
                        ty: rt,
                        owner,
                        ..
                    }) = self.lookup(src)
                {
                    self.live(src, &owner, *line)?;
                    if want.as_ref().is_some_and(|w| *w != rt) {
                        return Err(err(
                            *line,
                            format!("expected {:?}, found {rt:?}", want.unwrap()),
                        ));
                    }
                    let Some(o) = owner else {
                        return Err(err(
                            *line,
                            format!("cannot move `{src}`: it is lent to this function, not owned"),
                        ));
                    };
                    self.moved.insert(o);
                    self.bk_move(&slot, borrowck::Role::MoveValue, src.clone(), *line);
                    let b = self.own(name, &slot, &rt, *mutable);
                    self.bind(name, b);
                    return Ok(());
                }
                // A whole array read before a temporary that may change it (#149): the part is
                // bound early as a copy, as a by-value array argument would copy it there.
                if super::temps::is_early(name)
                    && let ExprKind::Var(src) = &init.kind
                    && let Some(Binding::Slot(from, at @ Ty::Array(..), _)) = self.lookup(src)
                {
                    let slot = self.slot(at.clone(), *line);
                    self.copy_val(&slot, &from, &at, *line);
                    self.bind(name, Binding::Slot(slot, at, false));
                    return Ok(());
                }
                if let ExprKind::Bytes(bs) = &init.kind {
                    let (slot, at) = self.bytes_array(bs, *line);
                    if want.as_ref().is_some_and(|w| *w != at) {
                        return Err(err(
                            *line,
                            format!("expected {:?}, found {at:?}", want.unwrap()),
                        ));
                    }
                    self.bind(name, Binding::Slot(slot, at, *mutable));
                    return Ok(());
                }
                if let ExprKind::ArrayList(es) = &init.kind {
                    // RFC-0012 4.2: the written type, else the first element whose type is
                    // known (an untyped literal defaults as in `let`).
                    let at = match &want {
                        Some(w) => w.clone(),
                        None => {
                            let first = es.iter().find(|x| !untyped(x)).unwrap_or(&es[0]);
                            let et = match &first.kind {
                                // All untyped: the default of a literal, as for `let`.
                                _ if untyped(first) => {
                                    if has_float(first) {
                                        Ty::Float { bits: 64 }
                                    } else {
                                        Ty::Int {
                                            signed: true,
                                            bits: 32,
                                        }
                                    }
                                }
                                ExprKind::Float(_, _, Some(sfx)) => crate::parse::ty(sfx, *line)
                                    .map_err(|_| err(*line, format!("bad suffix `{sfx}`")))?,
                                _ => self.chk_ty(first).ok_or_else(|| {
                                    err(
                                        *line,
                                        format!("write the type of `{name}`: `let {name}: [T; N] = [...]`"),
                                    )
                                })?,
                            };
                            if matches!(first.kind, ExprKind::Str(_)) || view_field(&et).is_some() {
                                return Err(const_of_views(
                                    *line,
                                    "an array element may not be a reference or view: `[\"a\", \"b\"]` is only a `const` initializer",
                                ));
                            }
                            Ty::Array(Box::new(et), es.len() as u64)
                        }
                    };
                    let Ty::Array(et, n) = &at else {
                        return Err(err(
                            *line,
                            format!("expected {}, found an array literal", ty_name(&at)),
                        ));
                    };
                    fits_target(&at, *line)?;
                    let slot = self.slot(at.clone(), *line);
                    self.fill_list(&slot, es, et, *n, *line)?;
                    self.bind(name, Binding::Slot(slot, at, *mutable));
                    return Ok(());
                }
                if let ExprKind::ArrayRepeat(..) = &init.kind {
                    // Peel nested `[[e; M]; N]` down to the scalar `e` and its dimensions.
                    let (mut scalar, mut dims) = (init, Vec::new());
                    while let ExprKind::ArrayRepeat(inner, n) = &scalar.kind {
                        dims.push(*n);
                        scalar = inner;
                    }
                    let mut want_elem = want.clone();
                    for _ in &dims {
                        want_elem = match want_elem {
                            Some(Ty::Array(e, _)) => Some(*e),
                            _ => None,
                        };
                    }
                    let (v, et) = self.value(scalar, want_elem.as_ref())?;
                    if class_of(&et).is_some() {
                        return Err(err(
                            *line,
                            "arrays of class objects are not supported in v0",
                        ));
                    }
                    let at = dims
                        .iter()
                        .rev()
                        .fold(et, |t, n| Ty::Array(Box::new(t), *n));
                    fits_target(&at, *line)?;
                    if let Some(w) = &want
                        && *w != at
                    {
                        return Err(err(*line, format!("expected {w:?}, found {at:?}")));
                    }
                    let slot = self.slot(at.clone(), *line);
                    // Pointer to the first scalar, then fill every scalar slot in order.
                    let u32t = Ty::Int {
                        signed: false,
                        bits: 32,
                    };
                    let mut p = slot.clone();
                    for _ in 1..dims.len() {
                        let z = self.konst(u32t.clone(), 0, *line);
                        p = self.emit(Op::ElemAddr(p, z), *line);
                    }
                    self.fill(&p, &v, dims.iter().product(), *line);
                    self.bind(name, Binding::Slot(slot, at, *mutable));
                    return Ok(());
                }
                let (v, t) = match &want {
                    Some(w) => self.typed(init, w)?,
                    None => self.value(init, None)?,
                };
                if *mutable || self.task.is_some() {
                    // In an `async fn` every binding lives in the task state.
                    let slot = self.slot(t.clone(), *line);
                    self.emit_void(Op::Store(slot.clone(), v), *line);
                    self.bind(name, Binding::Slot(slot, t, *mutable));
                } else {
                    self.bind(name, Binding::Value(v, t));
                }
            }
            Stmt::Assign {
                target:
                    place @ Expr {
                        kind: ExprKind::Index(..) | ExprKind::Field(..) | ExprKind::Deref(..),
                        ..
                    },
                value,
                line,
            } => {
                // Candidate C: hold a share of the class object that contains the target, so a call
                // on the right cannot free it between computing the address and storing.
                let holder = match self.class_holder(place) {
                    Some(obj) => {
                        let (h, ht, _) = self.class_value(obj)?;
                        self.inc(&h, *line);
                        Some((h, class_of(&ht).unwrap()))
                    }
                    None => None,
                };
                let not_assignable = |t: &Ty| -> R<()> {
                    if holds_view(t) && variants_of(t).is_some() {
                        return Err(err(
                            *line,
                            "v0 does not assign over a value holding a view; bind a new one with `let`",
                        ));
                    }
                    if matches!(t, Ty::Struct(..)) && !is_copy(t) && class_of(t).is_none() {
                        return Err(err(
                            *line,
                            format!(
                                "cannot assign over this {}: its type owns a resource, so the old value needs a drop, and v0 never assigns over such a value; assign its plain fields instead",
                                ty_name(t)
                            ),
                        ));
                    }
                    Ok(())
                };
                // Evaluation order (syntax-v0 section 5, Rust's order): the right side first, then
                // the place. A call on the right may grow the collection the place points into,
                // so the place's address must be computed after it.
                // Candidate C places inside a class object keep v0's order (place first): the
                // object is held above and never moves, and the store lands in it.
                let pre = match self.place_ty(place) {
                    Some(t) if class_of(&t).is_none() && holder.is_none() => {
                        not_assignable(&t)?;
                        let v = if matches!(t, Ty::Struct(..)) {
                            let tmp = self.slot(t.clone(), value.line);
                            self.move_into(&tmp, value, &t)?;
                            tmp
                        } else {
                            self.typed(value, &t)?.0
                        };
                        Some((v, t))
                    }
                    _ => {
                        self.assign_order(place, value)?;
                        None
                    }
                };
                self.in_storage = false;
                let (p, t, m) = self.elem_place(place)?;
                // A stored view assigned over: the borrow check follows views only where a holder
                // is bound with `let`, so a view copied in here from anything but the same holder
                // (a by-value or `&` parameter, a local, another holder) could outlive what it
                // borrows, e.g. through a `&mut` parameter into the caller's frame (ADR-0007
                // principle 2).
                // RFC-0013 test mode: the IR check's escape rule (§5.7) decides; this rule
                // stays in every shipping phase (§8.3.2).
                if view_field(&t).is_some()
                    && !borrowck::old_checker_off()
                    && !same_holder(place, value)
                    && !self.view_of_caller(place, value, &t)
                {
                    return Err(err(
                        *line,
                        "v0 assigns a stored view only from another view field of the same holder (`r.a = r.b`): a view from elsewhere (a parameter, a local, another holder) may not outlive what it borrows; build a new holder with `let` instead",
                    )
                    .with("rule", "view_store_escape"));
                }
                // RFC-0007 section 11: as for `op=` above.
                if std::mem::take(&mut self.in_storage) && pre.is_none() && !self.pure(value) {
                    return Err(storage_order(value.line, "right side"));
                }
                if !m {
                    return Err(err(
                        *line,
                        "cannot assign here: an array declared with `let` (use `var`) or a shared `&` view",
                    ));
                }
                not_assignable(&t)?;
                if let Some((v, pt)) = pre {
                    if pt != t {
                        return Err(err(*line, format!("expected {pt:?}, found {t:?}")));
                    }
                    if matches!(t, Ty::Struct(..)) {
                        let k = self.konst(u32t(), crate::interp::slots(&t) as i128, *line);
                        self.emit_void(Op::CopyBytes(p, v, k), *line);
                    } else {
                        self.emit_void(Op::Store(p, v), *line);
                    }
                } else if let Some(cname) = class_of(&t) {
                    // The new share is taken before the old one is released (`assign_class`).
                    self.assign_class(&p, &cname, value, *line)?;
                } else if matches!(t, Ty::Struct(..)) {
                    self.copy_assign(&p, value, &t)?;
                } else {
                    let (v, _) = self.typed(value, &t)?;
                    self.emit_void(Op::Store(p, v), *line);
                }
                if let Some((h, cn)) = holder {
                    self.release(h, &cn, *line);
                }
            }
            Stmt::Assign {
                target:
                    Expr {
                        kind: ExprKind::Var(target),
                        ..
                    },
                value,
                line,
            } => match self.lookup(target) {
                Some(Binding::Slot(_, Ty::Array(..), _)) => {
                    return Err(err(
                        *line,
                        format!("cannot assign a whole array to `{target}`"),
                    ));
                }
                Some(Binding::Slot(..))
                    if self.cand == Candidate::A && self.ref_params.contains(target) =>
                {
                    return Err(err(
                        *line,
                        format!("`{target}` is a reference; write through it with `*{target} = …`"),
                    ));
                }
                Some(Binding::Slot(slot, t, true)) => {
                    let (v, _) = self.typed(value, &t)?;
                    self.emit_void(Op::Store(slot, v), *line);
                }
                Some(Binding::Class { slot, ty, mutable }) => {
                    if !mutable {
                        return Err(err(
                            *line,
                            format!("cannot assign to `{target}`; declare it with `var`"),
                        ));
                    }
                    let cname = class_of(&ty).unwrap();
                    self.assign_class(&slot, &cname, value, *line)?;
                }
                Some(Binding::Res {
                    slot,
                    ty,
                    mutable: true,
                    ..
                }) if is_copy(&ty) && !self.ref_params.contains(target) => {
                    self.copy_assign(&slot, value, &ty)?;
                }
                Some(Binding::Res { .. }) => {
                    return Err(err(
                        *line,
                        format!(
                            "cannot assign a resource to `{target}`; bind a new name with `let`"
                        ),
                    ));
                }
                Some(Binding::Slot(_, _, false)) | Some(Binding::Slice(..)) => {
                    return Err(err(*line, format!("cannot assign to `{target}`")));
                }
                Some(Binding::Value(..)) => {
                    return Err(err(
                        *line,
                        format!("cannot assign to `{target}`; declare it with `var`"),
                    ));
                }
                None => {
                    let g = self
                        .globals
                        .get(target)
                        .ok_or_else(|| err(*line, format!("unknown name `{target}`")))?;
                    if g.atomic {
                        return Err(err(
                            *line,
                            format!("`{target}` is atomic; write it with `{target}.store(v)`"),
                        ));
                    }
                    if !g.mutable {
                        return Err(err(
                            *line,
                            format!(
                                "cannot assign to global `{target}`; declare it with `global var`"
                            ),
                        ));
                    }
                    let t = g.ty.clone();
                    if let Ty::Struct(tn, _) = &t {
                        // The old value is dropped in place, by drop glue that walks it with
                        // the length it read first: a destructor that changes `target` (by
                        // name, or through foreign code re-entering the program) would have
                        // elements dropped twice or never, and one that reads it sees the
                        // elements already dropped. The assignment's drop is a borrow of the
                        // global across the destructor's call (rule B, RFC-0012 §4.7.3;
                        // ADR-0040, #187).
                        if resource(tn).is_some_and(|i| i.glue.is_some()) {
                            // The drop is on the assignment's own line: that is the call an
                            // entry the compiler cannot see is guarded around.
                            let part = [Stmt::Expr(Expr {
                                kind: ExprKind::Var(target.clone()),
                                line: *line,
                                text: Default::default(),
                            })];
                            let (g, at) = (target.clone(), *line);
                            if let Some(rule) = self.rule_b_as(
                                &g,
                                |fx| fx.drop_of_level(&t, &g) > 0,
                                &part,
                                "global_reentrant_drop",
                            ) {
                                return Err(global_assign_drop(&g, rule, at));
                            }
                        }
                        // A global `Vec`, `Map` or struct: the new value is built first, then the
                        // old one is dropped in place and replaced (RFC-0012 §4.7.1).
                        let tmp = self.slot(t.clone(), *line);
                        self.move_into(&tmp, value, &t)?;
                        let p = self.emit(Op::GlobalAddr(format!("@{target}")), *line);
                        if let Some(g) = resource(tn).and_then(|i| i.glue) {
                            self.emit_void(Op::Call(g, vec![p.clone()]), *line);
                        }
                        let k = self.konst(u32t(), crate::interp::slots(&t) as i128, *line);
                        self.emit_void(Op::CopyBytes(p, tmp, k), *line);
                        return Ok(());
                    }
                    let (v, _) = self.typed(value, &t)?;
                    let p = self.emit(Op::GlobalAddr(format!("@{target}")), *line);
                    self.emit_void(Op::Store(p, v), *line);
                }
            },
            Stmt::Assign { line, .. } => {
                return Err(err(*line, "can only assign to a name or `a[i]`"));
            }
            Stmt::Expr(Expr {
                kind: ExprKind::Await(call),
                line,
                ..
            }) => {
                self.lower_await(call, *line)?;
            }
            Stmt::Expr(e) => {
                self.expr(e, None)?;
            }
            // RFC-0012 4.3 (ADR-0012 step 3 review): a tail or `P => e,` arm in statement
            // position gives nothing, so its value must be `()`; a dropped value is a mistake.
            Stmt::Tail(e) => {
                let (_, t) = match &e.kind {
                    // An awaited tail gives the leaf future's payload.
                    ExprKind::Await(call) => {
                        let (v, t) = self.lower_await(call, e.line)?;
                        (Some(v), t)
                    }
                    _ => self.expr(e, None)?,
                };
                if t != Ty::Unit && !self.diverged {
                    return Err(err(
                        e.line,
                        format!(
                            "this gives a `{}`, but it ends a block whose value is not used (an `if`/`match`/block used as a statement, or a function that returns nothing), so the value would be dropped",
                            ty_name(&t)
                        ),
                    )
                    .with("rule", "discarded_value")
                    .with(
                        "fix",
                        "use it, or write `P => { f(); }` / end the block with `f();` to drop it, or `let _ = f();` to drop it explicitly",
                    ));
                }
            }
            Stmt::If { cond, then, els } => {
                let (c, _) = self.typed(cond, &Ty::Bool)?;
                let (t, e, end) = (self.new_label(), self.new_label(), self.new_label());
                self.finish(
                    Term::CondBr(c, (t.clone(), vec![]), (e.clone(), vec![])),
                    cond.line,
                    t,
                );
                let (outer, before) = (self.open_owners(), self.moved.clone());
                let used_before = self.used.clone();
                self.block(then)?;
                let (moved_t, div_t) = (std::mem::replace(&mut self.moved, before), self.diverged);
                let used_t = std::mem::replace(&mut self.used, used_before);
                self.diverged = false;
                self.finish(Term::Br(end.clone(), vec![]), cond.line, e);
                self.block(els)?;
                let (moved_e, div_e) = (std::mem::take(&mut self.moved), self.diverged);
                let used_e = std::mem::take(&mut self.used);
                self.finish(Term::Br(end.clone(), vec![]), cond.line, end);
                // RFC-0005 S4: used after the `if` only if used on every path that goes on.
                self.used = match (div_t, div_e) {
                    (true, _) => used_e,
                    (false, true) => used_t,
                    (false, false) => used_t.intersection(&used_e).cloned().collect(),
                };
                // Join: a branch that left early does not constrain the other.
                self.moved = match (div_t, div_e) {
                    (true, _) => moved_e,
                    (false, true) => moved_t,
                    (false, false) => {
                        let differ = outer
                            .iter()
                            .find(|o| moved_t.contains(*o) != moved_e.contains(*o));
                        if let Some(o) = differ {
                            return Err(err(
                                cond.line,
                                format!(
                                    "`{}` is moved in only one branch; move it in both or in neither",
                                    self.owner_names[o]
                                ),
                            ));
                        }
                        moved_t
                    }
                };
                self.diverged = div_t && div_e;
            }
            Stmt::While { cond, body } => {
                let label = self.pending_label.take();
                let (head, bodyl, exit) = (self.new_label(), self.new_label(), self.new_label());
                self.finish(Term::Br(head.clone(), vec![]), cond.line, head.clone());
                let before = self.moved.clone();
                let (c, _) = self.typed(cond, &Ty::Bool)?;
                if self.moved != before {
                    return Err(err(
                        cond.line,
                        "a resource cannot be moved in a loop condition (it runs every iteration)",
                    ));
                }
                self.finish(
                    Term::CondBr(c, (bodyl.clone(), vec![]), (exit.clone(), vec![])),
                    cond.line,
                    bodyl,
                );
                self.bk_loop_temps.push(self.bk_temps.len());
                self.loops.push((
                    head.clone(),
                    exit.clone(),
                    self.critical_depth,
                    self.scope_res.len(),
                    label,
                ));
                self.loop_body(body, cond.line)?;
                self.loops.pop();
                self.bk_loop_temps.pop();
                self.finish(Term::Br(head, vec![]), cond.line, exit);
            }
            Stmt::Loop(body, line) => {
                let label = self.pending_label.take();
                let (head, exit) = (self.new_label(), self.new_label());
                self.finish(Term::Br(head.clone(), vec![]), *line, head.clone());
                self.bk_loop_temps.push(self.bk_temps.len());
                self.loops.push((
                    head.clone(),
                    exit.clone(),
                    self.critical_depth,
                    self.scope_res.len(),
                    label,
                ));
                self.loop_body(body, *line)?;
                self.loops.pop();
                self.bk_loop_temps.pop();
                self.finish(Term::Br(head, vec![]), *line, exit);
            }
            Stmt::For {
                var,
                iter,
                end,
                body,
                line,
            } => {
                // The range end and the view are SSA values, so they would not survive a
                // suspension: no `await` in a `for` body in this slice.
                self.in_for += 1;
                let r = self.lower_for(var, iter, end.as_ref(), body, *line);
                self.in_for -= 1;
                r?
            }
            Stmt::Labeled(l, inner) => {
                if self.loops.iter().any(|lp| lp.4.as_ref() == Some(l)) {
                    return Err(err(
                        s_line(inner),
                        format!("label `'{l}` is already used by an enclosing loop"),
                    ));
                }
                self.pending_label = Some(l.clone());
                self.stmt(inner)?;
            }
            Stmt::OpAssign {
                op,
                target,
                value,
                line,
            } => self.op_assign(op, target, value, *line)?,
            Stmt::Break(label, line) | Stmt::Continue(label, line) => {
                let k = match label {
                    None => self.loops.len().checked_sub(1),
                    Some(l) => self.loops.iter().rposition(|lp| lp.4.as_ref() == Some(l)),
                };
                let Some(k) = k else {
                    return Err(err(
                        *line,
                        match label {
                            None => "`break`/`continue` outside a loop".to_string(),
                            Some(l) => format!("no enclosing loop is labeled `'{l}`"),
                        },
                    ));
                };
                let (head, exit, depth, scope_depth, _) = self.loops[k].clone();
                if depth != self.critical_depth {
                    return Err(err(
                        *line,
                        "`break`/`continue` cannot leave a `critical` block",
                    ));
                }
                // Leaving the body early must not hide a move of a resource from outside the loop.
                if let Some((outer, before)) = self.loop_moves.get(k)
                    && let Some(o) = outer
                        .iter()
                        .find(|o| self.moved.contains(*o) && !before.contains(*o))
                {
                    return Err(err(
                        *line,
                        format!("`{}` is moved inside a loop", self.owner_names[o]),
                    ));
                }
                let to = if matches!(s, Stmt::Break(..)) {
                    exit
                } else {
                    head
                };
                self.emit_drops(scope_depth, *line)?;
                let from = self.bk_loop_temps.get(k).copied().unwrap_or(0);
                self.bk_exit(from, *line);
                let dead = self.new_label();
                self.finish(Term::Br(to, vec![]), *line, dead);
                self.diverged = true;
            }
            Stmt::Return(v, line) => {
                if self.critical_depth > 0 {
                    return Err(err(*line, "`return` cannot leave a `critical` block"));
                }
                if self.c_ptr_result
                    && self.unsafe_depth == 0
                    && !matches!(
                        v,
                        Some(Expr {
                            kind: ExprKind::UnsafeBlock(..),
                            ..
                        })
                    )
                {
                    return Err(err(
                        *line,
                        "this export's C result is pointer-sized, and C may use it as a pointer or handle: produce it inside `unsafe` (`return unsafe { … };`, RFC-0014)",
                    ));
                }
                // A path that returns ends here: its moves must not count for the code after it.
                let moved_before = self.moved.clone();
                if let Some(e) = v
                    && self.ret_ref.is_some()
                    && matches!(
                        e.kind,
                        ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Block(..)
                    )
                {
                    // `return if c { &a[..] } else { &b[..] };` returns in each branch.
                    let s = returns_in(e)?;
                    return self.stmt(&s);
                }
                let r = match v {
                    Some(e) if matches!(self.ret, Ty::Struct(..)) => {
                        let t = self.ret.clone();
                        self.move_into("%ret.out", e, &t)?;
                        None
                    }
                    Some(e) if self.ret_ref.is_some() => Some(self.return_ref(e)?),
                    Some(e) if class_of(&self.ret).is_some() => {
                        // The caller receives one share: take it before this scope's shares are released.
                        let (p, t, owned) = self.class_value(e)?;
                        if t != self.ret {
                            return Err(err(
                                *line,
                                format!("expected {:?}, found {t:?}", self.ret),
                            ));
                        }
                        if !owned {
                            self.inc(&p, *line);
                        }
                        Some(p)
                    }
                    None if self.ret == Ty::Unit => None,
                    None => return Err(err(*line, "missing return value")),
                    Some(e) if self.ret == Ty::Unit => {
                        let (_, t) = self.expr(e, None)?;
                        if t != Ty::Unit {
                            return Err(err(
                                *line,
                                format!("this function returns nothing, found {t:?}"),
                            ));
                        }
                        None
                    }
                    Some(e) => {
                        let t = self.ret.clone();
                        Some(self.typed(e, &t)?.0)
                    }
                };
                self.emit_drops(0, *line)?;
                self.bk_exit(0, *line);
                self.moved = moved_before;
                let dead = self.new_label();
                let term = self.ret_term(r, *line);
                self.finish(term, *line, dead);
                self.diverged = true;
            }
            Stmt::Critical(body, line) => {
                // Leaving early (return/break/continue) is rejected above, so exit always runs.
                self.emit_void(Op::CriticalEnter, *line);
                self.critical_depth += 1;
                let r = self.block(body);
                self.critical_depth -= 1;
                r?;
                self.emit_void(Op::CriticalExit, *line);
            }
            Stmt::Block(body) => self.block(body)?,
            Stmt::Match { scrut, arms, line } => {
                self.in_match += 1;
                let arms: Vec<(&Pat, Body)> =
                    arms.iter().map(|(p, b)| (p, Body::Stmts(b))).collect();
                let end = self.new_label();
                let r = self.lower_match(scrut, &arms, *line, None, &end);
                self.in_match -= 1;
                r?
            }
            Stmt::Shared { name, ty, line } => {
                if !self.kernel {
                    return Err(err(
                        *line,
                        "`shared var` is only allowed in a `#[handler(kernel)]` function",
                    ));
                }
                let t = ir_ty(ty, *line)?;
                let p = self.emit(Op::GpuSharedAlloc(t.clone()), *line);
                self.bind(name, Binding::Slot(p, t, true));
            }
            Stmt::Unsafe(body) => {
                self.unsafe_depth += 1;
                let r = self.block(body);
                self.unsafe_depth -= 1;
                r?;
            }
        }
        Ok(())
    }
}

/// How the branch values of an `if`/`match` expression reach the join (RFC-0012 4.3).
enum Sink {
    /// A scalar or `()`: one join parameter. `want` is the type the context asks for; `got` the
    /// type and line of the branch (or literal-free branch) that fixed it.
    Val {
        want: Option<Ty>,
        got: Option<(Ty, usize)>,
    },
    /// An aggregate built at `dst` by every branch; `first` is the line of the first branch.
    Mem {
        dst: String,
        ty: Ty,
        first: Option<usize>,
    },
    /// A view: pointer and length parameters. `m`: every branch is `&mut`; `lit`: the one text
    /// literal every branch gave so far (`Some(None)` once another value came).
    View {
        got: Option<(Ty, VKind, usize)>,
        m: bool,
        lit: Option<Option<String>>,
    },
    /// A reference to a place: a pointer parameter.
    Ref { got: Option<(Ty, usize)>, m: bool },
}

impl Sink {
    /// Whether the joined value can hold a view or reference (RFC-0012 10.8, `value_scope_drop`).
    /// A scalar or a value built in place without one cannot go stale when a destructor runs.
    fn holds_ref(&self) -> bool {
        match self {
            Sink::Val { want, got } => got
                .as_ref()
                .map(|g| &g.0)
                .or(want.as_ref())
                .is_some_and(holds_ref),
            Sink::Mem { ty, .. } => holds_ref(ty),
            Sink::View { .. } | Sink::Ref { .. } => true,
        }
    }

    /// The join block's parameters.
    fn params(&self, fx: &mut Fx) -> Vec<(String, Ty)> {
        match self {
            Sink::Val { want, got } => match got.as_ref().map(|g| &g.0).or(want.as_ref()) {
                None | Some(Ty::Unit) => Vec::new(),
                Some(t) => vec![(fx.fresh("%j"), t.clone())],
            },
            Sink::Mem { .. } => Vec::new(),
            Sink::View { got, .. } => {
                let et = got.as_ref().map_or_else(u8t, |g| g.0.clone());
                vec![(fx.fresh("%j"), ptr_to(et)), (fx.fresh("%j"), u32t())]
            }
            Sink::Ref { got, .. } => {
                let t = got.as_ref().map_or_else(u8t, |g| g.0.clone());
                vec![(fx.fresh("%j"), ptr_to(t))]
            }
        }
    }

    /// A branch that ends without a value (`{ f(); }`): only a `()` join takes it.
    fn unit(&mut self, line: usize) -> R<Vec<String>> {
        match self {
            Sink::Val { want, got } => {
                match got.as_ref().map(|g| &g.0).or(want.as_ref()) {
                    None => *got = Some((Ty::Unit, line)),
                    Some(Ty::Unit) => {}
                    Some(t) => {
                        return Err(err(
                            line,
                            format!(
                                "this branch ends without a value, but the others give {}: end it with an expression without `;`",
                                ty_name(t)
                            ),
                        )
                        .with("rule", "branch_type_mismatch"));
                    }
                }
                Ok(Vec::new())
            }
            _ => Err(err(
                line,
                "this branch ends without a value: end it with an expression without `;`",
            )
            .with("rule", "branch_type_mismatch")),
        }
    }
}

/// A `match` arm: statements (the statement form) or a value (the expression form).
enum Body<'a> {
    Stmts(&'a [Stmt]),
    Value(&'a Expr),
}

impl Body<'_> {
    /// The arm as statements, for the borrow check of its bindings.
    fn stmts(&self) -> Vec<Stmt> {
        match self {
            Body::Stmts(b) => b.to_vec(),
            Body::Value(e) => match &e.kind {
                ExprKind::Block(st, tail) => {
                    let mut v = st.clone();
                    v.extend(tail.iter().map(|t| Stmt::Expr((**t).clone())));
                    v
                }
                _ => vec![Stmt::Expr((*e).clone())],
            },
        }
    }
}

/// The jump from a branch to the join: none when the branch cannot finish.
fn join_term(diverged: bool, end: &str, args: Option<Vec<String>>) -> Term {
    match args {
        Some(a) if !diverged => Term::Br(end.to_string(), a),
        _ => Term::Trap(None),
    }
}

/// The value expressions of the branches of an `if`, `match` or block expression, each with
/// whether it may name a binding made inside its branch. Branches that end without a value
/// (diverging ones included) give none.
fn branch_values<'e>(e: &'e Expr, local: bool, out: &mut Vec<(&'e Expr, bool)>) {
    match &e.kind {
        ExprKind::Block(st, tail) => {
            if let Some(t) = tail {
                let lets = st.iter().any(|s| matches!(s, Stmt::Let { .. }));
                branch_values(t, local || lets, out);
            }
        }
        ExprKind::If(_, t, els) => {
            branch_values(t, local, out);
            if let Some(x) = els {
                branch_values(x, local, out);
            }
        }
        ExprKind::Match(_, arms) => {
            for (p, b) in arms {
                let mut ns = Vec::new();
                pat_names(p, &mut ns);
                branch_values(b, local || !ns.is_empty(), out);
            }
        }
        ExprKind::Return(_) | ExprKind::Break(_) | ExprKind::Continue(_) => {}
        _ => out.push((e, local)),
    }
}

/// The bindings a value-scope branch makes for its value: the `let`s of the blocks around it
/// and the names its `match` arm patterns bind.
#[derive(Clone, Default)]
struct Bound {
    lets: Vec<String>,
    pats: Vec<String>,
}

/// `branch_values`, with the bindings each branch's value may name.
fn branch_bindings<'e>(e: &'e Expr, bound: &Bound, out: &mut Vec<(&'e Expr, Bound)>) {
    match &e.kind {
        ExprKind::Block(st, tail) => {
            if let Some(t) = tail {
                let mut b = bound.clone();
                for s in st {
                    if let Stmt::Let { name, .. } = s {
                        b.lets.push(name.clone());
                    }
                }
                branch_bindings(t, &b, out);
            }
        }
        ExprKind::If(_, t, els) => {
            branch_bindings(t, bound, out);
            if let Some(x) = els {
                branch_bindings(x, bound, out);
            }
        }
        ExprKind::Match(_, arms) => {
            for (p, x) in arms {
                let mut b = bound.clone();
                pat_names(p, &mut b.pats);
                branch_bindings(x, &b, out);
            }
        }
        ExprKind::Return(_) | ExprKind::Break(_) | ExprKind::Continue(_) => {}
        _ => out.push((e, bound.clone())),
    }
}

/// Every expression directly inside `e` and inside the statements it contains.
fn sub_exprs<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    match &e.kind {
        ExprKind::Block(st, tail) => {
            st.iter().for_each(|s| stmt_exprs(s, out));
            out.extend(tail.as_deref());
        }
        ExprKind::If(c, t, els) => {
            out.push(c);
            out.push(t);
            out.extend(els.as_deref());
        }
        ExprKind::Match(x, arms) => {
            out.push(x);
            out.extend(arms.iter().map(|(_, b)| b));
        }
        ExprKind::Return(v) => out.extend(v.as_deref()),
        _ => {}
    }
}

/// The expressions of a statement and of the statements nested in it.
fn stmt_exprs<'e>(s: &'e Stmt, out: &mut Vec<&'e Expr>) {
    let block = |b: &'e [Stmt], out: &mut Vec<&'e Expr>| b.iter().for_each(|s| stmt_exprs(s, out));
    match s {
        Stmt::Let { init, .. } => out.push(init),
        Stmt::Assign { target, value, .. } | Stmt::OpAssign { target, value, .. } => {
            out.push(target);
            out.push(value);
        }
        Stmt::Expr(e) | Stmt::Tail(e) => out.push(e),
        Stmt::If { cond, then, els } => {
            out.push(cond);
            block(then, out);
            block(els, out);
        }
        Stmt::While { cond, body } => {
            out.push(cond);
            block(body, out);
        }
        Stmt::For {
            iter, end, body, ..
        } => {
            out.push(iter);
            out.extend(end.as_ref().map(|(e, _)| e));
            block(body, out);
        }
        Stmt::Loop(b, _) | Stmt::Critical(b, _) | Stmt::Block(b) | Stmt::Unsafe(b) => block(b, out),
        Stmt::Labeled(_, s) => stmt_exprs(s, out),
        Stmt::Return(v, _) => out.extend(v.as_ref()),
        Stmt::Match { scrut, arms, .. } => {
            out.push(scrut);
            arms.iter().for_each(|(_, b)| block(b, out));
        }
        Stmt::Break(..) | Stmt::Continue(..) | Stmt::Shared { .. } => {}
    }
}

/// Whether evaluating `e` may leave the statement it is in: `return`, `?`, or a `break` /
/// `continue` of a loop outside `e`. `inner` holds the labels of the loops `e` contains around
/// the point being looked at (`None` for an unlabeled loop). Gives the form, for messages.
fn exits(e: &Expr, inner: &mut Vec<Option<String>>) -> Option<&'static str> {
    let leaves = |l: &Option<String>, inner: &[Option<String>]| match l {
        None => inner.is_empty(),
        Some(l) => !inner.iter().any(|x| x.as_ref() == Some(l)),
    };
    match &e.kind {
        ExprKind::Try(_) => return Some("?"),
        ExprKind::Return(_) => return Some("return"),
        ExprKind::Break(l) if leaves(l, inner) => return Some("break"),
        ExprKind::Continue(l) if leaves(l, inner) => return Some("continue"),
        _ => {}
    }
    let mut kids = Vec::new();
    expr_kids(e, &mut kids);
    if let Some(x) = kids.into_iter().find_map(|x| exits(x, inner)) {
        return Some(x);
    }
    let mut stmts: Vec<&Stmt> = Vec::new();
    match &e.kind {
        ExprKind::Block(st, _) | ExprKind::UnsafeBlock(st, _) => stmts.extend(st),
        _ => {}
    }
    stmts.into_iter().find_map(|s| stmt_exits(s, inner, None))
}

fn stmt_exits(
    s: &Stmt,
    inner: &mut Vec<Option<String>>,
    label: Option<String>,
) -> Option<&'static str> {
    let leaves = |l: &Option<String>, inner: &[Option<String>]| match l {
        None => inner.is_empty(),
        Some(l) => !inner.iter().any(|x| x.as_ref() == Some(l)),
    };
    let block = |b: &[Stmt], inner: &mut Vec<Option<String>>| {
        b.iter().find_map(|s| stmt_exits(s, inner, None))
    };
    let in_loop = |b: &[Stmt], inner: &mut Vec<Option<String>>, label: Option<String>| {
        inner.push(label);
        let r = b.iter().find_map(|s| stmt_exits(s, inner, None));
        inner.pop();
        r
    };
    let mut es = Vec::new();
    match s {
        Stmt::Return(..) => return Some("return"),
        Stmt::Break(l, _) if leaves(l, inner) => return Some("break"),
        Stmt::Continue(l, _) if leaves(l, inner) => return Some("continue"),
        Stmt::Labeled(l, s) => return stmt_exits(s, inner, Some(l.clone())),
        Stmt::While { cond, body } => {
            return exits(cond, inner).or_else(|| in_loop(body, inner, label));
        }
        Stmt::Loop(b, _) => return in_loop(b, inner, label),
        Stmt::For {
            iter, end, body, ..
        } => {
            return exits(iter, inner)
                .or_else(|| end.as_ref().and_then(|(e, _)| exits(e, inner)))
                .or_else(|| in_loop(body, inner, label));
        }
        Stmt::If { cond, then, els } => {
            return exits(cond, inner)
                .or_else(|| block(then, inner))
                .or_else(|| block(els, inner));
        }
        Stmt::Critical(b, _) | Stmt::Block(b) | Stmt::Unsafe(b) => return block(b, inner),
        Stmt::Match { scrut, arms, .. } => {
            return exits(scrut, inner).or_else(|| arms.iter().find_map(|(_, b)| block(b, inner)));
        }
        Stmt::Let { init, .. } => es.push(init),
        Stmt::Assign { target, value, .. } | Stmt::OpAssign { target, value, .. } => {
            es.push(target);
            es.push(value);
        }
        Stmt::Expr(e) | Stmt::Tail(e) => es.push(e),
        Stmt::Break(..) | Stmt::Continue(..) | Stmt::Shared { .. } => {}
    }
    es.into_iter().find_map(|e| exits(e, inner))
}

/// `e` names no binding (its type does not depend on the scope it is in).
fn names_free(e: &Expr) -> bool {
    if matches!(e.kind, ExprKind::Var(_)) {
        return false;
    }
    let mut kids = Vec::new();
    expr_kids(e, &mut kids);
    let mut stmts = Vec::new();
    if let ExprKind::Block(st, _) | ExprKind::UnsafeBlock(st, _) = &e.kind {
        st.iter().for_each(|s| stmt_exprs(s, &mut stmts));
    }
    kids.into_iter().chain(stmts).all(names_free)
}

/// The expressions directly inside `e` (not those in its statements).
fn expr_kids<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    match &e.kind {
        ExprKind::Int(..)
        | ExprKind::Float(..)
        | ExprKind::Bool(_)
        | ExprKind::Var(_)
        | ExprKind::Unit
        | ExprKind::Bytes(_)
        | ExprKind::Str(_)
        | ExprKind::Break(_)
        | ExprKind::Continue(_) => {}
        ExprKind::Bin(_, a, b) | ExprKind::Index(a, b) | ExprKind::Span(a, b) => {
            out.push(a);
            out.push(b);
        }
        ExprKind::Not(x)
        | ExprKind::Neg(x)
        | ExprKind::Cast(x, _)
        | ExprKind::ArrayRepeat(x, _)
        | ExprKind::ArrayRepeatN(x, _)
        | ExprKind::ConstText(_, x)
        | ExprKind::Inout(x)
        | ExprKind::MutBorrow(x)
        | ExprKind::Deref(x)
        | ExprKind::Field(x, _)
        | ExprKind::Try(x)
        | ExprKind::Await(x) => out.push(x),
        ExprKind::Call(_, xs)
        | ExprKind::ArrayList(xs)
        | ExprKind::Static(_, _, xs)
        | ExprKind::Variant(_, _, xs) => out.extend(xs),
        ExprKind::Method(r, _, xs) => {
            out.push(r);
            out.extend(xs);
        }
        ExprKind::Range(a, b, c) => {
            out.push(a);
            out.push(b);
            out.push(c);
        }
        ExprKind::StructLit(_, fs) => out.extend(fs.iter().map(|(_, x)| x)),
        ExprKind::UnsafeBlock(_, x) => out.push(x),
        ExprKind::Block(_, tail) => out.extend(tail.as_deref()),
        ExprKind::If(c, t, els) => {
            out.push(c);
            out.push(t);
            out.extend(els.as_deref());
        }
        ExprKind::Match(x, arms) => {
            out.push(x);
            out.extend(arms.iter().map(|(_, b)| b));
        }
        ExprKind::Return(v) => out.extend(v.as_deref()),
    }
}

/// `return e` for an `if`/`match`/block `e` of a function that returns a reference: the same
/// branches, each returning its value.
fn returns_in(e: &Expr) -> R<Stmt> {
    let line = e.line;
    let block = |b: &Expr| -> R<Vec<Stmt>> {
        Ok(match &b.kind {
            ExprKind::Block(st, tail) => {
                let mut v = st.clone();
                if let Some(t) = tail {
                    v.push(returns_in(t)?);
                }
                v
            }
            _ => vec![returns_in(b)?],
        })
    };
    Ok(match &e.kind {
        ExprKind::If(c, t, els) => {
            let Some(els) = els else {
                return Err(err(
                    line,
                    "this `if` gives a value, so it needs an `else` branch (`if c { a } else { b }`)",
                ));
            };
            Stmt::If {
                cond: (**c).clone(),
                then: block(t)?,
                els: block(els)?,
            }
        }
        ExprKind::Match(x, arms) => Stmt::Match {
            scrut: (**x).clone(),
            arms: arms
                .iter()
                .map(|(p, b)| Ok((p.clone(), block(b)?)))
                .collect::<R<_>>()?,
            line,
        },
        ExprKind::Block(..) => Stmt::Block(block(e)?),
        ExprKind::Return(_) | ExprKind::Break(_) | ExprKind::Continue(_) => {
            super::parse::to_stmt(e.clone())
        }
        _ => Stmt::Return(Some(e.clone()), line),
    })
}

/// Whether a place expression indexes (so naming it twice would evaluate the index twice).
fn has_index(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Index(..) => true,
        ExprKind::Field(b, _) | ExprKind::Deref(b) => has_index(b),
        _ => false,
    }
}

/// The line a loop statement starts on.
/// The line of a statement, for the side table (RFC-0013 §4.3): every statement has one, a
/// block its last statement's.
fn bk_stmt_line(s: &Stmt) -> usize {
    match s {
        Stmt::Let { line, .. }
        | Stmt::Assign { line, .. }
        | Stmt::For { line, .. }
        | Stmt::OpAssign { line, .. }
        | Stmt::Shared { line, .. }
        | Stmt::Match { line, .. }
        | Stmt::Loop(_, line)
        | Stmt::Break(_, line)
        | Stmt::Continue(_, line)
        | Stmt::Return(_, line)
        | Stmt::Critical(_, line) => *line,
        Stmt::Expr(e) | Stmt::Tail(e) => e.line,
        Stmt::If { cond, .. } | Stmt::While { cond, .. } => cond.line,
        Stmt::Labeled(_, s) => bk_stmt_line(s),
        Stmt::Block(b) | Stmt::Unsafe(b) => b.last().map_or(0, bk_stmt_line),
    }
}

fn s_line(s: &Stmt) -> usize {
    match s {
        Stmt::While { cond, .. } => cond.line,
        Stmt::Loop(_, line) | Stmt::For { line, .. } => *line,
        _ => 0,
    }
}

/// A literal expression with no type of its own (`1`, `-1`, `(1 + 2)`).
/// An untyped literal expression with a fraction somewhere (its default type is `f64`).
fn has_float(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Float(..) => true,
        ExprKind::Neg(a) | ExprKind::Not(a) => has_float(a),
        ExprKind::Bin(_, a, b) => has_float(a) || has_float(b),
        _ => false,
    }
}

fn untyped(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(_, None) | ExprKind::Float(_, _, None) => true,
        ExprKind::Neg(a) | ExprKind::Not(a) => untyped(a),
        ExprKind::Bin(op, a, b) if !is_cmp(op) && *op != "&&" && *op != "||" => {
            untyped(a) && untyped(b)
        }
        _ => false,
    }
}

/// A place reached from a name through fields and dereferences only: computing its address
/// evaluates nothing and reads no collection buffer.
fn plain_path(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Var(_) => true,
        ExprKind::Field(b, _) | ExprKind::Deref(b) => plain_path(b),
        _ => false,
    }
}

/// RFC-0007 section 11 (stage 1): no reference or view into collection storage that may be
/// freed, moved or dropped.
fn storage_ref(line: usize) -> Diag {
    err(
        line,
        "cannot borrow into a `Vec` or `Map` buffer, or an element of a collection whose elements are not plain data: stage 1 has no views into growable storage (RFC-0007 section 11); copy the value out (`v[i]`, `v.get(i)`, `m.get(&k)`, `m.entry_at(i)`) or move it out (`remove`, `pop`, `swap_remove`)",
    )
}

/// RFC-0007 section 11 (stage 1): a view of a collection's own elements only when they live
/// inline (a Fixed type) and are plain data; `m` is the method that asks (`as_slice`), or empty
/// for `&v` / `&v[a..b]` / `for x in &v`.
fn no_storage_view(c: &colls::Coll, m: &str, line: usize) -> R<()> {
    let what = if m.is_empty() {
        format!(
            "{} cannot be viewed (`&v`, `&v[a..b]`, `for x in &v`)",
            c.name
        )
    } else {
        format!("{} has no `{m}`", c.name)
    };
    if c.heap() {
        let fix = if c.is_map() {
            "use `m.get(&k)` (a copy), or `for i in 0..m.len()` with `m.entry_at(i)`"
        } else {
            "use `v[i]` or `v.get(i)` (copies), or `for i in 0..v.len()`; pass a copy in a `FixedVec` or an array to code that takes `&[T]`"
        };
        return Err(err(
            line,
            format!(
                "{what} in stage 1: views into growable storage wait for the stage 2 borrow check (RFC-0007 section 11); {fix}"
            ),
        ));
    }
    if !is_copy(&c.elem) {
        return Err(err(
            line,
            format!(
                "{what} in stage 1: its elements are not plain data, so a view could see one after it is moved out or dropped (RFC-0007 section 11); use `pop`, `remove`, `swap_remove` or `swap`"
            ),
        ));
    }
    Ok(())
}

/// RFC-0007 section 11: the place already points into collection storage, so what runs before
/// it is used must change nothing.
fn storage_order(line: usize, what: &str) -> Diag {
    err(
        line,
        format!(
            "this place lies in collection storage, so its {what} must be a simple expression (names, literals, arithmetic, element reads, `len()`, literals and variants of simple parts, `X::new()`); bind it with `let` first (RFC-0007 section 11)"
        ),
    )
}

/// A global's initializer: a literal, or for an array `[lit; N]` (nested for more dimensions).
/// The element type of an array list literal is plain data (RFC-0012 4.2): not a reference or
/// view (B4), not a class object, not a resource (v0 stores no resource in an array).
fn list_elem(et: &Ty, line: usize) -> R<()> {
    if view_field(et).is_some() || holds_ref(et) || matches!(et, Ty::Ptr { .. }) {
        return Err(const_of_views(
            line,
            "an array element may not be a reference or view (B4)",
        ));
    }
    if class_of(et).is_some() {
        return Err(err(line, "arrays of class objects are not supported in v0"));
    }
    if !is_copy(et) {
        return Err(err(
            line,
            format!(
                "an array element cannot own a resource in v0 (`{}`): v0 stores no resource in an array",
                ty_name(et)
            ),
        ));
    }
    Ok(())
}

fn global_init(e: &Expr, t: &Ty) -> R<ir::Lit> {
    if let Some(c) = colls::coll_of(t) {
        // RFC-0007 4.5: a fixed collection starts empty at compile time (all slots zero).
        // RFC-0012 §4.7.1: so does a `Vec` or `Map`: its header is static zero data (length
        // and capacity 0, the buffer pointer unset), so nothing allocates or runs before
        // `entry` or the first export call (A6), and the global is never dropped.
        let g = c.name.split('<').next().unwrap();
        if c.heap()
            && matches!(&e.kind, ExprKind::Variant(Some(x), f, a) if x == g && f == "new_unseeded" && a.is_empty())
        {
            return Err(err(
                e.line,
                format!(
                    "a `global` {} cannot start unseeded yet: IR v0's `global` literal sets every field to one value, so it cannot hold the `unseeded` flag; write `= Map::new()` (its seed is read at the first insert)",
                    c.name
                ),
            ));
        }
        if !matches!(&e.kind, ExprKind::Variant(Some(x), f, a) if x == g && f == "new" && a.is_empty())
        {
            return Err(err(
                e.line,
                format!(
                    "a `global` {} starts empty: `= {g}::new()` (it is static data: nothing runs before `entry`, A6)",
                    c.name
                ),
            ));
        }
        if c.heap() {
            if let Some(r) = global_resource(t) {
                return Err(err(
                    e.line,
                    format!(
                        "a `global` {} cannot hold `{r}`: a global is never dropped, so its elements must be plain data or collections of plain data, not resources, classes, references or views (RFC-0012 §4.7.1)",
                        c.name
                    ),
                )
                .with("rule", "global_holds_resource"));
            }
            if c.is_map() {
                colls::mark_seeded();
            }
            return Ok(ir::Lit::Int(0));
        }
        if !all_ints(t) {
            return Err(err(
                e.line,
                format!("a `global` {} needs integer elements in v0", c.name),
            ));
        }
        return Ok(ir::Lit::Int(0));
    }
    match (t, &e.kind) {
        (Ty::Array(et, n), ExprKind::ArrayRepeat(x, k)) if k == n => global_init(x, et),
        // IR v0 starts a `global` from one literal (spec/ir-v0.md section 2); a table that
        // never changes is a `const` (RFC-0012 4.1).
        (Ty::Array(..), ExprKind::ArrayList(_)) => Err(err(
            e.line,
            "a `global` starts with every element equal to one literal (`[x; N]`); a table of different values that never changes is a `const`: `const T: [u8; 3] = [1, 2, 3];`",
        )
        .with("fix", "write `const NAME: [T; N] = [...];`")),
        (Ty::Array(..), _) => Err(err(
            e.line,
            format!("an array global needs a `[literal; N]` initializer of type {t:?}"),
        )),
        _ => const_lit(e, t),
    }
}

/// What a heap collection held by a `global` may not contain (RFC-0012 §4.7.1): a type with a
/// destructor of its own, a class, a reference or a view, at any depth. `None` when every
/// element is plain data or a collection of plain data, whose drops run no user code.
fn global_resource(t: &Ty) -> Option<String> {
    if let Some(c) = colls::coll_of(t) {
        return [&c.elem, &c.key, &c.val]
            .into_iter()
            .find_map(global_resource);
    }
    if view_field(t).is_some() || class_of(t).is_some() {
        return Some(ty_name(t));
    }
    match t {
        Ty::Ptr { .. } => Some(ty_name(t)),
        Ty::Array(e, _) => global_resource(e),
        Ty::Struct(n, fs) => {
            // A `resource struct`, with or without `#[drop]`, owns something by contract. A
            // plain struct or enum (user or std: `Entry<K, V>`, `Option<T>`) is what its fields
            // are: plain data and plain-data collections are fine (ADR-0007 principle 3).
            if resource(n).is_some_and(|i| i.drop.is_some())
                || USER_RESOURCES.with(|r| r.borrow().contains(n))
            {
                return Some(n.clone());
            }
            fs.iter().find_map(global_resource)
        }
        _ => None,
    }
}

fn all_ints(t: &Ty) -> bool {
    match t {
        Ty::Int { .. } => true,
        Ty::Array(e, _) => all_ints(e),
        Ty::Struct(_, fs) => fs.iter().all(all_ints),
        _ => false,
    }
}

/// Constant value of a global initializer, checked against the global's type.
fn const_lit(e: &Expr, t: &Ty) -> R<ir::Lit> {
    if let Ty::Float { .. } = t {
        let (lit, neg) = match &e.kind {
            ExprKind::Neg(a) => (a.as_ref(), true),
            _ => (e, false),
        };
        let ExprKind::Float(d, f, suffix) = &lit.kind else {
            return Err(err(
                e.line,
                "a float global needs a float literal like `1.0`",
            ));
        };
        if let Some(sfx) = suffix
            && crate::parse::ty(sfx, e.line).ok().as_ref() != Some(t)
        {
            return Err(err(
                e.line,
                format!("initializer has type `{sfx}`, global has {t:?}"),
            ));
        }
        return Ok(if neg {
            ir::Lit::Float(-d, -f)
        } else {
            ir::Lit::Float(*d, *f)
        });
    }
    let (v, suffix) = match &e.kind {
        ExprKind::Bool(b) if *t == Ty::Bool => return Ok(ir::Lit::Bool(*b)),
        ExprKind::Int(v, s) => (*v, s),
        ExprKind::Neg(a) => match &a.kind {
            ExprKind::Int(v, s) => (-*v, s),
            _ => {
                return Err(err(
                    e.line,
                    "a global needs a literal initializer of its type",
                ));
            }
        },
        _ => {
            return Err(err(
                e.line,
                "a global needs a literal initializer of its type",
            ));
        }
    };
    let Ty::Int { signed, bits } = *t else {
        return Err(err(
            e.line,
            "a global needs a literal initializer of its type",
        ));
    };
    if let Some(s) = suffix
        && crate::parse::ty(s, e.line).ok().as_ref() != Some(t)
    {
        return Err(err(
            e.line,
            format!("initializer has type `{s}`, global has {t:?}"),
        ));
    }
    let ok = if signed {
        v >= -(1i128 << (bits - 1)) && v < (1i128 << (bits - 1))
    } else {
        v >= 0 && v < (1i128 << bits)
    };
    if !ok {
        return Err(err(e.line, format!("{v} does not fit the global's type")));
    }
    Ok(ir::Lit::Int(v))
}

fn is_cmp(op: &str) -> bool {
    matches!(op, "==" | "!=" | "<" | "<=" | ">" | ">=")
}

/// Flatten modules (item names stay global in v0) and record which functions are in rc modules.
fn flatten(
    items: &[Item],
    rc: bool,
    cand: Candidate,
    out: &mut Vec<Item>,
    rc_fns: &mut std::collections::HashSet<String>,
) -> R<()> {
    for it in items {
        match it {
            Item::Mod {
                rc: inner,
                items,
                line,
                ..
            } => {
                if cand != Candidate::C {
                    return Err(err(*line, "modules are part of candidate C in v0"));
                }
                flatten(items, rc || *inner, cand, out, rc_fns)?;
            }
            Item::Class { line, .. } if !rc => {
                return Err(err(
                    *line,
                    "a `class` must be declared inside a `#![memory(rc)]` module",
                ));
            }
            Item::Fn(f) if rc => {
                if f.attrs.is_no_heap() {
                    return Err(err(
                        f.line,
                        "a `#![memory(rc)]` module cannot contain `cap(no_heap)` or `cap(gpu)` functions",
                    ));
                }
                rc_fns.insert(f.name.clone());
                out.push(it.clone());
            }
            _ => out.push(it.clone()),
        }
    }
    Ok(())
}

pub fn lower(items_in: &[Item], cand: Candidate) -> R<ir::Module> {
    let r = lower_items(items_in, cand).map_err(super::temps::explain);
    // RFC-0013 §12 stage 1: with `ONURI_MARKERS_CHECK` set, every compile also lowers without
    // markers and asserts that the erased IR (or the error) is the same.
    if borrowck::self_check() {
        borrowck::assert_same(&r, || {
            lower_items(items_in, cand).map_err(super::temps::explain)
        });
    }
    r
}

fn lower_items(items_in: &[Item], cand: Candidate) -> R<ir::Module> {
    // RFC-0011 4.5: `#[export(jni = …)]` natives get their glue and `JNI_OnLoad` (ADR-0031).
    let expanded = super::jni::expand(items_in, c_library())?;
    JNI_PROGRAM.with(|j| j.set(expanded.is_some()));
    let items_in: &[Item] = expanded.as_deref().unwrap_or(items_in);
    let mut flat = Vec::new();
    let mut rc_fns = std::collections::HashSet::new();
    flatten(items_in, false, cand, &mut flat, &mut rc_fns)?;
    // RFC-0012 4.1: every const folded, const lengths and uses of consts replaced. This comes
    // before any lowering state is set: folding a const may lower and run a small program.
    let (mut flat, tables) = super::consts::prepare(flat, &[])?;
    // RFC-0012 4.5: each borrowed temporary becomes a hidden binding in its scope.
    if cand == Candidate::A {
        super::temps::rewrite(&mut flat)?;
    }
    let items = &flat[..];
    let mut m = ir::Module::default();
    let mut sigs = HashMap::new();
    let mut globals = HashMap::new();
    let mut seen = std::collections::HashSet::new();
    for it in items {
        let (name, line) = match it {
            Item::Fn(f) => (&f.name, f.line),
            Item::Extern { name, line, .. }
            | Item::Global { name, line, .. }
            | Item::Resource { name, line, .. }
            | Item::Struct { name, line, .. }
            | Item::Enum { name, line, .. }
            | Item::Class { name, line, .. }
            | Item::Const { name, line, .. } => (name, *line),
            Item::Mod { .. } => unreachable!("flattened"),
        };
        if !seen.insert(name.clone()) {
            return Err(err(line, format!("`{name}` is defined more than once")));
        }
        if STD_TYPES.contains(&name.as_str())
            || matches!(name.as_str(), "AllocError" | "Entry" | "Heap")
        {
            return Err(err(line, format!("`{name}` is a std name (RFC-0007)")));
        }
        // An import the compiler adds itself (the `Map` seed) shares its IR name with any item
        // of that name. The IR allows a function and an extern of one name and the backends keep
        // them apart, but a reader of the IR, a symbol table or a profile could not; only the
        // extern itself may take the name (#168, ADR-0030 amendment 2).
        if GENERATED_IMPORTS.contains(&name.as_str()) && !matches!(it, Item::Extern { .. }) {
            return Err(err(
                line,
                format!(
                    "`{name}` is the runtime's `Map` seed import (`@{name}`): only `extern fn {name}() -> u64;` may take the name"
                ),
            )
            .with("rule", "runtime_import_name"));
        }
        if cand != Candidate::A && matches!(it, Item::Struct { .. } | Item::Enum { .. }) {
            return Err(err(
                line,
                "plain `struct` and `enum` are candidate A only in v0 (RFC-0004)",
            ));
        }
    }
    CAND_A.with(|c| c.set(cand == Candidate::A));
    TEXTS.with(|t| t.borrow_mut().clear());
    boundary::reset();
    boundary::set_items(items);
    // Classes and resources first, so every signature can name them.
    CLASSES.with(|c| c.borrow_mut().clear());
    for it in items {
        if let Item::Class { name, fields, .. } = it {
            let info = ClassInfo {
                fields: fields.iter().map(|(f, _)| f.clone()).collect(),
                tys: Vec::new(),
            };
            CLASSES.with(|c| c.borrow_mut().insert(name.clone(), info));
        }
    }
    IN_RC.with(|c| c.set(true));
    for it in items {
        let Item::Class { name, fields, line } = it else {
            continue;
        };
        let mut tys = Vec::new();
        for (f, t) in fields {
            let t = ir_ty(t, *line)?;
            if matches!(t, Ty::Struct(..)) || matches!(&t, Ty::Ptr { .. } if class_of(&t).is_none())
            {
                return Err(err(
                    *line,
                    format!("field `{f}`: class fields are plain values, arrays or classes in v0"),
                ));
            }
            tys.push(t);
        }
        CLASSES.with(|c| c.borrow_mut().get_mut(name).unwrap().tys = tys);
    }
    IN_RC.with(|c| c.set(false));
    RESOURCES.with(|r| r.borrow_mut().clear());
    // `Waker` (RFC-0003 decision 8): a task's slot and the slot's generation, a plain struct.
    // The function-pointer part is the task type, and v0 programs have one task type per
    // pool, so it is implicit (a closed target set of one; decision 10).
    if !seen.contains(BUILTIN_TYPES[0]) {
        let info = ResInfo {
            ty: waker_ty(),
            fields: vec!["slot".into(), "gen".into()],
            drop: None,
            glue: None,
            glue_no_heap: true,
            copy: true,
            variants: None,
            from: Vec::new(),
        };
        RESOURCES.with(|r| r.borrow_mut().insert("Waker".into(), info));
    }
    TASKS.with(|t| t.borrow_mut().clear());
    for it in items {
        if let Item::Fn(f) = it
            && let Some(n) = f.tasks
        {
            let at = |m: &str| Err(err(f.line, format!("async fn `{}`: {m}", f.name)));
            if cand != Candidate::A {
                return at("`async fn` is candidate A only");
            }
            if f.attrs.gpu {
                return Err(Diag::new(
                    "capability",
                    f.line,
                    format!(
                        "async fn `{}`: async code cannot run under `cap(gpu)` (RFC-0003 decision 12)",
                        f.name
                    ),
                )
                .with("cap", "gpu"));
            }
            if f.attrs.entry || f.attrs.interrupt.is_some() || f.attrs.kernel {
                return at("an entry or handler function cannot be `async`");
            }
            if f.ret != TyExpr::Unit {
                return at("a task returns nothing in this slice");
            }
            if n == 0 || n > u32::MAX as u64 {
                return at("`#[tasks(N)]` needs 1 <= N < 2^32");
            }
            TASKS.with(|t| {
                t.borrow_mut().insert(
                    f.name.clone(),
                    TaskInfo {
                        slots: n,
                        state: None,
                    },
                )
            });
        }
    }
    colls::reset();
    USER_RESOURCES.with(|r| {
        *r.borrow_mut() = items
            .iter()
            .filter_map(|i| match i {
                Item::Resource { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect()
    });
    // A resource may hold other resources, so register them inner first; what never becomes
    // ready contains itself.
    let res_names: HashSet<&String> = items
        .iter()
        .filter_map(|i| match i {
            Item::Resource { name, .. } | Item::Struct { name, .. } | Item::Enum { name, .. } => {
                Some(name)
            }
            _ => None,
        })
        .collect();
    let mut pending: Vec<&Item> = items
        .iter()
        .filter(|i| {
            matches!(
                i,
                Item::Resource { .. } | Item::Struct { .. } | Item::Enum { .. }
            )
        })
        .collect();
    while let Some(k) = pending.iter().position(|it| {
        let members: Vec<&TyExpr> = match it {
            Item::Resource { fields, .. } | Item::Struct { fields, .. } => {
                fields.iter().map(|(_, t)| t).collect()
            }
            Item::Enum { variants, .. } => variants.iter().flat_map(|(_, ts)| ts).collect(),
            _ => unreachable!(),
        };
        let mut names = Vec::new();
        // A raw-pointer field of a `#[layout(c)]` struct is an address (IR `u64`, RFC-0011
        // section 10.7, C1), so its pointee need not be laid out first. That lets two C
        // structs point at each other, as JNI's `JNIEnv` and its function table do.
        let c = matches!(it, Item::Struct { layout_c: true, .. });
        for t in members {
            match t {
                TyExpr::Ptr(Space::Private, _) if c => {}
                t => ty_names(t, &mut names),
            }
        }
        names
            .iter()
            .all(|n| !(res_names.contains(n) && resource(n).is_none()))
    }) {
        let it = pending.remove(k);
        if let Item::Struct {
            name,
            fields,
            line,
            layout_c: true,
        } = it
        {
            if cand != Candidate::A {
                return Err(err(
                    *line,
                    "`#[layout(c)]` structs are candidate A only in v0",
                ));
            }
            boundary::register_layout_c(name, fields, *line)?;
            continue;
        }
        if let Item::Struct {
            name, fields, line, ..
        } = it
        {
            let (mut fts, mut copy, mut glue, mut no_heap) = (Vec::new(), true, false, true);
            for (f, t) in fields {
                let t = ir_ty(t, *line)?;
                no_unit_field(&t, f, *line)?;
                check_member(&t, &format!("field `{f}`"), *line)?;
                copy &= is_copy(&t);
                if let Ty::Struct(n, _) = &t {
                    let i = resource(n).expect("registered inner first");
                    glue |= i.glue.is_some();
                    no_heap &= i.glue_no_heap;
                }
                fts.push(t);
            }
            let info = ResInfo {
                ty: Ty::Struct(name.clone(), fts),
                fields: fields.iter().map(|(f, _)| f.clone()).collect(),
                drop: None,
                glue: glue.then(|| format!("@drop.{name}")),
                glue_no_heap: no_heap,
                copy,
                variants: None,
                from: Vec::new(),
            };
            fits_target(&info.ty, *line)?;
            RESOURCES.with(|r| r.borrow_mut().insert(name.clone(), info));
            continue;
        }
        if let Item::Enum {
            name,
            variants,
            from,
            line,
        } = it
        {
            if variants.is_empty() {
                return Err(err(
                    *line,
                    format!("enum `{name}` needs at least one variant"),
                ));
            }
            let mut vs: Vec<(String, Vec<Ty>)> = Vec::new();
            for (v, ts) in variants {
                if vs.iter().any(|(x, _)| x == v) {
                    return Err(err(*line, format!("variant `{v}` is declared twice")));
                }
                let ts: Vec<Ty> = ts.iter().map(|t| ir_ty(t, *line)).collect::<R<_>>()?;
                for t in &ts {
                    check_member(t, &format!("payload of `{name}::{v}`"), *line)?;
                }
                vs.push((v.clone(), ts));
            }
            // RFC-0005 C3: a `#[from]` variant has one payload, and no two take the same type.
            for (k, f) in from.iter().enumerate() {
                let Some((_, ts)) = vs.iter().find(|(v, _)| v == f) else {
                    return Err(err(*line, "`#[from]` must come right before a variant"));
                };
                let [t] = ts.as_slice() else {
                    return Err(err(
                        *line,
                        format!("`#[from]` variant `{name}::{f}` must have exactly one payload"),
                    ));
                };
                if let Some(g) = from[..k].iter().find(|g| {
                    vs.iter()
                        .any(|(v, ps)| v == *g && ps.as_slice() == [t.clone()])
                }) {
                    return Err(err(
                        *line,
                        format!(
                            "ambiguous `#[from]`: `{name}::{g}` and `{name}::{f}` both take {}",
                            ty_name(t)
                        ),
                    ));
                }
            }
            let ty = register_enum(name, vs, from.clone());
            // Checked at the declaration like a struct: a binding without a written type
            // (`let e = E::B;`) names no type for `ir_ty` to check.
            fits_target(&ty, *line)?;
            continue;
        }
        let Item::Resource {
            name,
            fields,
            drop,
            line,
        } = it
        else {
            unreachable!()
        };
        let mut fts = Vec::new();
        let mut glue_no_heap = match drop {
            Some(d) => items
                .iter()
                .any(|i| matches!(i, Item::Fn(f) if &f.name == d && f.attrs.is_no_heap())),
            None => true,
        };
        let mut nested = false;
        for (f, t) in fields {
            let t = match t {
                TyExpr::Ref(m, inner) if cand == Candidate::A => match view_target(inner, *line)? {
                    Some((et, k)) => view_field_ty(*m, et, k),
                    None => {
                        return Err(err(
                            *line,
                            format!(
                                "field `{f}`: a resource field can hold a view `&[T]` in v0, not other references"
                            ),
                        ));
                    }
                },
                t => ir_ty(t, *line)?,
            };
            no_unit_field(&t, f, *line)?;
            match &t {
                _ if view_field(&t).is_some() => {}
                Ty::Struct(n, _) => {
                    let inner = resource(n).expect("registered inner first");
                    if holds_view(&inner.ty) {
                        return Err(err(
                            *line,
                            format!(
                                "field `{f}`: a resource that holds a view cannot be stored in another resource in v0"
                            ),
                        ));
                    }
                    nested |= inner.glue.is_some();
                    glue_no_heap &= inner.glue_no_heap;
                }
                Ty::Ptr { .. } => {
                    return Err(err(
                        *line,
                        format!("field `{f}`: resources hold plain values, arrays or resources"),
                    ));
                }
                Ty::Array(..) if contains_struct(&t) => {
                    return Err(err(
                        *line,
                        format!("field `{f}`: resources cannot be stored in arrays"),
                    ));
                }
                _ => {}
            }
            fts.push(t);
        }
        let info = ResInfo {
            ty: Ty::Struct(name.clone(), fts),
            fields: fields.iter().map(|(f, _)| f.clone()).collect(),
            drop: drop.clone(),
            glue: if nested {
                Some(format!("@drop.{name}"))
            } else {
                drop.as_ref().map(|d| format!("@{d}"))
            },
            glue_no_heap,
            copy: false,
            variants: None,
            from: Vec::new(),
        };
        fits_target(&info.ty, *line)?;
        RESOURCES.with(|r| r.borrow_mut().insert(name.clone(), info));
    }
    if let Some(
        Item::Resource { name, line, .. }
        | Item::Struct { name, line, .. }
        | Item::Enum { name, line, .. },
    ) = pending.first()
    {
        return Err(err(*line, format!("`{name}` contains itself")));
    }
    for it in items {
        let Item::Resource {
            name,
            drop: Some(d),
            line,
            ..
        } = it
        else {
            continue;
        };
        let ok = items.iter().any(|i| {
            matches!(i, Item::Fn(f) if &f.name == d
                && f.ret == TyExpr::Unit
                && f.params.len() == 1
                && (f.params[0].mode == Mode::Sink || cand == Candidate::A)
                && f.params[0].ty == TyExpr::Named(name.clone()))
        });
        if !ok {
            return Err(err(
                *line,
                match cand {
                    Candidate::A => format!("destructor `{d}` must be `fn {d}(x: {name})`"),
                    Candidate::B | Candidate::C => {
                        format!("destructor `{d}` must be `fn {d}(sink x: {name})`")
                    }
                },
            ));
        }
    }
    // RFC-0011: each function as a value, and the boundary types of foreign signatures.
    for it in items {
        match it {
            Item::Fn(f) => {
                boundary::set_fn_item(&f.name, boundary::FnItem::Fn(boundary::fn_value_ty(f)));
                if let Some(sym) = &f.attrs.export {
                    for p in &f.params {
                        boundary::check_boundary(
                            &p.ty,
                            &format!("parameter `{}` of the export `{sym}`", p.name),
                            true,
                            f.line,
                        )?;
                    }
                    boundary::check_result(
                        &f.ret,
                        &format!("the result of the export `{sym}`"),
                        f.line,
                    )?;
                }
                if f.tasks.is_some()
                    && let Some(p) = f
                        .params
                        .iter()
                        .find(|p| ir_ty(&p.ty, f.line).is_ok_and(|t| boundary::holds_c_ref(&t)))
                {
                    return Err(boundary::handle_escapes(
                        f.line,
                        &format!("parameter `{}` of the `async fn` `{}`", p.name, f.name),
                    ));
                }
            }
            Item::Extern {
                name,
                params,
                ret,
                line,
                ..
            } => {
                boundary::set_fn_item(name, boundary::FnItem::Extern);
                for p in params {
                    boundary::check_extern(
                        &p.ty,
                        &format!("parameter `{}` of the C function `{name}`", p.name),
                        true,
                        *line,
                    )?;
                }
                boundary::check_extern(
                    ret,
                    &format!("the result of the C function `{name}`"),
                    false,
                    *line,
                )?;
            }
            _ => {}
        }
    }
    for it in items {
        if let Item::Fn(FnDecl { name, line, .. }) | Item::Extern { name, line, .. } = it
            && is_builtin_call(name)
        {
            return Err(err(
                *line,
                format!(
                    "`{name}` is a built-in function: a call of `{name}` always means the built-in, so no function or extern may take the name"
                ),
            ));
        }
        match it {
            // A const lowers to its value at each use, or to read-only data (below).
            Item::Resource { .. }
            | Item::Class { .. }
            | Item::Struct { .. }
            | Item::Enum { .. }
            | Item::Const { .. } => {}
            Item::Mod { .. } => unreachable!("flattened"),
            Item::Fn(f) => {
                IN_RC.with(|c| c.set(rc_fns.contains(&f.name)));
                let params: Vec<PSig> = f
                    .params
                    .iter()
                    .map(|p| param_sig(p, f.line, cand))
                    .collect::<R<_>>()?;
                let (ret_view, ret_kind) = match &f.ret {
                    TyExpr::Ref(_, i) => match view_target(i, f.line)? {
                        Some((_, k)) => (true, k),
                        None => (false, VKind::Elems),
                    },
                    _ => (false, VKind::Elems),
                };
                let (ret, ret_ref) = match &f.ret {
                    TyExpr::Ref(m, inner) => (ref_return(f, &params, *m, inner, cand)?, Some(*m)),
                    t => (boundary::raw_word(t, f.line)?, None),
                };
                if matches!(ret, Ty::Array(..)) {
                    return Err(err(f.line, "functions cannot return arrays in v0"));
                }
                if holds_view(&ret) {
                    return Err(err(
                        f.line,
                        "a resource that holds a view cannot be returned in v0",
                    ));
                }
                // RFC-0005: `#[entry]` may return `Result<T, E>` with a scalar or unit `T`.
                let entry_result = f.attrs.entry
                    && is_result(&ret)
                    && !matches!(
                        variants_of(&ret).unwrap()[0].1[0],
                        Ty::Struct(..) | Ty::Array(..)
                    );
                if matches!(ret, Ty::Struct(..))
                    && !entry_result
                    && (f.attrs.entry || f.attrs.interrupt.is_some() || f.attrs.kernel)
                {
                    return Err(err(
                        f.line,
                        "entry and handler functions cannot return resources",
                    ));
                }
                if f.attrs.gpu
                    && params
                        .iter()
                        .any(|p| matches!(&p.pty, PTy::Res(t) if *t == waker_ty()))
                {
                    return Err(Diag::new(
                        "capability",
                        f.line,
                        format!(
                            "`{}` takes a `Waker`: async code cannot run under `cap(gpu)` (RFC-0003 decision 12)",
                            f.name
                        ),
                    )
                    .with("cap", "gpu"));
                }
                if f.tasks.is_some() {
                    if let Some(p) = params
                        .iter()
                        .zip(&f.params)
                        .find(|(p, _)| p.by_ref || !matches!(p.pty, PTy::Val(_) | PTy::Res(_)))
                    {
                        return Err(err(
                            f.line,
                            format!(
                                "async fn `{}`: parameter `{}` must be a plain value or an owned resource (a task outlives its caller, so it cannot hold a borrow)",
                                f.name, p.1.name
                            ),
                        ));
                    }
                    let val = |t: Ty| PSig {
                        pty: PTy::Val(t),
                        mode: Mode::Let,
                        by_ref: false,
                    };
                    let op = |ps: Vec<PSig>, ret: Ty| Sig {
                        must_use: false,
                        params: ps,
                        ret,
                        ext: false,
                        ret_ref: None,
                        ret_view: false,
                        ret_kind: VKind::Elems,
                        ret_holds: false,
                    };
                    let mut start = vec![val(u32t())];
                    start.extend(params.iter().cloned());
                    let waker = PSig {
                        pty: PTy::Res(waker_ty()),
                        mode: Mode::Sink,
                        by_ref: false,
                    };
                    let name = &f.name;
                    sigs.insert(format!("{name}::start"), op(start, Ty::Unit));
                    sigs.insert(
                        format!("{name}::poll"),
                        op(vec![val(u32t()), waker], Ty::Bool),
                    );
                    sigs.insert(format!("{name}::cancel"), op(vec![val(u32t())], Ty::Unit));
                }
                sigs.insert(
                    f.name.clone(),
                    Sig {
                        params,
                        ret,
                        ext: false,
                        ret_ref,
                        must_use: false,
                        ret_view,
                        ret_kind,
                        ret_holds: false,
                    },
                );
            }
            Item::Extern {
                name,
                params,
                ret,
                attrs,
                must_use,
                line,
            } => {
                if params.iter().any(|p| {
                    p.mode != Mode::Let || matches!(p.ty, TyExpr::Slice(_) | TyExpr::Array(..))
                }) {
                    return Err(err(
                        *line,
                        "extern parameters are plain values or raw pointers",
                    ));
                }
                let ps: Vec<Ty> = params
                    .iter()
                    .map(|p| ir_ty(&p.ty, *line))
                    .collect::<R<_>>()?;
                if ps
                    .iter()
                    .any(|t| matches!(t, Ty::Struct(..)) || class_of(t).is_some())
                    || matches!(ir_ty(ret, *line), Ok(t) if class_of(&t).is_some() || matches!(t, Ty::Struct(..)))
                {
                    return Err(err(
                        *line,
                        "extern parameters are plain values or raw pointers",
                    ));
                }
                let ret = boundary::raw_word(ret, *line)?;
                if let Some((lib, _)) = &attrs.import {
                    // ADR-0030: `@rand_seed() -> u64` is the runtime's own routine in every
                    // image; an import of that name would let a library choose the `Map` seed.
                    if name == "rand_seed" {
                        return Err(err(
                            *line,
                            format!(
                                "`rand_seed` is the runtime's `Map` seed import and is never bound to a library: remove `#[import(c = \"{lib}\")]` or use another name"
                            ),
                        )
                        .with("rule", "runtime_import_signature"));
                    }
                    boundary::set_c_import(name);
                }
                // RFC-0011 4.5 (S4): an import whose result is not `()` is must-use by
                // default; `let _ = f();` discards it on purpose.
                let must_use = &(*must_use || (attrs.import.is_some() && ret != Ty::Unit));
                // The `Map` generator calls `@rand_seed() -> u64` and reuses a declaration the
                // source wrote: any other signature would hand it a seed of the wrong width
                // (ADR-0030).
                if name == "rand_seed" && (!ps.is_empty() || ret != u64t()) {
                    return Err(err(
                        *line,
                        "`rand_seed` is the runtime's `Map` seed import: declare it as `extern fn rand_seed() -> u64;` or use another name",
                    )
                    .with("rule", "runtime_import_signature"));
                }
                m.externs.push(ir::Extern {
                    name: format!("@{name}"),
                    params: ps.clone(),
                    ret: ret.clone(),
                    attrs: attrs.clone(),
                });
                sigs.insert(
                    name.clone(),
                    Sig {
                        params: ps
                            .into_iter()
                            .map(|t| PSig {
                                pty: PTy::Val(t),
                                mode: Mode::Let,
                                by_ref: false,
                            })
                            .collect(),
                        ret,
                        ext: true,
                        ret_ref: None,
                        ret_view: false,
                        must_use: *must_use,
                        ret_kind: VKind::Elems,
                        ret_holds: false,
                    },
                );
            }
            Item::Global {
                name,
                mutable,
                ty,
                init,
                line,
            } => {
                let (atomic, inner) = match ty {
                    TyExpr::Generic(g, t) if g == "Atomic" => {
                        let t = ir_ty(t, *line)?;
                        if matches!(t, Ty::Array(..)) {
                            return Err(err(
                                *line,
                                "`Atomic<T>` needs a scalar `T`; use a `global var` array accessed in `critical { }`",
                            ));
                        }
                        (true, t)
                    }
                    t => (false, ir_ty(t, *line)?),
                };
                if boundary::holds_c_ref(&inner) {
                    return Err(boundary::handle_escapes(
                        *line,
                        &format!("the global `{name}`"),
                    ));
                }
                let lit = global_init(init, &inner)?;
                m.globals.push(ir::Global {
                    name: format!("@{name}"),
                    ty: inner.clone(),
                    init: lit,
                    bytes: None,
                    elems: None,
                });
                globals.insert(
                    name.clone(),
                    GlobalInfo {
                        atomic,
                        mutable: *mutable,
                        ty: inner,
                    },
                );
            }
        }
    }
    IN_RC.with(|c| c.set(false));
    // RFC-0012 4.1 and section 5: an array const is one typed, naturally aligned `rodata`
    // object, read like an immutable global array; a table of text is one byte blob plus a
    // table of offsets and lengths (no load-time relocation, A6).
    CONST_TABLES.with(|c| c.borrow_mut().clear());
    // Emitted after the text literals (below).
    let mut const_data = Vec::new();
    for t in tables {
        match t {
            super::consts::Table::Scalars { name, ty, elems } => {
                const_data.push(ir::Global {
                    name: format!("@{name}"),
                    ty: ty.clone(),
                    init: ir::Lit::Int(0),
                    bytes: None,
                    elems: Some(elems),
                });
                globals.insert(
                    name.clone(),
                    GlobalInfo {
                        atomic: false,
                        mutable: false,
                        ty,
                    },
                );
                CONST_TABLES.with(|c| c.borrow_mut().insert(name, None));
            }
            super::consts::Table::Texts { name, texts } => {
                let (mut blob, mut offs) = (Vec::new(), Vec::new());
                for t in &texts {
                    offs.push(ir::Lit::Int(blob.len() as i128));
                    offs.push(ir::Lit::Int(t.len() as i128));
                    blob.extend_from_slice(t.as_bytes());
                }
                let tty = Ty::Array(Box::new(u32t()), offs.len() as u64);
                const_data.push(ir::Global {
                    name: format!("@{name}"),
                    ty: tty.clone(),
                    init: ir::Lit::Int(0),
                    bytes: None,
                    elems: Some(offs),
                });
                // Known to the lowering (an offset read from it can be kept across `await`);
                // the const pass lets no source name it except as `NAMES[i]`.
                globals.insert(
                    name.clone(),
                    GlobalInfo {
                        atomic: false,
                        mutable: false,
                        ty: tty,
                    },
                );
                const_data.push(ir::Global {
                    name: format!("@{name}.text"),
                    ty: Ty::Array(Box::new(u8t()), blob.len() as u64),
                    init: ir::Lit::Int(0),
                    bytes: Some(blob),
                    elems: None,
                });
                CONST_TABLES.with(|c| c.borrow_mut().insert(name, Some(texts.len() as u64)));
            }
        }
    }
    if resource("Utf8Error").is_some() {
        // RFC-0006 built-ins (the text library is linked): each takes `&[u8]` and gives a view of
        // it, so for the borrow checker they return a reference borrowed from that parameter.
        let bytes = || PSig {
            pty: PTy::Slice(u8t(), VKind::Elems),
            mode: Mode::Let,
            by_ref: true,
        };
        let sig = |ret, k, view: bool| Sig {
            params: vec![bytes()],
            ret,
            ext: false,
            ret_ref: view.then_some(false),
            ret_view: view,
            ret_kind: k,
            ret_holds: !view,
            must_use: false,
        };
        let r = |k| text_enum("Result", k, 0);
        sigs.insert(
            "text.from_utf8".into(),
            sig(r(VKind::Str)?, VKind::Str, false),
        );
        sigs.insert(
            "CStr.from_bytes_with_nul".into(),
            sig(r(VKind::CStr)?, VKind::CStr, false),
        );
        sigs.insert(
            "text.from_utf8_unchecked".into(),
            sig(ptr_to(u8t()), VKind::Str, true),
        );
    }
    // `async fn`s first, so the size of their state is known where `T::state_bytes()` is used.
    let mut fns: Vec<&FnDecl> = items
        .iter()
        .filter_map(|it| match it {
            Item::Fn(f) => Some(f),
            _ => None,
        })
        .collect();
    fns.sort_by_key(|f| f.tasks.is_none());
    let touches = global_touches(items, &fns, &globals, &sigs);
    contexts(&fns, &touches, &globals)?;
    // Globals borrowed across a foreign-reaching call that no export touches: the roots that
    // touch them check the entry guard.
    let mut guarded: HashSet<String> = HashSet::new();
    let mut guard_sites: Vec<(String, HashSet<usize>)> = Vec::new();
    // A root that may change the global checks the guard; one the compiler proved only reads
    // it may run under a shared borrow (an export that reads would conflict with a `&mut`
    // borrow and is rejected at compile time instead).
    let roots: Vec<(String, HashSet<String>)> = fns
        .iter()
        .filter(|f| f.attrs.entry || f.attrs.export.is_some())
        .map(|f| (format!("@{}", f.name), touches.writes[&f.name].clone()))
        .collect();
    let exempt: HashSet<String> = sigs
        .iter()
        .filter(|(n, s)| s.ext && runtime_import(n, s))
        .map(|(n, _)| format!("@{n}"))
        .chain(["@rand_seed".to_string()])
        .collect();
    for f in fns {
        IN_RC.with(|c| c.set(rc_fns.contains(&f.name)));
        let sig = &sigs[&f.name];
        let drop_writes: HashSet<String> = touches
            .drops
            .get(&f.name)
            .into_iter()
            .flatten()
            .flat_map(|d| touches.writes[d].iter().cloned())
            .collect();
        let drop_foreign: Vec<String> = touches
            .drops
            .get(&f.name)
            .into_iter()
            .flatten()
            .filter(|d| touches.foreign.contains(*d))
            .cloned()
            .collect();
        // Every name the body binds anywhere, `unsafe { … }` value blocks included.
        fn bound_names(stmts: &[Stmt], out: &mut HashSet<String>) {
            fn pat_names(p: &Pat, out: &mut HashSet<String>) {
                match p {
                    Pat::Bind(n) => {
                        out.insert(n.clone());
                    }
                    Pat::Variant(_, _, ps) => ps.iter().for_each(|p| pat_names(p, out)),
                    Pat::Wild | Pat::Unit => {}
                }
            }
            each_stmt(stmts, &mut |s| match s {
                Stmt::Let { name, .. } | Stmt::For { var: name, .. } => {
                    out.insert(name.clone());
                }
                Stmt::Match { arms, .. } => arms.iter().for_each(|(p, _)| pat_names(p, out)),
                _ => {}
            });
            let mut inner = Vec::new();
            each_expr(stmts, &mut |e| {
                if let ExprKind::UnsafeBlock(st, _) | ExprKind::Block(st, _) = &e.kind {
                    inner.push(st);
                }
            });
            for st in inner {
                bound_names(st, out);
            }
        }
        let mut bound = HashSet::new();
        bound_names(&f.body, &mut bound);
        let params: HashMap<String, bool> = f
            .params
            .iter()
            .zip(&sig.params)
            .filter(|(p, _)| !bound.contains(&p.name))
            .map(|(p, ps)| (p.name.clone(), ps.by_ref))
            .collect();
        let mut fx = Fx {
            chk_mode: std::cell::Cell::new(ChkMode::Normal),
            guard_lines: HashSet::new(),
            guarded: HashSet::new(),
            end_line: f.line,
            sigs: SigMap {
                base: &sigs,
                extra: Vec::new(),
            },
            no_heap: f.attrs.is_no_heap(),
            ui_thread: f.attrs.ui_thread,
            pending_indirect: None,
            c_copy: false,
            globals: &globals,
            touches: &touches,
            drop_writes,
            drop_foreign,
            params,
            blocks: Vec::new(),
            label: "entry".into(),
            insts: Vec::new(),
            n: 0,
            scopes: vec![HashMap::new()],
            scope_res: vec![Vec::new()],
            moved: Default::default(),
            owner_names: HashMap::new(),
            diverged: false,
            loops: Vec::new(),
            pending_label: None,
            elide: HashSet::new(),
            loop_moves: Vec::new(),
            ret: sig.ret.clone(),
            unsafe_depth: 0,
            gpu: f.attrs.gpu,
            kernel: f.attrs.kernel,
            cand,
            reading_ref: false,
            class_ctx: false,
            res_dest: None,
            borrow_res: HashSet::new(),
            ref_params: Default::default(),
            ret_ref: None,
            ret_view: sig.ret_view,
            ret_kind: sig.ret_kind,
            ref_roots: HashMap::new(),
            ref_mut: HashMap::new(),
            chk_unknown: HashSet::new(),
            no_ref_moves: std::cell::Cell::new(false),
            shadowed_refs: vec![Vec::new()],
            scoped_refs: vec![Vec::new()],
            critical_depth: 0,
            in_storage: false,
            raw_place: false,
            entry_allocs: Vec::new(),
            must: HashMap::new(),
            used: HashSet::new(),
            val_owner: HashMap::new(),
            stmt_moved: HashSet::new(),
            task: f.tasks.map(|_| TaskCx {
                fields: Vec::new(),
                field_of: HashMap::new(),
                states: Vec::new(),
            }),
            in_match: 0,
            in_for: 0,
            in_value: 0,
            stmt_owned: false,
            cur_params: Vec::new(),
            join_depth: Vec::new(),
            val_names: HashMap::new(),
            view_lens: HashMap::new(),
            c_ptr_result: c_library() && f.attrs.export.is_some() && c_pointer_sized(&sig.ret),
            bk_sites: Vec::new(),
            bk_calls: Vec::new(),
            bk_want: None,
            bk_keep: HashMap::new(),
            bk_slots: HashSet::new(),
            bk_owned_args: HashSet::new(),
            bk_scope_slots: vec![Vec::new()],
            bk_temps: Vec::new(),
            bk_loop_temps: Vec::new(),
            bk_close_line: 0,
        };
        let mut params = Vec::new();
        if fx.task.is_some() {
            // Parameters are the first fields of the state, in order (`T::start` stores them).
            for (p, ps) in f.params.iter().zip(&sig.params) {
                let b = match &ps.pty {
                    PTy::Val(t) => Binding::Slot(fx.slot(t.clone(), f.line), t.clone(), false),
                    PTy::Res(t) => {
                        let s = fx.slot(t.clone(), f.line);
                        fx.own(&p.name, &s, t, false)
                    }
                    _ => unreachable!("checked with the signature"),
                };
                fx.bind(&p.name, b);
            }
            fx.label = fx.fresh("start");
            let (start, live) = (fx.label.clone(), fx.live_state());
            fx.task.as_mut().unwrap().states.push((start, live));
        }
        for (p, ps) in f.params.iter().zip(&sig.params) {
            if fx.task.is_some() {
                break;
            }
            // `.` never appears in generated names, so parameters cannot collide with temporaries.
            let v = format!("%arg.{}", p.name);
            let inout = ps.mode == Mode::Inout;
            match &ps.pty {
                PTy::Val(t) if !inout => {
                    fx.bind(&p.name, Binding::Value(v.clone(), t.clone()));
                    params.push((v, t.clone()));
                }
                PTy::Val(t) | PTy::Arr(t) => {
                    fx.bind(&p.name, Binding::Slot(v.clone(), t.clone(), inout));
                    params.push((v, ptr_to(t.clone())));
                }
                PTy::Slice(et, k) => {
                    let len = format!("{v}.len");
                    fx.bind(
                        &p.name,
                        Binding::Slice(v.clone(), et.clone(), len.clone(), inout, *k),
                    );
                    params.push((v, ptr_to(et.clone())));
                    params.push((len, u32t()));
                }
                PTy::Res(t) => {
                    // A `sink` parameter is owned (dropped at the end unless moved on), except the
                    // destructor's own parameter, which is being destroyed right now.
                    let Ty::Struct(tyname, _) = t else {
                        unreachable!()
                    };
                    let is_own_dtor =
                        resource(tyname).and_then(|i| i.drop).as_deref() == Some(f.name.as_str());
                    let b = if ps.mode == Mode::Sink && !is_own_dtor {
                        let b = fx.own(&p.name, &v, t, false);
                        // RFC-0005 S4: a by-value `Result` parameter must be used, like a `let`.
                        if let Binding::Res { owner: Some(o), .. } = &b
                            && must_use(t)
                        {
                            fx.must.insert(o.clone(), (format!("`{}`", p.name), f.line));
                        }
                        b
                    } else {
                        Binding::Res {
                            slot: v.clone(),
                            ty: t.clone(),
                            mutable: inout,
                            owner: None,
                        }
                    };
                    fx.bind(&p.name, b);
                    params.push((v, ptr_to(t.clone())));
                }
            }
        }
        if matches!(sig.ret, Ty::Struct(..)) {
            // `.` never appears in source names, so this cannot collide with a parameter.
            params.push(("%ret.out".to_string(), ptr_to(sig.ret.clone())));
        }
        if sig.ret_view {
            params.push(("%ret.len".to_string(), ptr_to(u32t())));
        }
        let bk_params = if fx.task.is_some() {
            Vec::new()
        } else {
            bk_param_kinds(&f.name, sig)
        };
        // Reference parameters are recorded after binding (binding a name clears its ref-ness).
        for (p, ps) in f.params.iter().zip(&sig.params) {
            if ps.by_ref {
                fx.ref_params.insert(p.name.clone());
                fx.ref_roots.insert(p.name.clone(), vec![p.name.clone()]);
                fx.ref_mut.insert(p.name.clone(), ps.mode == Mode::Inout);
                if let Some(m) = sig.ret_ref {
                    fx.ret_ref = Some((m, p.name.clone()));
                }
            }
        }
        if let (Some(m), None) = (sig.ret_ref, &fx.ret_ref) {
            // Returns `&'static str` (no reference parameter): only literals (see `return_ref`).
            fx.ret_ref = Some((m, String::new()));
        }
        if cand == Candidate::A {
            fx.check_borrows(&f.body)?;
        }
        fx.stmts(&f.body)?;
        if !fx.diverged {
            // `storage.dead` at the end of the body names its last statement's line.
            fx.bk_close_line = f.body.last().map_or(f.line, bk_stmt_line);
            let r = fx.emit_drops(0, f.line);
            fx.bk_close_line = 0;
            r?;
        }
        // Falling off the end: unit functions return; others trap (no return value on that path).
        let term = if fx.ret == Ty::Unit {
            fx.ret_term(None, f.line)
        } else {
            Term::Trap(None)
        };
        let end_line = f.line;
        fx.finish(term, end_line, String::new());
        let allocs = std::mem::take(&mut fx.entry_allocs);
        if let Some(mut cx) = fx.task.take() {
            let n = TASKS.with(|t| t.borrow()[&f.name].slots);
            let names: Vec<String> = cx.states.iter().map(|(l, _)| l.clone()).collect();
            let mut entry = task_entry(&f.name, n, &names, f.line);
            entry.insts.splice(5..5, allocs);
            // While the task runs, its slot is marked running: a `poll`, `cancel` or `start` of
            // the same slot reached from inside it (a leaf, a destructor, the task itself)
            // traps instead of destroying state that is in use.
            entry.insts.push(inst(
                "%task.running",
                Op::Const(u32t(), ir::Lit::Int(TASK_RUNNING as i128)),
                f.line,
            ));
            entry.insts.push(inst(
                "",
                Op::Store("%task.tag".into(), "%task.running".into()),
                f.line,
            ));
            fx.blocks.insert(0, entry);
            fx.blocks.push(trap_block(f.line));
            // RFC-0013: the check sees the state machine before `keep_across_await`, whose
            // rewrite recomputes only addresses of `rodata` and reloads plain integers (no loan
            // on Onuri memory); the straight-through suspend edges stand for that rewrite
            // (§5.3, "The graph of a task"). Erase the markers before it.
            let first = fx.blocks[1].label.clone();
            let (sites, calls, locals) = fx.bk_take(&first, 0);
            let poll_params = vec![borrowck::ArgKind::Value, borrowck::ArgKind::Shared];
            let mut poll = ir::Func {
                name: format!("@{}.poll", f.name),
                params: vec![
                    ("%task.slot".into(), u32t()),
                    ("%task.w".into(), ptr_to(waker_ty())),
                ],
                ret: Ty::Bool,
                attrs: f.attrs.clone(),
                blocks: std::mem::take(&mut fx.blocks),
                line: f.line,
            };
            let ren = borrowck::hand_over(&mut poll, sites, calls, locals, poll_params);
            fx.blocks = poll.blocks;
            if !ren.is_empty() {
                let names: Vec<(String, String)> = fx
                    .val_names
                    .iter()
                    .filter(|(k, _)| ren.contains_key(k.as_str()))
                    .map(|(k, v)| (ren[k].clone(), v.clone()))
                    .collect();
                fx.val_names.extend(names);
                for ps in fx.view_lens.values_mut() {
                    for p in ps.iter_mut() {
                        if let Some(r) = ren.get(p.as_str()) {
                            p.clone_from(r);
                        }
                    }
                }
            }
            // May add plain fields to the state (the values it keeps for views of literals).
            let kept = keep_across_await(
                &mut fx.blocks,
                &fx.val_names,
                &fx.view_lens,
                fx.sigs.base,
                fx.globals,
                &mut cx,
            )?;
            borrowck::rewrote(&format!("@{}.poll", f.name), kept.inserted, kept.renamed);
            borrowck::lost_in(&format!("@{}.poll", f.name));
            let mut fields = vec![u32t()];
            fields.extend(cx.fields.iter().cloned());
            let state = Ty::Struct(format!("{}.state", f.name), fields);
            if has_ptr(&state) {
                return Err(err(
                    f.line,
                    format!(
                        "async fn `{}`: a pointer or a view would be part of the task's state; in this slice a task keeps only plain values and owned resources",
                        f.name
                    ),
                ));
            }
            TASKS.with(|t| {
                t.borrow_mut().get_mut(&f.name).unwrap().state = Some(state.clone());
            });
            let attrs = ir::Attrs {
                nonblocking: true,
                ..f.attrs.clone()
            };
            m.fns.push(ir::Func {
                name: format!("@{}.poll", f.name),
                params: vec![
                    ("%task.slot".into(), u32t()),
                    ("%task.w".into(), ptr_to(waker_ty())),
                ],
                ret: Ty::Bool,
                attrs: attrs.clone(),
                blocks: fx.blocks,
                line: f.line,
            });
            m.fns
                .push(task_cancel(&f.name, n, &cx.states, attrs.clone(), f.line));
            m.fns
                .push(task_start(&f.name, n, &sig.params, attrs, f.line));
            // `#[tasks(N)]`: the pool of N task states is one object (RFC-0012 4.1).
            let pool = Ty::Array(Box::new(state), n);
            fits_target(&pool, f.line)?;
            m.globals.push(ir::Global {
                name: format!("@{}.tasks", f.name),
                ty: pool,
                init: ir::Lit::Int(0),
                bytes: None,
                elems: None,
            });
            guarded.extend(fx.guarded);
            guard_sites.push((format!("@{}.poll", f.name), fx.guard_lines));
            continue;
        }
        guarded.extend(std::mem::take(&mut fx.guarded));
        let guard_lines = std::mem::take(&mut fx.guard_lines);
        let shift = allocs.len();
        fx.blocks[0].insts.splice(0..0, allocs);
        let first = fx.blocks[0].label.clone();
        let (sites, calls, locals) = fx.bk_take(&first, shift);
        let mut func = ir::Func {
            name: format!("@{}", f.name),
            params,
            ret: match sig.ret {
                Ty::Struct(..) => Ty::Unit,
                ref t => t.clone(),
            },
            attrs: f.attrs.clone(),
            blocks: fx.blocks,
            line: f.line,
        };
        // RFC-0013 §4.3: keep the marked IR for the check, and erase the markers before the
        // IR leaves the frontend.
        borrowck::hand_over(&mut func, sites, calls, locals, bk_params);
        if f.attrs.is_no_heap() {
            colls::check_r2(&func, &sig.ret)?;
        }
        if f.attrs.entry && is_result(&sig.ret) {
            let before = func.name.clone();
            m.fns.push(entry_wrapper(&mut func, &sig.ret));
            borrowck::renamed(&before, &func.name);
        }
        if !guard_lines.is_empty() {
            guard_sites.push((func.name.clone(), guard_lines));
        }
        m.fns.push(func);
    }
    IN_RC.with(|c| c.set(false));
    for it in items {
        match it {
            Item::Class { name, .. } => m.fns.push(release_func(name)),
            Item::Resource { name, .. } | Item::Struct { name, .. } => {
                let info = resource(name).expect("registered");
                if info.glue.as_deref() == Some(format!("@drop.{name}").as_str()) {
                    m.fns.push(drop_glue(name, &info));
                }
            }
            _ => {}
        }
    }
    // Enums (user and built-in instances) that own resources: destroy the active variant's payloads.
    let mut enums: Vec<(String, ResInfo)> = RESOURCES.with(|r| {
        r.borrow()
            .iter()
            .filter(|(_, i)| i.variants.is_some() && i.glue.is_some())
            .map(|(n, i)| (n.clone(), i.clone()))
            .collect()
    });
    enums.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, info) in enums {
        m.fns.push(enum_glue(&name, &info));
    }
    // Text literals: read-only static bytes, one global per distinct literal (RFC-0006 4.2).
    for (k, bs) in TEXTS.with(|t| t.take()).into_iter().enumerate() {
        m.globals.push(ir::Global {
            name: text_name(k),
            ty: Ty::Array(Box::new(u8t()), bs.len() as u64),
            init: ir::Lit::Int(0),
            bytes: Some(bs),
            elems: None,
        });
    }
    // Const tables (RFC-0012 4.1): typed rodata, after the text literals, so a backend aligns
    // each one after bytes of any length.
    m.globals.extend(const_data);
    colls::emit(&mut m);
    if !guarded.is_empty() {
        m.globals.push(ir::Global {
            name: GUARD.into(),
            ty: u32t(),
            init: ir::Lit::Int(0),
            bytes: None,
            elems: None,
        });
        let checked: Vec<String> = roots
            .into_iter()
            .filter(|(_, r)| r.contains("*") || guarded.iter().any(|g| r.contains(g)))
            .map(|(n, _)| n)
            .collect();
        guard_calls(&mut m, &guard_sites, &exempt);
        guard_roots(&mut m, &checked);
    }
    m.c_library = c_library();
    m.std_colls = true;
    // Every class's object layout, by name: a class value is a pointer to the name-only
    // spelling (`class_ptr`), which the verifier and the backends resolve through these
    // definitions (ADR-0038 decision 8), also for a class the program never allocates.
    let mut classes: Vec<String> = CLASSES.with(|c| c.borrow().keys().cloned().collect());
    classes.sort();
    for name in classes {
        if let Ty::Struct(n, fs) = class_object(&name) {
            m.struct_defs.push((n, fs));
        }
    }
    boundary::gpu_layout_check(&m)?;
    // N2d: foreign code may pass null for a function-pointer parameter.
    boundary::entry_null_checks(&mut m);
    m.erase_source_types();
    Ok(m)
}

/// Contexts of the whole program (RFC-0012 §4.7.3) that the frontend checks with source lines:
/// a kernel (or `cap(gpu)` code) names no `global var`, `Atomic` ones included
/// (`global_in_kernel`); interrupt context touches no heap-collection global
/// (`heap_global_in_interrupt`). Rule S's thread rule needs the target and is in `check`.
fn contexts(fns: &[&FnDecl], touches: &Touches, globals: &HashMap<String, GlobalInfo>) -> R<()> {
    for f in fns {
        // R2: naming a global that holds a heap type names that type.
        if f.attrs.is_no_heap() {
            let mut heap = None;
            each_expr(&f.body, &mut |e| {
                if let ExprKind::Var(n) = &e.kind
                    && heap.is_none()
                    && let Some(t) = globals.get(n).and_then(|g| colls::heap_in(&g.ty))
                {
                    heap = Some((n.clone(), t, e.line));
                }
            });
            if let Some((g, t, line)) = heap {
                let cap = if f.attrs.gpu { "gpu" } else { "no_heap" };
                return Err(Diag::new(
                    "capability",
                    line,
                    format!(
                        "`{}` is `{cap}` and names the global `{g}`, which holds the heap type `{t}` (RFC-0007 R2)",
                        f.name
                    ),
                )
                .with("cap", cap)
                .with("fn", f.name.clone())
                .with("type", t));
            }
        }
        if f.attrs.kernel || f.attrs.gpu {
            let mut any: Vec<&String> = touches.any[&f.name].iter().collect();
            any.sort();
            if let Some(g) = any.first() {
                return Err(Diag::new(
                    "capability",
                    f.line,
                    format!(
                        "`{}` runs in kernel context and names the `global var` `{g}` (directly or through a call): kernel lanes run at once on the device, so kernels name no global, `Atomic` ones included; pass device data as kernel parameters",
                        f.name
                    ),
                )
                .with("rule", "global_in_kernel")
                .with("global", g.as_str()));
            }
        }
        if f.attrs.interrupt.is_some() {
            let mut heap: Vec<&String> = touches.reads[&f.name]
                .iter()
                .filter(|g| {
                    globals
                        .get(g.as_str())
                        .is_some_and(|i| colls::heap_in(&i.ty).is_some())
                })
                .collect();
            heap.sort();
            if let Some(g) = heap.first() {
                return Err(Diag::new(
                    "capability",
                    f.line,
                    format!(
                        "interrupt handler `{}` touches `{g}`, a global holding a heap collection (directly or through a call): the allocator is not interrupt-safe, and `critical` around a growth would be an unbounded pause (E5); keep interrupt state in a Fixed collection",
                        f.name
                    ),
                )
                .with("rule", "heap_global_in_interrupt")
                .with("global", g.as_str()));
            }
        }
    }
    Ok(())
}

/// Trap code for an `Err` returned from `#[entry]` (RFC-0005 section 4.8).
pub const TRAP_ENTRY_ERR: u32 = 1;

/// RFC-0005: `#[entry] fn main() -> Result<T, E>`. The body becomes `@main.body` (no longer the
/// entry); the returned `@main` calls it and gives the `Ok` payload, or traps with
/// [`TRAP_ENTRY_ERR`] on `Err`. Under `panic=abort` (hosted) that is a non-zero exit; under
/// `panic=halt` (`no_heap`) it is the panic path.
fn entry_wrapper(body: &mut ir::Func, rt: &Ty) -> ir::Func {
    let name = body.name.clone();
    body.name = format!("{name}.body");
    let mut attrs = body.attrs.clone();
    body.attrs.entry = false;
    attrs.bound = None;
    let t_ok = variants_of(rt).unwrap()[0].1[0].clone();
    let inst = |d: &str, op| Inst {
        dest: Some(d.into()),
        op,
        line: body.line,
    };
    let insts = vec![
        inst("%r", Op::StackAlloc(rt.clone())),
        Inst {
            dest: None,
            op: Op::Call(body.name.clone(), vec!["%r".into()]),
            line: body.line,
        },
        inst("%tp", Op::FieldAddr("%r".into(), 0)),
        inst("%tag", Op::Load("%tp".into())),
        inst("%zero", Op::Const(u32t(), ir::Lit::Int(0))),
        inst("%ok", Op::Cmp(CmpOp::Eq, "%tag".into(), "%zero".into())),
    ];
    let mut ok = Vec::new();
    let ret = if t_ok == Ty::Unit {
        None
    } else {
        ok.push(inst("%vp", Op::FieldAddr("%r".into(), 1)));
        ok.push(inst("%v", Op::Load("%vp".into())));
        Some("%v".to_string())
    };
    let block = |label: &str, insts, term| ir::Block {
        label: label.into(),
        params: Vec::new(),
        insts,
        term,
        term_line: body.line,
    };
    ir::Func {
        name,
        params: Vec::new(),
        ret: t_ok,
        attrs,
        blocks: vec![
            block(
                "entry",
                insts,
                Term::CondBr("%ok".into(), ("ok".into(), vec![]), ("err".into(), vec![])),
            ),
            block("ok", ok, Term::Ret(ret)),
            block("err", Vec::new(), Term::Trap(Some(TRAP_ENTRY_ERR))),
        ],
        line: body.line,
    }
}

/// State tag of a task slot while its poll runs. No state has this tag, so every task
/// operation on the slot traps.
const TASK_RUNNING: u32 = u32::MAX;

fn inst(dest: &str, op: Op, line: usize) -> Inst {
    Inst {
        dest: (!dest.is_empty()).then(|| dest.to_string()),
        op,
        line,
    }
}

fn trap_block(line: usize) -> ir::Block {
    ir::Block {
        label: "task.bad".into(),
        params: Vec::new(),
        insts: Vec::new(),
        term: Term::Trap(None),
        term_line: line,
    }
}

/// Entry block of a task function: `%task.st` points at slot `%task.slot` of the pool (bounds
/// checked) and `%task.tag` at its state tag; then it switches on the tag to the block of each
/// state (tag k + 1 for `states[k]`). Tag 0 (empty slot) or any other tag traps.
fn task_entry(name: &str, n: u64, states: &[String], line: usize) -> ir::Block {
    let k = |l: &str| (l.to_string(), Vec::new());
    ir::Block {
        label: "entry".into(),
        params: Vec::new(),
        insts: vec![
            inst("%task.pool", Op::GlobalAddr(format!("@{name}.tasks")), line),
            inst("%task.n", Op::Const(u32t(), ir::Lit::Int(n as i128)), line),
            inst(
                "",
                Op::BoundsCheck("%task.slot".into(), "%task.n".into()),
                line,
            ),
            inst(
                "%task.st",
                Op::ElemAddr("%task.pool".into(), "%task.slot".into()),
                line,
            ),
            inst("%task.tag", Op::FieldAddr("%task.st".into(), 0), line),
            inst("%task.cur", Op::Load("%task.tag".into()), line),
        ],
        term: Term::Switch(
            "%task.cur".into(),
            k("task.bad"),
            states
                .iter()
                .enumerate()
                .map(|(i, l)| (i as i128 + 1, k(l)))
                .collect(),
        ),
        term_line: line,
    }
}

/// RFC-0003 a2 on the lowered poll function of a task. Its entry switches on the state tag to
/// the start block or to the block that resumes a suspension. Locals live in the task state,
/// but an SSA value (a pointer, a view's length) does not: one defined before an `await` and
/// used after it is undefined when the task resumes. Such a value is defined on every path when
/// the body runs straight through (the entry goes only to the start block) but not once the
/// entry may also jump to a resume block. Comparing the two finds exactly the values a
/// suspension loses, whatever names, copies or shadowing the source used.
///
/// A lost value is kept, not rejected, when it belongs to a view of a text literal (RFC-0006):
/// such a view points into read-only static data, which outlives every task and never changes.
/// Its pointer must be derived from the literal's `global.addr` through `elem.addr` /
/// `field.addr` alone (see `literal_ptr`: no block parameter, so a value that may come from
/// another view on some path is rejected, and no call or load); it is computed again after the
/// `await`. Its length, and the offsets the pointer was computed with, are plain integers: a
/// constant is computed again, any other is stored in a new field of the task state where it is
/// defined and loaded after the `await`. The state keeps no pointer. A length is kept only if
/// every view bound with it is a view of a literal. Any other lost value is rejected
/// (`a2_borrow_across_await`).
///
/// Why the kept values are exact: execution across polls follows a path of the straight-through
/// graph, on which every definition dominates its uses. So between the last definition of a
/// pointer and its use no operand of that definition is defined again (the pointer would be
/// too), and `elem.addr p, i` computed again from the latest `p` and `i`, or the latest stored
/// `i`, is the value the straight-through run uses.
///
/// A saved integer is a snapshot of an SSA value, stored where that value is defined and never
/// read again from the memory it came from. If the offset was loaded from a global, the
/// snapshot is unaffected by later writes to that global. If it was loaded from a stack slot,
/// the snapshot is unaffected when that slot is gone or reused by a later poll. The type of the
/// load only tells which field type to give the snapshot.
fn keep_across_await(
    blocks: &mut [ir::Block],
    names: &HashMap<String, String>,
    view_lens: &HashMap<String, Vec<String>>,
    sigs: &HashMap<String, Sig>,
    globals: &HashMap<String, GlobalInfo>,
    cx: &mut TaskCx,
) -> R<Kept> {
    // (block, instruction or `None` for the terminator, lost value, line)
    let mut lost: Vec<(usize, Option<usize>, String, usize)> = Vec::new();
    let mut seen: HashSet<(usize, Option<usize>, String)> = HashSet::new();
    // Per block: values defined on every path into it once the entry may resume (`None`: not
    // reached).
    let full: Vec<Option<HashSet<String>>>;
    {
        let idx: HashMap<&str, usize> = blocks
            .iter()
            .enumerate()
            .map(|(i, b)| (b.label.as_str(), i))
            .collect();
        let succ = |b: &ir::Block, straight: bool| -> Vec<usize> {
            let labels: Vec<&str> = match &b.term {
                Term::Br(l, _) => vec![l],
                Term::CondBr(_, (a, _), (c, _)) => vec![a, c],
                Term::Switch(_, (d, _), cases) => {
                    let mut v = vec![d.as_str()];
                    v.extend(cases.iter().map(|(_, (l, _))| l.as_str()));
                    // The entry's default traps; its first case is the start state.
                    if straight && b.label == "entry" {
                        v.truncate(2);
                    }
                    v
                }
                Term::Ret(_) | Term::Trap(_) => vec![],
            };
            labels
                .into_iter()
                .filter_map(|l| idx.get(l).copied())
                .collect()
        };
        // Values defined on every path into each block (`None`: not reached).
        let defined_in = |straight: bool| -> Vec<Option<HashSet<&str>>> {
            let mut ins: Vec<Option<HashSet<&str>>> = vec![None; blocks.len()];
            // The poll function's parameters are defined everywhere.
            ins[0] = Some(HashSet::from(["%task.slot", "%task.w"]));
            let mut changed = true;
            while changed {
                changed = false;
                for (i, b) in blocks.iter().enumerate() {
                    let Some(mut out) = ins[i].clone() else {
                        continue;
                    };
                    out.extend(block_defs(b));
                    for s in succ(b, straight) {
                        let next = match &ins[s] {
                            None => out.clone(),
                            Some(cur) => cur.intersection(&out).copied().collect(),
                        };
                        if ins[s].as_ref() != Some(&next) {
                            ins[s] = Some(next);
                            changed = true;
                        }
                    }
                }
            }
            ins
        };
        let (straight, fl) = (defined_in(true), defined_in(false));
        for (i, b) in blocks.iter().enumerate() {
            let Some(fu) = &fl[i] else {
                continue;
            };
            // Not reached straight through (code after a `return` or `break`) but reached from
            // a resume block: every value defined before it counts as defined straight through,
            // so a use the full graph does not define is one a suspension loses.
            let st = straight[i].as_ref();
            // A value defined in this block is defined before its uses here (SSA order).
            let here = block_defs(b);
            let uses = b
                .insts
                .iter()
                .enumerate()
                .map(|(k, i)| (Some(k), crate::check::operands(&i.op), i.line))
                .chain(std::iter::once((None, term_uses(&b.term), b.term_line)));
            for (at, ops, line) in uses {
                for v in ops {
                    if !here.contains(v)
                        && st.is_none_or(|st| st.contains(v))
                        && !fu.contains(v)
                        && seen.insert((i, at, v.to_string()))
                    {
                        lost.push((i, at, v.to_string(), line));
                    }
                }
            }
        }
        full = fl
            .into_iter()
            .map(|s| s.map(|s| s.into_iter().map(str::to_string).collect()))
            .collect();
    }
    if lost.is_empty() {
        return Ok(Kept::default());
    }

    // Where each value is defined: block and instruction (`None`: a block parameter).
    let mut def: HashMap<String, (usize, Option<usize>)> = HashMap::new();
    for (bi, b) in blocks.iter().enumerate() {
        for (p, _) in &b.params {
            def.insert(p.clone(), (bi, None));
        }
        for (k, i) in b.insts.iter().enumerate() {
            if let Some(d) = &i.dest {
                def.insert(d.clone(), (bi, Some(k)));
            }
        }
    }
    let mut spill: Vec<(String, Ty)> = Vec::new();
    let mut inserts: Vec<(usize, usize, Vec<Inst>)> = Vec::new();
    let mut renames: Vec<(usize, Option<usize>, String, String)> = Vec::new();
    {
        let bl: &[ir::Block] = blocks;
        let d = Defs {
            blocks: bl,
            def: &def,
            sigs,
            globals,
        };
        // A view's length whose every view is a view of a literal.
        let literal_len = |v: &str| {
            view_lens
                .get(v)
                .is_some_and(|ps| ps.iter().all(|p| literal_ptr(p, &d)))
        };
        let mut skip: HashSet<String> = HashSet::new();
        for (_, _, v, line) in &lost {
            if literal_ptr(v, &d) || literal_len(v) {
                continue;
            }
            // RFC-0013 §8.1's agreement test: record it and leave the use as it is.
            if borrowck::lost(v, *line) {
                skip.insert(v.clone());
                continue;
            }
            let what = names
                .get(v)
                .map_or("a value".to_string(), |n| format!("`{n}`"));
            let kind = if names.contains_key(v) {
                "is a reference or view and is"
            } else {
                "is"
            };
            let from = def
                .get(v)
                .and_then(|(b, k)| bl[*b].insts.get((*k)?))
                .map(|i| format!(" (bound on line {})", i.line))
                .unwrap_or_default();
            return Err(err(
                *line,
                format!(
                    "{what}{from} {kind} still in use after an `await`; a task keeps only plain values, owned resources and views of text literals across `await` (RFC-0003 a2). Bind it again after the `await`, or keep the length or an index instead"
                ),
            )
            .with("rule", "a2_borrow_across_await"));
        }
        lost.retain(|(_, _, v, _)| !skip.contains(v));
        let int_of = |v: &str| int_ty(v, cx, &d);
        let mut fresh = 0usize;
        let mut sites: Vec<(usize, Option<usize>)> =
            lost.iter().map(|(b, a, ..)| (*b, *a)).collect();
        sites.dedup();
        for (bi, at) in sites {
            let b = &bl[bi];
            let pos = at.unwrap_or(b.insts.len());
            let before: HashSet<&str> = b
                .params
                .iter()
                .map(|(p, _)| p.as_str())
                .chain(b.insts[..pos].iter().filter_map(|i| i.dest.as_deref()))
                .collect();
            let fu = full[bi].as_ref().expect("a lost use is reached");
            let avail = |v: &str| before.contains(v) || fu.contains(v);
            let mut s = Site {
                avail: &avail,
                d: &d,
                int_ty: &int_of,
                view: None,
                memo: HashMap::new(),
                out: Vec::new(),
                line: at.map_or(b.term_line, |k| b.insts[k].line),
            };
            for (_, _, v, _) in lost.iter().filter(|(b2, a2, ..)| *b2 == bi && *a2 == at) {
                s.view = names.get(v).cloned();
                let r = regen(v, &mut s, &mut spill, &mut fresh)?;
                renames.push((bi, at, v.clone(), r));
            }
            inserts.push((bi, pos, s.out));
        }
    }
    let mut kept = Kept::default();
    for (v, t) in &spill {
        cx.fields.push(t.clone());
        let k = cx.fields.len() as u32;
        let line = blocks[0].term_line;
        let slot = inst(&keep_slot(v), Op::FieldAddr("%task.st".into(), k), line);
        kept.inserted.push(slot.clone());
        blocks[0].insts.push(slot);
        let (bi, at) = def[v];
        let (pos, line) = match at {
            Some(k) => (k + 1, blocks[bi].insts[k].line),
            None => (0, blocks[bi].term_line),
        };
        inserts.push((
            bi,
            pos,
            vec![inst("", Op::Store(keep_slot(v), v.clone()), line)],
        ));
    }
    for (bi, at, from, to) in renames {
        let ops: Vec<&mut String> = match at {
            Some(k) => crate::check::operands_mut(&mut blocks[bi].insts[k].op),
            None => term_uses_mut(&mut blocks[bi].term),
        };
        for o in ops {
            if *o == from {
                o.clone_from(&to);
            }
        }
        // `to` is fresh (`%keep.N`), or `from` itself when it is still defined there.
        if to != from {
            kept.renamed.push((to, from));
        }
    }
    // Last position first, so the earlier positions stay valid.
    inserts.sort_by_key(|(b, p, _)| std::cmp::Reverse((*b, *p)));
    for (bi, pos, is) in inserts {
        kept.inserted.extend(is.iter().cloned());
        blocks[bi].insts.splice(pos..pos, is);
    }
    Ok(kept)
}

/// What `keep_across_await` did to a poll function, for the loan tracker's marked IR
/// (`borrowck::rewrote`): the instructions it inserted, and each fresh name with the value it
/// replaced at a use.
#[derive(Default)]
struct Kept {
    inserted: Vec<Inst>,
    renamed: Vec<(String, String)>,
}

/// One use of lost values in `keep_across_await`: the instructions that compute them again
/// before it.
struct Site<'a> {
    avail: &'a dyn Fn(&str) -> bool,
    d: &'a Defs<'a>,
    int_ty: &'a dyn Fn(&str) -> Option<Ty>,
    /// The source name of the lost value being computed again, for messages.
    view: Option<String>,
    memo: HashMap<String, String>,
    out: Vec<Inst>,
    line: usize,
}

/// `v` at a use after an `await`: itself if it is defined there, else computed again (a
/// constant, the address of a literal and addresses derived from it) or loaded from the state
/// (any other integer; it is added to `spill`).
fn regen(v: &str, s: &mut Site, spill: &mut Vec<(String, Ty)>, fresh: &mut usize) -> R<String> {
    if (s.avail)(v) {
        return Ok(v.to_string());
    }
    if let Some(r) = s.memo.get(v) {
        return Ok(r.clone());
    }
    let op = match s.d.op(v) {
        Some(op @ (Op::Const(..) | Op::GlobalAddr(_))) => op.clone(),
        Some(Op::ElemAddr(p, i)) if literal_ptr(v, s.d) => {
            let (p, i) = (p.clone(), i.clone());
            Op::ElemAddr(regen(&p, s, spill, fresh)?, regen(&i, s, spill, fresh)?)
        }
        Some(Op::FieldAddr(p, k)) if literal_ptr(v, s.d) => {
            let (p, k) = (p.clone(), *k);
            Op::FieldAddr(regen(&p, s, spill, fresh)?, k)
        }
        _ => {
            let Some(t) = (s.int_ty)(v) else {
                let what = s
                    .view
                    .as_ref()
                    .map_or("a view of a text literal".to_string(), |n| format!("`{n}`"));
                return Err(err(
                    s.line,
                    format!(
                        "{what} is still in use after an `await`, but a value it is computed from cannot be kept in the task state (RFC-0003 a2); bind the view again after the `await`"
                    ),
                )
                .with("rule", "a2_borrow_across_await"));
            };
            if !spill.iter().any(|(w, _)| w == v) {
                spill.push((v.to_string(), t));
            }
            Op::Load(keep_slot(v))
        }
    };
    *fresh += 1;
    let r = format!("%keep.{fresh}");
    s.out.push(inst(&r, op, s.line));
    s.memo.insert(v.to_string(), r.clone());
    Ok(r)
}

/// Where each value of a function is defined: block and instruction (`None`: a block parameter).
struct Defs<'a> {
    blocks: &'a [ir::Block],
    def: &'a HashMap<String, (usize, Option<usize>)>,
    /// Signatures, for the type a call returns.
    sigs: &'a HashMap<String, Sig>,
    /// Globals of the program, for the type a global holds.
    globals: &'a HashMap<String, GlobalInfo>,
}

impl<'a> Defs<'a> {
    /// The instruction that defines `v` (`None` for a block parameter).
    fn op(&self, v: &str) -> Option<&'a Op> {
        let (b, k) = self.def.get(v)?;
        Some(&self.blocks[*b].insts[(*k)?].op)
    }
    fn param_ty(&self, v: &str) -> Option<Ty> {
        let (b, None) = self.def.get(v)? else {
            return None;
        };
        let p = self.blocks[*b].params.iter().find(|(p, _)| p == v)?;
        Some(p.1.clone())
    }
    /// The type the function `@f` (IR name) returns, if it returns a value.
    fn ret_ty(&self, f: &str) -> Option<Ty> {
        let f = f.strip_prefix('@')?;
        self.sigs
            .iter()
            .find(|(n, _)| n.replace("::", ".") == f)
            .map(|(_, s)| s.ret.clone())
    }
}

/// The state field that keeps the integer `v` across an `await`.
fn keep_slot(v: &str) -> String {
    format!("%keep.slot.{}", v.trim_start_matches('%'))
}

fn literal_ptr(v: &str, d: &Defs) -> bool {
    literal_addr(v, &|v: &str| d.op(v))
}

/// The provenance rule for views of text literals, shared by the borrow check and
/// `keep_across_await`: `v` is the `global.addr` of a text literal's `rodata` global (one that
/// holds the literal's bytes) or derived from one by `elem.addr` / `field.addr` alone. `op_of`
/// gives the instruction that defines a value. A block parameter, a call result or a loaded
/// pointer is not one, even if it points at a literal on every path.
fn literal_addr<'o>(v: &str, op_of: &dyn Fn(&str) -> Option<&'o Op>) -> bool {
    // A borrow marker (RFC-0013 §4.3) is an identity: look at what it borrows.
    if let Some((_, _, Some(base))) = op_of(v).and_then(borrowck::marker) {
        return literal_addr(base, op_of);
    }
    match op_of(v) {
        Some(Op::GlobalAddr(g)) => is_text_rodata(g),
        Some(Op::ElemAddr(p, _) | Op::FieldAddr(p, _)) => literal_addr(p, op_of),
        _ => false,
    }
}

/// The type of what `p` points at, for a state field, a stack slot or a global, or an element
/// or field of one.
fn pointee(p: &str, cx: &TaskCx, d: &Defs) -> Option<Ty> {
    if let Some(k) = cx.field_of.get(p) {
        return cx.fields.get(*k as usize - 1).cloned();
    }
    match d.op(p)? {
        Op::StackAlloc(t) => Some(t.clone()),
        Op::GlobalAddr(g) => Some(d.globals.get(g.strip_prefix('@')?)?.ty.clone()),
        Op::ElemAddr(q, _) => match pointee(q, cx, d)? {
            Ty::Array(e, _) => Some(*e),
            t => Some(t),
        },
        Op::FieldAddr(q, k) => match pointee(q, cx, d)? {
            Ty::Struct(_, fs) => fs.get(*k as usize).cloned(),
            _ => None,
        },
        _ => None,
    }
}

/// The integer type of `v`, if the lowered code tells it.
fn int_ty(v: &str, cx: &TaskCx, d: &Defs) -> Option<Ty> {
    let t = match d.op(v) {
        None => d.param_ty(v)?,
        Some(Op::Const(t, _) | Op::Zext(t, _) | Op::Sext(t, _) | Op::Trunc(t, _)) => t.clone(),
        Some(Op::Bin(_, _, a, _)) => int_ty(a, cx, d)?,
        Some(Op::Load(p)) => pointee(p, cx, d)?,
        Some(Op::Call(f, _) | Op::CallExtern(f, _)) => d.ret_ty(f)?,
        Some(_) => return None,
    };
    matches!(t, Ty::Int { .. }).then_some(t)
}

fn block_defs(b: &ir::Block) -> HashSet<&str> {
    b.params
        .iter()
        .map(|(p, _)| p.as_str())
        .chain(b.insts.iter().filter_map(|i| i.dest.as_deref()))
        .collect()
}

fn term_uses(t: &Term) -> Vec<&str> {
    match t {
        Term::Br(_, a) => a.iter().map(String::as_str).collect(),
        Term::CondBr(c, (_, a), (_, d)) => std::iter::once(c.as_str())
            .chain(a.iter().chain(d).map(String::as_str))
            .collect(),
        Term::Switch(c, (_, a), cases) => std::iter::once(c.as_str())
            .chain(a.iter().map(String::as_str))
            .chain(
                cases
                    .iter()
                    .flat_map(|(_, (_, a))| a.iter().map(String::as_str)),
            )
            .collect(),
        Term::Ret(r) => r.iter().map(String::as_str).collect(),
        Term::Trap(_) => vec![],
    }
}

fn term_uses_mut(t: &mut Term) -> Vec<&mut String> {
    match t {
        Term::Br(_, a) => a.iter_mut().collect(),
        Term::CondBr(c, (_, a), (_, d)) => std::iter::once(c)
            .chain(a.iter_mut())
            .chain(d.iter_mut())
            .collect(),
        Term::Switch(c, (_, a), cases) => std::iter::once(c)
            .chain(a.iter_mut())
            .chain(cases.iter_mut().flat_map(|(_, (_, a))| a.iter_mut()))
            .collect(),
        Term::Ret(r) => r.iter_mut().collect(),
        Term::Trap(_) => vec![],
    }
}

/// `T::cancel(slot)`: destroys the task at its current suspension point (RFC-0003 decision 4):
/// the owned values live in that state are dropped, latest first, and the slot becomes empty.
fn task_cancel(
    name: &str,
    n: u64,
    states: &[(String, Vec<(u32, String)>)],
    attrs: ir::Attrs,
    line: usize,
) -> ir::Func {
    let labels: Vec<String> = (0..states.len()).map(|i| format!("c{i}")).collect();
    let mut entry = task_entry(name, n, &labels, line);
    // While the destructors run, the slot is marked running (as during a poll): a `poll`,
    // `cancel` or `start` of the same slot reached from a destructor traps instead of dropping
    // the state's values a second time. The switch already read the suspended tag.
    entry.insts.push(inst(
        "%task.running",
        Op::Const(u32t(), ir::Lit::Int(TASK_RUNNING as i128)),
        line,
    ));
    entry.insts.push(inst(
        "",
        Op::Store("%task.tag".into(), "%task.running".into()),
        line,
    ));
    let mut blocks = vec![entry];
    for (i, (_, live)) in states.iter().enumerate() {
        let mut insts = Vec::new();
        for (j, (field, tyname)) in live.iter().enumerate().rev() {
            if let Some(g) = resource(tyname).and_then(|r| r.glue) {
                let p = format!("%c{i}.{j}");
                insts.push(inst(&p, Op::FieldAddr("%task.st".into(), *field), line));
                insts.push(inst("", Op::Call(g, vec![p]), line));
            }
        }
        blocks.push(ir::Block {
            label: labels[i].clone(),
            params: Vec::new(),
            insts,
            term: Term::Br("done".into(), Vec::new()),
            term_line: line,
        });
    }
    blocks.push(ir::Block {
        label: "done".into(),
        params: Vec::new(),
        insts: vec![
            inst("%z", Op::Const(u32t(), ir::Lit::Int(0)), line),
            inst("", Op::Store("%task.tag".into(), "%z".into()), line),
        ],
        term: Term::Ret(None),
        term_line: line,
    });
    blocks.push(trap_block(line));
    ir::Func {
        name: format!("@{name}.cancel"),
        params: vec![("%task.slot".into(), u32t())],
        ret: Ty::Unit,
        attrs,
        blocks,
        line,
    }
}

/// `T::start(slot, args…)`: moves the arguments into an empty slot and makes the task ready
/// for its first poll. Starting into a slot that holds a task traps (it would leak that task).
fn task_start(name: &str, n: u64, params: &[PSig], attrs: ir::Attrs, line: usize) -> ir::Func {
    let mut entry = task_entry(name, n, &["go".to_string()], line);
    entry.term = Term::CondBr(
        "%task.empty".into(),
        ("go".into(), Vec::new()),
        ("task.bad".into(), Vec::new()),
    );
    entry
        .insts
        .push(inst("%z", Op::Const(u32t(), ir::Lit::Int(0)), line));
    entry.insts.push(inst(
        "%task.empty",
        Op::Cmp(CmpOp::Eq, "%task.cur".into(), "%z".into()),
        line,
    ));
    let mut fn_params = vec![("%task.slot".to_string(), u32t())];
    let mut insts = Vec::new();
    for (k, p) in params.iter().enumerate() {
        let (a, f) = (format!("%a{k}"), format!("%f{k}"));
        insts.push(inst(
            &f,
            Op::FieldAddr("%task.st".into(), k as u32 + 1),
            line,
        ));
        match &p.pty {
            PTy::Val(t) => {
                fn_params.push((a.clone(), t.clone()));
                insts.push(inst("", Op::Store(f, a), line));
            }
            PTy::Res(t) => {
                fn_params.push((a.clone(), ptr_to(t.clone())));
                let c = format!("%n{k}");
                let cnt = crate::interp::slots(t) as i128;
                insts.push(inst(&c, Op::Const(u32t(), ir::Lit::Int(cnt)), line));
                insts.push(inst("", Op::CopyBytes(f, a, c), line));
            }
            _ => unreachable!("checked with the signature"),
        }
    }
    insts.push(inst("%one", Op::Const(u32t(), ir::Lit::Int(1)), line));
    insts.push(inst("", Op::Store("%task.tag".into(), "%one".into()), line));
    let go = ir::Block {
        label: "go".into(),
        params: Vec::new(),
        insts,
        term: Term::Ret(None),
        term_line: line,
    };
    ir::Func {
        name: format!("@{name}.start"),
        params: fn_params,
        ret: Ty::Unit,
        attrs,
        blocks: vec![entry, go, trap_block(line)],
        line,
    }
}

fn ty_names<'a>(t: &'a TyExpr, out: &mut Vec<&'a String>) {
    match t {
        TyExpr::Named(n) => out.push(n),
        TyExpr::Generic(_, i)
        | TyExpr::Array(i, _)
        | TyExpr::ArrayN(i, _)
        | TyExpr::Slice(i)
        | TyExpr::Ref(_, i)
        | TyExpr::Ptr(_, i) => ty_names(i, out),
        TyExpr::Result(a, b) => {
            ty_names(a, out);
            ty_names(b, out);
        }
        TyExpr::Std(_, args, _) | TyExpr::StdN(_, args, _) => {
            args.iter().for_each(|a| ty_names(a, out))
        }
        TyExpr::Fn { params, ret, .. } => {
            params.iter().for_each(|a| ty_names(a, out));
            ty_names(ret, out);
        }
        TyExpr::Unit => {}
    }
}

/// `@drop.E(p)`: switch on the tag and destroy the active variant's payloads that need it.
fn enum_glue(name: &str, info: &ResInfo) -> ir::Func {
    let vs = info.variants.as_ref().expect("an enum");
    let inst = |dest: &str, op: Op| Inst {
        dest: (!dest.is_empty()).then(|| dest.to_string()),
        op,
        line: 0,
    };
    let block = |label: String, insts, term| ir::Block {
        label,
        params: Vec::new(),
        insts,
        term,
        term_line: 0,
    };
    let p = "%p".to_string();
    let mut blocks = Vec::new();
    let mut cur = (
        "entry".to_string(),
        vec![
            inst("%tp", Op::FieldAddr(p.clone(), 0)),
            inst("%tag", Op::Load("%tp".into())),
        ],
    );
    for (k, (_, ps)) in vs.iter().enumerate() {
        let off = payload_offset(vs, k);
        let mut drops = Vec::new();
        for (j, t) in ps.iter().enumerate() {
            if let Ty::Struct(n, _) = t
                && let Some(g) = resource(n).and_then(|i| i.glue)
            {
                let fa = format!("%f{k}.{j}");
                drops.push(inst(&fa, Op::FieldAddr(p.clone(), off + j as u32)));
                drops.push(inst("", Op::Call(g, vec![fa])));
            }
        }
        if drops.is_empty() {
            continue;
        }
        let (kv, c) = (format!("%k{k}"), format!("%c{k}"));
        cur.1
            .push(inst(&kv, Op::Const(u32t(), ir::Lit::Int(k as i128))));
        cur.1.push(inst(&c, Op::Cmp(CmpOp::Eq, "%tag".into(), kv)));
        let (yes, next) = (format!("v{k}"), format!("t{k}"));
        let (label, insts) = std::mem::replace(&mut cur, (next.clone(), Vec::new()));
        blocks.push(block(
            label,
            insts,
            Term::CondBr(c, (yes.clone(), vec![]), (next, vec![])),
        ));
        blocks.push(block(yes, drops, Term::Ret(None)));
    }
    blocks.push(block(cur.0, cur.1, Term::Ret(None)));
    ir::Func {
        name: format!("@drop.{name}"),
        params: vec![(p, ptr_to(info.ty.clone()))],
        ret: Ty::Unit,
        attrs: ir::Attrs {
            no_heap: info.glue_no_heap,
            ..Default::default()
        },
        blocks,
        line: 0,
    }
}

fn contains_struct(t: &Ty) -> bool {
    match t {
        Ty::Struct(..) => true,
        Ty::Array(e, _) => contains_struct(e),
        _ => false,
    }
}

/// `@drop.R(p)`: run R's destructor, then destroy its resource fields in declaration order.
fn drop_glue(name: &str, info: &ResInfo) -> ir::Func {
    let p = "%p".to_string();
    let mut insts = Vec::new();
    let call = |f: String, a: String| Inst {
        dest: None,
        op: Op::Call(f, vec![a]),
        line: 0,
    };
    if let Some(d) = &info.drop {
        insts.push(call(format!("@{d}"), p.clone()));
    }
    let Ty::Struct(_, fts) = &info.ty else {
        unreachable!()
    };
    for (k, t) in fts.iter().enumerate() {
        if let Ty::Struct(n, _) = t
            && let Some(g) = resource(n).and_then(|i| i.glue)
        {
            let fa = format!("%f{k}");
            insts.push(Inst {
                dest: Some(fa.clone()),
                op: Op::FieldAddr(p.clone(), k as u32),
                line: 0,
            });
            insts.push(call(g, fa));
        }
    }
    ir::Func {
        name: format!("@drop.{name}"),
        params: vec![(p, ptr_to(info.ty.clone()))],
        ret: Ty::Unit,
        attrs: ir::Attrs {
            no_heap: info.glue_no_heap,
            ..Default::default()
        },
        blocks: vec![ir::Block {
            label: "entry".into(),
            params: Vec::new(),
            insts,
            term: Term::Ret(None),
            term_line: 0,
        }],
        line: 0,
    }
}

fn release_fn(cname: &str) -> String {
    // `.` cannot appear in source names, so this cannot collide with user functions.
    format!("@rc.release.{cname}")
}

/// `@rc.release.C(p)`: decrement the count; at zero release class fields and free the object.
fn release_func(cname: &str) -> ir::Func {
    let info = class(cname).expect("known class");
    let i = |dest: &str, op: Op| Inst {
        dest: Some(dest.to_string()),
        op,
        line: 0,
    };
    let v = |op: Op| Inst {
        dest: None,
        op,
        line: 0,
    };
    let p = "%p".to_string();
    let entry = vec![
        i("%c", Op::FieldAddr(p.clone(), 0)),
        i("%n", Op::Load("%c".into())),
        i("%one", Op::Const(u32t(), ir::Lit::Int(1))),
        i(
            "%m",
            Op::Bin(BinOp::Sub, Some(Overflow::Wrap), "%n".into(), "%one".into()),
        ),
        v(Op::Store("%c".into(), "%m".into())),
        i("%z", Op::Const(u32t(), ir::Lit::Int(0))),
        i("%dead", Op::Cmp(CmpOp::Eq, "%m".into(), "%z".into())),
    ];
    let mut free = Vec::new();
    for (k, t) in info.tys.iter().enumerate() {
        if let Some(cn) = class_of(t) {
            let (fa, q) = (format!("%f{k}"), format!("%q{k}"));
            free.push(i(&fa, Op::FieldAddr(p.clone(), (k + 1) as u32)));
            free.push(i(&q, Op::Load(fa)));
            free.push(v(Op::Call(release_fn(&cn), vec![q])));
        }
    }
    free.push(v(Op::HeapFree(p.clone())));
    let block = |label: &str, insts, term| ir::Block {
        label: label.into(),
        params: Vec::new(),
        insts,
        term,
        term_line: 0,
    };
    ir::Func {
        name: release_fn(cname),
        params: vec![(p, class_ptr(cname))],
        ret: Ty::Unit,
        attrs: ir::Attrs::default(),
        blocks: vec![
            block(
                "entry",
                entry,
                Term::CondBr(
                    "%dead".into(),
                    ("free".into(), vec![]),
                    ("done".into(), vec![]),
                ),
            ),
            block("free", free, Term::Ret(None)),
            block("done", Vec::new(), Term::Ret(None)),
        ],
        line: 0,
    }
}

/// The declared type of a `let` statement, if written and valid.
fn s_ty(s: &Stmt) -> Option<Ty> {
    match s {
        Stmt::Let {
            ty: Some(t), line, ..
        } => ir_ty(t, *line).ok(),
        _ => None,
    }
}

/// Why `match place` cannot take a movable value out of a field, element or reference, and the fix.
fn move_out_of_place(scrut: &Expr, t: &Ty, stored: bool) -> String {
    let t = ty_name(t);
    if stored {
        // RFC-0007 section 11: no `&v[i]` either, so the value has to come out first.
        let take = match &scrut.kind {
            ExprKind::Index(..) => "`let x = v.remove(i);` (or `pop`/`swap_remove`)",
            _ => "`remove`/`pop`/`swap_remove` on the collection",
        };
        format!(
            "`match` cannot move `{t}` (not plain data) out of collection storage, and stage 1 has no view into it (`&v[i]`, RFC-0007 section 11): take it out with {take}, then `match x`"
        )
    } else if matches!(scrut.kind, ExprKind::Index(..)) {
        format!(
            "`match` cannot move `{t}` (not plain data) out of an element in v0: match on `&a[i]` (or `&mut a[i]`)"
        )
    } else {
        format!(
            "`match` cannot move `{t}` (not plain data) out of a field or reference in v0: match on `&…`"
        )
    }
}

/// `E::V` for a user enum, `V` for a built-in one.
fn variant_name(ty: &Ty, v: &str) -> String {
    let n = ty_name(ty);
    if n.starts_with("Option<") || n.starts_with("Result<") {
        v.to_string()
    } else {
        format!("{n}::{v}")
    }
}

static WILD: Pat = Pat::Wild;

/// Exhaustiveness (RFC-0004): a list of values, one per type in `tys`, that no row matches, or
/// `None` when the rows cover every value. Non-enum columns match only `_` and names.
fn missing(rows: Vec<Vec<&Pat>>, tys: &[Ty]) -> Option<Vec<String>> {
    let Some((t, rest)) = tys.split_first() else {
        return rows.is_empty().then(Vec::new);
    };
    // A column with no variant patterns is covered (or not) as a whole: its witness is `_`.
    let heads = rows.iter().any(|r| matches!(r[0], Pat::Variant(..)));
    let Some(vs) = variants_of(t).filter(|_| heads) else {
        let sub = rows
            .iter()
            .filter(|r| !matches!(r[0], Pat::Variant(..)))
            .map(|r| r[1..].to_vec())
            .collect();
        let w = missing(sub, rest)?;
        return Some(std::iter::once("_".to_string()).chain(w).collect());
    };
    for (v, ps) in &vs {
        let sub = specialize(&rows, v, ps.len());
        let tys2: Vec<Ty> = ps.iter().chain(rest).cloned().collect();
        if let Some(w) = missing(sub, &tys2) {
            let (args, more) = w.split_at(ps.len());
            let mut head = variant_name(t, v);
            if !args.is_empty() {
                head = format!("{head}({})", args.join(", "));
            }
            return Some(std::iter::once(head).chain(more.iter().cloned()).collect());
        }
    }
    None
}

fn pat_names(p: &Pat, out: &mut Vec<String>) {
    match p {
        Pat::Bind(n) => out.push(n.clone()),
        Pat::Variant(_, _, subs) => subs.iter().for_each(|s| pat_names(s, out)),
        Pat::Wild | Pat::Unit => {}
    }
}

/// The rows that match variant `v` (with `n` payloads), each with its head replaced by the
/// payload patterns (`_` for a row whose head is `_` or a name).
fn specialize<'a>(rows: &[Vec<&'a Pat>], v: &str, n: usize) -> Vec<Vec<&'a Pat>> {
    let mut sub = Vec::new();
    for r in rows {
        match r[0] {
            Pat::Variant(_, x, subs) if x == v => {
                sub.push(subs.iter().chain(r[1..].iter().copied()).collect())
            }
            Pat::Variant(..) => {}
            _ => sub.push(
                std::iter::repeat_n(&WILD, n)
                    .chain(r[1..].iter().copied())
                    .collect(),
            ),
        }
    }
    sub
}

/// Whether the pattern row `q` matches some value that no row in `rows` matches (Maranget's
/// usefulness). An arm that is not useful against the arms before it is unreachable.
fn useful<'a>(rows: Vec<Vec<&'a Pat>>, q: Vec<&'a Pat>, tys: &[Ty]) -> bool {
    let Some((t, rest)) = tys.split_first() else {
        return rows.is_empty();
    };
    let vs = variants_of(t).unwrap_or_default();
    let spec = |v: &str, ps: &[Ty], qs: Vec<&'a Pat>| {
        let tys2: Vec<Ty> = ps.iter().chain(rest).cloned().collect();
        useful(specialize(&rows, v, ps.len()), qs, &tys2)
    };
    match q[0] {
        Pat::Variant(_, v, subs) => {
            let ps = &vs.iter().find(|(x, _)| x == v).expect("checked pattern").1;
            spec(v, ps, subs.iter().chain(q[1..].iter().copied()).collect())
        }
        _ if !vs.is_empty() && rows.iter().any(|r| matches!(r[0], Pat::Variant(..))) => {
            vs.iter().any(|(v, ps)| {
                let qs = std::iter::repeat_n(&WILD, ps.len())
                    .chain(q[1..].iter().copied())
                    .collect();
                spec(v, ps, qs)
            })
        }
        _ => {
            let sub = rows
                .iter()
                .filter(|r| !matches!(r[0], Pat::Variant(..)))
                .map(|r| r[1..].to_vec())
                .collect();
            useful(sub, q[1..].to_vec(), rest)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A poll function whose `^resume` block uses `{used}` with nothing defined on the way from
    /// the entry: `%p` is a literal view's pointer, `%q` a pointer into `{other}`, and `%v`
    /// merges the two at a block parameter.
    fn poll(other: &str, used: &str) -> Vec<ir::Block> {
        // `@str.0` and `@str.1` are literals of the module being lowered.
        TEXTS.with(|t| t.borrow_mut().clear());
        assert_eq!(text_global(b"hi"), "@str.0");
        assert_eq!(text_global(b"yo"), "@str.1");
        let src = format!(
            "onuri.ir 0
rodata @str.0: [u8; 2] = b\"hi\"
rodata @str.1: [u8; 2] = b\"yo\"
global @buf: [u8; 2] = 0
fn @t(%c: bool) -> u32 {{
^entry:
  %tag = const u32 1
  switch %tag, ^bad, 1: ^start, 2: ^resume
^start:
  %g = global.addr @str.0
  %z = const u32 0
  %p = elem.addr %g, %z
  %h = global.addr {other}
  %q = elem.addr %h, %z
  cond_br %c, ^a, ^b
^a:
  br ^join(%p)
^b:
  br ^join(%q)
^join(%v: ptr<u8, private>):
  %one = const u32 1
  ret %one
^resume:
  %x = load {used}
  %y = zext.u32 %x
  ret %y
^bad:
  trap
}}
"
        );
        crate::parse::parse(&src)
            .unwrap_or_else(|d| panic!("{}", d.to_json()))
            .fns
            .remove(0)
            .blocks
    }

    fn keep(blocks: &mut [ir::Block]) -> R<()> {
        let mut cx = TaskCx {
            fields: Vec::new(),
            field_of: HashMap::new(),
            states: Vec::new(),
        };
        let r = keep_across_await(
            blocks,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &mut cx,
        )
        .map(|_| ());
        assert!(cx.fields.is_empty());
        r
    }

    /// Provenance is followed through instructions only: a block parameter that may carry a
    /// literal or another pointer is rejected, and so is one that carries a literal on every
    /// path (it is not computed again).
    #[test]
    fn a_merged_view_is_not_a_literal() {
        for other in ["@buf", "@str.1"] {
            let e = keep(&mut poll(other, "%v")).unwrap_err();
            assert!(e.msg.contains("after an `await`"), "{other}: {}", e.msg);
        }
        let e = keep(&mut poll("@buf", "%q")).unwrap_err();
        assert!(e.msg.contains("after an `await`"), "{}", e.msg);
    }

    /// A literal's pointer is computed again where it is used after the `await`.
    #[test]
    fn a_literal_view_is_computed_again() {
        let mut b = poll("@buf", "%p");
        keep(&mut b).unwrap();
        let resume = b.iter().find(|b| b.label == "resume").unwrap();
        let ops: Vec<&Op> = resume.insts.iter().map(|i| &i.op).collect();
        assert!(
            matches!(ops[0], Op::GlobalAddr(g) if g == "@str.0"),
            "{ops:?}"
        );
        assert!(matches!(ops[1], Op::Const(..)), "{ops:?}");
        assert!(matches!(ops[2], Op::ElemAddr(..)), "{ops:?}");
        let p = resume.insts[2].dest.clone().unwrap();
        assert!(matches!(ops[3], Op::Load(x) if *x == p), "{ops:?}");
    }
}
