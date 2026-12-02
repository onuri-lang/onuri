//! RFC-0004 data types in the v0 frontend (candidate A): plain `struct`, `enum`, built-in
//! `Option`/`Result`, `match` and `if let`.

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{Machine, Outcome, Val};

const PRELUDE: &str = "
global var log: u32 = 0;
global var drops: u32 = 0;
#[drop(close)] resource struct Conn { id: u32 }
fn close(c: Conn) { log = log * 10 + c.id; drops = drops + 1; }
fn peek(c: &Conn) -> u32 { return c.id; }
fn take(c: Conn) { }
enum Shape { Dot, Circle(u32), Rect(u32, u32) }
enum Tree { Leaf(u32), Pair(Shape, Shape) }
struct Point { x: u32, y: u32 }
struct Tagged { at: Point, shape: Shape }
struct Owner { c: Conn, n: u32 }
struct Holder { o: Option<Conn> }
fn area(s: Shape) -> u32 {
    match s {
        Shape::Dot => { return 0; }
        Shape::Circle(r) => { return 3 * r * r; }
        Shape::Rect(w, h) => { return w * h; }
    }
}
fn div(a: u32, b: u32) -> Result<u32, u8> {
    if b == 0 { return Err(1u8); }
    return Ok(a / b);
}
fn find(xs: &[u32], v: u32) -> Option<u32> {
    var i = 0u32;
    while i < xs.len() { if xs[i] == v { return Some(i); } i = i + 1; }
    return None;
}
fn g(r: &Conn, o: Option<Conn>) -> u32 { return r.id; }
fn gm(r: &mut Conn, o: Option<Conn>) -> u32 { return r.id; }
fn go(r: &Conn, o: Owner) -> u32 { return r.id; }
fn gc(r: &Conn, c: Conn) -> u32 { return r.id; }
fn rg(o: Option<Conn>, r: &Conn) -> u32 { return r.id; }
fn pass(c: Conn) -> Conn { return c; }
fn open(id: u32) -> Option<Conn> {
    if id == 0 { return None; }
    return Some(Conn { id: id });
}
";

fn src(body: &str) -> String {
    format!("{PRELUDE} #[entry] fn main() -> u32 {{ {body} }}")
}

fn run(body: &str) -> u64 {
    let m = compile_with(&src(body), Candidate::A).unwrap();
    check(&m).unwrap();
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    match vm.run_entry().unwrap() {
        Outcome::Returned(Val::Int { v, .. }) => v,
        o => panic!("{o:?}"),
    }
}

fn reject(body: &str) -> String {
    compile_with(&src(body), Candidate::A).unwrap_err().msg
}

#[test]
fn construction_and_match_on_every_variant() {
    assert_eq!(run("return area(Shape::Dot);"), 0);
    assert_eq!(run("return area(Shape::Circle(2));"), 12);
    assert_eq!(run("let s = Shape::Rect(3, 4); return area(s);"), 12);
    // Shape is copyable: passing it copies, so `s` is still usable.
    assert_eq!(
        run("let s = Shape::Rect(3, 4); let a = area(s); return a + area(s);"),
        24
    );
}

#[test]
fn nested_enums_and_nested_patterns() {
    let body = "
        let t = Tree::Pair(Shape::Circle(1), Shape::Rect(2, 5));
        var r = 0u32;
        match t {
            Tree::Leaf(n) => { r = n; }
            Tree::Pair(Shape::Circle(a), Shape::Rect(w, h)) => { r = a * 100 + w * h; }
            Tree::Pair(_, _) => { r = 7; }
        }
        return r;";
    assert_eq!(run(body), 110);
    let body = "
        let t = Tree::Pair(Shape::Dot, Shape::Dot);
        match &t {
            Tree::Pair(Shape::Circle(a), _) => { return *a; }
            Tree::Pair(Shape::Dot, Shape::Dot) => { return 42; }
            _ => { return 9; }
        }";
    assert_eq!(run(body), 42);
}

