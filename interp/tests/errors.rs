//! RFC-0005 error handling in the v0 frontend (candidate A): postfix `?`, `#[from]` conversion,
//! the S4 must-use rule (`unused_result`), `#[must_use]` externs, `Err` from `#[entry]` and the
//! `trap` code operand.

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{Machine, Outcome, Val};

const PRELUDE: &str = "
global var log: u32 = 0;
#[drop(close)] resource struct Conn { id: u32 }
fn close(c: Conn) { log = log * 10 + c.id; }
enum IoError { Closed, Short(u32) }
enum LexError { Unterminated(u32), BadByte(u32, u8) }
enum ParseError { #[from] Lex(LexError), Unexpected(u32) }
enum DriverError { #[from] Parse(ParseError), #[from] Io(IoError) }
struct Token { kind: u32, at: u32 }
fn f(x: u32) -> Result<u32, IoError> {
    if x == 0 { return Err(IoError::Short(7)); }
    return Ok(x * 2);
}
fn lex(at: u32) -> Result<Token, LexError> {
    if at == 1 { return Err(LexError::BadByte(1, 9u8)); }
    if at == 2 { return Err(LexError::Unterminated(2)); }
    return Ok(Token { kind: 5, at: at });
}
fn parse(at: u32) -> Result<u32, ParseError> {
    let c = Conn { id: 3 };
    let t = lex(at)?;
    if t.at > 100 { return Err(ParseError::Unexpected(t.at)); }
    return Ok(t.kind * 100 + t.at);
}
fn drive(at: u32, x: u32) -> Result<u32, DriverError> {
    let a = parse(at)?;
    let b = f(x)?;
    return Ok(a + b);
}
fn same(x: u32) -> Result<u32, IoError> {
    let v = f(x)?;
    return Ok(v + 1);
}
fn code(r: Result<u32, DriverError>) -> u32 {
    match r {
        Ok(v) => { return v; }
        Err(DriverError::Parse(ParseError::Lex(LexError::BadByte(a, b)))) => { return 9000 + a * 10 + b as u32; }
        Err(DriverError::Parse(ParseError::Lex(LexError::Unterminated(a)))) => { return 8000 + a; }
        Err(DriverError::Parse(ParseError::Unexpected(a))) => { return 7000 + a; }
        Err(DriverError::Io(IoError::Short(n))) => { return 6000 + n; }
        Err(DriverError::Io(IoError::Closed)) => { return 5000; }
    }
}
";

fn src(body: &str) -> String {
    format!("{PRELUDE} #[entry] fn main() -> u32 {{ {body} }}")
}

fn run_src(s: &str) -> Result<u64, onuri_interp::Diag> {
    let m = compile_with(s, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    check(&m).unwrap();
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    vm.run_entry().map(|o| match o {
        Outcome::Returned(Val::Int { v, .. }) => v,
        o => panic!("{o:?}"),
    })
}

fn run(body: &str) -> u64 {
    run_src(&src(body)).unwrap()
}

fn reject_src(s: &str) -> onuri_interp::Diag {
    compile_with(s, Candidate::A).unwrap_err()
}

fn reject(body: &str) -> onuri_interp::Diag {
    reject_src(&src(body))
}

fn compiles(body: &str) {
    compile_with(&src(body), Candidate::A).unwrap_or_else(|d| panic!("{body}: {}", d.to_json()));
}

#[test]
fn question_mark_propagates_and_converts_through_from() {
    // Ok path: Ok payloads flow on (a struct payload, then a scalar).
    assert_eq!(run("return code(drive(4, 3));"), 504 + 6);
    // Err from two layers down: LexError -> ParseError::Lex -> DriverError::Parse.
    assert_eq!(run("return code(drive(1, 3));"), 9000 + 10 + 9);
    assert_eq!(run("return code(drive(2, 3));"), 8002);
    assert_eq!(run("return code(drive(200, 3));"), 7200);
    // IoError -> DriverError::Io through the second `#[from]`.
    assert_eq!(run("return code(drive(4, 0));"), 6007);
    // Same error type: no conversion.
    let body = "match same(0) { Ok(v) => { return v; } Err(IoError::Short(n)) => { return 100 + n; } Err(IoError::Closed) => { return 1; } }";
    assert_eq!(run(body), 107);
    assert_eq!(
        run("match same(5) { Ok(v) => { return v; } Err(_) => { return 0; } }"),
        11
    );
}

#[test]
fn question_mark_drops_like_return() {
    // `parse` holds a Conn: dropped once on the Ok path and once on the early Err return.
    assert_eq!(run("let a = code(drive(4, 3)); return log;"), 3);
    assert_eq!(run("let a = code(drive(1, 3)); return log;"), 3);
    assert_eq!(
        run("let a = code(drive(1, 3)); let b = code(drive(4, 3)); return log;"),
        33
    );
}

#[test]
fn question_mark_on_a_bound_name_and_a_discarded_ok() {
    let s = format!(
        "{PRELUDE}
        fn g(x: u32) -> Result<u32, IoError> {{ let r = f(x); let v = r?; return Ok(v + 1); }}
        fn check(x: u32) -> Result<u32, IoError> {{ if x == 0 {{ return Err(IoError::Closed); }} return Ok(1); }}
        fn h(x: u32) -> Result<u32, IoError> {{ let _ = check(x)?; return Ok(x); }}
        #[entry] fn main() -> u32 {{
            var t = 0u32;
            match g(2) {{ Ok(v) => {{ t = v; }} Err(_) => {{ t = 99; }} }}
            match h(0) {{ Ok(v) => {{ t = t * 10 + v; }} Err(_) => {{ t = t * 10 + 7; }} }}
            match h(3) {{ Ok(v) => {{ t = t * 10 + v; }} Err(_) => {{ t = t * 10 + 8; }} }}
            return t;
        }}"
    );
    assert_eq!(run_src(&s).unwrap(), 573);
}

/// The S4 conformance test of RFC-0005 section 4.4 (ADR-0003 server condition).
#[test]
fn s4_conformance_unused_result_is_a_compile_error() {
    let d = reject("f(1); return 0;");
    assert_eq!(d.kind, "unused_result", "{}", d.to_json());
    assert!(d.to_json().contains("\"fix\""), "{}", d.to_json());
    compiles("let _ = f(1); return 0;");
    compiles("match f(1) { Ok(v) => { return v; } Err(_) => { return 0; } }");
    // `f()?` needs a function that returns Result.
    let s = format!(
        "{PRELUDE} fn p() -> Result<u32, IoError> {{ f(1)?; return Ok(1); }} #[entry] fn main() -> u32 {{ let _ = p(); return 0; }}"
    );
    compile_with(&s, Candidate::A).unwrap();
    let s = format!(
        "{PRELUDE} fn p() -> Result<u32, IoError> {{ f(1); return Ok(1); }} #[entry] fn main() -> u32 {{ let _ = p(); return 0; }}"
    );
    assert_eq!(reject_src(&s).kind, "unused_result");
}

/// The same S4 cases inside a host-invoked callback body. The v0 frontend has no C-ABI callback
/// tables yet (spec/ir-v0.md section 7), so an interrupt handler stands in for one.
#[test]
fn s4_conformance_inside_a_callback() {
    let cb = |body: &str| {
        format!(
            "{PRELUDE} #[handler(interrupt(3))] fn on_event() {{ {body} }} #[entry] fn main() -> u32 {{ return 0; }}"
        )
    };
    assert_eq!(reject_src(&cb("f(1);")).kind, "unused_result");
    assert_eq!(reject_src(&cb("let r = f(1);")).kind, "unused_result");
    for ok in [
        "let _ = f(1);",
        "match f(1) { Ok(v) => { log = v; } Err(_) => { } }",
    ] {
        compile_with(&cb(ok), Candidate::A).unwrap_or_else(|d| panic!("{ok}: {}", d.to_json()));
    }
}

#[test]
fn unused_result_bindings() {
    // Bound and never used.
    let d = reject("let r = f(1); return 0;");
    assert_eq!(d.kind, "unused_result");
    assert!(d.msg.contains("`r`"), "{}", d.msg);
    // Used on one path only.
    let d =
        reject("let r = f(1); if log == 0 { match r { Ok(_) => { } Err(_) => { } } } return 0;");
    assert_eq!(d.kind, "unused_result");
    compiles(
        "let r = f(1); if log == 0 { match r { Ok(_) => { } Err(_) => { } } } else { let _ = r; } return 0;",
    );
    // An early return drops it unused (where a resource would be dropped implicitly).
    assert_eq!(
        reject("let r = f(1); if log == 0 { return 1; } let _ = r; return 0;").kind,
        "unused_result"
    );
    // Used only inside a loop body, which may run zero times.
    assert_eq!(
        reject("let r = f(1); while log > 5 { let _ = r; } return 0;").kind,
        "unused_result"
    );
    // Overwritten while unused; and once used, the new value must be used too.
    assert_eq!(
        reject("var r = f(1); r = f(2); let _ = r; return 0;").kind,
        "unused_result"
    );
    assert_eq!(
        reject("var r = f(1); let _ = r; r = f(2); return 0;").kind,
        "unused_result"
    );
    compiles("var r = f(1); let _ = r; r = f(2); let _ = r; return 0;");
    // Moved or copied on: the new name carries the obligation.
    assert_eq!(
        reject("let r = f(1); let s = r; return 0;").kind,
        "unused_result"
    );
    compiles("let r = f(1); let s = r; let _ = s; return 0;");
    // Returned, passed, or propagated: used.
    let s = format!(
        "{PRELUDE} fn pick(r: Result<u32, IoError>) -> u32 {{ let _ = r; return 1; }}
        fn ret() -> Result<u32, IoError> {{ let r = f(1); return r; }}
        #[entry] fn main() -> u32 {{ let r = f(1); let _ = ret(); return pick(r); }}"
    );
    compile_with(&s, Candidate::A).unwrap();
}

#[test]
fn a_struct_holding_a_result_must_be_used() {
    let s = |body: &str| {
        format!(
            "{PRELUDE} struct Held {{ r: Result<u32, IoError>, n: u32 }} #[entry] fn main() -> u32 {{ {body} }}"
        )
    };
    assert_eq!(
        reject_src(&s("let h = Held { r: f(1), n: 2 }; return 0;")).kind,
        "unused_result"
    );
    let body = "let h = Held { r: f(4), n: 2 }; match h.r { Ok(v) => { return v; } Err(_) => { return 0; } }";
    assert_eq!(run_src(&s(body)).unwrap(), 8);
    // A must-use payload taken out by `match` must be used in turn.
    let s2 = format!(
        "{PRELUDE} fn nest() -> Result<Result<u32, IoError>, u8> {{ return Ok(f(1)); }}
        #[entry] fn main() -> u32 {{ match nest() {{ Ok(inner) => {{ }} Err(_) => {{ }} }} return 0; }}"
    );
    assert_eq!(reject_src(&s2).kind, "unused_result");
}

#[test]
fn must_use_externs() {
    let s = |body: &str| {
        format!(
            "#[must_use] extern fn net_accept() -> i32;
            extern fn net_close(c: i32);
            #[entry] fn main() {{ {body} }}"
        )
    };
    assert_eq!(reject_src(&s("net_accept();")).kind, "unused_result");
    assert_eq!(
        reject_src(&s("let c = net_accept();")).kind,
        "unused_result"
    );
    assert_eq!(
        reject_src(&s("var c = net_accept(); c = net_accept(); net_close(c);")).kind,
        "unused_result"
    );
    for ok in [
        "let c = net_accept(); net_close(c);",
        "let _ = net_accept();",
        "net_close(net_accept());",
        "let c = net_accept(); if c < 0 { return; } net_close(c);",
    ] {
        compile_with(&s(ok), Candidate::A).unwrap_or_else(|d| panic!("{ok}: {}", d.to_json()));
    }
    // Without the marker, an extern result may be ignored (the marker is the S4 opt-in).
    compile_with(
        "extern fn net_accept() -> i32; #[entry] fn main() { net_accept(); }",
        Candidate::A,
    )
    .unwrap();
    let d = reject_src("#[must_use] fn g() {} #[entry] fn main() {}");
    assert!(d.msg.contains("belongs on an `extern fn`"), "{}", d.msg);
}

#[test]
fn rejects_question_mark_where_it_does_not_fit() {
    // The function does not return Result.
    let d = reject("let v = f(1)?; return v;");
    assert!(d.msg.contains("must return `Result<_, _>`"), "{}", d.msg);
    // `?` on Option is deferred (RFC-0005 section 9, item 3).
    let s = format!(
        "{PRELUDE} fn o() -> Option<u32> {{ return None; }}
        fn p() -> Option<u32> {{ let v = o()?; return Some(v); }} #[entry] fn main() -> u32 {{ return 0; }}"
    );
    assert!(reject_src(&s).msg.contains("`?` on `Option` is not in v0"));
    // `?` on something that is not a Result.
    let s = format!(
        "{PRELUDE} fn p() -> Result<u32, IoError> {{ let x = 3u32; let v = x?; return Ok(v); }} #[entry] fn main() -> u32 {{ return 0; }}"
    );
    assert!(reject_src(&s).msg.contains("`?` takes a name"));
    let s = format!(
        "{PRELUDE} fn p() -> Result<u32, IoError> {{ let v = code(f(1))?; return Ok(v); }} #[entry] fn main() -> u32 {{ return 0; }}"
    );
    assert!(
        reject_src(&s)
            .msg
            .contains("`?` needs a `Result`, found u32")
    );
    // Not inside `critical`.
    let s = format!(
        "{PRELUDE} fn p() -> Result<u32, IoError> {{ critical {{ let v = f(1)?; }} return Ok(1); }} #[entry] fn main() -> u32 {{ return 0; }}"
    );
    assert!(reject_src(&s).msg.contains("`critical`"));
}

#[test]
fn rejects_missing_and_ambiguous_from() {
    // No `#[from]` variant takes IoError, and no chains: DriverError -> ParseError is not one.
    let s = format!(
        "{PRELUDE} fn p() -> Result<u32, ParseError> {{ let v = f(1)?; return Ok(v); }} #[entry] fn main() -> u32 {{ return 0; }}"
    );
    let d = reject_src(&s);
    assert!(d.msg.contains("add a `#[from]` variant"), "{}", d.msg);
    let s = format!(
        "{PRELUDE} fn p() -> Result<u32, DriverError> {{ let t = lex(0)?; return Ok(t.at); }} #[entry] fn main() -> u32 {{ return 0; }}"
    );
    assert!(
        reject_src(&s)
            .msg
            .contains("cannot convert LexError to DriverError")
    );
    // A plain error type converts nothing.
    let s = format!(
        "{PRELUDE} fn p() -> Result<u32, u8> {{ let v = f(1)?; return Ok(v); }} #[entry] fn main() -> u32 {{ return 0; }}"
    );
    assert!(reject_src(&s).msg.contains("cannot convert IoError to u8"));
    // Two `#[from]` variants for one type.
    let d = reject_src(
        "enum A { X } enum B { #[from] P(A), #[from] Q(A) } #[entry] fn main() -> u32 { return 0; }",
    );
    assert!(d.msg.contains("ambiguous `#[from]`"), "{}", d.msg);
    let d = reject_src(
        "enum A { X } enum B { #[from] P(A, u32) } #[entry] fn main() -> u32 { return 0; }",
    );
    assert!(d.msg.contains("exactly one payload"), "{}", d.msg);
    let d = reject_src("enum B { #[drop] P } #[entry] fn main() -> u32 { return 0; }");
    assert!(d.msg.contains("only variant attribute"), "{}", d.msg);
}

#[test]
fn err_from_entry_traps_with_the_entry_code() {
    // Hosted (`panic=abort`: non-zero exit) and `no_heap` (`panic=halt`): the same trap.
    for cap in ["", "#![cap(no_heap)]"] {
        let s = |x: u32| {
            format!(
                "{cap} {PRELUDE} #[entry] fn main() -> Result<u32, IoError> {{ let v = f({x})?; return Ok(v + 1); }}"
            )
        };
        assert_eq!(run_src(&s(4)).unwrap(), 9);
        let d = run_src(&s(0)).unwrap_err();
        assert_eq!(d.kind, "trap");
        assert!(d.to_json().contains("\"code\": \"1\""), "{}", d.to_json());
    }
    // Handlers still cannot return a Result.
    let d = reject_src(
        "enum E { A } #[handler(interrupt(1))] fn h() -> Result<u32, E> { return Ok(1); } #[entry] fn main() {}",
    );
    assert!(d.msg.contains("cannot return resources"), "{}", d.msg);
}

#[test]
fn ir_trap_code_operand() {
    let src = "onuri.ir 0\nentry\nfn @main() -> unit {\n^entry:\n    trap 42\n}\n";
    let m = onuri_interp::parse::parse(src).unwrap();
    let d = Machine::new(&m, EmbeddedHost::new(0))
        .unwrap()
        .run_entry()
        .unwrap_err();
    assert_eq!((d.kind, d.msg.as_str()), ("trap", "trap"));
    assert!(d.to_json().contains("\"code\": \"42\""), "{}", d.to_json());
    // A plain `trap` has no code.
    let m = onuri_interp::parse::parse(&src.replace("trap 42", "trap")).unwrap();
    let d = Machine::new(&m, EmbeddedHost::new(0))
        .unwrap()
        .run_entry()
        .unwrap_err();
    assert!(!d.to_json().contains("code"), "{}", d.to_json());
    for bad in ["trap -1", "trap x", "trap 4294967296"] {
        assert!(
            onuri_interp::parse::parse(&src.replace("trap 42", bad)).is_err(),
            "{bad}"
        );
    }
}

/// Review of PR #62: the leak, S4 holes and trap code 0.
const REVIEW: &str = "
#[drop(close)] resource struct Conn { id: u32 }
global var log: u32 = 0;
fn close(c: Conn) { log = log + 1; }
enum IoError { Closed }
struct Pair { a: u32, r: Result<u32, IoError> }
struct Box2 { c: Conn, v: u32 }
fn f(x: u32) -> Result<u32, IoError> { if x == 0 { return Err(IoError::Closed); } return Ok(x); }
fn take(c: Conn, v: u32) -> u32 { return v; }
fn peek(r: &Result<u32, IoError>) -> u32 { return 1; }
";

fn review(items: &str) -> Result<onuri_interp::ir::Module, onuri_interp::Diag> {
    compile_with(
        &format!("{REVIEW} {items} #[entry] fn main() -> u32 {{ return 0; }}"),
        Candidate::A,
    )
}

#[test]
fn question_mark_after_a_move_in_the_same_statement_is_rejected() {
    for body in [
        "let c = Conn { id: 1 }; return Ok(take(c, f(0)?));",
        "let c = Conn { id: 1 }; let v = take(c, f(0)?); return Ok(v);",
        "let c = Conn { id: 1 }; let b = Box2 { c: c, v: f(0)? }; return Ok(b.v);",
    ] {
        let d = review(&format!("fn g() -> Result<u32, IoError> {{ {body} }}")).unwrap_err();
        assert!(
            d.msg.contains("cannot follow the move of `c`"),
            "{body}: {}",
            d.msg
        );
    }
    // `?` first, then the move: fine, and `c` is dropped on the Err path.
    let s = format!(
        "{REVIEW} fn g(x: u32) -> Result<u32, IoError> {{ let c = Conn {{ id: 1 }}; let v = f(x)?; return Ok(take(c, v)); }}
        #[entry] fn main() -> u32 {{ let _ = g(0); let _ = g(2); return log; }}"
    );
    assert_eq!(run_src(&s).unwrap(), 2);
}

#[test]
fn reading_a_plain_field_or_borrowing_does_not_use_a_result() {
    for body in [
        "let p = Pair { a: 1, r: f(0) }; return p.a;",
        "var p = Pair { a: 1, r: f(0) }; p.a = 2; return 0;",
        "let r = f(0); return peek(&r);",
    ] {
        let d = review(&format!("fn g() -> u32 {{ {body} }}")).unwrap_err();
        assert_eq!(d.kind, "unused_result", "{body}: {}", d.msg);
    }
    for body in [
        "let p = Pair { a: 1, r: f(0) }; match p.r { Ok(v) => { return v; } Err(_) => { return 0; } }",
        "let r = f(0); match &r { Ok(v) => { return *v; } Err(_) => { return 0; } }",
    ] {
        review(&format!("fn g() -> u32 {{ {body} }}"))
            .unwrap_or_else(|d| panic!("{body}: {}", d.to_json()));
    }
    // Assigning over a Result part would drop the old value unused.
    let d = review(
        "fn g() -> u32 { var p = Pair { a: 1, r: f(0) }; p.r = f(1); let _ = p; return 0; }",
    )
    .unwrap_err();
    assert!(
        d.msg.contains("cannot assign over a `Result` part"),
        "{}",
        d.msg
    );
}

#[test]
fn by_value_result_parameters_must_be_used() {
    let d = review("fn g(r: Result<u32, IoError>) { }").unwrap_err();
    assert_eq!(d.kind, "unused_result");
    assert!(d.msg.contains("`r`"), "{}", d.msg);
    review("fn g(r: Result<u32, IoError>) -> u32 { match r { Ok(v) => { return v; } Err(_) => { return 0; } } }")
        .unwrap();
    // A reference parameter is lent, not owned: no obligation.
    review("fn g(r: &Result<u32, IoError>) { }").unwrap();
}

#[test]
fn copying_a_must_use_extern_result_carries_the_obligation() {
    let s = |body: &str| {
        format!(
            "#[must_use] extern fn net_accept() -> i32; extern fn net_close(c: i32); #[entry] fn main() {{ {body} }}"
        )
    };
    for bad in [
        "let c = net_accept(); let d = c;",
        "let c = net_accept(); var d = 0i32; d = c;",
    ] {
        assert_eq!(reject_src(&s(bad)).kind, "unused_result", "{bad}");
    }
    compile_with(
        &s("let c = net_accept(); let d = c; net_close(d);"),
        Candidate::A,
    )
    .unwrap();
    compile_with(
        &s("let c = net_accept(); var d = 0i32; d = c; net_close(d);"),
        Candidate::A,
    )
    .unwrap();
}

#[test]
fn trap_code_zero_means_no_code() {
    let src = "onuri.ir 0\nentry\nfn @main() -> unit {\n^entry:\n    trap 0\n}\n";
    let m = onuri_interp::parse::parse(src).unwrap();
    let d = Machine::new(&m, EmbeddedHost::new(0))
        .unwrap()
        .run_entry()
        .unwrap_err();
    assert!(!d.to_json().contains("code"), "{}", d.to_json());
}

#[test]
fn question_mark_inside_a_labeled_for() {
    // `?` leaves two nested `for` loops and drops what the function holds, once per early return.
    let s = format!(
        "{PRELUDE}
        fn scan(n: u32, bad: u32) -> Result<u32, IoError> {{
            let c = Conn {{ id: 4 }};
            var sum = 0u32;
            'rows: for i in 0..n {{
                for j in 0..n {{
                    if j > i {{ continue 'rows; }}
                    let k = i * n + j;
                    let ok = k != bad;
                    let v = f(if_ok(ok, k))?;
                    sum += v;
                }}
            }}
            return Ok(sum);
        }}
        fn if_ok(ok: bool, k: u32) -> u32 {{ if ok {{ return k + 1; }} return 0; }}
        #[entry] fn main() -> u32 {{
            var t = 0u32;
            match scan(3, 99) {{ Ok(v) => {{ t = v; }} Err(_) => {{ t = 1000; }} }}
            match scan(3, 4) {{ Ok(v) => {{ t = t * 10000 + v; }} Err(_) => {{ t = t * 10000 + 7; }} }}
            return t * 100 + log;
        }}"
    );
    // scan(3, 99): k in {0, 3, 4, 6, 7, 8}, v = 2(k+1) summed = 2 * 34 = 68; scan(3, 4) fails.
    assert_eq!(run_src(&s).unwrap(), (68 * 10000 + 7) * 100 + 44);
    // `+=` on a Result place is a type error.
    let d = reject("var r = f(1); r += f(2); return 0;");
    assert_eq!(d.kind, "type", "{}", d.to_json());
}

