//! Oracle tests: IR and Onuri programs lowered to Thumb-2 must give the
//! interpreter's result on QEMU `mps2-an385`.
//!
//! The output of a run is the UART0 text: one `W <addr> <value>` line per
//! volatile store, then `ret <value>`, `halt` or `trap`. The interpreter's
//! result is rendered the same way.
//!
//! Locally every program runs on the `thumb-sim` simulator, with faults
//! vectored to the image's HardFault handler as on QEMU. The QEMU
//! comparison, the ground truth, runs when `ONURI_QEMU=1` (the `qemu-thumb`
//! CI job) and needs `qemu-system-arm`.
//!
//! The oracle (ADR-0004, embedded criterion 1) is the programs written here
//! plus the shared corpus: the pilot reference programs and cg-x64's oracle
//! files (cg-x64/tests/oracle), run on the task host with one image per
//! input. Shared programs cg-thumb rejects (floats, heap, a frame over the
//! stack) are listed with the reason, and the list is checked. Inputs that
//! recurse deeper than the stack must instead end in `stack overflow` (the
//! MPU stack guard), on the simulator and on QEMU. Gates: at least 100
//! programs, and every instruction cg-thumb lowers (by operation, overflow
//! mode, operand type and extern; the types an access takes come from the
//! lowering itself) exercised, with every trap kind ending at least three
//! programs.
//!
//! The L1 and L2 litmus tests at the end check the embedded graduation items
//! and the stage 1+ criteria of domains/embedded/VALUES.md:
//! - L1: flash (loadable bytes) at most 4 KiB, RAM (static RAM plus the
//!   stack high-water mark on the simulator) at most 1 KiB, and a main loop
//!   with no runtime steps. VALUES.md names Cortex-M0+ / RV32; stage 1
//!   targets Cortex-M3 (`mps2-an385`), so these are M3 figures.
//! - L2 (UART receive interrupts into a ring buffer), 10,000 bytes at varied
//!   pacing on the simulator and QEMU with input fed to UART0: echoed bytes
//!   and the final `dropped` match the interpreter (not the whole trace: the
//!   number of main-loop passes depends on interrupt timing). The overflow
//!   run holds main until a burst is in, so it drops bytes on every run.
//! - L2's worst-case handler time comes from the simulator, in steps
//!   (instructions plus exception entries, not cycles) on the traced image:
//!   QEMU's M3 has no working DWT cycle counter (CYCCNT reads 0).
//! - The L1/L2 modules go through the capability checker (E8) first.

use std::collections::{HashMap, HashSet};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use cg_thumb::lower::{Image, Options, lower, lower_traced};
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::{EmbeddedHost, TaskHost};
use onuri_interp::interp::{Machine, Outcome, Val};
use onuri_interp::ir::{Func, Module, Op, Space, Term, Ty};
use onuri_interp::parse::parse;

mod selfhost;

const TICKS: u64 = 6;

fn opts() -> Options {
    Options {
        trace: true,
        max_ticks: TICKS as u32,
        cycles_per_ms: 1000,
        input: Vec::new(),
        uart_rx: 0,
    }
}

/// An IR function `@main() -> T` with the given body, plus extra items.
fn main_ir(ret: &str, body: &str) -> String {
    format!("onuri.ir 0\nentry\nfn @main() -> {ret} {{\n^entry:\n{body}\n}}\n")
}

/// `%r = <op> %a, %b` on two constants of type `t`, returned.
fn bin(t: &str, op: &str, a: &str, b: &str) -> String {
    main_ir(
        t,
        &format!("  %a = const {t} {a}\n  %b = const {t} {b}\n  %r = {op} %a, %b\n  ret %r"),
    )
}

/// `%r = <cmp> %a, %b` on two constants of type `t`, returned as bool.
fn cmp(t: &str, op: &str, a: &str, b: &str) -> String {
    main_ir(
        "bool",
        &format!("  %a = const {t} {a}\n  %b = const {t} {b}\n  %r = {op} %a, %b\n  ret %r"),
    )
}

fn conv(from: &str, v: &str, op: &str, to: &str) -> String {
    main_ir(
        to,
        &format!("  %a = const {from} {v}\n  %r = {op}.{to} %a\n  ret %r"),
    )
}

