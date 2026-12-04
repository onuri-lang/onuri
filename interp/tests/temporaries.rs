//! RFC-0012 item 5 (ADR-0012 step 6): borrowing a temporary (`&f(x)`, `&C`, `&mut e`), with
//! Rust's statement, `let`-extension, condition and scrutinee rules. Conformance programs of
//! RFC-0012 section 7 (item 5, the review additions for 4.5, M2 and pass 3), the value-scope
//! rule for statement temporaries (10.8 `value_scope_drop`), and drops on every exit.
//! The oracle programs `cg-x64/tests/oracle/temp_*.onu` run the drop traces on every backend.

use onuri_interp::Diag;
use onuri_interp::check::check;
use onuri_interp::front::borrowck;
use onuri_interp::front::modules::compile_package;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{Machine, Outcome, Val};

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

fn rule(d: &Diag) -> Option<&str> {
    d.extra
        .iter()
        .find(|(k, _)| *k == "rule")
        .map(|(_, v)| v.as_str())
}

/// A trace: every destructor appends its id (`close`), and `out` appends a value.
const PRE: &str = "global var trace: u64 = 0;
fn out(x: u32) { trace = trace * 10 + (x as u64); }
#[drop(close)] resource struct Conn { id: u32 }
fn close(c: Conn) { out(c.id); }
fn open(i: u32) -> Conn { return Conn { id: i }; }
fn peek(c: &Conn) -> u32 { return c.id; }
fn bump(c: &mut Conn) -> u32 { c.id += 1; return c.id; }
fn wrap(c: &Conn) -> Conn { return open(c.id + 1); }
struct Header { len: u32, kind: u32 }
fn make_label(i: u32) -> Header { return Header { len: i * 2, kind: 1 }; }
fn text_len(h: &Header) -> u32 { return h.len; }
fn compute() -> Header { return Header { len: 5, kind: 2 }; }
fn rd(x: &u32) -> u32 { return *x; }
fn inc(x: &mut u32) -> u32 { *x += 1; return *x; }
fn sum(s: &[u32]) -> u32 { var t = 0u32; for x in s { t += x; } return t; }
fn chk(i: u32) -> Result<u32, u32> { if i == 0 { return Err(1); } return Ok(i); }
fn seen(r: &Result<u32, u32>) -> u32 { return 1; }
enum E { A(u32), B }
fn mke(i: u32) -> E { if i == 0 { return E::B; } return E::A(i); }
fn tag(c: &Conn) -> E { return mke(c.id); }
const C: u32 = 7;
const CH: Header = Header { len: 4, kind: 3 };
";

fn traced(body: &str) -> u64 {
    run(&format!(
        "{PRE}#[entry] fn main() -> u64 {{\n{body}\n    trace\n}}"
    ))
}

// ---- RFC-0012 section 7, item 5 ----

#[test]
fn borrowing_plain_and_movable_results() {
    // The RFC's examples: a plain struct result, and `let r = &compute();`.
    assert_eq!(
        traced(
            "let len = text_len(&make_label(3));\nlet r = &compute();\nout(len);\nout(r.len + r.kind);"
        ),
        67
    );
    // A movable result: borrowed, then dropped at the end of the statement.
    assert_eq!(traced("out(peek(&open(3)));\nout(9);"), 339);
    // `&mut` of a value: the callee changes the temporary.
    assert_eq!(
        traced("out(bump(&mut open(4)));\nout(inc(&mut 7u32));"),
        558
    );
    // An array literal for a view parameter takes its element type from the parameter.
    assert_eq!(
        traced("out(sum(&[1, 2, 3]));\nfor x in &[4u32, 5] { out(x); }"),
        645
    );
}

#[test]
fn drop_order_of_temporaries() {
    // Statement end, latest first: open 1, open 2, then `out(3)`, then drop 2, drop 1.
    assert_eq!(traced("out(peek(&open(1)) + peek(&open(2)));"), 321);
    // A temporary borrowed by another temporary's value is dropped after it.
    assert_eq!(traced("out(peek(&wrap(&open(4))));"), 554);
    // The temporary of a `let` initializer ends with the `let`, before the next statement.
    assert_eq!(traced("let n = peek(&open(6)) + 1;\nout(n);"), 67);
    // `let r = &e;` keeps it to the end of `r`'s block, in declaration order with locals.
    assert_eq!(
        traced(
            "{\n    let a = open(1);\n    let r = &open(2);\n    let b = open(3);\n    out(peek(r) + peek(&a) + peek(&b));\n}\nout(9);"
        ),
        63219
    );
    let mut_ext = traced("{ let m = &mut open(2); out(bump(m)); }\nout(9);");
    assert_eq!(mut_ext, 339);
}