#[test]
fn unit_payloads_build_match_and_propagate() {
    // `Ok(())` builds a `Result<(), E>`; `?` on one is a statement; `()` is a pattern.
    let s = format!(
        "{PRELUDE}
        fn need(x: u32) -> Result<(), IoError> {{
            if x == 0 {{ return Err(IoError::Short(x)); }}
            return Ok(());
        }}
        fn both(a: u32, b: u32) -> Result<(), IoError> {{
            need(a)?;
            need(b)?;
            return Ok(());
        }}
        fn odd(x: u32) -> Result<u32, ()> {{
            if x % 2 == 0 {{ return Err(()); }}
            return Ok(x);
        }}
        #[entry] fn main() -> u32 {{
            var t = 0u32;
            match both(1, 2) {{ Ok(()) => {{ t = 1; }} Err(_) => {{ t = 2; }} }}
            match both(1, 0) {{ Ok(_) => {{ t = t * 10 + 1; }} Err(IoError::Short(n)) => {{ t = t * 10 + 3 + n; }} Err(_) => {{ }} }}
            match odd(4) {{ Ok(v) => {{ t = t * 10 + v; }} Err(()) => {{ t = t * 10 + 5; }} }}
            let r: Result<(), IoError> = Ok(());
            match r {{ Ok(u) => {{ t = t * 10 + 6; }} Err(_) => {{ }} }}
            return t;
        }}"
    );
    assert_eq!(run_src(&s).unwrap(), 1356);
    // `#[entry] fn main() -> Result<(), E>`: `Ok(())` returns, `Err` traps with code 1.
    let entry = |x: u32| {
        format!(
            "{PRELUDE}
            fn need(x: u32) -> Result<(), IoError> {{
                if x == 0 {{ return Err(IoError::Closed); }}
                return Ok(());
            }}
            #[entry] fn main() -> Result<(), IoError> {{ need({x})?; return Ok(()); }}"
        )
    };
    let m = compile_with(&entry(1), Candidate::A).unwrap();
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    assert!(matches!(vm.run_entry(), Ok(Outcome::Returned(_))));
    let m = compile_with(&entry(0), Candidate::A).unwrap();
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    assert_eq!(vm.run_entry().unwrap_err().kind, "trap");
}

