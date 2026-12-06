//! RFC-0011 core steps 1–2 in the frontend: function pointer types and values (section 4.2),
//! `#[layout(c)]` structs (section 4.1) and the boundary-type check of foreign signatures.
//!
//! A child module of `lower`: it shares the lowering state (`Fx`) and its helpers.

use super::*;

/// Trap code of a null function pointer that foreign code handed in where the type is not an
/// `Option` (RFC-0011 `boundary_null`, N2d). The same number as `cg-a64`'s `udf` kind.
pub const TRAP_BOUNDARY_NULL: u32 = 10;

/// A field of a `#[layout(c)]` struct, by how it crosses between the C layout and Onuri's.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum CField {
    /// Scalars, nested `#[layout(c)]` structs and arrays of them: the same bytes both ways.
    Plain,
    /// `*T` / `*mut T`: an address that foreign code may make null, IR `u64` (RFC-0011
    /// section 10.7, I3), read and written as a `u64` inside `unsafe`. Holds the pointee's
    /// name when it is a `#[layout(c)]` struct, whose fields `(*s.f).g` reads (ADR-0024).
    Raw(Option<String>),
    /// `Option<&T>`: one pointer-sized word, 0 for `None` (IR `u64`).
    OptRef,
    /// `Option<unsafe fn(…)>`: a nullable code address (IR `fnptr`); Onuri's own `Option` of
    /// it is this enum type.
    OptFn(Ty),
    /// Padding that the C layout puts before the next field or at the end: a `u8` that no
    /// source name reaches, zero when Onuri builds the struct.
    Pad,
}

/// A `#[layout(c)]` struct: each IR field's kind (padding included), size and alignment.
#[derive(Clone, Debug)]
pub(super) struct CLayout {
    pub fields: Vec<CField>,
    pub size: u64,
    pub align: u64,
}

