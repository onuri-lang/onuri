//! v0 frontend: surface syntax → IR v0 → interpreter.

use onuri_interp::check::check;
use onuri_interp::front::compile;
use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{Machine, Outcome, Val};

fn run(src: &str) -> Result<Outcome, onuri_interp::Diag> {
    let m = compile(src)?;
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    vm.run_entry()
}

fn ret_u32(src: &str) -> u64 {
    match run(src).unwrap() {
        Outcome::Returned(Val::Int { v, .. }) => v,
        o => panic!("{o:?}"),
    }
}

fn compile_err(src: &str) -> String {
    compile(src).unwrap_err().msg
}

#[test]
fn embedded_l1_source_matches_the_hand_written_ir() {
    let src = compile(include_str!("../../litmus/embedded/l1-blink.onu")).unwrap();
    let hand =
        onuri_interp::parse::parse(include_str!("../../litmus/embedded/l1-blink.oir")).unwrap();
    check(&src).unwrap();
    let trace = |m| {
        let mut vm = Machine::new(m, EmbeddedHost::new(6)).unwrap();
        assert_eq!(vm.run_entry().unwrap(), Outcome::Halted);
        assert_eq!(vm.stats.heap_ops, 0);
        vm.host.mmio_log.clone()
    };
    assert_eq!(trace(&src), trace(&hand));
}

#[test]
fn loops_branches_and_calls() {
    let src = "
fn sq(x: u32) -> u32 { return x * x; }
#[entry]
fn main() -> u32 {
    var i = 0u32;
    var sum = 0u32;
    while i < 10 {
        i = i + 1;
        if i == 5 { continue; } else if i > 8 { break; }
        sum = sum + sq(i);
    }
    return sum;
}";
    // 1+4+9+16+36+49+64 (skip 5, stop at 9)
    assert_eq!(ret_u32(src), 179);
}

#[test]
fn trap_and_wrap_arithmetic() {
    let wrap = "#[entry] fn main() -> u8 { let a = 200u8; return a +% 100; }";
    assert_eq!(ret_u32(wrap), 44);
    let trap = "#[entry] fn main() -> u8 { let a = 200u8; return a + 100; }";
    assert_eq!(run(trap).unwrap_err().kind, "trap");
}

#[test]
fn and_or_short_circuit() {
    // The right side would trap on overflow if it ran.
    let src = "#[entry] fn main() -> u32 {
        let big = 255u8;
        if false && big + 1 > 0 { return 1; }
        if true || big + 1 > 0 { return 2; }
        return 3;
    }";
    assert_eq!(ret_u32(src), 2);
}

#[test]
fn casts() {
    let src = "#[entry] fn main() -> u32 { let a = -1i8; let b = a as i32; let c = 300u32 as u8; return (b as u32) +% (c as u32); }";
    // -1 sign-extends to 0xFFFFFFFF; 300 truncates to 44; sum wraps to 43
    assert_eq!(ret_u32(src), 43);
}

#[test]
fn rejects_bad_programs() {
    assert!(
        compile_err("#[entry] fn main() { let x = 1; x = 2; }").contains("declare it with `var`")
    );
    assert!(compile_err("#[entry] fn main() { y = 2; }").contains("unknown name `y`"));
    assert!(compile_err("#[entry] fn main() { break; }").contains("outside a loop"));
    assert!(
        compile_err("#[entry] fn main() { let p = Volatile<u32>::at(16); }")
            .contains("needs `unsafe`")
    );
    assert!(
        compile_err("global f: Atomic<bool> = false; #[entry] fn main() { let x = f; }")
            .contains("f.load()")
    );
    assert!(compile_err("#[entry] fn main() { let x: u8 = 300; }").contains("does not fit"));
    assert!(compile_err("#[entry] fn main() -> u32 { return true; }").contains("expected"));
    assert!(compile_err("#[entry] fn main() { let x = 1 }").contains("expected `;`"));
}

#[test]
fn shared_global_var_needs_synchronization() {
    // E8 through the frontend: a plain `global var` written by an interrupt and read by main.
    let src = "
#[cap(no_heap)] extern fn wfi();
global var count: u32 = 0;
#[cap(no_heap)] #[handler(interrupt(1))]
fn tick() { count = count +% 1; }
#[cap(no_heap)] #[entry]
fn main() { loop { wfi(); let c = count; } }";
    let errs = check(&compile(src).unwrap()).unwrap_err();
    assert!(errs.iter().any(|d| d.msg.contains("(E8)")), "{errs:?}");
    let fixed = src
        .replace("let c = count;", "critical { let c = count; }")
        .replace("count = count +% 1;", "critical { count = count +% 1; }");
    check(&compile(&fixed).unwrap()).unwrap();
}

// Regression tests from the independent review of the frontend.

#[test]
fn parameter_names_do_not_collide_with_temporaries() {
    let src = "fn f(t1: u32, t2: u32) -> u32 { return t1 + t2 + 1; } #[entry] fn main() -> u32 { return f(40u32, 1u32); }";
    assert_eq!(ret_u32(src), 42);
}

#[test]
fn minimum_signed_literals() {
    assert_eq!(
        ret_u32("#[entry] fn main() -> i8 { let x: i8 = -128; return x; }"),
        0x80
    );
    assert_eq!(ret_u32("#[entry] fn main() -> i8 { return -128i8; }"), 0x80);
    assert!(compile_err("#[entry] fn main() -> i8 { return -129; }").contains("does not fit"));
}

#[test]
fn loop_slots_are_allocated_once_per_call() {
    let src = "#[entry] fn main() -> u32 { var i = 0u32; while i < 1000 && true { var j = i; i = j + 1; } return i; }";
    let m = compile(src).unwrap();
    let allocs = m.fns[0]
        .blocks
        .iter()
        .skip(1)
        .flat_map(|b| &b.insts)
        .filter(|i| matches!(i.op, onuri_interp::ir::Op::StackAlloc(_)))
        .count();
    assert_eq!(allocs, 0, "stack.alloc must only appear in the entry block");
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    assert!(matches!(
        vm.run_entry().unwrap(),
        Outcome::Returned(Val::Int { v: 1000, .. })
    ));
}

#[test]
fn duplicate_items_are_rejected() {
    assert!(compile_err("fn f() {} fn f() {} #[entry] fn main() {}").contains("more than once"));
    assert!(
        compile_err("global var g: u8 = 1; fn g() {} #[entry] fn main() {}")
            .contains("more than once")
    );
}

#[test]
fn literal_expressions_on_the_left_take_the_other_side_type() {
    assert_eq!(
        ret_u32(
            "#[entry] fn main() -> u32 { let x = 3u32; if (1 + 2) == x { return 1; } return 0; }"
        ),
        1
    );
    assert_eq!(
        ret_u32("#[entry] fn main() -> u32 { let x = 5i64; if -1 < x { return 1; } return 0; }"),
        1
    );
}

#[test]
fn global_initializers_are_checked() {
    assert!(
        compile_err("global var g: u8 = 5u32; #[entry] fn main() {}")
            .contains("initializer has type")
    );
    assert!(compile_err("global var g: u8 = 300; #[entry] fn main() {}").contains("does not fit"));
    assert_eq!(
        ret_u32("global var g: i8 = -1; #[entry] fn main() -> i8 { return g; }"),
        0xFF
    );
}

#[test]
fn generic_close_before_equals() {
    compile("global flag: Atomic<bool>= false; #[entry] fn main() {}").unwrap();
}

#[test]
fn keywords_are_reserved() {
    assert!(compile_err("#[entry] fn main() { let while = 3u32; }").contains("reserved keyword"));
    assert!(compile_err("#[entry] fn main() -> u32 { return return; }").contains("are statements"));
}

#[test]
fn critical_blocks_cannot_be_left_early() {
    assert!(
        compile_err("#[entry] fn main() { critical { return; } }")
            .contains("cannot leave a `critical`")
    );
    assert!(
        compile_err("#[entry] fn main() { loop { critical { break; } } }")
            .contains("cannot leave a `critical`")
    );
    // A loop entirely inside the critical block may break.
    compile("#[entry] fn main() { critical { loop { break; } } }").unwrap();
}

#[test]
fn loop_and_critical_instructions_carry_lines() {
    let m = compile("#[entry]\nfn main() {\n    critical {\n        loop { break; }\n    }\n}")
        .unwrap();
    let lines: Vec<usize> = m.fns[0]
        .blocks
        .iter()
        .flat_map(|b| b.insts.iter().map(|i| i.line).chain([b.term_line]))
        .collect();
    assert!(!lines.contains(&0), "{lines:?}");
}

#[test]
fn unit_return_of_unit_call() {
    compile("fn g() {} #[entry] fn main() { return g(); }").unwrap();
}

#[test]
fn backtracking_in_unsafe_value_blocks_restores_tokens() {
    let src = "#[entry] fn main() -> u32 { let x = unsafe { let p = Volatile<u32>::at(16); 7u32 }; return x; }";
    assert_eq!(ret_u32(src), 7);
}

#[test]
fn arrays_index_and_len() {
    let src = "#[entry] fn main() -> u32 {
        var a = [0u32; 5];
        var i = 0u32;
        while i < a.len() { a[i] = i * i; i = i + 1; }
        var grid = [[1u8; 3]; 2];
        grid[1][2] = 7;
        return a[4] + (grid[1][2] as u32) + (grid[0][0] as u32);
    }";
    assert_eq!(ret_u32(src), 16 + 7 + 1);
}

#[test]
fn out_of_bounds_index_traps() {
    let src = "#[entry] fn main() -> u32 { let a = [3u32; 4]; let i = 4u32; return a[i]; }";
    let d = run(src).unwrap_err();
    assert_eq!(d.kind, "trap");
    assert!(d.msg.contains("out of bounds"), "{d:?}");
}

#[test]
fn division_and_shifts() {
    assert_eq!(
        ret_u32("#[entry] fn main() -> u32 { let a = 17u32; return a / 5 * 100 + a % 5; }"),
        302
    );
    assert_eq!(
        ret_u32("#[entry] fn main() -> u32 { let a = 1u32; return (a << 4) | (0x80u32 >> 3); }"),
        16 | 16
    );
    assert_eq!(
        ret_u32("#[entry] fn main() -> i8 { let a = -16i8; return a >> 2; }"),
        0xFC
    ); // arithmetic shift: -4
    assert_eq!(
        run("#[entry] fn main() -> u32 { let a = 1u32; let z = 0u32; return a / z; }")
            .unwrap_err()
            .kind,
        "trap"
    );
    assert_eq!(
        run("#[entry] fn main() -> u32 { let a = 1u32; let s = 32u32; return a << s; }")
            .unwrap_err()
            .kind,
        "trap"
    );
    assert_eq!(
        run("#[entry] fn main() -> i8 { let a = -128i8; let b = -1i8; return a / b; }")
            .unwrap_err()
            .kind,
        "trap"
    );
}

