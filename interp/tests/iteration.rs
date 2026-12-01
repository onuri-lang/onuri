//! RFC-0009: `for` loops, labeled `break`/`continue`, compound assignment and the
//! bounds-check elision guarantee (section 4.4), through the v0 frontend (candidate A).

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with, lower::force_bounds_checks};
use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{Machine, Outcome, Val};

/// Runs `src` and returns (result, `bounds.check`s executed).
fn run(src: &str) -> Result<(u64, u64), onuri_interp::Diag> {
    let m = compile_with(src, Candidate::A)?;
    check(&m).map_err(|e| e[0].clone())?;
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    match vm.run_entry()? {
        Outcome::Returned(Val::Int { v, .. }) => Ok((v, vm.stats.bounds_checks)),
        o => panic!("{o:?}"),
    }
}

fn ret(src: &str) -> u64 {
    run(src).unwrap_or_else(|d| panic!("{}", d.to_json())).0
}

fn checks(src: &str) -> u64 {
    run(src).unwrap_or_else(|d| panic!("{}", d.to_json())).1
}

fn err(src: &str) -> String {
    match compile_with(src, Candidate::A) {
        Ok(m) => check(&m).unwrap_err()[0].msg.clone(),
        Err(d) => d.msg,
    }
}

fn trap(src: &str) -> String {
    let d = run(src).unwrap_err();
    assert_eq!(d.kind, "trap", "{}", d.to_json());
    d.msg
}

fn main_u32(body: &str) -> String {
    format!("#[entry] fn main() -> u32 {{ {body} }}")
}

#[test]
fn ranges() {
    assert_eq!(
        ret(&main_u32(
            "var s = 0u32; for i in 0u32..10 { s += i; } return s;"
        )),
        45
    );
    assert_eq!(
        ret(&main_u32(
            "var s = 0u32; for i in 3..7u32 { s += i; } return s;"
        )),
        18
    );
    assert_eq!(
        ret(&main_u32(
            "var s = 0u32; for i in 1u32..=10 { s += i; } return s;"
        )),
        55
    );
    // Empty ranges: `a >= b` for `..`, `a > b` for `..=`.
    assert_eq!(
        ret(&main_u32(
            "var n = 0u32; for _ in 5u32..5 { n += 1; } return n;"
        )),
        0
    );
    assert_eq!(
        ret(&main_u32(
            "var n = 0u32; for _ in 6u32..5 { n += 1; } return n;"
        )),
        0
    );
    assert_eq!(
        ret(&main_u32(
            "var n = 0u32; for _ in 5u32..=5 { n += 1; } return n;"
        )),
        1
    );
    assert_eq!(
        ret(&main_u32(
            "var n = 0u32; for _ in 6u32..=5 { n += 1; } return n;"
        )),
        0
    );
    // The end is evaluated once.
    assert_eq!(
        ret(&main_u32(
            "var n = 3u32; var k = 0u32; for _ in 0u32..n { n += 1; k += 1; } return k;"
        )),
        3
    );
    // Signed ranges.
    assert_eq!(
        ret(&main_u32(
            "var s = 0i32; for i in -3..3i32 { s += i; } return (s + 100) as u32;"
        )),
        97
    );
}

#[test]
fn inclusive_range_never_overflows_at_the_upper_limit() {
    // E6: `0..=255u8` runs 256 times and stops; the counter would trap if it stepped past 255.
    assert_eq!(
        ret(&main_u32(
            "var n = 0u32; for _ in 0u8..=255 { n += 1; } return n;"
        )),
        256
    );
    assert_eq!(
        ret(&main_u32(
            "var n = 0u32; for _ in -128i8..=127 { n += 1; } return n;"
        )),
        256
    );
    assert_eq!(
        ret(&main_u32(
            "var s = 0u32; for x in 250u8..=255 { s += x as u32; } return s;"
        )),
        1515
    );
    assert_eq!(
        ret(&main_u32(
            "var n = 0u32; for x in 0xFFFFFFFEu32..=0xFFFFFFFF { n += 1; } return n;"
        )),
        2
    );
    // `continue` still steps the counter.
    assert_eq!(
        ret(&main_u32(
            "var n = 0u32; for x in 0u8..=255 { if x % 2 == 0 { continue; } n += 1; } return n;"
        )),
        128
    );
}

