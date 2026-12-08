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
    // reads the clock ends the run: within `DEADLINE_EVERY` branches (a charged branch is
    // two units of work: a branch and a step), however slow the machine is.
    let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
    vm.deadline = Some(Instant::now());
    let d = vm.run_entry().unwrap_err();
    assert_eq!(d.msg, "timed out: wall-clock deadline exceeded");
    assert!(vm.steps() <= DEADLINE_EVERY, "{}", vm.steps());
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

/// The reviewer's program (PR #197, review round 1, item A): a loop whose body is `k` empty
/// `if`s. Every turn takes about `2k` branches for 3 steps, none of them in a cycle without
/// instructions, so none is charged.
fn many_ifs(k: usize) -> Module {
    let src = format!(
        "extern fn input_len() -> u32;\n#[entry]\nfn main() {{\n    let c = input_len() == 0;\n    var i = 0u32;\n    while i < 4000000000 {{\n{}        i = i + 1;\n    }}\n}}\n",
        "        if c { }\n".repeat(k)
    );
    compile_with(&src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()))
}

/// Free branches pace the deadline check, and a branch does not search the function's blocks.
/// Before, the clock was read every 2^20 instructions only and each branch cost a scan of the
/// blocks: with 300 `if`s a 1 s deadline was met after 23 s (with a budget of 100,000 steps)
/// or 212 s (alone); with 2,000, 3,000 steps took 31 s.
#[test]
fn free_branches_pace_the_deadline_and_cost_no_search() {
    for k in [300usize, 2000] {
        let m = many_ifs(k);
        // Deterministic: with a deadline already past, the run ends at the first read of the
        // clock, after 2^20 units of work. A turn is more than `k` of them and 3 steps.
        let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
        vm.deadline = Some(Instant::now());
        let d = vm.run_entry().unwrap_err();
        assert_eq!(d.msg, "timed out: wall-clock deadline exceeded", "{k}");
        assert!(
            vm.steps() <= 8 * DEADLINE_EVERY / k as u64,
            "{k}: {}",
            vm.steps()
        );
        // On the clock: a 1 s deadline (and a budget out of reach) is met within about twice
        // that; the bound here is wider for a loaded machine.
        let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
        vm.step_limit = Some(600_000_000);
        let start = Instant::now();
        vm.deadline = Some(start + Duration::from_secs(1));
        let d = vm.run_entry().unwrap_err();
        assert_eq!(d.msg, "timed out: wall-clock deadline exceeded", "{k}");
        assert!(
            start.elapsed() < Duration::from_secs(6),
            "{k}: {:?}",
            start.elapsed()
        );
        eprintln!(
            "{k} ifs: a 1 s deadline ended the run after {:?}",
            start.elapsed()
        );
        // A step budget alone: 3,000 steps are 1,000 turns, about 2,000 * k branches. The
        // time of a budget is bounded by steps times the function's blocks (ADR-0042).
        let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
        vm.step_limit = Some(3_000);
        let start = Instant::now();
        let d = vm.run_entry().unwrap_err();
        assert_eq!(
            d.msg, "timed out: step budget of 3000 steps exceeded",
            "{k}"
        );
        assert_eq!(vm.steps(), 3_001);
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "{k}: {:?}",
            start.elapsed()
        );
        eprintln!("{k} ifs: 3,000 steps took {:?}", start.elapsed());
    }
}

/// A ring of `n` empty blocks in IR text: `^b0: br ^b1` … `^b{n-1}: br ^b0`.
fn ring(n: usize) -> Module {
    let mut body = String::from("^entry:\n    br ^b0\n");
    for i in 0..n {
        body += &format!("^b{i}:\n    br ^b{}\n", (i + 1) % n);
    }
    main_of(&body)
}

