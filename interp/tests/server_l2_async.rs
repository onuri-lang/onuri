//! Server L2 written in source with `async fn` / `await` (RFC-0003 candidate a2,
//! litmus/server/l2-async.a.onu) on the interpreter's async `host.net`, and the a2 rules.

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::{AsyncNetHost, NetEvent, Scenario};
use onuri_interp::interp::Machine;
use onuri_interp::ir::{Module, Ty};

const L2: &str = include_str!("../../litmus/server/l2-async.a.onu");

fn l2_src(cap: u32, maxfd: u32, timeout: u64) -> String {
    L2.replace("MAXFD", &maxfd.to_string())
        .replace("CAP", &cap.to_string())
        .replace("TIMEOUT", &timeout.to_string())
}

fn l2(cap: u32, maxfd: u32, timeout: u64) -> Module {
    let m = compile_with(&l2_src(cap, maxfd, timeout), Candidate::A).unwrap();
    check(&m).unwrap();
    m
}

fn try_run(m: &Module, sc: Scenario) -> Result<AsyncNetHost, String> {
    let mut vm = Machine::new(m, AsyncNetHost::new(sc)).unwrap();
    vm.run_entry().map_err(|d| d.msg)?;
    Ok(vm.host)
}

fn run(m: &Module, sc: Scenario) -> AsyncNetHost {
    try_run(m, sc).unwrap()
}

/// What the L2 gate measured: peak live tasks, bytes per suspended task, stale wakes.
#[derive(Debug)]
struct Gate {
    peak: usize,
    bytes: u32,
    stale: u32,
}

/// The whole server L2 gate (RFC-0003 section 6) for a run of `per_wave` connections per wave.
/// What the host can see, it measures itself: criteria 1-4, with the peak of open handles in
/// 90-100% of `per_wave` (each live task owns one handle) and every handle closed at the end.
/// What only the program knows is checked against what the host and the frontend know:
/// - the program's peak equals the host's;
/// - 0 tasks are live at the end;
/// - bytes per suspended task are one `serve.state` (the size the frontend lowered) plus its
///   256-byte buffer slot;
/// - criterion 5: every reuse of a slot fires the previous task's waker once, and each is a
///   no-op. With the executor's free stack, the slots used are the peak, so the stale wakes
///   are the accepts beyond it.
fn gate(m: &Module, h: &AsyncNetHost, per_wave: usize) -> Result<Gate, String> {
    h.check_criteria_1_to_4(per_wave.div_ceil(10) * 9..=per_wave)?;
    let mut c = [None; 6];
    for e in &h.log {
        if let NetEvent::Emit {
            conn: -1,
            kind,
            value,
        } = *e
        {
            let slot = c
                .get_mut(kind as usize)
                .ok_or(format!("counter kind {kind}"))?;
            if slot.replace(value).is_some() {
                return Err(format!("counter kind {kind} reported twice"));
            }
        }
    }
    if c[5].is_some() {
        return Err("a send was short".into());
    }
    let [_, Some(peak), Some(bytes), Some(stale), Some(live), _] = c else {
        return Err(format!("missing counters: {c:?}"));
    };
    if peak as usize != h.peak_open {
        return Err(format!("program peak {peak}, host peak {}", h.peak_open));
    }
    if live != 0 {
        return Err(format!("{live} task(s) live at the end"));
    }
    let state = m
        .globals
        .iter()
        .find(|g| g.name == "@serve.tasks")
        .map(|g| match &g.ty {
            Ty::Array(e, _) => e.size().unwrap(),
            t => panic!("task pool {t:?}"),
        })
        .unwrap();
    if bytes as u64 != state + 256 {
        return Err(format!("bytes per task {bytes}, state is {state} + 256"));
    }
    let accepted = h.trace.iter().filter(|t| t.accept_ms.is_some()).count();
    if stale as usize != accepted - h.peak_open {
        return Err(format!(
            "stale wakes {stale}, want {} reuses",
            accepted - h.peak_open
        ));
    }
    Ok(Gate {
        peak: h.peak_open,
        bytes,
        stale,
    })
}

#[test]
fn small_l2_passes() {
    let m = l2(100, 128, 2000);
    let h = run(&m, Scenario::l2(7, 50, 1));
    let g = gate(&m, &h, 50).unwrap();
    assert_eq!(h.now_ms, 4000, "the program ends at shutdown");
    let echoed = h.trace.iter().filter(|t| !t.sent.is_empty()).count();
    assert!(echoed > 30 && echoed <= 50, "echoed {echoed}");
    eprintln!(
        "peak {}, {} bytes per suspended task, {} stale wakes, {echoed} echoed",
        g.peak, g.bytes, g.stale
    );
}

