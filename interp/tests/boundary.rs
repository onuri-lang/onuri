//! RFC-0011 core steps 1–2 in the frontend: function pointer types and values (section 4.2),
//! capabilities as part of the type, `unsafe fn` from foreign data, `#[layout(c)]` structs
//! (section 4.1) and the boundary-type check of foreign signatures, with every must-reject
//! program the RFC names for these steps (sections 4.10, 4.11, 10.6). The same programs run
//! natively in `cg-a64/tests/fnptr_src.rs`.

use onuri_interp::Diag;
use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{Machine, Outcome, Val};
use onuri_interp::ir::{Op, Term, Ty};

fn compile(src: &str) -> Result<onuri_interp::ir::Module, Diag> {
    compile_with(src, Candidate::A)
}

fn run(src: &str) -> u64 {
    let m = compile(src).unwrap_or_else(|d| panic!("{}\n{src}", d.to_json()));
    check(&m).unwrap_or_else(|ds| panic!("{}", ds[0].to_json()));
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    match vm.run_entry().unwrap() {
        Outcome::Returned(Val::Int { v, .. }) => v,
        o => panic!("{o:?}"),
    }
}

fn reject(src: &str) -> Diag {
    match compile(src) {
        Ok(_) => panic!("compiled, but must fail:\n{src}"),
        Err(d) => d,
    }
}

fn extra<'d>(d: &'d Diag, k: &str) -> Option<&'d str> {
    d.extra
        .iter()
        .find(|(x, _)| *x == k)
        .map(|(_, v)| v.as_str())
}

/// Must fail with the `rule` (or, for `capability`, the kind and the capability).
fn rejects(src: &str, want: &str) {
    let d = reject(src);
    let got = if d.kind == "capability" {
        format!("capability {}", extra(&d, "cap").unwrap_or(""))
    } else {
        extra(&d, "rule").unwrap_or(&d.msg).to_string()
    };
    assert!(
        got == want || (want == "mismatch" && d.msg.contains("expected")),
        "want {want}, got {got}: {}\n{src}",
        d.to_json()
    );
}

const FNS: &str = "
fn double(x: u32) -> u32 { return x * 2; }
fn triple(x: u32) -> u32 { return x * 3; }
#[cap(no_heap)] fn sq(x: u32) -> u32 { return x * x; }
#[cap(ui_thread)] fn on_ui(x: u32) -> u32 { return x + 100; }
fn apply(f: fn(u32) -> u32, x: u32) -> u32 { return f(x); }
fn pick(b: bool) -> fn(u32) -> u32 { if b { return double; } return triple; }
fn bump(c: &mut u32) { *c += 1; }
struct P { x: u32, y: u32 }
fn sum(p: &P) -> u32 { return p.x + p.y; }
";

#[test]
fn pointers_from_named_functions_are_called_safely() {
    let src = format!(
        "{FNS}
#[entry] fn main() -> u32 {{
    let f: fn(u32) -> u32 = double;
    var g = triple;
    let a = f(21);
    let b = g(2);
    g = double;
    let c = apply(g, 5) + apply(triple, 1);
    let h = pick(false);
    let n: fn(u32) -> u32 = sq;
    let d = h(3) + n(4);
    let k: fn(&mut u32) = bump;
    var m = 7u32;
    k(&mut m);
    let s: fn(&P) -> u32 = sum;
    let pt = P {{ x: 30, y: 12 }};
    return a + b + c + d + m + s(&pt);
}}"
    );
    assert_eq!(run(&src), 42 + 6 + 10 + 3 + 9 + 16 + 8 + 42);
}

#[test]
fn no_heap_pointers_reach_no_heap_code() {
    let src = format!(
        "{FNS}
#[cap(no_heap)] fn run_nh(f: #[cap(no_heap)] fn(u32) -> u32) -> u32 {{ return f(3); }}
#[entry] fn main() -> u32 {{ let f: #[cap(no_heap)] fn(u32) -> u32 = sq; return run_nh(f) + run_nh(sq); }}"
    );
    assert_eq!(run(&src), 18);
}

#[test]
fn ui_thread_pointers_are_called_from_ui_thread_code() {
    let src = format!(
        "{FNS}
#[cap(ui_thread)] fn ui(f: #[cap(ui_thread)] fn(u32) -> u32) -> u32 {{ return f(1); }}
#[cap(ui_thread)] fn go() -> u32 {{ let p: #[cap(ui_thread)] fn(u32) -> u32 = double; return ui(on_ui) + ui(p); }}
#[entry] fn main() -> u32 {{ return 0; }}"
    );
    compile(&src).unwrap_or_else(|d| panic!("{}", d.to_json()));
}

/// Section 4.2: `fn` coerces to `unsafe fn` by value, never back; calling an `unsafe fn` needs
/// `unsafe` (N2a).
#[test]
fn unsafe_fn_pointers() {
    let ok = format!(
        "{FNS}
fn call(f: unsafe fn(u32) -> u32) -> u32 {{ return unsafe {{ f(4) }}; }}
#[entry] fn main() -> u32 {{ let u: unsafe fn(u32) -> u32 = double; return call(u) + call(triple); }}"
    );
    assert_eq!(run(&ok), 20);
    rejects(
        &format!(
            "{FNS} #[entry] fn main() -> u32 {{ let u: unsafe fn(u32) -> u32 = double; return u(1); }}"
        ),
        "unsafe_required",
    );
    rejects(
        &format!(
            "{FNS} #[entry] fn main() -> u32 {{ let u: unsafe fn(u32) -> u32 = double; let f: fn(u32) -> u32 = u; return 0; }}"
        ),
        "unsafe_fn",
    );
}

