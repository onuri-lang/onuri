//! The interpreter's meter bounds every run (ADR-0042, issue #191). A terminator is not a step
//! (ADR-0020), so a cycle of blocks without instructions (`^l: br ^l`, the frontend's
//! `loop { }`) used to run forever under any step budget and any deadline. Such a cycle is now
//! charged one step per branch from its first repeat on; a run that never repeats a block
//! without running an instruction keeps exactly the count it had.

use std::time::{Duration, Instant};

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::{EmbeddedHost, TaskHost};
use onuri_interp::interp::{DEADLINE_EVERY, Machine, Outcome, Val, with_stack};
use onuri_interp::ir::Module;
use onuri_interp::parse::parse;

/// A module whose `@main` (no parameters, `unit`) has this body.
fn main_of(body: &str) -> Module {
    let m = parse(&format!(
        "onuri.ir 0\nentry\nfn @main() -> unit {{\n{body}}}\n"
    ))
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    // The verifier and the checker accept every program here: nothing but the meter ends them.
    check(&m).unwrap_or_else(|e| panic!("{}", e[0].to_json()));
    m
}

/// Runs the entry under a step budget: the result (a message for an error) and the steps.
fn run_steps(m: &Module, limit: u64) -> (Result<Outcome, String>, u64) {
    with_stack(|| {
        let mut vm = Machine::new(m, TaskHost::new(vec![])).unwrap();
        vm.step_limit = Some(limit);
        let r = vm.run_entry().map_err(|d| d.msg);
        (r, vm.steps())
    })
}

/// The run must end with `timed out: step budget of 1000 steps exceeded`, having taken exactly
/// 1001 steps: the step that passes the budget is the last.
fn spends_budget(m: &Module) {
    let (r, steps) = run_steps(m, 1000);
    assert_eq!(
        r.unwrap_err(),
        "timed out: step budget of 1000 steps exceeded"
    );
    assert_eq!(steps, 1001);
}

const SELF_LOOP: &str = "^entry:\n    br ^l\n^l:\n    br ^l\n";

#[test]
fn a_self_loop_spends_the_step_budget() {
    spends_budget(&main_of(SELF_LOOP));
    // The entry block itself may be the whole cycle's only predecessor; a loop of one block
    // reached at once is the same.
    spends_budget(&main_of(
        "^entry:\n    %t = const bool true\n    br ^l\n^l:\n    cond_br %t, ^l, ^out\n^out:\n    ret\n",
    ));
}

/// The issue's program, with the issue's settings: it used to spin for good.
#[test]
fn a_self_loop_ends_under_the_issues_settings() {
    let m = main_of(SELF_LOOP);
    let start = Instant::now();
    let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
    vm.step_limit = Some(1_000);
    vm.deadline = Some(Instant::now() + Duration::from_secs(1));
    let d = vm.run_entry().unwrap_err();
    assert_eq!(d.kind, "runtime");
    assert!(d.msg.starts_with("timed out: step budget"), "{}", d.msg);
    assert!(start.elapsed() < Duration::from_secs(60));
}

#[test]
fn a_self_loop_reaches_the_deadline() {
    let m = main_of(SELF_LOOP);
    // A deadline and no budget. The deadline is already past, so the first time the meter
    // reads the clock ends the run: after `DEADLINE_EVERY` charged branches, however slow
    // the machine is.
    let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
    vm.deadline = Some(Instant::now());
    let d = vm.run_entry().unwrap_err();
    assert_eq!(d.msg, "timed out: wall-clock deadline exceeded");
    assert_eq!(vm.steps(), DEADLINE_EVERY);
    // And a deadline in the future is met close to it (the bound is generous: a loaded
    // machine).
    let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
    let start = Instant::now();
    vm.deadline = Some(start + Duration::from_millis(300));
    let d = vm.run_entry().unwrap_err();
    assert_eq!(d.msg, "timed out: wall-clock deadline exceeded");
    assert!(start.elapsed() >= Duration::from_millis(300));
    assert!(
        start.elapsed() < Duration::from_secs(60),
        "{:?}",
        start.elapsed()
    );
}

