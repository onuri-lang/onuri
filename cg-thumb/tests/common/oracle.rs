//! The oracle suite shared by the test binaries: every program `qemu.rs` runs on the
//! simulator and QEMU, and that `selfhost.rs` assembles with the Onuri encoder.

#![allow(dead_code)]

use std::collections::HashSet;

use cg_thumb::lower::Options;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::ir::{Module, Op, Ty};
use onuri_interp::parse::parse;

pub const INTS: [&str; 8] = ["i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64"];

pub const TICKS: u64 = 6;

pub fn opts() -> Options {
    Options {
        trace: true,
        max_ticks: TICKS as u32,
        cycles_per_ms: 1000,
        input: Vec::new(),
        uart_rx: 0,
    }
}

/// An IR function `@main() -> T` with the given body, plus extra items.
pub fn main_ir(ret: &str, body: &str) -> String {
    format!("onuri.ir 0\nentry\nfn @main() -> {ret} {{\n^entry:\n{body}\n}}\n")
}

/// `%r = <op> %a, %b` on two constants of type `t`, returned.
pub fn bin(t: &str, op: &str, a: &str, b: &str) -> String {
    main_ir(
        t,
        &format!("  %a = const {t} {a}\n  %b = const {t} {b}\n  %r = {op} %a, %b\n  ret %r"),
    )
}

/// `%r = <cmp> %a, %b` on two constants of type `t`, returned as bool.
pub fn cmp(t: &str, op: &str, a: &str, b: &str) -> String {
    main_ir(
        "bool",
        &format!("  %a = const {t} {a}\n  %b = const {t} {b}\n  %r = {op} %a, %b\n  ret %r"),
    )
}

pub fn conv(from: &str, v: &str, op: &str, to: &str) -> String {
    main_ir(
        to,
        &format!("  %a = const {from} {v}\n  %r = {op}.{to} %a\n  ret %r"),
    )
}

