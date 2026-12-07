//! A call's stack objects are given back when it returns (#211). They used to be kept until
//! the run ended and to count toward `Machine::mem_limit`, so a correct program that makes
//! many calls (a `push`/`pop` loop, a small struct local, `Vec::swap`, a heap sort) ended
//! with `memory limit` well inside its step budget. A returned call's object records are
//! reused, each with a generation that moves on, and a pointer of an older generation is the
//! runtime error `use after return`: never a read or a write of the object that reuses the
//! record (spec/ir-v0.md section 7, ADR-0042 "Stack objects are given back").

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::TaskHost;
use onuri_interp::interp::{DebugChecks, Machine, USE_AFTER_RETURN, with_stack};
use onuri_interp::ir::Module;
use onuri_interp::parse::parse;

const IO: &str =
    "extern fn input_len() -> u32;\nextern fn input(i: u32) -> u32;\nextern fn output(v: u32);\n";

fn source(body: &str) -> Module {
    compile_with(&format!("{IO}{body}"), Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()))
}

fn ir(text: &str) -> Module {
    let m = parse(&format!(
        "onuri.ir 0\nextern fn @output(u32) -> unit\n{text}"
    ))
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    check(&m).unwrap_or_else(|e| panic!("{}", e[0].to_json()));
    m
}

/// What a run printed, or its error; with the steps counted (no budget) and the slots held
/// at the end.
struct Run {
    out: Result<Vec<u32>, String>,
    steps: u64,
    held: u64,
}

fn run(m: &Module, input: Vec<u32>, mem_limit: Option<u64>, debug: bool) -> Run {
    with_stack(|| {
        let mut vm = Machine::new(m, TaskHost::new(input)).unwrap();
        vm.step_limit = Some(u64::MAX);
        vm.mem_limit = mem_limit;
        if debug {
            vm.enable_debug_checks(DebugChecks::default());
        }
        let r = vm.run_entry();
        Run {
            out: r.map(|_| vm.host.output.clone()).map_err(|d| d.msg),
            steps: vm.steps(),
            held: vm.mem_slots(),
        }
    })
}

/// The memory limit of the tests below: 2^18 slots. Each of #211's programs, at the size run
/// here, made more stack objects than that in its calls, so each ended with `memory limit`
/// while they were kept.
const SMALL: u64 = 1 << 18;

/// The four programs of #211, at a size whose kept stack objects passed `SMALL`. Each now ends
/// with its result, holding a few slots, and takes the steps it took before (the step counts
/// are those of `main` before #211, measured without a memory limit).
#[test]
fn the_programs_of_211_finish_under_a_small_memory_limit() {
    let cases = [
        (
            "small_local_calls",
            "struct P { a: u32, b: u32, c: u32 }\nfn f(i: u32) -> u32 { var p = P { a: i, b: i + 1, c: i + 2 }; p.b = p.a + p.c; return p.b; }\n#[entry] fn main() { let k = input(0); var i = 0u32; var s = 0u32;\n    while i < k { s = s +% f(i); i = i + 1; } output(s); }\n",
            vec![100_000],
            vec![1_410_165_408],
            STEPS_SMALL_LOCAL_CALLS,
        ),
        (
            "push_pop",
            "#[entry] fn main() { let k = input(0); var v: Vec<u32> = Vec::new(); var i = 0u32; var s = 0u32;\n    while i < k { v.push(i); match v.pop() { Some(x) => { s = s +% x; } None => {} } i = i + 1; }\n    output(s); }\n",
            vec![100_000],
            vec![704_982_704],
            STEPS_PUSH_POP,
        ),
        (
            "swaps",
            "#[entry] fn main() { let n = input(0); let k = input(1); var v: Vec<u32> = Vec::new(); var i = 0u32;\n    while i < n { v.push(i); i = i + 1; }\n    var j = 0u32; while j < k { v.swap(j % n, (j *% 7 +% 3) % n); j = j + 1; }\n    output(v[0] +% v[n - 1]); }\n",
            vec![1_000, 200_000],
            vec![1_202],
            STEPS_SWAPS,
        ),
        (
            "heapsort",
            "fn sift(v: &mut Vec<u32>, start: u32, end: u32) { var root = start;\n    while 2 * root + 1 < end { var child = 2 * root + 1;\n        if child + 1 < end && v[child] < v[child + 1] { child = child + 1; }\n        if v[root] < v[child] { v.swap(root, child); root = child; } else { return; } } }\n#[entry] fn main() { let n = input(0); var v: Vec<u32> = Vec::new(); var x = 1u32; var i = 0u32;\n    while i < n { x = x *% 1103515245 +% 12345; v.push(x >> 4); i = i + 1; }\n    var s = n / 2; while s > 0 { s = s - 1; sift(&mut v, s, n); }\n    var e = n; while e > 1 { e = e - 1; v.swap(0, e); sift(&mut v, 0, e); }\n    var ok = 1u32; i = 1; while i < n { if v[i - 1] > v[i] { ok = 0; } i = i + 1; } output(ok); }\n",
            vec![10_000],
            vec![1],
            STEPS_HEAPSORT,
        ),
    ];
    for (name, body, input, want, steps) in cases {
        let m = source(body);
        let r = run(&m, input, Some(SMALL), false);
        assert_eq!(r.out, Ok(want), "{name}");
        assert_eq!(r.steps, steps, "{name}: steps");
        // What is left at the end: the `Vec`'s buffer and a few records, not one object per
        // call.
        assert!(r.held < 5_000, "{name}: {} slots held", r.held);
    }
}

