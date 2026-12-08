//! Stage-1 task `hdlc`: an HDLC-like frame decoder (flags, byte stuffing, CRC-16, per-station
//! connection state and sequence numbers).

use crate::bench::{Task, build};
use crate::pilot::Lcg;

pub static TASK: Task = Task {
    name: "hdlc",
    text: include_str!("../../../pilot/tasks/hdlc.md"),
    cases,
    expected: hdlc,
    trace: None,
    no_heap: false,
    contract: None,
};

const FLAG: u32 = 0x7E;
const ESC: u32 = 0x7D;

/// CRC-16/CCITT-FALSE: poly 0x1021, init 0xFFFF, MSB first, no final xor.
fn crc(bytes: &[u32]) -> u32 {
    let mut c = 0xFFFFu32;
    for &b in bytes {
        c ^= b << 8;
        for _ in 0..8 {
            c = if c & 0x8000 != 0 {
                ((c << 1) ^ 0x1021) & 0xFFFF
            } else {
                (c << 1) & 0xFFFF
            };
        }
    }
    c
}

/// Stuff `content` (escape flags and escapes).
fn stuff(content: &[u32]) -> Vec<u32> {
    let mut out = Vec::new();
    for &b in content {
        if b == FLAG || b == ESC {
            out.extend([ESC, b ^ 0x20]);
        } else {
            out.push(b);
        }
    }
    out
}

/// One frame on the wire: addr, ctrl, payload and a correct FCS, stuffed, then a closing flag.
fn frame(addr: u32, ctrl: u32, payload: &[u32]) -> Vec<u32> {
    let mut c = vec![addr, ctrl];
    c.extend(payload);
    let f = crc(&c);
    c.extend([f >> 8, f & 0xFF]);
    let mut w = stuff(&c);
    w.push(FLAG);
    w
}

fn cat(parts: &[Vec<u32>]) -> Vec<u32> {
    let mut v = vec![FLAG];
    for p in parts {
        v.extend(p);
    }
    v
}

fn cases(hidden: bool) -> Vec<Vec<u32>> {
    build(
        "hdlc",
        hidden,
        [
            cat(&[frame(1, 0x3F, &[]), frame(1, 0x00, &[65, 66])]),
            vec![9, FLAG, 1, 2, 3, FLAG, FLAG, 2, 0x10, 5, 6, FLAG, 7],
        ],
        || {
            let mut bad_fcs = frame(2, 0x3F, &[]);
            bad_fcs[2] ^= 1;
            let long: Vec<u32> = (0..29).collect();
            vec![
                vec![],
                vec![1, 2, 3],
                vec![FLAG, FLAG, FLAG],
                // Stuffed payload bytes, in and out of sequence, RR, DISC, reconnect.
                cat(&[
                    frame(3, 0x2F, &[]),
                    frame(3, 0x00, &[FLAG, ESC, 0x20, 0x5E]),
                    frame(3, 0x04, &[1]),
                    frame(3, 0x02, &[200, 201, 202]),
                    frame(3, 0x21, &[]),
                    frame(3, 0x53, &[]),
                    frame(3, 0x00, &[5]),
                    frame(3, 0x3F, &[]),
                    frame(3, 0x02, &[5]),
                    frame(3, 0x00, &[5]),
                ]),
                // Not connected, unknown address, unknown command, S/U frames with payload.
                cat(&[
                    frame(4, 0x00, &[1]),
                    frame(4, 0x01, &[]),
                    frame(4, 0x43, &[]),
                    frame(8, 0x3F, &[]),
                    frame(255, 0x00, &[]),
                    frame(4, 0x3F, &[9]),
                    frame(4, 0x63, &[]),
                    frame(4, 0x3F, &[]),
                    frame(4, 0x11, &[3]),
                    frame(4, 0x8E, &[]),
                ]),
                // Bad escape, too short, bad FCS, too long, exactly 32 bytes, escape at the end.
                [
                    vec![FLAG, 1, ESC, FLAG, ESC, FLAG, 1, 0x3F, FLAG],
                    bad_fcs,
                    frame(0, 0x3F, &[]),
                    frame(0, 0x00, &long),
                    frame(0, 0x00, &long[..28]),
                    vec![ESC, FLAG, 0x3F, 1, ESC],
                ]
                .concat(),
                // All eight sequence numbers and the wrap back to 0.
                cat(&[
                    vec![FLAG],
                    frame(7, 0x3F, &[]),
                    frame(7, 0x00, &[]),
                    frame(7, 0x02, &[1]),
                    frame(7, 0x04, &[2]),
                    frame(7, 0x06, &[3]),
                    frame(7, 0x08, &[4]),
                    frame(7, 0x0A, &[5]),
                    frame(7, 0x0C, &[6]),
                    frame(7, 0x0E, &[7]),
                    frame(7, 0xF0, &[8]),
                    frame(7, 0x3F, &[]),
                    frame(7, 0x02, &[]),
                ]),
            ]
        },
        seeded,
    )
}

