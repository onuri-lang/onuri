//! Embedded L2 litmus (domains/embedded/VALUES.md) under candidate A: a ring buffer shared by a
//! UART receive interrupt and the main loop. Exercises E8, and with it E1-E3.

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{Machine, Outcome};

const L2: &str = include_str!("../../litmus/embedded/l2-ring.a.onu");

fn run(src: &str, host: EmbeddedHost) -> Machine<'static, EmbeddedHost> {
    let m = Box::leak(Box::new(compile_with(src, Candidate::A).unwrap()));
    let mut vm = Machine::new(m, host).unwrap();
    assert_eq!(vm.run_entry().unwrap(), Outcome::Halted);
    vm
}

fn bytes(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 + i / 256) as u8).collect()
}

#[test]
fn l2_passes_the_capability_checker_with_no_heap() {
    // E1-E3: every function is `cap(no_heap)`, nothing allocates, stacks are bounded.
    let m = compile_with(L2, Candidate::A).unwrap();
    assert!(m.fns.iter().all(|f| f.attrs.is_no_heap()));
    let report = check(&m).unwrap();
    let mut names: Vec<_> = report
        .stack_bounds
        .iter()
        .map(|(n, _)| n.as_str())
        .collect();
    names.sort();
    assert_eq!(names, ["@main", "@on_rx"]);
}

#[test]
fn l2_echoes_10000_bytes_with_interrupts_at_random_points() {
    // Stage 0 pass criterion: no lost or duplicated bytes across 10,000 interrupts at random
    // points. An interrupt comes before about one main-context instruction in 40 (main needs
    // about 20 per byte), so the ring runs part full but, for these seeds, never overflows.
    // (At 1 in 12 it overflows and drops, as the policy says; see the next tests.)
    let input = bytes(10_000);
    for seed in [1, 4, 9] {
        let vm = run(L2, EmbeddedHost::uart(input.clone(), 40, 1, seed));
        assert_eq!(vm.host.uart_tx(), input, "seed {seed}");
        assert!(vm.host.random_irqs > 4_000, "{}", vm.host.random_irqs);
        assert_eq!(vm.stats.heap_ops, 0); // E1
        assert_eq!(vm.stats.runtime_steps, 0); // E5
    }
}

#[test]
fn l2_drops_the_newest_bytes_when_full() {
    // Bursts of 10 into a ring of 8: bytes 8, 9 and 18, 19 are dropped; the rest keep order.
    let input = bytes(20);
    let vm = run(L2, EmbeddedHost::uart(input.clone(), 0, 10, 1));
    let expected: Vec<u8> = [&input[0..8], &input[10..18]].concat();
    assert_eq!(vm.host.uart_tx(), expected);
}

#[test]
fn l2_keeps_order_with_an_interrupt_before_every_instruction() {
    // Worst case: the ring stays full and drops, but what reaches main is an in-order
    // subsequence of the input (nothing duplicated or reordered).
    let input = bytes(300);
    let vm = run(L2, EmbeddedHost::uart(input.clone(), 1, 1, 1));
    let out = vm.host.uart_tx();
    assert!(!out.is_empty() && out.len() < input.len());
    let mut rest = input.iter();
    assert!(out.iter().all(|b| rest.any(|x| x == b)), "{out:?}");
}

#[test]
fn interrupts_are_masked_inside_critical() {
    // Main reads `n` twice in one critical section while interrupts would come before every
    // instruction; the reads must agree.
    let src = "
#[cap(no_heap)] extern fn uart_start(irq: u32);
#[cap(no_heap)] extern fn wfi();
global var n: u32 = 0u32;
#[cap(no_heap)] #[handler(interrupt(2))]
fn on_rx() {
    let dr = unsafe { Volatile<u32>::at(0x40011004) };
    let b = dr.read();
    critical { n = n +% 1; }
}
#[cap(no_heap)] #[entry]
fn main() {
    uart_start(2);
    var a = 0u32;
    var c = 0u32;
    loop {
        critical { a = n; c = a +% 1; c = c -% 1; c = n; }
        if a != c { let x = 1u8 / 0u8; }
        wfi();
    }
}";
    let vm = run(src, EmbeddedHost::uart(bytes(50), 1, 1, 1));
    assert!(vm.host.random_irqs > 0);
}