#[test]
fn a_borrowed_result_is_not_a_use_but_a_match_is() {
    // `g(&f())` with `f -> Result` is `unused_result`, as for a name that is only borrowed.
    let d = reject(&format!(
        "{PRE}#[entry] fn main() -> u64 {{ out(seen(&chk(4))); trace }}"
    ));
    assert_eq!(d.kind, "unused_result", "{}", d.to_json());
    assert!(d.msg.contains("the temporary `chk(…)`"), "{}", d.msg);
    // `match &f() { … }` uses it, as a statement and as a value.
    assert_eq!(
        traced(
            "match &chk(4) { Ok(x) => { out(*x); } Err(_) => { out(0); } }\nlet n = match &chk(2) { Ok(x) => *x, Err(_) => 0 };\nout(n);"
        ),
        42
    );
}

#[test]
fn the_new_messages() {
    // A view-holding temporary (pass 3, F2): a struct literal with a view, a call that
    // returns a view.
    let views = "resource struct Scan { data: &[u32], at: u32 }
fn at(s: &Scan) -> u32 { return s.at; }
fn first(s: &[u32]) -> &[u32] { return s; }
";
    for body in [
        "let a = [1u32, 2]; out(at(&Scan { data: &a, at: 0 }));",
        "let a = [1u32, 2]; let r = &first(&a); out(r.len());",
    ] {
        let d = reject(&format!(
            "{PRE}{views}#[entry] fn main() -> u64 {{ {body} trace }}"
        ));
        assert_eq!(
            rule(&d),
            Some("temporary_holds_view"),
            "{body}: {}",
            d.to_json()
        );
        assert!(
            d.msg.contains("holds a view or reference") && d.msg.contains("let v = "),
            "{}",
            d.msg
        );
    }
    // A reference to a temporary used after its statement names the temporary.
    let d = reject(&format!(
        "{PRE}fn id(h: &Header) -> &Header {{ return h; }}
#[entry] fn main() -> u64 {{ let q = id(&compute()); out(q.len); trace }}"
    ));
    assert_eq!(rule(&d), Some("temporary_escapes"), "{}", d.to_json());
    assert!(
        d.msg.contains("the temporary `compute()`") && d.msg.contains("let t = compute();"),
        "{}",
        d.msg
    );
    // The message that replaced "pass a resource by its name or field" says what the
    // expression is.
    let d = reject(&format!(
        "{PRE}#[entry] fn main() -> u64 {{ var v: Vec<Conn> = Vec::new(); v.push(open(1)); out(peek(&v[0])); trace }}"
    ));
    assert!(
        d.msg.contains("`v[…]` is an element") && d.msg.contains("by its name or field"),
        "{}",
        d.to_json()
    );
}

// ---- Review additions: the two must-fail temporaries of 4.5 ----

#[test]
fn a_temporary_ends_with_its_statement() {
    // `let r = if c { &f() } else { &x }; use(r);`: only `let r = &e;` extends.
    let d = reject(&format!(
        "{PRE}#[entry] fn main() -> u64 {{ let h = compute(); let c = h.len > 1; let r = if c {{ &make_label(1) }} else {{ &h }}; out(r.len); trace }}"
    ));
    assert_eq!(rule(&d), Some("temporary_escapes"), "{}", d.to_json());
    // `let (a, b) = (&f(), &g()); use(a);`: tuples are not in the v0 frontend yet (step 6's
    // other half); the form is rejected.
    reject(&format!(
        "{PRE}#[entry] fn main() -> u64 {{ let (a, b) = (&compute(), &compute()); out(a.len); trace }}"
    ));
}

// ---- Pass 3 and consts ----

#[test]
fn consts_borrow_a_copy() {
    // `&C` of a scalar or struct const borrows a temporary copy (RFC-0012 4.1, 4.5).
    assert_eq!(
        traced("out(rd(&C));\nlet r = &C;\nlet h = &CH;\nout(*r + text_len(&CH) + h.kind);"),
        84
    );
    // `&mut C` stays an error: it would change a copy.
    let d = reject(&format!(
        "{PRE}#[entry] fn main() -> u64 {{ out(inc(&mut C)); trace }}"
    ));
    assert!(
        d.msg.contains("a const is a value, not a place"),
        "{}",
        d.msg
    );
}