// Measured on `main` at c74f3a6 (before #211), metered with no budget and no memory limit;
// with a limit of `SMALL` each ended with `memory limit` there, after 2,031,599, 1,294,276,
// 2,488,166 and 4,580,691 steps.
const STEPS_SMALL_LOCAL_CALLS: u64 = 3_100_012;
const STEPS_PUSH_POP: u64 = 2_962_565;
const STEPS_SWAPS: u64 = 3_891_916;
const STEPS_HEAPSORT: u64 = 8_618_071;

/// 10^7 calls that each make a stack object hold one object at a time: the run ends under a
/// memory limit of 64 slots, with one record made for all of them.
#[test]
fn ten_million_calls_with_a_stack_object_each_stay_under_a_small_memory_limit() {
    let m = ir("fn @f(%x: u32) -> u32 {
^entry(%x: u32):
    %p = stack.alloc [u32; 4]
    %z = const u64 3
    %q = elem.addr %p, %z
    store %q, %x
    %r = load %q
    ret %r
}
entry
fn @main() -> unit {
^entry:
    %zero = const u32 0
    %one = const u32 1
    %n = const u32 10000000
    br ^l(%zero, %zero)
^l(%i: u32, %s: u32):
    %y = call @f(%i)
    %s2 = add.wrap %s, %y
    %i2 = add.wrap %i, %one
    %more = lt %i2, %n
    cond_br %more, ^l(%i2, %s2), ^out(%s2)
^out(%t: u32):
    %u = call_extern @output(%t)
    ret
}
");
    let r = run(&m, vec![], Some(64), false);
    // The sum of 0..10^7, modulo 2^32.
    assert_eq!(r.out, Ok(vec![(49_999_995_000_000u64 % (1 << 32)) as u32]));
    assert_eq!(r.held, 1, "only the record of the one stack object is held");
}