enum Src {
    Ir(String),
    /// A built module for the task host (the shared corpus), with its input.
    Built(std::rc::Rc<Module>, Vec<u32>),
    Onu(&'static str),
}

fn programs() -> Vec<(String, Src)> {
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
        include_str!("../../litmus/embedded/l1-blink.oir").to_string(),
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
fn check(x: u32) -> Result<u32, E> { if x == 0 { return Err(E::Bad(x)); } return Ok(x + 1); }
#[entry] fn main() -> Result<u32, E> { let a = check(4)?; let b = check(0)?; return Ok(a + b); }",
    );
    onu(
        "src_entry_ok",
        "#![cap(no_heap)]
enum E { Bad(u32) }
enum F { #[from] Wrap(E), Other }
fn check(x: u32) -> Result<u32, E> { if x == 0 { return Err(E::Bad(x)); } return Ok(x + 1); }
fn two(x: u32) -> Result<u32, F> { let a = check(x)?; return Ok(a * 2); }
#[entry] fn main() -> Result<u32, F> { let a = two(4)?; return Ok(a); }",
    );
    onu(
        "l1_blink_onu",
        include_str!("../../litmus/embedded/l1-blink.onu"),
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
fn get(x: &u32) -> u32 { return *x; }
fn zero(a: &mut [u32; 3]) { a[0] = 0; }
fn total(a: &[u32]) -> u32 { var t = 0u32; var i = 0u32; while i < a.len() { t = t + a[i]; i = i + 1; } return t; }
fn fill(s: &mut [u32], v: u32) { var i = 0u32; while i < s.len() { s[i] = v; i = i + 1; } }
fn pass_on(s: &mut [u32]) { fill(s, 2u32); }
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
fn close(c: Conn) { drops = drops + 1; }
fn take(c: Conn) { }
fn peek(c: &Conn) -> u32 { return c.id + (c.tag as u32) + (c.wide as u32); }
fn set(c: &mut Conn, v: u32) { c.id = v; c.wide = 1000; }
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
fn add(k: u32) { critical { count = count + k; hist[k % 4] = hist[k % 4] + 1; } }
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
fn one(w: Waker) -> Option<u32> { tk = tk + 1u32; if tk % 2u32 == 1u32 { return None; } return Some(tk); }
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
fn close(c: Conn) { drops = drops * 10 + (c.id as u32); }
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
const PILOT: &[&str] = &[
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
const SHARED_SKIP: &[(&str, &str)] = &[
    ("pilot_ema.a", NO_FPU),
    ("x64_atomics.oir", NO_FPU),
    ("x64_coll_alloc_error.onu", "no_heap"),
    ("x64_coll_copy_access.onu", "no_heap"),
    ("x64_coll_eval_order.onu", "no_heap"),
    ("x64_coll_fixed.onu", "no_heap"),
    ("x64_coll_map.onu", "rand_seed"),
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
    ("x64_globals.oir", NO_FPU),
    ("x64_heap.oir", "no_heap"),
    ("x64_large_frame.oir", "does not fit the stack"),
    ("x64_many_args.oir", NO_FPU),
    ("x64_many_args_float.oir", NO_FPU),
    ("x64_many_args_src.onu", NO_FPU),
    ("x64_trap_fcvt.onu", NO_FPU),
];
const NO_FPU: &str = "no FPU";

/// Inputs of shared programs whose recursion needs more than the 28 KiB
/// stack (they were written for an 8 MiB one): left out of the interpreter
/// comparison. On the target they must hit the stack guard and end in the
/// fault handler's `stack overflow` report, with the globals untouched
/// (`deep_inputs_overflow_the_stack`; QEMU runs them in
/// `qemu_matches_the_interpreter`). `recursion.oir` sums to 1000
/// recursively before reading its input (about 64 KiB of stack), so every
/// input overflows.
const DEEP_INPUTS: &[(&str, &[usize])] = &[
    ("x64_deep_recursion.onu", &[2, 3, 4]),
    ("x64_recursion.oir", &[0, 1, 2, 3, 4]),
];

/// What a run that overflows the stack prints, and its exit status.
fn stack_overflow() -> (String, i32) {
    ("stack overflow\n".to_string(), 1)
}

/// Recursion without a base case, beside initialized globals.
fn down_program() -> Module {
    parse("onuri.ir 0\nglobal @g: [u32; 64] = 0xa5a5a5a5\nglobal @n: u32 = 7\nfn @down(%n: u32) -> u32 {\n^entry:\n  %one = const u32 1\n  %m = add.wrap %n, %one\n  %r = call @down(%m)\n  ret %r\n}\nentry\nfn @main() -> u32 {\n^entry:\n  %z = const u32 0\n  %r = call @down(%z)\n  ret %r\n}\n").unwrap()
}

/// One image per input in [`DEEP_INPUTS`]: (name, module, input).
fn deep_programs() -> Vec<(String, Module, Vec<u32>)> {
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
const RANDOM_CASES: usize = 4;

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// `; cases: 1 2 | 3 | ` lists the inputs, one case per `|` group (the
/// cg-x64 oracle's format).
fn cases_of(src: &str) -> Vec<Vec<u32>> {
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
fn random_cases(name: &str, src: &str) -> Vec<Vec<u32>> {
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
fn substitute_struct(src: &str, m: &mut Module) {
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
fn shared_files() -> Vec<(String, Module, Vec<Vec<u32>>)> {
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
fn shared_programs() -> Vec<(String, Src)> {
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
fn program_of(name: &str) -> &str {
    name.split('#').next().unwrap()
}

fn input(src: &Src) -> Option<&[u32]> {
    match src {
        Src::Built(_, i) => Some(i),
        _ => None,
    }
}

fn opts_for(input: Option<&[u32]>) -> Options {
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
fn conv_matrix() -> Vec<String> {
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
fn random_i64_programs(seed: u64, n: usize) -> Vec<String> {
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

fn module(src: &Src) -> Module {
    match src {
        Src::Ir(s) => parse(s).unwrap_or_else(|d| panic!("{}\n{s}", d.to_json())),
        Src::Onu(s) => compile_with(s, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json())),
        Src::Built(m, _) => (**m).clone(),
    }
}

/// The interpreter's run, rendered as the image prints it: (UART text, exit status).
fn expected(m: &Module, input: Option<&[u32]>) -> (String, i32) {
    // The interpreter recurses once per IR call: give deep programs room, up to its
    // call-depth limit.
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(onuri_interp::interp::STACK_BYTES)
            .spawn_scoped(s, || expected_on_this_thread(m, input))
            .unwrap()
            .join()
            .unwrap()
    })
}

fn expected_on_this_thread(m: &Module, input: Option<&[u32]>) -> (String, i32) {
    let (r, mut out): (_, String) = match input {
        Some(input) => {
            let mut vm = Machine::new(m, TaskHost::new(input.to_vec())).unwrap();
            let r = vm.run_entry();
            let out = vm
                .host
                .output
                .iter()
                .map(|v| format!("O {v:08x}\n"))
                .collect();
            (r, out)
        }
        None => {
            let mut vm = Machine::new(m, EmbeddedHost::new(TICKS)).unwrap();
            let r = vm.run_entry();
            let out = vm
                .host
                .mmio_log
                .iter()
                .filter(|e| e.write)
                .map(|e| format!("W {:08x} {:08x}\n", e.addr, e.value))
                .collect();
            (r, out)
        }
    };
    let status = match r {
        Ok(Outcome::Returned(Val::Unit)) => {
            out += "ret\n";
            0
        }
        Ok(Outcome::Returned(Val::Int { v, bits: 64, .. })) => {
            out += &format!("ret {v:016x}\n");
            0
        }
        Ok(Outcome::Returned(Val::Int { v, .. })) => {
            out += &format!("ret {v:08x}\n");
            0
        }
        Ok(Outcome::Returned(Val::Bool(b))) => {
            out += &format!("ret {:08x}\n", b as u32);
            0
        }
        Ok(Outcome::Halted) => {
            out += "halt\n";
            0
        }
        // The interpreter's call-depth limit: the fault handler's report for the stack guard.
        Err(d) if d.kind == "trap" && d.msg == "stack overflow" => {
            out += "stack overflow\n";
            1
        }
        Err(d) if d.kind == "trap" => {
            out += "trap\n";
            1
        }
        other => panic!("unexpected interpreter result {other:?}"),
    };
    (out, status)
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

/// The vector table: the image's single segment starts at file offset 84 and address 0.
fn vector(img: &Image, e: usize) -> u32 {
    u32_at(&img.elf, 84 + 4 * e)
}

// ------------------------------------------------------------- coverage gate

/// Each IR value's type, enough to name what an instruction works on.
fn value_types(m: &Module, f: &Func) -> HashMap<String, Ty> {
    let mut ty: HashMap<String, Ty> = f.params.iter().cloned().collect();
    let pointee = |t: Option<&Ty>| match t {
        Some(Ty::Ptr { pointee, .. }) => Some((**pointee).clone()),
        _ => None,
    };
    let ptr = |t: Ty| Ty::Ptr {
        volatile: false,
        pointee: Box::new(t),
        space: Space::Private,
    };
    // Values may be used before the block that defines them: two passes.
    for _ in 0..2 {
        for b in &f.blocks {
            ty.extend(b.params.iter().cloned());
            for i in &b.insts {
                let t = match &i.op {
                    Op::Const(t, _) | Op::Zext(t, _) | Op::Sext(t, _) | Op::Trunc(t, _) => {
                        Some(t.clone())
                    }
                    Op::IntToPtr(_, t) => Some(t.clone()),
                    Op::Bin(_, _, a, _) | Op::Not(a) => ty.get(a).cloned(),
                    Op::AtomicAdd { val, .. } => ty.get(val).cloned(),
                    Op::Cmp(..) => Some(Ty::Bool),
                    Op::Load(p) | Op::AtomicLoad(p) | Op::VolatileLoad(p) => pointee(ty.get(p)),
                    Op::StackAlloc(t) => Some(ptr(t.clone())),
                    Op::GlobalAddr(g) => m
                        .globals
                        .iter()
                        .find(|x| &x.name == g)
                        .map(|x| ptr(x.ty.clone())),
                    Op::ElemAddr(p, _) => match pointee(ty.get(p)) {
                        Some(Ty::Array(e, _)) => Some(ptr(*e)),
                        _ => ty.get(p).cloned(),
                    },
                    Op::FieldAddr(p, k) => match pointee(ty.get(p)) {
                        Some(Ty::Struct(_, fs)) => Some(ptr(fs[*k as usize].clone())),
                        _ => None,
                    },
                    Op::Call(g, _) => m.func(g).map(|g| g.ret.clone()),
                    Op::CallExtern(g, _) => m.ext(g).map(|g| g.ret.clone()),
                    _ => None,
                };
                if let (Some(d), Some(t)) = (&i.dest, t) {
                    ty.insert(d.clone(), t);
                }
            }
        }
    }
    ty
}

fn ty_name(t: Option<&Ty>) -> String {
    match t {
        Some(Ty::Int { signed, bits }) => format!("{}{bits}", if *signed { 'i' } else { 'u' }),
        Some(Ty::Float { bits }) => format!("f{bits}"),
        Some(Ty::Bool) => "bool".into(),
        Some(Ty::Ptr { .. }) => "ptr".into(),
        Some(Ty::Struct(..)) => "struct".into(),
        Some(Ty::Array(..)) => "array".into(),
        Some(Ty::Unit) => "unit".into(),
        None => "?".into(),
    }
}

/// The coverage keys of an instruction: its variant, then the variant with
/// what the lowering tells apart (operation, overflow mode, operand types,
/// extern). `None` when cg-thumb rejects it. Exhaustive on purpose: a new
/// `Op` must be classified here.
fn op_keys(op: &Op, ty: &HashMap<String, Ty>) -> Option<Vec<String>> {
    let t = |v: &String| ty_name(ty.get(v));
    let pt = |v: &String| match ty.get(v) {
        Some(Ty::Ptr { pointee, .. }) => ty_name(Some(pointee)),
        _ => "?".into(),
    };
    let name = |s: &str| s.to_string();
    Some(match op {
        Op::Const(c, _) => vec![name("Const"), format!("Const.{}", ty_name(Some(c)))],
        Op::Bin(o, m, a, _) => {
            let m = m.map(|m| format!(".{m:?}")).unwrap_or_default();
            vec![name("Bin"), format!("Bin.{o:?}{m}.{}", t(a))]
        }
        Op::Not(a) => vec![name("Not"), format!("Not.{}", t(a))],
        Op::Cmp(c, a, _) => vec![name("Cmp"), format!("Cmp.{c:?}.{}", t(a))],
        Op::Zext(to, a) | Op::Sext(to, a) | Op::Trunc(to, a) => {
            let v = match op {
                Op::Zext(..) => "Zext",
                Op::Sext(..) => "Sext",
                _ => "Trunc",
            };
            vec![
                name(v),
                format!("{v}.{}", t(a)),
                format!("{v}.to.{}", ty_name(Some(to))),
            ]
        }
        Op::IntToPtr(..) => vec![name("IntToPtr")],
        Op::ElemAddr(..) => vec![name("ElemAddr")],
        Op::FieldAddr(..) => vec![name("FieldAddr")],
        Op::CopyBytes(d, ..) => {
            // The lowering's own rule: mixed when the scalars differ in size.
            let mixed = match ty.get(d) {
                Some(Ty::Ptr { pointee, .. }) => cg_thumb::lower::leaf_size(pointee).is_none(),
                _ => false,
            };
            let kind = if mixed { "mixed" } else { "uniform" };
            vec![name("CopyBytes"), format!("CopyBytes.{kind}")]
        }
        Op::GlobalAddr(..) => vec![name("GlobalAddr")],
        Op::StackAlloc(..) => vec![name("StackAlloc")],
        Op::Load(p) => vec![name("Load"), format!("Load.{}", pt(p))],
        Op::Store(p, _) => vec![name("Store"), format!("Store.{}", pt(p))],
        Op::VolatileLoad(p) => vec![name("VolatileLoad"), format!("VolatileLoad.{}", pt(p))],
        Op::VolatileStore(p, _) => vec![name("VolatileStore"), format!("VolatileStore.{}", pt(p))],
        Op::AtomicLoad(p) => vec![name("AtomicLoad"), format!("AtomicLoad.{}", pt(p))],
        Op::AtomicStore(p, _) => vec![name("AtomicStore"), format!("AtomicStore.{}", pt(p))],
        Op::AtomicAdd { ptr, .. } => vec![name("AtomicAdd"), format!("AtomicAdd.{}", pt(ptr))],
        Op::CriticalEnter => vec![name("CriticalEnter")],
        Op::CriticalExit => vec![name("CriticalExit")],
        Op::Call(..) => vec![name("Call")],
        Op::CallExtern(e, _) => vec![
            name("CallExtern"),
            format!("CallExtern.{}", e.trim_start_matches('@')),
        ],
        Op::BoundsCheck(i, _) => vec![name("BoundsCheck"), format!("BoundsCheck.{}", t(i))],
        Op::HeapAlloc(..)
        | Op::HeapAllocN(..)
        | Op::HeapTryAllocN(..)
        | Op::HeapFree(..)
        | Op::FBin(..)
        | Op::FNeg(..)
        | Op::FCvt(..)
        | Op::GpuLocalId(..)
        | Op::GpuWorkgroupId(..)
        | Op::GpuBarrier
        | Op::GpuSharedAlloc(..) => return None,
    })
}

fn term_keys(t: &Term, ty: &HashMap<String, Ty>) -> Vec<String> {
    match t {
        Term::Br(..) => vec!["Br".into()],
        Term::CondBr(..) => vec!["CondBr".into()],
        Term::Ret(None) => vec!["Ret".into()],
        Term::Ret(Some(v)) => vec!["Ret".into(), format!("Ret.{}", ty_name(ty.get(v)))],
        Term::Trap(None) => vec!["Trap".into()],
        Term::Trap(Some(_)) => vec!["Trap".into(), "Trap.code".into()],
        Term::Switch(v, ..) => vec!["Switch".into(), format!("Switch.{}", ty_name(ty.get(v)))],
    }
}

const INTS: [&str; 8] = ["i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64"];

/// Every scalar IR type, to ask the lowering which ones an access takes.
fn scalar_types() -> Vec<Ty> {
    let more = ["bool", "f32", "f64", "ptr<u32, private>"];
    INTS.iter()
        .chain(&more)
        .map(|t| onuri_interp::parse::ty(t, 0).unwrap())
        .collect()
}

/// Every key cg-thumb supports, which some program must exercise.
fn supported_keys() -> Vec<String> {
    let mut want: Vec<String> = [
        "Const",
        "Bin",
        "Not",
        "Cmp",
        "Zext",
        "Sext",
        "Trunc",
        "IntToPtr",
        "ElemAddr",
        "FieldAddr",
        "CopyBytes",
        "CopyBytes.uniform",
        "CopyBytes.mixed",
        "GlobalAddr",
        "StackAlloc",
        "Load",
        "Store",
        "VolatileLoad",
        "VolatileStore",
        "AtomicLoad",
        "AtomicStore",
        "AtomicAdd",
        "CriticalEnter",
        "CriticalExit",
        "Call",
        "CallExtern",
        "CallExtern.input_len",
        "CallExtern.input",
        "CallExtern.output",
        "CallExtern.timer_start",
        "CallExtern.wfi",
        "CallExtern.uart_start",
        "BoundsCheck",
        "Br",
        "CondBr",
        "Ret",
        "Ret.bool",
        "Ret.ptr",
        "Trap",
        "Trap.code",
        "Switch",
        "Const.bool",
        "Not.bool",
        "Cmp.Eq.bool",
        "Cmp.Ne.bool",
        "Bin.And.bool",
        "Bin.Or.bool",
        "Bin.Xor.bool",
        "Load.bool",
        "Store.bool",
        "Load.ptr",
        "Store.ptr",
        "Handler.interrupt",
    ]
    .map(String::from)
    .to_vec();
    // Memory-access keys per type, from what the lowering accepts.
    use cg_thumb::lower::{atomic_rmw_supported, atomic_supported, volatile_supported};
    type Accepts = fn(&Ty) -> bool;
    let accepts: [(&[&str], Accepts); 3] = [
        (&["VolatileLoad", "VolatileStore"], volatile_supported),
        (&["AtomicLoad", "AtomicStore"], atomic_supported),
        (&["AtomicAdd"], atomic_rmw_supported),
    ];
    for t in scalar_types() {
        for (ops, ok) in accepts {
            if ok(&t) {
                want.extend(ops.iter().map(|o| format!("{o}.{}", ty_name(Some(&t)))));
            }
        }
    }
    for t in INTS {
        // `bounds.check` takes any integer width: narrow ones are widened
        // to 64 bits, 64-bit ones compared as register pairs.
        want.push(format!("BoundsCheck.{t}"));
        for o in ["Add", "Sub", "Mul", "Div", "Rem"] {
            for m in ["Wrap", "Trap"] {
                want.push(format!("Bin.{o}.{m}.{t}"));
            }
        }
        for o in ["And", "Or", "Xor", "Shl", "Shr"] {
            want.push(format!("Bin.{o}.{t}"));
        }
        for c in ["Eq", "Ne", "Lt", "Le", "Gt", "Ge"] {
            want.push(format!("Cmp.{c}.{t}"));
        }
        for k in [
            "Const", "Not", "Load", "Store", "Ret", "Switch", "Zext", "Zext.to", "Sext.to",
        ] {
            want.push(format!("{k}.{t}"));
        }
        // `sext` must widen and `trunc` must narrow (a bool source is 1 bit).
        if !t.ends_with("64") {
            want.push(format!("Sext.{t}"));
            want.push(format!("Trunc.to.{t}"));
        }
        if !t.ends_with('8') {
            want.push(format!("Trunc.{t}"));
        }
    }
    want.extend(["Zext.bool", "Sext.bool"].map(String::from));
    want
}

/// What an interpreter trap message says went wrong.
fn trap_kind(msg: &str) -> &'static str {
    match msg {
        "trap" => "trap",
        "integer overflow" => "overflow",
        "division by zero" => "divide by zero",
        m if m.starts_with("shift by") => "shift amount",
        m if m.contains("out of bounds") => "bounds",
        m if m.starts_with("trap ") => "trap",
        "stack overflow" => "stack overflow",
        m => panic!("unknown trap `{m}`"),
    }
}

/// The interpreter's trap message for a run that traps.
fn trap_msg(m: &Module, input: Option<&[u32]>) -> Option<String> {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(onuri_interp::interp::STACK_BYTES)
            .spawn_scoped(s, || {
                let r = match input {
                    Some(i) => Machine::new(m, TaskHost::new(i.to_vec()))
                        .unwrap()
                        .run_entry(),
                    None => Machine::new(m, EmbeddedHost::new(TICKS))
                        .unwrap()
                        .run_entry(),
                };
                match r {
                    Err(d) if d.kind == "trap" => Some(d.msg),
                    _ => None,
                }
            })
            .unwrap()
            .join()
            .unwrap()
    })
}

/// Criterion 1 (ADR-0004): at least 100 programs. Images of one program
/// with different inputs count once.
#[test]
fn oracle_has_at_least_100_programs() {
    let ps = programs();
    let progs: HashSet<&str> = ps.iter().map(|(n, _)| program_of(n)).collect();
    eprintln!("{} programs, {} images", progs.len(), ps.len());
    assert!(progs.len() >= 100, "only {} oracle programs", progs.len());
}

/// Every instruction and terminator cg-thumb lowers (by operation, overflow
/// mode, operand type and extern) appears in some oracle program, and
/// every trap kind ends at least three programs.
#[test]
fn oracle_covers_every_supported_instruction() {
    let ps = programs();
    let mut seen = HashSet::new();
    let mut kinds: HashMap<&str, HashSet<&str>> = HashMap::new();
    for (name, src) in &ps {
        let m = module(src);
        for f in &m.fns {
            if f.attrs.interrupt.is_some() {
                seen.insert("Handler.interrupt".to_string());
            }
            let ty = value_types(&m, f);
            for b in &f.blocks {
                for i in &b.insts {
                    let keys = op_keys(&i.op, &ty)
                        .unwrap_or_else(|| panic!("{name}: unsupported {:?}", i.op));
                    seen.extend(keys);
                }
                seen.extend(term_keys(&b.term, &ty));
            }
        }
        if let Some(msg) = trap_msg(&m, input(src)) {
            kinds
                .entry(trap_kind(&msg))
                .or_default()
                .insert(program_of(name));
        }
    }
    let missing: Vec<String> = supported_keys()
        .into_iter()
        .filter(|k| !seen.contains(k))
        .collect();
    assert!(missing.is_empty(), "not covered: {missing:?}");
    for k in [
        "overflow",
        "divide by zero",
        "shift amount",
        "bounds",
        "trap",
    ] {
        let n = kinds.get(k).map_or(0, HashSet::len);
        assert!(n >= 3, "only {n} programs trap by {k}: {:?}", kinds.get(k));
    }
}

#[test]
fn coverage_keys_name_operation_mode_and_type() {
    let m = parse(&main_ir(
        "unit",
        "  %a = const i8 1\n  %b = le %a, %a\n  %c = const i64 1\n  %d = mul.trap %c, %c\n  %e = sext.u64 %a\n  %p = stack.alloc u16\n  %f = load %p\n  ret",
    ))
    .unwrap();
    let ty = value_types(&m, &m.fns[0]);
    let keys: Vec<_> = m.fns[0].blocks[0]
        .insts
        .iter()
        .flat_map(|i| op_keys(&i.op, &ty).unwrap())
        .collect();
    for k in [
        "Cmp.Le.i8",
        "Bin.Mul.Trap.i64",
        "Sext.i8",
        "Sext.to.u64",
        "Load.u16",
    ] {
        assert!(keys.iter().any(|x| x == k), "{k} not in {keys:?}");
    }
    // Instructions cg-thumb rejects have no key; a typo in a key is not covered.
    assert_eq!(op_keys(&Op::GpuBarrier, &ty), None);
    assert!(!supported_keys().contains(&"Cmp.Le.f32".to_string()));
    // Access keys follow what the lowering takes.
    let keys = supported_keys();
    for k in [
        "AtomicLoad.ptr",
        "AtomicStore.i8",
        "VolatileLoad.i16",
        "BoundsCheck.u8",
    ] {
        assert!(keys.iter().any(|x| x == k), "{k}");
    }
    for k in [
        "VolatileLoad.bool",
        "VolatileStore.u64",
        "AtomicLoad.i64",
        "AtomicAdd.u8",
    ] {
        assert!(!keys.iter().any(|x| x == k), "{k}");
    }
    // A copy is mixed when its scalars differ in size, as the lowering decides.
    let copy = |fs: &[&str]| {
        let fs = fs.iter().map(|f| onuri_interp::parse::ty(f, 0).unwrap());
        let s = Ty::Struct("S".into(), fs.collect());
        let p = Ty::Ptr {
            volatile: false,
            pointee: Box::new(s),
            space: Space::Private,
        };
        let ty = HashMap::from([("%d".to_string(), p)]);
        let op = Op::CopyBytes("%d".into(), "%d".into(), "%n".into());
        op_keys(&op, &ty).unwrap()[1].clone()
    };
    assert_eq!(copy(&["u32", "i32"]), "CopyBytes.uniform");
    assert_eq!(copy(&["u8", "u32"]), "CopyBytes.mixed");
    // An unknown trap message is a test bug, not a silent new kind.
    assert!(std::panic::catch_unwind(|| trap_kind("bogus")).is_err());
}

#[test]
fn programs_cover_the_suite_and_build() {
    let ps = programs();
    assert!(ps.len() >= 40, "{} programs", ps.len());
    let mut traps = 0;
    for (name, src) in &ps {
        let m = module(src);
        let (_, status) = expected(&m, input(src));
        traps += status;
        let img =
            lower(&m, &opts_for(input(src))).unwrap_or_else(|d| panic!("{name}: {}", d.to_json()));
        assert_eq!(&img.elf[..4], b"\x7fELF", "{name}");
        assert_eq!(vector(&img, 0), 0x2000_7000, "{name}: initial SP");
        assert_eq!(vector(&img, 1), img.symbol("reset").unwrap() | 1, "{name}");
        assert_eq!(vector(&img, 3), img.symbol("fault").unwrap() | 1, "{name}");
        assert_eq!(
            vector(&img, 15),
            img.symbol("systick").unwrap() | 1,
            "{name}"
        );
        for f in m
            .fns
            .iter()
            .filter_map(|f| f.attrs.interrupt.map(|n| (n, &f.name)))
        {
            let at = img.symbol(f.1).unwrap();
            assert_eq!(vector(&img, 16 + f.0 as usize), at | 1, "{name}: {}", f.1);
        }
    }
    assert!(traps >= 10, "the suite must exercise traps ({traps})");
}

#[test]
fn text_literals_stay_in_flash() {
    // RFC-0006 4.2 (embedded condition): literals are read-only data in flash, never copied to
    // RAM, and identical literals are stored once.
    let prog = |lit: &str| {
        format!(
            r#"fn n(s: &str) -> u32 {{ return s.byte_len(); }}
#[entry] fn main() -> u32 {{ return n("{lit}") + n("{lit}") + n("ok"); }}"#
        )
    };
    let long = "한글".repeat(40);
    let img = |src: &str| lower(&module_of(src), &opts()).unwrap();
    let (short, big) = (img(&prog("x")), img(&prog(&long)));
    assert_eq!(
        short.ram_bytes, big.ram_bytes,
        "a longer literal needs no more RAM"
    );
    let at = big.symbol("@str.0").unwrap();
    assert!(
        at < cg_thumb::lower::RAM_BASE,
        "literal at {at:#x} is not in flash"
    );
    assert!(
        big.symbol("@str.2").is_none(),
        "identical literals are merged"
    );
    let bytes = long.as_bytes();
    assert_eq!(
        big.elf.windows(bytes.len()).filter(|w| *w == bytes).count(),
        1,
        "the literal is in the image once"
    );
    // Reading the literals from flash gives the interpreter's result.
    let m = module_of(&prog(&long));
    assert_eq!(sim(&big.elf, false).unwrap(), expected(&m, None));
}

fn module_of(src: &str) -> Module {
    compile_with(src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()))
}

#[test]
fn elem_neg_index_outputs() {
    let m = parse(include_str!("../../cg-x64/tests/oracle/elem_neg_index.oir")).unwrap();
    for (k, want) in [
        (0, [30, 0, 20, 40, 10, 7, 10]),
        (1, [31, 1, 21, 31, 11, 7, 11]),
    ] {
        let lines: String = want.iter().map(|v| format!("O {v:08x}\n")).collect();
        assert_eq!(expected(&m, Some(&[k])), (lines + "ret\n", 0));
        let img = lower(&m, &opts_for(Some(&[k]))).unwrap();
        assert_eq!(sim(&img.elf, false), Ok(expected(&m, Some(&[k]))));
    }
}

#[test]
fn l1_handler_is_irq_1() {
    let m = parse(include_str!("../../litmus/embedded/l1-blink.oir")).unwrap();
    let img = lower(&m, &Options::default()).unwrap();
    assert_eq!(vector(&img, 17), img.symbol("@on_tick").unwrap() | 1);
    // Unused IRQs and faults go to the trap reporter; IRQ 0 forwards UART0 RX.
    assert_eq!(vector(&img, 18), img.symbol("fault").unwrap() | 1);
    assert_eq!(vector(&img, 16), img.symbol("uart_rx").unwrap() | 1);
    assert_eq!(vector(&img, 7), 0);
    // Startup code ends in semihosting: the image contains `bkpt 0xab`.
    assert!(img.elf.windows(2).any(|w| w == [0xab, 0xbe]));
}

fn lower_err(src: &str) -> String {
    let m = parse(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    match lower(&m, &opts()) {
        Ok(_) => panic!("lowering should fail:\n{src}"),
        Err(d) => {
            assert!(matches!(d.kind, "codegen" | "verify"), "{d:?}");
            d.msg
        }
    }
}

#[test]
fn rejects_unsupported_programs() {
    assert!(lower_err(&bin("f32", "fadd", "1.0", "2.0")).contains("no FPU"));
    assert!(
        lower_err(&main_ir(
            "u32",
            "  %p = heap.alloc u32\n  %v = load %p\n  ret %v"
        ))
        .contains("no_heap")
    );
    // RFC-0007: every heap.* form, and a source program using `Vec`/`Map` (embedded targets
    // are `no_heap`; under `#![cap(no_heap)]` the frontend already rejects the type name, R2).
    for body in [
        "  %n = const u32 4\n  %p = heap.alloc_n u32, %n\n  %v = load %p\n  ret %v",
        "  %d = stack.alloc ptr<u32, private>\n  %n = const u32 4\n  %ok = heap.try_alloc_n u32, %n, %d\n  %v = zext.u32 %ok\n  ret %v",
    ] {
        assert!(
            lower_err(&main_ir("u32", body)).contains("no_heap"),
            "{body}"
        );
    }
    for coll in [
        "Vec<u32> = Vec::new()",
        "Map<u32, u32> = Map::new_unseeded()",
    ] {
        let src = format!("#[entry] fn main() -> u32 {{ var v: {coll}; return v.len(); }}");
        let m = compile_with(&src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
        let d = lower(&m, &opts())
            .err()
            .expect("a heap program does not lower");
        assert!(d.msg.contains("no_heap"), "{coll}: {}", d.msg);
        let d = compile_with(&format!("#![cap(no_heap)]\n{src}"), Candidate::A).unwrap_err();
        assert_eq!(d.kind, "capability", "{coll}");
    }
    assert!(
        lower_err(
            "onuri.ir 0\nextern fn @net_accept() -> i32\nentry\nfn @main() -> i32 {\n^entry:\n  %c = call_extern @net_accept()\n  ret %c\n}\n"
        )
        .contains("no implementation on mps2-an385")
    );
    let handler = |n: u32, params: &str| {
        format!(
            "onuri.ir 0\nhandler(interrupt({n}))\nfn @h({params}) -> unit {{\n^entry:\n  ret\n}}\nentry\nfn @main() -> unit {{\n^entry:\n  ret\n}}\n"
        )
    };
    assert!(lower_err(&handler(32, "")).contains("IRQs 0 to 31"));
    assert!(lower_err(&handler(3, "%x: u32")).contains("no parameters"));
    assert!(
        lower_err(&main_ir(
            "u8",
            "  %a = stack.alloc u8\n  %o = const u8 1\n  %r = atomic.rmw add %a, %o, relaxed, system\n  ret %r"
        ))
        .contains("32-bit integers only")
    );
    assert!(
        lower_err(&main_ir(
            "u64",
            "  %a = const u64 16\n  %p = inttoptr %a, ptr<volatile u64, private>\n  %r = volatile.load %p\n  ret %r"
        ))
        .contains("volatile access")
    );
    // No volatile bool (the interpreter has none either).
    assert!(
        lower_err(&main_ir(
            "unit",
            "  %a = const u64 0x40020000\n  %p = inttoptr %a, ptr<volatile bool, private>\n  %t = const bool true\n  volatile.store %p, %t\n  ret"
        ))
        .contains("8 to 32-bit integers only")
    );
    // The IR verifier runs first.
    assert!(
        lower_err(&main_ir(
            "unit",
            "  %v = const u32 0xffffffff\n  switch %v, ^d, -1: ^d\n^d:\n  ret"
        ))
        .contains("does not fit u32")
    );
    assert!(
        lower_err("onuri.ir 0\nfn @main() -> unit {\n^entry:\n  ret\n}\n").contains("no `entry`")
    );
    // A frame must fit the stack (28 KiB).
    assert!(
        lower_err(&main_ir("unit", "  %a = stack.alloc [u8; 28673]\n  ret"))
            .contains("does not fit the stack")
    );
    lower(
        &parse(&main_ir("unit", "  %a = stack.alloc [u8; 28000]\n  ret")).unwrap(),
        &opts(),
    )
    .unwrap();
    // The whole frame counts: the value slot of %a (8 bytes) and the pushed
    // r4/LR (8 bytes) on top of the object, exactly 28 KiB here...
    lower(
        &parse(&main_ir("unit", "  %a = stack.alloc [u8; 28656]\n  ret")).unwrap(),
        &opts(),
    )
    .unwrap();
    // ...and 8 bytes over here.
    assert!(
        lower_err(&main_ir("unit", "  %a = stack.alloc [u8; 28664]\n  ret"))
            .contains("does not fit the stack")
    );
    // A function without `stack.alloc` is checked too: 3600 value slots.
    let body: String = (0..3600)
        .map(|k| format!("  %v{k} = const u32 {k}\n"))
        .collect();
    assert!(lower_err(&main_ir("unit", &(body + "  ret"))).contains("does not fit the stack"));
    // Copying mixed-size scalars needs a constant count.
    let src = "; struct [i8; 9999] = u8, u32\n".to_string()
        + &main_ir(
            "unit",
            "  %a = stack.alloc [i8; 9999]\n  %b = stack.alloc [i8; 9999]\n  %z = const u32 0\n  %n = add.wrap %z, %z\n  copy.bytes %a, %b, %n\n  ret",
        )[11..];
    let mut m = parse(&format!("onuri.ir 0\n{src}")).unwrap();
    substitute_struct(&src, &mut m);
    let Err(e) = lower(&m, &opts()) else {
        panic!("a mixed copy with a computed count lowered")
    };
    assert!(e.msg.contains("needs a constant count"), "{}", e.msg);
    // Globals must fit RAM beside the stack.
    assert!(
        lower_err(&format!(
            "onuri.ir 0\nglobal @g: [u32; 10000] = 0\n{}",
            &main_ir("unit", "  ret")[11..]
        ))
        .contains("at most")
    );
}

/// Runs an image on the simulator: (UART text, exit status) like QEMU.
/// Faults and `UDF` enter the image's HardFault handler, as on QEMU, so
/// its `trap`, `crash` and `stack overflow` reports are the image's own.
fn sim(elf: &[u8], div0_trap: bool) -> Result<(String, i32), String> {
    sim_machine(elf, div0_trap).map(|(out, _)| out)
}

/// [`sim`], also returning the machine as it stopped.
fn sim_machine(
    elf: &[u8],
    div0_trap: bool,
) -> Result<((String, i32), thumb_sim::Machine<thumb_sim::CmsdkUart>), String> {
    use thumb_sim::{Config, Machine, Stop};
    let cfg = Config {
        div0_trap,
        vector_faults: true,
        ..Config::default()
    };
    let mut m = Machine::with_mmio(cfg, thumb_sim::CmsdkUart::uart0());
    m.load_elf(elf).map_err(|e| format!("{e:?}"))?;
    let stop = m.run(50_000_000);
    let out = String::from_utf8_lossy(&m.mmio.out).into_owned();
    match stop {
        Stop::Breakpoint { imm: 0xAB, .. } if m.r[0] == 0x18 => {
            let status = if m.r[1] == 0x2_0026 { 0 } else { 1 };
            Ok(((out, status), m))
        }
        other => Err(format!("{other:?} after {out:?}")),
    }
}

/// RFC-0008: a package of several modules (interp/tests/modules/calc, with a `no_heap`
/// module) runs on the simulator like the interpreter, one image per input, and its
/// exported function keeps its symbol in the ELF symbol table.
#[test]
fn package_runs_on_the_simulator() {
    let dir = repo_root().join("interp/tests/modules/calc");
    let p = onuri_interp::front::modules::compile_dir(&dir, Candidate::A)
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
    let cases = cases_of(&std::fs::read_to_string(dir.join("main.onu")).unwrap());
    assert!(cases.len() >= 4);
    for c in &cases {
        let want = expected(&p.module, Some(c));
        assert_eq!(want.1, 0);
        let img = lower(&p.module, &opts_for(Some(c))).unwrap();
        assert_eq!(sim(&img.elf, false), Ok(want), "{c:?}");
        let syms = cg_thumb::elf::symbols(&img.elf);
        let at = img.symbol("@onuri_mix").unwrap();
        assert_eq!(syms, vec![("onuri_mix".to_string(), at | 1)]);
    }
}

#[test]
fn simulator_matches_the_interpreter() {
    let ps = programs();
    let mut failed = Vec::new();
    for (name, src) in &ps {
        let m = module(src);
        let want = expected(&m, input(src));
        let img = lower(&m, &opts_for(input(src))).unwrap();
        // IR div/rem trap on zero with or without CCR.DIV_0_TRP: the code checks.
        for div0 in [false, true] {
            let got = sim(&img.elf, div0);
            if got.as_ref() != Ok(&want) {
                eprintln!("FAIL {name} (div0_trap {div0}): want {want:?}, got {got:?}");
                failed.push(name.clone());
            }
        }
    }
    failed.dedup();
    eprintln!(
        "{}/{} programs pass on thumb-sim",
        ps.len() - failed.len(),
        ps.len()
    );
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// Runs `qemu-system-arm` on `elf` and returns (stdout, exit status), or None on timeout.
fn qemu(elf: &std::path::Path) -> Option<(String, i32)> {
    qemu_rx(elf, &[], Pace::fixed(0))
}

/// How the host paces UART input: it sends the next byte only when fewer
/// than `window` are unechoed (trace lines [`ECHO`]). With a nonzero `seed`,
/// each byte gets a random window in 1..=`window` and first waits a random
/// 0..`delay` (simulator steps, or microseconds on QEMU), so receive
/// interrupts land at varied points of the main loop. With `at`, the
/// simulator sends a byte only while thread mode is about to run that
/// address.
#[derive(Clone, Copy)]
struct Pace {
    window: usize,
    seed: u64,
    delay: u64,
    at: Option<u32>,
}

impl Pace {
    fn fixed(window: usize) -> Pace {
        Pace {
            window,
            seed: 0,
            delay: 1,
            at: None,
        }
    }
    fn random(window: usize, seed: u64, delay: u64) -> Pace {
        Pace {
            window,
            seed,
            delay,
            at: None,
        }
    }
    /// (window, delay) for the next byte.
    fn next(&mut self) -> (usize, u64) {
        if self.seed == 0 {
            return (self.window, 0);
        }
        // xorshift64
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        let w = 1 + (self.seed % self.window as u64) as usize;
        (w, (self.seed >> 32) % self.delay)
    }
}

/// Runs an image on QEMU with `rx` fed to UART0 through stdin, paced by
/// `pace`. QEMU's UART holds one byte and the chardev waits for it to be
/// read, so no byte is lost on the way in.
fn qemu_rx(elf: &std::path::Path, rx: &[u8], mut pace: Pace) -> Option<(String, i32)> {
    use std::io::{BufRead, BufReader, Write};
    let mut child = Command::new("qemu-system-arm")
        .args(["-M", "mps2-an385", "-display", "none", "-monitor", "none"])
        .args(["-serial", "stdio", "-semihosting", "-kernel"])
        .arg(elf)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("qemu-system-arm must be installed when ONURI_QEMU is set");
    let mut stdin = child.stdin.take().unwrap();
    let stdout = BufReader::new(child.stdout.take().unwrap());
    let (tx, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in stdout.split(b'\n') {
            if tx.send(l.unwrap()).is_err() {
                break;
            }
        }
    });
    let (mut sent, mut echoed) = (0, 0);
    let (mut window, mut delay) = pace.next();
    let mut feed = |echoed: usize, stdin: &mut std::process::ChildStdin| {
        while sent < rx.len() && sent - echoed < window {
            if delay > 0 {
                stdin.flush().unwrap();
                std::thread::sleep(Duration::from_micros(delay));
            }
            stdin.write_all(&rx[sent..=sent]).unwrap();
            sent += 1;
            (window, delay) = pace.next();
        }
        stdin.flush().unwrap();
    };
    feed(0, &mut stdin);
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut out = String::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match lines.recv_timeout(left) {
            Ok(l) => {
                let l = String::from_utf8_lossy(&l).replace('\r', "");
                if l.starts_with(ECHO) {
                    echoed += 1;
                    feed(echoed, &mut stdin);
                }
                out += &l;
                out.push('\n');
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                eprintln!("qemu timed out after {out:?}");
                return None;
            }
        }
    }
    drop(stdin);
    let st = child.wait().unwrap();
    Some((out, st.code().unwrap_or(-1)))
}

/// One function of 1200 32-bit constants and adds: over 16 KiB of code.
fn big_ir() -> String {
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

#[test]
fn functions_over_16_kib() {
    let m = parse(&big_ir()).unwrap();
    let img = lower(&m, &opts()).unwrap();
    let main = img.symbol("@main").unwrap();
    assert!(img.elf.len() as u32 - main > 16 * 1024, "{}", img.elf.len());
    assert_eq!(sim(&img.elf, false), Ok(expected(&m, None)));
}

/// A fault that is not a trap: LDREX at an odd address (UNALIGNED UsageFault).
fn crash_program() -> Module {
    parse(&main_ir(
        "u32",
        "  %a = const u64 0x20000101\n  %p = inttoptr %a, ptr<u32, private>\n  %o = const u32 1\n  %r = atomic.rmw add %p, %o, relaxed, system\n  ret %r",
    ))
    .unwrap()
}

#[test]
fn a_crash_is_not_a_trap_on_the_simulator() {
    let img = lower(&crash_program(), &opts()).unwrap();
    assert_eq!(sim(&img.elf, false), Ok(("crash\n".to_string(), 1)));
}

#[test]
fn qemu_matches_the_interpreter() {
    if std::env::var_os("ONURI_QEMU").is_none() {
        eprintln!("skipped: set ONURI_QEMU=1 to run the QEMU oracle (needs qemu-system-arm)");
        return;
    }
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("qemu-thumb");
    std::fs::create_dir_all(&dir).unwrap();
    let ps = programs();
    let write = |name: &str, img: Image| {
        let path = dir.join(format!("{name}.elf"));
        std::fs::write(&path, &img.elf).unwrap();
        path
    };
    let mut jobs: Vec<_> = ps
        .iter()
        .map(|(name, src)| {
            let m = module(src);
            let want = expected(&m, input(src));
            let img = lower(&m, &opts_for(input(src))).unwrap();
            (name.clone(), write(name, img), want)
        })
        .collect();
    // Stack overflows must hit the MPU guard and report, on QEMU too.
    for (name, m, input) in deep_programs() {
        let img = lower(&m, &opts_for(Some(&input))).unwrap();
        jobs.push((name.clone(), write(&name, img), stack_overflow()));
    }
    let img = lower(&down_program(), &opts()).unwrap();
    jobs.push(("down".into(), write("down", img), stack_overflow()));
    // One QEMU per core: the suite has over a thousand images.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failed = std::sync::Mutex::new(Vec::new());
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..cores {
            s.spawn(|| {
                while let Some((name, path, want)) =
                    jobs.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    match qemu(path) {
                        Some(got) if &got == want => {}
                        got => {
                            eprintln!("FAIL {name}: want {want:?}, got {got:?}");
                            failed.lock().unwrap().push(name.clone());
                        }
                    }
                }
            });
        }
    });
    let mut failed = failed.into_inner().unwrap();
    // The fault handler tells a crash from a trap.
    let path = dir.join("crash.elf");
    std::fs::write(&path, lower(&crash_program(), &opts()).unwrap().elf).unwrap();
    let got = qemu(&path);
    if got != Some(("crash\n".to_string(), 1)) {
        eprintln!("FAIL crash: got {got:?}");
        failed.push("crash".into());
    }
    eprintln!(
        "{}/{} programs pass on QEMU",
        jobs.len() + 1 - failed.len(),
        jobs.len() + 1
    );
    assert!(failed.is_empty(), "failed: {failed:?}");
}

// ------------------------------------------------------------ L1 and L2 litmus

const L2: &str = include_str!("../../litmus/embedded/l2-ring.a.onu");
/// Trace line prefixes: L2 echoes a byte to the UART data register and reports `dropped`.
const ECHO: &str = "W 40011004 ";
const STAT: &str = "W 40020000 ";

/// What the spec fixes for an L2 run, whatever the interrupt timing: the
/// echoed bytes in order and the last `dropped` reported. The run must halt.
fn l2_result(trace: &str) -> (Vec<u8>, u32) {
    let hex = |l: &str, p: &str| u32::from_str_radix(&l[p.len()..], 16).unwrap();
    assert!(trace.ends_with("halt\n"), "{trace}");
    let echoed = trace
        .lines()
        .filter(|l| l.starts_with(ECHO))
        .map(|l| hex(l, ECHO) as u8)
        .collect();
    let dropped = trace
        .lines()
        .rev()
        .find(|l| l.starts_with(STAT))
        .map_or(0, |l| hex(l, STAT));
    (echoed, dropped)
}

fn l2_bytes(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 + i / 256) as u8).collect()
}

/// The interpreter's L2 run (see `EmbeddedHost::uart`), as an MMIO trace.
fn l2_interp(src: &str, rx: &[u8], every: u64, burst: usize, seed: u64) -> (Vec<u8>, u32) {
    let m = checked(compile_with(src, Candidate::A).unwrap());
    let mut vm = Machine::new(&m, EmbeddedHost::uart(rx.to_vec(), every, burst, seed)).unwrap();
    assert_eq!(vm.run_entry().unwrap(), Outcome::Halted);
    let mut trace: String = vm
        .host
        .mmio_log
        .iter()
        .filter(|e| e.write)
        .map(|e| format!("W {:08x} {:08x}\n", e.addr, e.value))
        .collect();
    trace += "halt\n";
    l2_result(&trace)
}

/// `m` after the capability checker (E1-E3, E8: shared state between a
/// handler and main is atomic or in `critical`), which `compile_with` and
/// `lower` do not run.
fn checked(m: Module) -> Module {
    onuri_interp::check::check(&m).unwrap_or_else(|d| panic!("{d:?}"));
    m
}

#[test]
fn l2_without_critical_fails_the_capability_check() {
    // Negative (E8): the handler writes a ring slot outside `critical`.
    let racy = L2.replace("critical { buf[h % 8] = b; }", "buf[h % 8] = b;");
    assert_ne!(racy, L2);
    let m = compile_with(&racy, Candidate::A).unwrap();
    let err = onuri_interp::check::check(&m).unwrap_err();
    assert!(format!("{err:?}").contains("critical"), "{err:?}");
}

/// L2 with main held in a busy loop after `uart_start`, interrupts on,
/// until the handler has taken `n` bytes (in the ring or dropped): a burst
/// of more than 8 overflows the ring whatever the I/O timing.
fn l2_held(n: usize) -> String {
    let start = "    uart_start(2);\n";
    assert!(L2.contains(start));
    L2.replace(
        start,
        &format!(
            "{start}    while (head.load() -% tail.load()) +% dropped.load() < {n}u32 {{ }}\n"
        ),
    )
}

fn l2_image(src: &str, rx_len: usize) -> Image {
    let m = checked(compile_with(src, Candidate::A).unwrap());
    let o = Options {
        uart_rx: rx_len as u32,
        ..opts()
    };
    lower(&m, &o).unwrap()
}

/// `thumb-sim` with UART0 and the interpreter's GPIO-like window (writes logged).
struct Board {
    uart: thumb_sim::CmsdkUart,
    gpio: Vec<(u32, u32)>,
}

impl thumb_sim::Mmio for Board {
    fn read(&mut self, addr: u32, size: u32) -> Option<u32> {
        if (0x4002_0000..0x4002_1000).contains(&addr) {
            return Some(0);
        }
        self.uart.read(addr, size)
    }
    fn write(&mut self, addr: u32, size: u32, value: u32) -> bool {
        if (0x4002_0000..0x4002_1000).contains(&addr) {
            self.gpio.push((addr, value));
            return true;
        }
        self.uart.write(addr, size, value)
    }
}

fn board(elf: &[u8]) -> thumb_sim::Machine<Board> {
    let uart = thumb_sim::CmsdkUart::uart0();
    let b = Board {
        uart,
        gpio: Vec::new(),
    };
    let mut m = thumb_sim::Machine::with_mmio(thumb_sim::Config::default(), b);
    m.load_elf(elf).unwrap();
    m
}

/// What a simulator L2 run gives besides its UART0 text.
struct SimRun {
    out: String,
    /// Receive interrupts: entries of the UART RX exception (IRQ 0).
    irqs: u64,
    /// Most steps from the UART RX exception's entry to the return of the
    /// program's handler (IRQ 2) it pends: instructions plus the two
    /// exception entries.
    handler_max: u64,
    /// Measurement windows that closed (one per receive interrupt if the
    /// handler's exception number is right).
    windows: u64,
    /// Thread-mode addresses where receive interrupts were taken.
    irq_pcs: std::collections::HashSet<u32>,
}

/// The run's worst-case handler time, if every receive interrupt was timed.
fn handler_time(run: &SimRun) -> Result<u64, String> {
    if run.windows != run.irqs || run.handler_max == 0 {
        return Err(format!(
            "{} of {} interrupts timed, max {}",
            run.windows, run.irqs, run.handler_max
        ));
    }
    Ok(run.handler_max)
}

/// Exception numbers of the UART RX runtime handler (IRQ 0) and of L2's
/// `on_rx` (`handler(interrupt(2))`).
const EXC_UART: u32 = 16;
const EXC_ON_RX: u32 = 18;

/// [`qemu_rx`] on the simulator: the host feeds `rx` paced by `pace`, and
/// pends IRQ 0 while the UART's receive line is high (level-sensitive, so
/// not while its handler runs). Returns the run if it halted.
fn sim_rx(m: thumb_sim::Machine<Board>, rx: &[u8], pace: Pace) -> Result<SimRun, String> {
    sim_rx_exc(m, rx, pace, EXC_ON_RX)
}

/// [`sim_rx`], timing handlers up to the return of exception `on_rx`.
fn sim_rx_exc(
    mut m: thumb_sim::Machine<Board>,
    rx: &[u8],
    mut pace: Pace,
    on_rx: u32,
) -> Result<SimRun, String> {
    use thumb_sim::Stop;
    let (mut sent, mut echoed, mut seen) = (0, 0, 0);
    let (mut window, delay) = pace.next();
    let mut ready_at = m.steps + delay;
    let mut run = SimRun {
        out: String::new(),
        irqs: 0,
        handler_max: 0,
        windows: 0,
        irq_pcs: Default::default(),
    };
    let mut span: Option<u64> = None;
    for _ in 0..200_000_000 {
        let out = &m.mmio.uart.out;
        if out.len() > seen {
            seen = out.len();
            if out[seen - 1] == b'\n' {
                let start = out[..seen - 1]
                    .iter()
                    .rposition(|&c| c == b'\n')
                    .map_or(0, |i| i + 1);
                echoed += out[start..].starts_with(ECHO.as_bytes()) as usize;
            }
        }
        let (pc, before) = (m.r[15], m.ipsr);
        if sent < rx.len()
            && sent - echoed < window
            && m.steps >= ready_at
            && pace.at.is_none_or(|a| a == pc && before == 0)
            && m.mmio.uart.receive(rx[sent])
        {
            sent += 1;
            let (w, delay) = pace.next();
            (window, ready_at) = (w, m.steps + delay);
        }
        if m.mmio.uart.rx_irq() && m.ipsr != EXC_UART {
            m.pend_irq(0);
        }
        let step = m.step();
        if before != EXC_UART && m.ipsr == EXC_UART {
            run.irqs += 1;
            if before == 0 {
                run.irq_pcs.insert(pc);
            }
            span = Some(0);
        }
        if let Some(n) = span.as_mut() {
            *n += 1;
            if before == on_rx && m.ipsr != on_rx {
                run.handler_max = run.handler_max.max(*n);
                run.windows += 1;
                span = None;
            }
        }
        match step {
            Ok(()) => {}
            Err(Stop::Breakpoint { imm: 0xAB, .. }) if m.r[0] == 0x18 => {
                run.out = String::from_utf8_lossy(&m.mmio.uart.out).into_owned();
                return Ok(run);
            }
            Err(stop) => return Err(format!("{stop:?} after {sent} bytes sent")),
        }
    }
    Err("step limit".into())
}

#[test]
fn l2_interpreter_reports_what_the_spec_fixes() {
    // No loss below capacity, whatever the interrupt timing.
    let rx = l2_bytes(300);
    for seed in [1, 4] {
        assert_eq!(l2_interp(L2, &rx, 40, 1, seed), (rx.clone(), 0));
    }
    // A burst of 20 into the ring of 8 with main stopped: the newest 12 are dropped.
    let rx = l2_bytes(20);
    let burst = (rx[..8].to_vec(), 12);
    assert_eq!(l2_interp(L2, &rx, 0, 20, 1), burst);
    // So does main held until all 20 came (an interrupt before each of its steps).
    assert_eq!(l2_interp(&l2_held(20), &rx, 1, 1, 1), burst);
}

/// The overflow policy, for runs whose interrupt timing is not fixed: what
/// main echoes is the input with some bytes left out, never reordered or
/// duplicated; the first 8 (a ring's worth) always get in; every byte is
/// either echoed or counted as dropped.
fn obeys_overflow_policy(rx: &[u8], (echoed, dropped): &(Vec<u8>, u32)) -> bool {
    let mut rest = rx.iter();
    echoed.iter().all(|b| rest.any(|x| x == b))
        && echoed.starts_with(&rx[..8])
        && echoed.len() + *dropped as usize == rx.len()
}

#[test]
fn overflow_policy_check_rejects_bad_runs() {
    let rx = l2_bytes(20);
    let good = (rx[..8].to_vec(), 12);
    assert!(obeys_overflow_policy(&rx, &good));
    let mut swapped = good.0.clone();
    swapped.swap(2, 3);
    assert!(!obeys_overflow_policy(&rx, &(swapped, 12)), "reordered");
    assert!(!obeys_overflow_policy(&rx, &(good.0.clone(), 11)), "lost");
    let dup = [&rx[..8], &rx[7..8]].concat();
    assert!(!obeys_overflow_policy(&rx, &(dup, 11)), "duplicated");
}

/// L2's input size for the stage 1+ criterion (domains/embedded/VALUES.md).
const L2_BYTES: usize = 10_000;
/// Bound on [`SimRun::handler_max`]: steps from the UART RX exception's
/// entry to the return of `on_rx`, on the traced image the tests run (its
/// volatile accesses go through the trace remap). Both handlers are
/// straight-line code apart from `on_rx`'s two paths, which the runs below
/// both take: every store takes 148 steps and every drop 116. The bound is
/// deliberately 2 above the measured 148, a regression guard rather than
/// headroom. The traced image's handler does more work than an untraced
/// one would, so the figure is conservative.
const HANDLER_BOUND: u64 = 150;

#[test]
fn l2_on_the_simulator_matches_the_interpreter() {
    // Fed one byte at a time, and up to 7 ahead: nothing is lost. (A byte is
    // echoed before main frees its slot, so 7 unechoed bytes can mean 8 in
    // the ring; a window of 8 can overflow it, as a later test shows.)
    for (n, window) in [(64, 1), (300, 7)] {
        let rx = l2_bytes(n);
        let img = l2_image(L2, n);
        let got = l2_result(
            &sim_rx(board(&img.elf), &rx, Pace::fixed(window))
                .unwrap()
                .out,
        );
        assert_eq!(got, l2_interp(L2, &rx, 40, 1, 9), "window {window}");
        assert_eq!(got, (rx, 0));
    }
    // All 20 at once: each byte arrives as soon as the previous one is read,
    // so the handler starves main like the interpreter's 20-interrupt burst.
    let rx = l2_bytes(20);
    let got = l2_result(
        &sim_rx(board(&l2_image(L2, 20).elf), &rx, Pace::fixed(20))
            .unwrap()
            .out,
    );
    assert_eq!(got, l2_interp(L2, &rx, 0, 20, 1));
    assert!(obeys_overflow_policy(&rx, &got));
}

#[test]
fn l2_10000_interrupts_on_the_simulator() {
    // Stage 1+: no lost or duplicated byte across 10,000 receive interrupts
    // at varied points, with the worst-case handler time measured.
    let rx = l2_bytes(L2_BYTES);
    let pace = Pace::random(7, 0x9E37_79B9, 300);
    let run = sim_rx(board(&l2_image(L2, L2_BYTES).elf), &rx, pace).unwrap();
    let got = l2_result(&run.out);
    assert_eq!(got, (rx.clone(), 0));
    assert_eq!(got, l2_interp(L2, &rx, 40, 1, 9));
    assert_eq!(run.irqs, L2_BYTES as u64);
    // The interrupts hit main all over its loop, not just in wfi.
    assert!(run.irq_pcs.len() >= 20, "{:?}", run.irq_pcs);
    // The drop path, deterministically: main held while a burst comes in.
    let rx = l2_bytes(20);
    let held = sim_rx(board(&l2_image(&l2_held(20), 20).elf), &rx, Pace::fixed(20)).unwrap();
    let got = l2_result(&held.out);
    assert_eq!(got, (rx[..8].to_vec(), 12));
    assert!(obeys_overflow_policy(&rx, &got));
    let max = handler_time(&run)
        .unwrap()
        .max(handler_time(&held).unwrap());
    eprintln!(
        "L2 on thumb-sim: {L2_BYTES} bytes, {} interrupts at {} distinct points; worst-case handler {max} steps (bound {HANDLER_BOUND}); overflow run {} echoed, {} dropped",
        run.irqs,
        run.irq_pcs.len(),
        got.0.len(),
        got.1
    );
    assert!(max <= HANDLER_BOUND, "{max}");
}

#[test]
fn handler_time_rejects_a_wrong_exception_number() {
    // Negative: timing up to the return of an exception that never runs
    // (IRQ 1 instead of on_rx's IRQ 2) closes no window, so no time.
    let rx = l2_bytes(16);
    let img = l2_image(L2, rx.len());
    let ok = sim_rx(board(&img.elf), &rx, Pace::fixed(1)).unwrap();
    assert!(handler_time(&ok).is_ok());
    let bad = sim_rx_exc(board(&img.elf), &rx, Pace::fixed(1), EXC_ON_RX - 1).unwrap();
    assert!(handler_time(&bad).is_err());
}

#[test]
fn l2_window_of_8_can_overflow_the_ring() {
    // Negative: the host may run 8 ahead only if main frees a slot before it
    // echoes. It does not, so byte 8 finds the ring full and is dropped.
    let rx = l2_bytes(300);
    let got = l2_result(
        &sim_rx(board(&l2_image(L2, 300).elf), &rx, Pace::fixed(8))
            .unwrap()
            .out,
    );
    assert_ne!(got, (rx.clone(), 0));
    assert!(obeys_overflow_policy(&rx, &got), "{got:?}");
}

#[test]
fn l2_waits_for_bytes_the_host_never_sends() {
    // The image expects 5 bytes and gets 4: it sleeps with nothing to wake it.
    let rx = l2_bytes(4);
    let err = sim_rx(board(&l2_image(L2, 5).elf), &rx, Pace::fixed(1))
        .err()
        .unwrap();
    assert!(err.starts_with("Asleep"), "{err}");
    // And with no bytes expected, the first wfi halts with nothing echoed.
    let out = sim_rx(board(&l2_image(L2, 0).elf), &[], Pace::fixed(1))
        .unwrap()
        .out;
    assert_eq!(l2_result(&out), (vec![], 0));
}

/// Address of the first halfword `hw` at or after `from` (the image's code is
/// small: a scan of 4 KiB is enough).
fn find_hw(m: &mut thumb_sim::Machine<Board>, from: u32, hw: u16) -> u32 {
    (from..from + 4096)
        .step_by(2)
        .find(|&a| (m.read_u32(a & !3).unwrap() >> (8 * (a & 2))) as u16 == hw)
        .unwrap()
}

#[test]
fn l2_wfi_masks_the_check_before_sleeping() {
    // Each byte arrives just as main reaches the WFI instruction in `@wfi`,
    // after its "byte since the last wfi?" check. CPSID holds the interrupt
    // off; WFI wakes on it and the byte is handled.
    const CPSID: u16 = 0xB672;
    const WFI: u16 = 0xBF30;
    const NOP: u16 = 0xBF00;
    let rx = l2_bytes(16);
    let img = l2_image(L2, rx.len());
    let run = |nop_cpsid: bool| {
        let mut m = board(&img.elf);
        let routine = img.symbol("wfi").unwrap();
        let cpsid = find_hw(&mut m, routine, CPSID);
        let wfi = find_hw(&mut m, cpsid, WFI);
        if nop_cpsid {
            m.write_bytes(cpsid, &NOP.to_le_bytes()).unwrap();
        }
        let pace = Pace {
            at: Some(wfi),
            ..Pace::fixed(1)
        };
        sim_rx(m, &rx, pace)
    };
    let got = l2_result(&run(false).unwrap().out);
    assert_eq!(got, (rx.clone(), 0));
    // Negative: without CPSID the handler runs between the check and WFI,
    // and WFI then sleeps on a byte main never sees (a lost wakeup).
    let err = run(true).err().unwrap();
    assert!(err.starts_with("Asleep"), "{err}");
}

#[test]
fn l2_on_qemu_matches_the_interpreter() {
    if std::env::var_os("ONURI_QEMU").is_none() {
        eprintln!("skipped: set ONURI_QEMU=1 to run L2 on QEMU (needs qemu-system-arm)");
        return;
    }
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("qemu-thumb");
    std::fs::create_dir_all(&dir).unwrap();
    let run = |src: &str, name: &str, n: usize, pace: Pace| {
        let rx = l2_bytes(n);
        let path = dir.join(format!("l2-{name}-{n}.elf"));
        std::fs::write(&path, l2_image(src, n).elf).unwrap();
        let t = Instant::now();
        let (out, status) = qemu_rx(&path, &rx, pace).expect("QEMU run");
        assert_eq!(status, 0, "{out}");
        eprintln!("L2 {name} on QEMU: {n} bytes in {:.1?}", t.elapsed());
        (rx, l2_result(&out))
    };
    let (rx, got) = run(L2, "lockstep", 64, Pace::fixed(1));
    assert_eq!(got, (rx, 0));
    // 10,000 bytes, each up to 7 ahead of the echoes after a random 0-200 us
    // wait, so the interrupts land at varied points of main's loop.
    let (rx, got) = run(L2, "random", L2_BYTES, Pace::random(7, 0x9E37_79B9, 200));
    assert_eq!(got, l2_interp(L2, &rx, 40, 1, 9));
    assert_eq!(got, (rx, 0));
    // Overflow: main held until the handler has taken all 20 bytes, so the
    // ring overflows whatever QEMU's I/O timing.
    let (rx, got) = run(&l2_held(20), "held", 20, Pace::fixed(20));
    assert_eq!(got, (rx[..8].to_vec(), 12));
    assert!(got.1 > 0 && obeys_overflow_policy(&rx, &got), "{got:?}");
    eprintln!(
        "L2 passes on QEMU ({L2_BYTES} bytes; overflow run: {} echoed, {} dropped)",
        got.0.len(),
        got.1
    );
}
/// Bytes the ELF loads (PT_LOAD file sizes): the image's flash footprint.
fn loadable_bytes(elf: &[u8]) -> u32 {
    let (phoff, phnum) = (
        u32_at(elf, 28) as usize,
        u16::from_le_bytes([elf[44], elf[45]]),
    );
    (0..phnum as usize)
        .map(|i| phoff + 32 * i)
        .filter(|&p| u32_at(elf, p) == 1)
        .map(|p| u32_at(elf, p + 16))
        .sum()
}

fn l1_modules() -> [(&'static str, Module); 2] {
    [
        ("l1-blink.oir", checked(module(&Src::Ir(L1.into())))),
        (
            "l1-blink.onu",
            checked(module(&Src::Onu(include_str!(
                "../../litmus/embedded/l1-blink.onu"
            )))),
        ),
    ]
}

const L1: &str = include_str!("../../litmus/embedded/l1-blink.oir");

/// L1 options for the simulator: 4 ticks, a fast clock, no trace.
fn l1_opts() -> Options {
    Options {
        max_ticks: 4,
        cycles_per_ms: 1,
        ..Options::default()
    }
}

#[test]
fn l1_image_is_at_most_4_kib() {
    // VALUES.md asks for Cortex-M0+ or RV32; stage 1's target is Cortex-M3
    // (mps2-an385, docs/adr/0004), so this is the M3 image.
    for (name, m) in l1_modules() {
        let n = loadable_bytes(&lower(&m, &Options::default()).unwrap().elf);
        eprintln!("{name}: {n} loadable bytes");
        assert!(n <= 4096, "{name}: {n} bytes");
    }
    // The measure sees a big image.
    let big = lower(&parse(&big_ir()).unwrap(), &opts()).unwrap();
    assert!(loadable_bytes(&big.elf) > 16 * 1024);
}

/// RAM an image uses in a simulator run to halt: its static RAM plus the
/// stack's high-water mark (lowest SP, exception frames included).
fn ram_use(img: &Image) -> (u32, u32) {
    let mut m = board(&img.elf);
    let mut low = m.r[13];
    for _ in 0..1_000_000 {
        match m.step() {
            Ok(()) => low = low.min(m.r[13]),
            Err(thumb_sim::Stop::Breakpoint { imm: 0xAB, .. }) => {
                return (img.ram_bytes, cg_thumb::elf::INITIAL_SP - low);
            }
            Err(e) => panic!("{e:?}"),
        }
    }
    panic!("step limit")
}

#[test]
fn l1_ram_is_at_most_1_kib() {
    for (name, m) in l1_modules() {
        let (stat, stack) = ram_use(&lower(&m, &l1_opts()).unwrap());
        eprintln!(
            "{name}: {} bytes RAM ({stat} static, {stack} stack)",
            stat + stack
        );
        assert!(stat + stack <= 1024, "{name}");
    }
    // Negative: the measure sees globals and the stack.
    let tail = &main_ir("unit", "  ret")[11..];
    let globals = format!("onuri.ir 0\nglobal @g: [u32; 300] = 0\n{tail}");
    let (stat, _) = ram_use(&lower(&parse(&globals).unwrap(), &opts()).unwrap());
    assert!(stat > 1024, "{stat}");
    let stack = main_ir("unit", "  %p = stack.alloc [u32; 300]\n  ret");
    let (_, stack) = ram_use(&lower(&parse(&stack).unwrap(), &opts()).unwrap());
    assert!(stack > 1024, "{stack}");
}

/// Runs an L1-like IR program on the simulator and counts, for each
/// main-loop iteration, the thread-mode instructions between `@wfi`
/// returning and the next call to it, and the LED values written. Fails if
/// one of those instructions lies outside `@main` (a runtime routine or
/// another function).
fn l1_loop_steps(src: &str, o: &Options) -> Result<(Vec<u64>, Vec<u32>), String> {
    let m = checked(parse(src).unwrap());
    let img = lower(&m, o).unwrap();
    let main = img.symbol("@main").unwrap();
    let wfi = img.symbol("wfi").unwrap();
    let end = img.ends.iter().find(|e| e.0 == "@main").unwrap().1;
    assert!(main < end && end <= loadable_bytes(&img.elf));
    let mut sim = board(&img.elf);
    let (mut iters, mut in_wfi) = (Vec::new(), false);
    for _ in 0..1_000_000 {
        let pc = sim.r[15];
        if sim.ipsr == 0 {
            if pc == wfi {
                in_wfi = true;
                iters.push(0);
            } else if (main..end).contains(&pc) {
                in_wfi = false;
            } else if !in_wfi && !iters.is_empty() {
                return Err(format!("main loop runs {pc:#x}, outside @main"));
            }
            if !in_wfi && let Some(n) = iters.last_mut() {
                *n += 1;
            }
        }
        if let Err(stop) = sim.step() {
            assert!(matches!(
                stop,
                thumb_sim::Stop::Breakpoint { imm: 0xAB, .. }
            ));
            // The first entry counts startup; the last ends in halt.
            let leds = sim.mmio.gpio.iter().map(|w| w.1).collect();
            return Ok((iters[1..iters.len() - 1].to_vec(), leds));
        }
    }
    Err("step limit".into())
}

#[test]
fn l1_main_loop_has_no_runtime_steps() {
    // E5/A6: the loop is the IR's wfi call, flag load, zero-extend and LED
    // store, and its branch back: nothing the runtime adds. The naive
    // code generator spends at most 4 instructions per IR instruction (6 in
    // the loop, counting the call and the branch).
    let o = l1_opts();
    let (iters, leds) = l1_loop_steps(L1, &o).unwrap();
    eprintln!("L1 main loop: {iters:?} instructions per iteration");
    assert_eq!(iters.len(), 3);
    assert!(iters.iter().all(|&n| n == iters[0] && n <= 24), "{iters:?}");
    assert_eq!(leds, [1, 0, 1, 0]);
    // Trace mode adds a runtime routine to every store: the check sees it.
    let traced = Options {
        trace: true,
        ..o.clone()
    };
    let err = l1_loop_steps(L1, &traced).unwrap_err();
    assert!(err.contains("outside @main"), "{err}");
    // So does a call to a function placed after @main.
    let call = "    call_extern @wfi()\n";
    let after = L1.replace(call, &format!("{call}    call @pad()\n"))
        + "\ncap(no_heap)\nfn @pad() -> unit {\n^entry:\n    ret\n}\n";
    let err = l1_loop_steps(&after, &o).unwrap_err();
    assert!(err.contains("outside @main"), "{err}");
}

/// A task pool is a global array of structs initialized from `0`; a `bool` field in it starts
/// false on every backend (RFC-0003 task state).
#[test]
fn struct_global_with_a_bool_field_lowers() {
    let src = "
fn never(w: Waker) -> Option<u32> { return None; }
#[tasks(2)] async fn t(k: u32) {
    var seen = false;
    let x = await never();
    seen = true;
}
#[entry] fn main() {
    t::start(0, 1);
    let p = t::poll(0, Waker { slot: 0, gen: 1 });
    t::cancel(0);
}";
    let m = compile_with(src, Candidate::A).unwrap();
    let g = m.globals.iter().find(|g| g.name == "@t.tasks").unwrap();
    assert!(format!("{:?}", g.ty).contains("Bool"), "{:?}", g.ty);
    lower(&m, &opts()).unwrap();
    let mut vm = Machine::new(&m, EmbeddedHost::new(1)).unwrap();
    vm.run_entry().unwrap();
}

/// RAM above the stack (runtime state, globals, input words, GPIO shadow) as words.
fn data_ram<M: thumb_sim::Mmio>(m: &mut thumb_sim::Machine<M>) -> Vec<u32> {
    use cg_thumb::lower::{DATA_BASE, RAM_BASE};
    (DATA_BASE..RAM_BASE + 0x1_0000)
        .step_by(4)
        .map(|a| m.read_u32(a).unwrap())
        .collect()
}

/// Runs `img` on the simulator expecting a stack overflow: the run ends in
/// the fault handler's report, SP is below RAM (the guard faulted), and RAM
/// above the stack is as it was when `@main` started.
fn assert_overflows(name: &str, img: &Image) {
    let mut start =
        thumb_sim::Machine::with_mmio(thumb_sim::Config::default(), thumb_sim::CmsdkUart::uart0());
    start.load_elf(&img.elf).unwrap();
    let main = img.symbol("@main").unwrap();
    while start.r[15] != main {
        start.step().unwrap();
    }
    let before = data_ram(&mut start);
    // It is the MPU guard that stops the stack, not the simulator's bus
    // fault (on QEMU, mps2-an385's "RESERVED" range below RAM ignores writes).
    let guard = start.run(50_000_000);
    let below = cg_thumb::lower::RAM_BASE - cg_thumb::lower::STACK_BYTES;
    assert!(
        matches!(guard, thumb_sim::Stop::Fault { fault: thumb_sim::Fault::MemManage { addr }, .. }
            if (below..cg_thumb::lower::RAM_BASE).contains(&addr)),
        "{name}: {guard:?}"
    );
    for div0 in [false, true] {
        let (got, mut m) = sim_machine(&img.elf, div0).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(got, stack_overflow(), "{name}");
        assert_eq!(m.ipsr, 3, "{name}: ends in HardFault");
        assert!(
            m.r[13] < cg_thumb::lower::RAM_BASE,
            "{name}: SP {:#x}",
            m.r[13]
        );
        assert!(
            data_ram(&mut m) == before,
            "{name}: RAM above the stack changed"
        );
    }
}

/// The inputs in [`DEEP_INPUTS`] overflow the stack: a deterministic report,
/// nothing above the stack overwritten.
#[test]
fn deep_inputs_overflow_the_stack() {
    for (name, m, input) in deep_programs() {
        assert_overflows(&name, &lower(&m, &opts_for(Some(&input))).unwrap());
    }
}

/// Unbounded recursion next to globals (not `no_heap`, so the capability
/// checker's stack bound does not apply): the guard catches it before the
/// globals change, with and without trace mode. (Overflow while stacking
/// an exception frame is covered by thumb-sim's own tests.)
#[test]
fn recursion_cannot_reach_the_globals() {
    let m = down_program();
    assert_overflows("down", &lower(&m, &opts()).unwrap());
    assert_overflows("down (no trace)", &lower(&m, &Options::default()).unwrap());
}

/// The shared files left out are exactly the ones cg-thumb rejects, for the
/// reason given: a file that starts to lower must join the oracle.
#[test]
fn shared_skips_are_rejected() {
    let files = shared_files();
    for (name, _) in SHARED_SKIP {
        assert!(
            files.iter().any(|(n, ..)| n == name),
            "{name} is not a shared program"
        );
    }
    for (name, m, _) in &files {
        let skip = SHARED_SKIP.iter().find(|(n, _)| n == name);
        match (lower(m, &opts()), skip) {
            (Ok(_), None) => {}
            (Err(d), Some((_, why))) => assert!(d.msg.contains(why), "{name}: {}", d.msg),
            (Ok(_), Some(_)) => panic!("{name} lowers now: remove it from SHARED_SKIP"),
            (Err(d), None) => panic!("{name}: {}", d.msg),
        }
    }
}

// ---------------------------------------------------------------- the encoder in Onuri

/// ADR-0010 criterion 3b: the inputs of the Onuri encoder (`selfhost/thumb2`): the assembler
/// stream of every oracle image, then the assembler cases and the instruction sweep. Returns
/// the cases and (programs, images, instructions in the images).
fn selfhost_cases() -> (Vec<selfhost::Case>, [usize; 3]) {
    let ps = programs();
    let progs: HashSet<&str> = ps.iter().map(|(n, _)| program_of(n)).collect();
    let mut insts = 0;
    let mut cases: Vec<selfhost::Case> = ps
        .iter()
        .map(|(name, src)| {
            let m = module(src);
            let (img, t) = lower_traced(&m, &opts_for(input(src)))
                .unwrap_or_else(|d| panic!("{name}: {}", d.to_json()));
            insts += selfhost::instructions(&t.words);
            selfhost::image_case(name, &img, t)
        })
        .collect();
    let counts = [progs.len(), ps.len(), insts];
    cases.extend(selfhost::asm_cases());
    // A native run takes its input on the command line: keep each sweep part small.
    cases.extend(selfhost::sweep_cases(1000));
    (cases, counts)
}

fn selfhost_report(how: &str, counts: [usize; 3], results: &[(String, Vec<u32>, Vec<u32>)]) {
    selfhost::check(results, how);
    let [progs, images, insts] = counts;
    eprintln!(
        "selfhost thumb2 ({how}): {images} images of {progs} oracle programs ({insts} instructions), \
         {} other cases and {} swept instructions match the Rust encoder",
        results.len() - images,
        selfhost::sweep().len()
    );
}

#[test]
fn selfhost_encoder_on_the_interpreter_matches_rust() {
    let (cases, counts) = selfhost_cases();
    let results = selfhost::run_interpreter(&selfhost::encoder(), &cases);
    selfhost_report("interpreter", counts, &results);
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn selfhost_encoder_on_x86_64_matches_rust() {
    let (cases, counts) = selfhost_cases();
    let results = selfhost::run_x86_64(&selfhost::encoder(), &cases);
    selfhost_report("x86-64", counts, &results);
}

/// The cases beyond the oracle images reach every error the Rust encoder and assembler report
/// (the images themselves all assemble), and the sweep has both widths of every form that has
/// two.
#[test]
fn selfhost_cases_cover_every_error() {
    let mut kinds = HashSet::new();
    for c in selfhost::asm_cases() {
        if c.want[0] == 1 {
            kinds.insert(c.want[1]);
        }
    }
    let (mut ok, mut sizes) = (0, HashSet::new());
    for i in selfhost::sweep() {
        match cg_thumb::try_encode(&i) {
            Ok(b) => {
                ok += 1;
                sizes.insert((cg_thumb::inst_to_words(&i)[0], b.len()));
            }
            Err(e) => {
                kinds.insert(match e {
                    cg_thumb::Error::BadReg(_) => 1,
                    cg_thumb::Error::BadImm(_) => 2,
                    cg_thumb::Error::BadOffset(_) => 3,
                    cg_thumb::Error::BadRegList(_) => 4,
                    other => panic!("{other:?}"),
                });
            }
        }
    }
    assert_eq!(kinds, (1..=6).collect(), "error kinds reached");
    assert!(ok > 10_000, "{ok} valid swept instructions");
    // Dp, Mov, Mvn, Shift, Mul, Cmp, B, Mem, LdrLit, Push and Pop have 16- and 32-bit forms.
    for v in [0, 1, 2, 5, 6, 11, 12, 16, 17, 18, 19] {
        assert!(
            sizes.contains(&(v, 2)) && sizes.contains(&(v, 4)),
            "variant {v}"
        );
    }
}