#[test]
fn unit_is_only_a_unit_payload() {
    let with =
        |f: &str, body: &str| format!("{PRELUDE} {f} #[entry] fn main() -> u32 {{ {body} }}");
    // Not a value of its own (no unit bindings or arguments in v0).
    let d = reject_src(&with("", "let u = (); return 0;"));
    assert!(
        d.msg.contains("`()` is only a payload") && d.msg.contains("Ok(())"),
        "{}",
        d.to_json()
    );
    // `()` for a payload that is not `()`.
    let d = reject_src(&with("", "let o: Option<u32> = Some(()); return 0;"));
    assert!(
        d.msg.contains("expected u32, found `()`"),
        "{}",
        d.to_json()
    );
    // A `()` payload takes `()`, not some other value.
    let d = reject_src(&with(
        "fn h() -> Result<(), u8> { return Ok(1); }",
        "match h() { Ok(_) => { } Err(_) => { } } return 0;",
    ));
    assert!(d.msg.contains("write `Ok(())`"), "{}", d.to_json());
    // `()` as a pattern only stands for a `()` payload.
    let d = reject_src(&with(
        "",
        "match f(1) { Ok(()) => { } Err(_) => { } } return 0;",
    ));
    assert!(
        d.msg.contains("expected u32, found `()`"),
        "{}",
        d.to_json()
    );
}