/// Section 4.2: capabilities are part of the type, and the conversion is by value only.
#[test]
fn capabilities_through_pointer_types_are_checked() {
    // `no_heap` is a promise: only a `no_heap` function converts to a `no_heap` type …
    rejects(
        &format!(
            "{FNS} #[entry] fn main() -> u32 {{ let f: #[cap(no_heap)] fn(u32) -> u32 = double; return 0; }}"
        ),
        "capability no_heap",
    );
    // … and `no_heap` code calls only `no_heap` pointers (E1, E2).
    rejects(
        &format!(
            "{FNS} #[cap(no_heap)] fn nh(f: fn(u32) -> u32) -> u32 {{ return f(1); }} #[entry] fn main() -> u32 {{ return 0; }}"
        ),
        "capability no_heap",
    );
    // `ui_thread` is a demand: a `ui_thread` function never reaches a plain type …
    rejects(
        &format!("{FNS} #[entry] fn main() -> u32 {{ let f: fn(u32) -> u32 = on_ui; return 0; }}"),
        "capability ui_thread",
    );
    rejects(
        &format!("{FNS} #[entry] fn main() -> u32 {{ return apply(on_ui, 1); }}"),
        "capability ui_thread",
    );
    // … and only `ui_thread` code calls a `ui_thread` pointer (A7).
    rejects(
        &format!(
            "{FNS} fn bg(f: #[cap(ui_thread)] fn(u32) -> u32) -> u32 {{ return f(1); }} #[entry] fn main() -> u32 {{ return 0; }}"
        ),
        "capability ui_thread",
    );
    // Not under `&mut` (pass 1, hole 6) …
    rejects(
        &format!(
            "{FNS} fn put(s: &mut Option<fn(u32) -> u32>) {{ }}
#[entry] fn main() -> u32 {{ var o: Option<#[cap(no_heap)] fn(u32) -> u32> = Some(sq); put(&mut o); return 0; }}"
        ),
        "mismatch",
    );
    // … and parameter types match exactly.
    rejects(
        &format!(
            "{FNS} fn takes(g: fn(u32) -> u32) -> u32 {{ return 0; }}
fn takes_nh(g: #[cap(no_heap)] fn(u32) -> u32) -> u32 {{ return 0; }}
#[entry] fn main() -> u32 {{ let f: fn(fn(u32) -> u32) -> u32 = takes_nh; return 0; }}"
        ),
        "mismatch",
    );
}

#[test]
fn function_pointers_have_no_equality() {
    let d = reject(&format!(
        "{FNS} #[entry] fn main() -> u32 {{ let f: fn(u32) -> u32 = double; let g: fn(u32) -> u32 = triple; if f == g {{ return 1; }} return 0; }}"
    ));
    assert!(d.msg.contains("cannot be used on"), "{}", d.to_json());
}

/// G1: no function pointer under `cap(gpu)`.
#[test]
fn gpu_has_no_function_pointers() {
    rejects(
        &format!(
            "{FNS} #[cap(gpu)] fn k(x: u32) -> u32 {{ let f: fn(u32) -> u32 = double; return x; }} #[entry] fn main() -> u32 {{ return 0; }}"
        ),
        "capability gpu",
    );
    let m = compile(&format!(
        "{FNS} #[cap(gpu)] fn k(f: fn(u32) -> u32) -> u32 {{ return 0; }} #[entry] fn main() -> u32 {{ return 0; }}"
    ))
    .unwrap();
    let ds = check(&m).unwrap_err();
    assert!(
        ds.iter()
            .any(|d| d.kind == "capability" && extra(d, "cap") == Some("gpu")),
        "{ds:?}"
    );
}

/// N1, B6-2: the address of a C import is an `unsafe fn`, taken only inside `unsafe`.
#[test]
fn the_address_of_a_c_import_needs_unsafe() {
    rejects(
        "extern fn c_add(x: u32) -> u32;
#[entry] fn main() -> u32 { let f: unsafe fn(u32) -> u32 = c_add; return 0; }",
        "unsafe_required",
    );
    // Inside `unsafe` it needs import addresses in IR (core step 3).
    rejects(
        "extern fn c_add(x: u32) -> u32;
#[entry] fn main() -> u32 { let f: unsafe fn(u32) -> u32 = unsafe { c_add }; return 0; }",
        "not_in_v0",
    );
}

/// Section 4.2, H7: taking the address of an export is an error.
#[test]
fn the_address_of_an_export_is_an_error() {
    rejects(
        "#[export(\"on_e\")] pub fn e(x: u32) -> u32 { return x; }
#[entry] fn main() -> u32 { let f: fn(u32) -> u32 = e; return 0; }",
        "export_address",
    );
    // And an entry, an `async fn` or a handler has no pointer either.
    rejects(
        "fn f() {} #[entry] fn main() -> u32 { let g: fn() -> u32 = main; return 0; }",
        "fn_value",
    );
}

/// A local that holds a pointer may not hide a function's name, and a call through a pointer
/// may not borrow a `global var` (it may reach any address-taken function or foreign code).
#[test]
fn calls_through_pointers_stay_visible_to_the_global_rules() {
    rejects(
        &format!(
            "{FNS} #[entry] fn main() -> u32 {{ let double: fn(u32) -> u32 = triple; return double(1); }}"
        ),
        "fn_name_shadowed",
    );
    rejects(
        &format!(
            "{FNS} global var G: u32 = 1;
#[entry] fn main() -> u32 {{ let k: fn(&mut u32) = bump; k(&mut G); return G; }}"
        ),
        "global_borrow_call",
    );
}

/// N2d: every function foreign code may enter checks each function-pointer parameter for
/// null at entry; internal functions do not.
#[test]
fn foreign_entries_check_function_pointer_parameters() {
    let m = compile(&format!(
        "{FNS}
#[export(\"run_cb\")] pub fn run_cb(f: unsafe fn(u32) -> u32) -> u32 {{ return unsafe {{ f(2) }}; }}
fn internal(f: fn(u32) -> u32) -> u32 {{ return f(1); }}
fn taken(f: fn(u32) -> u32) -> u32 {{ return f(1); }}
#[entry] fn main() -> u32 {{ let t: fn(fn(u32) -> u32) -> u32 = taken; return internal(double) + t(double); }}"
    ))
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    let traps = |name: &str| {
        m.func(name)
            .unwrap()
            .blocks
            .iter()
            .any(|b| b.term == Term::Trap(Some(onuri_interp::front::lower::TRAP_BOUNDARY_NULL)))
    };
    assert!(traps("@run_cb"));
    assert!(traps("@taken"));
    assert!(!traps("@internal"));
    // No source-only part of a pointer type reaches IR.
    for f in &m.fns {
        for (_, t) in &f.params {
            if let Ty::FnPtr(s) = t {
                assert_eq!(s.src, Default::default());
            }
        }
    }
}

/// N2b: a function pointer that a foreign pointer returns is checked for null.
#[test]
fn foreign_function_pointer_results_are_checked() {
    let m = compile(
        "fn one() -> u32 { return 1; }
fn give() -> unsafe fn() -> u32 { return one; }
#[entry] fn main() -> u32 { let g: unsafe fn() -> unsafe fn() -> u32 = give; let h = unsafe { g() }; return unsafe { h() }; }",
    )
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    let main = m.func("@main").unwrap();
    assert!(
        main.blocks
            .iter()
            .flat_map(|b| &b.insts)
            .any(|i| matches!(i.op, Op::FnPtrIsNull(_)))
    );
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    assert!(matches!(
        vm.run_entry().unwrap(),
        Outcome::Returned(Val::Int { v: 1, .. })
    ));
}

const TABLE: &str = "
#[layout(c)] struct Inner { a: u8, b: u32 }
#[layout(c)] struct Table {
    tag: u8,
    on_a: Option<unsafe fn(u32) -> u32>,
    on_b: Option<unsafe fn(u32) -> u32>,
    n: u16,
    inner: Inner,
    raw: *mut u8,
    obj: Option<&Inner>,
}
fn inc(x: u32) -> u32 { return x + 1; }
";