#[test]
fn option_and_result_in_function_returns() {
    let body = "
        var total = 0u32;
        match div(10, 2) { Ok(q) => { total = q; } Err(e) => { total = 100 + e as u32; } }
        match div(1, 0) { Ok(q) => { total = total + q; } Err(e) => { total = total + 10 * (e as u32); } }
        return total;";
    assert_eq!(run(body), 15);
    let body = "
        var b = [0u32; 4]; b[2] = 9;
        if let Some(i) = find(&b, 9) { return i; } else { return 99; }";
    assert_eq!(run(body), 2);
    let body = "
        let b = [0u32; 4];
        let r: Option<u32> = find(&b, 9);
        if let Some(i) = r { return i; }
        return 99;";
    assert_eq!(run(body), 99);
    let body =
        "let r: Result<u32, u8> = Err(3u8); if let Err(e) = r { return e as u32; } return 0;";
    assert_eq!(run(body), 3);
}

#[test]
fn structs_hold_enums_and_copy() {
    let body = "
        var t = Tagged { at: Point { x: 1, y: 2 }, shape: Shape::Circle(3) };
        var u = t;
        u.at.x = 50;
        u.shape = Shape::Rect(2, 2);
        let s = t.shape;
        return t.at.x * 1000 + u.at.x * 10 + area(s) + area(u.shape);";
    // t is unchanged by changes to its copy u.
    assert_eq!(run(body), 1000 + 500 + 27 + 4);
    // Assignment builds the new value first, so it may read the old one.
    let body = "var p = Point { x: 1, y: 2 }; p = Point { x: p.y, y: p.x }; return p.x * 10 + p.y;";
    assert_eq!(run(body), 21);
}

#[test]
fn non_copy_structs_move_and_drop_once() {
    let body = "
        { let o = Owner { c: Conn { id: 4 }, n: 1 }; let p = o; }
        return drops * 10 + log;";
    assert_eq!(run(body), 14);
    let err = reject("let o = Owner { c: Conn { id: 4 }, n: 1 }; let p = o; return o.n;");
    assert!(err.contains("`o` was moved"), "{err}");
}

#[test]
fn option_of_resource_drops_only_some() {
    let body = "{ let a = open(5); let b = open(0); } return drops * 10 + log;";
    assert_eq!(run(body), 15);
    // A consumed value: the payload moves into the binding, which is dropped at the arm end.
    let body = "
        let a = open(6);
        match a { Some(c) => { log = log + peek(&c); } None => { } }
        return drops * 100 + log;";
    assert_eq!(run(body), 100 + 66);
    // Moving the binding on: dropped exactly once, by `close`.
    let body = "let a = open(7); if let Some(c) = a { close(c); } return drops;";
    assert_eq!(run(body), 1);
    // `_` takes the whole consumed value and drops it.
    let body = "let a = open(8); match a { None => { } _ => { } } return drops;";
    assert_eq!(run(body), 1);
}

#[test]
fn borrowing_payloads_by_reference() {
    let body = "
        var s = Shape::Circle(2);
        match &mut s { Shape::Circle(r) => { *r = *r + 3; } _ => { } }
        match &s { Shape::Circle(r) => { return *r; } _ => { return 0; } }";
    assert_eq!(run(body), 5);
    // Borrowing a resource payload does not move it; it is dropped with the owner (log 3, then 33).
    let body = "
        { let a = open(3); if let Some(c) = &a { log = peek(c); } let k = 1u32; }
        return drops * 100 + log;";
    assert_eq!(run(body), 133);
}

