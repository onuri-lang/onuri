//! Network L1 litmus (domains/network/VALUES.md): frame parser over split streams, N1/N4 counters.

use onuri_interp::check::check;
use onuri_interp::front::Candidate;
use onuri_interp::host::{NetEvent, NetHost};
use onuri_interp::interp::{Machine, Outcome};
use onuri_interp::parse::parse;

const L1: &str = include_str!("../../litmus/network/l1-frames.oir");

/// Small deterministic generator so the corpus is the same on every run.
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

enum End {
    Clean,
    TruncatedHeader,
    TruncatedPayload,
    Oversized,
    UnknownType,
}

struct Case {
    stream: Vec<u8>,
    expected: Vec<NetEvent>,
    /// Frames whose header passed the size check (each costs one bounds check).
    checked: u64,
}

fn frame(kind: u8, payload: &[u8]) -> Vec<u8> {
    let n = payload.len() as u16;
    let mut f = vec![(n >> 8) as u8, n as u8, kind];
    f.extend_from_slice(payload);
    f
}

fn case(rng: &mut Lcg, conn: i32, frames: usize, end: End) -> Case {
    let (mut stream, mut expected, mut checked) = (Vec::new(), Vec::new(), 0);
    for _ in 0..frames {
        let len = rng.next(65) as usize; // 0..=64
        let payload: Vec<u8> = (0..len).map(|_| rng.next(256) as u8).collect();
        let kind = 1 + rng.next(2) as u8;
        stream.extend(frame(kind, &payload));
        checked += 1;
        let value = if kind == 1 {
            payload.iter().map(|&b| b as u32).sum()
        } else {
            len as u32
        };
        expected.push(NetEvent::Emit {
            conn,
            kind: kind as u32,
            value,
        });
    }
    let reject = !matches!(end, End::Clean);
    match end {
        End::Clean => {}
        End::TruncatedHeader => stream.extend(&frame(1, &[1, 2])[..1 + rng.next(2) as usize]),
        End::TruncatedPayload => {
            let f = frame(1, &[7; 20]);
            stream.extend(&f[..3 + rng.next(20) as usize]);
            checked += 1;
        }
        End::Oversized => stream.extend(frame(1, &[0; 65])),
        End::UnknownType => {
            stream.extend(frame(9, &[1, 2, 3]));
            checked += 1;
        }
    }
    if reject {
        expected.push(NetEvent::Reject { conn });
    }
    expected.push(NetEvent::Close { conn });
    Case {
        stream,
        expected,
        checked,
    }
}

/// Split a stream into chunks of 1..=max bytes, as TCP may deliver it.
fn split(rng: &mut Lcg, s: &[u8], max: u64) -> Vec<Vec<u8>> {
    let (mut out, mut i) = (Vec::new(), 0);
    while i < s.len() {
        let n = (1 + rng.next(max) as usize).min(s.len() - i);
        out.push(s[i..i + n].to_vec());
        i += n;
    }
    out
}

#[test]
fn l1_parses_500_frames_split_and_malformed_with_zero_copies() {
    let m = parse(L1).unwrap();
    let report = check(&m).unwrap();
    assert!(
        report.stack_bounds.contains(&("@main".to_string(), 67)),
        "{report:?}"
    );

    let mut rng = Lcg(42);
    let (mut conns, mut expected, mut checked, mut frames) = (Vec::new(), Vec::new(), 0, 0);
    for conn in 0..60 {
        let n = 5 + rng.next(10) as usize;
        let end = match conn % 6 {
            0 => End::TruncatedHeader,
            1 => End::TruncatedPayload,
            2 => End::Oversized,
            3 => End::UnknownType,
            _ => End::Clean,
        };
        let c = case(&mut rng, conn, n, end);
        frames += n;
        conns.push(split(&mut rng, &c.stream, 20));
        expected.extend(c.expected);
        checked += c.checked;
    }
    assert!(frames >= 500, "corpus has only {frames} valid frames");

    let mut vm = Machine::new(&m, NetHost::new(conns)).unwrap();
    assert!(matches!(vm.run_entry().unwrap(), Outcome::Returned(_)));
    assert_eq!(vm.host.log, expected);
    assert_eq!(
        vm.stats.byte_copies, 0,
        "N1: payloads must be read in place"
    );
    assert_eq!(vm.stats.heap_ops, 0, "N3");
    assert_eq!(vm.stats.bounds_checks, checked, "N4: one check per frame");
}