/// Section 4.1: the one layout rule (each scalar aligned to its size, padded to the largest
/// alignment, pointer-sized fields 8 bytes).
#[test]
fn layout_c_structs_have_the_c_layout() {
    let m = compile(&format!(
        "{TABLE} #[entry] fn main() -> u32 {{ var t = Table {{ tag: 1u8, on_a: Some(inc), on_b: None, n: 2u16, inner: Inner {{ a: 3u8, b: 4 }}, raw: 0, obj: None }}; return 0; }}"
    ))
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    let t = m
        .func("@main")
        .unwrap()
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .find_map(|i| match &i.op {
            Op::StackAlloc(t @ Ty::Struct(n, _)) if n == "Table" => Some(t.clone()),
            _ => None,
        })
        .unwrap();
    let Ty::Struct(_, fs) = &t else {
        unreachable!()
    };
    // Offsets of the named fields: the C offsets on AAPCS64 and SysV.
    let mut at = 0u64;
    let mut offs = Vec::new();
    for f in fs {
        offs.push(at);
        at += f.size().unwrap();
    }
    // tag 0, on_a 8, on_b 16, n 24, inner 28 (size 8, align 4), raw 40, obj 48; size 56.
    assert_eq!(t.size(), Some(56));
    let kinds: Vec<(u64, &Ty)> = offs.iter().copied().zip(fs).collect();
    let at_of = |o: u64| {
        kinds
            .iter()
            .find(|(x, f)| *x == o && !matches!(f, Ty::Int { bits: 8, .. }))
            .map(|(_, f)| (*f).clone())
    };
    assert!(matches!(at_of(8), Some(Ty::FnPtr(_))));
    assert!(matches!(at_of(16), Some(Ty::FnPtr(_))));
    assert!(matches!(at_of(24), Some(Ty::Int { bits: 16, .. })));
    assert!(matches!(at_of(28), Some(Ty::Struct(ref n, _)) if n == "Inner"));
    assert!(matches!(at_of(40), Some(Ty::Int { bits: 64, .. })));
    assert!(matches!(at_of(48), Some(Ty::Int { bits: 64, .. })));
}