/// A pointer to a stack object of a call that returned, handed to a call whose own stack
/// object reuses the record: reading or writing through it is `use after return`, never the
/// new object. Before #211 the old object was kept and the read gave its last value (7).
#[test]
fn a_returned_pointer_cannot_reach_the_object_that_reuses_its_record() {
    let prefix = "fn @f() -> ptr<u32, private> {
^entry:
    %p = stack.alloc u32
    %v = const u32 7
    store %p, %v
    ret %p
}
";
    // Read through the stale pointer while the new object is live.
    let read = ir(&format!(
        "{prefix}fn @g(%p: ptr<u32, private>) -> u32 {{
^entry(%p: ptr<u32, private>):
    %q = stack.alloc u32
    %v = const u32 99
    store %q, %v
    %r = load %p
    ret %r
}}
entry
fn @main() -> unit {{
^entry:
    %p = call @f()
    %x = call @g(%p)
    %u = call_extern @output(%x)
    ret
}}
"
    ));
    assert_eq!(
        run(&read, vec![], None, false).out,
        Err(USE_AFTER_RETURN.into())
    );
    // Write through it: the new object keeps its value (the write traps first).
    let write = ir(&format!(
        "{prefix}fn @g(%p: ptr<u32, private>) -> u32 {{
^entry(%p: ptr<u32, private>):
    %q = stack.alloc u32
    %v = const u32 99
    store %q, %v
    %w = const u32 5
    store %p, %w
    %r = load %q
    ret %r
}}
entry
fn @main() -> unit {{
^entry:
    %p = call @f()
    %x = call @g(%p)
    %u = call_extern @output(%x)
    ret
}}
"
    ));
    assert_eq!(
        run(&write, vec![], None, false).out,
        Err(USE_AFTER_RETURN.into())
    );
    // A pointer stepped from the stale one (`elem.addr`, `field.addr`) is as stale, and so is
    // a `copy.bytes` from it; nothing is reused in between.
    for (op, rest) in [
        ("%a = elem.addr %p, %z0", "%r = load %a"),
        (
            "%d = stack.alloc u32",
            "copy.bytes %d, %p, %one\n    %r = load %d",
        ),
    ] {
        let m = ir(&format!(
            "{prefix}entry
fn @main() -> unit {{
^entry:
    %z0 = const u64 0
    %one = const u64 1
    %p = call @f()
    {op}
    {rest}
    %u = call_extern @output(%r)
    ret
}}
"
        ));
        assert_eq!(
            run(&m, vec![], None, false).out,
            Err(USE_AFTER_RETURN.into()),
            "{op}"
        );
    }
    // A heap object that takes the record: the stale pointer neither reads it nor frees it.
    for (use_, want) in [
        ("%r = load %p", USE_AFTER_RETURN),
        ("heap.free %p\n    %r = load %h", USE_AFTER_RETURN),
    ] {
        let m = ir(&format!(
            "{prefix}entry
fn @main() -> unit {{
^entry:
    %p = call @f()
    %h = heap.alloc u32
    %v = const u32 42
    store %h, %v
    {use_}
    %u = call_extern @output(%r)
    ret
}}
"
        ));
        assert_eq!(run(&m, vec![], None, false).out, Err(want.into()), "{use_}");
    }
}

/// The stale pointer kept in a heap object: a later call whose stack object reuses the
/// record loads it from the heap and reads through it.
#[test]
fn a_pointer_kept_in_a_heap_object_cannot_reach_a_reused_record() {
    let m = ir("fn @f(%h: ptr<ptr<u32, private>, private>) -> unit {
^entry(%h: ptr<ptr<u32, private>, private>):
    %p = stack.alloc u32
    %v = const u32 7
    store %p, %v
    store %h, %p
    ret
}
fn @g(%h: ptr<ptr<u32, private>, private>) -> u32 {
^entry(%h: ptr<ptr<u32, private>, private>):
    %q = stack.alloc u32
    %v = const u32 99
    store %q, %v
    %p = load %h
    %r = load %p
    ret %r
}
entry
fn @main() -> unit {
^entry:
    %h = heap.alloc ptr<u32, private>
    %a = call @f(%h)
    %x = call @g(%h)
    %u = call_extern @output(%x)
    ret
}
");
    assert_eq!(
        run(&m, vec![], None, false).out,
        Err(USE_AFTER_RETURN.into())
    );
}

