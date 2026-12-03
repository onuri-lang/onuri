//! RFC-0012 item 3 (ADR-0012 step 3): `if` and `match` as expressions, block values, the type
//! join, views and view holders joined from branches, and diverging expressions after a move
//! (M1). Conformance programs of RFC-0012 section 7 (item 3, M1, M2, pass 3 F2).

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};

/// The programs of `data/expr_drops/` (review of #105, fix attempt 3): views of a `global var`
/// held, or formed in the same expression, across an `if`/`match`/block value whose end runs a
/// destructor that changes the global. Each is rejected for the reason given, except `k03`,
/// whose destructor only reads the global. The `l` programs form the view as the value itself
/// (fix attempt 4): a value scope may not drop a resource at its end (`value_scope_drop`); `l13`
/// shows the accepted forms.
#[test]
fn a_value_scope_that_drops_counts_as_a_change_to_the_global() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/expr_drops");
    let held = "is changed while";
    let same = "global var` viewed here";
    let drop = "is a resource dropped at the end of this";
    // The review's by-name forms change `G` outside `critical`; since rule S (ADR-0012 step 2)
    // a global no handler shares needs no `critical`, so they reach `value_scope_drop` too.
    let cases: &[(&str, Option<&str>)] = &[
        ("j01", Some(same)),
        ("j02", Some(same)),
        // Literal patterns are not in v0.
        ("j03", Some("expected a name")),
        // The breakers: a block, `if` or `match` value whose scope end drops a resource.
        ("j04", Some(same)),
        ("j05", Some(held)),
        ("j06", Some(held)),
        ("j07", Some("`match` takes an enum")),
        ("j08", Some(same)),
        // Rejected for the view itself since its block value's own `let` lends what the block
        // mentions (it was "expected a place" before).
        ("j09", Some(same)),
        ("j10", Some(held)),
        ("j11", Some(same)),
        ("j12", Some(held)),
        ("j13", Some("expected a name")),
        ("j14", Some(held)),
        ("j15", Some(held)),
        ("j16", Some("lent to an earlier argument")),
        ("j17", Some("lent to an earlier argument")),
        ("j18", Some("lent to `f`")),
        ("j19", Some(held)),
        // k01 made an invalid UTF-8 `&str`.
        ("k01", Some(held)),
        ("k02", Some(held)),
        ("k03", None),
        // A resource consumed by a `match` arm or an `if let` is dropped at the arm's end.
        ("k04", Some(held)),
        ("k05", Some(held)),
        // A view formed as the value itself, then a drop at the value scope's end
        // (`value_scope_drop`, RFC-0012 10.8): blocks, `if` branches, `match`/`if let` arms.
        ("l01", Some(drop)),
        ("l02", Some(drop)),
        ("l03", Some(drop)),
        ("l04", Some(drop)),
        ("l05", Some(drop)),
        ("l06", Some(drop)),
        ("l07", Some(drop)),
        ("l08", Some(drop)),
        ("l09", Some(drop)),
        ("l10", Some(drop)),
        ("l11", Some(drop)),
        ("l12", Some(drop)),
        ("l13", None),
    ];
    for (name, want) in cases {
        let src = std::fs::read_to_string(dir.join(format!("{name}.onu"))).unwrap();
        match (compile(&src), want) {
            (Err(d), Some(w)) => assert!(d.msg.contains(w), "{name}: {}", d.to_json()),
            (Ok(_), Some(_)) => panic!("{name}: compiled, but must fail"),
            (Err(d), None) => panic!("{name}: {}", d.to_json()),
            (Ok(m), None) => {
                check(&m).unwrap_or_else(|ds| panic!("{name}: {}", ds[0].to_json()));
            }
        }
    }
    let n = std::fs::read_dir(&dir).unwrap().count();
    assert_eq!(
        n,
        cases.len(),
        "every program of data/expr_drops has a case"
    );
}

/// The programs of `data/scope_drops/` (RFC-0012 10.8, scope ends): a destructor that changes a
/// `global var` while a view of it is live. `a*`: a resource the body of a `for` over a view of
/// the global owns is dropped at the end of each iteration (`for_body_drop`). `b*`: a resource
/// that holds a view of the global is dropped, lending the view to its destructor
/// (`view_holder_drop`), or a resource bound after such a holder in the same scope, so dropped
/// before it, changes the global first (b06-b13, review of #122). In a program whose first
/// line starts `// library:` the destructor changes the global only through an extern that may
/// re-enter an export that changes it: rule B's `foreign_call_under_global_borrow` (RFC-0012
/// §4.7.3 B3), compiled as a C library or not, as for any foreign-reaching call. `c*` are
/// accepted forms. Each must-reject program ran with a stale view on main, inside `critical`.
#[test]
fn a_scope_end_drop_counts_as_a_change_to_the_global_a_view_borrows() {
    use onuri_interp::front::compile_library;
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/scope_drops");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names.len(), 34, "{names:?}");
    for f in &names {
        let src = std::fs::read_to_string(dir.join(f)).unwrap();
        let lib = src.starts_with("// library:");
        let r = if lib {
            compile_library(&src, Candidate::A)
        } else {
            compile(&src)
        };
        let want = match f.as_bytes()[0] {
            b'a' | b'b' if lib => Some("foreign_call_under_global_borrow"),
            b'a' => Some("for_body_drop"),
            b'b' => Some("view_holder_drop"),
            _ => None,
        };
        match (r, want) {
            (Err(d), Some(w)) => {
                assert!(d.to_json().contains(w), "{f}: {}", d.to_json());
                assert!(d.msg.contains("may change `G"), "{f}: {}", d.msg);
            }
            (Ok(_), Some(_)) => panic!("{f}: compiled, but must fail"),
            (Err(d), None) => panic!("{f}: {}", d.to_json()),
            (Ok(m), None) => {
                check(&m).unwrap_or_else(|ds| panic!("{f}: {}", ds[0].to_json()));
            }
        }
        // Outside a C library the same extern is foreign-reaching too (rule B replaces main's
        // interim host contract): the same verdict.
        if lib {
            match (compile(&src), want) {
                (Err(d), Some(w)) => assert!(d.to_json().contains(w), "{f}: {}", d.to_json()),
                (Ok(_), None) => {}
                (Ok(_), Some(_)) => panic!("{f}: compiled outside a C library, but must fail"),
                (Err(d), None) => panic!("{f}: {}", d.to_json()),
            }
        }
    }
}