/// `Option` fields are copied out and written whole, converting between the two layouts.
#[test]
fn option_function_fields_are_copied() {
    let src = format!(
        "{TABLE}
#[entry] fn main() -> u32 {{
    var t = Table {{ tag: 1u8, on_a: Some(inc), on_b: None, n: 2u16, inner: Inner {{ a: 3u8, b: 4 }}, raw: 0, obj: None }};
    var r = 0u32;
    let a = t.on_a;
    match a {{ Some(f) => {{ r = unsafe {{ f(41) }}; }} None => {{ r = 1000; }} }}
    let b = t.on_b;
    if let Some(g) = b {{ r += 1000; }}
    t.on_b = a;
    let c: Option<unsafe fn(u32) -> u32> = t.on_b;
    match c {{ Some(h) => {{ r += unsafe {{ h(0) }}; }} None => {{ }} }}
    t.on_a = None;
    let d = t.on_a;
    if let Some(x) = d {{ r += 1000; }}
    t.obj = None;
    return r + (t.n as u32) + t.inner.b;
}}"
    );
    assert_eq!(run(&src), 42 + 1 + 2 + 4);
}

/// Section 4.1, pass 1 hole 2 and the partial item of 4.11: an `Option` field of a
/// `#[layout(c)]` struct is never borrowed, nor matched or called a method on in place.
#[test]
fn option_fields_are_never_borrowed() {
    let pre = format!(
        "{TABLE} fn peek(o: &Option<unsafe fn(u32) -> u32>) {{ }}
#[entry] fn main() -> u32 {{ var t = Table {{ tag: 1u8, on_a: Some(inc), on_b: None, n: 2u16, inner: Inner {{ a: 3u8, b: 4 }}, raw: 0, obj: None }};"
    );
    for body in [
        "peek(&t.on_a);",
        "let r = &mut t.on_a;",
        "let s = t.on_a.is_some();",
        "match t.on_a { Some(f) => { } None => { } }",
        "match &t.on_b { Some(f) => { } None => { } }",
    ] {
        rejects(
            &format!("{pre} {body} return 0; }}"),
            "boundary_option_borrow",
        );
    }
    // An `Option<&T>` field is set only to `None` in v0, and not read yet.
    rejects(
        &format!("{pre} let i = Inner {{ a: 1u8, b: 2 }}; t.obj = Some(&i); return 0; }}"),
        "not_in_v0",
    );
    rejects(&format!("{pre} let o = t.obj; return 0; }}"), "not_in_v0");
    // A raw-pointer field is an address read and written inside `unsafe`.
    rejects(
        &format!("{pre} let p = t.raw; return 0; }}"),
        "unsafe_required",
    );
    assert_eq!(
        run(&format!(
            "{TABLE} #[entry] fn main() -> u32 {{ var t = Table {{ tag: 1u8, on_a: None, on_b: None, n: 2u16, inner: Inner {{ a: 3u8, b: 4 }}, raw: 0, obj: None }}; unsafe {{ t.raw = 16u64; }} return unsafe {{ t.raw }} as u32; }}"
        )),
        16
    );
}

/// Section 4.1 field rules: `bool`, references, `Option<&mut T>`, non-`Option` and safe
/// function pointers, and non-boundary types are not `#[layout(c)]` fields (N2c, N5, M5-2).
#[test]
fn layout_c_field_rules() {
    let field = |t: &str| {
        format!("#[layout(c)] struct S {{ x: {t} }} #[entry] fn main() -> u32 {{ return 0; }}")
    };
    for t in [
        "bool",
        "[bool; 4]",
        "*bool",
        "*mut [bool; 2]",
        "Option<&bool>",
        "&u32",
        "&mut u32",
        "Option<&mut u32>",
        "fn(u32) -> u32",
        "unsafe fn(u32) -> u32",
        "Option<fn(u32) -> u32>",
        "Option<unsafe fn(&bool)>",
        "Option<u32>",
        "Plain",
    ] {
        let src = format!("struct Plain {{ a: u32 }} {}", field(t));
        rejects(&src, "boundary_type");
    }
    rejects(
        &field("Option<#[cap(no_heap)] unsafe fn(u32) -> u32>"),
        "capability no_heap",
    );
    rejects(
        &field("*#[cap(no_heap)] unsafe fn(u32)"),
        "capability no_heap",
    );
}

/// N5: a `#[layout(c)]` struct with an `Option<&T>` field has a lifetime.
#[test]
fn layout_c_structs_with_references_have_a_lifetime() {
    rejects(
        "#[layout(c)] struct R { p: Option<&u32> } global var G: R = 0; #[entry] fn main() -> u32 { return 0; }",
        "boundary_handle_escapes",
    );
}

/// Section 4.1: boundary signatures of exports and C functions, and of the function
/// pointer types in them (M5-2, N2a, E3, struct by value).
#[test]
fn boundary_signatures() {
    let ex = |sig: &str| {
        format!(
            "#[layout(c)] pub struct S {{ a: u32 }}
#[export(\"e\")] pub fn e({sig}) {{ }}
#[entry] fn main() -> u32 {{ return 0; }}"
        )
    };
    for sig in [
        "p: &[bool; 4]",
        "p: *bool",
        "f: fn(u32)",
        "f: unsafe fn(*bool)",
        "f: unsafe fn(fn())",
        "p: &u32",
    ] {
        rejects(&ex(sig), "boundary_type");
    }
    rejects(&ex("s: S"), "boundary_struct_by_value");
    rejects(
        &ex("f: #[cap(no_heap)] unsafe fn(u32)"),
        "capability no_heap",
    );
    rejects(
        "extern fn c_take(p: *bool); #[entry] fn main() -> u32 { return 0; }",
        "boundary_type",
    );
    rejects(
        "extern fn c_cb(f: fn(u32)); #[entry] fn main() -> u32 { return 0; }",
        "boundary_type",
    );
    // Accepted: scalars, `bool` by value, `&mut` scalars, `&S`, raw pointers, `unsafe fn`.
    compile(&ex(
        "a: u32, b: bool, c: &mut u32, s: &S, m: &mut S, p: *u8, f: unsafe fn(u32, bool) -> u32",
    ))
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
}