#[test]
fn rejects_bad_array_use() {
    assert!(
        compile_err("#[entry] fn main() { let a = [0u8; 2]; a[0] = 1; }")
            .contains("declared with `let`")
    );
    assert!(
        compile_err("#[entry] fn main() { let a = [0u8; 2]; let b = a; }").contains("is an array")
    );
    assert!(compile_err("#[entry] fn main() { var a = [0u8; 2]; a = 1; }").contains("whole array"));
    assert!(
        compile_err("#[entry] fn main() { let x = 1u32; let y = x[0]; }").contains("not a place")
    );
    assert!(compile_err("#[entry] fn main() { let a: [u8; 3] = [0u8; 2]; }").contains("expected"));
    assert!(
        compile_err("#[entry] fn main() { var a = [0u8; 2]; let p = addr_of(a[0]); }")
            .contains("needs `unsafe`")
    );
    assert!(
        compile_err("extern fn f(p: *u8); #[entry] fn main() { var a = [0u8; 2]; let p = unsafe { addr_of(a[0]) }; f(p); }")
            .contains("needs `unsafe`")
    );
    assert!(
        compile_err("#[entry] fn main() { f() = 1; } fn f() -> u32 { return 1; }")
            .contains("can only assign")
    );
}

// Regression tests from the independent review of arrays and operators.

#[test]
fn addr_of_needs_a_var_place() {
    assert!(
        compile_err("#[entry] fn main() { let a = [0u8; 4]; let p = unsafe { addr_of(a[0]) }; }")
            .contains("declared with `var`")
    );
}

#[test]
fn operators_are_type_checked() {
    for op in ["/", "%", "<<", ">>", "+", "<"] {
        let src = format!(
            "#[entry] fn main() -> bool {{ let a = true; let b = true; return a {op} b; }}"
        );
        assert!(compile_err(&src).contains("cannot be used on"), "{op}");
    }
    let ptrs = "#[entry] fn main() -> bool { var a = [5u8; 2]; let p = unsafe { addr_of(a[0]) }; let q = unsafe { addr_of(a[1]) }; return p == q; }";
    assert!(compile_err(ptrs).contains("cannot be used on"));
    // Bools still support == and &.
    assert_eq!(
        ret_u32(
            "#[entry] fn main() -> u32 { let a = true; if a == (a & true) { return 1; } return 0; }"
        ),
        1
    );
}

#[test]
fn volatile_extern_arguments_need_no_unsafe() {
    compile("extern fn f(p: Volatile<u32>); #[entry] fn main() { let v = unsafe { Volatile<u32>::at(16) }; f(v); }").unwrap();
}

#[test]
fn len_of_a_nested_row() {
    assert_eq!(
        ret_u32(
            "#[entry] fn main() -> u32 { var g = [[1u8; 2]; 3]; return g[0].len() * 10 + g.len(); }"
        ),
        23
    );
}

// Candidate B: parameter modes, views and the overlap rule (spec/syntax-v0.md section 6).

#[test]
fn b_inout_scalars_and_arrays() {
    let src = "
fn bump(inout x: u32) { x = x + 1; }
fn zero_first(inout a: [u32; 3]) { a[0] = 0; }
fn total(a: [u32; 3]) -> u32 { return a[0] + a[1] + a[2]; }
#[entry] fn main() -> u32 {
    var n = 5u32;
    bump(&n); bump(&n);
    var a = [4u32; 3];
    zero_first(&a);
    return n * 100 + total(a);
}";
    assert_eq!(ret_u32(src), 7 * 100 + 8);
}

#[test]
fn b_views_and_projections() {
    let src = "
fn fill(inout s: [u8], v: u8) { var i = 0u32; while i < s.len() { s[i] = v; i = i + 1; } }
fn count(s: [u8], v: u8) -> u32 { var n = 0u32; var i = 0u32; while i < s.len() { if s[i] == v { n = n + 1; } i = i + 1; } return n; }
fn mid(s: [u8]) -> u32 { return count(s[1..s.len() - 1], 9u8); }
#[entry] fn main() -> u32 {
    var b = [0u8; 10];
    fill(&b[2..7], 9u8);
    return count(b, 9u8) * 100 + mid(b[2..7]);
}";
    // b[2..7] = 9 (5 elements); inside that view, positions 1..4 are 9 (3 elements)
    assert_eq!(ret_u32(src), 5 * 100 + 3);
}

#[test]
fn b_projection_bounds_trap() {
    let src = "fn count(s: [u8]) -> u32 { return s.len(); } #[entry] fn main() -> u32 { let b = [0u8; 4]; let hi = 5u32; return count(b[1..hi]); }";
    assert_eq!(run(src).unwrap_err().kind, "trap");
    let src = "fn count(s: [u8]) -> u32 { return s.len(); } #[entry] fn main() -> u32 { let b = [0u8; 4]; let lo = 3u32; let hi = 2u32; return count(b[lo..hi]); }";
    assert_eq!(run(src).unwrap_err().kind, "trap");
}

#[test]
fn b_rejects_mode_and_view_misuse() {
    let f = "fn set(inout s: [u8]) { s[0] = 1; } fn read(s: [u8]) -> u8 { return s[0]; } fn two(inout a: [u8], b: [u8]) {}";
    let bad = |body: &str| compile_err(&format!("{f} #[entry] fn main() {{ {body} }}"));
    assert!(bad("var b = [0u8; 4]; set(b);").contains("must be written `&place`"));
    assert!(bad("var b = [0u8; 4]; let x = read(&b);").contains("not `inout`"));
    assert!(bad("let b = [0u8; 4]; set(&b);").contains("declared with `var`"));
    assert!(bad("var b = [0u8; 4]; two(&b[0..2], b[2..4]);").contains("overlapping access"));
    assert!(bad("var b = [0u8; 4]; let v = b[0..2];").contains("only be passed as an argument"));
    assert!(bad("var b = [0u8; 4]; let r = &b;").contains("only allowed on call arguments"));
    // A `let` view cannot be written, and views cannot be stored.
    assert!(
        compile_err("fn w(s: [u8]) { s[0] = 1; } #[entry] fn main() {}")
            .contains("declared with `let`")
    );
    assert!(
        compile_err("fn w(s: [u8]) { let t = s; } #[entry] fn main() {}").contains("is a view")
    );
    assert!(
        compile_err("#[entry] fn main() { let s: [u8] = [0u8; 2]; }")
            .contains("only be a parameter type")
    );
    assert!(
        compile_err("fn f() -> [u8; 2] { } #[entry] fn main() {}").contains("cannot return arrays")
    );
}

// Regression tests from the independent review of candidate B.

#[test]
fn b_views_of_rows_are_rejected() {
    assert!(
        compile_err(
            "fn get(s: [[u32; 4]], i: u32) -> u32 { return s[i][0]; } #[entry] fn main() {}"
        )
        .contains("arrays of arrays")
    );
    let src = "fn n(s: [u32]) -> u32 { return s.len(); } #[entry] fn main() -> u32 { var a = [[0u32; 4]; 3]; return n(a[0..1]); }";
    assert!(
        compile_err(src).contains("arrays of arrays")
            || compile_err(src).contains("expected a view")
    );
    // A single row is still an ordinary view.
    assert_eq!(
        ret_u32(
            "fn n(s: [u32]) -> u32 { return s.len(); } #[entry] fn main() -> u32 { var a = [[0u32; 4]; 3]; return n(a[1]); }"
        ),
        4
    );
}

#[test]
fn b_sink_views_are_rejected() {
    assert!(
        compile_err("fn f(sink s: [u32]) -> u32 { return s.len(); } #[entry] fn main() {}")
            .contains("not `sink`")
    );
}

// Resource types: moves and exactly-once drops (RFC-0001 section 4.1, spec/syntax-v0.md 3 and 6).

/// Every destructor run adds the dropped id to `log` as a decimal digit: drops of ids 1, 2, 3 give 123.
const RES: &str = "
global var log: u32 = 0;
global var drops: u32 = 0;
#[drop(close)] resource struct Conn { id: u32, sent: u32 }
fn close(sink c: Conn) { log = log * 10 + c.id; drops = drops + 1; }
fn take(sink c: Conn) { }
fn peek(c: Conn) -> u32 { return c.id; }
fn bump(inout c: Conn) { c.sent = c.sent + 1; }
";

fn res(body: &str) -> u64 {
    ret_u32(&format!("{RES} #[entry] fn main() -> u32 {{ {body} }}"))
}

fn res_err(body: &str) -> String {
    compile_err(&format!("{RES} #[entry] fn main() -> u32 {{ {body} }}"))
}

#[test]
fn resources_drop_at_scope_end_latest_first() {
    // Inner scope drops 2 first; at `return`, 3 then 1 (latest first). Return value is read before drops.
    let n = res(
        "let a = Conn { id: 1, sent: 0 }; { let b = Conn { id: 2, sent: 0 }; } let c = Conn { id: 3, sent: 0 }; return drops * 1000 + peek(a);",
    );
    assert_eq!(n, 1000 + 1);
    let n = res(
        "{ let a = Conn { id: 1, sent: 0 }; { let b = Conn { id: 2, sent: 0 }; } let c = Conn { id: 3, sent: 0 }; } return log;",
    );
    assert_eq!(n, 231);
}

#[test]
fn sink_moves_and_callee_drops() {
    // `take` owns it and drops it at its end; main must not drop it again.
    assert_eq!(
        res("{ let a = Conn { id: 7, sent: 0 }; take(a); } return log * 10 + drops;"),
        71
    );
    // Moving into a new binding transfers the drop.
    assert_eq!(
        res("{ let a = Conn { id: 4, sent: 0 }; let b = a; } return log * 10 + drops;"),
        41
    );
}

#[test]
fn lending_and_fields() {
    assert_eq!(
        res(
            "var a = Conn { id: 5, sent: 0 }; bump(&a); bump(&a); a.sent = a.sent * 10; return peek(a) * 100 + a.sent;"
        ),
        520
    );
}