pub enum Src {
    Ir(String),
    /// A built module for the task host (the shared corpus), with its input.
    Built(std::rc::Rc<Module>, Vec<u32>),
    Onu(&'static str),
}

pub fn programs() -> Vec<(String, Src)> {
    let mut p: Vec<(String, Src)> = Vec::new();
    let mut ir = |name: &str, s: String| p.push((name.to_string(), Src::Ir(s)));

    // Arithmetic, wrap and trap.
    ir("add_wrap_u8", bin("u8", "add.wrap", "200", "100"));
    ir("add_trap_u8", bin("u8", "add.trap", "200", "100"));
    ir("add_trap_u8_ok", bin("u8", "add.trap", "200", "55"));
    ir("add_trap_i32", bin("i32", "add.trap", "0x7fffffff", "1"));
    ir("add_trap_u32", bin("u32", "add.trap", "0xffffffff", "1"));
    ir("add_wrap_i32", bin("i32", "add.wrap", "0x7fffffff", "1"));
    ir("sub_trap_u32", bin("u32", "sub.trap", "0", "1"));
    ir("sub_trap_i32_ok", bin("i32", "sub.trap", "-5", "7"));
    ir("sub_trap_i32", bin("i32", "sub.trap", "-2147483648", "1"));
    ir("sub_wrap_i16", bin("i16", "sub.wrap", "-32768", "1"));
    ir("sub_trap_i8", bin("i8", "sub.trap", "-100", "100"));
    ir("mul_trap_i32", bin("i32", "mul.trap", "65536", "65536"));
    ir("mul_trap_i32_neg", bin("i32", "mul.trap", "-3", "7"));
    ir(
        "mul_trap_i32_min",
        bin("i32", "mul.trap", "-65536", "32768"),
    );
    ir("mul_trap_u32_ok", bin("u32", "mul.trap", "1000", "1000"));
    ir("mul_trap_u32", bin("u32", "mul.trap", "0x10000", "0x10000"));
    ir("mul_wrap_u32", bin("u32", "mul.wrap", "0x10001", "0x10001"));
    ir("mul_trap_i8", bin("i8", "mul.trap", "16", "8"));
    ir("mul_wrap_i8", bin("i8", "mul.wrap", "16", "8"));
    ir("mul_trap_u16", bin("u16", "mul.trap", "300", "300"));
    ir("div_i32", bin("i32", "div.trap", "-17", "5"));
    ir("rem_i32", bin("i32", "rem.trap", "-17", "5"));
    ir("div_u32", bin("u32", "div.wrap", "0xffffffff", "16"));
    ir("rem_u8", bin("u8", "rem.wrap", "250", "7"));
    ir("div_zero", bin("u32", "div.wrap", "1", "0"));
    ir("rem_zero", bin("i16", "rem.trap", "1", "0"));
    ir("div_min_trap", bin("i32", "div.trap", "-2147483648", "-1"));
    ir("div_min_wrap", bin("i32", "div.wrap", "-2147483648", "-1"));
    ir("rem_min", bin("i32", "rem.trap", "-2147483648", "-1"));
    ir("div_i8_trap", bin("i8", "div.trap", "-128", "-1"));
    ir("div_i8_wrap", bin("i8", "div.wrap", "-128", "-1"));
    // Shifts and logic.
    ir("shl_u8", bin("u8", "shl", "0xf0", "2"));
    ir("shr_i16", bin("i16", "shr", "-256", "4"));
    ir("shr_u32", bin("u32", "shr", "0x80000000", "31"));
    ir("shl_i32_sign", bin("i32", "shl", "1", "31"));
    ir("shl_trap", bin("u32", "shl", "1", "32"));
    ir("shr_trap_neg", bin("i32", "shr", "8", "-1"));
    ir("shl_trap_u8", bin("u8", "shl", "1", "8"));
    ir("and_u16", bin("u16", "and", "0xff0f", "0x0ff0"));
    ir("or_i8", bin("i8", "or", "-128", "1"));
    ir("xor_u32", bin("u32", "xor", "0xffff0000", "0x0ff00ff0"));
    ir(
        "not_ints",
        main_ir(
            "u32",
            "  %a = const u8 0x0f\n  %b = not %a\n  %c = const i16 5\n  %d = not %c\n  %e = zext.u32 %b\n  %f = sext.i32 %d\n  %g = zext.u32 %f\n  %r = xor %e, %g\n  ret %r",
        ),
    );
    ir(
        "bools",
        main_ir(
            "bool",
            "  %t = const bool true\n  %f = const bool false\n  %a = and %t, %f\n  %o = or %t, %f\n  %x = xor %t, %o\n  %n = not %x\n  %e = eq %n, %o\n  %r = and %e, %t\n  ret %r",
        ),
    );
    // Compares.
    ir("lt_i8", cmp("i8", "lt", "-1", "1"));
    ir("lt_u8", cmp("u8", "lt", "255", "1"));
    ir("le_i32", cmp("i32", "le", "-5", "-5"));
    ir("gt_u32", cmp("u32", "gt", "0x80000000", "1"));
    ir("gt_i32", cmp("i32", "gt", "-2147483648", "1"));
    ir("ge_u16", cmp("u16", "ge", "1", "2"));
    ir("ne_bool", cmp("bool", "ne", "true", "false"));
    ir("eq_i64", cmp("i64", "eq", "0x100000001", "0x100000001"));
    ir("ne_u64", cmp("u64", "ne", "0x100000001", "0x200000001"));
    ir("lt_i64", cmp("i64", "lt", "-1", "0x100000000"));
    ir("lt_u64", cmp("u64", "lt", "0xffffffffffffffff", "1"));
    ir("le_i64", cmp("i64", "le", "-0x100000000", "-0x100000000"));
    ir("gt_u64", cmp("u64", "gt", "0x100000000", "0xffffffff"));
    ir("ge_i64", cmp("i64", "ge", "-2", "-1"));
    // Conversions.
    ir("sext_i8", conv("i8", "-1", "sext", "i32"));
    ir("zext_i8", conv("i8", "-1", "zext", "u32"));
    ir("trunc_u32", conv("u32", "0x1234", "trunc", "u8"));
    ir("trunc_to_i8", conv("u32", "0xff", "trunc", "i8"));
    ir("sext_u8", conv("u8", "0xff", "sext", "i32"));
    ir("sext_i32_i64", conv("i32", "-7", "sext", "i64"));
    ir("zext_i32_u64", conv("i32", "-7", "zext", "u64"));
    ir("trunc_u64", conv("u64", "0x123456789", "trunc", "u16"));
    ir("zext_bool", conv("bool", "true", "zext", "u8"));
    // 64-bit arithmetic.
    ir("add_u64", bin("u64", "add.trap", "0xffffffff", "1"));
    ir(
        "add_i64_trap",
        bin("i64", "add.trap", "0x7fffffffffffffff", "1"),
    );
    ir(
        "add_u64_trap",
        bin("u64", "add.trap", "0xffffffffffffffff", "1"),
    );
    ir("sub_u64_trap", bin("u64", "sub.trap", "0", "1"));
    ir("sub_i64", bin("i64", "sub.wrap", "0", "0x100000001"));
    ir(
        "mul_u64",
        bin("u64", "mul.wrap", "0x100000001", "0x300000003"),
    );
    ir(
        "logic_u64",
        bin("u64", "xor", "0xff00000000ff", "0x0ff0000000f0"),
    );
    // 64-bit mul.trap, div, rem and shifts at the boundaries.
    const MIN: &str = "-9223372036854775808";
    const MAX: &str = "9223372036854775807";
    for (name, t, op, a, b) in [
        (
            "mul_trap_u64_32x32",
            "u64",
            "mul.trap",
            "0xffffffff",
            "0xffffffff",
        ),
        (
            "mul_trap_u64_max",
            "u64",
            "mul.trap",
            "0x100000001",
            "0xffffffff",
        ),
        (
            "mul_trap_u64_both_hi",
            "u64",
            "mul.trap",
            "0x100000000",
            "0x100000000",
        ),
        (
            "mul_trap_u64_cross",
            "u64",
            "mul.trap",
            "0x200000000",
            "0x80000000",
        ),
        (
            "mul_trap_u64_carry",
            "u64",
            "mul.trap",
            "0x1ffffffff",
            "0x80000001",
        ),
        (
            "mul_trap_u64_zero",
            "u64",
            "mul.trap",
            "0xffffffffffffffff",
            "0",
        ),
        ("mul_trap_i64_min_neg1", "i64", "mul.trap", MIN, "-1"),
        ("mul_trap_i64_min_1", "i64", "mul.trap", MIN, "1"),
        (
            "mul_trap_i64_to_min",
            "i64",
            "mul.trap",
            "4294967296",
            "-2147483648",
        ),
        (
            "mul_trap_i64_to_2p63",
            "i64",
            "mul.trap",
            "-4294967296",
            "-2147483648",
        ),
        ("mul_trap_i64_max_2", "i64", "mul.trap", MAX, "2"),
        (
            "mul_trap_i64_neg_neg",
            "i64",
            "mul.trap",
            "-3000000000",
            "-3",
        ),
        ("mul_trap_i64_neg_pos", "i64", "mul.trap", "-1", MAX),
        ("mul_wrap_i64_min", "i64", "mul.wrap", MIN, "-1"),
        (
            "div_u64",
            "u64",
            "div.wrap",
            "0xffffffffffffffff",
            "0x100000001",
        ),
        (
            "rem_u64",
            "u64",
            "rem.trap",
            "0xffffffffffffffff",
            "0x100000003",
        ),
        (
            "div_u64_big_divisor",
            "u64",
            "div.trap",
            "0xffffffffffffffff",
            "0x8000000000000001",
        ),
        (
            "rem_u64_big_divisor",
            "u64",
            "rem.wrap",
            "0xffffffffffffffff",
            "0x8000000000000001",
        ),
        (
            "div_u64_small",
            "u64",
            "div.trap",
            "0x100000000",
            "0x100000001",
        ),
        ("div_u64_zero", "u64", "div.wrap", "1", "0"),
        ("rem_u64_zero", "u64", "rem.trap", "0x100000000", "0"),
        ("div_i64_trunc", "i64", "div.trap", "-7", "2"),
        ("rem_i64_trunc", "i64", "rem.trap", "-7", "2"),
        ("rem_i64_neg_divisor", "i64", "rem.wrap", "7", "-2"),
        (
            "div_i64_both_neg",
            "i64",
            "div.wrap",
            "-4294967297",
            "-4294967295",
        ),
        ("div_i64_min_trap", "i64", "div.trap", MIN, "-1"),
        ("div_i64_min_wrap", "i64", "div.wrap", MIN, "-1"),
        ("rem_i64_min", "i64", "rem.trap", MIN, "-1"),
        ("div_i64_min_2p32", "i64", "div.trap", MIN, "4294967296"),
        ("div_i64_zero", "i64", "div.trap", MIN, "0"),
        ("shl_u64_63", "u64", "shl", "1", "63"),
        ("shl_u64_32", "u64", "shl", "0x180000001", "32"),
        ("shl_u64_31", "u64", "shl", "0x180000001", "31"),
        ("shl_u64_33", "u64", "shl", "0x180000001", "33"),
        ("shl_i64_0", "i64", "shl", "-2", "0"),
        ("shl_u64_64", "u64", "shl", "1", "64"),
        ("shl_u64_2p32", "u64", "shl", "1", "0x100000000"),
        ("shr_i64_min_63", "i64", "shr", MIN, "63"),
        ("shr_i64_min_31", "i64", "shr", MIN, "31"),
        ("shr_i64_neg_32", "i64", "shr", "-4294967297", "32"),
        ("shr_i64_neg1_0", "i64", "shr", "-1", "0"),
        ("shr_u64_32", "u64", "shr", "0xffffffffffffffff", "32"),
        ("shr_u64_1", "u64", "shr", "0x100000001", "1"),
        ("shr_i64_by_neg", "i64", "shr", "8", "-1"),
        ("shr_u64_64", "u64", "shr", "8", "64"),
        ("add_i64_carry", "i64", "add.trap", "-1", "1"),
        ("sub_i64_min_trap", "i64", "sub.trap", MIN, "1"),
        ("sub_u64_borrow", "u64", "sub.trap", "0x100000000", "1"),
        (
            "add_u64_wrap",
            "u64",
            "add.wrap",
            "0xffffffffffffffff",
            "0x100000001",
        ),
    ] {
        ir(name, bin(t, op, a, b));
    }
    ir("lt_i64_min_max", cmp("i64", "lt", MIN, MAX));
    ir("ge_u64_2p32", cmp("u64", "ge", "0xffffffff", "0x100000000"));
    ir("sext_i8_i64", conv("i8", "-128", "sext", "i64"));
    ir("zext_u32_u64", conv("u32", "0xffffffff", "zext", "u64"));
    ir("trunc_i64_i32", conv("i64", "6442450944", "trunc", "i32"));
    ir("trunc_i64_i8", conv("i64", MIN, "trunc", "i8"));
    ir(
        "call_i64_stack_args",
        format!(
            "{}
fn @f(%a: u32, %b: i64, %c: i64, %d: u32, %e: i64) -> i64 {{
^entry:
  %q = div.trap %b, %c
  %r = rem.trap %e, %c
  %d64 = zext.i64 %d
  %s = mul.trap %q, %d64
  %t = add.trap %s, %r
  %a64 = zext.i64 %a
  %u = shl %t, %a64
  ret %u
}}",
            main_ir(
                "i64",
                "  %a = const u32 3
  %b = const i64 -90000000000
  %c = const i64 7
  %d = const u32 5
  %e = const i64 -4294967296
  %p = stack.alloc i64
  store %p, %e
  %e2 = load %p
  %r = call @f(%a, %b, %c, %d, %e2)
  ret %r",
            )
        ),
    );
    ir(
        "global_u64_divmod",
        "onuri.ir 0\nglobal @g: u64 = 0xfedcba9876543210\nentry\nfn @main() -> u64 {\n^entry:\n  %p = global.addr @g\n  %v = load %p\n  %ten = const u64 10\n  %q = div.trap %v, %ten\n  %r = rem.trap %v, %ten\n  %s = const u64 60\n  %h = shl %r, %s\n  %x = xor %q, %h\n  store %p, %x\n  %y = load %p\n  ret %y\n}\n"
            .to_string(),
    );
    for (k, prog) in random_i64_programs(0x5eed_0064, 40).into_iter().enumerate() {
        ir(&format!("rand_i64_{k}"), prog);
    }
    // Control flow.
    ir(
        "fib_block_params",
        main_ir(
            "u32",
            "  %a0 = const u32 0\n  %b0 = const u32 1\n  %n0 = const u32 20\n  br ^loop(%a0, %b0, %n0)\n^loop(%a: u32, %b: u32, %n: u32):\n  %z = const u32 0\n  %done = eq %n, %z\n  cond_br %done, ^out(%a), ^step\n^step:\n  %c = add.trap %a, %b\n  %one = const u32 1\n  %m = sub.trap %n, %one\n  br ^loop(%b, %c, %m)\n^out(%r: u32):\n  ret %r",
        ),
    );
    ir(
        "swap_params",
        main_ir(
            "u32",
            "  %x = const u32 3\n  %y = const u32 5\n  %k = const u32 3\n  br ^l(%x, %y, %k)\n^l(%a: u32, %b: u32, %i: u32):\n  %z = const u32 0\n  %d = eq %i, %z\n  %one = const u32 1\n  %j = sub.wrap %i, %one\n  cond_br %d, ^e, ^l(%b, %a, %j)\n^e:\n  %ten = const u32 10\n  %t = mul.wrap %a, %ten\n  %r = add.wrap %t, %b\n  ret %r",
        ),
    );
    for (name, v) in [
        ("switch_neg", "-3"),
        ("switch_hit", "7"),
        ("switch_default", "8"),
    ] {
        ir(
            name,
            main_ir(
                "u32",
                &format!(
                    "  %v = const i32 {v}\n  switch %v, ^d, 7: ^a, -3: ^b(%v)\n^a:\n  %x = const u32 70\n  ret %x\n^b(%w: i32):\n  %y = zext.u32 %w\n  ret %y\n^d:\n  %z = const u32 1\n  ret %z"
                ),
            ),
        );
    }
    ir(
        "switch_u64",
        main_ir(
            "u8",
            "  %v = const u64 0x100000002\n  switch %v, ^d, 2: ^a, 0x100000002: ^b\n^a:\n  %x = const u8 1\n  ret %x\n^b:\n  %y = const u8 2\n  ret %y\n^d:\n  %z = const u8 3\n  ret %z",
        ),
    );
    ir("trap_term", main_ir("u32", "  trap"));
    ir("big_function", big_ir());
    // Calls (AAPCS: register pairs and stack arguments).
    ir(
        "call_many_args",
        format!(
            "{}\nfn @f(%a: u32, %b: u64, %c: u8, %d: i64, %e: i16, %g: u32) -> u64 {{\n^entry:\n  %c64 = zext.u64 %c\n  %e64 = sext.i64 %e\n  %e2 = zext.u64 %e64\n  %d2 = zext.u64 %d\n  %a64 = zext.u64 %a\n  %g64 = zext.u64 %g\n  %s1 = add.wrap %b, %c64\n  %s2 = add.wrap %s1, %e2\n  %s3 = add.wrap %s2, %d2\n  %s4 = mul.wrap %s3, %a64\n  %s5 = add.wrap %s4, %g64\n  ret %s5\n}}",
            main_ir(
                "u64",
                "  %a = const u32 3\n  %b = const u64 0x100000000\n  %c = const u8 200\n  %d = const i64 -1\n  %e = const i16 -100\n  %g = const u32 7\n  %r = call @f(%a, %b, %c, %d, %e, %g)\n  ret %r",
            )
        ),
    );
    ir(
        "recursion",
        format!(
            "{}\nbound(16)\nfn @fact(%n: u32) -> u32 {{\n^entry:\n  %one = const u32 1\n  %le = le %n, %one\n  cond_br %le, ^base, ^rec\n^base:\n  ret %one\n^rec:\n  %m = sub.trap %n, %one\n  %f = call @fact(%m)\n  %r = mul.trap %n, %f\n  ret %r\n}}",
            main_ir(
                "u32",
                "  %n = const u32 10\n  %r = call @fact(%n)\n  ret %r"
            )
        ),
    );
    ir(
        "call_unit",
        format!(
            "{}\nfn @set(%p: ptr<u32, private>, %v: u32) -> unit {{\n^entry:\n  store %p, %v\n  ret\n}}",
            main_ir(
                "u32",
                "  %p = stack.alloc u32\n  %v = const u32 99\n  call @set(%p, %v)\n  %r = load %p\n  ret %r",
            )
        ),
    );
    // Memory.
    let arr = "  %a = stack.alloc [i16; 4]\n  %i0 = const u32 0\n  %i3 = const u32 3\n  %n = const u32 4\n  %x = const i16 -300\n  %p0 = elem.addr %a, %i0\n  store %p0, %x\n  %p3 = elem.addr %a, %i3\n  %y = const i16 12\n  store %p3, %y\n";
    ir(
        "array_load_store",
        main_ir(
            "i32",
            &format!(
                "{arr}  bounds.check %i3, %n\n  %u = load %p0\n  %v = load %p3\n  %s = add.trap %u, %v\n  %r = sext.i32 %s\n  ret %r"
            ),
        ),
    );
    ir(
        "bounds_trap",
        main_ir(
            "i16",
            &format!("{arr}  bounds.check %n, %n\n  %u = load %p0\n  ret %u"),
        ),
    );
    ir(
        "bounds_neg_index",
        main_ir(
            "i16",
            &format!(
                "{arr}  %m = const i32 -1\n  %l = const i32 4\n  bounds.check %m, %l\n  %u = load %p0\n  ret %u"
            ),
        ),
    );
    ir(
        "elem_of_elem",
        main_ir(
            "u8",
            "  %a = stack.alloc [[u8; 3]; 2]\n  %i = const u32 1\n  %j = const u32 2\n  %row = elem.addr %a, %i\n  %c = elem.addr %row, %j\n  %v = const u8 77\n  store %c, %v\n  %f = elem.addr %a, %i\n  %g = elem.addr %f, %j\n  %r = load %g\n  ret %r",
        ),
    );
    ir(
        "globals",
        "onuri.ir 0\nglobal @arr: [u32; 4] = 7\nglobal @big: i64 = -2\nglobal @b: bool = true\nglobal @s: i8 = -5\nentry\nfn @main() -> i64 {\n^entry:\n  %p = global.addr @arr\n  %i = const u32 2\n  %e = elem.addr %p, %i\n  %v = load %e\n  %w = add.trap %v, %v\n  store %e, %w\n  %x = load %e\n  %q = global.addr @big\n  %y = load %q\n  %x64 = zext.i64 %x\n  %z = add.trap %y, %x64\n  %sp = global.addr @s\n  %s = load %sp\n  %s64 = sext.i64 %s\n  %t = add.trap %z, %s64\n  %bp = global.addr @b\n  %bv = load %bp\n  %b64 = zext.i64 %bv\n  %r = add.trap %t, %b64\n  ret %r\n}\n"
            .to_string(),
    );
    ir(
        "copy_bytes",
        main_ir(
            "u32",
            "  %a = stack.alloc [u16; 2]\n  %b = stack.alloc [u16; 2]\n  %i = const u32 0\n  %j = const u32 1\n  %pa = elem.addr %a, %i\n  %pj = elem.addr %a, %j\n  %x = const u16 0xbeef\n  store %pa, %x\n  %y = const u16 0x1234\n  store %pj, %y\n  %n = const u32 2\n  copy.bytes %b, %a, %n\n  %qa = elem.addr %b, %i\n  %qj = elem.addr %b, %j\n  %u = load %qa\n  %v = load %qj\n  %u32 = zext.u32 %u\n  %v32 = zext.u32 %v\n  %s = const u32 16\n  %h = shl %u32, %s\n  %r = or %h, %v32\n  ret %r",
        ),
    );
    // Volatile MMIO (traced), atomics, critical sections.
    ir(
        "volatile",
        main_ir(
            "u32",
            "  %a = const u64 0x40020014\n  %p = inttoptr %a, ptr<volatile u32, private>\n  %v = const u32 5\n  volatile.store %p, %v\n  %w = const u32 0x1234\n  volatile.store %p, %w\n  %r = volatile.load %p\n  %b = const u64 0x40020000\n  %q = inttoptr %b, ptr<volatile i8, private>\n  %m = const i8 -2\n  volatile.store %q, %m\n  ret %r",
        ),
    );
    ir(
        "volatile_bytes",
        main_ir(
            "u32",
            "  %a = const u64 0x40020100\n  %p = inttoptr %a, ptr<volatile u8, private>\n  %b = const u64 0x40020101\n  %q = inttoptr %b, ptr<volatile u8, private>\n  %c = const u64 0x40020102\n  %h = inttoptr %c, ptr<volatile u16, private>\n  %x = const u8 5\n  volatile.store %p, %x\n  %y = const u8 7\n  volatile.store %q, %y\n  %z = const u16 0xbeef\n  volatile.store %h, %z\n  %u = volatile.load %p\n  %v = volatile.load %q\n  %w = volatile.load %h\n  %u32 = zext.u32 %u\n  %v32 = zext.u32 %v\n  %w32 = zext.u32 %w\n  %k = const u32 8\n  %s = shl %v32, %k\n  %t = or %u32, %s\n  %k2 = const u32 16\n  %s2 = shl %w32, %k2\n  %r = or %t, %s2\n  ret %r",
        ),
    );
    ir(
        "atomics",
        "onuri.ir 0\nglobal @n: u32 = 40\nglobal @f: bool = false\nentry\nfn @main() -> u32 {\n^entry:\n  %p = global.addr @n\n  %one = const u32 1\n  %o = atomic.rmw add %p, %one, seq_cst, system\n  %t = const u32 0xffffffff\n  %o2 = atomic.rmw add %p, %t, relaxed, system\n  %v = atomic.load %p, acquire, system\n  %q = global.addr @f\n  %tr = const bool true\n  atomic.store %q, %tr, release, system\n  %b = atomic.load %q, relaxed, system\n  %bz = zext.u32 %b\n  %s = add.trap %o, %o2\n  %s2 = add.trap %s, %v\n  %r = add.trap %s2, %bz\n  ret %r\n}\n"
            .to_string(),
    );
    // Signed volatile accesses: each value read back, sign-extended.
    ir(
        "volatile_signed",
        main_ir(
            "i32",
            "  %a = const u64 0x40020200\n  %p8 = inttoptr %a, ptr<volatile i8, private>\n  %b = const u64 0x40020202\n  %p16 = inttoptr %b, ptr<volatile i16, private>\n  %c = const u64 0x40020204\n  %p32 = inttoptr %c, ptr<volatile i32, private>\n  %x = const i8 -3\n  volatile.store %p8, %x\n  %y = const i16 -300\n  volatile.store %p16, %y\n  %z = const i32 -70000\n  volatile.store %p32, %z\n  %u = volatile.load %p8\n  %v = volatile.load %p16\n  %w = volatile.load %p32\n  %u32 = sext.i32 %u\n  %v32 = sext.i32 %v\n  %s1 = add.trap %u32, %v32\n  %r = add.trap %s1, %w\n  ret %r",
        ),
    );
    // Atomic load/store of every narrow width and of a pointer.
    ir(
        "atomics_narrow_ptr",
        "onuri.ir 0\nglobal @a: u8 = 0\nglobal @b: u16 = 0\nglobal @c: i8 = 0\nglobal @d: i16 = 0\nentry\nfn @main() -> i32 {\n^entry:\n  %pa = global.addr @a\n  %x = const u8 250\n  atomic.store %pa, %x, release, system\n  %la = atomic.load %pa, acquire, system\n  %pb = global.addr @b\n  %y = const u16 60000\n  atomic.store %pb, %y, seq_cst, system\n  %lb = atomic.load %pb, seq_cst, system\n  %pc = global.addr @c\n  %z = const i8 -5\n  atomic.store %pc, %z, relaxed, system\n  %lc = atomic.load %pc, relaxed, system\n  %pd = global.addr @d\n  %w = const i16 -1000\n  atomic.store %pd, %w, release, system\n  %ld = atomic.load %pd, acquire, system\n  %slot = stack.alloc ptr<u16, private>\n  atomic.store %slot, %pb, release, system\n  %pp = atomic.load %slot, acquire, system\n  %lp = load %pp\n  %a32 = zext.i32 %la\n  %b32 = zext.i32 %lb\n  %c32 = sext.i32 %lc\n  %d32 = sext.i32 %ld\n  %p32 = zext.i32 %lp\n  %s1 = add.trap %a32, %b32\n  %s2 = add.trap %s1, %c32\n  %s3 = add.trap %s2, %d32\n  %r = add.trap %s3, %p32\n  ret %r\n}\n"
            .to_string(),
    );
    // `bounds.check` at every index width: in range, then out of range.
    let widths = [
        ("i8", "3", "4", "-1"),
        ("i16", "299", "300", "-300"),
        ("i64", "0x7fffffff", "0x100000000", "-1"),
        ("u8", "254", "255", "255"),
        ("u16", "0", "1", "1"),
    ];
    let mut ok = String::new();
    for (k, (t, i, n, _)) in widths.iter().enumerate() {
        ok += &format!(
            "  %i{k} = const {t} {i}\n  %n{k} = const {t} {n}\n  bounds.check %i{k}, %n{k}\n"
        );
    }
    ir(
        "bounds_widths",
        main_ir("u32", &(ok + "  %r = const u32 1\n  ret %r")),
    );
    for (t, _, n, bad) in widths {
        ir(
            &format!("bounds_trap_{t}"),
            main_ir(
                "u32",
                &format!(
                    "  %i = const {t} {bad}\n  %n = const {t} {n}\n  bounds.check %i, %n\n  %r = const u32 1\n  ret %r"
                ),
            ),
        );
    }
    ir(
        "critical_nested",
        format!(
            "{}\nfn @inner(%p: ptr<u32, private>) -> unit {{\n^entry:\n  critical.enter\n  %v = load %p\n  %one = const u32 1\n  %w = add.trap %v, %one\n  store %p, %w\n  critical.exit\n  ret\n}}",
            main_ir(
                "u32",
                "  %p = stack.alloc u32\n  %z = const u32 0\n  store %p, %z\n  critical.enter\n  call @inner(%p)\n  critical.enter\n  call @inner(%p)\n  critical.exit\n  call @inner(%p)\n  critical.exit\n  call @inner(%p)\n  %r = load %p\n  ret %r",
            )
        ),
    );
    ir(
        "l1_blink_ir",
        include_str!("../../../litmus/embedded/l1-blink.oir").to_string(),
    );
    ir(
        "timer_counts",
        "onuri.ir 0\nextern fn @timer_start(u32, u32) -> unit\nextern fn @wfi() -> unit\nglobal @ticks: u32 = 0\nhandler(interrupt(5))\nfn @tick() -> unit {\n^entry:\n  %p = global.addr @ticks\n  %one = const u32 1\n  %o = atomic.rmw add %p, %one, relaxed, system\n  ret\n}\nentry\nfn @main() -> unit {\n^entry:\n  %per = const u32 10\n  %irq = const u32 5\n  call_extern @timer_start(%per, %irq)\n  %a = const u64 0x40020000\n  %led = inttoptr %a, ptr<volatile u32, private>\n  br ^loop\n^loop:\n  call_extern @wfi()\n  %p = global.addr @ticks\n  %v = atomic.load %p, relaxed, system\n  volatile.store %led, %v\n  br ^loop\n}\n"
            .to_string(),
    );
    // Every conversion the verifier allows, on two values per source type.
    for (k, prog) in conv_matrix().into_iter().enumerate() {
        ir(&format!("conv_matrix_{k}"), prog);
    }
    // Signed atomics, i8/i32 memory, a 64-bit bounds check, `uart_start`
    // with no input (the first `wfi` halts).
    ir(
        "atomics_mem_uart",
        "onuri.ir 0
extern fn @uart_start(u32) -> unit
extern fn @wfi() -> unit
global @n: i32 = 0
global @w: u32 = 0
handler(interrupt(2))
fn @rx() -> unit {
^entry:
  ret
}
entry
fn @main() -> unit {
^entry:
  %pa = const u64 0x40020000
  %led = inttoptr %pa, ptr<volatile u32, private>
  %g = global.addr @n
  %five = const i32 5
  atomic.store %g, %five, release, system
  %m7 = const i32 -7
  %old = atomic.rmw add %g, %m7, seq_cst, system
  %now = atomic.load %g, acquire, system
  %o32 = zext.u32 %old
  volatile.store %led, %o32
  %n32 = zext.u32 %now
  volatile.store %led, %n32
  %wg = global.addr @w
  %big = const u32 0xfffffff0
  atomic.store %wg, %big, relaxed, system
  %wv = atomic.load %wg, relaxed, system
  volatile.store %led, %wv
  %a = stack.alloc [i8; 4]
  %i3 = const u32 3
  %e3 = elem.addr %a, %i3
  %m = const i8 -100
  store %e3, %m
  %l = load %e3
  %l32 = sext.i32 %l
  %b = stack.alloc i32
  %c = const i32 -123456
  store %b, %c
  %lb = load %b
  %s = add.trap %l32, %lb
  %s32 = zext.u32 %s
  volatile.store %led, %s32
  %idx = const u64 0xffffffff
  %len = const u64 0x100000000
  bounds.check %idx, %len
  %irq = const u32 2
  call_extern @uart_start(%irq)
  call_extern @wfi()
  volatile.store %led, %irq
  ret
}
"
        .to_string(),
    );
    ir(
        "bounds_u64_trap",
        main_ir(
            "u32",
            "  %idx = const u64 0x100000000\n  %len = const u64 0x100000000\n  bounds.check %idx, %len\n  %r = const u32 1\n  ret %r",
        ),
    );

    // RFC-0005: the trap code operand, `?` with `#[from]`, and `Err` from `#[entry]`.
    p.push(("trap_code".into(), Src::Ir(main_ir("u32", "  trap 7"))));
    // Onuri source, candidate A.
    let mut onu = |name: &str, s: &'static str| p.push((name.to_string(), Src::Onu(s)));
    onu(
        "src_entry_err",
        "#![cap(no_heap)]
enum E { Bad(u32) }
pub fn check(x: u32) -> Result<u32, E> { if x == 0 { return Err(E::Bad(x)); } return Ok(x + 1); }
#[entry] fn main() -> Result<u32, E> { let a = check(4)?; let b = check(0)?; return Ok(a + b); }",
    );
    onu(
        "src_entry_ok",
        "#![cap(no_heap)]
enum E { Bad(u32) }
enum F { #[from] Wrap(E), Other }
pub fn check(x: u32) -> Result<u32, E> { if x == 0 { return Err(E::Bad(x)); } return Ok(x + 1); }
pub fn two(x: u32) -> Result<u32, F> { let a = check(x)?; return Ok(a * 2); }
#[entry] fn main() -> Result<u32, F> { let a = two(4)?; return Ok(a); }",
    );
    onu(
        "l1_blink_onu",
        include_str!("../../../litmus/embedded/l1-blink.onu"),
    );
    onu(
        "src_loops_calls",
        "fn sq(x: u32) -> u32 { return x * x; }
#[entry] fn main() -> u32 {
    var i = 0u32; var sum = 0u32;
    while i < 10 { i = i + 1; if i == 5 { continue; } else if i > 8 { break; } sum = sum + sq(i); }
    return sum;
}",
    );
    onu(
        "src_casts",
        "#[entry] fn main() -> u32 { let a = -1i8; let b = a as i32; let c = 300u32 as u8; return (b as u32) +% (c as u32); }",
    );
    onu(
        "src_wrap",
        "#[entry] fn main() -> u8 { let a = 200u8; return a +% 100; }",
    );
    onu(
        "src_trap",
        "#[entry] fn main() -> u8 { let a = 200u8; return a + 100; }",
    );
    onu(
        "src_arrays",
        "#[entry] fn main() -> u32 {
    var a = [0u32; 5]; var i = 0u32;
    while i < a.len() { a[i] = i * i; i = i + 1; }
    var grid = [[1u8; 3]; 2]; grid[1][2] = 7;
    return a[4] + (grid[1][2] as u32) + (grid[0][0] as u32);
}",
    );
    onu(
        "src_oob",
        "#[entry] fn main() -> u32 { let a = [3u32; 4]; let i = 4u32; return a[i]; }",
    );
    onu(
        "src_div_shift",
        "#[entry] fn main() -> u32 { let a = 17u32; let b = 1u32; return a / 5 * 100 + a % 5 + (b << 4) + (0x80u32 >> 3); }",
    );
    onu(
        "src_i8_div_trap",
        "#[entry] fn main() -> i8 { let a = -128i8; let b = -1i8; return a / b; }",
    );
    onu(
        "src_i64",
        "#[entry] fn main() -> i64 { let x = 5i64; var y = -3000000000i64; y = y + x *% 2; if -1 < x { return y; } return 0; }",
    );
    onu(
        "src_i64_mul_div",
        "#[entry] fn main() -> i64 { let a = -3000000000i64; let b = 7i64; let p = a * b; let q = p / 1000000007i64; let r = p % 1000000007i64; return q * 1000 + r; }",
    );
    onu(
        "src_u64_mul_trap",
        "#[entry] fn main() -> u64 { let a = 0x100000000u64; return a * a; }",
    );
    onu(
        "src_u64_shift_div",
        "#[entry] fn main() -> u64 { let a = 0xfedcba9876543210u64; let s = 40u64; return (a >> s) + (a << 4u64) / 3u64; }",
    );
    onu(
        "src_references",
        "fn bump(x: &mut u32) { *x = *x + 1; }
pub fn get(x: &u32) -> u32 { return *x; }
pub fn zero(a: &mut [u32; 3]) { a[0] = 0; }
pub fn total(a: &[u32]) -> u32 { var t = 0u32; var i = 0u32; while i < a.len() { t = t + a[i]; i = i + 1; } return t; }
pub fn fill(s: &mut [u32], v: u32) { var i = 0u32; while i < s.len() { s[i] = v; i = i + 1; } }
pub fn pass_on(s: &mut [u32]) { fill(s, 2u32); }
#[entry] fn main() -> u32 {
    var n = 5u32; bump(&mut n);
    var a = [4u32; 3]; zero(&mut a); pass_on(&mut a[1..2]);
    return get(&n) * 100 + total(&a);
}",
    );
    onu(
        "src_resources",
        "global var drops: u32 = 0;
#[drop(close)] resource struct Conn { id: u32, tag: u8, wide: u16 }
pub fn close(c: Conn) { drops = drops + 1; }
pub fn take(c: Conn) { }
pub fn peek(c: &Conn) -> u32 { return c.id + (c.tag as u32) + (c.wide as u32); }
pub fn set(c: &mut Conn, v: u32) { c.id = v; c.wide = 1000; }
#[entry] fn main() -> u32 {
    var c = Conn { id: 3, tag: 9, wide: 2 };
    set(&mut c, 8u32);
    let v = peek(&c);
    take(c);
    return v * 10 + drops;
}",
    );
    onu(
        "src_globals_critical",
        "global var count: u32 = 5;
global var hist: [u16; 4] = [1u16; 4];
pub fn add(k: u32) { critical { count = count + k; hist[k % 4] = hist[k % 4] + 1; } }
#[entry] fn main() -> u32 {
    var i = 0u32;
    while i < 6 { add(i); i = i + 1; }
    var r = 0u32;
    critical { r = count * 1000 + (hist[1] as u32) * 10 + (hist[3] as u32); }
    return r;
}",
    );
    onu(
        "src_mmio",
        "#[entry] fn main() -> u32 {
    let led = unsafe { Volatile<u32>::at(0x40020008) };
    var i = 0u32;
    while i < 4 { led.write(i * 3); i = i + 1; }
    return led.read();
}",
    );
    // RFC-0012 4.3: `if`/`match` expressions and block values in loops, struct and enum joins,
    // diverging branches (`return`, `break`, `continue`, `?`), views and references joined
    // from two branches, a view holder join, and values with destructors in conditions and
    // scrutinees (the trace records the drop order).
    onu(
        "src_expr_if_match",
        "enum Kind { Add, Sub, Mov(u32) }
struct P { x: u32, y: u32 }
enum E { Odd(u32) }
fn kind_of(i: u32) -> Kind { if i % 3 == 0 { return Kind::Add; } if i % 3 == 1 { return Kind::Sub; } return Kind::Mov(i % 8); }
fn op(k: Kind) -> u32 { match k { Kind::Add => 0x1800, Kind::Sub => 0x1A00, Kind::Mov(r) => { let base = 0x2000u32; base | (r << 8) } } }
fn width(imm: u32) -> u32 { if imm < 8 { 16 } else if imm < 256 { 32 } else { 64 } }
fn point(n: u32) -> P { if n % 2 == 0 { P { x: n, y: 1 } } else { P { x: n / 2, y: 2 } } }
fn half(x: u32) -> Result<u32, E> { if x % 2 == 1 { return Err(E::Odd(x)); } return Ok(x / 2); }
fn halves(x: u32) -> Result<u32, E> {
    let a = if x > 4 { half(x)? } else { 0 };
    let b = if a == 0 { return Ok(77) } else { half(a)? };
    Ok(a + b)
}
fn code(r: Result<u32, E>) -> u32 { match r { Ok(v) => v, Err(E::Odd(x)) => 500 + x } }
fn first_over(xs: &[u32], lim: u32) -> u32 {
    var i = 0u32;
    loop {
        let at = if i < xs.len() { i } else { return 99; };
        if xs[at] > lim { break; }
        i = if xs[at] == 0 { i + 2 } else { i + 1 };
    }
    i
}
#[entry] fn main() -> u32 {
    var acc = width(3) + width(100) + width(1000);
    for i in 0u32..12 {
        acc = acc +% op(kind_of(i));
        if i == 9 { continue; }
        let s = if acc % 2 == 0 { acc / 2 } else { 3 *% acc +% 1 };
        acc = acc ^ s;
    }
    let p = point(7);
    let o: Option<u32> = if acc > 7 { Some(3) } else { None };
    var xs = [0u32; 4]; xs[0] = 1; xs[2] = 9;
    let big = if acc > 1 { 2 } else { acc as u64 };
    (acc % 1000) * 1000000 + p.x * 100000 + p.y * 10000 + match o { Some(v) => v, None => 4 } * 1000
        + code(halves(12)) + code(halves(10)) + code(halves(3)) + first_over(&xs, 4) * 10 + (big as u32)
}",
    );
    onu(
        "src_expr_views_drops",
        "global var trace: u32 = 0;
#[drop(close)] resource struct Conn { id: u32 }
fn close(c: Conn) { trace = trace * 10 + c.id; }
fn open(i: u32) -> Conn { return Conn { id: i }; }
fn open_opt(i: u32) -> Option<Conn> { if i == 0 { return None; } return Some(Conn { id: i }); }
fn peek(c: &Conn) -> u32 { return c.id; }
fn take(c: Conn, x: u32) -> u32 { return c.id * 10 + x; }
resource struct Scan { data: &[u32], at: u32 }
struct Pt { x: u32 }
fn sum(s: &[u32]) -> u32 { var t = 0u32; for x in s { t += x; } return t; }
fn pick(a: &[u32], c: bool) -> &[u32] { return if c { &a[0..1] } else { &a[1..3] }; }
fn word(s: &str, long: bool) -> &str { if long { &s[0..3] } else { &s[3..5] } }
#[entry] fn main() -> u32 {
    let k = 2u32;
    var a = [0u32; 4]; var b = [0u32; 4];
    for i in 0u32..4 { a[i] = i + 1; b[i] = 10 * (i + 1); }
    let r = if k % 2 == 0 { &a[1..4] } else { &b[0..2] };
    var acc = sum(r);
    { let w = if k > 1 { &mut a[0..2] } else { &mut b[2..4] }; for x in w { *x += 5; } }
    acc = acc * 100 + sum(&a);
    let s = if k == 3 { Scan { data: &a[0..4], at: 1 } } else { Scan { data: &b[1..3], at: 0 } };
    acc = acc * 10 + s.data.len() + sum(pick(&b, false)) * 0 + s.data[s.at] / 10;
    let t = if k > 2 { \"on\" } else { \"off\" };
    acc = acc * 10 + t.byte_len() + word(\"abcde\", false).byte_len();
    var p = Pt { x: 1 }; var q = Pt { x: 2 };
    { let m = if k > 0 { &mut p } else { &mut q }; m.x = 7; }
    acc = acc * 10 + p.x + q.x;
    {
        let x = open(1);
        let c = if k > 1 { let _ = x; open(2) } else { x };
        let d = match open_opt(k + 1) { Some(e) => e, None => open(9) };
        trace = trace * 10 + peek(&c) + peek(&d);
    }
    if match open_opt(4) { Some(e) => peek(&e) > 3, None => false } { trace = trace * 10 + 5; }
    let n = match open_opt(6) { Some(e) => { trace = trace * 10 + 8; peek(&e) } None => 0 };
    let z = take(open(7), if n > 1 { n } else { 2 });
    (acc % 100000) * 10000 + (trace % 10000) + z * 0
}",
    );
    // RFC-0009: `for`, labels and compound assignment.
    onu(
        "src_for_ranges",
        "#[entry] fn main() -> u32 {
    var s = 0u32; var n = 0u32;
    for i in 3u32..40 { if i % 3 == 0 { continue; } s += i; }
    for x in 0u8..=255 { n += 1; n ^= x as u32; }
    var w = 200u8; for _ in 0u32..=5 { w *%= 3; w +%= 1; }
    return s * 1000 + n + (w as u32);
}",
    );
    onu(
        "src_for_views",
        "fn total(xs: &[u32]) -> u32 { var t = 0u32; for x in xs { t += x; } return t; }
#[entry] fn main() -> u32 {
    var a = [0u32; 8];
    for i in 0..a.len() { a[i] = i * 7 + 1; }
    for x in &mut a[2..6] { *x <<= 2; }
    var m = 0u32; for x in &a { if x > m { m = x; } }
    return total(&a) * 1000 + m;
}",
    );
    onu(
        "src_for_labels",
        "#[entry] fn main() -> u32 {
    var hits = 0u32;
    'rows: for r in 0u32..10 {
        for c in 0u32..10 {
            if c > r { continue 'rows; }
            if r * c > 30 { break 'rows; }
            hits += 1;
        }
    }
    var k = 0u64;
    'outer: loop { var j = 0u64; while j < 5 { j += 1; k += j; if k > 50 { break 'outer; } if j == 3 { continue 'outer; } } }
    return hits * 1000 + (k as u32);
}",
    );
    // RFC-0006 text: literals read from flash, validation, slicing on boundaries, equality,
    // and the UTF-16 boundary API; `src_text_trap` slices off a character boundary.
    onu(
        "src_text",
        r#"fn kw(s: &str) -> u32 { if s == "fn" { return 1; } if s == "한글" { return 2; } return 0; }
#[entry] fn main() -> u32 {
    let s = "fn 한글 \u{1112}\u{1161}\u{11AB}";
    var r = kw(&s[0..2]) * 1000000 + kw(&s[3..9]) * 100000 + s.byte_len() * 100 + s.count_scalars();
    var u = [0u16; 3];
    u[0] = 0xD55Cu16; u[1] = 0xD83Du16; u[2] = 0xDE00u16;
    var b = [0u8; 9];
    match text::utf16_to_utf8(&u, &mut b) {
        Ok(n) => { match text::from_utf8(&b[0..n]) {
            Ok(t) => { if t == "한😀" { r = r + 10000000; } }
            Err(_) => { } } }
        Err(_) => { }
    }
    match s.get(4..5) { Some(_) => { r = r + 1; } None => { } }
    for c in "a😀".chars() { r = r + (c & 0xFF); }
    return r;
}"#,
    );
    onu(
        "src_text_trap",
        r#"#[entry] fn main() -> u32 { let s = "한글"; let t = &s[0..4]; return t.byte_len(); }"#,
    );
    // RFC-0006 text in an RFC-0003 a2 task: views of a literal in flash (a copy, its bytes, a
    // slice at an offset kept in the task state) used after `await`s that really suspend.
    onu(
        "src_async_text_literal",
        r#"global var tk: u32 = 0u32;
global var out: u32 = 0u32;
pub fn one(w: Waker) -> Option<u32> { tk = tk + 1u32; if tk % 2u32 == 1u32 { return None; } return Some(tk); }
#[tasks(1)] async fn t(k: u32) {
    let s = "fn 한글 ok";
    let u = s;
    let b = s.as_bytes();
    var a = k;
    let w = &s[a..a + 6u32];
    a = 0u32;
    let x = await one();
    if w == "한글" { out = 100000u32; }
    out = out + u.byte_len() * 1000u32 + (b[1] as u32) + x;
    var i = 0u32;
    while i < 2u32 {
        let v = &w[i * 3u32..i * 3u32 + 3u32];
        let y = await one();
        out = out + v.count_scalars() * 10u32 + y;
        i = i + 1u32;
    }
}
#[entry] fn main() -> u32 {
    t::start(0, 3u32);
    var done = false;
    while !done { done = t::poll(0, Waker { slot: 0, gen: 1 }); }
    return out;
}"#,
    );
    // RFC-0007: fixed-capacity collections (no heap), in a global and on the stack.
    onu(
        "src_fixed_vec",
        "#![cap(no_heap)]
global var q: FixedVec<u32, 4> = FixedVec::new();
#[drop(close)] resource struct Conn { id: u8 }
global var drops: u32 = 0;
pub fn close(c: Conn) { drops = drops * 10 + (c.id as u32); }
#[entry] fn main() -> u32 {
    var r = 0u32;
    critical {
        for i in 0u32..6 { match q.push(i * 5) { Ok(_) => { } Err(x) => { r += x; } } }
        let _ = q.insert(1, 9);
        let _ = q.remove(0);
        for x in &mut q { *x += 1; }
        for x in &q { r = r * 3 + x; }
    }
    {
        var cs: FixedVec<Conn, 3> = FixedVec::new();
        for i in 1u8..4 { match cs.push(Conn { id: i }) { Ok(_) => { } Err(c) => { let _ = c; } } }
        let last = cs.swap_remove(0);
        let _ = last;
    }
    return r * 1000 + drops;
}",
    );
    onu(
        "src_fixed_map_ring",
        "#![cap(no_heap)]
global var rx: Ring<u8, 4> = Ring::new();
struct K { a: u32, b: u32 }
#[entry] fn main() -> u32 {
    var m: FixedMap<K, u32, 3> = FixedMap::new();
    var r = 0u32;
    for i in 0u32..5 {
        match m.insert(K { a: i % 4, b: i / 2 }, i) { Ok(_) => { } Err(e) => { r += e.value * 100; } }
    }
    let k = K { a: 1, b: 0 };
    match m.remove(&k) { Some(v) => { r += v * 10; } None => { r += 7; } }
    if m.contains_key(&k) { r += 1000; }
    for e in &m { r = r * 4 + e.value; }
    for i in 0u8..6 { match rx.push(i) { Ok(_) => { } Err(x) => { r += x as u32; } } }
    r += rx.len() * 100000;
    loop { match rx.pop() { Some(x) => { r += x as u32 * 1000; } None => { break; } } }
    return r;
}",
    );
    onu(
        "src_fixed_string",
        r#"#![cap(no_heap)]
global var line: FixedString<8> = FixedString::new();
#[entry] fn main() -> u32 {
    var r = 0u32;
    critical {
        for _ in 0u32..4 { match line.push_str("한a") { Ok(_) => { r += 1; } Err(_) => { r += 10; } } }
        for c in line.as_str().chars() { r = r *% 31 +% c; }
        if line.as_str() == "한a한a" { r += 7; }
        r += line.byte_len() * 1000000;
        line.clear();
    }
    return r;
}"#,
    );
    onu(
        "src_short_circuit",
        "#[entry] fn main() -> u32 {
    let big = 255u8;
    if false && big + 1 > 0 { return 1; }
    if true || big + 1 > 0 { return 2; }
    return 3;
}",
    );
    p.extend(shared_programs());
    p
}

