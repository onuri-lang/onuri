//! Server L1 (litmus/server/l1-http.a.onu) as a native Linux server: the
//! interpreter's `NetHost` log for the shared request corpus must match, byte
//! for byte, what the native program writes back over real TCP connections
//! (the `net_emit` wire format is in cg-x64/src/lower.rs).

/// Writes executables and starts processes under one lock. A child forked by another test
/// thread while an executable is still open for writing would inherit that descriptor, and
/// `exec` of the executable would then fail with ETXTBSY ("Text file busy").
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
static EXEC_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn write_exe(path: &std::path::Path, bytes: &[u8]) {
    use std::os::unix::fs::PermissionsExt;
    let _g = EXEC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::write(path, bytes).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn spawn(cmd: &mut std::process::Command) -> std::process::Child {
    let _g = EXEC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    cmd.spawn().unwrap()
}

#[path = "../../litmus/server/l1_corpus.rs"]
mod corpus;

use cg_x64::lower::lower;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::{NetEvent, NetHost};
use onuri_interp::interp::Machine;

const L1: &str = include_str!("../../litmus/server/l1-http.a.onu");

/// What each connection should receive, from the interpreter run.
fn expected(conns: &[Vec<Vec<u8>>]) -> Vec<Vec<u8>> {
    let m = compile_with(L1, Candidate::A).unwrap();
    let mut vm = Machine::new(&m, NetHost::new(conns.to_vec())).unwrap();
    vm.run_entry().unwrap();
    let mut want = vec![Vec::new(); conns.len()];
    let mut closed = vec![false; conns.len()];
    for e in &vm.host.log {
        match *e {
            NetEvent::Emit { conn, kind, value } => want[conn as usize]
                .extend(format!("HTTP/1.1 {kind} \r\nConnection: close\r\n\r\n{value}\n").bytes()),
            NetEvent::Close { conn } => closed[conn as usize] = true,
            NetEvent::Reject { .. } => panic!("server L1 never rejects"),
        }
    }
    assert!(closed.iter().all(|&c| c), "every connection is closed");
    want
}

#[test]
fn server_l1_lowers_and_has_an_expected_response_per_request() {
    let m = compile_with(L1, Candidate::A).unwrap();
    let elf = lower(&m).unwrap();
    assert_eq!(&elf[..4], b"\x7fELF");
    let (reqs, conns) = corpus::corpus();
    assert_eq!(reqs.len(), 204);
    let want = expected(&conns);
    assert!(want.iter().all(|w| w.starts_with(b"HTTP/1.1 ")));
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_server_l1() {
    use std::io::{Read, Write};
    use std::net::{Shutdown, TcpListener, TcpStream};
    use std::process::{Child, Command};
    use std::time::Duration;

    struct Kill(Child);
    impl Drop for Kill {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let (_, conns) = corpus::corpus();
    let want = expected(&conns);
    let m = compile_with(L1, Candidate::A).unwrap();
    let path = std::env::temp_dir().join(format!("cg-x64-server-l1-{}", std::process::id()));
    write_exe(&path, &lower(&m).unwrap());
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut server = Kill(spawn(Command::new(&path).arg(port.to_string())));
    let addr = format!("127.0.0.1:{port}");
    let connect = |server: &mut Kill| {
        for _ in 0..400 {
            if let Ok(s) = TcpStream::connect(&addr) {
                return s;
            }
            if let Some(st) = server.0.try_wait().unwrap() {
                panic!("server exited before listening: {st}");
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("server never listened on {addr}");
    };
    let mut failures = Vec::new();
    for (i, chunks) in conns.iter().enumerate() {
        let mut s = connect(&mut server);
        s.set_nodelay(true).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        for c in chunks {
            s.write_all(c).unwrap();
        }
        s.shutdown(Shutdown::Write).unwrap();
        let mut got = Vec::new();
        s.read_to_end(&mut got).unwrap();
        if got != want[i] {
            failures.push(format!(
                "request {i}: native {:?}, interpreter {:?}",
                String::from_utf8_lossy(&got),
                String::from_utf8_lossy(&want[i])
            ));
        }
    }
    drop(server);
    std::fs::remove_file(&path).unwrap();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    eprintln!("{} native responses match the interpreter", conns.len());
}

/// Without an argument the server has no port: exit status 2.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_server_needs_a_port() {
    let m = compile_with(L1, Candidate::A).unwrap();
    let path = std::env::temp_dir().join(format!("cg-x64-server-noport-{}", std::process::id()));
    write_exe(&path, &lower(&m).unwrap());
    let st = spawn(&mut std::process::Command::new(&path))
        .wait()
        .unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(st.code(), Some(2));
}

// --- Async host.net (RFC-0003 section 6): the hand-written event loop of
// litmus/server/l2-poll.oir on epoll, non-blocking sockets and a signalfd ---

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use onuri_interp::host::{AsyncNetHost, Scenario};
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

/// Waits for the server to exit; a hung event loop fails the test instead of hanging it.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn wait_timeout(child: &mut std::process::Child, secs: u64) -> std::process::ExitStatus {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    loop {
        if let Some(st) = child.try_wait().unwrap() {
            return st;
        }
        if std::time::Instant::now() > end {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the server did not exit within {secs} s (a hung event loop?)");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

const L2_ASYNC: &str = include_str!("../../litmus/server/l2-async.a.onu");

fn l2_async(cap: u32, maxfd: u32, timeout: u64) -> Module {
    let src = L2_ASYNC
        .replace("MAXFD", &maxfd.to_string())
        .replace("CAP", &cap.to_string())
        .replace("TIMEOUT", &timeout.to_string());
    compile_with(&src, Candidate::A).unwrap()
}

#[test]
fn l2_async_lowers() {
    let elf = lower(&l2_async(64, 64, 400)).unwrap();
    assert_eq!(&elf[..4], b"\x7fELF");
}

#[test]
fn l2_poll_lowers() {
    let elf = lower(&poll(64, 64, 400)).unwrap();
    assert_eq!(&elf[..4], b"\x7fELF");
}

#[test]
fn async_externs_with_wrong_signatures_are_rejected() {
    let cases = [
        "extern fn @net_wait(ptr<i32, private>, u32, u32) -> u32",
        "extern fn @net_wait(ptr<u32, private>, u32, u64) -> u32",
        "extern fn @net_try_recv(i32, ptr<u8, private>, u32) -> u32",
        "extern fn @net_send(i32, ptr<u8, private>, i32) -> u32",
        "extern fn @net_send(i32, ptr<u8, private>) -> u32",
        "extern fn @clock_now_ms() -> u32",
    ];
    for decl in cases {
        let src = format!("onuri.ir 0\n{decl}\nentry\nfn @main() -> unit {{\n^entry:\n    ret\n}}");
        let e = lower(&parse(&src).unwrap()).unwrap_err();
        assert!(e.contains("has the wrong signature"), "{decl}: {e}");
    }
    let mixed = "onuri.ir 0
extern fn @net_wait(ptr<i32, private>, u32, u64) -> u32
extern fn @net_recv(i32, ptr<u8, private>, u32) -> u32
entry
fn @main() -> unit {
^entry:
    ret
}";
    let e = lower(&parse(mixed).unwrap()).unwrap_err();
    assert!(e.contains("cannot be used with the async"), "{e}");
}

/// Declares the async host.net externs but reaches only `net_accept`: it returns 0 when
/// `net_accept` gives -1 ("none pending now", async mode) and traps otherwise.
const ASYNC_DECLARED_ACCEPT_ONLY: &str = "onuri.ir 0
extern fn @net_wait(ptr<i32, private>, u32, u64) -> u32
extern fn @net_try_recv(i32, ptr<u8, private>, u32) -> i32
extern fn @net_send(i32, ptr<u8, private>, u32) -> u32
extern fn @net_accept() -> i32
extern fn @net_close(i32) -> unit
fn @serve(%c: i32) -> unit {
^entry(%c: i32):
    %r = stack.alloc [i32; 4]
    %z = const u32 0
    %p = elem.addr %r, %z
    %four = const u32 4
    %never = const u64 0
    %n = call_extern @net_wait(%p, %four, %never)
    call_extern @net_close(%c)
    ret
}
entry
fn @main() -> unit {
^entry:
    %c = call_extern @net_accept()
    %none = const i32 -1
    %e = eq %c, %none
    cond_br %e, ^ok, ^bad
^ok:
    ret
^bad:
    trap
}";

/// `ir::prune` removes `@serve` and the externs only it calls, but the runtime's mode
/// follows the declarations (spec/ir-v0.md §8.1: prune never changes observable behaviour),
/// so this stays an async-mode program.
#[test]
fn prune_keeps_the_async_mode_of_the_declared_externs() {
    let m = parse(ASYNC_DECLARED_ACCEPT_ONLY).unwrap();
    onuri_interp::check::check(&m).unwrap();
    let p = onuri_interp::ir::prune(&m, &[]).unwrap();
    assert_eq!(p.externs.len(), 1);
    assert!(p.func("@serve").is_none());
    // Lowering the pruned module as written would pick the blocking mode: a different image.
    assert_ne!(lower(&m).unwrap(), lower(&p).unwrap());
    // Async mode on blocking-only declarations is still rejected with `net_recv`.
    let mixed = ASYNC_DECLARED_ACCEPT_ONLY.replace(
        "extern fn @net_close(i32) -> unit",
        "extern fn @net_close(i32) -> unit\nextern fn @net_recv(i32, ptr<u8, private>, u32) -> u32",
    );
    let e = lower(&parse(&mixed).unwrap()).unwrap_err();
    assert!(e.contains("cannot be used with the async"), "{e}");
}

/// The same natively: with no client, async `net_accept` gives -1 at once and the program
/// exits 0; the blocking mode would wait for a connection forever.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_async_mode_survives_prune() {
    use std::net::TcpListener;
    use std::process::Command;
    let m = parse(ASYNC_DECLARED_ACCEPT_ONLY).unwrap();
    let path = std::env::temp_dir().join(format!("cg-x64-async-pruned-{}", std::process::id()));
    write_exe(&path, &lower(&m).unwrap());
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut child = spawn(Command::new(&path).arg(port.to_string()));
    let st = wait_timeout(&mut child, 10);
    std::fs::remove_file(&path).unwrap();
    assert_eq!(st.code(), Some(0), "{st:?}");
}

/// Real-time run of the L2 scenario at 1/5 scale in time (timeout 400 ms,
/// shutdown 800 ms by SIGTERM) with 30 connections: every connection must see
/// what it sees on the interpreter, and closes must come on time.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_server_l2_poll_matches_interpreter() {
    let sc = Scenario::l2(21, 15, 5);
    native_l2(&poll(64, 64, sc.timeout_ms), sc, "poll");
}

/// The same for the source program with `async fn` / `await` (RFC-0003 a2).
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_server_l2_async_matches_interpreter() {
    let sc = Scenario::l2(21, 15, 5);
    native_l2(&l2_async(64, 64, sc.timeout_ms), sc, "async");
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn native_l2(m: &Module, sc: Scenario, name: &str) {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    const TOL: u64 = 60;
    let mut vm = Machine::new(m, AsyncNetHost::new(sc.clone())).unwrap();
    vm.run_entry().unwrap();
    vm.host.check_criteria_1_to_4(0..=usize::MAX).unwrap();
    let interp: Vec<Vec<u8>> = vm.host.trace.iter().map(|t| t.sent.clone()).collect();

    let path = std::env::temp_dir().join(format!("cg-x64-server-l2-{name}-{}", std::process::id()));
    write_exe(&path, &lower(m).unwrap());
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut server = spawn(
        Command::new(&path)
            .arg(port.to_string())
            .stderr(Stdio::piped()),
    );
    let addr = format!("127.0.0.1:{port}");
    // Connection 0 arrives at 0 ms and doubles as the probe for the listener.
    let mut first = None;
    for _ in 0..400 {
        if let Ok(s) = TcpStream::connect(&addr) {
            first = Some(s);
            break;
        }
        assert!(server.try_wait().unwrap().is_none(), "server exited early");
        std::thread::sleep(Duration::from_millis(25));
    }
    let base = Instant::now();
    let first = first.expect("server never listened");
    let ms = move |t: Instant| t.duration_since(base).as_millis() as u64;
    let sleep_until = move |at: u64| {
        let now = ms(Instant::now());
        if at > now {
            std::thread::sleep(Duration::from_millis(at - now));
        }
    };
    let clients: Vec<_> = sc
        .conns
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let (c, addr) = (c.clone(), addr.clone());
            let s0 = if i == 0 { first.try_clone().ok() } else { None };
            std::thread::spawn(move || {
                sleep_until(c.arrive_ms);
                let mut s = s0.unwrap_or_else(|| TcpStream::connect(&addr).unwrap());
                let at = ms(Instant::now());
                s.set_nodelay(true).unwrap();
                let mut got = Vec::new();
                let mut b = [0u8; 512];
                // Some(t) once the server's close (end of stream or a reset) is seen at t ms.
                let mut closed = None;
                // Wait for each chunk's time by reading, not sleeping, so a close that comes
                // before the client's last chunk is timed when it happens, not at that write.
                'chunks: for (t, bytes) in &c.chunks {
                    loop {
                        let now = ms(Instant::now());
                        if now >= at + t {
                            break;
                        }
                        let left = Duration::from_millis(at + t - now);
                        s.set_read_timeout(Some(left)).unwrap();
                        match s.read(&mut b) {
                            Ok(0) => {
                                closed = Some(ms(Instant::now()));
                                break 'chunks;
                            }
                            Ok(n) => got.extend_from_slice(&b[..n]),
                            Err(e)
                                if matches!(
                                    e.kind(),
                                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                                ) => {}
                            Err(_) => {
                                closed = Some(ms(Instant::now()));
                                break 'chunks;
                            }
                        }
                    }
                    // The server may already have closed (a reset); then the rest is moot.
                    if s.write_all(bytes).is_err() {
                        break;
                    }
                }
                let closed = closed.unwrap_or_else(|| {
                    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
                    loop {
                        match s.read(&mut b) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => got.extend_from_slice(&b[..n]),
                        }
                    }
                    ms(Instant::now())
                });
                (at, got, closed)
            })
        })
        .collect();
    drop(first);
    sleep_until(sc.shutdown_ms);
    let shut = ms(Instant::now());
    let st = Command::new("kill")
        .args(["-TERM", &server.id().to_string()])
        .status()
        .unwrap();
    assert!(st.success());
    // SIGTERM went out somewhere in shut..=sent (starting `kill` can take a while under load).
    let sent = ms(Instant::now());
    let results: Vec<_> = clients.into_iter().map(|c| c.join().unwrap()).collect();
    let status = wait_timeout(&mut server, 20);
    let mut err = String::new();
    server
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    std::fs::remove_file(&path).unwrap();
    assert!(status.success(), "server: {status}, stderr {err:?}");

    let mut failures = Vec::new();
    for (i, (at, got, closed)) in results.iter().enumerate() {
        let c = &sc.conns[i];
        // A line that completes within TOL of shutdown races the SIGTERM: either outcome,
        // but never a partial line.
        let done = c
            .chunks
            .last()
            .filter(|(_, b)| b.ends_with(b"\n"))
            .map(|(t, _)| c.arrive_ms + t);
        if done.is_some_and(|d| d + TOL >= sc.shutdown_ms && d <= sent + TOL) {
            let line: Vec<u8> = c.chunks.iter().flat_map(|(_, b)| b.clone()).collect();
            if !got.is_empty() && got != &line {
                failures.push(format!("connection {i}: partial echo {got:?}"));
            }
            continue;
        }
        if got != &interp[i] {
            failures.push(format!(
                "connection {i}: native {:?}, interpreter {:?}",
                String::from_utf8_lossy(got),
                String::from_utf8_lossy(&interp[i])
            ));
        }
        if interp[i].is_empty() {
            // The server's accept can precede the client's own timestamp a little.
            let (want, late) = (
                (at + sc.timeout_ms).min(shut),
                (at + sc.timeout_ms).min(sent),
            );
            if *closed + 20 < want || *closed > late + TOL {
                failures.push(format!(
                    "connection {i}: closed at {closed} ms, want {want}..={late} ms (accepted at {at})"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    let echoed = results.iter().filter(|r| !r.1.is_empty()).count();
    eprintln!(
        "{name}: {} native connections match the interpreter ({echoed} echoed)",
        results.len()
    );
}

/// `net_send` on a closed connection is a protocol error: the process traps.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_send_on_a_closed_connection_traps() {
    use std::io::Read;
    use std::net::{TcpListener, TcpStream};
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, Stdio};
    use std::time::Duration;

    let src = "onuri.ir 0
extern fn @net_wait(ptr<i32, private>, u32, u64) -> u32
extern fn @net_accept() -> i32
extern fn @net_send(i32, ptr<u8, private>, u32) -> u32
extern fn @net_close(i32) -> unit
global @ready: [i32; 4] = 0
global @buf: [u8; 4] = 7
entry
fn @main() -> unit {
^entry:
    %z = const u32 0
    %four = const u32 4
    %never = const u64 18446744073709551615
    %rs = global.addr @ready
    %r = elem.addr %rs, %z
    %bs = global.addr @buf
    %b = elem.addr %bs, %z
    %n = call_extern @net_wait(%r, %four, %never)
    %c = call_extern @net_accept()
    call_extern @net_close(%c)
    %s = call_extern @net_send(%c, %b, %four)
    ret
}";
    let path = std::env::temp_dir().join(format!("cg-x64-send-closed-{}", std::process::id()));
    write_exe(&path, &lower(&parse(src).unwrap()).unwrap());
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut server = spawn(
        Command::new(&path)
            .arg(port.to_string())
            .stderr(Stdio::piped()),
    );
    let addr = format!("127.0.0.1:{port}");
    let mut conn = None;
    for _ in 0..400 {
        if let Ok(s) = TcpStream::connect(&addr) {
            conn = Some(s);
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(conn.is_some(), "server never listened");
    let status = wait_timeout(&mut server, 20);
    let mut err = String::new();
    server
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(status.signal(), Some(4), "SIGILL expected: {status}");
    assert!(err.contains("host.net protocol error"), "{err:?}");
}