/// 2,000 connections through 1,000 slots, in every CI run (the full scale is `full_l2`).
#[test]
fn medium_l2_passes() {
    let m = l2(1000, 1100, 2000);
    let g = gate(&m, &run(&m, Scenario::l2(5, 1000, 1)), 1000).unwrap();
    eprintln!(
        "peak {}, {} bytes, {} stale wakes",
        g.peak, g.bytes, g.stale
    );
}

#[test]
fn slots_and_handles_are_reused_and_runs_are_deterministic() {
    // 40 connections through 20 slots and a 24-entry handle table.
    let m = l2(20, 24, 2000);
    let a = run(&m, Scenario::l2(3, 20, 1));
    gate(&m, &a, 20).unwrap();
    let b = run(&m, Scenario::l2(3, 20, 1));
    assert_eq!(a.trace, b.trace);
}

#[test]
fn scaled_scenario_passes() {
    let sc = Scenario::l2(9, 20, 10);
    let m = l2(40, 64, sc.timeout_ms);
    let h = run(&m, sc);
    gate(&m, &h, 20).unwrap();
    assert_eq!(h.now_ms, 400);
}

#[test]
fn a_2001_ms_deadline_fails_criterion_2() {
    let m = l2(100, 128, 2001);
    let e = gate(&m, &run(&m, Scenario::l2(7, 50, 1)), 50).unwrap_err();
    assert!(e.contains("must be closed at"), "{e}");
}

/// Wrong executors and wrong reports must fail the gate.
#[test]
fn the_gate_catches_broken_programs() {
    let mutations = [
        // no generation check: the previous task's waker reaches the slot's new task
        (
            "if !task_live[w.slot] || task_gen[w.slot] != w.gen { return false; }",
            "if !task_live[w.slot] { return false; }",
        ),
        // the stale wakers are never fired
        ("if old.gen > 0 && !wake(old) { stale = stale + 1; }", ""),
        // a made-up state size
        ("serve::state_bytes() + 256", "100000"),
        // a slot is never given back
        (
            "    free_slots[n_free] = s;\n    n_free = n_free + 1;\n",
            "",
        ),
        // a task cancelled without being destroyed (its connection is never closed)
        ("            serve::cancel(s);\n", ""),
    ];
    for (from, to) in mutations {
        assert!(L2.contains(from), "{from}");
        let src = l2_src(20, 24, 2000).replace(from, to);
        let m = compile_with(&src, Candidate::A).unwrap();
        let r = try_run(&m, Scenario::l2(3, 20, 1)).and_then(|h| gate(&m, &h, 20));
        assert!(r.is_err(), "not caught: {from:?} -> {to:?}: {r:?}");
    }
}

/// S4 (L2 negative variant): ignoring the result of `net_send` does not compile.
#[test]
fn ignoring_the_send_result_is_a_compile_error() {
    let from = "                if sent != i + 1 { net_emit(-1, 5, 1); }\n";
    assert!(L2.contains(from));
    let d = compile_with(&l2_src(20, 24, 2000).replace(from, ""), Candidate::A).unwrap_err();
    assert_eq!(d.kind, "unused_result", "{d:?}");
}

/// RFC-0003 section 6 at full scale: 20,000 connections through 10,000 slots.
#[test]
#[ignore = "full scale; run with --release -- --ignored"]
fn full_l2() {
    let m = l2(10000, 10240, 2000);
    let h = run(&m, Scenario::l2(1, 10000, 1));
    let g = gate(&m, &h, 10000).unwrap();
    eprintln!(
        "peak {}, {} bytes per suspended task, {} stale wakes, final virtual time {} ms",
        g.peak, g.bytes, g.stale, h.now_ms
    );
}

// --- The task operations, cancellation and the a2 rules ---

/// A task that holds a connection and waits forever; `MAIN` runs after one connection is
/// accepted into `c` and started in slot 0.
const HOLD: &str = "
#[cap(no_heap)] extern fn net_wait(ready: *i32, cap: u32, until: u64) -> u32;
#[cap(no_heap)] extern fn net_accept() -> i32;
#[cap(no_heap)] extern fn net_close(c: i32);
#[drop(close)] resource struct Conn { fd: i32 }
#[cap(no_heap)] fn close(c: Conn) { net_close(c.fd); }
#[cap(no_heap)] fn never(w: Waker) -> Option<u32> { return None; }
#[cap(no_heap)] #[tasks(2)]
async fn hold(c: Conn, k: u32) {
    var n = k;
    loop {
        let x = await never();
        n = n + x;
    }
}
#[cap(no_heap)] #[entry]
fn main() {
    var ready = [0i32; 4];
    let got = unsafe { net_wait(addr_of(ready[0]), 4, 18446744073709551615u64) };
    let c = Conn { fd: net_accept() };
    hold::start(0, c, 5);
    MAIN
}
";