// ------------------------------------------------------- shared oracle corpus

/// Pilot reference programs that only use `input_len`/`input`/`output`, as
/// in cg-x64's oracle.
pub const PILOT: &[&str] = &[
    "automaton.a",
    "bitrev.a",
    "budget.a",
    "budget.b",
    "checksum.b",
    "cursor.a",
    "cursor.b",
    "ema.a",
    "fields.a",
    "fields.b",
    "fractions.a",
    "lowerbound.a",
    "maxinc.b",
    "merge.b",
    "ring.b",
    "rotate.a",
    "split.a",
    "split.b",
    "stable.a",
    "strip.a",
    "varint.a",
];

/// Shared programs (see [`shared_files`]) that cg-thumb rejects, with a
/// phrase of the rejection (checked by `shared_skips_are_rejected`).
pub const SHARED_SKIP: &[(&str, &str)] = &[
    ("pilot_ema.a", NO_FPU),
    ("x64_atomics.oir", NO_FPU),
    ("x64_coll_alloc_error.onu", "no_heap"),
    ("x64_coll_copy_access.onu", "no_heap"),
    ("x64_coll_eval_order.onu", "no_heap"),
    ("x64_coll_fixed.onu", "no_heap"),
    ("x64_coll_map.onu", "rand_seed"),
    ("x64_coll_map_model.onu", "rand_seed"),
    ("x64_coll_vec.onu", "no_heap"),
    ("x64_coll_view_same_block.onu", "no_heap"),
    ("x64_fcvt.oir", NO_FPU),
    ("x64_fcvt_matrix.onu", NO_FPU),
    ("x64_fcvt_u64_high.oir", NO_FPU),
    ("x64_float_accum.onu", NO_FPU),
    ("x64_float_cmp.oir", NO_FPU),
    ("x64_float_cmp_f32.oir", NO_FPU),
    ("x64_float_f32.oir", NO_FPU),
    ("x64_float_f64.oir", NO_FPU),
    ("x64_float_newton.onu", NO_FPU),
    (
        "x64_global_vec_map.onu",
        "needs the heap; this target has none",
    ),
    ("x64_globals.oir", NO_FPU),
    ("x64_heap.oir", "no_heap"),
    ("x64_large_frame.oir", "does not fit the stack"),
    ("x64_many_args.oir", NO_FPU),
    ("x64_many_args_float.oir", NO_FPU),
    ("x64_many_args_src.onu", NO_FPU),
    ("x64_list_floats.onu", NO_FPU),
    ("x64_match_elem.onu", "no_heap"),
    ("x64_task_vec.onu", "needs the heap; this target has none"),
    ("x64_trap_fcvt.onu", NO_FPU),
];
pub const NO_FPU: &str = "no FPU";