/// A function of very many blocks: the first lap of the ring is free (no block repeats), the
/// second is charged, and no branch costs a search of the blocks. With 30,000 and 300,000
/// blocks, 1,000 steps and a 1 s deadline used to be killed after 300 s.
#[test]
fn rings_of_many_empty_blocks_end() {
    for n in [30_000usize, 300_000] {
        let m = ring(n);
        let start = Instant::now();
        let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
        let built = start.elapsed();
        vm.step_limit = Some(1_000);
        vm.deadline = Some(Instant::now() + Duration::from_secs(1));
        let run = Instant::now();
        let d = vm.run_entry().unwrap_err();
        assert!(d.msg.starts_with("timed out"), "{n}: {}", d.msg);
        // Whichever limit came first, the run itself ends near the deadline.
        assert!(
            run.elapsed() < Duration::from_secs(6),
            "{n}: {:?}",
            run.elapsed()
        );
        // The budget is what ends it when the machine is not overloaded: the n + 1 branches
        // of the first lap are free, the next 1,001 are steps.
        if d.msg.contains("step budget") {
            assert_eq!(vm.steps(), 1_001, "{n}");
        }
        eprintln!(
            "ring of {n}: verified in {built:?}, ran in {:?}",
            run.elapsed()
        );
    }
}

/// A launch checks its workgroup size before it builds the invocations: 16,384 x 16,384 of
/// them used to abort the process on a 20 GiB allocation.
#[test]
fn a_launch_refuses_a_workgroup_it_cannot_hold() {
    let m = kernel("    ret\n");
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    let d = vm.launch("@k", vec![], [1, 1], [16384, 16384]).unwrap_err();
    assert!(
        d.msg.contains("more than the interpreter runs at once"),
        "{}",
        d.msg
    );
    let d = vm
        .launch("@k", vec![], [1, 1], [u32::MAX, u32::MAX])
        .unwrap_err();
    assert!(
        d.msg.contains("more than the interpreter runs at once"),
        "{}",
        d.msg
    );
    // The largest workgroup runs.
    vm.launch("@k", vec![], [1, 1], [256, 256]).unwrap();
}

/// `loop { }` under the loan tracker (RFC-0013 §11.4): markers are not instructions, so a
/// cycle of blocks that hold nothing, or only markers, is still charged, and the frame loop of
/// the tracker passes the meter on to its branches.
#[test]
fn an_empty_loop_spends_the_budget_under_the_loan_tracker() {
    use onuri_interp::front::borrowck;
    for src in [
        "#[entry] fn main() { loop { } }",
        "fn spin() { loop { } }\n#[entry] fn main() { var x = 1u32; let r = &mut x; *r = 2; spin(); }",
    ] {
        let (m, funcs) = borrowck::with_marked(|| compile_with(src, Candidate::A));
        let marked = borrowck::Marked {
            module: m.unwrap_or_else(|d| panic!("{}", d.to_json())),
            funcs,
        };
        let loans = borrowck::loan_funcs(&marked);
        assert!(loans.untracked.is_empty(), "{src}: {:?}", loans.untracked);
        let mut vm = Machine::new(&marked.module, TaskHost::new(vec![])).unwrap();
        vm.enable_loan_tracker(&loans);
        vm.step_limit = Some(1000);
        let d = vm.run_entry().unwrap_err();
        assert_eq!(
            d.msg, "timed out: step budget of 1000 steps exceeded",
            "{src}"
        );
        assert_eq!(vm.steps(), 1001, "{src}");
        let mut vm = Machine::new(&marked.module, TaskHost::new(vec![])).unwrap();
        vm.enable_loan_tracker(&loans);
        vm.deadline = Some(Instant::now());
        let d = vm.run_entry().unwrap_err();
        assert_eq!(d.msg, "timed out: wall-clock deadline exceeded", "{src}");
    }
}

