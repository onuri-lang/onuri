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

/// The entry block runs once per call, so its `stack.alloc`s make one object each per call: no
/// branch may go back to it (a loop through `^entry` would make a second object on the
/// interpreter, and reuse the first in a backend's fixed frame).
#[test]
fn no_branch_to_the_entry_block() {
    rejects(
        &main_fn("    %p = stack.alloc u32\n    br ^b\n^b:\n    br ^entry\n^c:"),
        "branches to the entry block",
    );
    rejects(
        &main_fn("    %t = const bool true\n    cond_br %t, ^b, ^entry\n^b:"),
        "branches to the entry block",
    );
    rejects(
        &main_fn("    %k = const u32 1\n    switch %k, ^b, 1: ^entry\n^b:"),
        "branches to the entry block",
    );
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

/// A module whose `@f(%p: u32) -> u32` has the given body (blocks and terminators included).
fn whole_fn(body: &str) -> String {
    format!(
        "onuri.ir 0\nextern fn @output(u32) -> unit\nfn @f(%p: u32) -> u32 {{\n{body}\n}}\nentry\nfn @main() -> unit {{\n^entry:\n    %x = const u32 1\n    %r = call @f(%x)\n    ret\n}}\n"
    )
}

const NOT_DOMINATED: &str = "does not dominate";

/// SSA dominance: a loop back-edge carries values through block parameters.
#[test]
fn ssa_loop_back_edge() {
    let lp = |exit_use: &str| {
        whole_fn(&format!(
            "^entry:\n    %z = const u32 0\n    br ^loop(%z)\n^loop(%i: u32):\n    %done = eq %i, %p\n    cond_br %done, ^end, ^body\n^body:\n    %one = const u32 1\n    %n = add.wrap %i, %one\n    br ^loop(%n)\n^end:\n    ret {exit_use}"
        ))
    };
    // The loop header's parameter, a function parameter and an entry value are visible at the exit.
    accepts(&lp("%i"));
    accepts(&lp("%p"));
    accepts(&lp("%z"));
    // `%n` is defined in the loop body, which does not dominate the exit.
    rejects(&lp("%n"), NOT_DOMINATED);
    // The header uses the body's value directly instead of through the back-edge argument.
    rejects(
        &whole_fn(
            "^entry:\n    %z = const u32 0\n    br ^loop(%z)\n^loop(%i: u32):\n    %done = eq %n, %p\n    cond_br %done, ^end, ^body\n^body:\n    %one = const u32 1\n    %n = add.wrap %i, %one\n    br ^loop(%n)\n^end:\n    ret %i",
        ),
        NOT_DOMINATED,
    );
}

/// SSA dominance in a diamond: values from one arm are invisible at the join and in the other
/// arm; values from the block before the split are visible everywhere below it.
#[test]
fn ssa_diamond() {
    let diamond = |left: &str, join: &str| {
        whole_fn(&format!(
            "^entry:\n    %z = const u32 0\n    %c = eq %p, %z\n    cond_br %c, ^l, ^r\n^l:\n    %a = add.wrap %p, %z\n    br ^j({left})\n^r:\n    %b = add.wrap %p, %p\n    br ^j(%b)\n^j(%v: u32):\n    ret {join}"
        ))
    };
    accepts(&diamond("%a", "%v"));
    accepts(&diamond("%z", "%z"));
    // A use in a non-dominated branch: `%b` belongs to the other arm.
    rejects(&diamond("%b", "%v"), NOT_DOMINATED);
    // Neither arm dominates the join.
    rejects(&diamond("%a", "%a"), NOT_DOMINATED);
    rejects(&diamond("%a", "%b"), NOT_DOMINATED);
    // `switch` edges count too.
    let sw = |join: &str| {
        whole_fn(&format!(
            "^entry:\n    switch %p, ^d, 1: ^one\n^one:\n    %k = const u32 7\n    br ^j\n^d:\n    br ^j\n^j:\n    ret {join}"
        ))
    };
    accepts(&sw("%p"));
    rejects(&sw("%k"), NOT_DOMINATED);
}

#[test]
fn ssa_use_before_definition_and_undefined() {
    rejects(
        &main_fn("    %y = add.wrap %x, %x\n    %x = const u32 1"),
        "`%x` is used before its definition",
    );
    // An instruction cannot use its own result.
    rejects(
        &main_fn("    %x = const u32 1\n    %y = add.wrap %y, %x"),
        "used before its definition",
    );
    rejects(
        &main_fn("    call_extern @output(%nope)"),
        "undefined value `%nope`",
    );
    // Terminator operands are uses too.
    rejects(&whole_fn("^entry:\n    ret %nope"), "undefined value");
}

#[test]
fn ssa_values_are_defined_once() {
    rejects(
        &main_fn("    %x = const u32 1\n    %x = const u32 2"),
        "`%x` is defined more than once",
    );
    // The entry block may restate the function's parameters (spec section 2's example).
    accepts(&whole_fn("^entry(%p: u32):\n    ret %p"));
    // A block parameter may not reuse a function parameter's name.
    rejects(
        &whole_fn("^entry:\n    br ^b(%p)\n^b(%p: u32):\n    ret %p"),
        "`%p` is defined more than once",
    );
    // Nor may two blocks define the same value.
    rejects(
        &whole_fn(
            "^entry:\n    %x = const u32 1\n    br ^b\n^b:\n    %x = const u32 2\n    ret %x",
        ),
        "more than once",
    );
}

/// Unreachable blocks never run: their uses only have to name a value of the function, but a
/// definition there dominates nothing reachable.
#[test]
fn ssa_unreachable_blocks() {
    let f = |dead_use: &str, live_use: &str| {
        whole_fn(&format!(
            "^entry:\n    %a = const u32 1\n    br ^live\n^dead:\n    %d = add.wrap {dead_use}, %a\n    br ^live\n^live:\n    ret {live_use}"
        ))
    };
    accepts(&f("%a", "%a"));
    // Its own result, but in a block that never runs.
    accepts(&f("%d", "%a"));
    rejects(&f("%nope", "%a"), "undefined value");
    rejects(&f("%a", "%d"), NOT_DOMINATED);
}

const ENTRY_PARAMS: &str =
    "the entry block's parameters must be absent or exactly the function's parameters";

/// The entry block's parameters are absent or exactly the function's: same names, types, order.
#[test]
fn ssa_entry_block_restates_params_exactly() {
    let two = |entry: &str| {
        format!(
            "onuri.ir 0\nfn @f(%p: u32, %q: u32) -> u32 {{\n^entry{entry}:\n    ret %p\n}}\nentry\nfn @main() -> unit {{\n^entry:\n    %x = const u32 1\n    %r = call @f(%x, %x)\n    ret\n}}\n"
        )
    };
    accepts(&two(""));
    accepts(&two("(%p: u32, %q: u32)"));
    // Reordered, partial, repeated, retyped or renamed.
    rejects(&two("(%q: u32, %p: u32)"), ENTRY_PARAMS);
    rejects(&two("(%p: u32)"), ENTRY_PARAMS);
    rejects(&two("(%p: u32, %q: u32, %q: u32)"), ENTRY_PARAMS);
    rejects(&two("(%p: u32, %q: u64)"), ENTRY_PARAMS);
    rejects(&two("(%p: u32, %r: u32)"), ENTRY_PARAMS);
    rejects(
        &whole_fn("^entry(%p: u32, %p: u32):\n    ret %p"),
        ENTRY_PARAMS,
    );
    rejects(&whole_fn("^entry(%p: u64):\n    ret %p"), ENTRY_PARAMS);
}

/// Two blocks with one label: the interpreter jumps to the first, so the verifier must not check
/// a different graph. Here the first `^j` uses `%x`, defined on only one path into it; the
/// verifier used to check the second `^j` and accept the program, which then failed at run time.
#[test]
fn duplicate_block_labels() {
    let dup = "onuri.ir 0\nextern fn @output(u32) -> unit\nfn @f(%p: u32) -> u32 {\n^entry:\n    %z = const u32 0\n    %c = eq %p, %z\n    cond_br %c, ^a, ^b\n^a:\n    %x = const u32 1\n    br ^j\n^b:\n    br ^j\n^j:\n    ret %x\n^j:\n    ret %p\n}\nentry\nfn @main() -> unit {\n^entry:\n    %x = const u32 1\n    %r = call @f(%x)\n    call_extern @output(%r)\n    ret\n}\n";
    rejects(dup, "block `^j` is defined more than once");
}

/// `call` and `call_extern` arguments have the callee's parameter types and count (pointer
/// address spaces aside).
#[test]
fn call_arguments_match_the_signature() {
    let with_f = |body: &str| {
        format!(
            "onuri.ir 0\nextern fn @output(u32) -> unit\nfn @f(%x: u64, %p: ptr<u32, private>) -> unit {{\n^entry:\n    ret\n}}\nentry\nfn @main() -> unit {{\n^entry:\n    %s = stack.alloc u32\n{body}\n    ret\n}}\n"
        )
    };
    rejects(
        &with_f("    %b = const bool true\n    call @f(%b, %s)"),
        "argument 0 (%b) is bool, the parameter is u64",
    );
    rejects(
        &with_f("    %x = const u64 1\n    call @f(%x)"),
        "takes 2 argument(s), got 1",
    );
    rejects(
        &with_f("    %x = const u64 1\n    call_extern @output(%x)"),
        "argument 0 (%x) is u64, the parameter is u32",
    );
    accepts(&with_f("    %x = const u64 1\n    call @f(%x, %s)"));
    // A `global` pointer may go where a `private` one is expected (flat CPU memory).
    accepts(
        "onuri.ir 0\nglobal @g: u32 = 0\nfn @f(%p: ptr<u32, private>) -> unit {\n^entry:\n    ret\n}\nentry\nfn @main() -> unit {\n^entry:\n    %p = global.addr @g\n    call @f(%p)\n    ret\n}\n",
    );
}

/// Atomic accesses need a provably naturally aligned address (spec/ir-v0.md section 4).
#[test]
fn atomics_need_aligned_addresses() {
    let module = |body: &str| {
        format!(
            "onuri.ir 0\nfn @f(%p: ptr<u32, private>, %i: u32) -> u32 {{\n^entry:\n    %q = elem.addr %p, %i\n    %v = atomic.load %q, acquire, system\n    ret %v\n}}\nentry\nfn @main() -> unit {{\n^entry:\n    %a = stack.alloc [u32; 4]\n    %pp = stack.alloc ptr<u32, private>\n    %z = const u32 0\n{body}\n    ret\n}}\n"
        )
    };
    // Aligned: a root, an unknown index into u32 elements, and a parameter that callers
    // pass aligned.
    accepts(&module(
        "    %e = elem.addr %a, %z\n    %v = atomic.load %e, acquire, system\n    %r = call @f(%e, %z)",
    ));
    // A pointer loaded from memory is not provably aligned, neither for an atomic here...
    rejects(
        &module("    %l = load %pp\n    %v = atomic.load %l, acquire, system"),
        "atomic.load through %l: the address is not provably 4-byte aligned",
    );
    // ...nor as the argument of a parameter the callee uses atomically.
    rejects(
        &module("    %l = load %pp\n    %r = call @f(%l, %z)"),
        "argument 0 (%l) is not provably 4-byte aligned",
    );
    // A block parameter carries no alignment.
    rejects(
        &module(
            "    %e = elem.addr %a, %z\n    br ^b(%e)\n^b(%p: ptr<u32, private>):\n    %v = atomic.load %p, acquire, system",
        ),
        "not provably 4-byte aligned",
    );
}

#[test]
fn func_addr_of_an_export_is_the_interim_address() {
    // RFC-0011: any other function's address is a `fnptr` (interp/tests/fnptr.rs); the
    // program's entry has none.
    accepts(&main_fn("    %f = func.addr @g"));
    rejects(
        &main_fn("    %f = func.addr @main"),
        "has no function pointer",
    );
    let src = main_fn("    %f = func.addr @cb").replace(
        "entry\n",
        "export(\"cb\")\nfn @cb() -> unit {\n^entry:\n    ret\n}\nentry\n",
    );
    accepts(&src);
    // The interpreter's code address maps back to the export's symbol.
    let m = parse(&src).unwrap();
    let k = m.fns.iter().position(|f| f.name == "@cb").unwrap() as u64;
    let vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
    let f = onuri_interp::interp::code_addr(k as usize);
    assert_eq!(vm.export_at(f), Some("cb"));
    // Arithmetic on an address lands on no function, as natively.
    for off in [4u64, 16, 32, 0x100] {
        assert_eq!(vm.export_at(f + off), None);
        assert_eq!(vm.export_at(f - off), None);
    }
    let g = onuri_interp::interp::code_addr(0);
    assert_eq!(vm.export_at(g), None, "@g is not exported");
}