/// Inputs of shared programs whose recursion needs more than the 28 KiB
/// stack (they were written for an 8 MiB one): left out of the interpreter
/// comparison. On the target they must hit the stack guard and end in the
/// fault handler's `stack overflow` report, with the globals untouched
/// (`deep_inputs_overflow_the_stack`; QEMU runs them in
/// `qemu_matches_the_interpreter`). `recursion.oir` sums to 1000
/// recursively before reading its input (about 64 KiB of stack), so every
/// input overflows.
pub const DEEP_INPUTS: &[(&str, &[usize])] = &[
    ("x64_deep_recursion.onu", &[2, 3, 4]),
    ("x64_recursion.oir", &[0, 1, 2, 3, 4]),
];

/// What a run that overflows the stack prints, and its exit status.
pub fn stack_overflow() -> (String, i32) {
    ("stack overflow\n".to_string(), 1)
}

/// Recursion without a base case, beside initialized globals.
pub fn down_program() -> Module {
    parse("onuri.ir 0\nglobal @g: [u32; 64] = 0xa5a5a5a5\nglobal @n: u32 = 7\nfn @down(%n: u32) -> u32 {\n^entry:\n  %one = const u32 1\n  %m = add.wrap %n, %one\n  %r = call @down(%m)\n  ret %r\n}\nentry\nfn @main() -> u32 {\n^entry:\n  %z = const u32 0\n  %r = call @down(%z)\n  ret %r\n}\n").unwrap()
}