fn e8_errors(src: &str) -> Vec<String> {
    let m = compile_with(src, Candidate::A).unwrap();
    check(&m).unwrap_err().iter().map(|d| d.to_json()).collect()
}

#[test]
fn ring_slots_read_outside_critical_are_rejected() {
    // E8: main reads the shared slots without `critical`.
    let src = L2.replace("critical { b = buf[t % 8]; }", "b = buf[t % 8];");
    let errs = e8_errors(&src);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        errs[0].contains("(E8)")
            && errs[0].contains("\"global\": \"@buf\"")
            && errs[0].contains("\"fn\": \"@main\""),
        "{errs:?}"
    );
}

#[test]
fn ring_slots_written_outside_critical_are_rejected() {
    // E8: the handler writes the shared slots without `critical`.
    let src = L2.replace("critical { buf[h % 8] = b; }", "buf[h % 8] = b;");
    let errs = e8_errors(&src);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        errs[0].contains("(E8)") && errs[0].contains("\"fn\": \"@on_rx\""),
        "{errs:?}"
    );
}

#[test]
fn non_atomic_ring_index_is_rejected() {
    // E8: `head` as a plain `global var` read and written outside `critical`.
    let src = L2
        .replace(
            "global head: Atomic<u32> = 0u32;",
            "global var head: u32 = 0u32;",
        )
        .replace("head.load()", "head")
        .replace("head.store(h +% 1);", "head = h +% 1;");
    let errs = e8_errors(&src);
    assert!(
        !errs.is_empty()
            && errs
                .iter()
                .all(|e| e.contains("(E8)") && e.contains("\"global\": \"@head\"")),
        "{errs:?}"
    );
}

const PUSH: &str = "#[cap(no_heap)]\nfn push(r: &mut [u8], i: u32, b: u8) { r[i] = b; }\n\n";

fn with_push(stmt: &str) -> String {
    format!("{PUSH}{L2}").replace("critical { buf[h % 8] = b; }", stmt)
}

#[test]
fn mut_borrow_of_the_shared_global_is_rejected() {
    // Under A: `&mut` of the handler-shared `global var` outside `critical` is an E8 error
    // (ADR-0003 embedded condition). Since RFC-0012 §4.7.3 the frontend no longer asks for
    // `critical` around every borrow of every global: whether a handler shares it is decided on
    // the whole program, and the IR checker keeps failing E8 for this shared one.
    for stmt in [
        "push(&mut buf, h % 8, b);",
        "push(&mut buf[0..8], h % 8, b);",
        "let r = &mut buf; r[h % 8] = b;",
        "let r = &mut buf[h % 8]; *r = b;",
        "let r = &buf; let x = r[0];",
    ] {
        let errs = e8_errors(&with_push(stmt));
        assert!(
            !errs.is_empty()
                && errs
                    .iter()
                    .all(|e| e.contains("(E8)") && e.contains("\"global\": \"@buf\"")),
            "{stmt}: {errs:?}"
        );
    }
}

#[test]
fn mut_borrow_of_the_shared_global_inside_critical_compiles_but_fails_check() {
    // The frontend allows the borrow inside `critical`: in v0 source the reference cannot
    // outlive the block. The IR checker cannot see that, so passing the address of a shared
    // global to a call is an E8 error (spec/ir-v0.md section 6). The program still runs.
    let src = with_push("critical { push(&mut buf, h % 8, b); }");
    let errs = e8_errors(&src);
    assert!(
        !errs.is_empty()
            && errs
                .iter()
                .all(|e| e.contains("(E8)") && e.contains("\"global\": \"@buf\"")),
        "{errs:?}"
    );
    let input = bytes(500);
    let vm = run(&src, EmbeddedHost::uart(input.clone(), 40, 1, 7));
    assert_eq!(vm.host.uart_tx(), input);
}