#[test]
fn views_bind_copies_and_mut_references() {
    let src = "
fn total(xs: &[u32]) -> u32 { var t = 0u32; for x in xs { t += x; } return t; }
fn bump(xs: &mut [u32]) { for x in xs { *x += 1; } }
#[entry] fn main() -> u32 {
    var a = [0u32; 5];
    for i in 0..a.len() { a[i] = i * 10; }
    var s = 0u32;
    for x in &a { s += x; }
    for x in &mut a { *x = *x * 2; }
    bump(&mut a[1..3]);
    for x in &a[0..2] { s += x; }
    return s * 1000 + total(&a);
}";
    // a = 0 10 20 30 40 -> s = 100; doubled 0 20 40 60 80; bumped 0 21 41 60 80; s += 0 + 21.
    assert_eq!(ret(src), 121_000 + 202);
}

#[test]
fn labeled_break_and_continue() {
    let src = main_u32(
        "var hits = 0u32;
        'rows: for r in 0u32..10 {
            'cols: for c in 0u32..10 {
                if c > r { continue 'rows; }
                if r == 6 { break 'rows; }
                if c == 3 { continue 'cols; }
                hits += 1;
            }
        }
        var k = 0u32;
        'outer: loop {
            while true { k += 1; if k == 4 { break 'outer; } continue 'outer; }
        }
        return hits * 100 + k;",
    );
    // rows 0..=5 with c in 0..=r, skipping c == 3: 1+2+3+3+4+5 = 18.
    assert_eq!(ret(&src), 1804);
}

#[test]
fn compound_assignment() {
    let src = main_u32(
        "var a = 100u32;
        a += 5; a -= 3; a *= 2; a /= 4; a %= 7;
        var b = 0xF0u32; b &= 0x3C; b |= 1; b ^= 0x11; b <<= 2; b >>= 1;
        var w = 250u8; w +%= 10; w -%= 20; w *%= 3;
        var f = true; f &= false; f |= true;
        var fl = 1.5f64; fl *= 2.0;
        return a * 1000000 + b * 1000 + (w as u32) + (f as u32) + (fl as u32);",
    );
    // a: 105, 102, 204, 51, 2. b: 0x30, 0x31, 0x20, 0x80, 0x40. w: 4, 240, 208 (wraps).
    assert_eq!(ret(&src), 2_000_000 + 64_000 + 208 + 1 + 3);
    // Overflow and zero division behave like the plain operator (E6).
    trap(&main_u32("var a = 255u8; a += 1; return a as u32;"));
    trap(&main_u32("var a = 0u32; a -= 1; return a;"));
    trap(&main_u32("var a = 5u32; let z = 0u32; a /= z; return a;"));
    trap(&main_u32(
        "var a = [1u32; 2]; a[1] *= 0xFFFFFFFF; a[1] *= 2; return a[1];",
    ));
    // Fields, elements and references.
    let src = "struct P { x: u32, y: u32 }
fn add(p: &mut u32, v: u32) { *p += v; }
#[entry] fn main() -> u32 {
    var p = P { x: 1, y: 2 };
    p.y += 40;
    var a = [1u32; 3];
    a[2] <<= 3u32;
    var n = 0u32;
    add(&mut n, 7u32);
    return p.y * 100 + a[2] + n;
}";
    assert_eq!(ret(src), 4200 + 8 + 7);
}

#[test]
fn compound_assignment_evaluates_the_place_once() {
    let src = "global var calls: u32 = 0;
fn next() -> u32 { calls += 1; return calls - 1; }
#[entry] fn main() -> u32 {
    var a = [10u32; 4];
    a[next()] += 5;
    a[next()] *= 3;
    var r = 0u32;
    critical { r = calls; }
    return a[0] * 10000 + a[1] * 10 + r;
}";
    let (v, n) = run(src).unwrap();
    assert_eq!(v, 150_000 + 300 + 2);
    // One check per indexed place, plus the three reads in `return`.
    assert_eq!(n, 4);
}

