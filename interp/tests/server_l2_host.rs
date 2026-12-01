//! The async `host.net` of RFC-0003 section 6 (`AsyncNetHost`), driven by the hand-written event
//! loop litmus/server/l2-poll.oir on the server L2 scenario: exact virtual-clock timing,
//! two waves, slot reuse, shutdown, and protocol errors.

use onuri_interp::host::{AsyncNetHost, ConnScript, NetEvent, Scenario};
use onuri_interp::interp::Machine;
use onuri_interp::ir::Module;
use onuri_interp::parse::parse;

const POLL: &str = include_str!("../../litmus/server/l2-poll.oir");

fn poll(maxfd: u32, cap: u32, timeout: u64) -> Module {
    let src = POLL
        .replace("MAXFD", &maxfd.to_string())
        .replace("CAP", &cap.to_string())
        .replace("TIMEOUT", &timeout.to_string());
    parse(&src).unwrap()
}

fn run(m: &Module, sc: Scenario) -> AsyncNetHost {
    let mut vm = Machine::new(m, AsyncNetHost::new(sc)).unwrap();
    vm.run_entry().unwrap();
    vm.host
}

/// Criteria 1-3, with no bound on the peak (criterion 4 is a full-scale bound).
fn check(h: &AsyncNetHost) -> Result<(), String> {
    h.check_criteria_1_to_4(0..=usize::MAX)
}

fn peak(h: &AsyncNetHost) -> u32 {
    match h.log.as_slice() {
        [
            NetEvent::Emit {
                conn: -1,
                kind: 1,
                value,
            },
        ] => *value,
        other => panic!("expected one peak counter, got {other:?}"),
    }
}

#[test]
fn small_l2_scenario_has_exact_timing() {
    let sc = Scenario::l2(7, 50, 1);
    let h = run(&poll(128, 100, 2000), sc);
    // The host's own count of open handles agrees with the program's task count.
    h.check_criteria_1_to_4(peak(&h) as usize..=peak(&h) as usize)
        .unwrap();
    assert_eq!(h.now_ms, 4000, "the program ends at shutdown");
    assert_eq!(h.open_handles(), 0);
    let echoed = (0..100).filter(|&i| !h.trace[i].sent.is_empty()).count();
    let shut = (0..100)
        .filter(|&i| h.trace[i].sent.is_empty() && h.trace[i].close_ms == Some(4000))
        .count();
    // Every even id echoes except second-wave ones whose line is not complete at shutdown;
    // every second-wave odd id is cancelled by shutdown, every first-wave odd id by its timeout.
    assert!(echoed > 30 && echoed <= 50, "echoed {echoed}");
    assert!(shut >= 25, "cancelled by shutdown {shut}");
    assert!(h.trace[1].close_ms == Some(h.trace[1].accept_ms.unwrap() + 2000));
    let p = peak(&h);
    assert!(p > 25 && p <= 50, "peak {p}");
}

#[test]
fn handles_are_reused_by_the_second_wave() {
    // 40 connections through a 24-entry handle table: the program's `bounds.check` traps
    // unless the second wave gets the first wave's handles back (lowest free first).
    let h = run(&poll(24, 24, 2000), Scenario::l2(3, 20, 1));
    check(&h).unwrap();
}

#[test]
fn runs_are_deterministic() {
    let m = poll(128, 100, 2000);
    let a = run(&m, Scenario::l2(11, 30, 1));
    let b = run(&m, Scenario::l2(11, 30, 1));
    assert_eq!(a.trace, b.trace);
    assert_ne!(Scenario::l2(11, 30, 1), Scenario::l2(12, 30, 1));
}

#[test]
fn a_full_task_table_delays_accepts_without_spinning() {
    // 8 slots for 40 connections per wave: accepts wait for free slots. `-1` is edge-triggered,
    // so the program sleeps until a slot frees instead of being woken for nothing.
    let h = run(&poll(64, 8, 2000), Scenario::l2(5, 40, 1));
    assert_eq!(peak(&h), 8);
    assert_eq!(h.open_handles(), 0);
    for (i, t) in h.trace.iter().enumerate() {
        assert_eq!(
            t.accept_ms.is_some(),
            t.close_ms.is_some(),
            "connection {i}"
        );
    }
    assert!(
        check(&h).is_err(),
        "late accepts break the arrival-time accept of criterion 2"
    );
}

#[test]
fn a_2001_ms_deadline_fails_criterion_2() {
    let h = run(&poll(128, 100, 2001), Scenario::l2(7, 50, 1));
    let e = check(&h).unwrap_err();
    assert!(e.contains("must be closed at"), "{e}");
}