/// A freed heap object keeps a tombstone, not its storage: a loop that allocates and frees
/// 2^20 slots a turn holds one such buffer, not one per turn (it held 164 MB more per step of
/// a 2^22-slot buffer). Use after free and a second free are still errors.
#[test]
fn a_freed_heap_object_gives_its_storage_back() {
    let m = main_of(
        "^entry:\n    %n = const u64 1048576\n    br ^l\n^l:\n    %a = heap.alloc_n u32, %n\n    heap.free %a\n    br ^l\n",
    );
    let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
    vm.step_limit = Some(100);
    let d = vm.run_entry().unwrap_err();
    assert_eq!(d.msg, "timed out: step budget of 100 steps exceeded");
    // 50 buffers were made; at most one is held, and the records of all (one slot each).
    assert!(vm.stats.heap_ops >= 98, "{}", vm.stats.heap_ops);
    assert!(vm.mem_slots() <= 1_048_576 + 64, "{}", vm.mem_slots());
    for (body, want) in [
        (
            "^entry:\n    %n = const u64 4\n    %a = heap.alloc_n u32, %n\n    heap.free %a\n    %x = load %a\n    ret\n",
            "use after free",
        ),
        (
            "^entry:\n    %n = const u64 4\n    %a = heap.alloc_n u32, %n\n    heap.free %a\n    heap.free %a\n    ret\n",
            "use after free",
        ),
    ] {
        let m = main_of(body);
        let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
        let d = vm.run_entry().unwrap_err();
        assert!(d.msg.contains(want), "{body}: {}", d.msg);
    }
}

/// `heap.free` of an object of zero slots frees it (#207, item 3): a free accesses no slot.
/// It was the runtime error "out-of-bounds memory access: slot 0 of 0" here, while x64, a64
/// and wasm ran it. A second free is still `use after free`.
#[test]
fn a_heap_object_of_zero_slots_is_freed() {
    for alloc in [
        "%n = const u64 0\n    %a = heap.alloc_n u32, %n",
        "%a = heap.alloc [u32; 0]",
    ] {
        let m = main_of(&format!(
            "^entry:\n    {alloc}\n    heap.free %a\n    ret\n"
        ));
        let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
        vm.run_entry()
            .unwrap_or_else(|d| panic!("{alloc}: {}", d.to_json()));
        let m = main_of(&format!(
            "^entry:\n    {alloc}\n    heap.free %a\n    heap.free %a\n    ret\n"
        ));
        let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
        let d = vm.run_entry().unwrap_err();
        assert!(d.msg.contains("use after free"), "{alloc}: {}", d.msg);
    }
}

/// The run's memory limit ends a run that holds too much with an error instead of
/// exhausting the host. A call's stack objects are given back when it returns (#211), so
/// only what the live calls hold counts.
#[test]
fn the_memory_limit_ends_a_run_that_keeps_too_much() {
    // The reviewer's source program: a `Vec` of 4,000,000 elements per turn, dropped at the
    // end of the turn. It reached 2.8 GB in 620 steps; its buffers are now given back.
    let m = compile_with(
        "#[entry]\nfn main() {\n    var i = 0u32;\n    while i < 20 {\n        let v: Vec<u32> = Vec::with_capacity(4000000);\n        i = i + 1;\n    }\n}\n",
        Candidate::A,
    )
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
    vm.step_limit = Some(1_000_000);
    vm.run_entry().unwrap();
    assert!(vm.mem_slots() < 4_100_000, "{}", vm.mem_slots());
    // A callee with a large local, called in a loop: each call gives its array back. Before
    // #211 every call kept it, and the 42nd call met the limit.
    let m = compile_with(
        "fn f(i: u32) -> u32 {\n    var a = [0u32; 100000];\n    a[0] = i;\n    return a[0];\n}\n#[entry]\nfn main() {\n    var i = 0u32;\n    while i < 60 {\n        i = f(i) + 1;\n    }\n}\n",
        Candidate::A,
    )
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
    vm.step_limit = Some(2_000_000_000);
    vm.mem_limit = Some(1 << 22);
    vm.run_entry().unwrap();
    assert!(vm.mem_slots() < 100, "{}", vm.mem_slots());
    // The same local in calls that are all live at once (a recursion 60 deep) passes it.
    let m = compile_with(
        "fn f(i: u32) -> u32 {\n    var a = [0u32; 100000];\n    a[0] = i;\n    if i == 0 {\n        return a[0];\n    }\n    return f(i - 1) + a[0];\n}\n#[entry]\nfn main() {\n    let x = f(60);\n}\n",
        Candidate::A,
    )
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
    vm.step_limit = Some(2_000_000_000);
    vm.mem_limit = Some(1 << 22);
    let d = vm.run_entry().unwrap_err();
    assert_eq!(d.kind, "runtime");
    assert!(
        d.msg
            .starts_with("memory limit: an object of 100000 slot(s)"),
        "{}",
        d.msg
    );
    assert!(vm.mem_slots() <= 1 << 22);
    // One object larger than the limit is refused before it is made.
    let m = main_of("^entry:\n    %a = stack.alloc [[u32; 65536]; 65536]\n    ret\n");
    let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
    let d = vm.run_entry().unwrap_err();
    assert!(
        d.msg
            .starts_with("memory limit: an object of 4294967296 slot(s)"),
        "{}",
        d.msg
    );
}