#[test]
fn compound_assignment_is_rejected_where_it_would_mislead() {
    let e = err("global flag: Atomic<u32> = 0;
#[entry] fn main() { flag += 1; }");
    assert!(e.contains("atomic") && e.contains("load()"), "{e}");
    let e = err("#[entry] fn main() { let r = unsafe { Volatile<u32>::at(0x40020000) }; r += 1; }");
    assert!(e.contains("volatile") && e.contains("write(v)"), "{e}");
    // E8: on a global shared with a handler, `+=` is a read and a write.
    let src = "#[cap(no_heap)] extern fn wfi();
global var count: u32 = 0;
#[cap(no_heap)] #[handler(interrupt(1))]
fn tick() { let c = count; }
#[cap(no_heap)] #[entry]
fn main() { loop { wfi(); count += 1; } }";
    assert!(err(src).contains("(E8)"), "{}", err(src));
    let fixed = src
        .replace("count += 1;", "critical { count += 1; }")
        .replace("let c = count;", "critical { let c = count; }");
    check(&compile_with(&fixed, Candidate::A).unwrap()).unwrap();
    // A statement, not an expression; a `let` cannot be changed.
    assert!(
        err(&main_u32(
            "var a = 1u32; var b = 2u32; a = b += 1; return a;"
        ))
        .contains("expected `;`")
    );
    assert!(err(&main_u32("let a = 1u32; a += 1; return a;")).contains("var"));
    assert!(err(&main_u32("let a = [1u32; 2]; a[0] += 1; return a[0];")).contains("cannot assign"));
    assert!(err(&main_u32("var a = 1u32; a += 1u8; return a;")).contains("expected"));
}

#[test]
fn for_rejections() {
    let e = err(&main_u32(
        "var a = [1u32; 3]; var s = 0u32; for x in a { s += x; } return s;",
    ));
    assert!(e.contains("not_iterable"), "{e}");
    assert!(err(&main_u32("for x in 5u32 { } return 0;")).contains("not_iterable"));
    assert!(err(&main_u32("for i in 0u8..10u32 { } return 0;")).contains("expected"));
    assert!(err(&main_u32("for b in true..false { } return 0;")).contains("integers"));
    // The binding is a fresh `let` each iteration.
    assert!(err(&main_u32("for i in 0u32..3 { i = 5; } return 0;")).contains("var"));
    assert!(
        err(&main_u32(
            "let a = [1u32; 3]; for x in &mut a { } return 0;"
        ))
        .contains("mutably")
    );
    assert!(
        err(&main_u32(
            "var a = [1u32; 3]; for x in &a { *x = 1; } return 0;"
        ))
        .contains("*")
    );
    // Labels.
    assert!(err(&main_u32("for i in 0u32..3 { break 'nope; } return 0;")).contains("'nope"));
    assert!(
        err(&main_u32(
            "'a: for i in 0u32..3 { 'a: loop { break; } } return 0;"
        ))
        .contains("already")
    );
    assert!(err(&main_u32("'a: { } return 0;")).contains("followed by a loop"));
    assert!(err(&main_u32("break 'a; return 0;")).contains("'a"));
    // Candidate B has no references, so no view loops.
    let b = compile_with(
        "fn f(xs: [u32]) -> u32 { var s = 0u32; for x in xs { s = s + x; } return s; }
#[entry] fn main() -> u32 { var a = [1u32; 2]; return f(a); }",
        Candidate::B,
    )
    .unwrap_err();
    assert!(b.msg.contains("candidate A"), "{}", b.msg);
}

#[test]
fn the_loop_holds_its_borrow_for_the_whole_loop() {
    // RFC-0009 4.3, candidate A rule.
    let e = err(&main_u32(
        "var v = [1u32; 3]; for t in &v { v[0] = t; } return 0;",
    ));
    assert!(e.contains("`v` is borrowed") && e.contains("change"), "{e}");
    let e = err(&main_u32(
        "var v = [1u32; 3]; for t in &mut v { let n = v[0]; } return 0;",
    ));
    assert!(e.contains("`v` is borrowed with `&mut`"), "{e}");
    let e = err(&main_u32(
        "var v = [1u32; 3]; let w = &mut v; for t in &w[0..2] { v[1] = 2; } return 0;",
    ));
    assert!(e.contains("borrow"), "{e}");
    // A loop over `&v` blocks a live `&mut` of it, as any use would.
    let e = err(&main_u32(
        "var v = [1u32; 3]; let w = &mut v; for t in &v { } w[0] = 1; return 0;",
    ));
    assert!(e.contains("still in use"), "{e}");
    // Reading in a shared loop and indexing by range are allowed.
    assert_eq!(
        ret(&main_u32(
            "var v = [2u32; 3]; var s = 0u32; for t in &v { s += t * v[0]; } return s;"
        )),
        12
    );
    assert_eq!(
        ret(&main_u32(
            "var v = [2u32; 3]; for i in 0..v.len() { v[i] += i; } return v[2];"
        )),
        4
    );
}

#[test]
fn kernels_may_not_loop_over_mut_views() {
    let e = compile_with(
        "#[cap(gpu)] #[handler(kernel)]
fn k(buf: &mut [f32]) { for x in &mut buf { *x = 1.0; } }
#[entry] fn main() { }",
        Candidate::A,
    )
    .unwrap_err();
    assert!(e.msg.contains("kernel"), "{}", e.msg);
}

// Bounds-check elision (RFC-0009 4.4), measured with the interpreter's check counter.

#[test]
fn guaranteed_forms_emit_no_bounds_check() {
    // Form 1: a view or array iterated directly.
    assert_eq!(
        checks(&main_u32(
            "var a = [3u32; 8]; var s = 0u32; for x in &a { s += x; } return s;"
        )),
        0
    );
    assert_eq!(
        checks(&main_u32(
            "var a = [3u32; 8]; for x in &mut a { *x += 1; } return 0;"
        )),
        0
    );
    let view = "fn f(xs: &[u32]) -> u32 { var s = 0u32; for x in xs { s += x; } return s; }
#[entry] fn main() -> u32 { var a = [3u32; 8]; return f(&a); }";
    assert_eq!(checks(view), 0);
    // Form 2: `for i in a..xs.len()` indexing `xs[i]`, for arrays and views.
    let arr =
        "var a = [3u32; 8]; var s = 0u32; for i in 2..a.len() { a[i] += 1; s += a[i]; } return s;";
    assert_eq!(ret(&main_u32(arr)), 24);
    assert_eq!(checks(&main_u32(arr)), 0);
    let view =
        "fn f(xs: &[u32]) -> u32 { var s = 0u32; for i in 0..xs.len() { s += xs[i]; } return s; }
#[entry] fn main() -> u32 { var a = [3u32; 8]; return f(&a); }";
    assert_eq!(checks(view), 0);
    // A projection still checks its own ends once (not per element).
    assert_eq!(
        checks(&main_u32(
            "var a = [3u32; 8]; var s = 0u32; for x in &a[1..7] { s += x; } return s;"
        )),
        2
    );
}

#[test]
fn other_indexes_keep_their_checks() {
    // `xs[i + 1]`, a range end that is not `xs.len()`, `..=`, another array, a shadowed name.
    for body in [
        "for i in 0..a.len() - 1 { s += a[i + 1]; }",
        "for i in 0u32..8 { s += a[i]; }",
        "for i in 0..=a.len() - 1 { s += a[i]; }",
        "for i in 0..a.len() { s += b[i]; }",
        "for i in 0..a.len() { let a = [1u32; 9]; s += a[i]; }",
        "for i in 0..a.len() { let j = i; s += a[j]; let i = 0u32; s += a[i]; }",
    ] {
        let src = main_u32(&format!(
            "var a = [3u32; 8]; var b = [1u32; 8]; var s = 0u32; {body} return s;"
        ));
        assert!(checks(&src) > 0, "{body}");
    }
    // `let j = i` is the same value, so it stays elided; the shadowing `i` does not.
    let src = main_u32(
        "var a = [3u32; 8]; var s = 0u32; for i in 0..a.len() { let j = i; s += a[j]; let i = 0u32; s += a[i]; } return s;",
    );
    assert_eq!(checks(&src), 8);
}

#[test]
fn forcing_checks_back_in_restores_them() {
    let src = main_u32(
        "var a = [3u32; 8]; var s = 0u32; for x in &a { s += x; } for i in 0..a.len() { s += a[i]; } return s;",
    );
    assert_eq!(checks(&src), 0);
    force_bounds_checks(true);
    let forced = checks(&src);
    force_bounds_checks(false);
    assert_eq!(forced, 16);
}

/// Soundness of the elision (RFC-0009 4.4, server condition): seeded programs run with elision
/// and with every elided check forced back in must agree, and no forced check may fail.
#[test]
fn elision_agrees_with_forced_checks_on_seeded_programs() {
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % n
    };
    for _ in 0..60 {
        let n = 1 + next(12);
        let (lo, hi) = {
            let a = next(n + 1);
            (a, a + next(n - a + 1))
        };
        let (lo2, hi2) = {
            let a = next(n + 1);
            (a, a + next(n - a + 1))
        };
        let (m, c, k, from) = (next(1000), next(1 << 30), next(7), next(n + 2));
        let src = format!(
            "fn sum(xs: &[u32]) -> u32 {{
    var s = 0u32;
    for x in xs {{ s +%= x *% {k}; }}
    for i in 0..xs.len() {{ s +%= xs[i] ^ i; }}
    return s;
}}
fn bump(xs: &mut [u32]) {{ for x in xs {{ *x +%= 1; }} }}
#[entry] fn main() -> u32 {{
    var a = [0u32; {n}];
    for i in 0..a.len() {{ a[i] = i *% {m} +% {c}; }}
    bump(&mut a[{lo}..{hi}]);
    var t = sum(&a[{lo2}..{hi2}]);
    for x in &a {{ t +%= x; }}
    for i in {from}..a.len() {{ t +%= a[i] *% i; }}
    'o: for i in 0..a.len() {{ for x in &a[0..i] {{ if x == t {{ break 'o; }} t ^= x; }} }}
    return t;
}}"
        );
        let (v, elided) = run(&src).unwrap_or_else(|d| panic!("{src}\n{}", d.to_json()));
        force_bounds_checks(true);
        let forced = run(&src);
        force_bounds_checks(false);
        let (fv, all) =
            forced.unwrap_or_else(|d| panic!("forced check failed: {src}\n{}", d.to_json()));
        assert_eq!(v, fv, "{src}");
        assert!(all > elided || n == 0, "{src}");
    }
}