fn compile(src: &str) -> Result<onuri_interp::ir::Module, onuri_interp::Diag> {
    compile_with(src, Candidate::A)
}
use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{Machine, Outcome, Val};

fn run(src: &str) -> u64 {
    let m = compile(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    check(&m).unwrap_or_else(|ds| panic!("{}", ds[0].to_json()));
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    match vm.run_entry().unwrap() {
        Outcome::Returned(Val::Int { v, .. }) => v,
        o => panic!("{o:?}"),
    }
}

fn reject(src: &str) -> onuri_interp::Diag {
    match compile(src) {
        Ok(_) => panic!("compiled, but must fail:\n{src}"),
        Err(d) => d,
    }
}

/// A destructor that appends its id to a trace, and helpers that build and lend resources.
const CONN: &str = "global var trace: u32 = 0;
#[drop(close)] resource struct Conn { id: u32 }
pub fn close(c: Conn) { trace = trace * 10 + c.id; }
pub fn open(i: u32) -> Conn { return Conn { id: i }; }
pub fn open_opt(i: u32) -> Option<Conn> { if i == 0 { return None; } return Some(Conn { id: i }); }
pub fn idof(c: &Conn) -> u32 { return c.id; }
pub fn take(c: Conn, x: u32) -> u32 { return c.id * 100 + x; }
pub fn mark(x: u32) -> u32 { trace = trace * 10 + x; return x; }
";

#[test]
fn if_and_match_values_from_the_rfc() {
    let src = "enum Kind { Add, Sub, Mov(u16) }
pub fn kind_of(i: u32) -> Kind { if i == 0 { return Kind::Add; } if i == 1 { return Kind::Sub; } return Kind::Mov(i as u16); }
pub fn width(imm: u32) -> u32 { let w = if imm < 8 { 16u32 } else { 32u32 }; w }
pub fn op(k: Kind) -> u16 {
    match k {
        Kind::Add => 0x1800u16,
        Kind::Sub => 0x1A00u16,
        Kind::Mov(r) => { let base = 0x2000u16; base | (r << 8) }
    }
}
pub fn first3(s: &str) -> u32 { return match s.get(0..3) { Some(t) => t.byte_len(), None => 0 }; }
#[entry] fn main() -> u32 {
    var acc = width(3) * 1000 + width(9);
    acc = acc + (op(kind_of(0)) as u32) + (op(kind_of(1)) as u32) + (op(kind_of(5)) as u32);
    acc + first3(\"abcdef\") * 7 + first3(\"ab\")
}";
    assert_eq!(run(src), 16032 + 0x1800 + 0x1A00 + 0x2500 + 21);
}

#[test]
fn block_values_else_if_chains_and_positions() {
    let src = "struct P { x: u32, y: u32 }
pub fn pick(c: u32) -> P { if c == 0 { P { x: 1, y: 2 } } else if c == 1 { P { x: 3, y: 4 } } else { P { x: 5, y: 6 } } }
pub fn add(a: u32, b: u32) -> u32 { a + b }
pub fn sx(p: P) -> u32 { return p.x; }
#[entry] fn main() -> u32 {
    let k = { let a = 3u32; a * a };
    let p = pick(1);
    var q = pick(2);
    q = if k > 100 { pick(0) } else { q };
    let o: Option<u32> = if k > 2 { Some(k) } else { None };
    let v = match o { Some(x) => x, None => 0 };
    let b = if v == 9 { true } else { false };
    var r = add(if b { 1 } else { 2 }, match o { Some(x) => x * 2, None => 0 }) + sx(if b { pick(2) } else { pick(0) });
    r += if b { 100 } else { 200 };
    k * 1000000 + p.x * 100000 + q.y * 10000 + r
}";
    // r = (1 + 18) + 5 + 100 = 124
    assert_eq!(run(src), 9 * 1000000 + 3 * 100000 + 6 * 10000 + 124);
}

#[test]
fn an_untyped_literal_takes_the_other_branch_type() {
    let src = "#[entry] fn main() -> u64 {
    let n = 7u64;
    let a = if n > 3 { 1 } else { n };
    let b = if n > 30 { n } else { 0x100000000 };
    a + b
}";
    assert_eq!(run(src), 1 + 0x1_0000_0000);
    // With no typed branch the literal is `i32`, as today.
    let d = reject(
        "#[entry] fn main() -> u32 { let c = true; let x = if c { 1 } else { 2 }; return x; }",
    );
    assert!(
        d.msg.contains("expected") && d.msg.contains("signed: true"),
        "{}",
        d.msg
    );
}