/// RFC-0012 10.10 item 6: `&X` of a scalar that was an immutable `global` (step 5) works
/// across modules.
#[test]
fn borrowing_a_migrated_scalar_const() {
    let files: Vec<(String, String)> = [
        (
            "main.onu",
            "use pkg::enc;\nuse pkg::enc::SEED;\nfn rd(x: &u32) -> u32 { return *x; }\nfn inc(x: &mut u32) -> u32 { *x += 1; return *x; }\n#[entry] fn main() -> u32 {\n    let r = &SEED;\n    return rd(&SEED) * 100 + *r * 10 + inc(&mut (enc::SEED + 1));\n}\n",
        ),
        ("enc.onu", "pub const SEED: u32 = 7;\n"),
    ]
    .iter()
    .map(|(f, s)| (f.to_string(), s.to_string()))
    .collect();
    let p = compile_package(&files, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    p.check().unwrap_or_else(|ds| panic!("{}", ds[0].to_json()));
    let mut vm = Machine::new(&p.module, EmbeddedHost::new(0)).unwrap();
    match vm.run_entry().unwrap() {
        Outcome::Returned(Val::Int { v, .. }) => assert_eq!(v, 700 + 70 + 9),
        o => panic!("{o:?}"),
    }
}

// ---- M2: conditions, scrutinees, conditional parts ----

#[test]
fn condition_and_scrutinee_temporaries() {
    // A condition's temporary is dropped before the branch runs.
    assert_eq!(
        traced("if peek(&open(3)) == 3 { out(5); } else { out(6); }"),
        35
    );
    assert_eq!(
        traced("var i = 1u32; while peek(&open(i)) < 3 { out(9); i += 1; }"),
        19293
    );
    // A scrutinee's temporary lives through the arms.
    assert_eq!(
        traced("match tag(&open(4)) { E::A(x) => { out(x + 1); } E::B => { out(0); } }"),
        54
    );
    assert_eq!(
        traced("let w = match tag(&open(6)) { E::A(x) => x, E::B => 0 };\nout(w + 1);"),
        67
    );
    // `a && g(&f())` runs `f`'s destructor only when `a` is true; likewise `||`.
    assert_eq!(
        traced(
            "let a = true; let b = false;\nif a && peek(&open(3)) == 3 { out(1); }\nif b && peek(&open(4)) == 4 { out(2); }\nif a || peek(&open(5)) == 5 { out(6); }\nif b || peek(&open(7)) == 7 { out(8); }"
        ),
        31678
    );
    // A branch value's temporary is dropped at the end of that branch, on that path only.
    assert_eq!(
        traced(
            "let c = true;\nlet v = if c { peek(&open(2)) + 1 } else { peek(&open(4)) };\nout(v);"
        ),
        23
    );
}

// ---- Value scopes (10.8) and statement-end drops after a view ----

const VIEWS: &str = "global var G: FixedVec<u32, 8> = FixedVec::new();
#[drop(wipe)] resource struct Tok { id: u32 }
fn wipe(t: Tok) { critical { G.clear(); let _ = G.push(42); } }
fn tok(i: u32) -> Tok { return Tok { id: i }; }
fn idt(t: &Tok) -> u32 { return t.id; }
fn sel(k: u32, s: &[u32]) -> &[u32] { return s; }
";

#[test]
fn a_temporary_is_not_dropped_after_a_view_its_statement_keeps() {
    // The view `G.as_slice()` is formed after `tok(1)` is made and kept by `v`; the
    // statement-end drop runs `wipe`, which changes `G` (requirement of #113).
    for body in [
        "critical { let v = sel(idt(&tok(1)), G.as_slice()); out(v[0]); out(v.len()); }",
        "critical { let v = if trace == 0 { sel(idt(&tok(1)), G.as_slice()) } else { G.as_slice() }; out(v.len()); }",
    ] {
        let d = reject(&format!(
            "{PRE}{VIEWS}#[entry] fn main() -> u64 {{ critical {{ let _ = G.push(5); let _ = G.push(6); }}\n{body}\ntrace }}"
        ));
        assert_eq!(
            rule(&d),
            Some("value_scope_drop"),
            "{body}: {}",
            d.to_json()
        );
        assert!(d.msg.contains("the temporary `tok(…)`"), "{}", d.msg);
    }
    // A view formed before the temporary is caught by the global loan rules.
    let d = reject(&format!(
        "{PRE}{VIEWS}#[entry] fn main() -> u64 {{ critical {{ let v = sel(0, G.as_slice()); let n = idt(&tok(1)); out(v[0] + n); }} trace }}"
    ));
    assert!(d.msg.contains("`G` is changed while"), "{}", d.to_json());
    // Accepted: a temporary whose drop runs nothing, and a view that is dead when the
    // statement-end drop runs (it reads 6, then `wipe` leaves `G` one long).
    assert_eq!(
        run(&format!(
            "{PRE}{VIEWS}#[entry] fn main() -> u64 {{ critical {{ let _ = G.push(5); let _ = G.push(6); }}
critical {{ let v = sel(text_len(&compute()), G.as_slice()); out(v[1]); out(v.len()); }}
critical {{ out(sel(idt(&tok(1)), G.as_slice())[1]); out(G.len()); }}
trace }}"
        )),
        6261
    );
}