#[test]
fn non_copyable_elements_bind_as_references() {
    // Struct elements are borrowed places (RFC-0009 4.2): fields read through `&`, written
    // through `&mut`.
    let src = "struct P { x: u32, y: u32 }
fn sum(ps: &[P]) -> u32 { var s = 0u32; for p in ps { s += p.x * p.y; let q = p; s += q.x; } return s; }
fn bump(ps: &mut [P]) { for p in ps { p.x += 1; } }
#[entry] fn main() -> u32 { return 0; }";
    compile_with(src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    // A resource element is lent, never moved out or copied.
    // (`let d = c;` binds another reference, so `d` cannot be moved either.)
    for body in ["take(c);", "let d = c; take(d);"] {
        let src = format!(
            "resource struct C {{ id: u32 }}
fn take(c: C) {{ }}
fn f(xs: &[C]) -> u32 {{ var s = 0u32; for c in xs {{ s += c.id; {body} }} return s; }}
#[entry] fn main() {{ }}"
        );
        let e = err(&src);
        assert!(e.contains("lent") || e.contains("move"), "{body}: {e}");
    }
    let ok = "resource struct C { id: u32 }
fn peek(c: &C) -> u32 { return c.id; }
fn f(xs: &[C]) -> u32 { var s = 0u32; for c in xs { s += c.id + peek(c); } return s; }
#[entry] fn main() { }";
    compile_with(ok, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
}

#[test]
fn volatile_var_compound_assignment_names_the_methods() {
    let e = err("#[entry] fn main() { var r = unsafe { Volatile<u32>::at(0x40020000) }; r += 1; }");
    assert!(e.contains("volatile") && e.contains("write(v)"), "{e}");
}

#[test]
fn labeled_break_may_follow_a_move_between_the_loops() {
    let src = "resource struct C { id: u32 }
fn take(c: C) { }
#[entry] fn main() -> u32 {
    var n = 0u32;
    'o: loop { let b = C { id: 1 }; loop { n += 1; take(b); break 'o; } }
    return n;
}";
    assert_eq!(ret(src), 1);
    // Still rejected: leaving only the inner loop after the move, or moving from outside both.
    assert!(err(&src.replace("break 'o;", "break;")).contains("moved inside a loop"));
    let outside = "resource struct C { id: u32 }
fn take(c: C) { }
#[entry] fn main() { let b = C { id: 1 }; 'o: loop { loop { take(b); break 'o; } } }";
    assert!(err(outside).contains("moved inside a loop"));
    let cont = "resource struct C { id: u32 }
fn take(c: C) { }
#[entry] fn main() { 'o: for i in 0u32..3 { let b = C { id: i }; loop { take(b); continue 'o; } } }";
    compile_with(cont, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
}
