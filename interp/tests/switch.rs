//! The `switch` terminator (spec/ir-v0.md section 4).

use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{Machine, Outcome, Val};
use onuri_interp::parse::parse;

fn run(v: &str) -> u64 {
    let src = format!(
        "onuri.ir 0\nentry\nfn @main() -> i32 {{\n^entry:\n  %v = const i32 {v}\n  switch %v, ^d(%v), 1: ^a, -2: ^b\n^a:\n  %x = const i32 10\n  ret %x\n^b:\n  %y = const i32 20\n  ret %y\n^d(%w: i32):\n  ret %w\n}}\n"
    );
    let m = parse(&src).unwrap();
    onuri_interp::check::check(&m).unwrap();
    match Machine::new(&m, EmbeddedHost::new(0)).unwrap().run_entry() {
        Ok(Outcome::Returned(Val::Int { v, .. })) => v,
        o => panic!("{o:?}"),
    }
}

#[test]
fn switch_picks_the_matching_case_or_the_default() {
    assert_eq!(run("1"), 10);
    assert_eq!(run("-2"), 20);
    assert_eq!(run("7"), 7);
}

#[test]
fn switch_rejects_bad_syntax() {
    for bad in [
        "switch %v",
        "switch %v, ^d, 1 ^a",
        "switch %v, ^d, x: ^a",
        "switch %v, ^d, true: ^a",
    ] {
        let src = format!(
            "onuri.ir 0\nfn @f(%v: i32) -> unit {{\n^entry:\n  {bad}\n^a:\n  ret\n^d:\n  ret\n}}\n"
        );
        assert!(parse(&src).is_err(), "{bad}");
    }
}

#[test]
fn verify_rejects_bad_switches() {
    let errs = |v: &str, cases: &str| {
        let src = format!(
            "onuri.ir 0\nentry\nfn @main() -> unit {{\n^entry:\n  %v = const {v}\n  switch %v, ^d{cases}\n^a:\n  ret\n^d:\n  ret\n}}\n"
        );
        match onuri_interp::check::verify(&parse(&src).unwrap()) {
            Ok(()) => String::new(),
            Err(e) => e
                .iter()
                .map(|d| d.msg.clone())
                .collect::<Vec<_>>()
                .join("; "),
        }
    };
    assert!(errs("u32 0xffffffff", ", -1: ^a").contains("does not fit u32"));
    assert!(errs("u8 1", ", 256: ^a").contains("does not fit u8"));
    assert!(errs("i8 1", ", -129: ^a").contains("does not fit i8"));
    assert!(errs("bool true", ", 1: ^a").contains("needs an integer"));
    assert!(errs("i32 1", ", 1: ^a, 1: ^d").contains("appears twice"));
    assert_eq!(errs("i8 1", ", -128: ^a, 127: ^d"), "");
    assert_eq!(errs("u64 1", ", 0xffffffffffffffff: ^a"), "");
}