/// One image per input in [`DEEP_INPUTS`]: (name, module, input).
pub fn deep_programs() -> Vec<(String, Module, Vec<u32>)> {
    let files = shared_files();
    let mut out = Vec::new();
    for (name, ks) in DEEP_INPUTS {
        let (_, m, cases) = files.iter().find(|(n, ..)| n == name).unwrap();
        assert_eq!(ks.len(), ks.iter().collect::<HashSet<_>>().len());
        for &k in *ks {
            out.push((format!("{name}#{k}"), m.clone(), cases[k].clone()));
        }
    }
    out
}

/// Random inputs per shared file, after its listed cases: each input is a
/// separate image, and every image also runs on QEMU in CI.
pub const RANDOM_CASES: usize = 4;

pub fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// `; cases: 1 2 | 3 | ` lists the inputs, one case per `|` group (the
/// cg-x64 oracle's format).
pub fn cases_of(src: &str) -> Vec<Vec<u32>> {
    src.lines()
        .find_map(|l| l.strip_prefix("; cases:").or(l.strip_prefix("// cases:")))
        .map(|c| {
            c.split('|')
                .map(|g| g.split_whitespace().map(|n| n.parse().unwrap()).collect())
                .collect()
        })
        .unwrap_or_else(|| vec![vec![]])
}

