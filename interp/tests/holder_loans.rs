//! A holder that stores a `&mut` view and a shared view derived from it (ADR-0007 principle 2).
//! Before this fix, `let a = &mut arr[..]; let b = &a[0..2]; var h = H { a: a, b: b };` was
//! accepted, and a write through `h.a` was seen through `h.b`. Rust's rule (E0505/E0502): moving
//! a `&mut` loan while a loan derived from it is live is a unique access, and the loans stored
//! in one literal must not overlap each other, also when an earlier `let` holds them.

use onuri_interp::Diag;
use onuri_interp::check::check;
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

/// Rejected because `a` (a `&mut` loan) is moved while `b`, derived from it, is live.
fn moved_while_borrowed(src: &str) {
    let d = reject(src);
    assert_eq!(
        rule(&d),
        Some("move_while_borrowed"),
        "{}\n{src}",
        d.to_json()
    );
}

const H: &str = "resource struct H { a: &mut [u32], b: &[u32] }
fn f(h: &mut H) -> u32 { h.a[0] = 5; return h.b[0]; }
";

const V: &str = "resource struct H { a: &mut [Vec<u32>], b: &[Vec<u32>] }
fn g(x: &mut [Vec<u32>]) -> u32 { for i in 0u32..64 { x[0].push(i); } return 0; }
";

#[test]
fn h1_holder_built_from_separate_lets_is_rejected() {
    // Accepted before, and returned 5: `h.b` saw the write through `h.a`.
    moved_while_borrowed(&format!(
        "{H}#[entry]
fn main() -> u32 {{
  var arr: [u32; 4] = [1, 2, 3, 4];
  let a = &mut arr[0..4];
  let b = &a[0..2];
  var h = H {{ a: a, b: b }};
  return f(&mut h);
}}"
    ));
}

#[test]
fn h2_to_h4_inline_and_owner_borrows_are_rejected() {
    let h2 = "resource struct H { a: &mut [u32], b: &[u32] }
#[entry]
fn main() {
  var arr: [u32; 4] = [1, 2, 3, 4];
  let a = &mut arr[0..4];
  let h = H { a: a, b: &a[0..2] };
  h.a[0] = 5; output(h.b[0]);
}";
    let d = reject(h2);
    assert!(
        d.msg.contains("`a` is borrowed by one part of `h`"),
        "{}",
        d.msg
    );
    let h3 = format!(
        "{H}#[entry]
fn main() -> u32 {{
  var arr: [u32; 4] = [1, 2, 3, 4];
  let a = &mut arr[0..4];
  var h = H {{ a: a, b: &arr[0..2] }};
  return f(&mut h);
}}"
    );
    let d = reject(&h3);
    assert!(
        d.msg
            .contains("`arr` is used while `a` (a `&mut` borrow of it)"),
        "{}",
        d.msg
    );
    let h4 = format!(
        "{H}#[entry]
fn main() -> u32 {{
  var arr: [u32; 4] = [1, 2, 3, 4];
  let a = &mut arr[0..4];
  var h = H {{ a: a, b: &a[0..2] }};
  return f(&mut h);
}}"
    );
    let d = reject(&h4);
    assert!(
        d.msg.contains("`a` is borrowed by one part of `h`"),
        "{}",
        d.msg
    );
}

#[test]
fn u2_vec_holder_is_rejected_by_its_construction() {
    // u2: the callee's `h.b[0][g(h.a)]` is rejected by the index rule; the aliasing holder
    // built in `main` is rejected on its own (with a callee that only reads).
    let main = "#[entry]
fn main() -> u32 { var vv: Vec<Vec<u32>> = Vec::new(); vv.push(Vec::new()); vv[0].push(7);
  let a = vv.as_mut_slice(); let b = &a[0..1]; var h = H { a: a, b: b }; return f(&mut h); }";
    reject(&format!(
        "{V}fn f(h: &mut H) -> u32 {{ return h.b[0][g(h.a)]; }}\n{main}"
    ));
    moved_while_borrowed(&format!(
        "{V}fn f(h: &mut H) -> u32 {{ return h.b[0][0]; }}\n{main}"
    ));
}