#[test]
fn early_exits_drop_live_resources() {
    assert_eq!(
        res(
            "var i = 0u32; while i < 3 { let c = Conn { id: i + 1, sent: 0 }; i = i + 1; if i == 2 { continue; } } return log;"
        ),
        123
    );
    assert_eq!(
        res("loop { let c = Conn { id: 9, sent: 0 }; break; } return log;"),
        9
    );
    assert_eq!(
        ret_u32(&format!(
            "{RES} fn f(x: u32) -> u32 {{ let c = Conn {{ id: 6, sent: 0 }}; if x > 0 {{ return 1; }} return 2; }} #[entry] fn main() -> u32 {{ let r = f(1u32); return log * 10 + r; }}"
        )),
        61
    );
}

#[test]
fn moves_in_both_branches_or_after_divergence_are_fine() {
    assert_eq!(
        res(
            "{ let a = Conn { id: 3, sent: 0 }; let x = 1u32; if x > 0 { take(a); } else { take(a); } } return drops;"
        ),
        1
    );
    assert_eq!(
        res(
            "{ let a = Conn { id: 3, sent: 0 }; let x = 1u32; if x > 5 { return 0; } else { take(a); } } return drops;"
        ),
        1
    );
}

#[test]
fn ownership_errors() {
    assert!(
        res_err("let a = Conn { id: 1, sent: 0 }; take(a); return peek(a);").contains("was moved")
    );
    assert!(
        res_err("let a = Conn { id: 1, sent: 0 }; let b = a; return a.id;").contains("was moved")
    );
    assert!(
        res_err("let a = Conn { id: 1, sent: 0 }; let x = 1u32; if x > 0 { take(a); } return 0;")
            .contains("only one branch")
    );
    assert!(
        res_err("let a = Conn { id: 1, sent: 0 }; loop { take(a); } return 0;")
            .contains("inside a loop")
    );
    assert!(
        res_err("let a = Conn { id: 1, sent: 0 }; take(a); take(a); return 0;")
            .contains("was moved")
    );
    assert!(
        res_err("let a = Conn { id: 1, sent: 0 }; let x = a; let y = a; return 0;")
            .contains("was moved")
    );
    assert!(
        res_err(
            "let a = Conn { id: 1, sent: 0 }; let n = a; return 0; }  fn g(c: Conn) { take(c); "
        )
        .contains("lent")
    );
    assert!(res_err("let a = Conn { id: 1 }; return 0;").contains("missing field `sent`"));
    assert!(res_err("let a = Conn { id: 1, sent: 0, x: 2 }; return 0;").contains("no field `x`"));
    assert!(
        res_err("let a = Conn { id: 1, sent: 0 }; a.id = 2; return 0;")
            .contains("declared with `let`")
    );
    assert!(
        res_err(
            "var a = Conn { id: 1, sent: 0 }; var b = Conn { id: 2, sent: 0 }; b = a; return 0;"
        )
        .contains("cannot assign a resource")
    );
    assert!(
        res_err("let a = Conn { id: 1, sent: 0 }; let v = a; return v;").contains("is a resource")
    );
    assert!(
        res_err("var a = Conn { id: 1, sent: 0 }; bump(&a); take(a); bump(&a); return 0;")
            .contains("was moved")
    );
    assert!(
        compile_err(
            "#[drop(close)] resource struct C { id: u32 } fn close(c: C) {} #[entry] fn main() {}"
        )
        .contains("must be `fn close(sink x: C)`")
    );
}

#[test]
fn moved_resource_cannot_overlap_other_arguments() {
    let src = format!(
        "{RES} fn two(sink a: Conn, b: Conn) {{ }} #[entry] fn main() {{ let a = Conn {{ id: 1, sent: 0 }}; two(a, a); }}"
    );
    let e = compile_err(&src);
    assert!(e.contains("overlapping") || e.contains("was moved"), "{e}");
}

// Regression tests from the independent review of resources.

#[test]
fn moves_before_break_or_continue_are_rejected() {
    assert!(
        res_err("let a = Conn { id: 1, sent: 0 }; loop { if true { take(a); break; } } return 0;")
            .contains("inside a loop")
    );
    assert!(res_err("let a = Conn { id: 1, sent: 0 }; var i = 0u32; while i < 3 { i = i + 1; if true { take(a); continue; } } return 0;").contains("inside a loop"));
    // Resources declared inside the loop may still move and break.
    assert_eq!(
        res("loop { let c = Conn { id: 2, sent: 0 }; take(c); break; } return log * 10 + drops;"),
        21
    );
}

#[test]
fn moves_in_short_circuit_and_loop_conditions_are_rejected() {
    let pre = "fn takeb(sink c: Conn) -> bool { return true; }";
    let e = |body: &str| {
        compile_err(&format!(
            "{RES} {pre} #[entry] fn main() -> u32 {{ {body} }}"
        ))
    };
    assert!(
        e("let a = Conn { id: 1, sent: 0 }; let f = false; if f && takeb(a) { } return 0;")
            .contains("right of `&&`")
    );
    assert!(
        e("let a = Conn { id: 1, sent: 0 }; if true || takeb(a) { } return 0;")
            .contains("right of `||`")
    );
    assert!(
        e("let a = Conn { id: 1, sent: 0 }; while takeb(a) { break; } return 0;")
            .contains("loop condition")
    );
}

#[test]
fn field_arguments_count_for_overlap() {
    let pre = "fn two(inout x: u32, inout y: u32) { } fn fs(inout x: u32, sink c: Conn) { } fn fl(inout x: u32, c: Conn) { }";
    let e = |body: &str| {
        compile_err(&format!(
            "{RES} {pre} #[entry] fn main() -> u32 {{ {body} }}"
        ))
    };
    assert!(
        e("var a = Conn { id: 1, sent: 0 }; two(&a.sent, &a.sent); return 0;")
            .contains("overlapping")
    );
    assert!(
        e("var a = Conn { id: 1, sent: 0 }; fl(&a.sent, a); return 0;").contains("overlapping")
    );
    assert!(
        e("var a = Conn { id: 1, sent: 0 }; fs(&a.sent, a); return 0;").contains("overlapping")
    );
}

#[test]
fn resources_with_array_fields() {
    let src = "
#[drop(free)] resource struct Buf { len: u32, data: [u8; 8], grid: [[u8; 2]; 2] }
fn free(sink b: Buf) { }
#[entry] fn main() -> u32 {
    var b = Buf { len: 3, data: [7u8; 8], grid: [[1u8; 2]; 2] };
    b.data[2] = 9;
    return b.len * 1000 + (b.data[2] as u32) * 100 + (b.data[7] as u32) * 10 + (b.grid[1][1] as u32);
}";
    assert_eq!(ret_u32(src), 3971);
    assert!(
        compile_err(
            "resource struct B { d: [u8; 2] } #[entry] fn main() { let b = B { d: [0u8; 3] }; }"
        )
        .contains("array of 3")
    );
}

// Candidate A: reference parameters (spec/syntax-v0.md section 6).

fn ret_a(src: &str) -> u64 {
    let m = onuri_interp::front::compile_with(src, onuri_interp::front::Candidate::A).unwrap();
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    match vm.run_entry().unwrap() {
        Outcome::Returned(Val::Int { v, .. }) => v,
        o => panic!("{o:?}"),
    }
}

fn err_a(src: &str) -> String {
    onuri_interp::front::compile_with(src, onuri_interp::front::Candidate::A)
        .unwrap_err()
        .msg
}

#[test]
fn a_reference_parameters() {
    let src = "
fn bump(x: &mut u32) { *x = *x + 1; }
fn get(x: &u32) -> u32 { return *x; }
fn zero(a: &mut [u32; 3]) { a[0] = 0; }
fn total(a: &[u32]) -> u32 { var t = 0u32; var i = 0u32; while i < a.len() { t = t + a[i]; i = i + 1; } return t; }
fn fill(s: &mut [u32], v: u32) { var i = 0u32; while i < s.len() { s[i] = v; i = i + 1; } }
fn pass_on(s: &mut [u32]) { fill(s, 2u32); }
#[entry] fn main() -> u32 {
    var n = 5u32;
    bump(&mut n);
    var a = [4u32; 3];
    zero(&mut a);
    pass_on(&mut a[1..2]);
    return get(&n) * 100 + total(&a);
}";
    assert_eq!(ret_a(src), 6 * 100 + 2 + 4);
}

#[test]
fn a_resources_move_by_value_and_lend_by_reference() {
    let src = "
global var drops: u32 = 0;
#[drop(close)] resource struct Conn { id: u32 }
fn close(c: Conn) { drops = drops + 1; }
fn take(c: Conn) { }
fn peek(c: &Conn) -> u32 { return c.id; }
fn set(c: &mut Conn, v: u32) { c.id = v; }
#[entry] fn main() -> u32 {
    var c = Conn { id: 3 };
    set(&mut c, 8u32);
    let v = peek(&c);
    take(c);
    return v * 10 + drops;
}";
    assert_eq!(ret_a(src), 81);
}

#[test]
fn a_rejects_misuse() {
    let f = "fn r(x: &u32) -> u32 { return *x; } fn w(x: &mut u32) { *x = 1; } fn v(x: u32) -> u32 { return x; } fn two(a: &mut [u8], b: &[u8]) {}";
    let bad = |body: &str| err_a(&format!("{f} #[entry] fn main() {{ {body} }}"));
    assert!(bad("var n = 1u32; let x = r(n);").contains("pass `&x`"));
    assert!(bad("var n = 1u32; w(&n);").contains("pass `&mut x`"));
    assert!(bad("let n = 1u32; w(&mut n);").contains("declare it with `var`"));
    assert!(bad("var n = 1u32; let x = v(&n);").contains("takes a value"));
    assert!(bad("var b = [0u8; 4]; two(&mut b[0..2], &b[1..3]);").contains("overlapping"));
    assert!(err_a("fn f(inout x: u32) {} #[entry] fn main() {}").contains("no parameter modes"));
    assert!(err_a("fn f(s: [u8]) {} #[entry] fn main() {}").contains("`&[T]`"));
    assert!(err_a("fn r(x: &u32) { *x = 2; } #[entry] fn main() {}").contains("not a place"));
    // Candidate B rejects A's syntax.
    assert!(compile_err("fn f(x: &u32) {} #[entry] fn main() {}").contains("no reference types"));
    assert!(
        compile_err("fn f(inout x: u32) {} #[entry] fn main() { var n = 1u32; f(&mut n); }")
            .contains("no `&mut`")
    );
}

// Regression tests from the independent review of candidate A parameters.