fn hold(main: &str) -> Result<AsyncNetHost, String> {
    let m = compile_with(&HOLD.replace("MAIN", main), Candidate::A).unwrap();
    check(&m).unwrap();
    let mut vm = Machine::new(&m, AsyncNetHost::new(Scenario::l2(1, 1, 1))).unwrap();
    vm.run_entry()
        .map_err(|d| format!("{}: {}", d.kind, d.msg))?;
    Ok(vm.host)
}

#[test]
fn cancel_drops_what_the_task_holds_in_every_state() {
    // Before the first poll (the parameters are live) and at the `await`.
    for main in [
        "hold::cancel(0);",
        "let p = hold::poll(0, Waker { slot: 0, gen: 1 }); let q = hold::poll(0, Waker { slot: 0, gen: 1 }); hold::cancel(0);",
    ] {
        let h = hold(main).unwrap();
        assert_eq!(h.open_handles(), 0, "{main}");
        assert_eq!(h.trace[0].close_ms, Some(0), "{main}");
    }
    // Not cancelled: the connection stays open (the task still owns it).
    let h = hold("let p = hold::poll(0, Waker { slot: 0, gen: 1 });").unwrap();
    assert_eq!(h.open_handles(), 1);
}

#[test]
fn task_operations_on_the_wrong_slot_trap() {
    for main in [
        // polling or cancelling an empty slot
        "hold::cancel(0); hold::cancel(0);",
        "hold::cancel(0); let p = hold::poll(0, Waker { slot: 0, gen: 1 });",
        "let p = hold::poll(1, Waker { slot: 1, gen: 1 });",
        // starting into a slot that holds a task (it would leak that task's connection)
        "let d = Conn { fd: 9 }; hold::start(0, d, 1);",
        // outside the pool
        "hold::cancel(2);",
    ] {
        let e = hold(main).err().unwrap_or_default();
        assert!(e.starts_with("trap"), "{main}: {e}");
    }
}

fn compile_err(src: &str) -> String {
    compile_with(src, Candidate::A).unwrap_err().msg
}

const NEVER: &str = "#[cap(no_heap)] fn never(w: Waker) -> Option<u32> { return None; }\n";

#[test]
fn a_borrow_of_a_task_local_across_await_is_rejected() {
    let bad = format!(
        "{NEVER}#[tasks(1)] async fn t(k: u32) {{
    var buf = [0u8; 8];
    let v = &mut buf[0..4];
    let x = await never();
    v[0] = 1u8;
}}"
    );
    let e = compile_err(&bad);
    assert!(
        e.contains("cannot keep a borrow of its own locals across `await`"),
        "{e}"
    );
    // Inside a loop, the next iteration's `await` comes while the borrow is still used.
    let in_loop = format!(
        "{NEVER}#[tasks(1)] async fn t(k: u32) {{
    var buf = [0u8; 8];
    let v = &buf;
    loop {{
        let x = await never();
        if v[0] == 1u8 {{ return; }}
    }}
}}"
    );
    assert!(compile_err(&in_loop).contains("across `await`"));
    // A borrow that ends before the `await` is fine, and so is the local itself after it.
    let ok = format!(
        "{NEVER}#[tasks(1)] async fn t(k: u32) {{
    var buf = [0u8; 8];
    let v = &mut buf[0..4];
    v[0] = 1u8;
    let x = await never();
    buf[1] = 2u8;
}}"
    );
    compile_with(&ok, Candidate::A).unwrap();
}

#[test]
fn async_under_gpu_is_a_capability_error() {
    let cases = [
        "#[cap(gpu)] #[tasks(1)] async fn t(k: u32) { }".to_string(),
        "#[cap(gpu)] fn leaf(w: Waker) -> Option<u32> { return None; }".to_string(),
        format!(
            "{NEVER}#[tasks(1)] async fn t(k: u32) {{ let x = await never(); }}
#[cap(gpu)] fn k() {{ t::cancel(0); }}"
        ),
    ];
    for src in cases {
        let d = compile_with(&src, Candidate::A).unwrap_err();
        assert_eq!(
            (d.kind, d.msg.contains("cap(gpu)")),
            ("capability", true),
            "{src}: {d:?}"
        );
    }
}

