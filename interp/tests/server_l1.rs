//! Server L1 litmus (domains/server/VALUES.md), stage 0: HTTP request handler on host.net,
//! compiled from surface syntax for candidates A, B and C, checked against a Rust reference.

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::{NetEvent, NetHost};
use onuri_interp::interp::Machine;

struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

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

fn request(rng: &mut Lcg) -> Vec<u8> {
    let id = rng.next(1_000_000_000);
    let headers = ["Host: x\r\n", "Accept: */*\r\n", "User-Agent: t\r\n", ""];
    let h = headers[rng.next(4) as usize];
    let good = format!("GET /user/{id} HTTP/1.1\r\n{h}\r\n");
    match rng.next(10) {
        0 => format!("POST /user/{id} HTTP/1.1\r\n\r\n"),
        1 => format!("GET /users/{id} HTTP/1.1\r\n\r\n"),
        2 => "GET /user/ HTTP/1.1\r\n\r\n".to_string(),
        3 => format!("GET /user/{id}x HTTP/1.1\r\n\r\n"),
        4 => format!("GET /user/{id} HTTP/2\r\n\r\n"),
        5 => good[..good.len() - 2].to_string(), // never completes the header block
        6 => format!(
            "GET /user/{id} HTTP/1.0\r\n{}\r\n",
            "X: y\r\n".repeat(rng.next(120) as usize)
        ), // may exceed 512
        7 => "GET /user/12345678901 HTTP/1.1\r\n\r\n".to_string(), // too many digits
        _ => good,
    }
    .into_bytes()
}

fn split(rng: &mut Lcg, s: &[u8]) -> Vec<Vec<u8>> {
    let (mut out, mut i) = (Vec::new(), 0);
    while i < s.len() {
        let n = (1 + rng.next(40) as usize).min(s.len() - i);
        out.push(s[i..i + n].to_vec());
        i += n;
    }
    out
}

fn run(file: &str, cand: Candidate) {
    let m = compile_with(file, cand).unwrap();
    check(&m).unwrap();
    let mut rng = Lcg(2026);
    let mut reqs: Vec<Vec<u8>> = (0..200).map(|_| request(&mut rng)).collect();
    // Fixed edge cases: header block ending at 511, 512 and 513 bytes, and a leading-zero id.
    for total in [511, 512, 513] {
        let head = b"GET /user/42 HTTP/1.1\r\nX: ".to_vec();
        let pad = total - head.len() - 4;
        reqs.push([head, vec![b'a'; pad], b"\r\n\r\n".to_vec()].concat());
    }
    reqs.push(b"GET /user/000000007 HTTP/1.0\r\n\r\n".to_vec());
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
    let conns = reqs.iter().map(|r| split(&mut rng, r)).collect();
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