/// `; random: N b0 b1 ...` adds N seeded cases; input `i` is below `bi`, or
/// any u32 (biased towards edge values) when `bi` is 0. The generator and
/// seed are cg-x64's, so these cases are a prefix of its random cases.
pub fn random_cases(name: &str, src: &str) -> Vec<Vec<u32>> {
    let directive = |l| str::strip_prefix(l, "; random:").or(l.strip_prefix("// random:"));
    let Some(spec) = src.lines().find_map(directive) else {
        return vec![];
    };
    let nums: Vec<u32> = spec
        .split_whitespace()
        .map(|n| n.parse().unwrap())
        .collect();
    let mut x = name.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    });
    let mut next = move || {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as u32
    };
    const EDGE: [u32; 8] = [0, 1, 2, 0x7f, 0x80, 0x7fff_ffff, 0x8000_0000, u32::MAX];
    (0..nums[0])
        .map(|_| {
            nums[1..]
                .iter()
                .map(|&b| match (b, next() % 4) {
                    (0, 0) => EDGE[next() as usize % EDGE.len()],
                    (0, 1) => next() % 300,
                    (0, 2) => u32::MAX - next() % 300,
                    (0, _) => next(),
                    (b, _) => next() % b,
                })
                .collect()
        })
        .collect()
}