#[test]
fn a_deref_counts_for_overlap() {
    let f = "fn two(a: &mut u32, b: &mut u32) -> u32 { *a = 1u32; *b = 2u32; return *a; } fn tw(a: &mut [u32; 2], b: &[u32; 2]) {}";
    assert!(
        err_a(&format!(
            "{f} fn g(r: &mut u32) -> u32 {{ return two(&mut *r, r); }} #[entry] fn main() {{}}"
        ))
        .contains("overlapping")
    );
    assert!(
        err_a(&format!(
            "{f} fn g(x: &mut [u32; 2]) {{ tw(x, &*x); }} #[entry] fn main() {{}}"
        ))
        .contains("overlapping")
    );
}

#[test]
fn a_deref_only_on_reference_parameters() {
    assert!(
        err_a("#[entry] fn main() -> u32 { var x = 3u32; return *x; }")
            .contains("needs a reference parameter")
    );
    assert!(
        err_a("#[entry] fn main() { var y = 5u32; var p: *u32 = unsafe { addr_of(y) }; *p = p; }")
            .contains("needs a reference parameter")
    );
    assert!(
        err_a("fn f(r: &u32) -> u32 { return **r; } #[entry] fn main() {}")
            .contains("needs a reference parameter")
    );
}

#[test]
fn a_references_need_explicit_deref() {
    assert!(err_a("fn f(r: &mut u32) { r = 4u32; } #[entry] fn main() {}").contains("`*r = …`"));
    assert!(err_a("fn f(r: &mut u32) -> u32 { return r; } #[entry] fn main() {}").contains("`*r`"));
    assert!(
        err_a("global var g: u32 = 0; fn f(r: &u32) { g = r; } #[entry] fn main() {}")
            .contains("`*r`")
    );
}

#[test]
fn a_shadowing_a_reference_parameter() {
    let src = "fn w(x: &mut u32) { *x = 9u32; } fn f(r: &u32) -> u32 { var r = 1u32; w(r); return r; } #[entry] fn main() {}";
    assert!(err_a(src).contains("pass `&mut x`"));
}

#[test]
fn a_valid_programs_through_deref() {
    let src = "
#[drop(close)] resource struct C { id: u32 }
fn close(c: C) {}
fn peek(c: &C) -> u32 { return c.id; }
fn set0(s: &mut [u32]) { (*s)[0] = 3u32; }
fn via(c: &C) -> u32 { return peek(&*c); }
#[entry] fn main() -> u32 { var a = [0u32; 2]; set0(&mut a); let c = C { id: 4 }; return a[0] * 10 + via(&c); }";
    assert_eq!(ret_a(src), 34);
}

#[test]
fn b_mut_is_not_reserved() {
    assert_eq!(
        ret_u32("#[entry] fn main() -> u32 { let mut = 3u32; return mut; }"),
        3
    );
}

#[test]
fn a_reference_to_value_parameter_needs_deref() {
    assert!(err_a("fn v(x: u32) -> u32 { return x; } fn f(r: &u32) -> u32 { return v(r); } #[entry] fn main() {}").contains("`*r`"));
    // With `*` it is fine.
    assert_eq!(
        ret_a(
            "fn v(x: u32) -> u32 { return x; } fn f(r: &u32) -> u32 { return v(*r); } #[entry] fn main() -> u32 { let n = 4u32; return f(&n); }"
        ),
        4
    );
}

#[test]
fn a_shadowing_ends_with_its_scope() {
    assert!(
        err_a("fn f(r: &mut u32) { { var r = 1u32; } r = 7u32; } #[entry] fn main() {}")
            .contains("`*r = …`")
    );
    assert!(
        err_a("fn f(r: &u32) -> u32 { { let r = 1u32; } return r; } #[entry] fn main() {}")
            .contains("`*r`")
    );
}

// Candidate A step 2: references as locals and return values, statement-level borrow checking.

#[test]
fn a_reference_locals_and_returns() {
    let src = "
fn first(s: &[u32]) -> &u32 { return &s[0]; }
fn slot(a: &mut [u32; 3], i: u32) -> &mut u32 { return &mut a[i]; }
#[entry] fn main() -> u32 {
    var a = [5u32; 3];
    let r = &mut a[1];
    *r = 7u32;
    let s = &a;
    let f = first(&a[1..3]);
    let t = *f + s[2];
    let m = slot(&mut a, 2u32);
    *m = 9u32;
    let v = &mut a[0..2];
    v[0] = 1u32;
    return t * 100 + a[0] * 10 + a[2];
}";
    // t = 7 + 5 = 12; then a[2] = 9, a[0] = 1
    assert_eq!(ret_a(src), 12 * 100 + 10 + 9);
}

#[test]
fn a_borrow_conflicts_are_rejected() {
    let bad = |body: &str| {
        err_a(&format!(
            "fn first(s: &[u32]) -> &u32 {{ return &s[0]; }} #[entry] fn main() -> u32 {{ {body} }}"
        ))
    };
    // Using the original while a `&mut` to it is still used later.
    assert!(
        bad("var x = 1u32; let r = &mut x; let y = x; *r = 2u32; return y;")
            .contains("still in use")
    );
    // Changing the original while a `&` to it is still used later.
    assert!(bad("var x = 1u32; let r = &x; x = 2u32; return *r;").contains("changed while"));
    assert!(
        bad("var a = [1u32; 2]; let r = &a; a[0] = 3u32; return r[0];").contains("changed while")
    );
    // Through a returned reference (borrows from the argument).
    assert!(
        bad("var a = [1u32; 2]; let f = first(&a[0..2]); a[0] = 3u32; return *f;")
            .contains("changed while")
    );
    // A reborrow keeps the original borrowed.
    assert!(
        bad("var x = 1u32; let r = &mut x; let q = r; x = 5u32; *q = 1u32; return 0;")
            .contains("still in use")
    );
    // Inside a loop body that also uses the reference.
    assert!(bad("var x = 1u32; let r = &mut x; var i = 0u32; while i < 2 { x = x + 1u32; *r = 0u32; i = i + 1u32; } return 0;").contains("still in use"));
    // Not live any more: allowed.
    assert_eq!(
        ret_a(
            "#[entry] fn main() -> u32 { var x = 1u32; let r = &mut x; *r = 2u32; x = x + 1u32; return x; }"
        ),
        3
    );
}

#[test]
fn a_returned_references_must_borrow_the_parameter() {
    assert!(
        err_a("fn f(s: &[u32]) -> &u32 { let x = 1u32; return &x; } #[entry] fn main() {}")
            .contains("borrow from the parameter")
    );
    assert!(
        err_a("fn f(a: &[u32], b: &[u32]) -> &u32 { return &a[0]; } #[entry] fn main() {}")
            .contains("exactly one reference parameter")
    );
    assert!(
        err_a("fn f(a: &[u32]) -> &mut u32 { return &mut a[0]; } #[entry] fn main() {}")
            .contains("needs a `&mut` parameter")
    );
    assert!(
        err_a("fn f(a: &mut [u32]) -> &mut u32 { return &a[0]; } #[entry] fn main() {}")
            .contains("return `&mut …`")
    );
    assert!(err_a("#[entry] fn main() { var x = 1u32; var r = &x; }").contains("with `let`"));
    assert!(
        err_a("#[entry] fn main() { let x = 1u32; let r = &mut x; }")
            .contains("declare it with `var`")
    );
}

// Regression tests from the independent review of the candidate A borrow check.

#[test]
fn a_returned_reference_cannot_point_at_a_shadowing_local() {
    assert!(
        err_a(
            "fn f(s: &mut u32) -> &mut u32 { var s = 3u32; return &mut s; } #[entry] fn main() {}"
        )
        .contains("borrow from the parameter")
    );
    assert!(
        err_a("fn f(s: &[u32]) -> &u32 { let s = [9u32; 3]; return &s[0]; } #[entry] fn main() {}")
            .contains("borrow from the parameter")
    );
    assert!(
        err_a(
            "fn f(s: &[u32]) -> &u32 { { let s = [9u32; 3]; return &s[0]; } } #[entry] fn main() {}"
        )
        .contains("borrow from the parameter")
    );
}

#[test]
fn a_unsafe_value_blocks_are_borrow_checked() {
    assert!(err_a("#[entry] fn main() -> u32 { var x = 1u32; let v = unsafe { let r = &x; x = 5u32; *r }; return v; }").contains("changed while"));
    assert!(err_a("#[entry] fn main() -> u32 { var x = 1u32; let v = unsafe { let r = &mut x; x = 5u32; *r = *r + 10u32; x }; return v; }").contains("still in use"));
}

#[test]
fn a_reference_names_end_with_their_scope() {
    let e = err_a(
        "#[entry] fn main() -> u32 { var r = 5u32; var x = 1u32; { let r = &mut x; *r = 2u32; } let q = r; *q = 9u32; return 0; }",
    );
    assert!(e.contains("needs a reference parameter"), "{e}");
    assert!(err_a("fn bump(p: &mut u32) { *p = 1u32; } #[entry] fn main() { var r = 5u32; var x = 1u32; { let r = &mut x; } bump(r); }").contains("pass `&mut x`"));
    assert!(err_a("global var r: u32 = 0; #[entry] fn main() { var x = 1u32; { let r = &mut x; } let q = r; *q = 1u32; }").contains("needs a reference parameter"));
}

#[test]
fn a_scalar_shared_arguments_count_for_overlap() {
    assert!(err_a("fn f(a: &mut u32, b: &u32) -> u32 { *a = 5u32; return *b; } #[entry] fn main() -> u32 { var x = 1u32; return f(&mut x, &x); }").contains("overlapping"));
    assert!(err_a("fn g(a: &mut [u32; 2], b: &u32) {} #[entry] fn main() { var a = [1u32; 2]; g(&mut a, &a[0]); }").contains("overlapping"));
}

#[test]
fn a_rebinding_a_reference_in_the_same_scope_does_not_leak() {
    let e = err_a(
        "#[entry] fn main() -> u32 { var r = 5u32; var x = 1u32; var y = 1u32; { let r = &mut x; *r = 2u32; let r = &mut y; *r = 3u32; } let q = r; *q = 9u32; return 0; }",
    );
    assert!(e.contains("needs a reference parameter"), "{e}");
    assert!(err_a("fn bump(p: &mut u32) { *p = 1u32; } #[entry] fn main() { var r = 5u32; var x = 1u32; { let r = &x; let r = &x; } bump(r); }").contains("pass `&mut x`"));
}

// Candidate C: reference-counted classes in #![memory(rc)] modules (spec/syntax-v0.md section 6).

fn run_c(src: &str) -> (u64, u64) {
    let m = onuri_interp::front::compile_with(src, onuri_interp::front::Candidate::C).unwrap();
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    match vm.run_entry().unwrap() {
        Outcome::Returned(Val::Int { v, .. }) => (v, vm.stats.heap_ops),
        o => panic!("{o:?}"),
    }
}