/// The fixed cost of a std collection call replaces its instructions only in a module the
/// frontend made (`Module::std_colls`). IR text that merely names a function like one is
/// metered like any other: it used to escape the step budget.
#[test]
fn a_function_of_ir_text_named_like_a_std_method_is_metered() {
    for name in ["@Vec<u32>.spin", "@drop.Vec<u32>", "@Map<u32, u32>.hash"] {
        let m = parse(&format!(
            "onuri.ir 0\nfn {name}() -> unit {{\n^entry:\n    br ^l\n^l:\n    %x = const u32 1\n    br ^l\n}}\nentry\nfn @main() -> unit {{\n^entry:\n    %r = call {name}()\n    ret\n}}\n"
        ))
        .unwrap_or_else(|d| panic!("{name}: {}", d.to_json()));
        let (r, steps) = run_steps(&m, 1000);
        assert_eq!(
            r.unwrap_err(),
            "timed out: step budget of 1000 steps exceeded",
            "{name}"
        );
        assert_eq!(steps, 1001, "{name}");
    }
    // A module from source keeps the fixed costs: a `push` is 7.25 steps (3, `grow` 4, two stores
    // of 1/8), not its instructions.
    let m = compile_with(
        "#[entry]\nfn main() {\n    var v: Vec<u32> = Vec::new();\n    v.push(1);\n}\n",
        Candidate::A,
    )
    .unwrap();
    assert!(m.std_colls);
    let (r, steps) = run_steps(&m, 1_000_000);
    r.unwrap();
    assert!(steps < 100, "{steps}");
}

/// One instruction that is charged by size can pass the budget by more than one step: the
/// count reported is what was charged (ADR-0042, "Known limits").
#[test]
fn a_large_copy_passes_the_budget_by_its_size() {
    let m = main_of(
        "^entry:\n    %n = const u64 4194304\n    %a = heap.alloc_n u32, %n\n    %b = heap.alloc_n u32, %n\n    br ^l\n^l:\n    copy.bytes %a, %b, %n\n    br ^l\n",
    );
    let (r, steps) = run_steps(&m, 1000);
    assert_eq!(
        r.unwrap_err(),
        "timed out: step budget of 1000 steps exceeded"
    );
    // The first copy is 2^22 slots at 8 slots a step: 2^19 steps in one instruction.
    assert!(steps > 1 << 19 && steps <= 1000 + (1 << 19) + 8, "{steps}");
}

/// The review's nested structs (round 2 of #197): `S0 { a: u8, b: u8 }` and
/// `Si { a: S(i-1), b: S(i-1) }`, and a loop that reads `p.a.a…a` through a reference to the
/// largest. IR spells a struct type with every field written out, so the type doubles per
/// level.
fn nested_structs(d: usize) -> String {
    let mut s = String::from("extern fn output(v: u32);\nstruct S0 { a: u8, b: u8 }\n");
    for i in 1..d {
        s += &format!("struct S{i} {{ a: S{}, b: S{} }}\n", i - 1, i - 1);
    }
    s += &format!(
        "fn f(p: &S{}) -> u8 {{ return p{}; }}\n",
        d - 1,
        ".a".repeat(d)
    );
    s += &format!(
        "#[entry]\nfn main() {{\n    let x: S{} = mk{}();\n    var s = 0u32; var i = 0u32;\n    while i < 4000000000 {{ s = s + (f(&x) as u32); i = i + 1; }}\n    output(s);\n}}\n",
        d - 1,
        d - 1
    );
    s += "fn mk0() -> S0 { return S0 { a: 1, b: 2 }; }\n";
    for i in 1..d {
        s += &format!(
            "fn mk{i}() -> S{i} {{ return S{i} {{ a: mk{}(), b: mk{}() }}; }}\n",
            i - 1,
            i - 1
        );
    }
    s
}

