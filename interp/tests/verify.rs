//! IR verifier rules (spec/ir-v0.md section 8): hand-written IR the frontend never emits.

use onuri_interp::check::{check, verify};
use onuri_interp::host::TaskHost;
use onuri_interp::interp::Machine;
use onuri_interp::parse::parse;

fn main_fn(body: &str) -> String {
    format!(
        "onuri.ir 0\nextern fn @output(u32) -> unit\nfn @g() -> unit {{\n^entry:\n    ret\n}}\nentry\nfn @main() -> unit {{\n^entry:\n{body}\n    ret\n}}\n"
    )
}

/// The verifier, `check` and `Machine::new` all reject `src` with a message containing `what`.
fn rejects(src: &str, what: &str) {
    let m = parse(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let errs = verify(&m).expect_err(what);
    assert!(
        errs.iter()
            .any(|d| d.kind == "verify" && d.msg.contains(what)),
        "{errs:?} does not mention `{what}`"
    );
    assert!(check(&m).is_err());
    assert!(Machine::new(&m, TaskHost::new(vec![])).is_err());
}

fn accepts(src: &str) {
    let m = parse(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    verify(&m).unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn stack_alloc_only_in_entry_block() {
    rejects(
        &main_fn("    br ^b\n^b:\n    %p = stack.alloc u32"),
        "stack.alloc must be in the entry block",
    );
    accepts(&main_fn("    %p = stack.alloc u32\n    br ^b\n^b:"));
}

#[test]
fn conversions_must_change_width_the_right_way() {
    let lit = |t: &str| if t == "bool" { "true" } else { "1" };
    let conv = |src: &str, op: &str| {
        main_fn(&format!(
            "    %x = const {src} {}\n    %y = {op} %x",
            lit(src)
        ))
    };
    let bad = [
        ("u32", "trunc.u32"),
        ("u32", "trunc.i32"),
        ("u8", "trunc.u32"),
        ("u32", "zext.u32"),
        ("u32", "zext.u16"),
        ("i32", "sext.i32"),
        ("i32", "sext.u32"),
        ("i32", "sext.i16"),
        ("bool", "trunc.u8"),
    ];
    for (src, op) in bad {
        rejects(&conv(src, op), "trunc must narrow, zext/sext must widen");
    }
    let good = [
        ("u32", "trunc.u8"),
        ("i64", "trunc.u32"),
        ("u8", "zext.u32"),
        ("i8", "sext.i64"),
        ("u8", "sext.i32"),
        ("bool", "zext.u32"),
        ("bool", "sext.i8"),
        // Same-width sign reinterpretation (the frontend's `as`).
        ("u32", "zext.i32"),
        ("i64", "zext.u64"),
    ];
    for (src, op) in good {
        accepts(&conv(src, op));
    }
    // The operand type is inferred through other instructions (here a load).
    rejects(
        &main_fn("    %p = stack.alloc u16\n    %v = load %p\n    %w = trunc.u16 %v"),
        "trunc must narrow",
    );
}

#[test]
fn bounds_check_operands_share_one_integer_type() {
    let lit = |t: &str| if t == "bool" { "true" } else { "1" };
    let bc = |a: &str, b: &str| {
        main_fn(&format!(
            "    %i = const {a} {}\n    %n = const {b} {}\n    bounds.check %i, %n",
            lit(a),
            lit(b)
        ))
    };
    rejects(&bc("u32", "u64"), "same integer type");
    rejects(&bc("u32", "i32"), "same integer type");
    rejects(&bc("bool", "bool"), "same integer type");
    accepts(&bc("u32", "u32"));
}

#[test]
fn call_extern_only_to_externs() {
    rejects(&main_fn("    call_extern @g()"), "not an extern");
    rejects(&main_fn("    call_extern @nope()"), "not an extern");
    accepts(&main_fn(
        "    %x = const u32 1\n    call_extern @output(%x)",
    ));
}

#[test]
fn types_whose_size_overflows() {
    for body in [
        "    %p = heap.alloc [u64; 2305843009213693952]",
        "    %p = stack.alloc [[u8; 4294967296]; 4294967296]",
    ] {
        rejects(&main_fn(body), "size overflows 64 bits");
    }
    // Representable, however large: a run-time allocation failure, not a verify error.
    accepts(&main_fn("    %p = heap.alloc [u8; 1152921504606846976]"));
    accepts(&main_fn("    %p = heap.alloc [u64; 2305843009213693951]"));
}