#[test]
fn array_globals_need_a_repeat_initializer_and_element_access() {
    let err = |s: &str| compile_with(s, Candidate::A).unwrap_err().msg;
    assert!(err("global var g: [u8; 4] = 0u8; #[entry] fn main() {}").contains("`[literal; N]`"));
    assert!(
        err("global var g: [u8; 4] = [0u8; 3]; #[entry] fn main() {}").contains("`[literal; N]`")
    );
    assert!(
        err(
            "global var g: [u8; 4] = [0u8; 4]; #[entry] fn main() -> u8 { let x = g; return 0u8; }"
        )
        .contains("whole array")
    );
    // Out-of-bounds element access traps.
    let m = compile_with(
        "global var g: [u8; 4] = [9u8; 4]; #[entry] fn main() -> u8 { var i = 4u32; return g[i]; }",
        Candidate::A,
    )
    .unwrap();
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    assert_eq!(vm.run_entry().unwrap_err().kind, "trap");
}

// Regressions from the PR #30 review.

const UART: &str = "
#[cap(no_heap)] extern fn uart_start(irq: u32);
#[cap(no_heap)] extern fn wfi();
#[cap(no_heap)] extern fn timer_start(period_ms: u32, irq: u32);
";

fn a(src: &str) -> onuri_interp::ir::Module {
    compile_with(&format!("{UART}{src}"), Candidate::A).unwrap()
}

