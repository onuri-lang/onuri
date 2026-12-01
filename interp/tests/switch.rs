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