fn seeded(rng: &mut Lcg) -> Vec<u32> {
    let mut v: Vec<u32> = (0..rng.next(4)).map(|_| rng.next(0x7E)).collect();
    v.push(FLAG);
    let mut exp = [0u32; 9];
    for a in 0..4 {
        if rng.next(3) != 0 {
            v.extend(frame(a, 0x2F, &[]));
        }
    }
    loop {
        let addr = if rng.next(12) == 0 { 8 } else { rng.next(4) };
        let plen = rng.next(7);
        let payload: Vec<u32> = (0..plen)
            .map(|_| match rng.next(6) {
                0 => FLAG,
                1 => ESC,
                _ => rng.next(256),
            })
            .collect();
        let k = rng.next(100);
        let mut f = if k < 40 {
            let ns = if rng.next(4) == 0 {
                rng.next(8)
            } else {
                exp[addr as usize]
            };
            exp[addr as usize] = (ns + 1) % 8;
            frame(
                addr,
                ns << 1 | rng.next(8) << 5 | rng.next(2) << 4,
                &payload,
            )
        } else if k < 60 {
            exp[addr as usize] = 0;
            frame(addr, 0x2F | rng.next(2) << 4, &[])
        } else if k < 68 {
            frame(addr, 0x43 | rng.next(2) << 4, &[])
        } else if k < 78 {
            frame(addr, 0x01 | rng.next(8) << 5 | rng.next(4) << 2, &[])
        } else if k < 82 {
            frame(addr, [0x63, 0x0F, 0x87][rng.next(3) as usize], &[])
        } else if k < 88 {
            let mut f: Vec<u32> = (0..rng.next(4)).map(|_| rng.next(0x7D)).collect();
            f.push(FLAG);
            f
        } else if k < 94 {
            let mut f = frame(addr, rng.next(4) << 1, &payload);
            let at = rng.next(f.len() as u32 - 1) as usize;
            f[at] = (f[at] + 1 + rng.next(30)) % 0x7D;
            f
        } else if k < 97 {
            vec![rng.next(0x7D), ESC, FLAG]
        } else {
            frame(
                addr,
                0,
                &(0..31).map(|_| rng.next(0x7D)).collect::<Vec<_>>(),
            )
        };
        if v.len() + f.len() > 196 {
            break;
        }
        v.append(&mut f);
    }
    if rng.next(3) == 0 {
        v.extend((0..1 + rng.next(3)).map(|_| [1, 2, ESC][rng.next(3) as usize]));
    }
    v
}

#[derive(Clone, Copy, Default)]
struct Station {
    connected: bool,
    expected: u32,
    bytes: u32,
}

fn process(f: &[u32], bad_escape: bool, st: &mut [Station; 8], delivered: &mut u32) -> Vec<u32> {
    let n = f.len();
    if bad_escape {
        return vec![2];
    }
    if n > 32 {
        return vec![4];
    }
    if n < 4 {
        return vec![1];
    }
    let c = crc(&f[..n - 2]);
    if c != (f[n - 2] << 8 | f[n - 1]) {
        return vec![3, c];
    }
    let (addr, ctrl, payload) = (f[0], f[1], &f[2..n - 2]);
    if addr >= 8 {
        return vec![6];
    }
    let s = &mut st[addr as usize];
    if ctrl & 1 == 0 {
        if !s.connected {
            return vec![7];
        }
        let ns = (ctrl >> 1) & 7;
        if ns != s.expected {
            return vec![5, s.expected];
        }
        s.expected = (s.expected + 1) % 8;
        s.bytes += payload.len() as u32;
        *delivered += 1;
        return vec![0, addr, payload.len() as u32, payload.iter().sum()];
    }
    if !payload.is_empty() {
        return vec![8];
    }
    if ctrl & 3 == 1 {
        if !s.connected {
            return vec![7];
        }
        return vec![0, addr, s.expected];
    }
    match ctrl & 0xEF {
        0x2F => {
            *s = Station {
                connected: true,
                expected: 0,
                bytes: 0,
            };
            vec![0, addr]
        }
        0x43 if !s.connected => vec![7],
        0x43 => {
            s.connected = false;
            vec![0, addr, s.bytes]
        }
        _ => vec![8],
    }
}

fn hdlc(input: &[u32]) -> Vec<u32> {
    let mut st = [Station::default(); 8];
    let (mut out, mut delivered) = (Vec::new(), 0);
    let (mut started, mut esc) = (false, false);
    let mut buf = Vec::new();
    for &b in input {
        if !started {
            started = b == FLAG;
        } else if b == FLAG {
            if esc || !buf.is_empty() {
                out.extend(process(&buf, esc, &mut st, &mut delivered));
            }
            buf.clear();
            esc = false;
        } else if esc {
            buf.push(b ^ 0x20);
            esc = false;
        } else if b == ESC {
            esc = true;
        } else {
            buf.push(b);
        }
    }
    out.push(delivered);
    out.push((esc || !buf.is_empty()) as u32);
    for (a, s) in st.iter().enumerate() {
        if s.connected {
            out.extend([a as u32, s.bytes]);
        }
    }
    out
}

/// Whether a case is within the limits the task text states.
pub fn within(c: &[u32]) -> bool {
    c.len() <= 200 && c.iter().all(|&b| b < 256)
}

/// Plausible mistakes in the Onuri reference (`from`, `to`); each must fail the grader.
pub const MUTATIONS: &[(&str, &str)] = &[
    // Polynomial typo.
    ("^ 0x1021", "^ 0x8408"),
    // Unescaping without the XOR.
    ("buf[n] = b ^ 0x20u32;", "buf[n] = b;"),
    // Sequence numbers that do not wrap at 8.
    (
        "st.expected[addr] = (st.expected[addr] + 1) % 8;",
        "st.expected[addr] = st.expected[addr] + 1;",
    ),
    // The P/F bit not ignored in U-frames.
    ("let u = ctrl & 0xEF;", "let u = ctrl;"),
    // S- and U-frames with a payload accepted.
    ("if n > 4 {", "if n > 40 {"),
];

#[cfg(test)]
mod tests {
    #[test]
    fn crc_check_value() {
        let s: Vec<u32> = b"123456789".iter().map(|&b| b as u32).collect();
        assert_eq!(super::crc(&s), 0x29B1);
    }
}