#[test]
fn rejects_non_exhaustive_match() {
    let err = reject(
        "let s = Shape::Dot; match s { Shape::Dot => { } Shape::Circle(_) => { } } return 0;",
    );
    assert!(err.contains("`Shape::Rect(_, _)` is not covered"), "{err}");
    let err = reject("let r = div(1, 1); match r { Ok(_) => { } } return 0;");
    assert!(err.contains("`Err(_)` is not covered"), "{err}");
    let err = reject(
        "let t = Tree::Leaf(1); match t { Tree::Leaf(_) => { } Tree::Pair(Shape::Dot, _) => { } Tree::Pair(Shape::Circle(_), _) => { } } return 0;",
    );
    assert!(err.contains("`Tree::Pair(Shape::Rect(_, _), _)`"), "{err}");
}

#[test]
fn rejects_use_after_move_of_a_payload() {
    let err = reject("let a = open(1); if let Some(c) = a { close(c); peek(&c); } return 0;");
    assert!(err.contains("`c` was moved"), "{err}");
    let err =
        reject("let a = open(1); if let Some(c) = a { close(c); } match &a { _ => { } } return 0;");
    assert!(err.contains("`a` was moved"), "{err}");
    let err = reject("let a = open(1); match a { Some(_) => { } None => { } } return 0;");
    assert!(err.contains("not copyable"), "{err}");
    let err = reject(
        "let c = Conn { id: 1 }; let s = Shape::Dot; match s { Shape::Dot => { take(c); } _ => { } } return 0;",
    );
    assert!(err.contains("only some arms"), "{err}");
}

#[test]
fn rejects_mutable_borrow_of_scrutinee_while_payload_borrowed() {
    let err = reject(
        "var s = Shape::Circle(1); match &mut s { Shape::Circle(r) => { let q = &mut s; *r = 2; } _ => { } } return 0;",
    );
    assert!(err.contains("`s` is used while `r`"), "{err}");
    let err = reject(
        "var s = Shape::Circle(1); match &s { Shape::Circle(r) => { s = Shape::Dot; let k = *r; } _ => { } } return 0;",
    );
    assert!(err.contains("`s` is changed while `r` borrows it"), "{err}");
    // Once the payload borrow is no longer used, the scrutinee is free again.
    assert_eq!(
        run(
            "var s = Shape::Circle(1); match &mut s { Shape::Circle(r) => { *r = 2; s = Shape::Dot; } _ => { } } return area(s);"
        ),
        0
    );
}

#[test]
fn rejects_wrong_arity_and_unknown_variants() {
    let err = reject("let s = Shape::Rect(1); return 0;");
    assert!(
        err.contains("`Shape::Rect` takes 2 value(s), got 1"),
        "{err}"
    );
    let err = reject("let s = Shape::Dot; match s { Shape::Rect(w) => { } _ => { } } return 0;");
    assert!(err.contains("has 2 value(s), the pattern has 1"), "{err}");
    let err = reject("let s = Shape::Square(1); return 0;");
    assert!(err.contains("`Shape` has no variant `Square`"), "{err}");
    let err = reject("let s = Shape::Dot; match s { Shape::Square => { } _ => { } } return 0;");
    assert!(err.contains("no variant `Square`"), "{err}");
    let err = reject("let s = Shape::Dot; match s { Some(x) => { } _ => { } } return 0;");
    assert!(err.contains("expected Shape, found `Some`"), "{err}");
    let err = reject("let x = None; return 0;");
    assert!(err.contains("write the type of `x`"), "{err}");
}

#[test]
fn candidates_b_and_c_reject_the_new_forms() {
    for cand in [Candidate::B, Candidate::C] {
        let e = compile_with("struct P { x: u32 } #[entry] fn main() {}", cand).unwrap_err();
        assert!(e.msg.contains("candidate A only"), "{}", e.msg);
        let e = compile_with("fn f(x: Option<u32>) {} #[entry] fn main() {}", cand).unwrap_err();
        assert!(e.msg.contains("candidate A only"), "{}", e.msg);
    }
}