/// `; struct [i8; 9999] = u8, u64, i16` replaces that placeholder type with
/// a struct of those fields (the IR text format has no struct types), as in
/// cg-x64's oracle.
pub fn substitute_struct(src: &str, m: &mut Module) {
    let Some(spec) = src.lines().find_map(|l| l.strip_prefix("; struct ")) else {
        return;
    };
    let (from, fields) = spec.split_once(" = ").unwrap();
    let from = onuri_interp::parse::ty(from, 0).unwrap();
    let to = Ty::Struct(
        "S".into(),
        fields
            .split(", ")
            .map(|f| onuri_interp::parse::ty(f, 0).unwrap())
            .collect(),
    );
    fn sub(t: &mut Ty, from: &Ty, to: &Ty) {
        if t == from {
            *t = to.clone();
        }
        match t {
            Ty::Array(e, _) => sub(e, from, to),
            Ty::Ptr { pointee, .. } => sub(pointee, from, to),
            Ty::Struct(_, fs) => fs.iter_mut().for_each(|f| sub(f, from, to)),
            _ => {}
        }
    }
    for f in &mut m.fns {
        sub(&mut f.ret, &from, &to);
        let params = f.params.iter_mut().map(|(_, t)| t);
        let bparams = f
            .blocks
            .iter_mut()
            .flat_map(|b| b.params.iter_mut().map(|(_, t)| t));
        params.chain(bparams).for_each(|t| sub(t, &from, &to));
        for b in &mut f.blocks {
            for i in &mut b.insts {
                if let Op::StackAlloc(t) = &mut i.op {
                    sub(t, &from, &to);
                }
            }
        }
    }
}