#[test]
fn copying_the_payload_is_counted() {
    // A handler that copies the payload out first must show up in the copy counter (N1).
    let src = L1
        .replace(
            "    %buf = stack.alloc [u8; 67]",
            "    %buf = stack.alloc [u8; 67]\n    %tmp = stack.alloc [u8; 67]",
        )
        .replace(
        "    %s = call @sum(%buf, %three, %len)",
        "    %dst = elem.addr %tmp, %three\n    %src = elem.addr %buf, %three\n    copy.bytes %dst, %src, %len\n    %s = call @sum(%tmp, %three, %len)",
    );
    let m = parse(&src).unwrap();
    let conns = vec![vec![frame(1, &[1, 2, 3, 4])]];
    let mut vm = Machine::new(&m, NetHost::new(conns)).unwrap();
    vm.run_entry().unwrap();
    assert_eq!(vm.stats.byte_copies, 4);
    assert_eq!(
        vm.host.log[0],
        NetEvent::Emit {
            conn: 0,
            kind: 1,
            value: 10
        }
    );
}

#[test]
fn reading_past_the_buffer_is_caught() {
    // Memory safety: drop the size check and an oversized frame overruns the 67-byte buffer.
    let src = L1
        .replace("    cond_br %big, ^reject, ^body", "    br ^body")
        .replace("    bounds.check %end, %cap\n", "");
    let m = parse(&src).unwrap();
    let conns = vec![vec![frame(1, &[0; 65])]];
    let mut vm = Machine::new(&m, NetHost::new(conns)).unwrap();
    let d = vm.run_entry().unwrap_err();
    assert!(d.msg.contains("out-of-bounds"), "{d:?}");
}

#[test]
fn l1_in_surface_syntax_matches_the_ir_version() {
    // Same corpus as the IR test, compiled from the plain source and the candidate B source.
    l1_source_matches_ir(include_str!("../../litmus/network/l1-frames.onu"));
    l1_source_matches_ir(include_str!("../../litmus/network/l1-frames.b.onu"));
    l1_source_matches_ir_as(
        include_str!("../../litmus/network/l1-frames.a.onu"),
        Candidate::A,
    );
}

fn l1_source_matches_ir(file: &str) {
    l1_source_matches_ir_as(file, Candidate::B);
}

fn l1_source_matches_ir_as(file: &str, cand: Candidate) {
    let src = onuri_interp::front::compile_with(file, cand).unwrap();
    check(&src).unwrap();
    let hand = parse(L1).unwrap();
    let corpus = |seed| {
        let mut rng = Lcg(seed);
        (0..30)
            .map(|conn| {
                let end = match conn % 6 {
                    0 => End::TruncatedHeader,
                    1 => End::TruncatedPayload,
                    2 => End::Oversized,
                    3 => End::UnknownType,
                    _ => End::Clean,
                };
                let n = 3 + rng.next(5) as usize;
                let c = case(&mut rng, conn, n, end);
                split(&mut rng, &c.stream, 9)
            })
            .collect::<Vec<_>>()
    };
    let run = |m| {
        let mut vm = Machine::new(m, NetHost::new(corpus(7))).unwrap();
        vm.run_entry().unwrap();
        assert_eq!(vm.stats.byte_copies, 0);
        assert_eq!(vm.stats.heap_ops, 0);
        vm.host.log.clone()
    };
    assert_eq!(run(&src), run(&hand));
}