fn err_c(src: &str) -> String {
    onuri_interp::front::compile_with(src, onuri_interp::front::Candidate::C)
        .unwrap_err()
        .msg
}

const RC: &str = "
mod m {
    #![memory(rc)]
    class Leaf { v: u32 }
    class Pair { a: Leaf, b: Leaf }
    fn make(v: u32) -> Leaf { return Leaf { v: v }; }
    fn sum(p: Pair) -> u32 { return p.a.v + p.b.v; }
    fn keep(l: Leaf) -> Leaf { return l; }
";

#[test]
fn c_shares_and_frees_every_object_once() {
    let src = format!(
        "{RC}
    #[entry] fn main() -> u32 {{
        let x = make(2u32);
        let y = Leaf {{ v: 3 }};
        var p = Pair {{ a: x, b: y }};
        let z = p.a;
        z.v = 7u32;
        p.b = make(10u32);
        let k = keep(y);
        var i = 0u32;
        while i < 3 {{ let t = Leaf {{ v: i }}; i = i + 1; }}
        return sum(p) * 100 + k.v;
    }}
}}"
    );
    // 7 objects allocated (x, y, p, make(10), 3 in the loop); each freed exactly once.
    assert_eq!(run_c(&src), (17 * 100 + 3, 14));
}

#[test]
fn c_reassignment_releases_the_old_object() {
    let src = format!(
        "{RC}
    #[entry] fn main() -> u32 {{
        var a = Leaf {{ v: 1 }};
        a = Leaf {{ v: 2 }};
        a = a;
        return a.v;
    }}
}}"
    );
    assert_eq!(run_c(&src), (2, 4));
}

#[test]
fn c_early_exits_release_shares() {
    let src = format!(
        "{RC}
    fn f(n: u32) -> u32 {{ let a = Leaf {{ v: n }}; if n > 1 {{ return a.v; }} return 0; }}
    #[entry] fn main() -> u32 {{
        var i = 0u32;
        loop {{ let t = Leaf {{ v: i }}; i = i + 1; if i == 2 {{ continue; }} if i > 3 {{ break; }} }}
        return f(5u32) + i;
    }}
}}"
    );
    // 4 loop objects + 1 in f, all freed: 10 heap operations.
    assert_eq!(run_c(&src), (9, 10));
}

#[test]
fn c_rejects_rule_violations() {
    assert!(
        err_c("class C { v: u32 } #[entry] fn main() {}")
            .contains("inside a `#![memory(rc)]` module")
    );
    assert!(
        err_c("mod m { #![memory(rc)] class C { v: u32 } } fn f(c: C) {} #[entry] fn main() {}")
            .contains("can only be used inside")
    );
    assert!(
        err_c("mod m { #![memory(rc)] #[cap(no_heap)] fn f() {} } #[entry] fn main() {}")
            .contains("cannot contain `cap(no_heap)`")
    );
    let body = |b: &str| err_c(&format!("{RC} #[entry] fn main() {{ {b} }} }}"));
    assert!(body("make(1u32);").contains("bind the result"));
    assert!(
        body("let s = sum(Pair { a: make(1u32), b: make(2u32) });").contains("only initialize")
    );
    assert!(body("let a = Leaf { v: 1 }; a = Leaf { v: 2 };").contains("declare it with `var`"));
    assert!(
        body("let a = Leaf { v: 1 }; let b = Leaf { v: 1 }; let e = a == b;")
            .contains("cannot be used on")
    );
    // Modules and classes are candidate C only.
    assert!(compile_err("mod m { #![memory(rc)] } #[entry] fn main() {}").contains("candidate C"));
}

// Regression tests from the independent review of candidate C.

#[test]
fn c_aliased_class_arguments_stay_alive() {
    let src = format!(
        "{RC}
    fn alias(p: Pair, l: Leaf) -> u32 {{ p.a = Leaf {{ v: 9 }}; return l.v; }}
    #[entry] fn main() -> u32 {{ let p = Pair {{ a: Leaf {{ v: 1 }}, b: Leaf {{ v: 2 }} }}; return alias(p, p.a); }}
}}"
    );
    assert_eq!(run_c(&src), (1, 8));
}

#[test]
fn c_call_on_the_right_of_a_field_assignment() {
    let src = format!(
        "{RC}
    fn swapa(p: Pair) -> Leaf {{ p.a = Leaf {{ v: 9 }}; return Leaf {{ v: 3 }}; }}
    #[entry] fn main() -> u32 {{ let p = Pair {{ a: Leaf {{ v: 1 }}, b: Leaf {{ v: 2 }} }}; p.a = swapa(p); return p.a.v; }}
}}"
    );
    assert_eq!(run_c(&src), (3, 10));
}

#[test]
fn c_nested_class_calls_must_be_bound() {
    let e = |b: &str| err_c(&format!("{RC} #[entry] fn main() -> u32 {{ {b} }} }}"));
    assert!(e("let x = keep(make(1u32)); return x.v;").contains("bind the result"));
    assert!(
        e("let p = Pair { a: keep(make(1u32)), b: make(2u32) }; return 0;")
            .contains("bind the result")
    );
    // Bound step by step it is fine and frees everything.
    let ok = format!(
        "{RC} #[entry] fn main() -> u32 {{ let m = make(1u32); let x = keep(m); return x.v; }} }}"
    );
    assert_eq!(run_c(&ok), (1, 2));
}

#[test]
fn c_arrays_of_classes_are_rejected() {
    let e = |b: &str| err_c(&format!("{RC} #[entry] fn main() -> u32 {{ {b} }} }}"));
    assert!(
        e("var a = Leaf { v: 1 }; let arr = [a; 2]; return 0;").contains("arrays of class objects")
    );
    assert!(err_c("mod m { #![memory(rc)] class L { v: u32 } class Bag { xs: [L; 2] } } #[entry] fn main() {}").contains("arrays of class objects"));
}

#[test]
fn c_class_values_stay_inside_rc_modules() {
    let src = format!(
        "{RC} }} fn outside() -> u32 {{ let x = make(1u32); return x.v; }} #[entry] fn main() {{}}"
    );
    assert!(err_c(&src).contains("only be used inside"));
}

#[test]
fn c_assignment_target_object_stays_alive() {
    let src = format!(
        "{RC}
    class Tri {{ p: Pair }}
    fn g(t: Tri) -> Leaf {{ t.p = Pair {{ a: Leaf {{ v: 5 }}, b: Leaf {{ v: 6 }} }}; return Leaf {{ v: 3 }}; }}
    fn h(t: Tri) -> u32 {{ t.p = Pair {{ a: Leaf {{ v: 5 }}, b: Leaf {{ v: 6 }} }}; return 7; }}
    #[entry] fn main() -> u32 {{
        let t = Tri {{ p: Pair {{ a: Leaf {{ v: 1 }}, b: Leaf {{ v: 2 }} }} }};
        t.p.a = g(t);
        t.p.a.v = h(t);
        return t.p.a.v;
    }}
}}"
    );
    // The writes land in the replaced (held) objects, which are then freed; t.p.a is the newest Leaf{v:5}.
    let (v, ops) = run_c(&src);
    assert_eq!(v, 5);
    // 11 objects: t, its Pair and 2 Leafs; g's Pair, 2 Leafs and Leaf{v:3}; h's Pair and 2 Leafs.
    assert_eq!(ops, 22, "every allocation is freed exactly once");
}

#[test]
fn c_inout_class_parameters_are_rejected() {
    assert!(
        err_c(&format!(
            "{RC} fn setin(inout l: Leaf) {{ }} }} #[entry] fn main() {{}}"
        ))
        .contains("`inout` class parameters")
    );
}

#[test]
fn c_externs_cannot_take_class_objects() {
    let e = err_c(
        "mod m { #![memory(rc)] class L { v: u32 } extern fn f(l: L); } #[entry] fn main() {}",
    );
    assert!(
        e.contains("extern parameters") || e.contains("only be used inside"),
        "{e}"
    );
}

// Byte strings (spec/syntax-v0.md section 2).