#[test]
fn a_branch_type_mismatch_names_both_lines() {
    let d = reject(
        "#[entry] fn main() -> u32 {
    let c = true;
    let x = if c { 1u8 }
    else { 2u32 };
    return x;
}",
    );
    assert_eq!(d.line, 4, "{}", d.msg);
    assert!(
        d.msg.contains("line 3") && d.msg.contains("line 4"),
        "{}",
        d.msg
    );
    assert!(d.msg.contains("u8") && d.msg.contains("u32"), "{}", d.msg);
    let d = reject(
        "enum A { X } enum B { Y }
pub fn f(c: bool) -> u32 {
    let v: A = if c { A::X }
        else { B::Y };
    return 0;
}
#[entry] fn main() -> u32 { return f(true); }",
    );
    assert!(d.msg.contains("line 3"), "{}", d.msg);
    let d = reject(
        "#[entry] fn main() -> u32 { let c = true; let x = if c { 1u32 } else { mark(); }; return x; } fn mark() { }",
    );
    assert!(d.msg.contains("without a value"), "{}", d.msg);
}

#[test]
fn else_is_required_in_expression_position() {
    let d = reject("#[entry] fn main() -> u32 { let c = true; let x = if c { 1u32 }; return x; }");
    assert!(d.msg.contains("needs an `else`"), "{}", d.msg);
    // As a statement, `if` without `else` is unchanged.
    assert_eq!(
        run("#[entry] fn main() -> u32 { var x = 1u32; if x > 0 { x = 2; } x }"),
        2
    );
}

#[test]
fn a_diverging_branch_joins_any_type() {
    let src = "pub fn find(xs: &[u32], v: u32) -> u32 {
    var i = 0u32;
    loop {
        let at = if i < xs.len() { i } else { return 99; };
        if xs[at] == v { break; }
        i = if xs[at] == 0 { continue } else { i + 1 };
    }
    i
}
pub fn get(o: Option<u32>) -> u32 { let v = match o { Some(x) => x, None => return 0 }; v * 2 }
enum E { Bad }
pub fn half(x: u32) -> Result<u32, E> { if x % 2 == 1 { return Err(E::Bad); } return Ok(x / 2); }
pub fn q(x: u32) -> Result<u32, E> { let h = if x > 10 { half(x)? } else { 0 }; return Ok(h + 1); }
pub fn code(r: Result<u32, E>) -> u32 { match r { Ok(v) => v, Err(_) => 1000 } }
#[entry] fn main() -> u32 {
    var a = [0u32; 4]; a[0] = 4; a[1] = 6; a[2] = 8; a[3] = 3;
    find(&a, 8) * 100000 + find(&a, 5) * 1000 + get(Some(21)) + get(None) + code(q(20)) + code(q(4)) + code(q(13))
}";
    // get(None) is 0.
    assert_eq!(run(src), 2 * 100000 + 99 * 1000 + 42 + 11 + 1 + 1000);
}

#[test]
fn literal_patterns_stay_out() {
    // Literal patterns are RFC-0004 open question 2, not RFC-0012.
    let d = reject("#[entry] fn main() -> u32 { let x = 1u32; match x { 0 => 1u32, _ => 2u32 } }");
    assert!(!d.msg.is_empty());
}

#[test]
fn movable_results_move_out_of_their_branch() {
    let src = format!(
        "{CONN}
#[entry] fn main() -> u32 {{
    let k = 3u32;
    {{
        let a = open(1);
        let c = if k > 2 {{ open(2) }} else {{ a }};
        let d = match open_opt(k) {{ Some(x) => x, None => open(9) }};
        trace = trace * 10 + idof(&c) + idof(&d);
    }}
    trace
}}"
    );
    // `a` is not moved on the path taken, but `if` needs the same moves in both branches.
    let d = reject(&src);
    assert!(d.msg.contains("moved in only one branch"), "{}", d.msg);
    let src = format!(
        "{CONN}
#[entry] fn main() -> u32 {{
    let k = 3u32;
    {{
        let a = open(1);
        let b = open(4);
        let c = if k > 2 {{ let _ = b; a }} else {{ let _ = a; b }};
        let d = match open_opt(k) {{ Some(x) => x, None => open(9) }};
        let s = idof(&c) + idof(&d);
        trace = trace * 10 + s;
    }}
    trace
}}"
    );
    // In the `then` branch `b` (4) is dropped at the branch end; then 4 is traced, then the
    // block drops `d` (3), then `c` (1).
    assert_eq!(run(&src), 4431);
}

#[test]
fn a_view_from_two_branches_keeps_both_borrows() {
    let ok = "fn sum(s: &[u32]) -> u32 { var t = 0u32; for x in s { t += x; } return t; }
#[entry] fn main() -> u32 {
    var a = [1u32; 4]; var b = [2u32; 4]; let c = a[0] == 1;
    let r = if c { &a[0..3] } else { &b[0..2] };
    let n = sum(r);
    b[0] = 9;
    let s = if !c { \"one\" } else { \"three\" };
    let t: &str = match a[1] { 1 => s, _ => \"x\" };
    n * 100 + s.byte_len() + t.byte_len() * 10
}";
    // `match a[1] { 1 => … }` is a literal pattern; use `if` instead below.
    let ok = ok.replace(
        "let t: &str = match a[1] { 1 => s, _ => \"x\" };",
        "let t: &str = if a[1] == 1 { s } else { \"x\" };",
    );
    assert_eq!(run(&ok), 300 + 5 + 50);
    for (changed, err) in [
        ("b[0] = 9;", "`b` is changed"),
        ("a[1] = 9;", "`a` is changed"),
    ] {
        let src = format!(
            "fn sum(s: &[u32]) -> u32 {{ var t = 0u32; for x in s {{ t += x; }} return t; }}
#[entry] fn main() -> u32 {{
    var a = [1u32; 4]; var b = [2u32; 4]; let c = a[0] == 1;
    let r = if c {{ &a[0..2] }} else {{ &b[0..2] }};
    {changed}
    return sum(r);
}}"
        );
        let d = reject(&src);
        assert!(d.msg.contains(err), "{changed}: {}", d.msg);
    }
    // `&mut` from both branches: neither may be used while it lives.
    let d = reject(
        "fn fill(s: &mut [u32]) { for x in s { *x = 5; } }
#[entry] fn main() -> u32 {
    var a = [1u32; 4]; var b = [2u32; 4]; let c = a[0] == 1;
    let r = if c { &mut a[0..2] } else { &mut b[0..2] };
    let z = b[3];
    fill(r);
    return z;
}",
    );
    assert!(d.msg.contains("`b` is used while `r`"), "{}", d.msg);
    assert_eq!(
        run("fn fill(s: &mut [u32]) { for x in s { *x = 5; } }
#[entry] fn main() -> u32 {
    var a = [1u32; 4]; var b = [2u32; 4]; let c = a[0] == 2;
    {
        let r = if c { &mut a[0..2] } else { &mut b[1..3] };
        fill(r);
    }
    a[0] * 1000 + b[0] * 100 + b[1] * 10 + b[3]
}"),
        1000 + 200 + 50 + 2
    );
}