#[test]
fn unit_payloads_live_in_task_state() {
    // A `Result<(), u32>` (ours, and `FixedVec::push`'s) held across an `await`: the task's
    // pool global has a zero-sized `()` slot, which starts as nothing.
    let s = "
        global var out: u32 = 0;
        fn chk(x: u32) -> Result<(), u32> { if x == 5 { return Err(9); } return Ok(()); }
        fn one(w: Waker) -> Option<u32> { return Some(1); }
        #[tasks(1)] async fn t(k: u32) {
            let r = chk(k);
            var v: FixedVec<u32, 1> = FixedVec::new();
            let y = await one();
            match r { Ok(()) => { out = 1; } Err(e) => { out = e; } }
            match v.push(k) { Ok(()) => { out = out * 10 + 2; } Err(_) => { } }
            let z = await one();
            match v.push(k) { Ok(_) => { } Err(x) => { out = out * 10 + x; } }
        }
        #[entry] fn main() -> u32 {
            t::start(0, K);
            var done = false;
            while !done { done = t::poll(0, Waker { slot: 0, gen: 1 }); }
            return out;
        }";
    assert_eq!(run_src(&s.replace('K', "3")).unwrap(), 123);
    assert_eq!(run_src(&s.replace('K', "5")).unwrap(), 925);
}