// ---- Exits: every temporary is dropped exactly once ----

#[test]
fn temporaries_are_dropped_once_on_every_exit() {
    let f = "fn paths(k: u32) -> Result<u32, u32> {
    let r = &open(1);
    if k == 1 { return Ok(peek(r)); }
    let x = chk(k % 4)?;
    var i = 0u32;
    while i < 3 {
        let t = &open(4 + i);
        i += 1;
        if i == k { break; }
        if i == 2 { continue; }
        out(peek(t));
    }
    out(peek(&open(8)) + chk(k % 3)?);
    return Ok(x);
}";
    let at = |k: u32| {
        run(&format!(
            "{PRE}{f}\n#[entry] fn main() -> u64 {{ match paths({k}) {{ Ok(v) => {{ out(v); }} Err(e) => {{ out(e + 5); }} }} trace }}"
        ))
    };
    // return: r dropped once.
    assert_eq!(at(1), 11);
    // `?` after the extended temporary.
    assert_eq!(at(0), 16);
    // break at i == 2 (t = 5 dropped once); `8 + 2`; drops 8 then r.
    assert_eq!(at(2), 4_460_812);
    // continue at i == 2, break at i == 3; `?` after a temporary of the same statement.
    assert_eq!(at(3), 4_456_816);
}

// ---- Evaluation order ----

#[test]
fn parts_before_a_temporary_keep_their_order() {
    // A `global var` read before the temporary is read first.
    assert_eq!(
        run(&format!(
            "{PRE}global var N: u32 = 1;
fn setn(c: &Conn) -> u32 {{ N = 5; return c.id; }}
fn pair(a: u32, b: u32) -> u32 {{ return a * 10 + b; }}
#[entry] fn main() -> u64 {{ out(pair(N, setn(&open(3)))); out(N); trace }}"
        )),
        1335
    );
    // An index that traps does so before the temporary is made (no destructor runs).
    let src = format!(
        "{PRE}fn pair(a: u32, b: u32) -> u32 {{ return a + b; }}
#[entry] fn main() -> u64 {{ let a = [1u32, 2]; var k = 5u32; out(pair(a[k], peek(&open(3)))); trace }}"
    );
    let m = compile(&src).unwrap();
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    assert!(vm.run_entry().unwrap_err().msg.contains("out of bounds"));
    // A place that cannot move earlier, and an `op=` on a global, are errors.
    for body in [
        "var v: Vec<Conn> = Vec::new(); v.push(open(1)); var w: Vec<Vec<u32>> = Vec::new(); w.push(Vec::new()); w[0].push(peek(&open(2)));",
        "trace += peek(&open(2)) as u64;",
        "var a = [1u32]; a[0] += peek(&open(2));",
    ] {
        let d = reject(&format!(
            "{PRE}#[entry] fn main() -> u64 {{ {body} trace }}"
        ));
        assert_eq!(rule(&d), Some("temporary_order"), "{body}: {}", d.to_json());
    }
    // A local `op=` is fine.
    assert_eq!(traced("var m = 1u32; m += peek(&open(2)); out(m);"), 23);
    // `&(x + 1)` for a `&u32` parameter (passed by value) is bound early as a value.
    assert_eq!(
        run(&format!(
            "{PRE}fn pr(a: &u32, b: u32) -> u32 {{ return *a * 10 + b; }}
#[entry] fn main() -> u64 {{ let x = 4u32; out(pr(&(x + 1), peek(&open(3)))); trace }}"
        )),
        533
    );
}