#[test]
fn scaled_scenario_keeps_the_ratios() {
    let sc = Scenario::l2(9, 20, 10);
    assert_eq!((sc.timeout_ms, sc.shutdown_ms), (200, 400));
    assert_eq!(sc.conns[20].arrive_ms, 260);
    let h = run(&poll(64, 40, sc.timeout_ms), sc);
    check(&h).unwrap();
    assert_eq!(h.now_ms, 400);
}

/// RFC-0003 section 6 at full scale: 20,000 connections through 10,000 slots.
#[test]
#[ignore = "full scale; run with --release -- --ignored"]
fn full_l2_scenario() {
    let h = run(&poll(10240, 10000, 2000), Scenario::l2(1, 10000, 1));
    h.check_criteria_1_to_4(9000..=10000).unwrap();
    let p = peak(&h);
    assert!((9000..=10000).contains(&p), "peak {p}");
    eprintln!("peak live tasks {p}, final virtual time {} ms", h.now_ms);
}

#[test]
fn criterion_4_uses_the_host_peak() {
    let h = run(&poll(128, 100, 2000), Scenario::l2(7, 50, 1));
    let e = h.check_criteria_1_to_4(9000..=10000).unwrap_err();
    assert!(e.contains("criterion 4"), "{e}");
}

#[test]
fn a_line_completing_at_the_deadline_is_cancelled() {
    // Tie rule: the deadline is exclusive. The loop expires deadlines before it reads, and
    // the check expects the same.
    let sc = Scenario {
        conns: vec![ConnScript {
            arrive_ms: 0,
            chunks: vec![(2000, b"hi\n".to_vec())],
        }],
        shutdown_ms: 4000,
        timeout_ms: 2000,
    };
    let h = run(&poll(16, 16, 2000), sc);
    check(&h).unwrap();
    assert!(h.trace[0].sent.is_empty());
    assert_eq!(h.trace[0].close_ms, Some(2000));
}

#[test]
fn a_loop_that_keeps_waiting_after_shutdown_fails_instead_of_hanging() {
    let src = format!(
        "{EXTERNS}
entry
fn @main() -> unit {{
^entry:
    %z = const u32 0
    %four = const u32 4
    %never = const u64 18446744073709551615
    %rs = global.addr @ready
    %r = elem.addr %rs, %z
    br ^loop
^loop:
    %n = call_extern @net_wait(%r, %four, %never)
    br ^loop
}}"
    );
    let e = run_err(&src);
    assert!(e.contains("without the clock moving"), "{e}");
}

// --- Protocol and signature errors ---

const EXTERNS: &str = "onuri.ir 0
extern fn @clock_now_ms() -> u64
extern fn @net_wait(ptr<i32, private>, u32, u64) -> u32
extern fn @net_accept() -> i32
extern fn @net_try_recv(i32, ptr<u8, private>, u32) -> i32
extern fn @net_send(i32, ptr<u8, private>, u32) -> u32
extern fn @net_close(i32) -> unit
global @ready: [i32; 4] = 0
global @buf: [u8; 4] = 0
";

/// Waits for the first connection, accepts it, closes it, then runs `after` (which may use
/// `%c`, `%b` (ptr<u8>), `%r` (ptr<i32>), `%four` (u32) and `%z64` (u64)).
fn after_close(after: &str) -> String {
    format!(
        "{EXTERNS}
entry
fn @main() -> unit {{
^entry:
    %z = const u32 0
    %four = const u32 4
    %z64 = const u64 0
    %never = const u64 18446744073709551615
    %rs = global.addr @ready
    %r = elem.addr %rs, %z
    %bs = global.addr @buf
    %b = elem.addr %bs, %z
    %n = call_extern @net_wait(%r, %four, %never)
    %c = call_extern @net_accept()
    call_extern @net_close(%c)
{after}
    ret
}}"
    )
}

fn run_err(src: &str) -> String {
    let m = parse(src).unwrap();
    let mut vm = Machine::new(&m, AsyncNetHost::new(Scenario::l2(1, 2, 1))).unwrap();
    vm.run_entry().unwrap_err().msg
}

#[test]
fn send_on_a_closed_connection_is_a_protocol_error() {
    let e = run_err(&after_close(
        "    %s = call_extern @net_send(%c, %b, %four)",
    ));
    assert!(e.contains("net_send on handle 0, which is not open"), "{e}");
}