#[test]
fn u3_u5_moving_a_field_out_of_a_reference_is_rejected() {
    // Rust rejects `let p = h.a;` behind `&mut H` (E0507, cannot move out of a reference).
    reject(&format!(
        "{V}fn f(h: &mut H) -> u32 {{ let p = h.a; return h.b[0][g(p)]; }}
#[entry]
fn main() -> u32 {{ return 0; }}"
    ));
    reject(&format!(
        "{V}fn f(h: &mut H) -> u32 {{ let q = h.b; let p = h.a; return q[0][g(p)]; }}
#[entry]
fn main() -> u32 {{ return 0; }}"
    ));
}

#[test]
fn u6_two_separate_slice_parameters_compile() {
    assert_eq!(
        run(&format!(
            "{V}fn f(q: &[Vec<u32>], p: &mut [Vec<u32>]) -> u32 {{ return q[0][g(p)]; }}
#[entry]
fn main() -> u32 {{ return 0; }}"
        )),
        0
    );
}

// u1, u4 and u7 use two different fields of one holder, `h.b` shared and `h.a` mutably, in
// one expression. Rust accepts them (disjoint fields), and they are sound once every holder
// is built without aliasing (the tests above). The checker still rejects them: the index rule
// and the borrow check track a holder by its name, not by field. A precision gap
// (ADR-0007 principle 3), not a soundness one.

#[test]
#[ignore = "precision: Rust accepts disjoint field loans of one holder; checked per name here"]
fn u1_disjoint_fields_in_one_index_compile() {
    run(&format!(
        "{V}fn f(h: &mut H) -> u32 {{ return h.b[0][g(h.a)]; }}
#[entry]
fn main() -> u32 {{ return 0; }}"
    ));
}

#[test]
#[ignore = "precision: Rust accepts disjoint field loans of one holder; checked per name here"]
fn u4_disjoint_field_copied_out_compiles() {
    run(&format!(
        "{V}fn f(h: &mut H) -> u32 {{ let q = h.b; return q[0][g(h.a)]; }}
#[entry]
fn main() -> u32 {{ return 0; }}"
    ));
}

#[test]
#[ignore = "precision: Rust accepts disjoint field loans of one holder; checked per name here"]
fn u7_disjoint_fields_of_a_by_value_holder_compile() {
    run(&format!(
        "{V}fn f(h: H) -> u32 {{ return h.b[0][g(h.a)]; }}
#[entry]
fn main() -> u32 {{ return 0; }}"
    ));
}

/// `main` with `arr`, `a = &mut arr[0..4]` and `b = &a[0..2]` bound, then `rest`.
fn with_ab(rest: &str) -> String {
    format!(
        "{H}fn k(h: H) -> u32 {{ return h.b[0]; }}
enum E {{ X, Y }}
fn kk(h: H) -> E {{ if h.b[0] == 1 {{ return E::X; }} return E::Y; }}
fn rd(x: &u32) -> u32 {{ return *x; }}
fn zero() -> u32 {{ return 0; }}
#[entry]
fn main() -> u32 {{
  var arr: [u32; 4] = [1, 2, 3, 4];
  let a = &mut arr[0..4];
  let b = &a[0..2];
{rest}
}}"
    )
}

#[test]
fn every_way_of_storing_the_unique_loan_beside_its_derived_loan_is_rejected() {
    for rest in [
        // Field order does not matter.
        "  var h = H { b: b, a: a };\n  return f(&mut h);",
        // A by-value holder written through directly.
        "  var h = H { a: a, b: b };\n  h.a[0] = 5;\n  return h.b[0];",
        // A holder moved into a call by value, as an argument literal.
        "  return k(H { a: a, b: b });",
        // Through another binding first.
        "  let a2 = a;\n  var h = H { a: a2, b: b };\n  return f(&mut h);",
        // A plain move to another binding, then a write through it.
        "  let c = a;\n  c[0] = 5;\n  return b[0];",
        // Two holders, each with one of the loans.
        "  var s = H { a: &mut [0u32, 0u32][0..2], b: b };\n  var m = H { a: a, b: &[7u32][0..1] };\n  m.a[0] = 5;\n  return s.b[0];",
        // `if` and `match` values.
        "  let k1: u32 = 1;\n  var h = if k1 == 1 { H { a: a, b: b } } else { H { a: a, b: b } };\n  return f(&mut h);",
        "  let e = E::X;\n  var h = match e { E::X => H { a: a, b: b }, E::Y => H { a: a, b: b } };\n  return f(&mut h);",
        // Inside a `match` arm and a `for` body.
        "  let e = E::X;\n  match e {\n    E::X => { var h = H { a: a, b: b }; return f(&mut h); }\n    E::Y => { return 0; }\n  }",
        "  var s: u32 = 0;\n  for i in 0..1 { var h = H { a: a, b: b }; s = s + f(&mut h); }\n  return s;",
        // As a `match` scrutinee and a `for` bound, which are extended to the end of the
        // statement (RFC-0012 4.5).
        "  match kk(H { a: a, b: b }) { E::X => { return 1; } E::Y => { return 0; } }",
        "  var s: u32 = 0;\n  for i in 0..k(H { a: a, b: b }) { s = s + 1; }\n  return s;",
        // Next to a temporary (#118).
        "  var h = H { a: a, b: b };\n  return f(&mut h) + rd(&zero());",
        // A field reassigned with the unique loan while the derived one is stored after it.
        "  var x: [u32; 2] = [9, 9];\n  var h = H { a: &mut x[0..2], b: &[7u32][0..1] };\n  h.a = a;\n  h.b = b;\n  return f(&mut h);",
    ] {
        moved_while_borrowed(&with_ab(rest));
    }
}