/// Review of #118: a part before a temporary that reads a place the temporary changes is read
/// first (Rust's left-to-right order); a borrow of it is an error (Rust's E0502).
#[test]
fn reads_before_a_temporary_that_changes_them_come_first() {
    let pre = "global var trace: u64 = 0;
fn out(x: u32) { trace = trace * 1000 + (x as u64); }
#[drop(close)] resource struct Tok { id: u32 }
fn close(t: Tok) { }
fn mkm(a: &mut u32) -> Tok { *a = *a + 10; return Tok { id: *a }; }
fn peek(t: &Tok) -> u32 { return t.id; }
fn two(x: u32, t: &Tok) -> u32 { return x * 100 + t.id; }
fn rd(r: &u32, t: &Tok) -> u32 { return *r * 100 + t.id; }
struct P { a: u32, b: u32 }
fn mkp(p: &mut P) -> Tok { p.a = p.a + 10; return Tok { id: p.a }; }
fn viaref(r: &mut u32) -> u32 { return *r + peek(&mkm(r)); }
";
    let at = |body: &str| {
        run(&format!(
            "{pre}#[entry] fn main() -> u64 {{ {body} trace }}"
        ))
    };
    // c05 / e05: `a + peek(&mkm(&mut a))` reads `a` (0) first: 10, then `a` is 10.
    assert_eq!(
        at("var a = 0u32; let r = a + peek(&mkm(&mut a)); out(r); out(a);"),
        10_010
    );
    assert_eq!(
        at("var a = 1u32; out(a + peek(&mkm(&mut a))); out(a);"),
        12_011
    );
    // e06: an argument before the temporary.
    assert_eq!(
        at("var a = 0u32; out(two(a, &mkm(&mut a))); out(a);"),
        10_010
    );
    assert_eq!(
        at("var a = 1u32; out(two(a, &mkm(&mut a))); out(a);"),
        111_011
    );
    // e03: a field of a local.
    assert_eq!(
        at("var p = P { a: 0, b: 0 }; let r = p.a + peek(&mkp(&mut p)); out(r); out(p.a);"),
        10_010
    );
    // e08: an assignment whose value reads its own target.
    assert_eq!(at("var x = 10u32; x = x + peek(&mkm(&mut x)); out(x);"), 30);
    // e10: a deref of a `&mut` reference parameter passed on.
    assert_eq!(at("var a = 0u32; out(viaref(&mut a)); out(a);"), 10_010);
    // e12: a condition takes the branch Rust takes (0 + 10 is not over 15).
    assert_eq!(
        at("var a = 0u32; if a + peek(&mkm(&mut a)) > 15 { out(1); } else { out(2); } out(a);"),
        2_010
    );
    // e07: `&b` and the temporary's `&mut b` in one call overlap (rejected like
    // `rd(&b, inc(&mut b))` without a temporary).
    let d = reject(&format!(
        "{pre}#[entry] fn main() -> u64 {{ var b = 5u32; out(rd(&b, &mkm(&mut b))); trace }}"
    ));
    assert_eq!(rule(&d), Some("temporary_order"), "{}", d.to_json());
    assert!(d.msg.contains("`&b` borrows `b`"), "{}", d.msg);
    // Second review of #118 (n05–n05f): a `for` range's start is read before the end's
    // temporary changes it: `a..`, `a..=`, a field, a deref of a `&mut` parameter. Each loop
    // counts its iterations (Rust: 10, 11, 10, 10).
    let loops = "fn loopref(r: &mut u32) -> u32 { var n = 0u32; for i in *r..peek(&mkm(r)) { n += 1; } return n; }
fn mkpa(x: &mut u32) -> Tok { *x = *x + 10; return Tok { id: *x }; }
";
    let at2 = |body: &str| {
        run(&format!(
            "{pre}{loops}#[entry] fn main() -> u64 {{ {body} trace }}"
        ))
    };
    assert_eq!(
        at2(
            "var a = 3u32; var n = 0u32; for i in a..peek(&mkm(&mut a)) { n += 1; } out(n); out(a);"
        ),
        10_013
    );
    assert_eq!(
        at2(
            "var a = 3u32; var n = 0u32; for i in a..=peek(&mkm(&mut a)) { n += 1; } out(n); out(a);"
        ),
        11_013
    );
    assert_eq!(
        at2(
            "var p = P { a: 3, b: 0 }; var n = 0u32; for i in p.a..peek(&mkpa(&mut p.a)) { n += 1; } out(n); out(p.a);"
        ),
        10_013
    );
    assert_eq!(at2("var a = 3u32; out(loopref(&mut a)); out(a);"), 10_013);
    // Control (n05g): a read after the change sees the new value.
    assert_eq!(
        at2("var a = 0u32; var n = 0u32; for i in 0..peek(&mkm(&mut a)) + a { n += 1; } out(n);"),
        20
    );
}

