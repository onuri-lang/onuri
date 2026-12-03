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
    ]
}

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
