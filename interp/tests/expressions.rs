//! RFC-0012 item 3 (ADR-0012 step 3): `if` and `match` as expressions, block values, the type
//! join, views and view holders joined from branches, and diverging expressions after a move
//! (M1). Conformance programs of RFC-0012 section 7 (item 3, M1, M2, pass 3 F2).

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};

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