#[test]
fn a_reference_joined_from_two_places() {
    let src = "struct P { x: u32 }
#[entry] fn main() -> u32 {
    var a = P { x: 1 }; var b = P { x: 2 }; let k = 7u32;
    {
        let r = if k > 3 { &mut a } else { &mut b };
        r.x = 40;
    }
    let s = if k > 3 { &b } else { &a };
    a.x * 10 + s.x
}";
    assert_eq!(run(src), 402);
    let d = reject(
        "struct P { x: u32 }
#[entry] fn main() -> u32 {
    var a = P { x: 1 }; var b = P { x: 2 }; let k = 7u32;
    let s = if k > 3 { &b } else { &a };
    a.x = 5;
    return s.x;
}",
    );
    assert!(d.msg.contains("`a` is changed"), "{}", d.msg);
}

#[test]
fn a_joined_view_holder_carries_every_branch_borrow() {
    // RFC-0012 pass 3, F2: a `Scan` joined from two branches keeps the borrow of `a`.
    let head = "resource struct Scan { data: &str, at: u32 }
#[entry] fn main() -> u32 {
    var a: FixedString<8> = FixedString::new(); var b: FixedString<8> = FixedString::new();
    let _ = a.push_str(\"abc\"); let _ = b.push_str(\"de\");
    let c = a.byte_len() > 5;
    let s = if c { Scan { data: a.as_str(), at: 0 } } else { Scan { data: b.as_str(), at: 1 } };";
    assert_eq!(
        run(&format!("{head}\n    s.data.byte_len() * 10 + s.at\n}}")),
        21
    );
    let d = reject(&format!(
        "{head}\n    a.clear();\n    return s.data.byte_len();\n}}"
    ));
    assert!(d.msg.contains("`a` is changed"), "{}", d.msg);
}

#[test]
fn a_branch_value_may_not_borrow_its_own_branch() {
    let d = reject(
        "fn sum(s: &[u8]) -> u32 { var t = 0u32; for x in s { t += x as u32; } return t; }
#[entry] fn main() -> u32 {
    var b = [2u8; 4]; let c = b[0] == 2;
    let r = if c { let t = [1u8; 2]; &t[0..1] } else { &b[0..2] };
    return sum(r);
}",
    );
    assert!(d.msg.contains("declared inside the branch"), "{}", d.msg);
}

#[test]
fn a_function_returns_a_joined_reference() {
    let src =
        "fn pick(a: &[u32], c: bool) -> &[u32] { return if c { &a[0..1] } else { &a[1..3] }; }
fn word(s: &str, long: bool) -> &str { if long { &s[0..3] } else { &s[0..1] } }
#[entry] fn main() -> u32 {
    var a = [7u32; 4];
    pick(&a, false).len() * 100 + word(\"abcd\", true).byte_len()
}";
    assert_eq!(run(src), 203);
}

#[test]
fn await_is_not_allowed_in_a_branch() {
    let d = reject(
        "global var g: u32 = 0;
pub fn one(w: Waker) -> Option<u32> { return Some(1u32); }
#[tasks(1)] async fn t(k: u32) {
    let x = if k > 0 { let y = await one(); y } else { 0u32 };
    g = x;
}
#[entry] fn main() -> u32 { t::start(0, 3u32); return g; }",
    );
    assert!(
        d.msg.contains("`await` cannot be inside a branch"),
        "{}",
        d.msg
    );
}

const TASK_MAIN: &str = "#[entry] fn main() -> u32 { t::start(0, 3u32); var d = false; while !d { d = t::poll(0, Waker { slot: 0, gen: 1 }); } return out; }";

#[test]
fn values_in_an_async_fn_and_literal_views_after_await() {
    // A view joined from one literal on every path stays a literal view; a scalar join is kept
    // in the task state.
    let src = format!(
        "global var out: u32 = 0;
global var tk: u32 = 0;
pub fn one(w: Waker) -> Option<u32> {{ tk = tk + 1; if tk % 2 == 1 {{ return None; }} return Some(tk); }}
#[tasks(1)] async fn t(k: u32) {{
    let s = if k > 0 {{ \"on\" }} else {{ \"on\" }};
    let n = {{ let j = k; if j > 1 {{ 10u32 }} else {{ 20u32 }} }};
    let x = await one();
    let y = await one();
    out = s.byte_len() * 1000 + n * 10 + x + y;
}}
{TASK_MAIN}"
    );
    assert_eq!(run(&src), 2000 + 100 + 2 + 4);
    // Two different literals: the task state cannot tell which object the view is in (a2).
    let d = reject(&format!(
        "global var out: u32 = 0;
pub fn one(w: Waker) -> Option<u32> {{ return Some(1u32); }}
#[tasks(1)] async fn t(k: u32) {{
    let s = if k > 0 {{ \"on\" }} else {{ \"off\" }};
    let x = await one();
    out = s.byte_len() + x;
}}
{TASK_MAIN}"
    ));
    assert!(d.msg.contains("after an `await`"), "{}", d.msg);
}