/// A top-level function as a value (RFC-0011 section 4.2).
#[derive(Clone)]
pub(super) enum FnItem {
    /// Its pointer type, or why it has none: (rule, message).
    Fn(Result<Ty, (&'static str, String)>),
    /// An `extern fn`: a C import, whose address is an `unsafe fn` (N1).
    Extern,
}

thread_local! {
    /// Parameter passing and result of each function pointer type, by its source signature.
    static FN_TYS: std::cell::RefCell<HashMap<String, (Vec<PSig>, Ty)>> =
        std::cell::RefCell::new(HashMap::new());
    static FN_ITEMS: std::cell::RefCell<HashMap<String, FnItem>> =
        std::cell::RefCell::new(HashMap::new());
    static LAYOUT_C: std::cell::RefCell<HashMap<String, CLayout>> =
        std::cell::RefCell::new(HashMap::new());
    /// The `#[import(c = …)]` externs, by name (RFC-0011 4.5).
    static C_IMPORTS: std::cell::RefCell<HashSet<String>> =
        std::cell::RefCell::new(HashSet::new());
}

/// Whether `n` is an `#[import(c = …)]` extern: every call of it needs `unsafe` (RFC-0011
/// 4.10, N1).
pub(super) fn c_import(n: &str) -> bool {
    C_IMPORTS.with(|t| t.borrow().contains(n))
}

pub(super) fn set_c_import(n: &str) {
    C_IMPORTS.with(|t| t.borrow_mut().insert(n.to_string()));
}

pub(super) fn reset() {
    C_IMPORTS.with(|t| t.borrow_mut().clear());
    FN_TYS.with(|t| t.borrow_mut().clear());
    FN_ITEMS.with(|t| t.borrow_mut().clear());
    LAYOUT_C.with(|t| t.borrow_mut().clear());
}

pub(super) fn fn_item(n: &str) -> Option<FnItem> {
    FN_ITEMS.with(|t| t.borrow().get(n).cloned())
}

pub(super) fn set_fn_item(n: &str, i: FnItem) {
    FN_ITEMS.with(|t| t.borrow_mut().insert(n.to_string(), i));
}

pub(super) fn layout_c(n: &str) -> Option<CLayout> {
    LAYOUT_C.with(|t| t.borrow().get(n).cloned())
}

/// The kind of field `k` of the struct type `name`, if it is a `#[layout(c)]` struct.
pub(super) fn c_field(name: &str, k: usize) -> Option<CField> {
    layout_c(name).map(|l| l.fields[k].clone())
}

/// Whether `t` is or holds (at any depth, by value) a `#[layout(c)]` struct with an
/// `Option<&T>` field: such a struct has a lifetime and is not plain data (N5).
/// Collections, `Option`s, enums, structs and arrays count by what they hold.
pub(super) fn holds_c_ref(t: &Ty) -> bool {
    if let Some(c) = super::colls::coll_of(t) {
        return holds_c_ref(&c.elem) || holds_c_ref(&c.key) || holds_c_ref(&c.val);
    }
    match t {
        Ty::Struct(n, fs) => {
            layout_c(n).is_some_and(|l| l.fields.contains(&CField::OptRef))
                || fs.iter().any(holds_c_ref)
        }
        Ty::Array(e, _) => holds_c_ref(e),
        _ => false,
    }
}

/// The `#[layout(c)]` struct that `t` holds (by value, behind a pointer, in an array or a
/// collection, at any depth) with a field foreign code can point anywhere with: a raw pointer,
/// an `Option<&T>` or a function pointer. These lower to `u64` or `fnptr`, which the IR
/// checker cannot tell from plain data, so `cap(gpu)` is checked here (RFC-0011 4.1, G2, G6).
fn c_host_pointer(t: &Ty, seen: &mut HashSet<String>) -> Option<String> {
    if let Some(c) = super::colls::coll_of(t) {
        return [c.elem, c.key, c.val]
            .iter()
            .find_map(|t| c_host_pointer(t, seen));
    }
    match t {
        Ty::Struct(n, fs) => {
            if !seen.insert(n.clone()) {
                return None;
            }
            if layout_c(n).is_some_and(|l| {
                l.fields
                    .iter()
                    .any(|f| matches!(f, CField::Raw(_) | CField::OptRef | CField::OptFn(_)))
            }) {
                return Some(n.clone());
            }
            fs.iter().find_map(|f| c_host_pointer(f, seen))
        }
        Ty::Array(e, _) | Ty::Ptr { pointee: e, .. } => c_host_pointer(e, seen),
        _ => None,
    }
}

/// RFC-0011 4.1: under `cap(gpu)` (a kernel, or `gpu` code) no `#[layout(c)]` struct with a
/// pointer field appears, in a parameter, a result or a local, at any depth.
pub(super) fn gpu_layout_check(m: &ir::Module) -> R<()> {
    for f in m.fns.iter().filter(|f| f.attrs.gpu || f.attrs.kernel) {
        let mut tys: Vec<&Ty> = f.params.iter().map(|(_, t)| t).chain([&f.ret]).collect();
        for b in &f.blocks {
            tys.extend(b.params.iter().map(|(_, t)| t));
            for i in &b.insts {
                if let Op::StackAlloc(t) | Op::GpuSharedAlloc(t) = &i.op {
                    tys.push(t);
                }
            }
        }
        if let Some(s) = tys
            .iter()
            .find_map(|t| c_host_pointer(t, &mut HashSet::new()))
        {
            return Err(cap_err(
                "gpu",
                f.line,
                format!(
                    "`{}` is `cap(gpu)` code and uses the `#[layout(c)]` struct `{s}`, which has a raw-pointer, `Option<&T>` or function-pointer field: host pointers never reach a device (RFC-0011 4.1, G2, G6)",
                    f.name.trim_start_matches('@')
                ),
            ));
        }
    }
    Ok(())
}

fn rule(kind: &'static str, rule: &'static str, line: usize, msg: impl Into<String>) -> Diag {
    Diag::new(kind, line, msg).with("rule", rule)
}

/// `boundary_type`: a type that may not stand where foreign code reads or writes it.
pub(super) fn boundary_type(line: usize, what: &str, fix: &str) -> Diag {
    rule(
        "type",
        "boundary_type",
        line,
        format!("{what} (RFC-0011 4.1)"),
    )
    .with("fix", fix)
}

/// `unsafe_required`.
/// A borrow (`&(*p).f`, a view of `(*p).a`) of foreign C memory reached through a raw pointer
/// (ADR-0024 decision 1): such a place is read by copy only.
pub(super) fn raw_borrow(line: usize) -> Diag {
    err(
        line,
        "`*` of a raw pointer reads one field at a time in v0, `(*p).f`, and is never borrowed (ADR-0024)",
    )
}

pub(super) fn unsafe_required(line: usize, msg: impl Into<String>) -> Diag {
    rule("type", "unsafe_required", line, msg)
}

fn cap_err(cap: &'static str, line: usize, msg: impl Into<String>) -> Diag {
    Diag::new("capability", line, msg).with("cap", cap)
}

/// The source spelling of a type, for function pointer types' identity and messages.
fn src(t: &TyExpr) -> String {
    super::super::modules::ty_src(t)
}

/// The type of a function pointer type written in source (RFC-0011 section 4.2). Its IR
/// parameters follow the way a function with these parameters receives them, so the address
/// of such a function has exactly this IR type.
pub(super) fn fn_ptr_ty(
    params: &[TyExpr],
    ret: &TyExpr,
    unsafe_fn: bool,
    no_heap: bool,
    ui_thread: bool,
    line: usize,
) -> R<Ty> {
    if !CAND_A.with(|c| c.get()) {
        return Err(err(line, "function pointers are candidate A only in v0"));
    }
    let (mut psigs, mut irps, mut srcs) = (Vec::new(), Vec::new(), Vec::new());
    for p in params {
        let ps = param_sig(
            &Param {
                name: "_".into(),
                ty: p.clone(),
                mode: Mode::Let,
            },
            line,
            Candidate::A,
        )?;
        match &ps.pty {
            PTy::Val(t) if ps.mode != Mode::Inout => irps.push(t.clone()),
            PTy::Val(t) | PTy::Arr(t) | PTy::Res(t) => irps.push(ptr_to(t.clone())),
            PTy::Slice(..) => {
                return Err(err(
                    line,
                    format!(
                        "a function pointer type cannot take the view `{}` in v0; pass the pointer and length, or call a named function",
                        src(p)
                    ),
                ));
            }
        }
        srcs.push(src(p));
        psigs.push(ps);
    }
    let rt = match ret {
        TyExpr::Ref(..) => {
            return Err(err(
                line,
                "a function pointer type cannot return a reference in v0",
            ));
        }
        t => raw_word(t, line)?,
    };
    if matches!(rt, Ty::Struct(..) | Ty::Array(..)) {
        return Err(err(
            line,
            format!(
                "a function pointer type returns a scalar, a raw pointer or a function pointer in v0, not `{}`",
                src(ret)
            ),
        ));
    }
    let sig = format!(
        "({}){}",
        srcs.join(", "),
        match ret {
            TyExpr::Unit => String::new(),
            r => format!(" -> {}", src(r)),
        }
    );
    FN_TYS.with(|t| {
        t.borrow_mut()
            .entry(sig.clone())
            .or_insert((psigs, rt.clone()));
    });
    Ok(Ty::FnPtr(Box::new(ir::FnSig {
        params: irps,
        ret: rt,
        no_heap,
        ui_thread,
        src: ir::SrcFn { unsafe_fn, sig },
    })))
}

/// The type of a parameter or result written `t`: a raw pointer `*T` there may be null
/// (foreign code passes NULL as an ordinary value), and IR `ptr` never is, so it is an
/// address, IR `u64` (RFC-0011 section 10.7, C1); anything else is its own type.
pub(super) fn raw_word(t: &TyExpr, line: usize) -> R<Ty> {
    let ty = ir_ty(t, line)?;
    Ok(match (t, ty) {
        (
            TyExpr::Ptr(ir::Space::Private, _),
            Ty::Ptr {
                volatile: false, ..
            },
        ) => u64t(),
        (_, ty) => ty,
    })
}

/// How a call through a pointer of this type passes its arguments, and its result.
fn fn_ty_info(s: &ir::FnSig) -> (Vec<PSig>, Ty) {
    FN_TYS.with(|t| t.borrow()[&s.src.sig].clone())
}

/// The source spelling of a function pointer type, `#[cap(no_heap)] unsafe fn(u32) -> u32`.
pub(super) fn fn_name(s: &ir::FnSig) -> String {
    format!(
        "{}{}{}fn{}",
        if s.no_heap { "#[cap(no_heap)] " } else { "" },
        if s.ui_thread {
            "#[cap(ui_thread)] "
        } else {
            ""
        },
        if s.src.unsafe_fn { "unsafe " } else { "" },
        s.src.sig
    )
}

/// The pointer type of the function `f` as a value, or why it has none.
pub(super) fn fn_value_ty(f: &FnDecl) -> Result<Ty, (&'static str, String)> {
    let n = &f.name;
    if f.attrs.export.is_some() {
        return Err((
            "export_address",
            format!(
                "`{n}` is an `#[export]`: foreign code enters it only by its symbol, so it has no function pointer (RFC-0011 4.2); move the body into a plain `fn` and take that function's address"
            ),
        ));
    }
    if f.attrs.entry || f.attrs.interrupt.is_some() || f.attrs.kernel || f.attrs.gpu {
        return Err((
            "fn_value",
            format!(
                "`{n}` is an entry, a handler, a kernel or `cap(gpu)` code, which has no function pointer (RFC-0011 4.2)"
            ),
        ));
    }
    if f.tasks.is_some() {
        return Err((
            "fn_value",
            format!("`{n}` is an `async fn`, which has no function pointer (RFC-0011 4.2)"),
        ));
    }
    fn_ptr_ty(
        &f.params.iter().map(|p| p.ty.clone()).collect::<Vec<_>>(),
        &f.ret,
        false,
        f.attrs.no_heap,
        f.attrs.ui_thread,
        f.line,
    )
    .map_err(|d| {
        (
            "fn_value",
            format!("`{n}` cannot be a function pointer: {}", d.msg),
        )
    })
}

/// Checks a type that foreign code reads or writes: a parameter or result of an `#[export]`,
/// an `extern fn` or a foreign function pointer type, or a pointee there (RFC-0011 4.1).
/// `top` is a by-value position, where `bool` is allowed (it is checked at entry); `in_c` is
/// a pointee or array element, where it is not (M5-2).
pub(super) fn check_boundary(t: &TyExpr, what: &str, top: bool, line: usize) -> R<()> {
    match t {
        TyExpr::Unit if top => Ok(()),
        TyExpr::Named(n) if n == "bool" => {
            if top {
                Ok(())
            } else {
                Err(boundary_type(
                    line,
                    &format!(
                        "{what}: `bool` crosses a boundary only by value; foreign code can write any byte behind a pointer or in an array (M5-2)"
                    ),
                    "use `u8` (0 or 1) there",
                ))
            }
        }
        TyExpr::Named(n)
            if crate::parse::ty(n, line).is_ok_and(|t| !matches!(t, Ty::Ptr { .. })) =>
        {
            Ok(())
        }
        TyExpr::Named(n) if layout_c(n).is_some() => {
            if top {
                Err(rule(
                    "type",
                    "boundary_struct_by_value",
                    line,
                    format!(
                        "{what}: the `#[layout(c)]` struct `{n}` by value is not a boundary type in stage 2 (RFC-0011 4.1, section 9 item 2)"
                    ),
                )
                .with("fix", format!("pass `&{n}`")))
            } else {
                Ok(())
            }
        }
        TyExpr::Array(e, _) if !top => check_boundary(e, what, false, line),
        TyExpr::Ptr(ir::Space::Private, e) => check_raw_pointee(e, what, line),
        TyExpr::Ref(false, e)
            if top && matches!(&**e, TyExpr::Named(n) if crate::parse::ty(n, line).is_ok()) =>
        {
            Err(boundary_type(
                line,
                &format!(
                    "{what}: `&{}` is passed by value inside Onuri, but foreign code passes an address",
                    src(e)
                ),
                &format!(
                    "take `*{}` (read it inside `unsafe`) or `&mut {}`",
                    src(e),
                    src(e)
                ),
            ))
        }
        TyExpr::Ref(_, e) if top => check_pointee(e, what, line),
        TyExpr::Fn {
            params,
            ret,
            unsafe_fn,
            no_heap,
            ..
        } => {
            if *no_heap {
                return Err(cap_err(
                    "no_heap",
                    line,
                    format!(
                        "{what}: a `#[cap(no_heap)]` function pointer type at a boundary; a pointer from foreign data never has a `no_heap` type (RFC-0011 4.2)"
                    ),
                ));
            }
            if !top {
                return Err(boundary_type(
                    line,
                    &format!("{what}: a function pointer behind a pointer or in an array"),
                    "pass it by value",
                ));
            }
            if !*unsafe_fn {
                return Err(boundary_type(
                    line,
                    &format!(
                        "{what}: a function pointer that foreign code hands over or calls is an `unsafe fn` (RFC-0011 4.2, N2a)"
                    ),
                    &format!("write `{}`", src(t).replacen("fn(", "unsafe fn(", 1)),
                ));
            }
            for p in params {
                check_boundary(
                    p,
                    &format!("{what}, a parameter of `{}`", src(t)),
                    true,
                    line,
                )?;
            }
            check_boundary(
                ret,
                &format!("{what}, the result of `{}`", src(t)),
                true,
                line,
            )
        }
        _ => Err(boundary_type(
            line,
            &format!("{what}: `{}` is not a boundary type", src(t)),
            "use scalars, `bool`, raw pointers, `&T` to a `#[layout(c)]` struct or a scalar, and `unsafe fn(…)` pointers",
        )),
    }
}

/// The pointee of a raw pointer at a boundary: any type (a raw pointer is `unsafe` to use),
/// but, at any depth (through struct fields, enum payloads, arrays and further pointers),
/// never `bool` (M5-2), never a function pointer other than a `#[layout(c)]` struct's
/// `Option<unsafe fn(…)>` field (foreign code may write null or anything there; N2a, N2c), never
/// a `no_heap` pointer type (section 4.2), and never Onuri's own tagged `Option` of a reference
/// or function pointer, whose layout foreign code does not know.
fn check_raw_pointee(t: &TyExpr, what: &str, line: usize) -> R<()> {
    raw_pointee(t, what, line, &mut HashSet::new())
}

fn raw_pointee(t: &TyExpr, what: &str, line: usize, seen: &mut HashSet<String>) -> R<()> {
    match t {
        TyExpr::Named(n) if n == "bool" => check_boundary(t, what, false, line),
        TyExpr::Fn { no_heap: true, .. } => check_pointee(t, what, line),
        TyExpr::Fn { .. } => Err(boundary_type(
            line,
            &format!(
                "{what}: a function pointer behind a raw pointer; foreign code may write null or anything there"
            ),
            "use a `#[layout(c)]` struct with an `Option<unsafe fn(…)>` field",
        )),
        TyExpr::Generic(g, inner)
            if g == "Option" && matches!(**inner, TyExpr::Fn { .. } | TyExpr::Ref(..)) =>
        {
            Err(boundary_type(
                line,
                &format!(
                    "{what}: Onuri's `{}` behind a raw pointer has a tag foreign code does not know",
                    src(t)
                ),
                "use a `#[layout(c)]` struct with an `Option<&T>` or `Option<unsafe fn(…)>` field",
            ))
        }
        // A `#[layout(c)]` struct's fields were checked when it was declared.
        TyExpr::Named(n) if is_layout_c_item(n) => Ok(()),
        TyExpr::Named(n) => {
            if !seen.insert(n.clone()) {
                return Ok(());
            }
            for m in item_members(n) {
                raw_pointee(&m, what, line, seen)?;
            }
            Ok(())
        }
        _ => t
            .parts()
            .into_iter()
            .try_for_each(|p| raw_pointee(p, what, line, seen)),
    }
}

thread_local! {
    /// Each struct, resource and enum of the program: its member types as written, and
    /// whether it is `#[layout(c)]` (for checks that look through named types).
    static ITEMS: std::cell::RefCell<HashMap<String, (bool, Vec<TyExpr>)>> =
        std::cell::RefCell::new(HashMap::new());
}

/// Records the program's type declarations (before any is checked).
pub(super) fn set_items(items: &[Item]) {
    ITEMS.with(|t| {
        let mut t = t.borrow_mut();
        t.clear();
        for it in items {
            let (name, c, ms): (&String, bool, Vec<TyExpr>) = match it {
                Item::Struct {
                    name,
                    fields,
                    layout_c,
                    ..
                } => (
                    name,
                    *layout_c,
                    fields.iter().map(|(_, t)| t.clone()).collect(),
                ),
                Item::Resource { name, fields, .. } => {
                    (name, false, fields.iter().map(|(_, t)| t.clone()).collect())
                }
                Item::Enum { name, variants, .. } => (
                    name,
                    false,
                    variants.iter().flat_map(|(_, ts)| ts.clone()).collect(),
                ),
                _ => continue,
            };
            t.insert(name.clone(), (c, ms));
        }
    });
}

fn is_layout_c_item(n: &str) -> bool {
    ITEMS.with(|t| t.borrow().get(n).is_some_and(|i| i.0))
}

fn item_members(n: &str) -> Vec<TyExpr> {
    ITEMS.with(|t| t.borrow().get(n).map(|i| i.1.clone()).unwrap_or_default())
}

/// A pointee at a boundary: a scalar other than `bool`, a `#[layout(c)]` struct, an array of
/// these, or (behind a raw pointer) a raw pointer.
fn check_pointee(t: &TyExpr, what: &str, line: usize) -> R<()> {
    match t {
        TyExpr::Ptr(ir::Space::Private, e) => check_pointee(e, what, line),
        TyExpr::Fn { no_heap: true, .. } => Err(cap_err(
            "no_heap",
            line,
            format!(
                "{what}: a `#[cap(no_heap)]` function pointer type behind a raw pointer; a pointer from foreign data never has a `no_heap` type (RFC-0011 4.2)"
            ),
        )),
        TyExpr::Array(e, _) => check_pointee(e, what, line),
        t => check_boundary(t, what, false, line),
    }
}

/// Registers the `#[layout(c)]` struct `name` (RFC-0011 4.1): checks each field and lays the
/// fields out by the one rule of every target (each scalar aligned to its size, in order, the
/// struct padded to its largest alignment; pointer-sized fields are 8 bytes, AAPCS64 and SysV),
/// with explicit `u8` padding fields so the IR's packed layout is that layout.
pub(super) fn register_layout_c(name: &str, fields: &[(String, TyExpr)], line: usize) -> R<()> {
    let (mut fts, mut names, mut kinds) = (Vec::new(), Vec::new(), Vec::new());
    let (mut at, mut align, mut pads) = (0u64, 1u64, 0usize);
    let mut copy = true;
    let mut pad_to = |to: u64,
                      at: &mut u64,
                      fts: &mut Vec<Ty>,
                      names: &mut Vec<String>,
                      kinds: &mut Vec<CField>| {
        while *at < to {
            fts.push(u8t());
            names.push(format!(".pad{pads}"));
            kinds.push(CField::Pad);
            pads += 1;
            *at += 1;
        }
    };
    for (f, t) in fields {
        let what = format!("field `{f}` of the `#[layout(c)]` struct `{name}`");
        let (ty, kind, size, al) = c_field_ty(t, &what, line)?;
        // N5 through nesting: a struct holding one with an `Option<&T>` field is not plain
        // data either.
        copy &= kind != CField::OptRef && is_copy(&ty);
        pad_to(
            at.next_multiple_of(al),
            &mut at,
            &mut fts,
            &mut names,
            &mut kinds,
        );
        fts.push(ty);
        names.push(f.clone());
        kinds.push(kind);
        at += size;
        align = align.max(al);
    }
    pad_to(
        at.next_multiple_of(align),
        &mut at,
        &mut fts,
        &mut names,
        &mut kinds,
    );
    let info = ResInfo {
        ty: Ty::Struct(name.to_string(), fts),
        fields: names,
        drop: None,
        glue: None,
        glue_no_heap: true,
        copy,
        variants: None,
        from: Vec::new(),
    };
    fits_target(&info.ty, line)?;
    RESOURCES.with(|r| r.borrow_mut().insert(name.to_string(), info));
    LAYOUT_C.with(|l| {
        l.borrow_mut().insert(
            name.to_string(),
            CLayout {
                fields: kinds,
                size: at,
                align,
            },
        )
    });
    Ok(())
}

/// A `#[layout(c)]` field's IR type, kind, size and alignment.
fn c_field_ty(t: &TyExpr, what: &str, line: usize) -> R<(Ty, CField, u64, u64)> {
    let word = (u64t(), 8, 8);
    match t {
        TyExpr::Named(n) if n == "bool" => Err(boundary_type(
            line,
            &format!(
                "{what}: `bool` is never a `#[layout(c)]` field; foreign code can write any byte there (M5-2)"
            ),
            "use `u8` (0 or 1)",
        )),
        TyExpr::Named(n) => {
            if let Some(l) = layout_c(n) {
                return Ok((resource(n).unwrap().ty, CField::Plain, l.size, l.align));
            }
            match crate::parse::ty(n, line) {
                Ok(s @ (Ty::Int { .. } | Ty::Float { .. })) => {
                    let b = s.size().unwrap();
                    Ok((s, CField::Plain, b, b))
                }
                _ => Err(boundary_type(
                    line,
                    &format!("{what}: `{n}` is not a scalar or a `#[layout(c)]` struct"),
                    "use scalars, raw pointers, `Option<&T>`, `Option<unsafe fn(…)>` and `#[layout(c)]` structs",
                )),
            }
        }
        TyExpr::Array(e, n) => {
            let (et, kind, size, al) = c_field_ty(e, what, line)?;
            if kind != CField::Plain {
                return Err(err(
                    line,
                    format!(
                        "{what}: an array of raw pointers or `Option`s is not a `#[layout(c)]` field in v0; use a struct of named fields"
                    ),
                ));
            }
            Ok((Ty::Array(Box::new(et), *n), CField::Plain, size * n, al))
        }
        TyExpr::Ptr(ir::Space::Private, e) => {
            check_raw_pointee(e, what, line)?;
            let pointee = match &**e {
                TyExpr::Named(n) if is_layout_c_item(n) => Some(n.clone()),
                _ => None,
            };
            Ok((word.0, CField::Raw(pointee), word.1, word.2))
        }
        TyExpr::Ref(m, inner) => Err(boundary_type(
            line,
            &format!(
                "{what}: a `#[layout(c)]` field is never a reference; foreign code may write null there{}",
                if *m {
                    ", and a `&mut` in a struct would alias"
                } else {
                    ""
                }
            ),
            &if *m {
                format!("use `*mut {}`", src(inner))
            } else {
                format!("use `Option<&{}>`", src(inner))
            },
        )),
        TyExpr::Generic(g, inner) if g == "Option" => match &**inner {
            TyExpr::Ref(true, e) => Err(boundary_type(
                line,
                &format!("{what}: `Option<&mut T>` is never a `#[layout(c)]` field (N5)"),
                &format!("use `*mut {}`", src(e)),
            )),
            TyExpr::Ref(false, e) => {
                check_pointee(e, what, line)?;
                Ok((word.0, CField::OptRef, word.1, word.2))
            }
            f @ TyExpr::Fn {
                unsafe_fn, no_heap, ..
            } => {
                if *no_heap {
                    return Err(cap_err(
                        "no_heap",
                        line,
                        format!(
                            "{what}: a `#[cap(no_heap)]` function pointer type in a `#[layout(c)]` field; foreign code fills such fields, and a pointer from foreign data never has a `no_heap` type (RFC-0011 4.2)"
                        ),
                    ));
                }
                if !*unsafe_fn {
                    return Err(boundary_type(
                        line,
                        &format!(
                            "{what}: a function pointer in a `#[layout(c)]` field comes from foreign data, so it is an `unsafe fn` (N2a)"
                        ),
                        &format!(
                            "write `Option<{}>`",
                            src(f).replacen("fn(", "unsafe fn(", 1)
                        ),
                    ));
                }
                check_boundary(f, what, true, line)?;
                let ft = ir_ty(f, line)?;
                let opt = builtin_enum("Option", &[f], line)?;
                Ok((ft, CField::OptFn(opt), 8, 8))
            }
            _ => Err(boundary_type(
                line,
                &format!("{what}: `{}` is not a boundary type", src(t)),
                "an `Option` field holds `&T` or `unsafe fn(…)`; for a scalar, use a separate flag field",
            )),
        },
        TyExpr::Fn { no_heap: true, .. } => Err(cap_err(
            "no_heap",
            line,
            format!(
                "{what}: a `#[cap(no_heap)]` function pointer type in a `#[layout(c)]` field (RFC-0011 4.2)"
            ),
        )),
        TyExpr::Fn { .. } => Err(boundary_type(
            line,
            &format!(
                "{what}: a `#[layout(c)]` field holds a function pointer only as `Option<unsafe fn(…)>`; foreign code may write null there (N2c)"
            ),
            &format!(
                "write `Option<{}>`",
                if src(t).starts_with("unsafe") {
                    src(t)
                } else {
                    src(t).replacen("fn(", "unsafe fn(", 1)
                }
            ),
        )),
        _ => Err(boundary_type(
            line,
            &format!("{what}: `{}` is not a boundary type", src(t)),
            "use scalars, raw pointers, `Option<&T>`, `Option<unsafe fn(…)>` and `#[layout(c)]` structs",
        )),
    }
}

/// N5: a `#[layout(c)]` struct with an `Option<&T>` field has a lifetime, so it is never
/// kept where it outlives the borrow (`boundary_handle_escapes`).
pub(super) fn handle_escapes(line: usize, what: &str) -> Diag {
    rule(
        "type",
        "boundary_handle_escapes",
        line,
        format!(
            "{what} holds a `#[layout(c)]` struct with an `Option<&T>` field: it borrows what that field points at, so it is not plain data and cannot be a global or a task parameter (RFC-0011 4.1, N5)"
        ),
    )
    .with("fix", "keep it in a local of the entry that received it")
}

/// The result of an `#[export]` or `extern fn`: a boundary type other than a reference.
pub(super) fn check_result(t: &TyExpr, what: &str, line: usize) -> R<()> {
    if let TyExpr::Ref(..) = t {
        return Err(boundary_type(
            line,
            &format!("{what}: a reference result at a boundary is not in v0"),
            "return a raw pointer inside `unsafe`",
        ));
    }
    check_boundary(t, what, true, line)
}

/// An `extern fn`'s parameter (`param`) or result: the v0 extern rules stay as they are
/// (plain values, raw pointers, `Volatile`), and the boundary rules of RFC-0011 apply to the
/// new forms: function pointer types (N2a, E3) and the pointee of a raw pointer (M5-2).
pub(super) fn check_extern(t: &TyExpr, what: &str, param: bool, line: usize) -> R<()> {
    let mut has_fn = false;
    let mut stack = vec![t];
    while let Some(x) = stack.pop() {
        has_fn |= matches!(x, TyExpr::Fn { .. });
        stack.extend(x.parts());
    }
    match t {
        _ if has_fn && param => check_boundary(t, what, true, line),
        _ if has_fn => check_result(t, what, line),
        TyExpr::Ptr(ir::Space::Private, e) => check_raw_pointee(e, what, line),
        _ => Ok(()),
    }
}

/// The error for a borrow of an `Option` field of a `#[layout(c)]` struct (RFC-0011 4.1).
pub(super) fn option_borrow(line: usize, f: &str) -> Diag {
    rule(
        "type",
        "boundary_option_borrow",
        line,
        format!(
            "`{f}` is an `Option` field of a `#[layout(c)]` struct: one pointer-sized word in memory, not Onuri's `Option`, so it is only copied out whole or written whole (RFC-0011 4.1)"
        ),
    )
    .with("fix", format!("copy it out: `let x = …{f};`"))
}

/// After the whole program is lowered: every function foreign code can enter (an export or an
/// address-taken function) checks each function-pointer parameter for null and traps
/// `boundary_null` (N2d). IR `fnptr` may be null (the `Option<fn>` layout), so the backends
/// cannot check it; internal calls never pass null, so the check fails only for foreign code.
pub(super) fn entry_null_checks(m: &mut ir::Module) {
    let taken: HashSet<String> = m.address_taken().iter().map(|f| f.name.clone()).collect();
    for f in &mut m.fns {
        if f.attrs.export.is_none() && !taken.contains(&f.name) {
            continue;
        }
        let ps: Vec<String> = f
            .params
            .iter()
            .filter(|(_, t)| matches!(t, Ty::FnPtr(_)))
            .map(|(p, _)| p.clone())
            .collect();
        if ps.is_empty() || f.blocks.is_empty() {
            continue;
        }
        let line = f.line;
        let entry = &mut f.blocks[0];
        let k = entry
            .insts
            .iter()
            .position(|i| !matches!(i.op, Op::StackAlloc(_)))
            .unwrap_or(entry.insts.len());
        let rest = entry.insts.split_off(k);
        let cont = ir::Block {
            label: format!("{}.nonnull", entry.label),
            params: Vec::new(),
            insts: rest,
            term: std::mem::replace(&mut entry.term, Term::Trap(None)),
            term_line: entry.term_line,
        };
        let trap = ir::Block {
            label: format!("{}.null", entry.label),
            params: Vec::new(),
            insts: Vec::new(),
            term: Term::Trap(Some(TRAP_BOUNDARY_NULL)),
            term_line: line,
        };
        // One test per parameter, chained: entry -> p1 ok -> p2 ok -> … -> the body.
        let mut tests = Vec::new();
        for (j, p) in ps.iter().enumerate() {
            let label = if j == 0 {
                entry.label.clone()
            } else {
                format!("{}.p{j}", entry.label)
            };
            let next = if j + 1 == ps.len() {
                cont.label.clone()
            } else {
                format!("{}.p{}", entry.label, j + 1)
            };
            let c = format!("%null.{j}");
            tests.push((label, c, p.clone(), next));
        }
        let mut new = Vec::new();
        for (j, (label, c, p, next)) in tests.into_iter().enumerate() {
            let mut insts = if j == 0 {
                std::mem::take(&mut entry.insts)
            } else {
                Vec::new()
            };
            let test = super::inst(&c, Op::FnPtrIsNull(p), line);
            super::borrowck::rewrote(&f.name, [test.clone()], []);
            insts.push(test);
            let b = ir::Block {
                label,
                params: if j == 0 {
                    std::mem::take(&mut entry.params)
                } else {
                    Vec::new()
                },
                insts,
                term: Term::CondBr(c, (trap.label.clone(), vec![]), (next, vec![])),
                term_line: line,
            };
            new.push(b);
        }
        let first = new.remove(0);
        f.blocks[0] = first;
        let rest: Vec<ir::Block> = new.into_iter().chain([cont, trap]).collect();
        f.blocks.splice(1..1, rest);
    }
}

impl Fx<'_> {
    /// A top-level function named as a value: its address (RFC-0011 section 4.2).
    pub(super) fn fn_value(&mut self, n: &str, line: usize) -> R<(Option<String>, Ty)> {
        match fn_item(n).expect("checked by the caller") {
            FnItem::Extern => Err(if self.unsafe_depth == 0 {
                unsafe_required(
                    line,
                    format!(
                        "the address of the C function `{n}` is an `unsafe fn` and is taken only inside `unsafe`: a safe pointer would call it with no `unsafe` anywhere (RFC-0011 N1, B6-2)"
                    ),
                )
            } else {
                err(
                    line,
                    format!(
                        "the address of the C function `{n}` is not in v0 yet: IR has no form for the address of an import (`func.addr` names a function with a body; RFC-0011 section 10.7, C5)"
                    ),
                )
                .with("rule", "not_in_v0")
            }),
            FnItem::Fn(Err((r, msg))) => Err(rule("type", r, line, msg)),
            FnItem::Fn(Ok(t)) => {
                if self.gpu {
                    return Err(cap_err(
                        "gpu",
                        line,
                        format!(
                            "`{n}` as a value: function pointers are rejected under `cap(gpu)` (RFC-0011 4.2, G1)"
                        ),
                    ));
                }
                Ok((Some(self.emit(Op::FuncAddr(format!("@{n}")), line)), t))
            }
        }
    }

    /// The function pointer type of the local `n`, if it is one that is called (`f(x)`).
    pub(super) fn fn_ptr_local(&self, n: &str) -> Option<Box<ir::FnSig>> {
        match self.lookup(n)? {
            Binding::Value(_, Ty::FnPtr(s)) | Binding::Slot(_, Ty::FnPtr(s), _) => Some(s),
            _ => None,
        }
    }

    /// The value `v` of the function pointer type `from` where `to` is expected: the one
    /// coercion between pointer types, by value only (RFC-0011 section 4.2). The signatures
    /// match exactly; `fn` becomes `unsafe fn`, never back; a `no_heap` promise may be
    /// dropped but never added; a `ui_thread` demand may be added but never dropped.
    pub(super) fn coerce_fn(
        &mut self,
        v: String,
        from: &ir::FnSig,
        to: &ir::FnSig,
        line: usize,
    ) -> R<String> {
        if from.src.sig != to.src.sig || from.params != to.params || from.ret != to.ret {
            return Err(err(
                line,
                format!(
                    "expected `{}`, found `{}`: function pointer types match exactly in their parameters and result (RFC-0011 4.2)",
                    fn_name(to),
                    fn_name(from)
                ),
            ));
        }
        if from.src.unsafe_fn && !to.src.unsafe_fn {
            return Err(rule(
                "type",
                "unsafe_fn",
                line,
                format!(
                    "expected `{}`, found `{}`: an `unsafe fn` never becomes a `fn`, since calling it needs `unsafe` (RFC-0011 4.2)",
                    fn_name(to),
                    fn_name(from)
                ),
            ));
        }
        if to.no_heap && !from.no_heap {
            return Err(cap_err(
                "no_heap",
                line,
                format!(
                    "expected `{}`, found `{}`: only a `no_heap` function converts to a `no_heap` pointer type (RFC-0011 4.2, E1)",
                    fn_name(to),
                    fn_name(from)
                ),
            ));
        }
        if from.ui_thread && !to.ui_thread {
            return Err(cap_err(
                "ui_thread",
                line,
                format!(
                    "expected `{}`, found `{}`: a `ui_thread` function converts only to a `ui_thread` pointer type, so it never reaches code that may run on another thread (RFC-0011 4.2, A7)",
                    fn_name(to),
                    fn_name(from)
                ),
            ));
        }
        Ok(v)
    }

    /// Checks a call through the pointer `n` of type `s` and returns the pointer, which the
    /// call path then calls with `call_indirect` (RFC-0011 section 4.2).
    pub(super) fn indirect_callee(&mut self, n: &str, s: &ir::FnSig, line: usize) -> R<String> {
        if self.sigs.base_has(n) {
            return Err(err(
                line,
                format!(
                    "the local `{n}` has the name of a function; rename it to call through it (a call by a function's name must mean that function)"
                ),
            )
            .with("rule", "fn_name_shadowed"));
        }
        if self.gpu {
            return Err(cap_err(
                "gpu",
                line,
                "a call through a function pointer under `cap(gpu)` (RFC-0011 4.2, G1)",
            ));
        }
        if s.src.unsafe_fn && self.unsafe_depth == 0 {
            return Err(unsafe_required(
                line,
                format!(
                    "`{n}` is an `{}`: it may point anywhere foreign code chose, so calling it needs `unsafe` (RFC-0011 4.2, N2a)",
                    fn_name(s)
                ),
            ));
        }
        if self.no_heap && !s.no_heap {
            return Err(cap_err(
                "no_heap",
                line,
                format!(
                    "`no_heap` code calls `{n}` of type `{}`, which is not `#[cap(no_heap)]` (RFC-0011 4.2, E1, E2)",
                    fn_name(s)
                ),
            )
            .with("fix", "give the pointer type `#[cap(no_heap)]` and point it only at `no_heap` functions"));
        }
        if s.ui_thread && !self.ui_thread {
            return Err(cap_err(
                "ui_thread",
                line,
                format!(
                    "`{n}` is a `#[cap(ui_thread)]` pointer, and only `ui_thread` code may call it (RFC-0011 4.2, A7)"
                ),
            ));
        }
        let p = match self.lookup(n) {
            Some(Binding::Value(v, _)) => v,
            Some(Binding::Slot(slot, _, _)) => self.emit(Op::Load(slot), line),
            _ => unreachable!("a function pointer local"),
        };
        let (params, ret) = fn_ty_info(s);
        self.sigs.push(
            n,
            Sig {
                params,
                ret,
                ext: false,
                ret_ref: None,
                ret_view: false,
                must_use: false,
                ret_kind: VKind::Elems,
                ret_holds: false,
            },
        );
        Ok(p)
    }

    /// A function pointer that foreign code returned (a `call_indirect` or C call result
    /// whose type is not an `Option`): null traps `boundary_null` (N2b, pass 6 minor 2).
    pub(super) fn null_check(&mut self, v: &str, line: usize) {
        let c = self.emit(Op::FnPtrIsNull(v.to_string()), line);
        let (bad, ok) = (self.new_label(), self.new_label());
        self.finish(
            Term::CondBr(c, (bad.clone(), vec![]), (ok.clone(), vec![])),
            line,
            bad,
        );
        self.finish(Term::Trap(Some(TRAP_BOUNDARY_NULL)), line, ok);
    }

    /// The `#[layout(c)]` field kind of the place `e` (`s.f`, `p.f`), with its index and the
    /// struct's name.
    pub(super) fn c_field_of(&self, e: &Expr) -> Option<CField> {
        let ExprKind::Field(base, f) = &e.kind else {
            return None;
        };
        let Some(Ty::Struct(n, _)) = self.place_ty(base) else {
            return None;
        };
        let l = layout_c(&n)?;
        let k = resource(&n)?.fields.iter().position(|x| x == f)?;
        Some(l.fields[k].clone())
    }

    /// The `#[layout(c)]` struct that `*x` reaches when `x` is a raw-pointer field (`s.f`)
    /// declared `*S` with `S` a `#[layout(c)]` struct (ADR-0024).
    pub(super) fn raw_deref_struct(&self, x: &Expr) -> Option<String> {
        match self.c_field_of(x)? {
            CField::Raw(Some(n)) => Some(n),
            _ => None,
        }
    }

    /// The place `*x` of the raw-pointer field `x` whose pointee is the `#[layout(c)]` struct
    /// `n` (ADR-0024): foreign C memory at the address the field holds, read field by field
    /// (`(*env.functions).get_version`). Only in a C library, whose host owns that memory, and
    /// only inside `unsafe`: the address is whatever foreign code wrote. The place is not
    /// writable, and nothing borrows it (`&*x` stays `*` of a reference parameter only).
    pub(super) fn raw_deref_place(
        &mut self,
        x: &Expr,
        n: &str,
        line: usize,
    ) -> R<(String, Ty, bool)> {
        if self.unsafe_depth == 0 {
            return Err(unsafe_required(
                line,
                "`*` of a raw pointer reads foreign memory at an address foreign code wrote; write it inside `unsafe` (RFC-0011 4.1, ADR-0024)",
            ));
        }
        if !c_library() || self.gpu {
            return Err(err(
                line,
                "`*` of a raw pointer reaches foreign C memory, which only a C library has (`compile_library`, ADR-0024)",
            )
            .with("rule", "not_in_v0"));
        }
        let (fp, _, _) = self.place(x)?;
        let addr = self.emit(Op::Load(fp), line);
        let ty = resource(n).expect("a registered #[layout(c)] struct").ty;
        let pt = Ty::Ptr {
            volatile: false,
            pointee: Box::new(ty.clone()),
            space: ir::Space::Private,
        };
        self.raw_place = true;
        Ok((self.emit(Op::IntToPtr(addr, pt), line), ty, false))
    }

    /// `let x = s.f;` of an `Option` field of a `#[layout(c)]` struct: the copy that converts
    /// the C layout into Onuri's `Option` (RFC-0011 4.1).
    pub(super) fn c_option_read(&mut self, e: &Expr, want: Option<&Ty>) -> R<(String, Ty)> {
        let line = e.line;
        let ExprKind::Field(_, f) = &e.kind else {
            unreachable!()
        };
        let opt = match self.c_field_of(e) {
            Some(CField::OptFn(opt)) => opt,
            _ => {
                return Err(err(
                    line,
                    format!(
                        "reading the `Option<&T>` field `{f}` is not in v0 yet: Onuri has no `Option<&T>` values outside a `#[layout(c)]` struct; read the address as a `*T` field inside `unsafe` instead"
                    ),
                )
                .with("rule", "not_in_v0"));
            }
        };
        if let Some(w) = want
            && *w != opt
        {
            return Err(err(
                line,
                format!("expected {}, found {}", ty_name(w), ty_name(&opt)),
            ));
        }
        self.c_copy = true;
        let r = self.place(e);
        self.c_copy = false;
        let (fp, _, _) = r?;
        let v = self.emit(Op::Load(fp), line);
        let null = self.emit(Op::FnPtrIsNull(v.clone()), line);
        // `Some` is variant 0 and `None` variant 1: the tag is "is null".
        let tag = self.emit(Op::Zext(u32t(), null), line);
        let slot = self.slot(opt.clone(), line);
        let tp = self.emit(Op::FieldAddr(slot.clone(), 0), line);
        self.emit_void(Op::Store(tp, tag), line);
        let pp = self.emit(Op::FieldAddr(slot.clone(), 1), line);
        self.emit_void(Op::Store(pp, v), line);
        Ok((slot, opt))
    }

    /// `s.f = e;` (or a literal's field) of an `Option` field of a `#[layout(c)]` struct at
    /// `dst`: Onuri's `Option` converted into the C layout (RFC-0011 4.1).
    pub(super) fn c_option_write(&mut self, dst: &str, kind: &CField, value: &Expr) -> R<()> {
        let line = value.line;
        match kind {
            CField::OptRef => {
                if !matches!(&value.kind, ExprKind::Variant(None, v, a) if v == "None" && a.is_empty())
                {
                    return Err(err(
                        line,
                        "an `Option<&T>` field of a `#[layout(c)]` struct can only be set to `None` in v0: handing foreign code an address of Onuri memory needs IR `ptrtoint` (RFC-0011 section 10.7, I3)",
                    )
                    .with("rule", "not_in_v0"));
                }
                let z = self.konst(u64t(), 0, line);
                self.emit_void(Op::Store(dst.to_string(), z), line);
                Ok(())
            }
            CField::OptFn(opt) => {
                let Ty::Struct(_, fs) = opt else {
                    unreachable!()
                };
                let fty = fs[1].clone();
                let tmp = self.slot(opt.clone(), line);
                self.move_into(&tmp, value, opt)?;
                let tp = self.emit(Op::FieldAddr(tmp.clone(), 0), line);
                let tag = self.emit(Op::Load(tp), line);
                let one = self.konst(u32t(), 1, line);
                let none = self.emit(Op::Cmp(CmpOp::Eq, tag, one), line);
                let (n, s, end) = (self.new_label(), self.new_label(), self.new_label());
                self.finish(
                    Term::CondBr(none, (n.clone(), vec![]), (s.clone(), vec![])),
                    line,
                    s,
                );
                let pp = self.emit(Op::FieldAddr(tmp, 1), line);
                let v = self.emit(Op::Load(pp), line);
                self.emit_void(Op::Store(dst.to_string(), v), line);
                self.finish(Term::Br(end.clone(), vec![]), line, n);
                let z = self.emit(Op::FnPtrNull(fty), line);
                self.emit_void(Op::Store(dst.to_string(), z), line);
                self.finish(Term::Br(end.clone(), vec![]), line, end);
                Ok(())
            }
            _ => unreachable!("an Option field"),
        }
    }

    /// `s.f = e;` where `s.f` is an `Option` field of a `#[layout(c)]` struct.
    pub(super) fn c_option_assign(&mut self, target: &Expr, kind: &CField, value: &Expr) -> R<()> {
        self.c_copy = true;
        let r = self.place(target);
        self.c_copy = false;
        let (p, _, m) = r?;
        if !m {
            return Err(err(
                target.line,
                "cannot assign to a field of a value that is not `var` or `&mut`",
            ));
        }
        self.c_option_write(&p, kind, value)
    }

    /// The literal `S { … }` of a `#[layout(c)]` struct at `dst`: padding is zero, and each
    /// `Option` and raw-pointer field is written in the C layout.
    pub(super) fn construct_c(
        &mut self,
        dst: &str,
        tyname: &str,
        info: &ResInfo,
        l: &CLayout,
        inits: &[(String, Expr)],
        line: usize,
    ) -> R<()> {
        let Ty::Struct(_, fts) = &info.ty else {
            unreachable!()
        };
        if let Some((n, _)) = inits
            .iter()
            .find(|(n, _)| !info.fields.contains(n) || n.starts_with('.'))
        {
            return Err(err(line, format!("`{tyname}` has no field `{n}`")));
        }
        for (k, f) in info.fields.iter().enumerate() {
            let p = self.emit(Op::FieldAddr(dst.to_string(), k as u32), line);
            if l.fields[k] == CField::Pad {
                let z = self.konst(u8t(), 0, line);
                self.emit_void(Op::Store(p, z), line);
                continue;
            }
            let mut found = inits.iter().filter(|(n, _)| n == f);
            let Some((_, e)) = found.next() else {
                return Err(err(line, format!("missing field `{f}` of `{tyname}`")));
            };
            if found.next().is_some() {
                return Err(err(line, format!("field `{f}` is given twice")));
            }
            match &l.fields[k] {
                k @ (CField::OptFn(_) | CField::OptRef) => self.c_option_write(&p, k, e)?,
                CField::Raw(_)
                    if self.unsafe_depth == 0 && !matches!(e.kind, ExprKind::Int(0, _)) =>
                {
                    return Err(unsafe_required(
                        e.line,
                        format!(
                            "field `{f}` is a raw pointer that foreign code may use: write an address there only inside `unsafe` (`0` is null and needs none)"
                        ),
                    ));
                }
                _ => self.init_field(&p, e, &fts[k])?,
            }
        }
        Ok(())
    }
}

impl Fx<'_> {
    /// `jnix_env_call(env, f)`, made only by the generated `JNI_OnLoad` (ADR-0037): calls
    /// `f: fn(&Env) -> i32` with the load's `JNIEnv*`, which `GetEnv` wrote as a `u64`. This
    /// is the one place a reference is made from an integer and passed on: the word is the
    /// `JNIEnv*` the JVM gave this thread, which is what a native's `env` parameter is.
    pub(super) fn jni_env_call(&mut self, args: &[Expr], line: usize) -> R<String> {
        let [env, f] = args else {
            return Err(err(line, "`jnix_env_call` takes two arguments"));
        };
        let u64t = Ty::Int {
            signed: false,
            bits: 64,
        };
        let (Some(env), _) = self.expr(env, Some(&u64t))? else {
            return Err(err(line, "`jnix_env_call`: env"));
        };
        let (Some(fp), Ty::FnPtr(sig)) = self.expr(f, None)? else {
            return Err(err(line, "`jnix_env_call` takes a function pointer"));
        };
        // Exactly `fn(&Env) -> i32`, as written in source: not `&mut Env`, not another
        // struct, no capability (ADR-0041 decision 5). `cg-a64` accepts the pointer made
        // here only in this form.
        let [pt @ Ty::Ptr { .. }] = sig.params.as_slice() else {
            return Err(err(line, "`jnix_env_call` takes a `fn(&Env) -> i32`"));
        };
        if fn_name(&sig) != "fn(&Env) -> i32" {
            return Err(err(line, "`jnix_env_call` takes a `fn(&Env) -> i32`"));
        }
        let p = self.emit(Op::IntToPtr(env, pt.clone()), line);
        Ok(self.emit(Op::CallIndirect(fp, vec![p]), line))
    }