#[test]
fn unit_fields_and_parameters_are_rejected_at_the_declaration() {
    for (src, what) in [
        (
            "struct S { a: (), b: u32 } #[entry] fn main() -> u32 { return 0; }",
            "field `a`",
        ),
        (
            "resource struct S { a: (), b: u32 } #[entry] fn main() -> u32 { return 0; }",
            "field `a`",
        ),
        (
            "fn g(u: ()) { } #[entry] fn main() -> u32 { return 0; }",
            "parameter `u`",
        ),
        (
            "fn g(u: &()) { } #[entry] fn main() -> u32 { return 0; }",
            "parameter `u`",
        ),
    ] {
        let d = reject_src(src);
        assert!(
            d.msg.contains(what) && d.msg.contains("`()` carries no value"),
            "{}",
            d.to_json()
        );
    }
    // A `Result<(), E>` field is fine: `()` is its payload.
    let s = format!(
        "{PRELUDE} struct S {{ a: Result<(), u32>, b: u32 }}
        fn mk() -> Result<(), u32> {{ return Ok(()); }}
        #[entry] fn main() -> u32 {{ let s = S {{ a: mk(), b: 1 }}; match s.a {{ Ok(()) => {{ return s.b; }} Err(_) => {{ return 0; }} }} }}"
    );
    assert_eq!(run_src(&s).unwrap(), 1);
}
