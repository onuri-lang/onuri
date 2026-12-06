//! Embedded L1 litmus (domains/embedded/VALUES.md) and capability checks E1-E3, E7, E8.

use onuri_interp::check::check;
use onuri_interp::host::{EmbeddedHost, MmioEvent};
use onuri_interp::interp::{Machine, Outcome};
use onuri_interp::parse::parse;

const L1: &str = include_str!("../../litmus/embedded/l1-blink.oir");
const LED: u64 = 0x4002_0014;

#[test]
fn l1_blinks_every_500ms_with_no_runtime_work() {
    let m = parse(L1).unwrap();
    let report = check(&m).unwrap();
    assert!(
        report.stack_bounds.iter().all(|(_, b)| *b == 0),
        "{report:?}"
    );

    let mut vm = Machine::new(&m, EmbeddedHost::new(6)).unwrap();
    assert_eq!(vm.run_entry().unwrap(), Outcome::Halted);

    let writes: Vec<_> = vm
        .host
        .mmio_log
        .iter()
        .filter(|e| e.write)
        .cloned()
        .collect();
    let expected: Vec<_> = (1..=6)
        .map(|t| MmioEvent {
            t_ms: t * 500,
            write: true,
            addr: LED,
            value: t % 2,
        })
        .collect();
    assert_eq!(writes, expected);
    assert_eq!(vm.stats.heap_ops, 0); // E1
    assert_eq!(vm.stats.runtime_steps, 0); // E5
}

fn errors(src: &str) -> Vec<String> {
    check(&parse(src).unwrap())
        .unwrap_err()
        .iter()
        .map(|d| d.to_json())
        .collect()
}

#[test]
fn no_heap_rejects_allocation() {
    // E1, E2
    let src = L1.replace("    %p = global.addr @flag\n    %v = atomic.load %p, relaxed, system\n    %n", "    %h = heap.alloc u32\n    %p = global.addr @flag\n    %v = atomic.load %p, relaxed, system\n    %n");
    let errs = errors(&src);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        errs[0].contains("\"inst\": \"heap.alloc\"") && errs[0].contains("\"fn\": \"@on_tick\""),
        "{errs:?}"
    );
}

#[test]
fn no_heap_rejects_calls_to_unchecked_functions() {
    let src = L1.replace(
        "    ret\n}",
        "    call @log()\n    ret\n}\n\nfn @log() -> unit {\n^entry:\n    ret\n}",
    );
    let errs = errors(&src);
    assert!(errs.iter().any(|e| e.contains("calls `@log`")), "{errs:?}");
}

#[test]
fn unsynchronized_shared_state_is_rejected() {
    // E8: the handler writes @flag with a plain store.
    let src = L1.replace("atomic.store %p, %n, relaxed, system", "store %p, %n");
    let errs = errors(&src);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        errs[0].contains("(E8)") && errs[0].contains("\"global\": \"@flag\""),
        "{errs:?}"
    );
}

#[test]
fn critical_section_makes_plain_access_safe() {
    let src = L1.replace(
        "    %v = atomic.load %p, relaxed, system\n    %w",
        "    critical.enter\n    %v = load %p\n    critical.exit\n    %w",
    );
    assert!(check(&parse(&src).unwrap()).is_ok());
}

const REC: &str = "onuri.ir 0
cap(no_heap)
entry
fn @main() -> unit {
^entry:
    %s = stack.alloc u64
    call @main()
    ret
}
";

#[test]
fn recursion_needs_a_bound() {
    // E3
    let errs = errors(REC);
    assert!(
        errs.iter().any(|e| e.contains("unbounded recursion")),
        "{errs:?}"
    );
    let bounded = REC.replace("entry\nfn", "entry\nbound(4)\nfn");
    let r = check(&parse(&bounded).unwrap()).unwrap();
    assert_eq!(r.stack_bounds, vec![("@main".to_string(), 32)]);
}

#[test]
fn plain_access_to_device_memory_is_a_verify_error() {
    // E7: the verifier refuses a plain access through a volatile pointer (spec section 8,
    // ADR-0038); before, the interpreter stopped at run time and Thumb stored.
    let src = L1.replace("volatile.store %led, %w", "store %led, %w");
    let m = parse(&src).unwrap();
    let d = Machine::new(&m, EmbeddedHost::new(2)).err().unwrap();
    assert_eq!(d.kind, "verify", "{d:?}");
    assert!(d.msg.contains("E7"), "{d:?}");
}

#[test]
fn trap_mode_catches_overflow_wrap_mode_does_not() {
    // E6
    let prog = |mode: &str| {
        format!(
            "onuri.ir 0\nentry\nfn @main() -> u8 {{\n^entry:\n    %a = const u8 200\n    %b = const u8 100\n    %c = add.{mode} %a, %b\n    ret %c\n}}\n"
        )
    };
    let m = parse(&prog("wrap")).unwrap();
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    assert!(matches!(
        vm.run_entry().unwrap(),
        Outcome::Returned(onuri_interp::interp::Val::Int { v: 44, .. })
    ));
    let m = parse(&prog("trap")).unwrap();
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    assert_eq!(vm.run_entry().unwrap_err().kind, "trap");
}
