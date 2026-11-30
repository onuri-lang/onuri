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