/// Function pointer types are candidate A only, and a type a pointer cannot hold is named.
#[test]
fn unsupported_pointer_types_are_named() {
    let d = reject("fn f(s: &str) {} #[entry] fn main() -> u32 { let g: fn(&str) = f; return 0; }");
    assert!(d.msg.contains("view"), "{}", d.to_json());
    let d = reject("const F: fn() = f; fn f() {} #[entry] fn main() -> u32 { return 0; }");
    assert!(d.msg.contains("function pointer"), "{}", d.to_json());
}

const NEST: &str = "
#[layout(c)] struct In { a: u32 }
#[layout(c)] struct T { o: Option<&In> }
#[layout(c)] struct W { t: T }
";

/// N5 through nesting and collections (review of #131): a struct holding, at any depth, one
/// with an `Option<&T>` field is not plain data, and no global, collection in a global or
/// task parameter holds it.
#[test]
fn references_in_layout_c_structs_have_a_lifetime_at_any_depth() {
    for decl in [
        "global var G: Vec<W> = Vec::new();",
        "global var G: Vec<T> = Vec::new();",
        "global var G: Map<u32, T> = Map::new();",
        "global var G: FixedVec<W, 4> = FixedVec::new();",
    ] {
        rejects(
            &format!("{NEST} {decl} #[entry] fn main() -> u32 {{ return 0; }}"),
            "boundary_handle_escapes",
        );
    }
    rejects(
        &format!(
            "{NEST} #[tasks(2)] async fn w(t: Vec<T>) {{ }} #[entry] fn main() -> u32 {{ return 0; }}"
        ),
        "boundary_handle_escapes",
    );
    rejects(
        &format!(
            "{NEST} #[tasks(2)] async fn w(t: W) {{ }} #[entry] fn main() -> u32 {{ return 0; }}"
        ),
        "boundary_handle_escapes",
    );
    // A `W` is moved, not copied: it cannot be bound twice.
    let d = reject(&format!(
        "{NEST} #[entry] fn main() -> u32 {{ let w = W {{ t: T {{ o: None }} }}; let x = w; let y = w; return 0; }}"
    ));
    assert!(d.msg.contains("moved"), "{}", d.to_json());
}

/// RFC-0011 4.1: no `#[layout(c)]` struct with a pointer field under `cap(gpu)`, at any depth
/// (its fields lower to `u64` and `fnptr`, which the IR checker cannot tell from data).
#[test]
fn gpu_code_has_no_layout_c_pointer_fields() {
    let pre = "#[layout(c)] struct H { n: u32, p: *mut u8 }
#[layout(c)] struct F { cb: Option<unsafe fn(u32)> }
#[layout(c)] struct R { r: Option<&u32> }
#[layout(c)] struct Outer { h: H }
#[layout(c)] struct Plain { a: u32, b: f32 }";
    for sig in ["h: &H", "f: &mut F", "r: &R", "o: &Outer", "hs: &[H]"] {
        rejects(
            &format!(
                "{pre} #[cap(gpu)] fn k({sig}) -> u32 {{ return 0; }} #[entry] fn main() -> u32 {{ return 0; }}"
            ),
            "capability gpu",
        );
    }
    rejects(
        &format!(
            "{pre} #[cap(gpu)] fn k() -> u32 {{ let f = F {{ cb: None }}; return 0; }} #[entry] fn main() -> u32 {{ return 0; }}"
        ),
        "capability gpu",
    );
    // Scalar-only `#[layout(c)]` structs stay legal in kernels.
    compile(&format!(
        "{pre} #[cap(gpu)] fn k(p: &Plain) -> u32 {{ return p.a; }} #[entry] fn main() -> u32 {{ return 0; }}"
    ))
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
}