#[test]
fn m1_a_diverging_branch_may_not_follow_a_move() {
    // RFC-0012 section 7, M1.
    for (expr, how) in [
        ("take(c, if bad { return 0; } else { 1 })", "`return`"),
        (
            "take(c, match o { Some(v) => v, None => return 0 })",
            "`return`",
        ),
        ("take(c, if bad { let r = half(3)?; r } else { 1 })", "`?`"),
    ] {
        let src = format!(
            "{CONN} enum E {{ Bad }}
pub fn half(x: u32) -> Result<u32, E> {{ return Ok(x); }}
pub fn f(bad: bool, o: Option<u32>) -> Result<u32, E> {{ let c = open(1); let n = {expr}; return Ok(n); }}
#[entry] fn main() -> u32 {{ let _ = f(true, None); return 0; }}"
        );
        let src = src
            .replace("return 0;", "return Ok(0);")
            .replace("return 0 }", "return Ok(0) }");
        let d = reject(&src);
        assert!(
            d.msg.contains(how) && d.msg.contains("after `c` was moved"),
            "{expr}: {}",
            d.msg
        );
    }
    // `break`/`continue` in expression position, after a temporary moved into an argument.
    for (expr, how) in [
        (
            "take(open(1), if i == 2 { continue } else { i })",
            "`continue`",
        ),
        ("take(open(1), if i == 2 { break } else { i })", "`break`"),
    ] {
        let src = format!(
            "{CONN}
#[entry] fn main() -> u32 {{ var i = 0u32; var s = 0u32; while i < 3 {{ i += 1; s += {expr}; }} return s; }}"
        );
        let d = reject(&src);
        assert!(
            d.msg.contains(how) && d.msg.contains("call argument"),
            "{expr}: {}",
            d.msg
        );
    }
    // `loop` stays a statement (RFC-0012 10.8): `take(c, loop { break 1; })` is an error.
    let d = reject(&format!(
        "{CONN}
#[entry] fn main() -> u32 {{ let c = open(1); return take(c, loop {{ break 1; }}); }}"
    ));
    assert!(d.msg.contains("`loop` is a statement"), "{}", d.msg);
    // The existing `?` rule now also covers a temporary moved into an earlier argument: on the
    // `Err` path `open(4)` would leak.
    let d = reject(&format!(
        "{CONN} enum E {{ A }}
pub fn g() -> Result<u32, E> {{ return Err(E::A); }}
pub fn h() -> Result<u32, E> {{ let n = take(open(4), g()?); return Ok(n); }}
#[entry] fn main() -> u32 {{ let _ = h(); return 0; }}"
    ));
    assert!(d.msg.contains("call argument"), "{}", d.msg);
}

#[test]
fn m1_the_fixes_are_accepted() {
    // Bind the diverging part first; or diverge before anything is moved; or move inside the
    // branch (the branch owns it and drops it on the way out).
    let src = format!(
        "{CONN} enum E {{ Bad }}
pub fn half(x: u32) -> Result<u32, E> {{ if x % 2 == 1 {{ return Err(E::Bad); }} return Ok(x / 2); }}
pub fn f(x: u32) -> Result<u32, E> {{
    let c = open(1);
    let n = if x > 10 {{ let d = open(2); let r = half(x)?; take(d, r) }} else {{ 0 }};
    let m = take(c, n);
    return Ok(m);
}}
pub fn code(r: Result<u32, E>) -> u32 {{ match r {{ Ok(v) => v, Err(_) => 7 }} }}
#[entry] fn main() -> u32 {{
    let a = code(f(20));
    let b = code(f(13));
    a * 10000 + b * 1000 + trace % 1000
}}"
    );
    // f(20): d=2 consumed by take (dropped inside: trace 2), c consumed (trace 21).
    // f(13): `?` returns early, dropping `d` (2) then `c` (1): trace 21 21 -> 2121, % 1000 = 121.
    assert_eq!(run(&src), 310 * 10000 + 7 * 1000 + 121);
}

#[test]
fn m2_a_condition_value_is_dropped_before_the_branch_runs() {
    // The `Conn` bound in the condition's `match` is dropped at the end of its arm, before the
    // `if` body runs (destructor trace).
    let src = format!(
        "{CONN}
#[entry] fn main() -> u32 {{
    if match open_opt(3) {{ Some(c) => idof(&c) == 3, None => false }} {{ mark(7); }}
    trace
}}"
    );
    assert_eq!(run(&src), 37);
}

#[test]
fn m2_a_scrutinee_value_lives_through_the_arm() {
    let src = format!(
        "{CONN}
#[entry] fn main() -> u32 {{
    let n = match open_opt(4) {{ Some(c) => {{ mark(1); idof(&c) }}, None => 0 }};
    let k = match open_opt(0) {{ Some(c) => idof(&c), None => mark(2) }};
    trace * 100 + n * 10 + k
}}"
    );
    // 1 (arm runs), 4 (dropped at the arm end), 2 (the `None` arm).
    assert_eq!(run(&src), 142 * 100 + 42);
}