#[test]
fn a_blocking_call_in_async_code_is_a_capability_error() {
    let ext = "#[cap(no_heap)] extern fn net_recv(c: i32, buf: *u8, cap: u32) -> u32;
#[cap(no_heap)] extern fn net_close(c: i32);\n";
    let direct = format!(
        "{ext}{NEVER}#[tasks(1)] async fn t(k: u32) {{
    var b = [0u8; 4];
    let n = unsafe {{ net_recv(0, addr_of(b[0]), 4) }};
    let x = await never();
}}"
    );
    let helper = format!(
        "{ext}{NEVER}fn read() -> u32 {{ var b = [0u8; 4]; return unsafe {{ net_recv(0, addr_of(b[0]), 4) }}; }}
#[tasks(1)] async fn t(k: u32) {{
    let x = await never();
    let n = read();
}}"
    );
    // The cancellation path: dropping the task runs this destructor.
    let dtor = format!(
        "{ext}{NEVER}#[drop(close)] resource struct Conn {{ fd: i32 }}
fn close(c: Conn) {{ var b = [0u8; 4]; let n = unsafe {{ net_recv(c.fd, addr_of(b[0]), 4) }}; net_close(c.fd); }}
#[tasks(1)] async fn t(c: Conn) {{ let x = await never(); }}"
    );
    for src in [direct, helper, dtor] {
        let errs = check(&compile_with(&src, Candidate::A).unwrap()).unwrap_err();
        assert!(
            errs.iter().any(|d| d.kind == "capability"
                && d.extra.contains(&("cap", "nonblocking".into()))
                && d.msg.contains("net_recv")),
            "{src}: {errs:?}"
        );
    }
}

#[test]
fn misplaced_async_constructs_are_rejected() {
    let cases = [
        (
            format!("{NEVER}fn f() {{ let x = await never(); }}"),
            "only allowed inside an `async fn`",
        ),
        (
            format!("{NEVER}#[tasks(1)] async fn t(k: u32) {{ let x = 1u32 + await never(); }}"),
            "written as a statement",
        ),
        (
            format!(
                "{NEVER}#[tasks(1)] async fn t(k: u32) {{
    let o: Option<u32> = Some(k);
    match o {{ Some(v) => {{ let x = await never(); }} None => {{ }} }}
}}"
            ),
            "inside a `match` arm",
        ),
        (
            format!(
                "{NEVER}#[tasks(1)] async fn t(k: u32) {{ for i in 0..k {{ let x = await never(); }} }}"
            ),
            "inside a `for` loop",
        ),
        (
            format!(
                "{NEVER}#[tasks(1)] async fn t(k: u32) {{ let x = await never(); }}
#[tasks(1)] async fn u(k: u32) {{ await t(k); }}"
            ),
            "leaf future",
        ),
        (
            "fn plain(k: u32) -> Option<u32> { return None; }
#[tasks(1)] async fn t(k: u32) { let x = await plain(k); }"
                .to_string(),
            "leaf future",
        ),
        (
            format!(
                "{NEVER}#[tasks(1)] async fn t(k: u32) {{ let x = await never(); }}
fn f() {{ t(1); }}"
            ),
            "start it in a slot of its pool",
        ),
        (
            "#[tasks(1)] async fn t(b: &[u8]) { }".to_string(),
            "cannot hold a borrow",
        ),
        (
            "#[tasks(1)] async fn t(k: u32) -> u32 { return k; }".to_string(),
            "returns nothing",
        ),
    ];
    for (src, want) in cases {
        let e = compile_err(&src);
        assert!(e.contains(want), "{src}: {e}");
    }
    let e = compile_with("async fn t(k: u32) { }", Candidate::A)
        .unwrap_err()
        .msg;
    assert!(e.contains("#[tasks(N)]"), "{e}");
}