/// "At any depth" behind raw pointers (review of #131): through named structs, enums,
/// arrays and further pointers, never `bool`, a function pointer other than a
/// `#[layout(c)]` `Option<unsafe fn>` field, a `no_heap` pointer type or Onuri's tagged
/// `Option` of a reference or function pointer.
#[test]
fn raw_pointees_are_checked_at_any_depth() {
    let pre = "pub struct B { x: u32, b: bool }
pub struct NB { inner: B }
pub struct Fs { f: fn(u32) }
pub struct Us { f: unsafe fn(u32) }
pub struct On { f: Option<unsafe fn(u32)> }
pub enum E { A(bool), Z }
#[layout(c)] pub struct Ok1 { cb: Option<unsafe fn(u32)>, n: u32 }
#[layout(c)] pub struct Host { n: u32 }";
    let pointees = [
        "B",
        "NB",
        "Fs",
        "Us",
        "On",
        "E",
        "[NB; 2]",
        "*B",
        "Option<unsafe fn()>",
    ];
    for p in pointees {
        rejects(
            &format!(
                "{pre} #[export(\"e\")] pub fn e(p: *{p}) {{ }} #[entry] fn main() -> u32 {{ return 0; }}"
            ),
            "boundary_type",
        );
        rejects(
            &format!("{pre} extern fn c(p: *{p}); #[entry] fn main() -> u32 {{ return 0; }}"),
            "boundary_type",
        );
        rejects(
            &format!(
                "{pre} #[layout(c)] struct L {{ raw: *mut {p} }} #[entry] fn main() -> u32 {{ return 0; }}"
            ),
            "boundary_type",
        );
        rejects(
            &format!(
                "{pre} #[layout(c)] struct L {{ cb: Option<unsafe fn(*{p})> }} #[entry] fn main() -> u32 {{ return 0; }}"
            ),
            "boundary_type",
        );
    }
    rejects(
        &format!(
            "struct N {{ f: #[cap(no_heap)] fn(u32) }} {pre} extern fn c(p: *N); #[entry] fn main() -> u32 {{ return 0; }}"
        ),
        "capability no_heap",
    );
    // Accepted: plain data and `#[layout(c)]` structs behind raw pointers.
    compile(&format!(
        "{pre} struct Data {{ a: u32, h: Host }} extern fn c(a: *Ok1, b: *Data, d: *[u8; 4]); #[entry] fn main() -> u32 {{ return 0; }}"
    ))
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
}

/// C1 (decision of the #131 review): a `*T` parameter or result of an export, a C function or
/// a function pointer type is an address (IR `u64`): NULL is an ordinary value
/// (`savedState`, `JNI_OnLoad`'s `reserved`, `getenv`), never a `boundary_null` trap.
#[test]
fn raw_pointer_parameters_and_results_are_addresses() {
    let m = compile(
        "#[export(\"take\")] pub fn take(state: *u8, size: u64) -> u32 { return 7; }
extern fn getenv(name: *u8) -> *u8;
fn cb(data: *mut u8) -> *u8 { return data; }
#[entry] fn main() -> u32 { let f: unsafe fn(*mut u8) -> *u8 = cb; return 0; }",
    )
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    let u64t = Ty::Int {
        signed: false,
        bits: 64,
    };
    assert_eq!(m.func("@take").unwrap().params[0].1, u64t);
    assert_eq!(m.func("@cb").unwrap().params[0].1, u64t);
    assert_eq!(m.func("@cb").unwrap().ret, u64t);
    let getenv = m.externs.iter().find(|e| e.name == "@getenv").unwrap();
    assert_eq!(getenv.ret, u64t);
    // An extern's `*T` parameter takes Onuri addresses (`addr_of`) and stays `ptr`.
    assert!(matches!(getenv.params[0], Ty::Ptr { .. }));
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    let null = Val::Int {
        v: 0,
        signed: false,
        bits: 64,
    };
    assert!(matches!(
        vm.call_export("take", vec![null.clone(), null]).unwrap(),
        Outcome::Returned(Val::Int { v: 7, .. })
    ));
}

/// The by-value coercion applies to `if`/`match` branches too.
#[test]
fn branches_coerce_function_pointers() {
    let src = format!(
        "{FNS}
#[entry] fn main() -> u32 {{
    let c = true;
    let f: fn(u32) -> u32 = if c {{ sq }} else {{ double }};
    let g = if c {{ double }} else {{ sq }};
    let u: unsafe fn(u32) -> u32 = match c {{ true => triple, false => sq }};
    return f(3) + g(1) + unsafe {{ u(1) }};
}}"
    );
    let src = src.replace(
        "match c { true => triple, false => sq }",
        "if c { triple } else { sq }",
    );
    assert_eq!(run(&src), 9 + 2 + 3);
    rejects(
        &format!(
            "{FNS} #[entry] fn main() -> u32 {{ let c = true; let g = if c {{ sq }} else {{ double }}; return 0; }}"
        ),
        "capability no_heap",
    );
}

/// Review of #131, B2: std collections of function pointers (or values that hold one) are
/// `fnptr_in_collection`, a source diagnostic instead of a raw IR verify error from the
/// generated methods (issue #147 tracks support). Fixed arrays and struct fields keep working.
#[test]
fn function_pointers_are_not_collection_elements() {
    for (decl, init) in [
        ("Vec<fn(u32) -> u32>", "Vec::new()"),
        ("Vec<Option<fn(u32) -> u32>>", "Vec::new()"),
        ("FixedVec<fn(u32) -> u32, 4>", "FixedVec::new()"),
        ("Map<u32, fn(u32) -> u32>", "Map::new()"),
        ("FixedMap<u32, fn(u32) -> u32, 4>", "FixedMap::new()"),
        ("Vec<H>", "Vec::new()"),
    ] {
        let src = format!(
            "{FNS}
struct H {{ f: fn(u32) -> u32 }}
#[entry] fn main() -> u32 {{
    var v: {decl} = {init};
    return 0;
}}
"
        );
        rejects(&src, "fnptr_in_collection");
    }
    let ok = format!(
        "{FNS}
struct H {{ f: fn(u32) -> u32 }}
#[entry] fn main() -> u32 {{
    let a: [fn(u32) -> u32; 2] = [double, triple];
    let hs = [H {{ f: double }}, H {{ f: sq }}];
    let f = a[1];
    let g = hs[1].f;
    return f(2) + g(3);
}}
"
    );
    assert_eq!(run(&ok), 15);
}