/// The pointer passed down to a callee that keeps it in a global, used after the call that
/// made the object returned, while another call's object holds the record.
#[test]
fn a_pointer_kept_in_a_global_cannot_reach_a_reused_record() {
    let m = ir("global @keep: ptr<u32, private> = 0
fn @hold(%p: ptr<u32, private>) -> unit {
^entry(%p: ptr<u32, private>):
    %g = global.addr @keep
    store %g, %p
    ret
}
fn @f() -> unit {
^entry:
    %p = stack.alloc u32
    %v = const u32 7
    store %p, %v
    %a = call @hold(%p)
    ret
}
fn @g() -> u32 {
^entry:
    %q = stack.alloc u32
    %v = const u32 99
    store %q, %v
    %g = global.addr @keep
    %p = load %g
    %w = const u32 5
    store %p, %w
    %r = load %q
    ret %r
}
entry
fn @main() -> unit {
^entry:
    %a = call @f()
    %x = call @g()
    %u = call_extern @output(%x)
    ret
}
");
    assert_eq!(
        run(&m, vec![], None, false).out,
        Err(USE_AFTER_RETURN.into())
    );
}

/// While its call runs, an object passed down is the caller's: callees read and write it,
/// however deep, and a callee's own objects come and go meanwhile.
#[test]
fn a_live_callers_object_stays_reachable_from_its_callees() {
    let m = ir("fn @bump(%p: ptr<u32, private>) -> unit {
^entry(%p: ptr<u32, private>):
    %t = stack.alloc u32
    %x = load %p
    %one = const u32 1
    %y = add.wrap %x, %one
    store %t, %y
    %z = load %t
    store %p, %z
    ret
}
entry
fn @main() -> unit {
^entry:
    %p = stack.alloc u32
    %v = const u32 40
    store %p, %v
    %a = call @bump(%p)
    %b = call @bump(%p)
    %r = load %p
    %u = call_extern @output(%r)
    ret
}
");
    assert_eq!(run(&m, vec![], Some(16), false).out, Ok(vec![42]));
}

/// Under the debug checks (the fuzzer's runs) a returned call's stack objects are theirs to
/// free, as before #211: the same `use after scope end` and nothing reused.
#[test]
fn the_debug_checks_still_report_a_use_after_scope_end() {
    let m = ir("fn @f() -> ptr<u32, private> {
^entry:
    %p = stack.alloc u32
    %v = const u32 7
    store %p, %v
    ret %p
}
fn @g(%p: ptr<u32, private>) -> u32 {
^entry(%p: ptr<u32, private>):
    %q = stack.alloc u32
    %v = const u32 99
    store %q, %v
    %r = load %p
    ret %r
}
entry
fn @main() -> unit {
^entry:
    %p = call @f()
    %x = call @g(%p)
    %u = call_extern @output(%x)
    ret
}
");
    assert_eq!(
        run(&m, vec![], None, true).out,
        Err("debug check: use after scope end (a stack object of a call that returned)".into())
    );
}

/// Checked source cannot hold a pointer to a local past its call: the frontend rejects a
/// reference to a local that leaves the function, so `use after return` is reached only by
/// IR text.
#[test]
fn source_cannot_return_a_reference_to_a_local() {
    let e = compile_with(
        &format!(
            "{IO}fn f() -> &u32 {{ let x = 7u32; return &x; }}\n#[entry] fn main() {{ let r = f(); output(*r); }}\n"
        ),
        Candidate::A,
    )
    .unwrap_err();
    assert_eq!(e.kind, "type", "{}", e.to_json());
}

/// A machine for IR text driven from outside (exports, launches).
fn machine(m: &Module, mem_limit: u64) -> Machine<'_, TaskHost> {
    let mut vm = Machine::new(m, TaskHost::new(vec![])).unwrap();
    vm.mem_limit = Some(mem_limit);
    vm
}