#[test]
fn a_reference_parameter_moved_beside_its_derived_loan_is_rejected() {
    moved_while_borrowed(&format!(
        "{H}fn g(a: &mut [u32]) -> u32 {{
  let b = &a[0..2];
  var h = H {{ a: a, b: b }};
  return f(&mut h);
}}
#[entry]
fn main() -> u32 {{
  var arr: [u32; 4] = [1, 2, 3, 4];
  return g(&mut arr[0..4]);
}}"
    ));
}

#[test]
fn field_reassignment_with_a_view_of_the_moved_loan_is_rejected() {
    // `h.b = &a[0..2]` after `h.a = a` (v0 never assigns over a view field).
    reject(&with_ab(
        "  var x: [u32; 2] = [9, 9];\n  var h = H { a: &mut x[0..2], b: &[7u32][0..1] };\n  h.a = a;\n  h.b = &a[0..2];\n  return f(&mut h);",
    ));
}

#[test]
fn nested_holders_are_rejected_in_v0() {
    let d = reject(
        "resource struct H { a: &mut [u32], b: &[u32] }
resource struct O { h: H }
#[entry]
fn main() -> u32 { return 0; }",
    );
    assert!(
        d.msg
            .contains("a resource that holds a view cannot be stored in another resource"),
        "{}",
        d.msg
    );
}

#[test]
fn loans_that_end_before_the_move_or_do_not_overlap_compile() {
    // `b` is last used before `a` moves.
    assert_eq!(
        run(&format!(
            "{H}#[entry]
fn main() -> u32 {{
  var arr: [u32; 4] = [1, 2, 3, 4];
  var arr2: [u32; 4] = [1, 2, 3, 4];
  let a = &mut arr[0..4];
  let b = &a[0..2];
  let x = b[0];
  var h = H {{ a: a, b: &arr2[0..1] }};
  return f(&mut h) + x;
}}"
        )),
        2
    );
    // Reading through the unique loan while a shared loan of it is live.
    assert_eq!(
        run("#[entry]
fn main() -> u32 {
  var arr: [u32; 4] = [1, 2, 3, 4];
  let a = &mut arr[0..4];
  let b = &a[0..2];
  let x = a[1];
  return b[0] + x;
}"),
        3
    );
    // Two shared loans, one derived from the other, stored together.
    assert_eq!(
        run("resource struct S { a: &[u32], b: &[u32] }
#[entry]
fn main() -> u32 {
  var arr: [u32; 4] = [1, 2, 3, 4];
  let a = &arr[0..4];
  let b = &a[0..2];
  let s = S { a: a, b: b };
  return s.a[0] + s.b[1];
}"),
        3
    );
    // A `&mut` parameter moved into a holder, with nothing derived from it live.
    assert_eq!(
        run("resource struct M { a: &mut [u32] }
fn g(a: &mut [u32]) -> u32 { var m = M { a: a }; m.a[0] = 9; return m.a[0]; }
#[entry]
fn main() -> u32 {
  var arr: [u32; 4] = [1, 2, 3, 4];
  return g(&mut arr[0..4]) + arr[0];
}"),
        18
    );
}