// ---------------------------------------------------------------------------
// ADR-0024: `(*s.f).g`, a field of the `#[layout(c)]` struct that a raw-pointer field points
// at, read inside `unsafe` in a C library (the `JNIEnv` function table of criterion 1c).

const C_TABLE: &str = "
#[layout(c)] pub struct Env { functions: *Table, data: *u32 }
#[layout(c)] pub struct Table {
    r0: [u64; 2],
    get: Option<unsafe fn(&Env, u64) -> i32>,
    n: u32,
    ui: Option<#[cap(ui_thread)] unsafe fn(&Env) -> i32>,
    other: Option<&Other>,
    inner: Other,
}
#[layout(c)] pub struct Other { x: u32 }
";

fn lib(body: &str) -> Result<onuri_interp::ir::Module, Diag> {
    onuri_interp::front::compile_library(&format!("{C_TABLE}{body}"), Candidate::A)
}

fn lib_rejects(body: &str, want: &str) {
    let d = match lib(body) {
        Ok(_) => panic!("compiled, but must fail:\n{body}"),
        Err(d) => d,
    };
    let got = if d.kind == "capability" {
        format!("capability {}", extra(&d, "cap").unwrap_or(""))
    } else {
        extra(&d, "rule").unwrap_or(&d.msg).to_string()
    };
    assert!(
        got.contains(want),
        "want {want}, got {got}: {}\n{body}",
        d.to_json()
    );
}

#[test]
fn raw_pointer_fields_reach_a_c_table() {
    // Two C structs that point at each other (JNIEnv and its table) are laid out; a
    // function pointer read from the table is called inside `unsafe`.
    let m = lib("
#[export(\"get\")] pub fn get(e: &Env, s: u64) -> i32 {
    unsafe {
        let f = (*e.functions).get;
        let n = (*e.functions).n;
        match f { Some(g) => { return g(e, s) + n as i32; } None => { return -1; } }
    }
}")
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    check(&m).unwrap_or_else(|ds| panic!("{}", ds[0].to_json()));
    // The table is reached by `inttoptr` of the address the field holds, as a private
    // pointer to the struct (RFC-0011 section 7: a host address that foreign code gave).
    let f = m.fns.iter().find(|f| f.name == "@get").unwrap();
    assert!(f.blocks.iter().flat_map(|b| &b.insts).any(|i| matches!(
        &i.op,
        Op::IntToPtr(_, Ty::Ptr { volatile: false, pointee, .. }) if matches!(pointee.as_ref(), Ty::Struct(n, _) if n == "Table")
    )));
}

#[test]
fn raw_pointer_reads_are_unsafe_and_only_in_a_c_library() {
    let read =
        "#[export(\"get\")] pub fn get(e: &Env) -> u32 { return unsafe { (*e.functions).n }; }";
    // Outside `unsafe`: the address is whatever foreign code wrote.
    lib_rejects(
        "#[export(\"get\")] pub fn get(e: &Env) -> u32 { let t = unsafe { e.functions }; return (*e.functions).n; }",
        "unsafe_required",
    );
    // An executable has no foreign C memory.
    let d = compile(&format!(
        "{C_TABLE}{read}\n#[entry] fn main() -> u32 {{ return 0; }}"
    ))
    .unwrap_err();
    assert_eq!(extra(&d, "rule"), Some("not_in_v0"), "{}", d.to_json());
    lib(read).unwrap();
}

#[test]
fn raw_pointer_places_are_read_one_field_at_a_time() {
    // Not written: foreign memory stays the host's.
    lib_rejects(
        "#[export(\"set\")] pub fn set(e: &Env) { unsafe { (*e.functions).n = 1; } }",
        "cannot assign",
    );
    lib_rejects(
        "#[export(\"set\")] pub fn set(e: &Env) { unsafe { (*e.functions).get = None; } }",
        "assign",
    );
    // Not copied whole, not borrowed.
    lib_rejects(
        "#[export(\"get\")] pub fn get(e: &Env) -> u32 { unsafe { let t = *e.functions; } return 0; }",
        "one field at a time",
    );
    lib_rejects(
        "fn n(t: &Table) -> u32 { return t.n; }
#[export(\"get\")] pub fn get(e: &Env) -> u32 { return unsafe { n(&*e.functions) }; }",
        "one field at a time",
    );
    // Not borrowed through a field either (review of #151, F1), nor viewed.
    for body in [
        "fn rd(x: &u32) -> u32 { return *x; }
#[export(\"g\")] pub fn g(e: &Env) -> u32 { return unsafe { rd(&(*e.functions).n) }; }",
        "fn rd(x: &Other) -> u32 { return x.x; }
#[export(\"g\")] pub fn g(e: &Env) -> u32 { return unsafe { rd(&(*e.functions).inner) }; }",
        "fn rd(x: &[u64; 2]) -> u64 { return x[0]; }
#[export(\"g\")] pub fn g(e: &Env) -> u64 { return unsafe { rd(&(*e.functions).r0) }; }",
        "fn rd(x: &[u64]) -> u64 { return x[0]; }
#[export(\"g\")] pub fn g(e: &Env) -> u64 { return unsafe { rd(&(*e.functions).r0[0..1]) }; }",
        "fn rd(x: &u64) -> u64 { return *x; }
#[export(\"g\")] pub fn g(e: &Env) -> u64 { return unsafe { rd(&(*e.functions).r0[1]) }; }",
        "fn rd(x: &mut u32) { *x = 1; }
#[export(\"g\")] pub fn g(e: &Env) { unsafe { rd(&mut (*e.functions).n); } }",
        "#[export(\"g\")] pub fn g(e: &Env) -> u32 { unsafe { let r = &(*e.functions).n; return *r; } }",
    ] {
        lib_rejects(body, "never borrowed");
    }
    // An `Option` field is copied out, never borrowed (RFC-0011 4.1).
    lib_rejects(
        "#[export(\"get\")] pub fn get(e: &Env) -> bool { return unsafe { (*e.functions).get.is_some() }; }",
        "boundary_option_borrow",
    );
    // `Option<&T>` fields stay unreadable in v0, through a raw pointer too.
    lib_rejects(
        "#[export(\"get\")] pub fn get(e: &Env) -> u32 { unsafe { let t = (*e.functions).other; } return 0; }",
        "not_in_v0",
    );
    // Only a raw pointer to a `#[layout(c)]` struct is dereferenced.
    lib_rejects(
        "#[export(\"get\")] pub fn get(e: &Env) -> u32 { return unsafe { *e.data }; }",
        "reference parameter",
    );
}