/// One line of source: the frontend lowers `loop { }` to a block that branches to itself.
#[test]
fn the_frontends_empty_loop_spends_the_step_budget() {
    for src in [
        "#[entry] fn main() { loop { } }",
        "#[entry] fn main() { while true { } }",
        "fn spin() { loop { } }\n#[entry] fn main() { spin(); }",
    ] {
        let m = compile_with(src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
        let (r, steps) = run_steps(&m, 1000);
        assert_eq!(
            r.unwrap_err(),
            "timed out: step budget of 1000 steps exceeded",
            "{src}"
        );
        assert_eq!(steps, 1001, "{src}");
        // The deadline alone ends it too.
        let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
        vm.deadline = Some(Instant::now());
        let d = vm.run_entry().unwrap_err();
        assert_eq!(d.msg, "timed out: wall-clock deadline exceeded", "{src}");
    }
}

#[test]
fn cycles_of_two_and_three_empty_blocks_spend_the_step_budget() {
    spends_budget(&main_of(
        "^entry:\n    br ^a\n^a:\n    br ^b\n^b:\n    br ^a\n",
    ));
    spends_budget(&main_of(
        "^entry:\n    br ^a\n^a:\n    br ^b\n^b:\n    br ^c\n^c:\n    br ^a\n",
    ));
    // The same through `cond_br` and `switch`, with exits that are never taken.
    spends_budget(&main_of(
        "^entry:\n    %t = const bool true\n    br ^a\n^a:\n    cond_br %t, ^b, ^out\n^b:\n    cond_br %t, ^a, ^out\n^out:\n    ret\n",
    ));
    spends_budget(&main_of(
        "^entry:\n    %x = const u32 7\n    br ^a\n^a:\n    switch %x, ^b, 1: ^out\n^b:\n    switch %x, ^c, 2: ^out\n^c:\n    switch %x, ^a, 3: ^out\n^out:\n    ret\n",
    ));
}

#[test]
fn an_empty_cycle_that_carries_block_parameters_spends_the_step_budget() {
    // The values go round for ever; no instruction runs.
    spends_budget(&main_of(
        "^entry:\n    %a = const u32 1\n    %b = const u32 2\n    br ^l(%a, %b)\n^l(%x: u32, %y: u32):\n    br ^l(%y, %x)\n",
    ));
    spends_budget(&main_of(
        "^entry:\n    %a = const u32 1\n    %b = const u32 2\n    br ^p(%a, %b)\n^p(%x: u32, %y: u32):\n    br ^q(%y, %x)\n^q(%u: u32, %v: u32):\n    switch %u, ^p(%u, %v), 9: ^out\n^out:\n    ret\n",
    ));
}

/// A cycle without instructions is not always endless: block parameters can permute values
/// until a `switch` leaves. One that leaves before any block repeats more often than the
/// function has blocks costs nothing; a longer one is charged for the branches past that.
#[test]
fn an_empty_cycle_that_leaves_is_charged_only_past_its_first_repeat() {
    // Two values swapped once: `entry`, `l`, `l`, then out. Three branches in a function of
    // three blocks: the two constants are the only steps, as before ADR-0042.
    let two = main_of(
        "^entry:\n    %a = const u32 0\n    %b = const u32 1\n    br ^l(%a, %b)\n^l(%x: u32, %y: u32):\n    switch %x, ^l(%y, %x), 1: ^out\n^out:\n    ret\n",
    );
    let (r, steps) = run_steps(&two, 1000);
    assert_eq!(r, Ok(Outcome::Returned(Val::Unit)));
    assert_eq!(steps, 2);
    // Four values rotated three times: `entry` and four times `l`, five branches in a
    // function of three blocks. The last two are a step each: 4 constants + 2.
    let four = main_of(
        "^entry:\n    %a = const u32 0\n    %b = const u32 0\n    %c = const u32 0\n    %d = const u32 1\n    br ^l(%a, %b, %c, %d)\n^l(%w: u32, %x: u32, %y: u32, %z: u32):\n    switch %w, ^l(%x, %y, %z, %w), 1: ^out\n^out:\n    ret\n",
    );
    let (r, steps) = run_steps(&four, 1000);
    assert_eq!(r, Ok(Outcome::Returned(Val::Unit)));
    assert_eq!(steps, 6);
}

/// A loop with an instruction in it costs what it always did: its instructions, and nothing
/// for its branches, however many times it turns.
#[test]
fn a_loop_with_instructions_keeps_its_count() {
    let m = parse(
        "onuri.ir 0
fn @count(%p: u32) -> u32 {
^entry:
    %z = const u32 0
    br ^l(%z)
^l(%i: u32):
    %c = eq %i, %p
    %one = const u32 1
    %n = add.wrap %i, %one
    cond_br %c, ^e, ^pad(%n)
^pad(%j: u32):
    br ^l(%j)
^e:
    ret %n
}
entry
fn @main() -> u32 {
^entry:
    %x = const u32 100000
    %r = call @count(%x)
    ret %r
}
",
    )
    .unwrap();
    check(&m).unwrap();
    let (r, steps) = run_steps(&m, u64::MAX);
    assert!(
        matches!(r, Ok(Outcome::Returned(Val::Int { v: 100001, .. }))),
        "{r:?}"
    );
    // `@main`: 2. `@count`: 1, then 3 per turn of `^l` for `%i` in 0..=100000. The 200,002
    // branches (through the empty `^pad` too) are free.
    assert_eq!(steps, 2 + 1 + 3 * 100_001);
    // The same count with only a deadline set, and the same result with no meter at all.
    with_stack(|| {
        let mut vm = Machine::new(&m, EmbeddedHost::new(1)).unwrap();
        vm.deadline = Some(Instant::now() + Duration::from_secs(3600));
        vm.run_entry().unwrap();
        assert_eq!(vm.steps(), 2 + 1 + 3 * 100_001);
        let mut vm = Machine::new(&m, EmbeddedHost::new(1)).unwrap();
        vm.run_entry().unwrap();
        assert_eq!(vm.steps(), 0);
    });
}

/// Recursion cannot be empty: every call is an instruction, so a chain of calls with nothing
/// else in them is bounded by the budget (and, with no budget, by the call-depth limit).
#[test]
fn a_chain_of_empty_calls_spends_the_step_budget_or_the_stack() {
    let m = parse(
        "onuri.ir 0\nfn @f() -> unit {\n^entry:\n    %r = call @f()\n    ret\n}\nentry\nfn @main() -> unit {\n^entry:\n    %r = call @f()\n    ret\n}\n",
    )
    .unwrap();
    check(&m).unwrap();
    let (r, steps) = run_steps(&m, 1000);
    assert_eq!(
        r.unwrap_err(),
        "timed out: step budget of 1000 steps exceeded"
    );
    assert_eq!(steps, 1001);
    with_stack(|| {
        let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
        vm.deadline = Some(Instant::now() + Duration::from_secs(3600));
        let d = vm.run_entry().unwrap_err();
        assert_eq!((d.kind, d.msg.as_str()), ("trap", "stack overflow"));
    });
    // Two functions that loop on empty blocks between their calls: each frame's branches are
    // counted on their own, and each call is a step.
    let m = parse(
        "onuri.ir 0\nfn @g() -> unit {\n^entry:\n    br ^a\n^a:\n    br ^b\n^b:\n    ret\n}\nentry\nfn @main() -> unit {\n^entry:\n    br ^l\n^l:\n    %r = call @g()\n    br ^l\n}\n",
    )
    .unwrap();
    check(&m).unwrap();
    spends_budget(&m);
}

fn kernel(body: &str) -> Module {
    let m = parse(&format!(
        "onuri.ir 0\ncap(gpu)\nhandler(kernel)\nfn @k() -> unit {{\n^entry:\n{body}}}\n"
    ))
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    check(&m).unwrap_or_else(|e| panic!("{}", e[0].to_json()));
    m
}

/// The host chooses a launch's grid. An invocation that runs no instruction is one step, so a
/// grid of 2^32 workgroups of an empty kernel ends at the budget, or at the deadline.
#[test]
fn a_launch_of_an_empty_kernel_is_bounded_by_the_grid_it_is_charged_for() {
    let m = kernel("    ret\n");
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    vm.step_limit = Some(1000);
    vm.launch("@k", vec![], [8, 8], [2, 2]).unwrap();
    assert_eq!(vm.steps(), 256);
    let d = vm.launch("@k", vec![], [65536, 65536], [1, 1]).unwrap_err();
    assert_eq!(d.msg, "timed out: step budget of 1000 steps exceeded");
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    vm.deadline = Some(Instant::now());
    let d = vm.launch("@k", vec![], [65536, 65536], [1, 1]).unwrap_err();
    assert_eq!(d.msg, "timed out: wall-clock deadline exceeded");
    assert_eq!(vm.steps(), DEADLINE_EVERY);
    // A kernel that spins in an empty block, and one that spins through a barrier.
    for body in [
        "    br ^l\n^l:\n    br ^l\n",
        "    br ^l\n^l:\n    gpu.barrier\n    br ^l\n",
    ] {
        let m = kernel(body);
        let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
        vm.step_limit = Some(1000);
        let d = vm.launch("@k", vec![], [1, 1], [2, 1]).unwrap_err();
        assert_eq!(
            d.msg, "timed out: step budget of 1000 steps exceeded",
            "{body}"
        );
    }
    // A kernel with an instruction in every invocation costs its instructions only.
    let m = kernel("    %x = gpu.local_id 0\n    ret\n");
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    vm.step_limit = Some(1000);
    vm.launch("@k", vec![], [8, 8], [2, 2]).unwrap();
    assert_eq!(vm.steps(), 256);
}

/// An instruction that is slow by size (a large allocation, a copy of a large buffer) is one
/// step (a copy: plus an eighth of a step per word), but it reaches the deadline check as its
/// slots do: with a deadline already past, a loop of 2^18-slot copies ends within 4 of them,
/// not after 2^20 instructions.
#[test]
fn large_copies_reach_the_deadline_by_their_size() {
    let m = main_of(
        "^entry:\n    %n = const u64 262144\n    %a = heap.alloc_n u32, %n\n    %b = heap.alloc_n u32, %n\n    br ^l\n^l:\n    copy.bytes %a, %b, %n\n    br ^l\n",
    );
    let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
    vm.deadline = Some(Instant::now());
    let d = vm.run_entry().unwrap_err();
    assert_eq!(d.msg, "timed out: wall-clock deadline exceeded");
    assert!(
        vm.stats.byte_copies <= 4 * 262144,
        "{}",
        vm.stats.byte_copies
    );
}
