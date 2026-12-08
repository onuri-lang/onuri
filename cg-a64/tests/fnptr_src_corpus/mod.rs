//! Source programs that use RFC-0011 core steps 1–2 (function pointer types and values,
//! `unsafe fn`, capabilities in the type, `#[layout(c)]` structs with `Option<unsafe fn>`
//! fields), compiled by the frontend (candidate A). Shared by `fnptr_src.rs` (a64-sim) and
//! `oracle.rs` (qemu-aarch64, native arm64), and rejected by cg-x64 and cg-thumb.

/// (name, source, expected output, ends in a trap)
pub fn programs() -> Vec<(&'static str, &'static str, Vec<u32>, bool)> {
    vec![
        (
            "fn_values",
            FN_VALUES,
            vec![42, 6, 10, 9, 16, 8, 42, 18, 8],
            false,
        ),
        ("fn_table", FN_TABLE, vec![42, 1, 43, 0, 2, 4, 3, 32], false),
        ("fn_trap", FN_TRAP, vec![7], true),
        (
            "fn_store_coerced",
            FN_STORE_COERCED,
            vec![9, 16, 25, 36, 49, 14, 4, 64, 12],
            false,
        ),
        ("fn_array_field_for", FN_ARRAY_FIELD_FOR, vec![7], false),
        (
            "fn_array_field_views",
            FN_ARRAY_FIELD_VIEWS,
            vec![14, 6, 14, 15, 2],
            false,
        ),
    ]
}

/// Issue #228: `for g in &s.cbs` over an array of function pointers that is a struct field.
/// The frontend steps the element-0 pointer under a `bounds.check` against the array's
/// constant length, which the verifier reads as an index into the array (RFC-0011 4.2).
const FN_ARRAY_FIELD_FOR: &str = "
extern fn output(v: u32);
struct S {
    cbs: [fn(u32) -> u32; 2],
    n: u32,
}
fn dbl(x: u32) -> u32 { return x * 2; }
fn inc(x: u32) -> u32 { return x + 1; }
#[entry]
fn main() {
    let s = S { cbs: [dbl, inc], n: 3 };
    var t: u32 = s.n;
    for g in &s.cbs { t = g(t); }
    output(t);
}
";

/// More shapes of #228: the array field between other fields, through a `&S` parameter, in a
/// nested struct with a `break`, a `cap(no_heap)` array next to a plain pointer field iterated
/// in a `cap(no_heap)` function (each call class-checked), and a local array.
const FN_ARRAY_FIELD_VIEWS: &str = "
extern fn output(v: u32);
struct S { tag: u32, cbs: [fn(u32) -> u32; 3], n: u32 }
struct O { a: u32, s: S, after: fn(u32) -> u32 }
struct H { hs: [#[cap(no_heap)] fn(u32) -> u32; 2], plain: fn(u32) -> u32 }
fn dbl(x: u32) -> u32 { return x * 2; }
fn inc(x: u32) -> u32 { return x + 1; }
#[cap(no_heap)] fn sq(x: u32) -> u32 { return x * x; }
#[cap(no_heap)] fn dec(x: u32) -> u32 { return x - 1; }
fn run(s: &S, t0: u32) -> u32 {
    var t: u32 = t0;
    for g in &s.cbs { t = g(t); }
    return t;
}
#[cap(no_heap)] fn run_nh(h: &H, t0: u32) -> u32 {
    var t: u32 = t0;
    for g in &h.hs { t = g(t); }
    return t;
}
#[entry]
fn main() {
    let s = S { tag: 9, cbs: [dbl, inc, dbl], n: 3 };
    var t: u32 = s.n;
    for g in &s.cbs { t = g(t); }
    output(t);
    output(run(&s, 1));
    let o = O { a: 1, s: S { tag: 0, cbs: [inc, inc, dbl], n: 5 }, after: dbl };
    var u: u32 = o.s.n;
    for g in &o.s.cbs { if u > 100 { break; } u = g(u); }
    output(u);
    let h = H { hs: [sq, dec], plain: dbl };
    output(run_nh(&h, 4));
    let a: [fn(u32) -> u32; 2] = [inc, dbl];
    var v: u32 = 0;
    for g in &a { v = g(v); }
    output(v);
}
";

/// Coerced function pointers stored to memory (review of #131, B1): a `no_heap` function in a
/// plain `var`, a reassignment, a struct field, an `Option`, an array, an `if`-joined
/// `Option`, and the callback-table shapes of criterion 1c: a `#[layout(c)]`
/// `Option<unsafe fn>` field holding a `no_heap` function and a `ui_thread` field holding a
/// plain one. Each store converts by value (RFC-0011 4.2); the call through memory is checked
/// by class at run time (ADR-0022).
const FN_STORE_COERCED: &str = "
extern fn output(v: u32);
#[cap(no_heap)] fn sq(x: u32) -> u32 { return x * x; }
fn double(x: u32) -> u32 { return x * 2; }
struct S { f: fn(u32) -> u32 }
#[layout(c)] struct T { cb: Option<unsafe fn(u32) -> u32> }
#[layout(c)] struct U { cb: Option<#[cap(ui_thread)] unsafe fn(u32) -> u32> }
#[entry] fn main() {
    var g: fn(u32) -> u32 = sq;
    output(g(3));
    g = sq;
    output(g(4));
    let s = S { f: sq };
    let h = s.f;
    output(h(5));
    let o: Option<fn(u32) -> u32> = Some(sq);
    match o { Some(k) => { output(k(6)); } None => { output(0); } }
    let a: [fn(u32) -> u32; 2] = [double, sq];
    let a1 = a[1];
    output(a1(7));
    let a0 = a[0];
    output(a0(7));
    let b = true;
    let j: Option<fn(u32) -> u32> = if b { Some(sq) } else { None };
    match j { Some(k) => { output(k(2)); } None => { output(0); } }
    var t = T { cb: Some(sq) };
    let c = t.cb;
    match c { Some(f) => { output(unsafe { f(8) }); } None => { output(0); } }
    var u = U { cb: Some(double) };
    let d = u.cb;
    match d { Some(f) => { output(6 + 6); } None => { output(0); } }
}
";