#[test]
fn access_through_a_reference_still_counts_for_the_handler() {
    // The handler reaches `cnt` only through `&mut` (inside critical); main's unprotected
    // element access must still be an E8 error.
    let m = a("
global var cnt: [u32; 1] = [0u32; 1];
#[cap(no_heap)] fn bump(r: &mut [u32]) { r[0] = r[0] +% 1; }
#[cap(no_heap)] #[handler(interrupt(2))]
fn on_rx() { critical { bump(&mut cnt); } }
#[cap(no_heap)] #[entry]
fn main() { uart_start(2); loop { cnt[0] = cnt[0] +% 1; wfi(); } }");
    let errs: Vec<String> = check(&m).unwrap_err().iter().map(|d| d.to_json()).collect();
    assert!(
        !errs.is_empty()
            && errs
                .iter()
                .all(|e| e.contains("(E8)") && e.contains("\"global\": \"@cnt\""))
            && errs.iter().any(|e| e.contains("\"fn\": \"@main\"")),
        "{errs:?}"
    );
}

#[test]
fn control_flow_inside_an_index_does_not_hide_the_access() {
    let src = L2.replace(
        "critical { b = buf[t % 8]; }",
        "b = buf[(t % 8) + ((t == 9999u32 && t == 9999u32) as u32)];",
    );
    let errs = e8_errors(&src);
    assert!(
        !errs.is_empty() && errs.iter().all(|e| e.contains("\"global\": \"@buf\"")),
        "{errs:?}"
    );
}

#[test]
fn branches_inside_critical_stay_critical() {
    // Critical depth follows the control flow, not the block.
    let src = L2.replace(
        "critical { b = buf[t % 8]; }",
        "critical { if t != 7u32 { b = buf[t % 8]; } else { b = buf[7]; } }",
    );
    check(&compile_with(&src, Candidate::A).unwrap()).unwrap();
}

fn runtime_err(m: &onuri_interp::ir::Module, host: EmbeddedHost) -> String {
    let mut vm = Machine::new(m, host).unwrap();
    vm.run_entry().unwrap_err().msg
}

#[test]
fn wfi_inside_critical_is_a_runtime_error() {
    let m = a("
global masked: Atomic<u32> = 0u32;
#[cap(no_heap)] #[handler(interrupt(2))]
fn on_rx() { let dr = unsafe { Volatile<u32>::at(0x40011004) }; let b = dr.read(); }
#[cap(no_heap)] #[entry]
fn main() { uart_start(2); timer_start(10, 2); loop { critical { masked.store(1); wfi(); masked.store(0); } } }");
    assert!(runtime_err(&m, EmbeddedHost::uart(vec![1, 2, 3], 0, 1, 1)).contains("`wfi`"));
    // The timer path too.
    assert!(runtime_err(&m, EmbeddedHost::new(3)).contains("`wfi`"));
}

#[test]
fn wfi_inside_a_handler_is_a_runtime_error() {
    let m = a("
#[cap(no_heap)] #[handler(interrupt(2))]
fn on_rx() { let dr = unsafe { Volatile<u32>::at(0x40011004) }; dr.write(dr.read()); wfi(); }
#[cap(no_heap)] #[entry]
fn main() { uart_start(2); loop { wfi(); } }");
    assert!(runtime_err(&m, EmbeddedHost::uart(vec![1, 2, 3], 0, 1, 1)).contains("`wfi`"));
}

#[test]
fn atomic_arrays_are_rejected() {
    let e = compile_with(
        "global a: Atomic<[u32; 4]> = [0u32; 4]; #[entry] fn main() {}",
        Candidate::A,
    )
    .unwrap_err();
    assert!(e.msg.contains("scalar"), "{e:?}");
}

const UNBALANCED: &str = "onuri.ir 0
global @g: u32 = 0

handler(interrupt(1))
fn @h() -> unit {
^entry:
    ret
}

entry
fn @main() -> unit {
^entry:
    critical.exit
    ret
}
";

#[test]
fn unbalanced_critical_exit_is_reported() {
    let m = onuri_interp::parse::parse(UNBALANCED).unwrap();
    let errs = check(&m).unwrap_err();
    assert!(
        errs.iter().any(|d| d.msg.contains("critical.exit without")),
        "{errs:?}"
    );
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    assert!(
        vm.run_entry()
            .unwrap_err()
            .msg
            .contains("critical.exit without")
    );
}

// Escapes of a shared global's address (PR #30 re-review). Each must be an E8 error.

const IR_H: &str = "onuri.ir 0
global @g: u32 = 0

handler(interrupt(1))
fn @h() -> unit {
^entry:
    %p = global.addr @g
    critical.enter
    %v = load %p
    %one = const u32 1
    %w = add.wrap %v, %one
    store %p, %w
    critical.exit
    ret
}
";

fn ir_e8(name: &str, rest: &str) {
    let m = onuri_interp::parse::parse(&format!("{IR_H}{rest}")).unwrap();
    let errs = check(&m).expect_err(name);
    assert!(
        errs.iter().any(|d| d.msg.contains("(E8)")),
        "{name}: {errs:?}"
    );
}

#[test]
fn returned_address_is_rejected() {
    ir_e8(
        "ret",
        "
fn @addr() -> ptr<u32, global> {
^entry:
    %p = global.addr @g
    ret %p
}
entry
fn @main() -> unit {
^entry:
    %q = call @addr()
    %z = const u32 7
    store %q, %z
    ret
}
",
    );
}

#[test]
fn address_spilled_inside_critical_is_rejected() {
    ir_e8(
        "spill",
        "
entry
fn @main() -> unit {
^entry:
    %s = stack.alloc ptr<u32, global>
    critical.enter
    %p = global.addr @g
    store %s, %p
    critical.exit
    %q = load %s
    %z = const u32 7
    store %q, %z
    ret
}
",
    );
}

#[test]
fn address_passed_to_a_call_inside_critical_is_rejected() {
    ir_e8(
        "identity call",
        "
fn @id(%x: ptr<u32, global>) -> ptr<u32, global> {
^entry(%x: ptr<u32, global>):
    ret %x
}
entry
fn @main() -> unit {
^entry:
    %p = global.addr @g
    critical.enter
    %q = call @id(%p)
    critical.exit
    %z = const u32 7
    store %q, %z
    ret
}
",
    );
}

#[test]
fn handler_reaching_the_global_through_a_returned_address_is_rejected() {
    let m = onuri_interp::parse::parse(
        "onuri.ir 0
global @g: u32 = 0
fn @addr() -> ptr<u32, global> {
^entry:
    %p = global.addr @g
    ret %p
}
handler(interrupt(1))
fn @h() -> unit {
^entry:
    %q = call @addr()
    %z = const u32 1
    store %q, %z
    ret
}
entry
fn @main() -> unit {
^entry:
    %p = global.addr @g
    %z = const u32 2
    store %p, %z
    ret
}
",
    )
    .unwrap();
    assert!(
        check(&m)
            .unwrap_err()
            .iter()
            .any(|d| d.msg.contains("(E8)"))
    );
}

#[test]
fn address_as_a_block_argument_is_rejected() {
    ir_e8(
        "block argument",
        "
entry
fn @main() -> unit {
^entry:
    critical.enter
    %p = global.addr @g
    critical.exit
    br ^next(%p)
^next(%q: ptr<u32, global>):
    ret
}
",
    );
}

#[test]
fn shared_helper_is_rejected_even_when_called_inside_critical() {
    // Known limit (spec/ir-v0.md section 6): each function starts at critical depth 0.
    let src = "
#[cap(no_heap)] extern fn uart_start(irq: u32);
global var buf: [u8; 8] = [0u8; 8];
#[cap(no_heap)] fn put(v: u8) { buf[0] = v; }
#[cap(no_heap)] #[handler(interrupt(2))]
fn on_rx() { critical { put(1u8); } }
#[cap(no_heap)] #[entry]
fn main() { uart_start(2); critical { put(2u8); } }";
    let errs = e8_errors(src);
    assert!(
        !errs.is_empty() && errs.iter().all(|e| e.contains("\"fn\": \"@put\"")),
        "{errs:?}"
    );
}

#[test]
fn same_literal_in_handler_and_main_is_not_shared_state() {
    // The frontend dedups identical literals into one read-only `@str.N`. Both contexts take
    // its address and pass it to a call, but rodata cannot be written, so there is no race.
    let src = r#"
#[cap(no_heap)] extern fn wfi();
global var n: u32 = 0u32;
#[cap(no_heap)] fn len(s: &str) -> u32 { return s.byte_len(); }
#[cap(no_heap)] #[handler(interrupt(2))]
fn on_rx() { let k = len("hi"); critical { n = n +% k; } }
#[cap(no_heap)] #[entry]
fn main() { let k = len("hi"); critical { n = n +% k; } wfi(); }"#;
    let m = compile_with(src, Candidate::A).unwrap();
    assert!(
        m.globals.iter().any(|g| g.bytes.is_some()),
        "expected a rodata literal"
    );
    check(&m).unwrap();
}

#[test]
fn mutable_global_passed_to_a_call_from_both_contexts_is_still_rejected() {
    // Same shape with a mutable `global var` in place of the literal: still an E8 error.
    let src = "
#[cap(no_heap)] extern fn wfi();
global var msg: [u8; 2] = [0u8; 2];
#[cap(no_heap)] fn first(b: &[u8; 2]) -> u8 { return b[0]; }
#[cap(no_heap)] #[handler(interrupt(2))]
fn on_rx() { critical { let k = first(&msg); } }
#[cap(no_heap)] #[entry]
fn main() { critical { let k = first(&msg); } wfi(); }";
    let errs = e8_errors(src);
    assert!(
        !errs.is_empty()
            && errs
                .iter()
                .all(|e| e.contains("(E8)") && e.contains("\"global\": \"@msg\"")),
        "{errs:?}"
    );
}

#[test]
fn atomic_rmw_add_is_an_atomic_access_even_on_a_derived_address() {
    // `atomic.rmw add` on an element of a shared global array, outside critical: not plain.
    let prog = |main_op: &str| {
        format!(
            "onuri.ir 0
global @c: [u32; 2] = 0

handler(interrupt(1))
fn @h() -> unit {{
^entry:
    %p = global.addr @c
    %i = const u32 1
    %e = elem.addr %p, %i
    %one = const u32 1
    %old = atomic.rmw add %e, %one, relaxed, system
    ret
}}

entry
fn @main() -> unit {{
^entry:
    %p = global.addr @c
    %i = const u32 1
    %e = elem.addr %p, %i
    %one = const u32 1
    {main_op}
    ret
}}
"
        )
    };
    let ok = onuri_interp::parse::parse(&prog("%old = atomic.rmw add %e, %one, relaxed, system"))
        .unwrap();
    check(&ok).unwrap();
    // The same element written with a plain store is still an E8 error.
    let bad = onuri_interp::parse::parse(&prog("store %e, %one")).unwrap();
    assert!(
        check(&bad)
            .unwrap_err()
            .iter()
            .any(|d| d.msg.contains("(E8)"))
    );
}
