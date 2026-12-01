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
    // Under A: `&mut` of the handler-shared `global var` outside `critical` is an E8 compile
    // error (ADR-0003 embedded condition). The frontend rejects every such borrow of a mutable,
    // non-atomic global, shared or not, so this is conservative.
    for stmt in [
        "push(&mut buf, h % 8, b);",
        "push(&mut buf[0..8], h % 8, b);",
        "let r = &mut buf; r[h % 8] = b;",
        "let r = &mut buf[h % 8]; *r = b;",
        "let r = &buf; let x = r[0];",
    ] {
        let e = compile_with(&with_push(stmt), Candidate::A).unwrap_err();
        assert!(
            e.msg.contains("(E8)") && e.msg.contains("`buf`"),
            "{stmt}: {e:?}"
        );
    }
}

#[test]
fn mut_borrow_of_the_shared_global_inside_critical_runs() {
    // The borrow cannot outlive the `critical` block, so it is allowed there.
    let src = with_push("critical { push(&mut buf, h % 8, b); }");
    let m = compile_with(&src, Candidate::A).unwrap();
    check(&m).unwrap();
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
