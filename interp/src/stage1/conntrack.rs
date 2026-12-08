//! Stage-1 task `conntrack`: a connection-tracking state machine over several live connections
//! (opens, sends and closes checked in order), with a connection limit, eviction, idle timeouts
//! and a violation limit.

use crate::bench::{Task, Trace, build};
use crate::pilot::Lcg;

pub static TASK: Task = Task {
    name: "conntrack",
    text: include_str!("../../../pilot/tasks/conntrack.md"),
    cases,
    expected,
    trace: Some(trace),
    no_heap: false,
    contract: None,
};

const CLOSED: u32 = 0;
const SYN_RCVD: u32 = 1;
const ESTABLISHED: u32 = 2;
const CLOSE_WAIT: u32 = 3;

fn cases(hidden: bool) -> Vec<Vec<u32>> {
    build(
        "conntrack",
        hidden,
        [
            vec![1, 1, 0, 2, 1, 0, 3, 1, 5, 3, 1, 7, 4, 1, 0, 5, 1, 0],
            vec![1, 2, 0, 3, 2, 9, 7, 0, 0, 7, 0, 0, 6, 2, 0, 9, 0, 0],
        ],
        || {
            vec![
                // Empty input.
                vec![],
                // Five SYNs: the fifth evicts the oldest SYN_RCVD connection (id 0).
                vec![
                    1, 0, 0, 1, 1, 0, 2, 1, 0, 1, 2, 0, 1, 3, 0, 1, 4, 0, 3, 0, 5, 2, 4, 0,
                ],
                // Four established connections: a fifth SYN is refused.
                vec![
                    1, 0, 0, 2, 0, 0, 1, 1, 0, 2, 1, 0, 1, 2, 0, 2, 2, 0, 1, 3, 0, 2, 3, 0, 1, 5,
                    0, 3, 5, 1, 4, 3, 0, 5, 3, 0, 1, 5, 0, 2, 5, 0,
                ],
                // Three invalid events reset a connection; a closed connection never counts.
                vec![
                    1, 6, 0, 1, 6, 0, 5, 6, 0, 3, 6, 4, 6, 6, 0, 5, 6, 0, 2, 6, 0, 3, 6, 1, 4, 6,
                    0, 3, 6, 2, 2, 6, 0, 5, 7, 0, 6, 7, 0, 2, 7, 0,
                ],
                // Timeouts: SYN_RCVD after 2 ticks; CLOSE_WAIT sends its total first.
                vec![
                    1, 0, 0, 1, 1, 0, 2, 1, 0, 3, 1, 40, 4, 1, 0, 1, 2, 0, 2, 2, 0, 7, 9, 9, 3, 2,
                    3, 7, 0, 0, 7, 8, 5, 3, 2, 8, 7, 0, 0, 7, 0, 0, 7, 0, 0, 7, 0, 0,
                ],
                // Bad events, then shutdown with every state open.
                vec![
                    0, 1, 0, 8, 1, 0, 1, 8, 0, 3, 9, 0, 1, 0, 0, 1, 1, 0, 2, 1, 0, 1, 2, 0, 2, 2,
                    0, 3, 2, 999, 3, 2, 998, 4, 2, 0, 3, 2, 1, 1, 7, 0,
                ],
                // Reuse of an id after close, eviction picks the oldest by open time not id.
                vec![
                    1, 5, 0, 1, 2, 0, 1, 7, 0, 1, 4, 0, 6, 5, 0, 1, 5, 0, 2, 2, 0, 1, 0, 0, 1, 1,
                    0, 7, 0, 0, 3, 2, 11, 3, 2, 12, 4, 2, 0, 5, 2, 0, 1, 2, 0,
                ],
            ]
        },
        seeded,
    )
}

fn seeded(rng: &mut Lcg) -> Vec<u32> {
    let n = 20 + rng.next(41);
    let mut v = Vec::new();
    for _ in 0..n {
        let kind = match rng.next(100) {
            0..=24 => 1,
            25..=41 => 2,
            42..=61 => 3,
            62..=71 => 4,
            72..=80 => 5,
            81..=85 => 6,
            86..=96 => 7,
            97 => 0,
            _ => 8,
        };
        let id = if rng.next(20) == 0 {
            8 + rng.next(2)
        } else {
            rng.next(6)
        };
        let arg = if kind == 3 {
            rng.next(1000)
        } else {
            rng.next(3)
        };
        v.extend([kind, id, arg]);
    }
    v
}

struct Conns {
    state: [u32; 8],
    total: [u32; 8],
    idle: [u32; 8],
    bad: [u32; 8],
    born: [u32; 8],
    stamp: u32,
    t: Trace,
}