#[test]
fn m2_a_value_made_in_one_branch_is_dropped_only_there() {
    // `a && …` and one-branch values: each is dropped on the path that made it, never on the
    // other (in this slice every such value is owned by its branch, so no drop flag is needed).
    let src = format!(
        "{CONN}
pub fn test(a: bool) -> u32 {{
    let x = if a {{ match open_opt(5) {{ Some(c) => idof(&c), None => 0 }} }} else {{ mark(6) }};
    let y = a && match open_opt(8) {{ Some(c) => idof(&c) == 8, None => false }};
    if y {{ x + 1 }} else {{ x }}
}}
#[entry] fn main() -> u32 {{ let p = test(true); let q = test(false); trace * 1000 + p * 10 + q }}"
    );
    // test(true): 5 dropped, 8 dropped -> trace 58; x=5, y=true -> 6.
    // test(false): mark(6) -> trace 586; nothing else made or dropped; x=6.
    assert_eq!(run(&src), 586 * 1000 + 60 + 6);
}

#[test]
fn must_use_values_from_branches() {
    let pre = "enum E { A } pub fn r(x: u32) -> Result<u32, E> { if x == 0 { return Err(E::A); } return Ok(x); }";
    let d = reject(&format!(
        "{pre} #[entry] fn main() -> u32 {{ let c = true; if c {{ r(1) }} else {{ r(2) }}; return 0; }}"
    ));
    assert!(
        d.msg.contains("must be used") || d.kind == "unused_result" || d.msg.contains("unused"),
        "{}",
        d.msg
    );
    let d = reject(&format!(
        "{pre} #[entry] fn main() -> u32 {{ let c = true; let v = if c {{ r(1) }} else {{ r(2) }}; return 0; }}"
    ));
    assert!(d.msg.contains("`v`"), "{}", d.msg);
    assert_eq!(
        run(&format!(
            "{pre} #[entry] fn main() -> u32 {{ let c = true; let v = if c {{ r(1) }} else {{ r(0) }}; match v {{ Ok(x) => x, Err(_) => 9 }} }}"
        )),
        1
    );
}

#[test]
fn statement_forms_are_unchanged() {
    let src = "#[entry] fn main() -> u32 {
    var s = 0u32;
    for i in 0u32..5 {
        match i % 2 { 0 => { s += 1; } _ => { s += 10; } }
        if i == 4 { s += 100; } else { }
    }
    let o: Option<u32> = Some(3);
    match o { Some(v) => s += v, None => {} }
    s
}";
    // Literal patterns are not in v0; `match i % 2 { 0 => … }` must still be rejected.
    assert!(compile(src).is_err());
    let src = src.replace(
        "match i % 2 { 0 => { s += 1; } _ => { s += 10; } }",
        "if i % 2 == 0 { s += 1; } else { s += 10; }",
    );
    // `Some(v) => s += v` is an assignment: arms are expressions, so it needs a block.
    assert!(compile(&src).is_err());
    let src = src.replace("Some(v) => s += v,", "Some(v) => { s += v; }");
    assert_eq!(run(&src), 3 + 20 + 100 + 3);
}

/// Externs and helpers of the #105 review repros.
const REV: &str = "extern fn input(i: u32) -> u32;
extern fn output(v: u32);
#[drop(close)] resource struct Conn { id: u32 }
fn close(c: Conn) { output(1000 + c.id); }
fn open(i: u32) -> Conn { return Conn { id: i }; }
fn take2(c: Conn, x: u32) -> u32 { return c.id * 100 + x; }
fn takeo(c: Option<Conn>, x: u32) -> u32 { match c { Some(d) => { return take2(d, x); } None => { return x; } } }
resource struct W { c: Conn, n: u32 }
resource struct Scan { data: &[u32], at: u32 }
struct P { x: u32, y: u32 }
fn g(k: u32) -> Result<u32, u32> { if k == 1 { return Err(3); } return Ok(4); }
";

#[test]
fn m1_a_part_built_in_place_by_a_join_is_owned() {
    // Review of #105, hole 1: a resource built in place by a joined argument or field leaked
    // when a later part of the statement left early.
    for (name, items) in [
        (
            "a05 joined argument, then return",
            "#[entry] fn main() { let k = input(0);
  output(take2(if k == 0 { open(1) } else { open(2) }, if k == 1 { return; } else { 5 })); }",
        ),
        (
            "e04 block argument, then return",
            "#[entry] fn main() { let k = input(0);
  output(take2({ open(1) }, if k == 1 { return; } else { 5 })); }",
        ),
        (
            "a18 joined enum argument, then return",
            "#[entry] fn main() { let k = input(0);
  output(takeo(if k == 0 { Some(open(1)) } else { None }, if k == 1 { return; } else { 5 })); }",
        ),
        (
            "a09 joined argument, then ?",
            "fn run(k: u32) -> Result<u32, u32> { let r = take2(if k == 0 { open(1) } else { open(2) }, g(k)?); return Ok(r); }
#[entry] fn main() { match run(input(0)) { Ok(v) => { output(v); } Err(e) => { output(e); } } }",
        ),
        (
            "a15 joined argument, then break",
            "#[entry] fn main() { let k = input(0); var i = 0u32;
  while i < 2 { i += 1; output(take2(if k == 0 { open(1) } else { open(2) }, if k == 1 { break } else { 5 })); } }",
        ),
        (
            "a07 joined struct field, then return",
            "#[entry] fn main() { let k = input(0);
  let w = W { c: if k == 0 { open(1) } else { open(2) }, n: if k == 1 { return; } else { 5 } };
  output(w.n); }",
        ),
        (
            "a19 joined struct field, then ?",
            "fn mk(k: u32) -> Result<W, u32> { let w = W { c: if k == 0 { open(1) } else { open(2) }, n: g(k)? }; return Ok(w); }
#[entry] fn main() { match mk(input(0)) { Ok(w) => { output(w.n); } Err(e) => { output(e); } } }",
        ),
        (
            "a20 joined field of a returned struct, then return",
            "fn mk(k: u32) -> W { return W { c: if k == 0 { open(1) } else { open(2) }, n: if k == 1 { return W { c: open(5), n: 0 }; } else { 5 } }; }
#[entry] fn main() { let w = mk(input(0)); output(w.n); }",
        ),
    ] {
        let d = reject(&format!("{REV}{items}"));
        assert!(
            d.msg.contains("call argument or a literal"),
            "{name}: {}",
            d.to_json()
        );
    }
    // Bound with `let` first, the same programs are accepted.
    compile(&format!(
        "{REV}#[entry] fn main() {{ let k = input(0); let n = if k == 1 {{ return; }} else {{ 5u32 }};
  output(take2(if k == 0 {{ open(1) }} else {{ open(2) }}, n)); }}"
    ))
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
}

