//! Server L1 litmus (domains/server/VALUES.md), stage 0: HTTP request handler on host.net,
//! compiled from surface syntax for candidates A, B and C, checked against a Rust reference.

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::{NetEvent, NetHost};
use onuri_interp::interp::Machine;

#[path = "../../litmus/server/l1_corpus.rs"]
mod corpus;

/// The intended behavior, written independently of the Onuri program.
fn reference(req: &[u8]) -> (u32, u32) {
    let buf = &req[..req.len().min(512)];
    let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4) else {
        return (400, 0);
    };
    let head = &buf[..end];
    if !head.starts_with(b"GET ") {
        return (405, 0);
    }
    if !head[4..].starts_with(b"/user/") {
        return (404, 0);
    }
    let digits = head[10..]
        .iter()
        .take(9)
        .take_while(|b| b.is_ascii_digit())
        .count();
    let rest = &head[10 + digits..];
    if digits == 0 || !(rest.starts_with(b" HTTP/1.1\r\n") || rest.starts_with(b" HTTP/1.0\r\n")) {
        return (400, 0);
    }
    let id = std::str::from_utf8(&head[10..10 + digits])
        .unwrap()
        .parse()
        .unwrap();
    (200, id)
}

fn run(file: &str, cand: Candidate) {
    let m = compile_with(file, cand).unwrap();
    check(&m).unwrap();
    let (reqs, conns) = corpus::corpus();
    let expected: Vec<NetEvent> = reqs
        .iter()
        .enumerate()
        .flat_map(|(c, r)| {
            let (status, id) = reference(r);
            let conn = c as i32;
            [
                NetEvent::Emit {
                    conn,
                    kind: status,
                    value: id,
                },
                NetEvent::Close { conn },
            ]
        })
        .collect();
    let kinds: std::collections::HashSet<u32> = reqs.iter().map(|r| reference(r).0).collect();
    assert_eq!(kinds.len(), 4, "corpus covers 200, 400, 404 and 405");
    let mut vm = Machine::new(&m, NetHost::new(conns)).unwrap();
    vm.run_entry().unwrap();
    assert_eq!(vm.host.log, expected);
    assert_eq!(vm.stats.heap_ops, 0);
    assert_eq!(vm.stats.byte_copies, 0);
}

#[test]
fn l1_candidate_b() {
    run(
        include_str!("../../litmus/server/l1-http.b.onu"),
        Candidate::B,
    );
}

#[test]
fn l1_candidate_a() {
    run(
        include_str!("../../litmus/server/l1-http.a.onu"),
        Candidate::A,
    );
}

#[test]
fn l1_candidate_c_runs_the_b_program() {
    run(
        include_str!("../../litmus/server/l1-http.b.onu"),
        Candidate::C,
    );
}