/// The shared programs, skipped ones included: (name, module, inputs).
/// Pilot programs (`pilot_<task>.<candidate>`) take the pilot's cases; files
/// of cg-x64's oracle (`x64_<file>`) take their listed cases and their first
/// [`RANDOM_CASES`] random ones.
pub fn shared_files() -> Vec<(String, Module, Vec<Vec<u32>>)> {
    let mut out = Vec::new();
    for prog in PILOT {
        let (task, cand) = prog.split_once('.').unwrap();
        let cand = match cand {
            "a" => Candidate::A,
            "b" => Candidate::B,
            _ => Candidate::C,
        };
        let path = repo_root().join(format!("pilot/reference/{prog}.onu"));
        let src = std::fs::read_to_string(path).unwrap();
        let m = compile_with(&src, cand).unwrap_or_else(|d| panic!("{prog}: {}", d.to_json()));
        out.push((
            format!("pilot_{prog}"),
            m,
            onuri_interp::pilot::cases(task, true),
        ));
    }
    let dir = repo_root().join("cg-x64/tests/oracle");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    for f in files {
        let src = std::fs::read_to_string(&f).unwrap();
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        let mut module = match f.extension().and_then(|e| e.to_str()) {
            Some("oir") => parse(&src),
            _ => compile_with(&src, Candidate::A),
        }
        .unwrap_or_else(|d| panic!("{name}: {}", d.to_json()));
        substitute_struct(&src, &mut module);
        let mut cases = cases_of(&src);
        cases.extend(random_cases(&name, &src).into_iter().take(RANDOM_CASES));
        out.push((format!("x64_{name}"), module, cases));
    }
    out
}

/// One task-host image per input of every shared program outside
/// [`SHARED_SKIP`], named `<program>#<input>`.
pub fn shared_programs() -> Vec<(String, Src)> {
    let mut p = Vec::new();
    for (name, m, cases) in shared_files() {
        if SHARED_SKIP.iter().any(|(n, _)| *n == name) {
            continue;
        }
        let deep = DEEP_INPUTS.iter().find(|(n, _)| *n == name);
        let m = std::rc::Rc::new(m);
        for (k, c) in cases.into_iter().enumerate() {
            if deep.is_some_and(|(_, ks)| ks.contains(&k)) {
                continue;
            }
            p.push((format!("{name}#{k}"), Src::Built(m.clone(), c)));
        }
    }
    p
}

/// The program an image belongs to: images of one program differ in input only.
pub fn program_of(name: &str) -> &str {
    name.split('#').next().unwrap()
}

pub fn input(src: &Src) -> Option<&[u32]> {
    match src {
        Src::Built(_, i) => Some(i),
        _ => None,
    }
}

pub fn opts_for(input: Option<&[u32]>) -> Options {
    Options {
        input: input.unwrap_or_default().to_vec(),
        ..opts()
    }
}

/// One program per conversion (`zext`, `sext`, `trunc`) applying it to
/// every pair of types the verifier allows (a `bool` source counts as 1 bit,
/// a same-width `zext` only changes signedness), each on a value with the top
/// bit set and one without. Every result is logged with traced volatile
/// stores, low word first.
pub fn conv_matrix() -> Vec<String> {
    let tys: Vec<(&str, bool, u32)> = std::iter::once(("bool", false, 1))
        .chain(INTS.iter().map(|t| {
            let bits = t[1..].parse().unwrap();
            (*t, t.starts_with('i'), bits)
        }))
        .collect();
    let values = |t: &str, signed: bool, bits: u32| -> [String; 2] {
        if t == "bool" {
            return ["true".into(), "false".into()];
        }
        let pats: [u64; 2] = [0xa5c3_9671_e10f_8b2d, 0x5a3c_698e_1ef0_74d2];
        pats.map(|p| {
            let v = p >> (64 - bits);
            if signed {
                (((v << (64 - bits)) as i64) >> (64 - bits)).to_string()
            } else {
                format!("0x{v:x}")
            }
        })
    };
    ["zext", "sext", "trunc"]
        .iter()
        .map(|op| {
            let mut body = String::from(
                "  %pa = const u64 0x40020000\n  %p = inttoptr %pa, ptr<volatile u32, private>\n",
            );
            let mut k = 0;
            for &(from, fs, fb) in &tys {
                for &(to, ts, tb) in &tys[1..] {
                    let legal = match *op {
                        "trunc" => from != "bool" && tb < fb,
                        "zext" => fb < tb || (fb == tb && fs != ts),
                        _ => fb < tb,
                    };
                    if !legal {
                        continue;
                    }
                    for v in values(from, fs, fb) {
                        body += &format!("  %a{k} = const {from} {v}\n  %r{k} = {op}.{to} %a{k}\n");
                        let log = match (tb, ts) {
                            (64, _) => format!(
                                "  %l{k} = trunc.u32 %r{k}\n  volatile.store %p, %l{k}\n  %s{k} = const {to} 32\n  %h{k} = shr %r{k}, %s{k}\n  %g{k} = trunc.u32 %h{k}\n  volatile.store %p, %g{k}\n"
                            ),
                            (32, false) => format!("  volatile.store %p, %r{k}\n"),
                            (32, true) => {
                                format!("  %l{k} = zext.u32 %r{k}\n  volatile.store %p, %l{k}\n")
                            }
                            _ => format!("  %l{k} = sext.u32 %r{k}\n  volatile.store %p, %l{k}\n"),
                        };
                        body += &log;
                        k += 1;
                    }
                }
            }
            body += "  ret";
            main_ir("unit", &body)
        })
        .collect()
}

/// Seeded random 64-bit programs: each runs `ops` binary operations on
/// boundary-biased operands and logs every result's low and high words with
/// a traced volatile store, so an early trap still compares the prefix.
pub fn random_i64_programs(seed: u64, n: usize) -> Vec<String> {
    let mut x = seed;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    const EDGES: [u64; 12] = [
        0,
        1,
        u64::MAX,
        1 << 63,
        (1 << 63) - 1,
        1 << 32,
        (1 << 32) + 1,
        (1 << 32) - 1,
        1 << 31,
        2,
        u64::MAX - 1,
        0xffff_ffff_0000_0000,
    ];
    const OPS: [&str; 18] = [
        "add.wrap", "add.trap", "sub.wrap", "sub.trap", "mul.wrap", "mul.trap", "div.wrap",
        "div.trap", "rem.wrap", "rem.trap", "shl", "shr", "and", "or", "xor", "lt", "ge", "eq",
    ];
    (0..n)
        .map(|_| {
            let signed = next() % 2 == 0;
            let t = if signed { "i64" } else { "u64" };
            let lit = |v: u64| {
                if signed {
                    (v as i64).to_string()
                } else {
                    format!("0x{v:x}")
                }
            };
            let mut body = String::from(
                "  %pa = const u64 0x40020000\n  %p = inttoptr %pa, ptr<volatile u32, private>\n",
            );
            body += &format!("  %s32 = const {t} 32\n");
            let ops = 8;
            for k in 0..ops {
                let op = OPS[(next() % OPS.len() as u64) as usize];
                let mut pick = |shift: bool| {
                    let r = next();
                    match r % 8 {
                        0..=3 => EDGES[(next() % EDGES.len() as u64) as usize],
                        4 if shift => r >> 58,
                        4 | 5 => next() >> (next() % 64),
                        _ => next(),
                    }
                };
                let (mut a, mut b) = (pick(false), pick(op.starts_with("sh")));
                // Full-width `.trap` operands (mul.trap above all) often
                // overflow; keep most of them to 32 bits so the program goes on.
                if op.ends_with(".trap") && next() % 4 != 0 {
                    let narrow = |v: u64| if signed { v as i32 as u64 } else { v as u32 as u64 };
                    (a, b) = (narrow(a), narrow(b));
                }
                let b = if op.starts_with("sh") && next() % 16 != 0 {
                    b % 64
                } else {
                    b
                };
                body += &format!(
                    "  %a{k} = const {t} {}\n  %b{k} = const {t} {}\n  %r{k} = {op} %a{k}, %b{k}\n",
                    lit(a),
                    lit(b)
                );
                if ["lt", "ge", "eq"].contains(&op) {
                    body += &format!("  %l{k} = zext.u32 %r{k}\n  volatile.store %p, %l{k}\n");
                } else {
                    body += &format!(
                        "  %l{k} = trunc.u32 %r{k}\n  volatile.store %p, %l{k}\n  %h{k} = shr %r{k}, %s32\n  %g{k} = trunc.u32 %h{k}\n  volatile.store %p, %g{k}\n"
                    );
                }
            }
            body += &format!("  %z = const {t} 1\n  %y = add.wrap %b{}, %z\n  ret %y", ops - 1);
            main_ir(t, &body)
        })
        .collect()
}

pub fn module(src: &Src) -> Module {
    match src {
        Src::Ir(s) => parse(s).unwrap_or_else(|d| panic!("{}\n{s}", d.to_json())),
        Src::Onu(s) => compile_with(s, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json())),
        Src::Built(m, _) => (**m).clone(),
    }
}

/// One function of 1200 32-bit constants and adds: over 16 KiB of code.
pub fn big_ir() -> String {
    let mut body = String::from("  %s0 = const u32 0\n");
    for k in 1..=1200 {
        body += &format!(
            "  %c{k} = const u32 {}\n  %s{k} = add.wrap %s{}, %c{k}\n",
            0x1234_0000u32 + k,
            k - 1
        );
    }
    body += "  ret %s1200";
    main_ir("u32", &body)
}