#[test]
fn a_temporary_argument_cannot_move_what_another_argument_lends() {
    for call in [
        "g(&c, Some(c))",
        "gm(&mut c, Some(c))",
        "go(&c, Owner { c: c, n: 1 })",
        "gc(&c, pass(c))",
    ] {
        let err = reject(&format!("var c = Conn {{ id: 7 }}; return {call};"));
        assert!(
            err.contains("`c` is borrowed with `&mut` or moved"),
            "{call}: {err}"
        );
    }
    let err = reject("let c = Conn { id: 7 }; return rg(Some(c), &c);");
    assert!(err.contains("`c` was moved"), "{err}");
    // Moving into a temporary with nothing else borrowing is fine.
    assert_eq!(
        run("let c = Conn { id: 7 }; let d = Conn { id: 2 }; return g(&d, Some(c));"),
        2
    );
}

#[test]
fn shared_payload_borrow_copied_to_another_name_is_still_shared() {
    let err = reject(
        "var s = Shape::Circle(1); match &s { Shape::Circle(r) => { let q = r; s = Shape::Dot; let k = *q; } _ => { } } return 0;",
    );
    assert!(err.contains("`s` is changed while `q` borrows it"), "{err}");
}

#[test]
fn rejects_duplicate_bindings_and_unreachable_arms() {
    let err = reject("let s = Shape::Dot; match s { Shape::Rect(w, w) => { } _ => { } } return 0;");
    assert!(err.contains("`w` is bound twice"), "{err}");
    let err = reject("let s = Shape::Dot; match s { _ => { } Shape::Dot => { } } return 0;");
    assert!(err.contains("unreachable"), "{err}");
    let err = reject(
        "let t = Tree::Leaf(1); match t { Tree::Pair(_, _) => { } Tree::Leaf(_) => { } Tree::Pair(Shape::Dot, _) => { } } return 0;",
    );
    assert!(err.contains("unreachable"), "{err}");
}

#[test]
fn assigning_over_a_field_that_needs_a_drop_names_the_rule() {
    let err = reject("var h = Holder { o: None }; h.o = None; return 0;");
    assert!(err.contains("needs a drop"), "{err}");
    // Plain fields of a movable struct are still assignable.
    assert_eq!(
        run("var o = Owner { c: Conn { id: 1 }, n: 1 }; o.n = 5; return o.n;"),
        5
    );
}