/// A call that traps gives its stack objects back too: 1000 trapping export calls hold
/// nothing more than one, and a pointer one of them left in a global is dead afterwards.
#[test]
fn a_call_that_traps_gives_its_stack_objects_back() {
    let m = ir("global @keep: ptr<u32, private> = 0
fn @f() -> unit {
^entry:
    %p = stack.alloc [u32; 8]
    %z = const u64 0
    %q = elem.addr %p, %z
    %v = const u32 7
    store %q, %v
    %g = global.addr @keep
    store %g, %q
    trap
}
export(\"bad\")
fn @bad() -> unit {
^entry:
    %a = call @f()
    ret
}
export(\"rd\")
fn @rd() -> u32 {
^entry:
    %q = stack.alloc u32
    %v = const u32 99
    store %q, %v
    %g = global.addr @keep
    %p = load %g
    %r = load %p
    ret %r
}
");
    with_stack(|| {
        let mut vm = machine(&m, 64);
        for _ in 0..1000 {
            let e = vm.call_export("bad", vec![]).unwrap_err();
            assert_eq!(e.kind, "trap", "{}", e.msg);
        }
        assert!(vm.mem_slots() <= 4, "{} slots held", vm.mem_slots());
        let e = vm.call_export("rd", vec![]).unwrap_err();
        assert_eq!(e.msg, USE_AFTER_RETURN);
    });
}

/// A kernel invocation's stack objects are given back when its workgroup ends: a launch of
/// 1000 workgroups holds one workgroup's objects at a time.
#[test]
fn a_launch_gives_each_workgroups_stack_objects_back() {
    let m = ir("cap(gpu)
handler(kernel)
fn @k() -> unit {
^entry:
    %p = stack.alloc [u32; 8]
    %z = const u64 0
    %q = elem.addr %p, %z
    %v = const u32 1
    store %q, %v
    ret
}
");
    let mut vm = machine(&m, 64);
    vm.launch("@k", vec![], [1000, 1], [4, 1]).unwrap();
    assert!(vm.mem_slots() <= 40, "{} slots held", vm.mem_slots());
}

/// A pointer to a stack object of workgroup 0, kept in a global, is dead in workgroup 1,
/// whose own object took the record.
#[test]
fn a_kernel_pointer_kept_past_its_workgroup_is_dead() {
    let m = ir("global @keep: ptr<u32, private> = 0
global @set: u32 = 0
cap(gpu)
handler(kernel)
fn @k() -> unit {
^entry:
    %p = stack.alloc u32
    %v = const u32 99
    store %p, %v
    %s = global.addr @set
    %f = load %s
    %zero = const u32 0
    %first = eq %f, %zero
    cond_br %first, ^keep, ^use
^keep:
    %one = const u32 1
    store %s, %one
    %g = global.addr @keep
    store %g, %p
    ret
^use:
    %g2 = global.addr @keep
    %q = load %g2
    %r = load %q
    ret
}
");
    let mut vm = machine(&m, 1 << 16);
    let e = vm.launch("@k", vec![], [2, 1], [1, 1]).unwrap_err();
    assert_eq!(e.msg, USE_AFTER_RETURN);
}

/// G7 is decided per object, not per record: workgroup 1's private local reuses workgroup
/// 0's record, and a `workgroup`-scope atomic on it is not an atomic of two workgroups on one
/// object (review of #219).
#[test]
fn a_workgroup_atomic_on_a_reused_record_is_not_shared_between_workgroups() {
    let m = ir("cap(gpu)
handler(kernel)
fn @k() -> unit {
^entry:
    %p = stack.alloc u32
    %z = const u32 0
    store %p, %z
    %one = const u32 1
    %o = atomic.rmw add %p, %one, relaxed, workgroup
    ret
}
");
    let mut vm = machine(&m, 1 << 16);
    vm.launch("@k", vec![], [2, 1], [1, 1]).unwrap();
    let m = source(
        "#[cap(gpu)] #[handler(kernel)] fn k(n: u32) { var c = [0u32; 1]; gpu::atomic_add(c[0], n, relaxed, workgroup); }\n#[entry] fn main() {}\n",
    );
    let mut vm = machine(&m, 1 << 16);
    let n = onuri_interp::interp::Val::Int {
        v: 1,
        signed: false,
        bits: 32,
    };
    vm.launch("@k", vec![n], [2, 1], [1, 1]).unwrap();
}