#[test]
fn a_joined_reference_borrows_a_reference_parameter() {
    // Review of #105, hole 2: a branch that is a reference parameter (or a part of one) must
    // make the joined binding borrow that parameter.
    for (name, items, what) in [
        (
            "f02 two live &mut",
            "fn h(p: &mut P, k: u32) -> u32 { var y = P { x: 1, y: 2 }; let m = if k == 0 { p } else { &mut y }; p.x = 3; m.x = 4; return p.x; }",
            "`p` is used while `m`",
        ),
        (
            "h04 view of a joined FixedString, owner changed",
            "fn h(p: &mut FixedString<8>, k: u32) -> u32 {
  var loc: FixedString<8> = FixedString::new();
  let m = if k == 0 { p } else { &mut loc };
  let v = m.as_str();
  p.clear();
  let _ = p.push_str(\"\\u{e9}\\u{e9}\");
  let b = v.as_bytes();
  return v.byte_len() * 1000 + (b[2] as u32); }",
            "`p` is changed while `v`",
        ),
        (
            "g03 chars of a joined FixedString, owner changed",
            "fn h(p: &mut FixedString<8>, k: u32) -> u32 {
  var loc: FixedString<8> = FixedString::new();
  let m = if k == 0 { p } else { &mut loc };
  let v = m.as_str();
  p.clear();
  let _ = p.push_str(\"\\u{e9}\\u{e9}\");
  var n = 0u32; for c in v.chars() { n = n * 1000 + (c as u32); }
  return v.byte_len() * 1000000 + n; }",
            "`p` is changed while `v`",
        ),
        (
            "slice parameter",
            "fn h(a: &mut [u32], k: u32) -> u32 { var l = [0u32; 4]; let m = if k == 0 { a } else { &mut l[0..4] }; a[0] = 3; m[0] = 4; return a[0]; }",
            "`a` is used while `m`",
        ),
        (
            "part of a slice parameter",
            "fn h(a: &mut [u32], k: u32) -> u32 { var l = [0u32; 4]; let m = if k == 0 { &mut a[0..2] } else { &mut l[0..2] }; a[0] = 3; m[0] = 4; return a[0]; }",
            "`a` is used while `m`",
        ),
        (
            "field of a reference parameter",
            "fn h(p: &mut P, k: u32) -> u32 { var y = 0u32; let m = if k == 0 { &mut p.x } else { &mut y }; p.x = 3; *m = 4; return p.x; }",
            "`p` is used while `m`",
        ),
        (
            "match over a reference parameter",
            "fn h(p: &mut P, k: u32) -> u32 { var y = P { x: 1, y: 2 }; let m = match k { 0 => p, _ => &mut y }; p.x = 3; m.x = 4; return p.x; }",
            "`p` is used while `m`",
        ),
        (
            "view holder built from a slice parameter",
            "fn h(a: &mut [u32], k: u32) -> u32 { var l = [0u32; 4]; let s = if k == 0 { Scan { data: a, at: 0 } } else { Scan { data: &l[0..4], at: 0 } }; a[0] = 3; return s.data[s.at]; }",
            "`a` is used while `s`",
        ),
    ] {
        let src = format!("{REV}{items}\n#[entry] fn main() {{ output(0); }}");
        // `match k { 0 => … }` needs literal patterns, which v0 does not have: use an enum.
        let src = src.replace(
            "match k { 0 => p, _ => &mut y }",
            "match open_k(k) { Some(_) => p, None => &mut y }",
        );
        let src = src.replace(
            "#[entry]",
            "fn open_k(k: u32) -> Option<u32> { if k == 0 { return Some(0); } return None; }\n#[entry]",
        );
        let d = reject(&src);
        assert!(d.msg.contains(what), "{name}: {}", d.to_json());
    }
    // A shared reference parameter joined with a local, only read: accepted.
    compile(&format!(
        "{REV}fn h(p: &P, k: u32) -> u32 {{ let y = P {{ x: 1, y: 2 }}; let m = if k == 0 {{ p }} else {{ &y }}; return m.x; }}
#[entry] fn main() {{ let a = P {{ x: 5, y: 6 }}; output(h(&a, input(0))); }}"
    ))
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
}