#[test]
fn byte_strings() {
    let src = r#"
fn sum(s: [u8]) -> u32 { var t = 0u32; var i = 0u32; while i < s.len() { t = t + (s[i] as u32); i = i + 1; } return t; }
#[entry] fn main() -> u32 {
    let a = b"AB\r\n";
    return sum(b"\x01\x02") * 1000 + (a[0] as u32) + (a[3] as u32) + a.len();
}"#;
    assert_eq!(ret_u32(src), 3 * 1000 + 65 + 10 + 4);
    assert!(
        compile_err(r#"#[entry] fn main() { let a = b"x"; a[0] = 1u8; }"#)
            .contains("declared with `let`")
    );
    assert!(
        compile_err(r#"fn w(inout s: [u8]) {} #[entry] fn main() { w(&b"x"); }"#)
            .contains("declared with `var`")
    );
    assert!(compile_err(r#"#[entry] fn main() -> u32 { return b"x"; }"#).contains("byte string"));
    assert!(compile_err(r#"#[entry] fn main() { let a = b"\q"; }"#).contains("unknown escape"));
    assert!(compile_err(r#"#[entry] fn main() { let a = b"abc; }"#).contains("unterminated"));
    // `//` inside a byte string is not a comment; `\x` needs two hex digits.
    assert_eq!(
        ret_u32(
            r#"fn n(s: [u8]) -> u32 { return s.len(); } #[entry] fn main() -> u32 { return n(b"http://x"); } // done"#
        ),
        8
    );
    assert!(compile_err(r#"#[entry] fn main() { let a = b"\x+1"; }"#).contains("bad `\\x` escape"));
}

// Floats (G4: IEEE 754, no fast-math).

#[test]
fn floats_round_to_their_width() {
    // 0.1 + 0.2 == 0.3 holds in f32 but not in f64.
    let src = "#[entry] fn main() -> u32 {
        let a = 0.1f32; let b = 0.2f32;
        let c = 0.1; let d = 0.2;
        var r = 0u32;
        if a + b == 0.3f32 { r = r + 1; }
        if c + d != 0.3 { r = r + 10; }
        return r;
    }";
    assert_eq!(ret_u32(src), 11);
}

#[test]
fn float_arithmetic_and_conversions() {
    let src = "#[entry] fn main() -> i32 {
        let x = 7 as f32;
        let y = x / 2.0f32 * -1.5f32;     // -5.25
        let z = (y - 0.5f32) as i32;        // -5.75 truncates to -5
        let w = (2.5 as f32) as f64 * 4.0;  // 10.0
        return z * 100 + (w as i32);
    }";
    assert_eq!(ret_u32(src) as u32 as i32, -5 * 100 + 10);
}

#[test]
fn nan_compares_unordered_and_does_not_convert() {
    let src = "#[entry] fn main() -> u32 { let z = 0.0; let n = z / z; var r = 0u32; if n != n { r = 1; } if n < 1.0 || n >= 1.0 { r = 9; } return r; }";
    assert_eq!(ret_u32(src), 1);
    let trap = "#[entry] fn main() -> u32 { let z = 0.0; let n = z / z; return n as u32; }";
    assert_eq!(run(trap).unwrap_err().kind, "trap");
    let big = "#[entry] fn main() -> u8 { let x = 300.0f32; return x as u8; }";
    assert_eq!(run(big).unwrap_err().kind, "trap");
}

#[test]
fn float_misuse_is_rejected() {
    assert!(
        compile_err("#[entry] fn main() { let x = 1.5f32; let y = x * 2; }")
            .contains("write it with a fraction")
    );
    assert!(
        compile_err("#[entry] fn main() { let x = 1.5f32; let y = x % 2.0f32; }")
            .contains("cannot be used on floats")
    );
    assert!(
        compile_err("#[entry] fn main() { let x = 1.5f32; let y = 2.0f64; let z = x + y; }")
            .contains("expected")
    );
    assert!(compile_err("#[entry] fn main() { let x: u32 = 1.5; }").contains("expected"));
    assert!(compile_err("#[entry] fn main() { let x = 1.5u32; }").contains("needs a float type"));
    // `0..3` is still a range, not a float.
    compile("fn n(s: [u8]) -> u32 { return s.len(); } #[entry] fn main() -> u32 { let a = [0u8; 4]; return n(a[0..3]); }").unwrap();
}

// Regression tests from the independent review of floats.

fn ret_f(src: &str) -> f64 {
    match run(src).unwrap() {
        Outcome::Returned(Val::Float { v, .. }) => v,
        o => panic!("{o:?}"),
    }
}

#[test]
fn float_conversions_round_once() {
    assert_eq!(
        ret_f("#[entry] fn main() -> f32 { let x = 9007199791611905u64; return x as f32; }"),
        9007199791611905u64 as f32 as f64
    );
    assert_eq!(
        ret_f("#[entry] fn main() -> f32 { return 1.00000005960464477550f32; }"),
        "1.00000005960464477550".parse::<f32>().unwrap() as f64
    );
    assert_eq!(
        ret_f("#[entry] fn main() -> f32 { return 340282356779733661637539395458142568447.0f32; }"),
        f32::MAX as f64
    );
    let m = onuri_interp::parse::parse("onuri.ir 0\nentry\nfn @main() -> f32 {\n^entry:\n    %x = const f32 1152921573326323713\n    ret %x\n}\n").unwrap();
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    assert_eq!(
        vm.run_entry().unwrap(),
        Outcome::Returned(Val::Float {
            v: 1152921642045800448.0,
            bits: 32
        })
    );
    for lit in ["1e40", "NaN", "-inf"] {
        let src = format!(
            "onuri.ir 0\nentry\nfn @main() -> f64 {{\n^entry:\n    %x = const f64 {lit}\n    ret %x\n}}\n"
        );
        onuri_interp::parse::parse(&src).unwrap();
    }
}

#[test]
fn float_volatile_and_global_suffixes_are_rejected() {
    assert!(
        compile_err("#[entry] fn main() { let v = unsafe { Volatile<f32>::at(16) }; }")
            .contains("hold integers")
    );
    assert!(
        compile_err("global var g: f32 = -1.5u8; #[entry] fn main() {}")
            .contains("initializer has type")
    );
    assert!(
        compile_err("global var g: f64 = -1.5f32; #[entry] fn main() {}")
            .contains("initializer has type")
    );
    assert_eq!(
        ret_f("global var g: f64 = -1.5; #[entry] fn main() -> f64 { return g; }"),
        -1.5
    );
}

#[test]
fn non_ascii_source_is_an_error_not_a_crash() {
    for src in [
        "fn main() { é }",
        "fn main() { let x = 1; } // café — ok\nfn g() { → }",
    ] {
        let e = compile(src).unwrap_err().to_json();
        assert!(e.contains("unexpected character `"), "{e}");
    }
    let e = compile("fn main() { é }").unwrap_err().to_json();
    assert!(e.contains("`é`"), "{e}");
}

#[test]
fn spec_long_forms_compile_and_listed_gaps_are_rejected() {
    // spec/syntax-v0.md section 5, "Not in the v0 frontend": the long forms work...
    let ok = "extern fn output(v: u32);\nglobal var n: u32 = 8;\n#[entry] fn main() {\n    var a: [u32; 4] = [0u32; 4];\n    var i = 0u32;\n    while i < 4 { a[i] = i; i = i + 1; }\n    output(a[3] + n);\n}";
    assert!(compile(ok).is_ok(), "{:?}", compile(ok).err());
    // `const` items and array list literals are in (RFC-0012 4.1, 4.2; ADR-0012 step 4).
    for now_ok in [
        "const N: u32 = 8;\n#[entry] fn main() { }",
        "#[entry] fn main() { let a = [1u32, 2, 3]; }",
    ] {
        assert!(compile(now_ok).is_ok(), "{:?}", compile(now_ok).err());
    }
    // ...and the listed short forms are rejected, not silently accepted.
    for bad in [
        "fn f() -> (u32, u32) { return (1, 2); }\n#[entry] fn main() { }",
        "struct P { x: u32 }\n#[entry] fn main() { }",
        "fn f() -> Option<u32> { return None; }\n#[entry] fn main() { }",
        "#[entry] fn main() { let b = Box::new(5u32); }",
        // The v0 frontend rules: no inference across statements, read-only parameters,
        // arrays are not values, literal globals.
        "#[entry] fn main() { var a = [0u32; 4]; var i = 0; a[i] = 1; }",
        "fn f(x: u32) { x = x + 1; }\n#[entry] fn main() { }",
        "#[entry] fn main() { var a = [1u32; 2]; var b = a; }",
        "global var g: [u32; 4] = [0u32; 4];\n#[entry] fn main() { var b = g; }",
        "global var g: u32 = 1 + 1;\n#[entry] fn main() { }",
    ] {
        assert!(compile(bad).is_err(), "accepted: {bad}");
    }
}

// Resources returned from functions and held in other resources.

const OWNERS: &str = "
fn open(id: u32) -> Conn { return Conn { id: id, sent: 0 }; }
fn open_local(id: u32) -> Conn { let c = Conn { id: id, sent: 0 }; return c; }
fn open_via(id: u32) -> Conn { return open_local(id); }
fn pass(sink c: Conn) -> Conn { return c; }
fn pick(sink a: Conn, sink b: Conn, first: bool) -> Conn { if first { return a; } return b; }
#[drop(shut)] resource struct Sess { conn: Conn, n: u32 }
fn shut(sink s: Sess) { log = log * 10 + 9; }
resource struct Pair { a: Conn, b: Conn }
";

fn own(body: &str) -> u64 {
    ret_u32(&format!(
        "{RES} {OWNERS} #[entry] fn main() -> u32 {{ {body} }}"
    ))
}

fn own_err(body: &str) -> String {
    compile_err(&format!(
        "{RES} {OWNERS} #[entry] fn main() -> u32 {{ {body} }}"
    ))
}

#[test]
fn returned_resources_are_dropped_once_by_the_receiver() {
    assert_eq!(
        own("{ var a = open(5); bump(&a); } return log * 10 + drops;"),
        51
    );
    assert_eq!(
        own("{ let a = open_local(6); } return log * 10 + drops;"),
        61
    );
    assert_eq!(own("{ let a = open_via(7); } return log * 10 + drops;"), 71);
    assert_eq!(
        own("{ let a = open(8); var b = pass(a); bump(&b); } return log * 10 + drops;"),
        81
    );
    // The callee drops the one it does not return; the caller drops the returned one later.
    assert_eq!(
        own("{ let x = open(1); let y = open(2); let z = pick(x, y, true); } return log;"),
        21
    );
    assert_eq!(
        own("{ let x = open(1); let y = open(2); let z = pick(x, y, false); } return log;"),
        12
    );
    // Fields survive the move.
    assert_eq!(
        own("var a = open(3); bump(&a); let b = pass(a); return b.sent;"),
        1
    );
}

#[test]
fn nested_resources_drop_outer_destructor_then_fields() {
    assert_eq!(
        own("{ let c = open(3); let s = Sess { conn: c, n: 0 }; } return log * 10 + drops;"),
        931
    );
    assert_eq!(
        own("{ var s = Sess { conn: open(4), n: 1 }; bump(&s.conn); peek(s.conn); } return log;"),
        94
    );
    assert_eq!(
        own("{ let p = Pair { a: open(1), b: Conn { id: 2, sent: 0 } }; } return log;"),
        12
    );
    // Moving the outer value moves its fields with it.
    assert_eq!(
        own("{ let s = Sess { conn: open(5), n: 0 }; let t = s; } return log * 10 + drops;"),
        951
    );
    assert_eq!(
        own("let s = Sess { conn: open(5), n: 2 }; return s.conn.id + s.n;"),
        7
    );
}

#[test]
fn resource_ownership_errors_for_returns_and_fields() {
    assert!(
        own_err("let s = Sess { conn: open(1), n: 0 }; let c = s.conn; return 0;")
            .contains("out of a field")
    );
    assert!(
        own_err("let s = Sess { conn: open(1), n: 0 }; take(s.conn); return 0;")
            .contains("out of a field")
    );
    assert!(
        own_err("let c = open(1); let s = Sess { conn: c, n: 0 }; return peek(c);")
            .contains("was moved")
    );
    assert!(own_err("open(1); return 0;").contains("bind the result"));
    assert!(own_err("return peek(open(1));").contains("by its name"));
    assert!(
        own_err("let c = open(1); while true { let s = Sess { conn: c, n: 0 }; } return 0;")
            .contains("inside a loop")
    );
    assert!(
        compile_err(&format!(
            "{RES} fn f(c: Conn) -> Conn {{ return c; }} #[entry] fn main() {{}}"
        ))
        .contains("lent")
    );
    assert!(
        compile_err(&format!(
            "{RES} fn f(c: Conn) -> Conn {{ return; }} #[entry] fn main() {{}}"
        ))
        .contains("missing return")
    );
    assert!(
        compile_err("resource struct R { r: R } #[entry] fn main() {}").contains("contains itself")
    );
    assert!(
        compile_err("resource struct A { b: B } resource struct B { a: A } #[entry] fn main() {}")
            .contains("contains itself")
    );
    assert!(
        compile_err(&format!(
            "{RES} resource struct L {{ cs: [Conn; 2] }} #[entry] fn main() {{}}"
        ))
        .contains("arrays")
    );
    // Inner resources may be declared after the outer one.
    assert_eq!(
        ret_u32(
            "resource struct O { i: I } resource struct I { v: u32 } #[entry] fn main() -> u32 { let o = O { i: I { v: 3 } }; return o.i.v; }"
        ),
        3
    );
}

#[test]
fn nested_drop_glue_keeps_no_heap() {
    let src = |cap: &str| {
        format!(
            "extern fn note(v: u32);
#[drop(close)] resource struct F {{ id: u32 }}
{cap} fn close(sink f: F) {{ note(f.id); }}
resource struct W {{ f: F }}
#[cap(no_heap)] fn make(id: u32) -> W {{ return W {{ f: F {{ id: id }} }}; }}
#[cap(no_heap)] #[entry] fn main() {{ let w = make(1); }}"
        )
    };
    let ok =
        compile(&src("#[cap(no_heap)]").replace("extern fn", "#[cap(no_heap)] extern fn")).unwrap();
    check(&ok).unwrap();
    let bad = compile(&src("").replace("extern fn", "#[cap(no_heap)] extern fn")).unwrap();
    assert!(check(&bad).is_err());
}

#[test]
fn a_returns_and_nests_resources() {
    let src = "
global var log: u32 = 0;
#[drop(close)] resource struct Conn { id: u32 }
fn close(c: Conn) { log = log * 10 + c.id; }
resource struct Sess { conn: Conn }
fn open(id: u32) -> Conn { return Conn { id: id }; }
fn pass(c: Conn) -> Conn { return c; }
fn peek(c: &Conn) -> u32 { return c.id; }
#[entry] fn main() -> u32 {
    { let a = open(2); let b = pass(a); let s = Sess { conn: b }; log = log * 10 + peek(&s.conn); }
    return log;
}";
    assert_eq!(ret_a(src), 22);
    assert!(
        err_a(&src.replace(
            "let s = Sess { conn: b };",
            "let s = Sess { conn: b }; peek(&b);"
        ))
        .contains("was moved")
    );
}

// Regression tests from the independent review of returned and nested resources.

#[test]
fn nested_destructor_cannot_be_called_directly() {
    assert!(
        own_err("{ let s = Sess { conn: open(1), n: 0 }; shut(s); } return 0;")
            .contains("destructor")
    );
    // A destructor of a flat resource may still be called (it consumes the value once).
    assert_eq!(
        res("{ let a = Conn { id: 3, sent: 0 }; close(a); } return log * 10 + drops;"),
        31
    );
}

#[test]
fn resource_returns_need_an_internal_caller() {
    assert!(
        compile_err(&format!(
            "{RES} extern fn mk() -> Conn; #[entry] fn main() {{}}"
        ))
        .contains("extern")
    );
    assert!(
        compile_err(&format!(
            "{RES} {OWNERS} #[entry] fn main() -> Conn {{ return open(1); }}"
        ))
        .contains("cannot return resources")
    );
}

#[test]
fn a_rejects_moving_a_borrowed_resource() {
    let pre = "
global var log: u32 = 0;
#[drop(close)] resource struct Conn { id: u32 }
fn close(c: Conn) { log = log * 10 + c.id; }
resource struct Sess { conn: Conn }
fn open(id: u32) -> Conn { return Conn { id: id }; }
fn peek(c: &Conn) -> u32 { return c.id; }";
    for body in [
        "let c = open(1); let r = &c; let s = Sess { conn: c }; return peek(r);",
        "let s = Sess { conn: open(1) }; let r = &s.conn; let t = s; return peek(r);",
        "let c = open(1); let r = &c; { let d = c; } return log * 10 + peek(r);",
    ] {
        let e = err_a(&format!("{pre} #[entry] fn main() -> u32 {{ {body} }}"));
        assert!(e.contains("borrows"), "{body}: {e}");
    }
    // Moving after the last use of the borrow is fine.
    assert_eq!(
        ret_a(&format!(
            "{pre} #[entry] fn main() -> u32 {{ let c = open(4); let r = &c; let v = peek(r); let s = Sess {{ conn: c }}; return v; }}"
        )),
        4
    );
}

// Candidate A: functions that return views (`&[T]`).

const VIEWS: &str = "
fn field(rec: &[u32], k: u32) -> &[u32] {
    var i = 0u32;
    var start = 0u32;
    var seen = 0u32;
    while i < rec.len() {
        if rec[i] == 0 {
            if seen == k { return &rec[start..i]; }
            seen = seen + 1;
            start = i + 1;
        }
        i = i + 1;
    }
    if seen == k { return &rec[start..i]; }
    return &rec[0..0];
}
fn sum(v: &[u32]) -> u32 { var s = 0u32; var i = 0u32; while i < v.len() { s = s + v[i]; i = i + 1; } return s; }
fn tail(v: &mut [u32]) -> &mut [u32] { return &mut v[1..v.len()]; }
fn whole(a: &[u32; 6]) -> &[u32] { return a; }
";

fn view_a(body: &str) -> u64 {
    ret_a(&format!("{VIEWS} #[entry] fn main() -> u32 {{ {body} }}"))
}

fn view_a_err(body: &str) -> String {
    err_a(&format!("{VIEWS} #[entry] fn main() -> u32 {{ {body} }}"))
}

const REC: &str = "var r = [0u32; 6]; r[0] = 1; r[1] = 2; r[3] = 5; r[4] = 6; r[5] = 7;";

#[test]
fn a_returned_views() {
    // Fields of 1 2 0 5 6 7: [1, 2] and [5, 6, 7].
    assert_eq!(
        view_a(&format!(
            "{REC} let f = field(&r, 1); return f.len() * 100 + sum(f);"
        )),
        318
    );
    assert_eq!(
        view_a(&format!(
            "{REC} return sum(field(&r, 0)) * 10 + field(&r, 2).len();"
        )),
        30
    );
    assert_eq!(
        view_a(&format!("{REC} let f = field(&r, 1); return f[2];")),
        7
    );
    assert_eq!(view_a(&format!("{REC} return field(&r, 1)[0];")), 5);
    assert_eq!(
        view_a(&format!(
            "{REC} let w = whole(&r); return w.len() + sum(w);"
        )),
        27
    );
    // A mutable view writes through to the array.
    assert_eq!(
        view_a(&format!(
            "{REC} {{ let t = tail(&mut r); t[0] = 9; }} return r[1];"
        )),
        9
    );
    // Bounds are checked on the returned view.
    let src =
        format!("{VIEWS} #[entry] fn main() -> u32 {{ {REC} let f = field(&r, 0); return f[2]; }}");
    let m = onuri_interp::front::compile_with(&src, onuri_interp::front::Candidate::A).unwrap();
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    assert!(!matches!(vm.run_entry(), Ok(Outcome::Returned(_))));
}

#[test]
fn a_returned_view_borrow_errors() {
    // The returned view borrows `r`: changing `r` while it is in use is rejected.
    assert!(
        view_a_err(&format!(
            "{REC} let f = field(&r, 1); r[0] = 3; return f[0];"
        ))
        .contains("borrows")
    );
    assert!(
        view_a_err(&format!(
            "{REC} let t = tail(&mut r); let x = r[0]; t[0] = 1; return x;"
        ))
        .contains("still in use")
    );
    // A view of a local cannot be returned, nor a view of a different parameter.
    assert!(
        err_a("fn bad(v: &[u32]) -> &[u32] { var a = [0u32; 2]; return &a[0..1]; } #[entry] fn main() {}")
            .contains("borrow from the parameter")
    );
    assert!(
        err_a("fn bad(v: &[u32], w: &[u32]) -> &[u32] { return w; } #[entry] fn main() {}")
            .contains("exactly one reference parameter")
    );
    assert!(
        err_a("fn bad(v: &[u32]) -> &mut [u32] { return v; } #[entry] fn main() {}")
            .contains("`&mut` parameter")
    );
    assert!(view_a_err(&format!("{REC} field(&r, 1); return 0;")).contains("returns a view"));
    // B and C have no reference types at all.
    assert!(
        compile_err("fn f(v: [u32]) -> &[u32] { return v; } #[entry] fn main() {}")
            .contains("no reference types")
    );
}

#[test]
fn a_returned_view_argument_overlap() {
    let pre = "fn add(d: &mut [u32], s: &[u32]) { var i = 0u32; while i < s.len() { d[i] = d[i] + s[i]; i = i + 1; } }";
    let src = |body: &str| format!("{VIEWS} {pre} #[entry] fn main() -> u32 {{ {REC} {body} }}");
    assert!(err_a(&src("add(&mut r, field(&r, 1)); return 0;")).contains("overlapping"));
    assert!(err_a(&src("add(tail(&mut r), &r); return 0;")).contains("overlapping"));
    assert_eq!(
        ret_a(&src(
            "var o = [0u32; 3]; add(&mut o, field(&r, 1)); return o[0] + o[2];"
        )),
        12
    );
}

#[test]
fn a_nested_and_sliced_view_calls_keep_their_borrow() {
    let pre = "fn add(d: &mut [u32], s: &[u32]) { var i = 0u32; while i < s.len() { d[i] = d[i] + s[i]; i = i + 1; } }";
    let src = |body: &str| format!("{VIEWS} {pre} #[entry] fn main() -> u32 {{ {REC} {body} }}");
    for body in [
        "let t = tail(tail(&mut r)); let u = tail(&mut r); t[0] = 1; u[1] = 2; return t[0];",
        "let g = field(field(&r, 1), 0); r[3] = 3; return g[0];",
        "let g = field(field(&r, 1), 0); tail(&mut r)[2] = 99; return g[0];",
        "let t = tail(tail(&mut r)); let x = r[0]; t[0] = 1; return x;",
        "let s = &field(&r, 1)[0..2]; r[3] = 9; return s[0];",
        "let s = &mut tail(&mut r)[0..2]; let u = tail(&mut r); s[1] = 1; u[1] = 2; return s[1];",
        "add(&mut r, &field(&r, 1)[0..2]); return r[0];",
    ] {
        assert!(compile_a(&src(body)).is_err(), "accepted: {body}");
    }
    assert_eq!(
        ret_a(&src(
            "let g = field(field(&r, 1), 0); return g.len() + g[2];"
        )),
        10
    );
}

fn compile_a(src: &str) -> Result<onuri_interp::ir::Module, onuri_interp::Diag> {
    onuri_interp::front::compile_with(src, onuri_interp::front::Candidate::A)
}

// Candidate A: views stored in resource fields.

const READER: &str = "
resource struct Reader { buf: &[u32], pos: u32 }
fn done(r: &Reader) -> bool { return r.pos >= r.buf.len(); }
fn next(r: &mut Reader) -> &[u32] {
    let n = r.buf[r.pos];
    let start = r.pos + 1;
    r.pos = start + n;
    return &r.buf[start..start + n];
}
fn sum(v: &[u32]) -> u32 { var s = 0u32; var i = 0u32; while i < v.len() { s = s + v[i]; i = i + 1; } return s; }
resource struct Writer { out: &mut [u32], n: u32 }
fn put(w: &mut Writer, v: u32) { w.out[w.n] = v; w.n = w.n + 1; }
";

/// Message 2 [3 4] 1 [5] 0 [] 3 [1 1 1]: token sums 7 5 0 3.
const MSG: &str = "var m = [0u32; 10]; m[0] = 2; m[1] = 3; m[2] = 4; m[3] = 1; m[4] = 5; m[6] = 3; m[7] = 1; m[8] = 1; m[9] = 1;";

fn reader_a(body: &str) -> Result<onuri_interp::ir::Module, onuri_interp::Diag> {
    compile_a(&format!(
        "{READER} #[entry] fn main() -> u32 {{ {MSG} {body} }}"
    ))
}

#[test]
fn a_views_stored_in_resources() {
    let run = |body: &str| {
        let m = reader_a(body).unwrap();
        let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
        match vm.run_entry().unwrap() {
            Outcome::Returned(Val::Int { v, .. }) => v,
            o => panic!("{o:?}"),
        }
    };
    assert_eq!(
        run(
            "var r = Reader { buf: &m, pos: 0 }; var acc = 0u32; while !done(&r) { let t = next(&mut r); acc = acc * 10 + sum(t); } return acc;"
        ),
        7503
    );
    assert_eq!(
        run("let r = Reader { buf: &m[1..3], pos: 0 }; return r.buf.len() * 10 + r.buf[1];"),
        24
    );
    // A mutable stored view writes through to its array.
    assert_eq!(
        run(
            "var o = [0u32; 3]; { var w = Writer { out: &mut o, n: 0 }; put(&mut w, 8); put(&mut w, 9); } return o[0] * 10 + o[1];"
        ),
        89
    );
    // After the reader's last use, the array may change again.
    assert_eq!(
        run("let r = Reader { buf: &m, pos: 0 }; let n = r.buf[0]; m[0] = 7; return n + m[0];"),
        9
    );
}

#[test]
fn a_stored_view_borrow_errors() {
    for body in [
        // The array changes while the reader that borrows it is still used.
        "let r = Reader { buf: &m, pos: 0 }; m[0] = 1; return r.buf[0];",
        // A view returned from the reader keeps the array borrowed too.
        "var r = Reader { buf: &m, pos: 0 }; let t = next(&mut r); m[1] = 0; return sum(t);",
        // Two writers on one array.
        "var w = Writer { out: &mut m, n: 0 }; var v = Writer { out: &mut m, n: 0 }; put(&mut w, 1); put(&mut v, 2); return 0;",
        // `&mut` field from a shared borrow.
        "var w = Writer { out: &m, n: 0 }; return 0;",
        // Writing through a shared stored view.
        "let r = Reader { buf: &m, pos: 0 }; r.buf[0] = 1; return 0;",
    ] {
        assert!(reader_a(body).is_err(), "accepted: {body}");
    }
    assert!(
        compile_a(&format!("{READER} fn mk(b: &[u32]) -> Reader {{ return Reader {{ buf: b, pos: 0 }}; }} #[entry] fn main() {{}}"))
            .unwrap_err().msg.contains("cannot be returned")
    );
    assert!(
        compile_a(&format!(
            "{READER} resource struct Box2 {{ r: Reader }} #[entry] fn main() {{}}"
        ))
        .unwrap_err()
        .msg
        .contains("another resource")
    );
    assert!(
        compile_a("resource struct P { p: &u32 } #[entry] fn main() {}")
            .unwrap_err()
            .msg
            .contains("view")
    );
    // B and C have no reference types.
    assert!(
        compile_err("resource struct R { b: &[u32] } #[entry] fn main() {}").contains("reference")
    );
}

// Regression tests from the independent review of stored views.

#[test]
fn a_stored_views_in_one_literal_do_not_conflict() {
    let pre = "resource struct RW { a: &[u32], b: &mut [u32] }
resource struct WW { a: &mut [u32], b: &mut [u32] }
fn bump(v: &mut [u32]) -> u32 { v[0] = 50; return 1; }";
    for body in [
        "var x = RW { a: &m, b: &mut m }; return 0;",
        "var x = WW { a: &mut m, b: &mut m }; return 0;",
        "let r = Reader { buf: &m, pos: bump(&mut m) }; return r.buf[0];",
        "var w = Writer { out: &mut m, n: m[0] }; return 0;",
    ] {
        assert!(
            compile_a(&format!(
                "{READER} {pre} #[entry] fn main() -> u32 {{ {MSG} {body} }}"
            ))
            .is_err(),
            "accepted: {body}"
        );
    }
    assert!(
        compile_a(&format!(
            "{READER} {pre} #[entry] fn main() -> u32 {{ {MSG} var o = [0u32; 2]; var x = RW {{ a: &m, b: &mut o }}; return 0; }}"
        ))
        .is_ok()
    );
}

#[test]
fn a_holder_with_a_destructor_borrows_until_dropped() {
    let pre = "global var G: u32 = 0;
#[drop(fin)] resource struct D { buf: &[u32] }
fn fin(x: D) { G = x.buf[0]; }
fn get() -> u32 { return G; }
resource struct S { a: [u32; 4] }
fn eat(s: S) {}";
    let src =
        |body: &str| format!("{pre} #[entry] fn main() -> u32 {{ var m = [1u32; 4]; {body} }}");
    assert!(compile_a(&src("{ let d = D { buf: &m }; m[0] = 42; } return get();")).is_err());
    assert!(
        compile_a(&src(
            "{ let s = S { a: [3u32; 4] }; let d = D { buf: &s.a }; eat(s); } return get();"
        ))
        .is_err()
    );
    assert_eq!(
        ret_a(&src("{ let d = D { buf: &m }; } m[0] = 42; return get();")),
        1
    );
}

// `#![cap(no_heap)]` file/module attribute (spec/syntax-v0.md section 3).

const CHECKSUM: &str = "
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
fn fletcher(d: [u8]) -> u32 {
    var a = 0u32;
    var b = 0u32;
    var i = 0u32;
    while i < d.len() {
        a = (a + (d[i] as u32)) % 255;
        b = (b + a) % 255;
        i = i + 1;
    }
    return b * 256 + a;
}
#[cap(no_heap)] #[entry]
fn main() {
    var buf: [u8; 40] = [0u8; 40];
    let n: u32 = input_len();
    var i = 0u32;
    while i < n { buf[i] = input(i) as u8; i = i + 1; }
    output(fletcher(buf[0..n]));
}";

#[test]
fn file_cap_no_heap_covers_fns_and_externs() {
    check(&compile(&format!("#![cap(no_heap)]{CHECKSUM}")).unwrap()).unwrap();
}

#[test]
fn missing_no_heap_names_the_fix() {
    let errs = check(&compile(CHECKSUM).unwrap()).unwrap_err();
    let d = errs
        .iter()
        .find(|d| d.msg.contains("calls extern `@input_len`"))
        .expect("extern call rejected");
    assert!(
        d.msg.contains("mark `input_len` with `#[cap(no_heap)]` if the host does not allocate there, or write `#![cap(no_heap)]` for the whole file"),
        "{}",
        d.msg
    );
    assert_eq!(
        d.extra,
        vec![("cap", "no_heap".into()), ("fn", "@main".into())]
    );
    assert!(errs.iter().any(|d| {
        d.msg.contains("calls `@fletcher`")
            && d.msg
                .contains("mark `fletcher` with `#[cap(no_heap)]` if it does not use the heap")
    }));
}

#[test]
fn module_cap_no_heap_stays_in_its_module() {
    let src = |inner: &str| {
        format!(
            "extern fn tick();
mod m {{ #![cap(no_heap)] extern fn wfi(); #[entry] fn main() {{ wfi(); {inner} }} }}"
        )
    };
    let c = |s: &str| onuri_interp::front::compile_with(s, onuri_interp::front::Candidate::C);
    check(&c(&src("")).unwrap()).unwrap();
    // `tick` is outside the module, so it is not `no_heap`.
    let errs = check(&c(&src("tick();")).unwrap()).unwrap_err();
    assert!(errs[0].msg.contains("calls extern `@tick`"), "{errs:?}");
}

#[test]
fn cap_no_heap_still_rejects_heap_use() {
    // A file-level `no_heap` cannot hold an `rc` module.
    let rc = "mod r { #![memory(rc)] class C { v: u32 } }";
    assert!(
        err_c(&format!("#![cap(no_heap)] {rc} #[entry] fn main() {{}}"))
            .contains("cannot be inside a `#![cap(no_heap)]` module")
    );
    assert!(
        err_c("mod r { #![memory(rc)] #![cap(no_heap)] }").contains("cannot be `#![cap(no_heap)]`")
    );
    assert!(err_c("#![memory(rc)] #[entry] fn main() {}").contains("file-level"));
    assert!(err_c("#![cap(gpu)] #[entry] fn main() {}").contains("unknown module attribute"));
    // A module-level `no_heap` fn calling a fn that allocates is rejected by the checker.
    let src = "
mod r { #![memory(rc)] class C { v: u32 } fn mk() -> u32 { let c = C { v: 1u32 }; return c.v; } }
mod k { #![cap(no_heap)] #[entry] fn main() -> u32 { return mk(); } }";
    let m = onuri_interp::front::compile_with(src, onuri_interp::front::Candidate::C).unwrap();
    let errs = check(&m).unwrap_err();
    assert!(
        errs.iter().any(|d| d.msg.contains("calls `@mk`")),
        "{errs:?}"
    );
}

#[test]
fn attributes_on_a_mod_are_rejected_not_ignored() {
    let e = compile_err("#[cap(no_heap)] mod k { fn a() {} } #[entry] fn main() {}");
    assert!(e.contains("inside a module"), "{e}");
}