/// A pointer step through a large struct type cost the type's size (the pointee was copied
/// per `load`, `field.addr` summed the slots of the fields before), and none of it counted
/// toward the deadline: with a 1 s deadline the review's program took 6 s at depth 8 and
/// 80 s at depth 12. Types are now shared and offsets measured once (ADR-0042 decision 11),
/// and a type past `TYPE_NODES_LIMIT` (depth 16) is a compile error (decision 10).
#[test]
fn a_pointer_step_through_a_large_struct_costs_no_more_than_through_a_small_one() {
    let mut rates = Vec::new();
    for d in [3, 8, 12] {
        let m = compile_with(&nested_structs(d), Candidate::A)
            .unwrap_or_else(|e| panic!("depth {d}: {}", e.to_json()));
        let (msg, took, steps) = with_stack(|| {
            let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
            vm.deadline = Some(Instant::now() + Duration::from_secs(1));
            let t = Instant::now();
            let d = vm.run_entry().unwrap_err();
            (d.msg, t.elapsed(), vm.steps())
        });
        assert_eq!(msg, "timed out: wall-clock deadline exceeded", "depth {d}");
        // Twice the deadline, with room for a loaded machine.
        assert!(took < Duration::from_secs(3), "depth {d}: {took:?}");
        eprintln!("depth {d}: {steps} steps in {took:?}");
        rates.push((d, steps as f64 / took.as_secs_f64()));
    }
    // The same loop runs as many steps a second at depth 12 as at depth 3, up to the noise of
    // a shared machine (it ran 2^9 times slower before).
    let (small, large) = (rates[0].1, rates[2].1);
    assert!(large > small / 4.0, "{rates:?}");
    let e = compile_with(&nested_structs(16), Candidate::A).unwrap_err();
    assert_eq!(
        e.extra
            .iter()
            .find(|(k, _)| *k == "rule")
            .map(|(_, v)| v.as_str()),
        Some("type_too_large"),
        "{}",
        e.to_json()
    );
}

/// A global is a memory object like any other: one past the run's memory limit is the clean
/// `memory limit` error, not an allocation that aborts the process (review round 2 of #197:
/// `global var G: [u8; 2000000000]` aborted in `Machine::new`).
#[test]
fn a_global_past_the_memory_limit_is_an_error_not_an_abort() {
    let m = compile_with(
        "extern fn output(v: u32);\nglobal var G: [u8; 2000000000] = [0; 2000000000];\n#[entry]\nfn main() {\n    G[5] = 1;\n    output(G[5] as u32);\n}\n",
        Candidate::A,
    )
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    let Err(d) = Machine::new(&m, TaskHost::new(vec![])) else {
        panic!("a global of 2e9 slots was allocated");
    };
    assert!(
        d.msg
            .starts_with("memory limit: an object of 2000000000 slot(s)"),
        "{}",
        d.msg
    );
    let m = parse(
        "onuri.ir 0\nglobal @g: [u64; 1073741824] = 0\nentry\nfn @main() -> unit {\n^entry:\n    %p = global.addr @g\n    ret\n}\n",
    )
    .unwrap();
    let Err(d) = Machine::new(&m, TaskHost::new(vec![])) else {
        panic!("a global of 2^30 slots was allocated");
    };
    assert!(d.msg.starts_with("memory limit:"), "{}", d.msg);
}