impl Conns {
    fn open_count(&self) -> usize {
        self.state.iter().filter(|&&s| s != CLOSED).count()
    }
    fn close(&mut self, id: usize, send_total: bool) {
        if send_total && self.state[id] == CLOSE_WAIT {
            self.t.push(("send", self.total[id]));
        }
        self.t.push(("close", id as u32));
        self.state[id] = CLOSED;
    }
}

fn trace(input: &[u32]) -> Trace {
    let mut c = Conns {
        state: [CLOSED; 8],
        total: [0; 8],
        idle: [0; 8],
        bad: [0; 8],
        born: [0; 8],
        stamp: 0,
        t: Vec::new(),
    };
    let (mut opened, mut timeouts, mut evicted, mut violations) = (0, 0, 0, 0);
    for ev in input.chunks(3) {
        let (kind, id, arg) = (ev[0], ev[1] as usize, ev[2]);
        if kind == 7 {
            let mut closed = 0;
            for i in 0..8 {
                if c.state[i] == CLOSED {
                    continue;
                }
                c.idle[i] += 1;
                let limit = if c.state[i] == SYN_RCVD { 2 } else { 3 };
                if c.idle[i] >= limit {
                    c.close(i, true);
                    timeouts += 1;
                    closed += 1;
                }
            }
            c.t.push(("out", closed));
            continue;
        }
        if !(1..=6).contains(&kind) || id >= 8 {
            c.t.push(("out", 4));
            continue;
        }
        let st = c.state[id];
        if st != CLOSED {
            c.idle[id] = 0;
        }
        let status = match (kind, st) {
            (1, CLOSED) => {
                let mut refused = false;
                if c.open_count() == 4 {
                    let victim = (0..8)
                        .filter(|&i| c.state[i] == SYN_RCVD)
                        .min_by_key(|&i| c.born[i]);
                    match victim {
                        Some(v) => {
                            c.close(v, false);
                            evicted += 1;
                        }
                        None => refused = true,
                    }
                }
                if refused {
                    2
                } else {
                    c.t.push(("open", id as u32));
                    c.state[id] = SYN_RCVD;
                    c.total[id] = 0;
                    c.idle[id] = 0;
                    c.bad[id] = 0;
                    c.born[id] = c.stamp;
                    c.stamp += 1;
                    opened += 1;
                    0
                }
            }
            (2, SYN_RCVD) => {
                c.state[id] = ESTABLISHED;
                0
            }
            (3, ESTABLISHED) => {
                c.t.push(("send", arg));
                c.total[id] = c.total[id].wrapping_add(arg);
                0
            }
            (4, ESTABLISHED) => {
                c.state[id] = CLOSE_WAIT;
                0
            }
            (5, CLOSE_WAIT) => {
                c.close(id, true);
                0
            }
            (6, s) if s != CLOSED => {
                c.close(id, false);
                0
            }
            (_, CLOSED) => 1,
            _ => {
                c.bad[id] += 1;
                if c.bad[id] == 3 {
                    c.close(id, false);
                    violations += 1;
                    3
                } else {
                    1
                }
            }
        };
        c.t.push(("out", status));
    }
    for i in 0..8 {
        if c.state[i] != CLOSED {
            c.close(i, true);
        }
    }
    for v in [opened, timeouts, evicted, violations] {
        c.t.push(("out", v));
    }
    c.t
}

fn expected(input: &[u32]) -> Vec<u32> {
    trace(input)
        .into_iter()
        .filter(|e| e.0 == "out")
        .map(|e| e.1)
        .collect()
}

/// Whether a case is within the limits the task text states (and the runtimes' 256-entry
/// trace).
pub fn within(c: &[u32]) -> bool {
    c.len().is_multiple_of(3)
        && c.len() <= 180
        && c.chunks(3).all(|e| e[0] < 10 && e[1] < 10 && e[2] < 1000)
        && trace(c).len() <= 256
}

/// Plausible mistakes in the Onuri reference (`from`, `to`); each must fail the grader.
pub const MUTATIONS: &[(&str, &str)] = &[
    // Timeout limit for SYN_RCVD equal to the others.
    ("var limit = 2u32;", "var limit = 3u32;"),
    // Evicting the youngest SYN_RCVD connection instead of the oldest.
    ("born[i] < best_born", "born[i] > best_born"),
    // Not sending the total of a CLOSE_WAIT connection closed at shutdown or timeout.
    ("if send_total && t.state[id] == 3 {", "if false {"),
    // Invalid events on a connection do not reset its idle count.
    ("t.idle[id] = 0; // any event", "// any event"),
    // The violation limit off by one.
    ("if t.bad[id] == 3 {", "if t.bad[id] == 2 {"),
];