/// Review of #160 (B1, B2): a reference that reaches the place goes to the temporary through a
/// function pointer's `&mut` parameter, or inside a holder moved by value into a writer. The
/// place (a whole array in B2, bound early as a copy) is read first: 12 011 with the old
/// checker off, 22 011 before. B3: a binding of a reused name reaches only what it borrows, not
/// what an earlier (shadowed or out-of-scope) binding of the name did, so these keep `main`'s
/// verdict and values.
#[test]
fn reach_through_fn_pointers_holders_and_reused_names() {
    let pre = r#"extern fn output(v: u32);
global var trace: u64 = 0;
fn out(x: u32) { trace = trace * 1000 + (x as u64); }
#[drop(close)] resource struct Tok { id: u32 }
fn close(t: Tok) { }
fn mkm(a: &mut u32) -> Tok { *a = *a + 10; return Tok { id: *a }; }
fn peek(t: &Tok) -> u32 { return t.id; }
fn rd(x: &u32, t: &Tok) -> u32 { return *x + t.id; }
fn add2(x: [u32; 2], y: u32) -> u32 { return x[0] + y; }
fn incr(x: &mut u32) -> u32 { *x = *x + 10; return *x; }
fn bump(x: &mut u32) -> u32 { return *x; }
resource struct H { a: &mut [u32], n: u32 }
fn mkh2(g: &mut H) -> Tok { g.a[0] = g.a[0] + 10; return Tok { id: g.a[0] }; }
fn mkh(h: H) -> Tok { var g = h; return mkh2(&mut g); }
"#;
    let src = |body: &str| format!("{pre}#[entry] fn main() -> u64 {{ {body} trace }}");
    let run_off = |s: &str| -> u64 {
        let sh = borrowck::shadow(s, Candidate::A, false);
        let ir = sh
            .ir
            .unwrap_or_else(|| panic!("no IR with the old checker off:\n{s}"));
        assert!(ir.is_empty(), "the IR check rejects: {ir:?}\n{s}");
        let m = borrowck::test_only_without_old_checker(|| compile(s)).unwrap();
        let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
        match vm.run_entry().unwrap() {
            Outcome::Returned(Val::Int { v, .. }) => v,
            o => panic!("{o:?}"),
        }
    };
    for body in [
        // B1: `fp(ra)` with `fp: fn(&mut u32) -> u32`.
        "var a = 1u32; let fp: fn(&mut u32) -> u32 = incr; let ra = &mut a; let r = a + bump(&mut fp(ra)); out(r); out(a);",
        // B2: the holder `h` (which reaches `arr`) moved into `mkh`, which writes through it.
        "var arr = [1u32, 2u32]; let h = H { a: &mut arr, n: 0 }; let r = add2(arr, peek(&mkh(h))); out(r); out(arr[0]);",
    ] {
        let s = src(body);
        let d = reject(&s);
        assert!(d.msg.contains("is still in use"), "{body}: {}", d.to_json());
        assert_eq!(run_off(&s), 12_011, "{body}");
    }
    // Review of #160: a binding that is exactly `&mut a` changes `a` for certain, so an
    // earlier borrow of `a` overlaps it, as `&mut a` written in the temporary would (Rust's
    // E0502): `temporary_order`. A reference that only may reach `a` leaves the borrow to the
    // borrow check (B3 below).
    for body in [
        "var a = 1u32; let ra = &mut a; let r = rd(&a, &mkm(ra)); out(r);",
        "var p = [1u32, 2u32]; let rp = &mut p[0]; let r = rd(&p[1], &mkm(rp)); out(r);",
    ] {
        let d = reject(&src(body));
        assert_eq!(rule(&d), Some("temporary_order"), "{body}: {}", d.to_json());
    }
    // Review of #162: only the binding `&mut` borrowed is changed for certain. A later `a`
    // that shadows it (in an inner block, or bound again in the same scope) is another place:
    // its borrow overlaps nothing, as in Rust: no `temporary_order`. (The old checker tracks
    // loans by name and still rejects these; the IR check alone accepts them.) 5 + 11, then the
    // outer `a` is 11 (the inner `a` is 5).
    for body in [
        "var a = 1u32; let ra = &mut a; { var a = 5u32; let r = rd(&a, &mkm(ra)); out(r); } out(a);",
        "var a = 1u32; let ra = &mut a; var a = 5u32; let r = rd(&a, &mkm(ra)); out(r); out(a);",
    ] {
        let want = if body.contains("{ var a") {
            16_011
        } else {
            16_005
        };
        if let Err(d) = compile(&src(body)) {
            assert_ne!(rule(&d), Some("temporary_order"), "{body}: {}", d.to_json());
        }
        assert_eq!(run_off(&src(body)), want, "{body}");
    }
    // B3: an earlier `ra` in a block or a branch, and a `for` variable `x`, reached `a` and
    // `arr`; the later `ra` and `x` reach only `b`. Accepted by both checkers, values as on
    // `main`: 3 + 12, then 12; and 2 + 15, then 15.
    for (body, want) in [
        (
            "var a = 1u32; var b = 2u32; { let ra = &mut a; *ra = 3; } let ra = &mut b; let r = rd(&a, &mkm(ra)); out(r); out(b);",
            15_012,
        ),
        (
            "var a = 1u32; var b = 2u32; if trace == 0 { let ra = &mut a; *ra = 3; } let ra = &mut b; let r = rd(&a, &mkm(ra)); out(r); out(b);",
            15_012,
        ),
        (
            "var arr = [1u32, 2u32]; var b = 5u32; for x in &mut arr { *x = *x + 1; } let x = &mut b; let r = add2(arr, peek(&mkm(x))); out(r); out(b);",
            17_015,
        ),
        // A same-scope rebinding of the name forgets what the first binding reached.
        (
            "var a = 1u32; var b = 2u32; let ra = &mut a; *ra = 3; let ra = &mut b; let r = rd(&a, &mkm(ra)); out(r); out(b);",
            15_012,
        ),
    ] {
        assert_eq!(run(&src(body)), want, "{body}");
        assert_eq!(run_off(&src(body)), want, "{body}");
    }
}

