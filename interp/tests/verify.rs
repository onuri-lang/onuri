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

#[test]
fn elem_addr_index_must_be_an_integer() {
    let ea = |t: &str, lit: &str| {
        main_fn(&format!(
            "    %p = stack.alloc [u32; 4]\n    %i = const {t} {lit}\n    %q = elem.addr %p, %i"
        ))
    };
    rejects(&ea("bool", "true"), "elem.addr index must be an integer");
    rejects(&ea("f32", "1.0"), "elem.addr index must be an integer");
    accepts(&ea("i8", "-1"));
    accepts(&ea("u64", "1"));
}

/// Runs `main_fn(body)`; the runtime error message, if any.
fn run_err(body: &str) -> Option<String> {
    let m = parse(&main_fn(body)).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
    vm.run_entry().err().map(|d| d.msg)
}

/// spec/ir-v0.md section 4: a negative signed index moves backwards; leaving the object is an
/// error only on access.
#[test]
fn elem_addr_signed_index_moves_backwards() {
    let at = |idx: &str, rest: &str| {
        format!(
            "    %p = stack.alloc [u32; 4]\n    %k = const u32 2\n    %mid = elem.addr %p, %k\n    %i = const {idx}\n    %q = elem.addr %mid, %i\n{rest}"
        )
    };
    let load =
        "    %x = const u32 7\n    store %q, %x\n    %v = load %q\n    call_extern @output(%v)";
    // Within the object.
    for idx in ["i32 -2", "i8 -1", "i64 -2", "i16 1"] {
        assert_eq!(run_err(&at(idx, load)), None, "{idx}");
    }
    // Leaves the object backwards (i32 -3 from slot 2) or forwards (u32 0xFFFFFFFF is never -1).
    for idx in ["i32 -3", "i64 -100", "i8 -128", "u32 0xFFFFFFFF", "i32 2"] {
        let e = run_err(&at(idx, load)).unwrap_or_else(|| panic!("{idx}: no error"));
        assert!(e.contains("out-of-bounds memory access"), "{idx}: {e}");
    }
    // The message shows the negative slot.
    let e = run_err(&at("i32 -3", load)).unwrap();
    assert!(e.contains("slot -1 of 4"), "{e}");
    // Forming an out-of-object pointer is not itself an error.
    assert_eq!(run_err(&at("i64 -100", "")), None);
}

/// spec/ir-v0.md section 2 (`rodata`): no store through a pointer derived from a `rodata`
/// global, including one that reaches a block parameter. Reads are fine, and so are stores into
/// ordinary memory through the same paths.
#[test]
fn rodata_stores_through_block_arguments() {
    let prog = |body: &str| {
        format!(
            "onuri.ir 0\nrodata @s: [u8; 3] = b\"abc\"\nglobal @g: [u8; 3] = 0\nentry\nfn @main() -> unit {{\n^entry:\n    %r = global.addr @s\n    %w = stack.alloc [u8; 3]\n    %i = const u32 1\n    %z = const u8 7\n    %c = const bool true\n{body}\n    ret\n}}\n"
        )
    };
    let what = "write to read-only data (rodata)";
    // The rodata address, or an element of it, passed on through `br`, `cond_br` and `switch`.
    rejects(
        &prog(
            "    br ^b(%r)\n^b(%p: ptr<[u8; 3], private>):\n    %e = elem.addr %p, %i\n    store %e, %z",
        ),
        what,
    );
    rejects(
        &prog(
            "    %e = elem.addr %r, %i\n    br ^b(%e)\n^b(%p: ptr<u8, private>):\n    br ^c(%p)\n^c(%q: ptr<u8, private>):\n    store %q, %z",
        ),
        what,
    );
    // A parameter fed rodata on one path and a stack buffer on the other is read-only.
    rejects(
        &prog(
            "    cond_br %c, ^b(%r), ^b(%w)\n^b(%p: ptr<[u8; 3], private>):\n    %e = elem.addr %p, %i\n    store %e, %z",
        ),
        what,
    );
    rejects(
        &prog(
            "    %e = elem.addr %r, %i\n    switch %i, ^b(%e), 2: ^b(%e)\n^b(%p: ptr<u8, private>):\n    %t = stack.alloc [u8; 3]\n    copy.bytes %p, %t, %i",
        ),
        what,
    );
    // Reading rodata through a block parameter, and writing stack or global memory the same way.
    accepts(&prog(
        "    br ^b(%r)\n^b(%p: ptr<[u8; 3], private>):\n    %e = elem.addr %p, %i\n    %v = load %e\n    %t = elem.addr %w, %i\n    store %t, %v",
    ));
    accepts(&prog(
        "    %g0 = global.addr @g\n    cond_br %c, ^b(%w), ^b(%w)\n^b(%p: ptr<[u8; 3], private>):\n    %e = elem.addr %p, %i\n    store %e, %z\n    %ge = elem.addr %g0, %i\n    store %ge, %z\n    %re = elem.addr %r, %i\n    copy.bytes %e, %re, %i",
    ));
}