/// While a task runs, its slot is marked running: a task operation on that slot from inside the
/// poll (the task itself, a leaf future, a destructor) traps instead of destroying state that is
/// in use (a double close) or replacing it (a lost task). `cancel` marks the slot running too
/// while it runs the destructors, so a destructor cannot cancel or poll the slot again.
#[test]
fn task_operations_on_a_running_slot_trap() {
    let prog = |leaf_body: &str, task_body: &str, dtor_extra: &str| {
        format!(
            "
#[cap(no_heap)] extern fn net_wait(ready: *i32, cap: u32, until: u64) -> u32;
#[cap(no_heap)] extern fn net_accept() -> i32;
#[cap(no_heap)] extern fn net_close(c: i32);
#[drop(close)] resource struct Conn {{ fd: i32 }}
#[cap(no_heap)] fn close(c: Conn) {{ {dtor_extra} net_close(c.fd); }}
#[cap(no_heap)] fn leaf(w: Waker) -> Option<u32> {{ {leaf_body} return None; }}
#[cap(no_heap)] #[tasks(2)]
async fn t(c: Conn, k: u32) {{
    {task_body}
    let x = await leaf();
}}
#[cap(no_heap)] #[entry]
fn main() {{
    var ready = [0i32; 4];
    let got = unsafe {{ net_wait(addr_of(ready[0]), 4, 18446744073709551615u64) }};
    let c = Conn {{ fd: net_accept() }};
    t::start(0, c, 5);
    let p = t::poll(0, Waker {{ slot: 0, gen: 1 }});
    t::cancel(0);
}}"
        )
    };
    // without `cap(no_heap)`: the destructor keeps state in a global
    let cancel_prog = |dtor_op: &str| {
        format!(
            "
extern fn net_wait(ready: *i32, cap: u32, until: u64) -> u32;
extern fn net_accept() -> i32;
extern fn net_close(c: i32);
global var once: u32 = 0;
#[drop(close)] resource struct Conn {{ fd: i32 }}
fn close(c: Conn) {{ if once == 0u32 {{ once = 1u32; {dtor_op} }} net_close(c.fd); }}
fn leaf(w: Waker) -> Option<u32> {{ if once == 1u32 {{ return Some(1u32); }} return None; }}
#[tasks(2)] async fn t(c: Conn, k: u32) {{ let x = await leaf(); }}
#[entry] fn main() {{
    var ready = [0i32; 4];
    let got = unsafe {{ net_wait(addr_of(ready[0]), 4, 18446744073709551615u64) }};
    let c = Conn {{ fd: net_accept() }};
    t::start(0, c, 5);
    let p = t::poll(0, Waker {{ slot: 0, gen: 1 }});
    t::cancel(0);
}}"
        )
    };
    let cases = [
        // a leaf cancels its own task, which the executor cancels again later
        prog("t::cancel(w.slot);", "", ""),
        // the task cancels itself (it would close `c` twice)
        prog("", "t::cancel(0);", ""),
        // the task cancels itself and starts a new task in its slot
        prog(
            "",
            "t::cancel(0); let d = Conn { fd: 9 }; t::start(0, d, 1);",
            "",
        ),
        // the task polls itself
        prog("", "let q = t::poll(0, Waker { slot: 0, gen: 1 });", ""),
        // a destructor run by the task's own return touches the running slot
        prog("return Some(1u32);", "", "t::cancel(0);"),
        // a destructor run by `cancel` cancels the same slot again (it would close `c` twice)
        cancel_prog("t::cancel(0);"),
        // a destructor run by `cancel` polls the slot and the task completes, dropping `c` again
        cancel_prog("let q = t::poll(0, Waker { slot: 0, gen: 1 });"),
    ];
    for src in cases {
        let m = compile_with(&src, Candidate::A).unwrap();
        let mut vm = Machine::new(&m, AsyncNetHost::new(Scenario::l2(1, 1, 1))).unwrap();
        let d = vm.run_entry().unwrap_err();
        assert_eq!(d.kind, "trap", "{src}: {d:?}");
    }
}

#[test]
fn net_wait_in_async_code_is_a_capability_error() {
    let src = "#[cap(no_heap)] extern fn net_wait(ready: *i32, cap: u32, until: u64) -> u32;
fn leaf(w: Waker) -> Option<u32> {
    var r = [0i32; 4];
    let n = unsafe { net_wait(addr_of(r[0]), 4, 5u64) };
    return Some(n);
}
#[tasks(1)] async fn t(k: u32) { let x = await leaf(); }";
    let errs = check(&compile_with(src, Candidate::A).unwrap()).unwrap_err();
    assert!(
        errs.iter()
            .any(|d| d.extra.contains(&("cap", "nonblocking".into())) && d.msg.contains("net_wait")),
        "{errs:?}"
    );
}

/// `name::op(…)` is a task operation only when `name` is an `async fn`; otherwise it is an enum
/// path, whatever the case of the enum's name.
#[test]
fn lowercase_enum_paths_still_parse() {
    let src = "enum color { Red, Green(u32) }
#[tasks(1)] async fn t(k: u32) { }
#[entry] fn main() -> u32 {
    let c = color::Green(3);
    match c { color::Red => { return 0; } color::Green(v) => { return v; } }
}";
    let m = compile_with(src, Candidate::A).unwrap();
    let mut vm = Machine::new(&m, onuri_interp::host::EmbeddedHost::new(0)).unwrap();
    vm.run_entry().unwrap();
}