/// #149: an earlier read of a place that a later temporary changes through a reference, a
/// view, a reborrow or a holder is read first too (syntax-v0 §6, *Order*), exactly as when the
/// temporary borrows the place `&mut` itself. The old checker rejects these reads (the place is
/// used while the reference is still to be used, Rust's E0503). The IR check, which decides
/// alone from M3, accepts a read under a unique loan nothing has written through yet (ADR-0023
/// decision 5), so with the old checker off they must run with §6's values; lowering first made
/// the temporary before the read (`(a + 10) + (a + 10)`). Once a write went through the
/// reference, the read conflicts and the IR check rejects it.
#[test]
fn reads_through_a_reference_before_a_temporary_come_first() {
    let pre = "global var trace: u64 = 0;
fn out(x: u32) { trace = trace * 1000 + (x as u64); }
#[drop(close)] resource struct Tok { id: u32 }
fn close(t: Tok) { }
fn mkm(a: &mut u32) -> Tok { *a = *a + 10; return Tok { id: *a }; }
fn peek(t: &Tok) -> u32 { return t.id; }
struct P { a: u32 }
fn mkp(p: &mut P) -> Tok { p.a = p.a + 10; return Tok { id: p.a }; }
fn mkarr(v: &mut [u32]) -> Tok { v[0] = v[0] + 10; return Tok { id: v[0] }; }
fn deref_then(r: &mut u32) -> u32 { return *r + peek(&mkm(r)); }
";
    let src = |body: &str| format!("{pre}#[entry] fn main() -> u64 {{ {body} trace }}");
    // The old checker off: the IR check's verdict, then the run.
    let run_off = |s: &str| -> u64 {
        let sh = borrowck::shadow(s, Candidate::A, false);
        let ir = sh
            .ir
            .unwrap_or_else(|| panic!("no IR with the old checker off:\n{s}"));
        assert!(ir.is_empty(), "the IR check rejects: {ir:?}\n{s}");
        let m = borrowck::test_only_without_old_checker(|| compile(s)).unwrap();
        let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
        match vm.run_entry().unwrap() {
            Outcome::Returned(Val::Int { v, .. }) => v,
            o => panic!("{o:?}"),
        }
    };
    // att118b_n19 (through `ra`), n20 (a field, through `rp`), n21 (an element, through a
    // view), a reborrow of a reference parameter, a joined reference, a nested block: `a` (1)
    // is read before `mkm` makes it 11, so 1 + 11 = 12, then 11. Lowered the old way: 22 (n21's
    // index, which may trap, was already read first).
    for body in [
        "var a = 1u32; let ra = &mut a; let r = a + peek(&mkm(ra)); out(r); out(a);",
        "var p = P { a: 1 }; let rp = &mut p; let r = p.a + peek(&mkp(rp)); out(r); out(p.a);",
        "var l: FixedVec<u32, 4> = FixedVec::new(); let _ = l.push(1); let s = l.as_mut_slice(); let r = l[0] + peek(&mkarr(s)); out(r); out(l[0]);",
        "var a = 1u32; out(reborrowed(&mut a)); out(a);",
        // A reference joined from two branches, and a statement in a nested block.
        "var a = 1u32; var b = 2u32; let ra = if trace == 0 { &mut a } else { &mut b }; let r = a + peek(&mkm(ra)); out(r); out(a);",
        "var a = 1u32; let ra = &mut a; if trace == 0 { out(a + peek(&mkm(ra))); } out(a);",
    ] {
        let s = src(body).replace(
            "#[entry]",
            "fn reborrowed(r: &mut u32) -> u32 { let q = r; return *r + peek(&mkm(q)); }\n#[entry]",
        );
        let d = reject(&s);
        assert!(d.msg.contains("is still in use"), "{body}: {}", d.to_json());
        assert_eq!(run_off(&s), 12_011, "{body}");
    }
    // A write through the reference, or a reborrow of it (a unique use of `ra`), before the
    // read: the read of `a` now conflicts with `ra`, and the IR check alone rejects it (lowered
    // the old way, it accepted both and printed 30 and 22).
    for body in [
        "var a = 1u32; let ra = &mut a; *ra = 5; let r = a + peek(&mkm(ra)); out(r);",
        "var a = 1u32; let ra = &mut a; let rb = ra; out(a + peek(&mkm(rb))); out(a);",
    ] {
        let s = src(body);
        reject(&s);
        let ir = borrowck::shadow(&s, Candidate::A, false).ir.unwrap();
        assert!(
            ir.iter().any(|d| d.msg.contains("still in use")),
            "{body}: the IR check accepts: {ir:?}"
        );
    }
    // Both checkers accept, with Rust's values: a read through the reference itself (`*r`,
    // before the temporary), a place the reference does not reach, and a read after the
    // reference's last use.
    assert_eq!(
        run(&src("var a = 1u32; out(deref_then(&mut a)); out(a);")),
        12_011
    );
    assert_eq!(
        run(&src(
            "var a = 1u32; var b = 5u32; let ra = &mut a; let r = b + peek(&mkm(ra)); out(r); out(a);"
        )),
        16_011
    );
    assert_eq!(
        run(&src(
            "var a = 1u32; let ra = &mut a; let t = peek(&mkm(ra)); out(a + t);"
        )),
        22
    );
}

#[test]
fn temporaries_in_an_async_fn() {
    // A temporary is a field of the task state; a borrow of an extended one across `await` is
    // the a2 error, as for a named local.
    let src = "extern fn output(v: u32);
#[drop(close)] resource struct Conn { id: u32 }
fn close(c: Conn) { output(1000 + c.id); }
fn open(i: u32) -> Conn { return Conn { id: i }; }
fn peek(c: &Conn) -> u32 { return c.id; }
fn one(w: Waker) -> Option<u32> { return Some(1); }
#[tasks(1)] async fn t(k: u32) {
    let n = peek(&open(k)) + 1;
    let y = await one();
    output(n + y);
    let r = &open(k + 5);
    output(peek(r));
    let z = await one();
    output(z);
}
#[entry] fn main() { t::start(0, 3); let _ = t::poll(0, Waker { slot: 0, gen: 1 }); }";
    let m = compile(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    check(&m).unwrap_or_else(|ds| panic!("{}", ds[0].to_json()));
    let d = reject(&src.replace("output(z);", "output(z + peek(r));"));
    assert_eq!(rule(&d), Some("a2_borrow_across_await"), "{}", d.to_json());
}