#[test]
fn option_of_plain_data_is_plain_data_with_is_some_and_is_none() {
    // `Option<Point>` is copyable: `o` stays usable after a copy and a push.
    assert_eq!(
        run("var o: Option<Point> = None;
             var r = 0u32;
             if o.is_none() { r = 1; }
             o = Some(Point { x: 3, y: 4 });
             let c = o;
             var v: Vec<Option<Point>> = Vec::new();
             v.push(o);
             v.push(None);
             if o.is_some() && c.is_some() { r = r * 10 + 2; }
             if v[0].is_some() && v[1].is_none() { r = r * 10 + 3; }
             let xs = [1u32; 2];
             if find(&xs, 1).is_some() { r = r * 10 + 4; }
             match c { Some(p) => { r = r * 10 + p.x; } None => { } }
             return r;"),
        12343
    );
    // On an `Option` of a resource, the tests read the tag and consume nothing.
    assert_eq!(
        run("let c: Option<Conn> = Some(Conn { id: 7 });
             let h = Holder { o: None };
             var r = 0u32;
             if c.is_some() && h.o.is_none() { r = 1; }
             match c { Some(x) => { r = r * 10 + x.id; } None => { } }
             return r * 100 + log;"),
        1707
    );
    // A movable call result would be dropped by the test: bind it first.
    let e = reject("if open(1).is_some() { return 1; } return 0;");
    assert!(e.contains("bind it with `let` first"), "{e}");
    // Other methods name the way to read the value; plain data is not called a resource.
    let e = reject("let o: Option<u32> = None; if o.unwrap() == 0 { return 1; } return 0;");
    assert!(
        e.contains("`Option<u32>` has no method `unwrap()`") && e.contains("is_none()"),
        "{e}"
    );
    let e = reject("let p = Point { x: 1, y: 2 }; return p.sum();");
    assert!(
        e.contains("`Point` has no method `sum()`: read its fields"),
        "{e}"
    );
    let e = reject("let o: Option<u32> = None; if o == o { return 1; } return 0;");
    assert!(e.contains("plain data") && !e.contains("resource"), "{e}");
}

#[test]
fn match_on_a_plain_element_or_field_copies_it() {
    // `match v[i]`: a copy, so the arm may grow or clear `v`.
    assert_eq!(
        run("var v: Vec<Shape> = Vec::new();
             v.push(Shape::Rect(2, 3));
             v.push(Shape::Circle(1));
             var r = 0u32;
             var i = 0u32;
             while i < v.len() {
                 match v[i] {
                     Shape::Rect(w, h) => { v.push(Shape::Dot); r = r * 10 + w * h; }
                     Shape::Circle(c) => { v.clear(); r = r * 10 + c; }
                     Shape::Dot => { r = r * 10 + 9; }
                 }
                 i += 1;
             }
             return r;"),
        61
    );
    // Through a field of an element.
    assert_eq!(
        run("var v: Vec<Tagged> = Vec::new();
             v.push(Tagged { at: Point { x: 1, y: 2 }, shape: Shape::Circle(5) });
             var r = 0u32;
             match v[0].shape { Shape::Circle(c) => { v.clear(); r = c; } _ => { } }
             return r + v.len();"),
        5
    );
    // A movable element is not copied: the message names the fix (RFC-0007 section 11).
    let e = reject(
        "var v: Vec<Option<Conn>> = Vec::new();
         v.push(Some(Conn { id: 1 }));
         match v[0] { Some(c) => { take(c); } None => { } }
         return 0;",
    );
    assert!(
        e.contains("let x = v.remove(i);") && e.contains("RFC-0007 section 11"),
        "{e}"
    );
    // `match &v[i]` would be a view into growable storage, which stage 1 rejects.
    let e = reject(
        "var v: Vec<Option<Conn>> = Vec::new();
         v.push(Some(Conn { id: 1 }));
         match &v[0] { Some(c) => { } None => { } }
         return 0;",
    );
    assert!(e.contains("RFC-0007 section 11"), "{e}");
}

#[test]
fn is_some_gives_a_bool_that_borrows_nothing() {
    // The place may change after the test: `b` is a copy of the tag comparison.
    assert_eq!(
        run(
            "var o: Option<u32> = Some(1); let b = o.is_none(); o = None;
             if b { return 1; } return 2;"
        ),
        2
    );
    assert_eq!(
        run(
            "var v: Vec<Option<u32>> = Vec::new(); v.push(None); let b = v[0].is_none(); v.clear();
             if b { return 1; } return 2;"
        ),
        1
    );
    let s = format!(
        "{PRELUDE}
        fn u(o: &mut Option<u32>) -> bool {{ let b = o.is_none(); *o = None; return b; }}
        fn w(o: &mut Option<u32>) -> bool {{ let b = (*o).is_some(); *o = None; return b; }}
        struct S {{ o: Option<u32> }}
        #[entry] fn main() -> u32 {{
            var o: Option<u32> = Some(1);
            var r = 0u32;
            if !u(&mut o) {{ r = 1; }}
            if !w(&mut o) {{ r = r * 10 + 2; }}
            var s = S {{ o: Some(1) }};
            let b = s.o.is_none();
            s.o = None;
            if !b {{ r = r * 10 + 3; }}
            return r;
        }}"
    );
    let m = compile_with(&s, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    check(&m).unwrap();
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    assert!(matches!(
        vm.run_entry().unwrap(),
        Outcome::Returned(Val::Int { v: 123, .. })
    ));
}
