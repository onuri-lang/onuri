//! Server L2 written in source with `async fn` / `await` (RFC-0003 candidate a2,
//! litmus/server/l2-async.a.onu) on the interpreter's async `host.net`, and the a2 rules.

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::{AsyncNetHost, NetEvent, Scenario};
use onuri_interp::interp::Machine;
use onuri_interp::ir::Module;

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

fn run(m: &Module, sc: Scenario) -> AsyncNetHost {
    let mut vm = Machine::new(m, AsyncNetHost::new(sc)).unwrap();
    vm.run_entry().unwrap();
    vm.host
}

/// The program's counters: (peak live tasks, bytes per suspended task, stale wakes).
fn counters(h: &AsyncNetHost) -> (u32, u32, u32) {
    let mut c = [None; 6];
    for e in &h.log {
        if let NetEvent::Emit {
            conn: -1,
            kind,
            value,
        } = *e
        {
            assert!(
                c[kind as usize].replace(value).is_none(),
                "kind {kind} twice"
            );
        }
    }
    assert_eq!(c[4], Some(0), "tasks live at the end");
    assert_eq!(c[5], None, "a send was short");
    (c[1].unwrap(), c[2].unwrap(), c[3].unwrap())
}

/// Peak live tasks, and stale wakes: every reuse of a slot fires the previous task's waker
/// once, and each is a no-op. With the executor's free stack, the slots used are the peak, so
/// the reuses are the connections beyond it.
fn check_counters(h: &AsyncNetHost, per_wave: u32) -> (u32, u32) {
    let (peak, bytes, stale) = counters(h);
    // Every live task owns one open handle, so the host sees the same peak.
    assert_eq!(h.peak_open, peak as usize, "peak of open handles");
    assert!(peak <= per_wave && peak * 10 >= per_wave * 9, "peak {peak}");
    assert_eq!(stale, 2 * per_wave - peak, "stale wakes");
    assert!(bytes > 256, "bytes per task {bytes}");
    (peak, bytes)
}

#[test]
fn small_l2_passes() {
    let h = run(&l2(100, 128, 2000), Scenario::l2(7, 50, 1));
    h.check_criteria_1_to_4(0..=usize::MAX).unwrap();
    assert_eq!(h.now_ms, 4000, "the program ends at shutdown");
    assert_eq!(h.open_handles(), 0);
    let (peak, bytes) = check_counters(&h, 50);
    let echoed = h.trace.iter().filter(|t| !t.sent.is_empty()).count();
    assert!(echoed > 30 && echoed <= 50, "echoed {echoed}");
    eprintln!("peak {peak}, {bytes} bytes per suspended task, {echoed} echoed");
}

#[test]
fn slots_and_handles_are_reused_and_runs_are_deterministic() {
    // 40 connections through 20 slots and a 24-entry handle table.
    let m = l2(20, 24, 2000);
    let a = run(&m, Scenario::l2(3, 20, 1));
    a.check_criteria_1_to_4(0..=usize::MAX).unwrap();
    check_counters(&a, 20);
    let b = run(&m, Scenario::l2(3, 20, 1));
    assert_eq!(a.trace, b.trace);
}

#[test]
fn scaled_scenario_passes() {
    let sc = Scenario::l2(9, 20, 10);
    let h = run(&l2(40, 64, sc.timeout_ms), sc);
    h.check_criteria_1_to_4(0..=usize::MAX).unwrap();
    assert_eq!(h.now_ms, 400);
}

#[test]
fn a_2001_ms_deadline_fails_criterion_2() {
    let h = run(&l2(100, 128, 2001), Scenario::l2(7, 50, 1));
    let e = h.check_criteria_1_to_4(0..=usize::MAX).unwrap_err();
    assert!(e.contains("must be closed at"), "{e}");
}

/// Without the generation check, the previous task's waker reaches the task now in its slot.
#[test]
fn the_generation_check_is_what_makes_stale_wakers_no_ops() {
    let check = "if !task_live[w.slot] || task_gen[w.slot] != w.gen { return false; }";
    assert!(L2.contains(check));
    let src = l2_src(100, 128, 2000).replace(check, "if !task_live[w.slot] { return false; }");
    let m = compile_with(&src, Candidate::A).unwrap();
    let h = run(&m, Scenario::l2(7, 50, 1));
    assert_eq!(
        counters(&h).2,
        0,
        "every stale waker woke the slot's new task"
    );
}

/// RFC-0003 section 6 at full scale: 20,000 connections through 10,000 slots.
#[test]
#[ignore = "full scale; run with --release -- --ignored"]
fn full_l2() {
    let h = run(&l2(10000, 10240, 2000), Scenario::l2(1, 10000, 1));
    h.check_criteria_1_to_4(9000..=10000).unwrap();
    let (peak, bytes) = check_counters(&h, 10000);
    eprintln!(
        "peak live tasks {peak}, {bytes} bytes per suspended task, stale wakes {}, final virtual time {} ms",
        20000 - peak,
        h.now_ms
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