/// Globals of #100's `data/global_loans/` programs, and calls that change them or not.
const GL: &str = "extern fn output(v: u32);
global var G: FixedVec<u32, 4> = FixedVec::new();
global var S: FixedString<8> = FixedString::new();
fn bump() { critical { G.clear(); let _ = G.push(9); } }
fn bumpr() -> u32 { critical { G.clear(); let _ = G.push(9); } return 3; }
fn setr() -> u32 { critical { S.clear(); let _ = S.push_str(\"\\u{e9}\"); } return 3; }
fn reset() { critical { S.clear(); let _ = S.push_str(\"\\u{e9}\"); } }
fn bumpb() -> u32 { let x = { critical { G.clear(); } 3u32 }; return x; }
fn quiet() -> u32 { return 1; }
fn sum(s: &[u32]) -> u32 { var t = 0u32; for x in s { t = t + x; } return t; }
fn sum2(s: &[u32], n: u32) -> u32 { return sum(s) + n; }
fn fill() { critical { let _ = G.push(1); let _ = G.push(2); let _ = G.push(3); let _ = G.push(4); let _ = S.push_str(\"abcd\"); } }
fn which(k: u32) -> Option<u32> { if k == 0 { return Some(0); } return None; }
";

/// `#[entry]` with a local `FixedVec` `L` and `FixedString` `F`, `k == 0`, and `body` inside
/// `critical`.
fn gl_main(body: &str) -> String {
    format!(
        "{GL}#[entry] fn main() {{ fill(); var L: FixedVec<u32, 4> = FixedVec::new(); let _ = L.push(5);
  var F: FixedString<8> = FixedString::new(); let _ = F.push_str(\"xy\"); let k = 0u32;
  critical {{ {body} }} }}"
    )
}

#[test]
fn joined_views_of_a_mutable_global_follow_the_global_loan_rules() {
    // #100's rules (loan roots, same-expression loans, loans to callees) see through a join.
    for (name, body) in [
        (
            "index base, clearing index",
            "output((if k == 0 { G.as_slice() } else { L.as_slice() })[bumpr()]);",
        ),
        (
            "block index base, clearing index",
            "output({ G.as_slice() }[bumpr()]);",
        ),
        (
            "let of a join held across a clearing call",
            "let v = if k == 0 { G.as_slice() } else { L.as_slice() }; bump(); output(v[3]);",
        ),
        (
            "let of a join held across a call that clears in a block value",
            "let v = if k == 0 { G.as_slice() } else { L.as_slice() }; let n = bumpb(); output(v[n]);",
        ),
        (
            "joined FixedString view held across a clearing call",
            "let v = if k == 0 { S.as_str() } else { F.as_str() }; reset(); output(v.as_bytes()[3] as u32);",
        ),
        (
            "joined FixedString view as a receiver, clearing index",
            "output((match which(k) { Some(_) => S.as_str(), None => F.as_str() }).as_bytes()[setr()] as u32);",
        ),
        (
            "joined view argument, clearing later argument",
            "output(sum2(if k == 0 { G.as_slice() } else { L.as_slice() }, bumpr()));",
        ),
    ] {
        let src = gl_main(body);
        let d = reject(&src);
        assert!(
            (d.msg.contains("`G`") || d.msg.contains("`S`"))
                && (d.msg.contains("global var` viewed here")
                    || d.msg.contains("is changed while `v` borrows it")
                    || d.msg.contains("lent to an earlier argument")),
            "{name}: {}",
            d.to_json()
        );
    }
    // The read-only variants are accepted.
    for (name, body) in [
        (
            "index base",
            "output((if k == 0 { G.as_slice() } else { L.as_slice() })[quiet()]);",
        ),
        (
            "let of a join",
            "let v = if k == 0 { G.as_slice() } else { L.as_slice() }; let n = quiet(); output(v[n] + sum(v));",
        ),
        (
            "joined FixedString view",
            "let v = if k == 0 { S.as_str() } else { F.as_str() }; output(v.byte_len() + quiet());",
        ),
        (
            "joined view argument",
            "output(sum2(if k == 0 { G.as_slice() } else { L.as_slice() }, quiet()));",
        ),
    ] {
        let m = compile(&gl_main(body)).unwrap_or_else(|d| panic!("{name}: {}", d.to_json()));
        check(&m).unwrap_or_else(|ds| panic!("{name}: {}", ds[0].to_json()));
    }
}

#[test]
fn a_discarded_arm_or_tail_value_is_an_error() {
    // RFC-0012 10.8 item 4: in statement position an arm or a block tail must be `()`.
    let pre = "enum K { A, B } pub fn f() -> u32 { return 7; } pub fn g() { }";
    for body in [
        "match k { K::A => f(), K::B => 0 } return 1;",
        "match k { K::A => f(), K::B => {} } return 1;",
        "match k { K::A => { f() } K::B => {} } return 1;",
        "if true { f() } else { 0 }; return 1;",
        "{ f() } return 1;",
    ] {
        let d = reject(&format!(
            "{pre} #[entry] fn main() -> u32 {{ let k = K::A; {body} }}"
        ));
        let j = d.to_json();
        assert!(
            j.contains("discarded_value") && j.contains("let _ ="),
            "{body}: {j}"
        );
    }
    // A unit function's tail is a statement too.
    let d = reject(&format!(
        "{pre} pub fn h() {{ f() }} #[entry] fn main() -> u32 {{ h(); return 1; }}"
    ));
    assert!(d.to_json().contains("discarded_value"), "{}", d.to_json());
    // An awaited scalar as the tail of an `async fn` that returns nothing (review of #105, s06).
    let d = reject(
        "global var out: u32 = 0;
global var tk: u32 = 0;
pub fn one(w: Waker) -> Option<u32> { tk = tk + 1; if tk % 2 == 1 { return None; } return Some(tk); }
#[tasks(1)] async fn t(k: u32) { out = 1; await one() }
#[entry] fn main() -> u32 { t::start(0, 1u32); var d = false; while !d { d = t::poll(0, Waker { slot: 0, gen: 1 }); } return out; }",
    );
    assert!(d.to_json().contains("discarded_value"), "{}", d.to_json());
    // The fixes, unit arms and diverging arms are accepted.
    assert_eq!(
        run(&format!(
            "{pre} #[entry] fn main() -> u32 {{ let k = K::B; \
             match k {{ K::A => {{ f(); }} K::B => g(), }} \
             match k {{ K::A => return 9, K::B => {{ let _ = f(); }} }} \
             if true {{ g() }} {{ g() }} 1 }}"
        )),
        1
    );
}