#[test]
fn recv_and_second_close_on_a_closed_connection_are_protocol_errors() {
    let e = run_err(&after_close(
        "    %t = call_extern @net_try_recv(%c, %b, %four)",
    ));
    assert!(e.contains("not open"), "{e}");
    let e = run_err(&after_close("    call_extern @net_close(%c)"));
    assert!(
        e.contains("net_close on handle 0, which is not open"),
        "{e}"
    );
}

#[test]
fn wrong_signatures_are_rejected() {
    let cases = [
        // until_ms as u32
        (
            "extern fn @net_wait(ptr<i32, private>, u32, u32) -> u32\nglobal @ready: [i32; 4] = 0",
            "%z = const u32 0\n    %rs = global.addr @ready\n    %r = elem.addr %rs, %z\n    %n = call_extern @net_wait(%r, %z, %z)",
            "expected an u64",
        ),
        // ready as ptr<u32>
        (
            "extern fn @net_wait(ptr<u32, private>, u32, u64) -> u32\nglobal @ready: [u32; 4] = 0",
            "%z = const u32 0\n    %one = const u32 1\n    %t = const u64 5\n    %rs = global.addr @ready\n    %r = elem.addr %rs, %z\n    %n = call_extern @net_wait(%r, %one, %t)",
            "expected a ptr<",
        ),
        // handle as u32
        (
            "extern fn @net_close(u32) -> unit",
            "%z = const u32 0\n    call_extern @net_close(%z)",
            "expected an i32 connection id",
        ),
        // missing argument
        (
            "extern fn @net_send(i32, ptr<u8, private>) -> u32\nglobal @buf: [u8; 4] = 0",
            "%z = const u32 0\n    %c = const i32 0\n    %bs = global.addr @buf\n    %b = elem.addr %bs, %z\n    %s = call_extern @net_send(%c, %b)",
            "no extern `net_send` taking 2",
        ),
        // net_recv is the blocking L1 read: not part of the async host
        (
            "extern fn @net_recv(i32, ptr<u8, private>, u32) -> u32\nglobal @buf: [u8; 4] = 0",
            "%z = const u32 0\n    %c = const i32 0\n    %bs = global.addr @buf\n    %b = elem.addr %bs, %z\n    %s = call_extern @net_recv(%c, %b, %z)",
            "no extern `net_recv`",
        ),
    ];
    for (decl, body, want) in cases {
        let src = format!(
            "onuri.ir 0\n{decl}\nentry\nfn @main() -> unit {{\n^entry:\n    {body}\n    ret\n}}"
        );
        let e = run_err(&src);
        assert!(e.contains(want), "{decl}: {e}");
    }
}

#[test]
fn net_try_recv_needs_room_for_one_byte() {
    let e = run_err(&after_close(
        "    %t = call_extern @net_try_recv(%c, %b, %z)",
    ));
    assert!(e.contains("net_try_recv with cap 0"), "{e}");
}

#[test]
fn net_wait_needs_room_for_one_id() {
    let src = format!(
        "{EXTERNS}
entry
fn @main() -> unit {{
^entry:
    %z = const u32 0
    %t = const u64 5
    %rs = global.addr @ready
    %r = elem.addr %rs, %z
    %n = call_extern @net_wait(%r, %z, %t)
    ret
}}"
    );
    assert!(run_err(&src).contains("cap 0"));
}

#[test]
fn the_clock_moves_only_inside_net_wait() {
    // No connection is due before 10 ms: waiting until 7 ms returns 0 at exactly 7 ms.
    let src = format!(
        "{EXTERNS}
extern fn @net_emit(i32, u32, u32) -> unit
entry
fn @main() -> unit {{
^entry:
    %z = const u32 0
    %four = const u32 4
    %m1 = const i32 -1
    %t = const u64 7
    %rs = global.addr @ready
    %r = elem.addr %rs, %z
    %a = call_extern @clock_now_ms()
    %n = call_extern @net_wait(%r, %four, %t)
    %b = call_extern @clock_now_ms()
    %a32 = trunc.u32 %a
    %b32 = trunc.u32 %b
    call_extern @net_emit(%m1, %a32, %n)
    call_extern @net_emit(%m1, %b32, %n)
    ret
}}"
    );
    let m = parse(&src).unwrap();
    let mut sc = Scenario::l2(1, 2, 1);
    sc.conns[0].arrive_ms = 10;
    sc.conns[1].arrive_ms = 10;
    let mut vm = Machine::new(&m, AsyncNetHost::new(sc)).unwrap();
    vm.run_entry().unwrap();
    let got: Vec<_> = vm
        .host
        .log
        .iter()
        .map(|e| match e {
            NetEvent::Emit { kind, value, .. } => (*kind, *value),
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(got, [(0, 0), (7, 0)]);
}