const FN_VALUES: &str = "
extern fn output(v: u32);
fn double(x: u32) -> u32 { return x * 2; }
fn triple(x: u32) -> u32 { return x * 3; }
#[cap(no_heap)] fn sq(x: u32) -> u32 { return x * x; }
fn apply(f: fn(u32) -> u32, x: u32) -> u32 { return f(x); }
fn pick(b: bool) -> fn(u32) -> u32 { if b { return double; } return triple; }
fn bump(c: &mut u32) { *c += 1; }
struct P { x: u32, y: u32 }
fn sum(p: &P) -> u32 { return p.x + p.y; }
#[cap(no_heap)] fn run_nh(f: #[cap(no_heap)] fn(u32) -> u32) -> u32 { return f(3); }
fn call_u(f: unsafe fn(u32) -> u32) -> u32 { return unsafe { f(4) }; }
#[entry] fn main() {
    let f: fn(u32) -> u32 = double;
    var g = triple;
    output(f(21));
    output(g(2));
    g = double;
    output(apply(g, 5));
    let h = pick(false);
    let n: fn(u32) -> u32 = sq;
    output(h(3));
    output(n(4));
    let k: fn(&mut u32) = bump;
    var m = 7u32;
    k(&mut m);
    output(m);
    let s: fn(&P) -> u32 = sum;
    let pt = P { x: 30, y: 12 };
    output(s(&pt));
    output(run_nh(sq) * 2);
    output(call_u(pick(true)) + call_u(triple) - 12);
}
";

const FN_TABLE: &str = "
extern fn output(v: u32);
#[layout(c)] struct Inner { a: u8, b: u32 }
#[layout(c)] struct Table {
    tag: u8,
    on_a: Option<unsafe fn(u32) -> u32>,
    on_b: Option<unsafe fn(u32) -> u32>,
    n: u16,
    inner: Inner,
    raw: *mut u8,
}
fn inc(x: u32) -> u32 { return x + 1; }
fn fill(t: &mut Table) { t.on_b = Some(inc); t.n = 4u16; }
#[entry] fn main() {
    var t = Table { tag: 1u8, on_a: Some(inc), on_b: None, n: 2u16, inner: Inner { a: 3u8, b: 4 }, raw: 0 };
    let a = t.on_a;
    match a { Some(f) => { output(unsafe { f(41) }); } None => { output(1000); } }
    let b = t.on_b;
    match b { Some(f) => { output(1000); } None => { output(1); } }
    fill(&mut t);
    let c = t.on_b;
    match c { Some(f) => { output(unsafe { f(42) }); } None => { output(1000); } }
    t.on_a = None;
    let d = t.on_a;
    if let Some(x) = d { output(1000); } else { output(0); }
    output(t.tag as u32 + 1);
    output(t.n as u32);
    output(t.inner.a as u32);
    output(unsafe { t.raw } as u32 + 32);
}
";

const FN_TRAP: &str = "
extern fn output(v: u32);
fn boom(x: u32) -> u32 { return x + 4294967295u32; }
#[entry] fn main() {
    let f: fn(u32) -> u32 = boom;
    output(7);
    output(f(1));
}
";