/// A freed heap object keeps its record (a tombstone), which counts toward the memory limit:
/// a loop of `heap.alloc` and `heap.free` grew the host's memory by about 56 bytes a turn
/// with nothing to end it but the step budget (review round 2 of #197).
#[test]
fn the_records_of_freed_objects_count_toward_the_memory_limit() {
    let m =
        main_of("^entry:\n    br ^l\n^l:\n    %a = heap.alloc u32\n    heap.free %a\n    br ^l\n");
    let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
    vm.step_limit = Some(10_000_000);
    vm.mem_limit = Some(100_000);
    let d = vm.run_entry().unwrap_err();
    assert!(
        d.msg.starts_with("memory limit: an object of 1 slot(s)"),
        "{}",
        d.msg
    );
    // Every turn left one record: about 100,000 turns of 2 steps.
    assert!((190_000..=200_010).contains(&vm.steps()), "{}", vm.steps());
}

/// Steps of a program from source (candidate A, so the std collections are charged by their
/// table): the body of `main`, run unbounded.
fn source_steps(body: &str) -> u64 {
    let m = compile_with(
        &format!("#[entry]\nfn main() {{\n{body}\n}}\n"),
        Candidate::A,
    )
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    assert!(m.std_colls);
    let (r, steps) = run_steps(&m, u64::MAX);
    r.unwrap();
    steps
}

/// Steps `with` costs over `without`, each preceded by `pre` (the caller's own instructions
/// are in the difference, a few per call site).
fn extra_steps(pre: &str, without: &str, with: &str) -> u64 {
    source_steps(&format!("{pre}\n{with}")) - source_steps(&format!("{pre}\n{without}"))
}

/// Pins what the meter charges for the std collection calls of `interp::std_call_cost`
/// (#213): exact step counts of straight-line programs, so that a change of a table entry, of
/// `STD_HEAP_OP_COST` or of which std stores are charged shows here. Each figure is the call's
/// charge plus the caller's few instructions (3 for a `push` statement, whose charge is
/// 3 + `grow` 4 + 2/8 = 7.25). Changing a number below is a decision (ADR-0020), not a
/// documentation fix.
#[test]
fn the_std_call_charges_are_pinned() {
    let vec = |n: u32| {
        format!(
            "var v: Vec<u32> = Vec::with_capacity(2048);\n var i: u32 = 0;\n while i < {n} {{ v.push(i); i += 1; }}"
        )
    };
    let got = [
        ("push x1", extra_steps(&vec(0), "", "v.push(1);")),
        (
            "push x8",
            extra_steps(&vec(0), "", &"v.push(1);\n".repeat(8)),
        ),
        ("insert(0) n=8", extra_steps(&vec(8), "", "v.insert(0, 7);")),
        (
            "insert(0) n=1000",
            extra_steps(&vec(1000), "", "v.insert(0, 7);"),
        ),
        (
            "remove(0) n=8",
            extra_steps(&vec(8), "", "let r = v.remove(0);"),
        ),
        (
            "remove(0) n=1000",
            extra_steps(&vec(1000), "", "let r = v.remove(0);"),
        ),
    ];
    let map =
        "var m: Map<u32, u32> = Map::new();\n m.insert(1, 1);\n m.insert(2, 2);\n m.insert(3, 3);";
    let got2 = [
        ("Map::insert new", extra_steps(map, "", "m.insert(4, 4);")),
        (
            "Map::insert existing",
            extra_steps(map, "", "m.insert(2, 5);"),
        ),
        ("Map::get", extra_steps(map, "", "let g = m.get(&2);")),
        ("Map::remove", extra_steps(map, "", "let r = m.remove(&2);")),
    ];
    let want = [
        ("push x1", 11),
        ("push x8", 90),
        ("insert(0) n=8", 15),
        ("insert(0) n=1000", 263),
        ("remove(0) n=8", 10),
        ("remove(0) n=1000", 258),
        ("Map::insert new", 218),
        ("Map::insert existing", 113),
        ("Map::get", 110),
        ("Map::remove", 193),
    ];
    let got: Vec<_> = got.into_iter().chain(got2).collect();
    assert_eq!(got, want);
}