#[test]
fn foreign_ui_thread_pointers_keep_their_rules() {
    // Read from foreign memory, a `ui_thread` pointer is still called only from `ui_thread`
    // code (A7); a C function behind it traps `fnptr_class` natively (ADR-0022, C10).
    lib_rejects(
        "#[export(\"get\")] pub fn get(e: &Env) -> i32 {
    unsafe { let f = (*e.functions).ui; match f { Some(g) => { return g(e); } None => { return 0; } } }
}",
        "capability ui_thread",
    );
    lib("#[cap(ui_thread)] #[export(\"get\")] pub fn get(e: &Env) -> i32 {
    unsafe { let f = (*e.functions).ui; match f { Some(g) => { return g(e); } None => { return 0; } } }
}")
    .unwrap();
}

#[test]
fn layout_c_cycles_need_a_raw_pointer() {
    // By value, a struct still cannot hold itself.
    let d = onuri_interp::front::compile_library(
        "#[layout(c)] pub struct A { b: B }
#[layout(c)] pub struct B { a: A }",
        Candidate::A,
    )
    .unwrap_err();
    assert!(d.msg.contains("contains itself"), "{}", d.to_json());
    // Nor through a reference in a function pointer type, with no raw pointer between.
    let d = onuri_interp::front::compile_library(
        "#[layout(c)] pub struct A { f: Option<unsafe fn(&A) -> i32> }",
        Candidate::A,
    )
    .unwrap_err();
    assert!(d.msg.contains("contains itself"), "{}", d.to_json());
    // Through a raw pointer it is laid out, as jni.h's JNIEnv and table are.
    onuri_interp::front::compile_library(
        "#[layout(c)] pub struct A { t: *T }
#[layout(c)] pub struct T { f: Option<unsafe fn(&A) -> i32> }",
        Candidate::A,
    )
    .unwrap();
}

#[test]
fn a_c_export_shares_no_plain_global() {
    // Foreign code may call an export on any thread at once (RFC-0011 4.8): a plain global
    // reached from an export of a C library is `thread_shared_global`, by the frontend or the
    // checker. (A JNI native is `#[export(jni = …)]`, tested in `jni_export.rs`; a hand-written
    // `Java_…` symbol is `jni_export_form`.)
    let ds: Vec<Diag> = match lib("global var LAST: i32 = 0;
#[export(\"echo_len\")] pub fn len(e: &Env, cls: u64, s: u64) -> i32 {
    var n = 0;
    unsafe { let f = (*e.functions).get; match f { Some(g) => { n = g(e, s); } None => {} } }
    LAST = n;
    return n;
}")
    {
        Ok(m) => onuri_interp::check::threads(&m, false).unwrap_err(),
        Err(d) => vec![d],
    };
    let all: Vec<String> = ds.iter().map(|d| d.to_json()).collect();
    assert!(
        all.iter().any(|d| d.contains("thread_shared_global")),
        "{all:?}"
    );
}

#[test]
fn raw_pointer_places_lend_nothing_implicitly() {
    // Methods and loops that would view the C memory in place (review of #151, F1).
    for body in [
        "#[export(\"g\")] pub fn g(e: &Env) -> u32 { return unsafe { (*e.functions).r0.len() }; }",
        "#[export(\"g\")] pub fn g(e: &Env) -> u64 { var t = 0u64; unsafe { for x in (*e.functions).r0 { t += x; } } return t; }",
        "#[export(\"g\")] pub fn g(e: &Env) -> u64 { var t = 0u64; unsafe { for x in &(*e.functions).r0 { t += *x; } } return t; }",
        "#[export(\"g\")] pub fn g(e: &Env) -> u64 { var t = 0u64; unsafe { for x in &(*e.functions).r0[0..2] { t += *x; } } return t; }",
        "#[export(\"g\")] pub fn g(e: &Env) -> bool { return unsafe { &(*e.functions).r0[0..1] == &(*e.functions).r0[1..2] }; }",
    ] {
        match lib(body) {
            Err(_) => {}
            Ok(m) => panic!("compiled, but must fail:\n{body}\n{m:?}"),
        }
    }
}
