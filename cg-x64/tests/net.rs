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