    /// `jnix_register(env, cls, name, sig, f)`, made only by the generated `JNI_OnLoad`
    /// (`front::jni`, ADR-0031): `RegisterNatives(env, cls, &method, 1)` with a
    /// `JNINativeMethod { name, signature, fnPtr }` on the stack. The record holds Onuri
    /// addresses (the two name buffers and the glue's code address), which only IR can store:
    /// source has no `ptrtoint` (section 10.7, C1). `env` is the load's `JNIEnv*` as a `u64`;
    /// the table is read like `(*s.f).g` (ADR-0024 decision 1). The caller has checked that the
    /// `RegisterNatives` slot is not null.
    pub(super) fn jni_register(&mut self, args: &[Expr], line: usize) -> R<String> {
        let [env, cls, name, sig, f] = args else {
            return Err(err(line, "`jnix_register` takes five arguments"));
        };
        let u64t = Ty::Int {
            signed: false,
            bits: 64,
        };
        let i32t = Ty::Int {
            signed: true,
            bits: 32,
        };
        let (Some(env), _) = self.expr(env, Some(&u64t))? else {
            return Err(err(line, "`jnix_register`: env"));
        };
        let (Some(cls), _) = self.expr(cls, Some(&u64t))? else {
            return Err(err(line, "`jnix_register`: class"));
        };
        let (name, name_ty, _) = self.place(name)?;
        let (sig, sig_ty, _) = self.place(sig)?;
        let (Some(fp), fty @ Ty::FnPtr(_)) = self.expr(f, None)? else {
            return Err(err(line, "`jnix_register` takes a function pointer"));
        };
        let ptr = |t: Ty| Ty::Ptr {
            volatile: false,
            pointee: Box::new(t),
            space: ir::Space::Private,
        };
        let tag = self.fresh("");
        let nm = Ty::Struct(
            format!("jnix.NativeMethod{tag}"),
            vec![ptr(name_ty), ptr(sig_ty), fty],
        );
        let m = self.slot(nm.clone(), line);
        for (k, v) in [name, sig, fp].into_iter().enumerate() {
            let a = self.emit(Op::FieldAddr(m.clone(), k as u32), line);
            self.emit_void(Op::Store(a, v), line);
        }
        let word = Ty::Struct("jnix.EnvWord".into(), vec![u64t.clone()]);
        let p = self.emit(Op::IntToPtr(env.clone(), ptr(word)), line);
        let w = self.emit(Op::FieldAddr(p, 0), line);
        let table = self.emit(Op::Load(w), line);
        let rn = ir::FnSig {
            params: vec![u64t.clone(), u64t.clone(), ptr(nm), i32t.clone()],
            ret: i32t.clone(),
            no_heap: false,
            ui_thread: false,
            src: Default::default(),
        };
        let slot = super::super::jni::env_index("RegisterNatives") as u64;
        let view = Ty::Struct(
            format!("jnix.RegisterNatives{tag}"),
            vec![Ty::Array(Box::new(u64t), slot), Ty::FnPtr(Box::new(rn))],
        );
        let t = self.emit(Op::IntToPtr(table, ptr(view)), line);
        let fa = self.emit(Op::FieldAddr(t, 1), line);
        let rnf = self.emit(Op::Load(fa), line);
        let one = self.emit(Op::Const(i32t, ir::Lit::Int(1)), line);
        Ok(self.emit(Op::CallIndirect(rnf, vec![env, cls, m, one]), line))
    }
}
