//! Stage-2 maintenance task `router` (ADR-0010 decision 5): a packet router with a
//! longest-prefix-match table, TTL and checksum handling, a neighbour cache with timeouts and
//! per-interface counters. The change request fixes the classification of the router's own
//! addresses (a packet for another interface's address was routed, its TTL decremented) and
//! adds an ordered ACL checked after the checksum and before everything else.
//!
//! [`START`] is the starting program's behaviour (`pilot/maintenance/router/`), [`TASK`] the
//! changed one (`pilot/reference/router/`). Both come from one short model with a flag.

use crate::bench::Task;
use crate::pilot::Lcg;

pub static TASK: Task = Task {
    name: "router",
    text: include_str!("../../../pilot/tasks/router.md"),
    cases,
    expected,
    trace: None,
    no_heap: false,
    contract: None,
};

/// The starting program: the local-address bug, and no ACL (opcode 12 is unknown).
pub static START: Task = Task {
    name: "router.start",
    text: include_str!("../../../pilot/tasks/router.md"),
    cases,
    expected: expected_start,
    trace: None,
    no_heap: false,
    contract: None,
};

/// The most input words a case has (the text's limit).
pub const MAX_INPUT: usize = 200;

const BROADCAST: u32 = u32::MAX;
const LIFETIME: u32 = 30;

#[derive(Clone, Copy, Default)]
struct Iface {
    addr: u32,
    mtu: u32,
    up: bool,
    /// rx, tx, local, bad checksum, dropped.
    n: [u32; 5],
}

fn mask(len: u32) -> u32 {
    if len == 0 { 0 } else { u32::MAX << (32 - len) }
}

/// The header checksum of the text.
pub fn checksum(src: u32, dst: u32, ttl: u32, len: u32) -> u32 {
    !src.wrapping_add(dst).wrapping_add((ttl << 16) | len)
}

fn arity(op: u32, fixed: bool) -> Option<usize> {
    Some(match op {
        1 | 4 => [3, 2][(op == 4) as usize],
        2 | 6 | 8 | 9 => 1,
        3 => 4,
        5 => 2,
        7 => 6,
        10 | 11 => 0,
        12 if fixed => 5,
        _ => return None,
    })
}

fn run(input: &[u32], fixed: bool) -> Vec<u32> {
    let mut ifs = [Iface::default(); 5];
    // (prefix, len, interface, gateway), (address, mac, expires), (permit, src, sl, dst, dl).
    let mut routes: Vec<[u32; 4]> = Vec::new();
    let mut neigh: Vec<[u32; 3]> = Vec::new();
    let mut acl: Vec<[u32; 5]> = Vec::new();
    let mut now = 0u32;
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < input.len() {
        let op = input[pos];
        let Some(n) = arity(op, fixed) else {
            out.push(8);
            break;
        };
        if pos + 1 + n > input.len() {
            out.push(7);
            break;
        }
        let a = &input[pos + 1..pos + 1 + n];
        pos += 1 + n;
        neigh.retain(|e| now < e[2]);
        let bad_if = |i: u32| !(1..=4).contains(&i);
        let lookup = |ifs: &[Iface; 5], dst: u32| {
            routes
                .iter()
                .filter(|r| ifs[r[2] as usize].up && dst & mask(r[1]) == r[0])
                .max_by_key(|r| r[1])
                .copied()
        };
        let prefix_ok = |p: u32, l: u32| l <= 32 && p & !mask(l) == 0;
        match op {
            1 => {
                let (i, addr, mtu) = (a[0], a[1], a[2]);
                if bad_if(i) {
                    out.push(1);
                } else if addr == 0 || addr == BROADCAST || !(68..=65535).contains(&mtu) {
                    out.push(3);
                } else if (1..5).any(|j| j != i as usize && ifs[j].addr == addr) {
                    out.push(4);
                } else {
                    let f = &mut ifs[i as usize];
                    (f.addr, f.mtu, f.up) = (addr, mtu, true);
                    out.push(0);
                }
            }
            2 => out.push(if bad_if(a[0]) {
                1
            } else if !ifs[a[0] as usize].up {
                2
            } else {
                ifs[a[0] as usize].up = false;
                0
            }),
            3 => out.push(if !prefix_ok(a[0], a[1]) {
                3
            } else if bad_if(a[2]) {
                1
            } else if routes.iter().any(|r| r[0] == a[0] && r[1] == a[1]) {
                4
            } else if routes.len() == 8 {
                6
            } else {
                routes.push([a[0], a[1], a[2], a[3]]);
                0
            }),
            4 => out.push(if a[1] > 32 {
                3
            } else if let Some(k) = routes.iter().position(|r| r[0] == a[0] && r[1] == a[1]) {
                routes.remove(k);
                0
            } else {
                5
            }),
            5 => out.push(if a[0] == 0 || a[1] == 0 {
                3
            } else {
                neigh.retain(|e| e[0] != a[0]);
                if neigh.len() == 4 {
                    let k = (0..4).min_by_key(|&k| (neigh[k][2], neigh[k][0])).unwrap();
                    neigh.remove(k);
                }
                neigh.push([a[0], a[1], now + LIFETIME]);
                0
            }),
            6 => out.push(if a[0] > 1000 {
                3
            } else {
                now += a[0];
                0
            }),
            7 => {
                let (i, src, dst, ttl, len, chk) = (a[0], a[1], a[2], a[3], a[4], a[5]);
                if bad_if(i) {
                    out.push(1);
                    continue;
                }
                if !ifs[i as usize].up {
                    out.push(2);
                    continue;
                }
                if ttl > 255 || len > 65535 {
                    out.push(3);
                    continue;
                }
                let first = |rule: &&[u32; 5]| {
                    src & mask(rule[2]) == rule[1] && dst & mask(rule[4]) == rule[3]
                };
                let denied = fixed && acl.iter().find(first).is_some_and(|r| r[0] == 0);
                let local = dst == BROADCAST
                    || if fixed {
                        (1..5).any(|j| ifs[j].up && ifs[j].addr == dst)
                    } else {
                        ifs[i as usize].addr == dst
                    };
                let route = lookup(&ifs, dst);
                let hop = route.map(|r| if r[3] != 0 { r[3] } else { dst });
                let mac = neigh.iter().find(|e| Some(e[0]) == hop).map(|e| e[1]);
                // (verdict, counter of the incoming interface)
                let (v, c) = match (route, mac) {
                    _ if checksum(src, dst, ttl, len) != chk => (11, 3),
                    _ if denied => (16, 4),
                    _ if local => (10, 2),
                    _ if ttl <= 1 => (12, 4),
                    (None, _) => (13, 4),
                    (Some(r), _) if len > ifs[r[2] as usize].mtu => (15, 4),
                    (Some(_), None) => (14, 4),
                    (Some(r), Some(m)) => {
                        ifs[r[2] as usize].n[1] += 1;
                        out.extend([0, r[2], m, ttl - 1]);
                        out.push(checksum(src, dst, ttl - 1, len));
                        (0, 0)
                    }
                };
                ifs[i as usize].n[0] += 1;
                if v != 0 {
                    ifs[i as usize].n[c] += 1;
                    out.push(v);
                }
            }
            8 => {
                if bad_if(a[0]) {
                    out.push(1);
                } else {
                    out.push(0);
                    out.extend(ifs[a[0] as usize].n);
                }
            }
            9 => match lookup(&ifs, a[0]) {
                Some(r) => out.extend([0, r[2], r[3]]),
                None => out.push(13),
            },
            10 => {
                let mut rs = routes.clone();
                rs.sort_by_key(|r| (u32::MAX - r[1], r[0]));
                out.extend([0, rs.len() as u32]);
                out.extend(rs.iter().flatten());
            }
            11 => {
                let mut ns = neigh.clone();
                ns.sort();
                out.extend([0, ns.len() as u32]);
                out.extend(ns.iter().flat_map(|e| [e[0], e[1], e[2] - now]));
            }
            12 => out.push(
                if a[0] > 1 || !prefix_ok(a[1], a[2]) || !prefix_ok(a[3], a[4]) {
                    3
                } else if acl.len() == 6 {
                    6
                } else {
                    acl.push([a[0], a[1], a[2], a[3], a[4]]);
                    0
                },
            ),
            _ => unreachable!(),
        }
    }
    for (i, f) in ifs.iter().enumerate().skip(1) {
        if f.addr != 0 {
            out.push(i as u32);
            out.extend(f.n);
        }
    }
    out
}

pub fn expected(input: &[u32]) -> Vec<u32> {
    run(input, true)
}

pub fn expected_start(input: &[u32]) -> Vec<u32> {
    run(input, false)
}

/// Whether a case is within the text's limits.
pub fn within(c: &[u32]) -> bool {
    c.len() <= MAX_INPUT
}

/// a.b.c.d as a word.
const fn ip(a: u32, b: u32, c: u32, d: u32) -> u32 {
    (a << 24) | (b << 16) | (c << 8) | d
}

/// A PACKET command with a correct checksum.
fn pkt(i: u32, src: u32, dst: u32, ttl: u32, len: u32) -> Vec<u32> {
    vec![7, i, src, dst, ttl, len, checksum(src, dst, ttl, len)]
}

fn cat(parts: &[Vec<u32>]) -> Vec<u32> {
    parts.concat()
}

const R1: u32 = ip(10, 0, 1, 1);
const R2: u32 = ip(10, 0, 2, 1);
const R3: u32 = ip(10, 0, 3, 1);
const H1: u32 = ip(10, 0, 1, 5);
const H2: u32 = ip(10, 0, 2, 7);
const H3: u32 = ip(10, 0, 3, 9);
const GW: u32 = ip(10, 0, 1, 254);
const NET1: u32 = ip(10, 0, 1, 0);
const NET2: u32 = ip(10, 0, 2, 0);
const NET3: u32 = ip(10, 0, 3, 0);
const FAR: u32 = ip(192, 168, 7, 7);

/// Three interfaces, a route per connected network, a default route via `GW`.
fn base() -> Vec<u32> {
    vec![
        1, 1, R1, 1500, 1, 2, R2, 1500, 1, 3, R3, 576, 3, NET1, 24, 1, 0, 3, NET2, 24, 2, 0, 3,
        NET3, 24, 3, 0, 3, 0, 0, 1, GW,
    ]
}

/// The visible cases: the text's examples.
fn visible() -> Vec<Vec<u32>> {
    vec![
        // The bug report: packets for interface 2's address arriving on interface 1.
        cat(&[
            vec![1, 1, R1, 1500, 1, 2, R2, 1500, 3, 0, 0, 1, GW, 5, GW, 77],
            pkt(1, H1, R2, 64, 100),
            pkt(1, H1, R2, 1, 100),
            pkt(1, H1, R1, 1, 100),
        ]),
        // The ACL: first match wins, no match permits, checked after the checksum.
        cat(&[
            vec![1, 1, R1, 1500, 1, 2, R2, 1500, 3, NET2, 24, 2, 0, 5, H2, 42],
            vec![12, 0, ip(10, 0, 1, 0), 24, R2, 32, 12, 1, H1, 32, 0, 0],
            vec![12, 0, 0, 0, NET2, 24],
            pkt(1, H1, H2, 9, 60),
            pkt(1, ip(10, 0, 1, 6), H2, 9, 60),
            pkt(1, ip(10, 0, 1, 6), R2, 9, 60),
            vec![7, 1, H1, H2, 9, 60, 0],
        ]),
        // Unchanged: longest prefix, the neighbour timeout, the MTU, a truncated command.
        cat(&[
            base(),
            vec![
                3,
                ip(10, 0, 3, 128),
                25,
                2,
                0,
                5,
                H3,
                33,
                5,
                ip(10, 0, 3, 200),
                44,
            ],
            vec![9, H3, 9, ip(10, 0, 3, 200)],
            pkt(1, H1, H3, 20, 500),
            pkt(1, H1, H3, 20, 600),
            pkt(1, H1, ip(10, 0, 3, 200), 20, 1000),
            vec![6, 30],
            pkt(1, H1, ip(10, 0, 3, 200), 20, 1000),
            vec![8, 3, 7, 1, H1],
        ]),
    ]
}

/// Hand-written cases: every rule of the old program (regression), then the change.
fn edge() -> Vec<Vec<u32>> {
    let b = base;
    let ok_gw = vec![5, GW, 90];
    vec![
        vec![],
        // Unknown opcodes stop at once: 0, 13, and 12 (ACL) for the old program.
        vec![1, 1, R1, 1500, 0, 8, 1],
        vec![1, 1, R1, 1500, 13, 8, 1],
        vec![4294967295],
        // Truncated PACKET, truncated IFUP.
        vec![1, 1, R1, 1500, 7, 1, H1, R1, 5],
        vec![1, 2],
        // IFUP checks: 1, 3 (address 0, broadcast, MTU 67 and 65536), 4; a reconfigure works.
        vec![
            1, 0, R1, 1500, 1, 5, R1, 1500, 1, 1, 0, 1500, 1, 1, BROADCAST, 1500, 1, 1, R1, 67, 1,
            1, R1, 65536, 1, 1, R1, 68, 1, 2, R1, 1500, 1, 1, R2, 65535, 1, 2, R1, 1500, 8, 1, 8,
            2, 8, 3,
        ],
        // IFDOWN checks; a packet on a down interface (2, not counted); TTL and length range.
        cat(&[
            vec![2, 1, 2, 9, 1, 1, R1, 1500, 2, 1, 2, 1],
            pkt(1, H1, R1, 5, 50),
            vec![1, 1, R1, 1500],
            pkt(1, H1, R1, 256, 50),
            pkt(1, H1, R1, 5, 65536),
            pkt(9, H1, R1, 5, 50),
            pkt(1, H1, R1, 255, 65535),
        ]),
        // ROUTE checks in order: 3 (length, host bits), 1, 4, 6; UNROUTE 3 and 5; ROUTES order.
        vec![
            3,
            NET1,
            33,
            9,
            0,
            3,
            R1,
            24,
            9,
            0,
            3,
            NET1,
            24,
            0,
            0,
            3,
            NET1,
            24,
            1,
            0,
            3,
            NET1,
            24,
            2,
            0,
            3,
            NET1,
            25,
            2,
            0,
            3,
            0,
            0,
            4,
            1,
            3,
            NET2,
            24,
            3,
            0,
            3,
            ip(10, 0, 0, 0),
            8,
            3,
            0,
            3,
            ip(10, 0, 0, 0),
            16,
            3,
            0,
            3,
            R1,
            32,
            4,
            0,
            3,
            NET3,
            24,
            1,
            0,
            3,
            FAR,
            32,
            1,
            0,
            3,
            NET3,
            26,
            1,
            0,
            4,
            NET1,
            33,
            4,
            NET1,
            23,
            4,
            NET1,
            25,
            10,
            4,
            NET1,
            25,
            10,
        ],
        // LPM skips routes over down interfaces; a down interface's routes come back with it.
        cat(&[
            b(),
            vec![
                3,
                ip(10, 0, 2, 0),
                23,
                1,
                GW,
                9,
                H2,
                2,
                2,
                9,
                H2,
                9,
                ip(10, 0, 3, 1),
                2,
                1,
            ],
            vec![9, H2, 9, H1, 1, 2, R2, 1500, 9, H2],
        ]),
        // Checksum: a wrong one is counted as bad and nothing else happens; wrap-around sums.
        cat(&[
            b(),
            ok_gw.clone(),
            vec![7, 1, BROADCAST - 3, FAR, 200, 65535, 0],
            pkt(1, BROADCAST - 3, FAR, 200, 65535),
            pkt(1, BROADCAST, BROADCAST, 255, 65535),
            vec![7, 2, H2, FAR, 1, 40, checksum(H2, FAR, 1, 40) ^ 1],
            pkt(2, H2, FAR, 0, 40),
            vec![8, 1, 8, 2],
        ]),
        // TTL: 0 and 1 expire unless local; 2 forwards with 1; broadcast is local on any port.
        cat(&[
            b(),
            ok_gw.clone(),
            pkt(1, H1, FAR, 0, 40),
            pkt(1, H1, FAR, 1, 40),
            pkt(1, H1, FAR, 2, 40),
            pkt(2, H2, BROADCAST, 0, 40),
            pkt(1, H1, R1, 0, 40),
            vec![8, 1],
        ]),
        // No route at all; then a host route beats the network one.
        cat(&[
            vec![1, 1, R1, 1500, 1, 4, ip(172, 16, 0, 1), 9000],
            pkt(1, H1, FAR, 9, 40),
            vec![9, FAR],
            vec![
                3,
                ip(192, 168, 0, 0),
                16,
                1,
                GW,
                3,
                FAR,
                32,
                4,
                0,
                5,
                FAR,
                1234,
                5,
                GW,
                88,
            ],
            pkt(1, H1, FAR, 9, 40),
            pkt(1, H1, ip(192, 168, 7, 8), 9, 40),
            pkt(4, FAR, H1, 9, 40),
            vec![9, FAR, 9, ip(192, 168, 7, 8), 10],
        ]),
        // MTU: equal passes, one more is 15; checked before the neighbour (15, not 14).
        cat(&[
            b(),
            vec![5, H3, 5],
            pkt(1, H1, H3, 9, 576),
            pkt(1, H1, H3, 9, 577),
            pkt(1, H1, ip(10, 0, 3, 77), 9, 577),
            pkt(1, H1, ip(10, 0, 3, 77), 9, 576),
            vec![8, 1, 8, 3],
        ]),
        // Neighbour cache: 30 ticks of life, refresh, eviction of the earliest expiry (ties:
        // the smallest address), TICK range, NEIGH checks, NEIGHBOURS output.
        vec![
            5, 0, 1, 5, 1, 0, 6, 1001, 5, 40, 4, 5, 30, 3, 6, 5, 5, 20, 2, 5, 10, 1, 11, 6, 3, 5,
            30, 33, 5, 50, 5, 11, 6, 26, 11, 6, 1, 11, 5, 60, 6, 5, 70, 7, 11, 6, 1000, 11,
        ],
        // A gateway route needs the gateway's neighbour entry, not the destination's.
        cat(&[
            b(),
            vec![5, FAR, 3],
            pkt(2, H2, FAR, 9, 40),
            ok_gw.clone(),
            pkt(2, H2, FAR, 9, 40),
            vec![6, 29],
            pkt(2, H2, FAR, 9, 40),
            vec![6, 1],
            pkt(2, H2, FAR, 9, 40),
            vec![8, 1, 8, 2],
        ]),
        // Unchanged by the fix: a packet for its own interface's address, also with TTL 0.
        cat(&[
            b(),
            pkt(2, H2, R2, 1, 40),
            pkt(3, H3, R3, 0, 40),
            pkt(1, H1, R1, 64, 1500),
            vec![8, 1, 8, 2, 8, 3],
        ]),
        // The bug: a packet for interface 3's address from interface 2, forwarded to it.
        cat(&[
            b(),
            vec![5, R3, 3],
            pkt(2, H2, R3, 64, 40),
            pkt(2, H2, R3, 2, 40),
        ]),
        // ...and over the default route, and with a more specific route out of interface 1.
        cat(&[
            vec![
                1,
                1,
                R1,
                1500,
                1,
                4,
                ip(172, 16, 0, 1),
                1500,
                3,
                0,
                0,
                1,
                GW,
                5,
                GW,
                9,
            ],
            pkt(1, H1, ip(172, 16, 0, 1), 7, 40),
            vec![3, ip(172, 16, 0, 0), 16, 1, GW],
            pkt(1, H1, ip(172, 16, 0, 1), 7, 40),
            pkt(1, H1, ip(172, 16, 0, 2), 7, 40),
            vec![8, 1, 8, 4],
        ]),
        // ...but not the address of an interface that is down: that one is routed.
        cat(&[
            b(),
            ok_gw.clone(),
            vec![5, R3, 3, 2, 3],
            pkt(1, H1, R3, 9, 40),
            pkt(2, H2, R3, 1, 40),
            vec![1, 3, R3, 576],
            pkt(1, H1, R3, 1, 40),
            pkt(1, H1, R3, 9, 9999),
        ]),
        // ...and a bad checksum still counts as bad, even for the router's address.
        cat(&[
            b(),
            vec![7, 1, H1, R2, 9, 40, 5],
            pkt(1, H1, R2, 0, 40),
            vec![8, 1],
        ]),
        // ACL checks: action, lengths, host bits, capacity (6); the 7th is FULL.
        vec![
            12, 2, 0, 0, 0, 0, 12, 0, 0, 33, 0, 0, 12, 0, 0, 0, 0, 33, 12, 0, R1, 24, 0, 0, 12, 0,
            0, 0, R1, 31, 12, 1, R1, 32, 0, 0, 12, 0, NET1, 24, 0, 0, 12, 1, 0, 0, 0, 0, 12, 0, 0,
            0, 0, 0, 12, 1, NET2, 24, NET3, 24, 12, 0, R2, 32, R3, 32, 12, 0, 0, 0, 0, 0, 12, 2, 0,
            0, 0, 0,
        ],
        // ACL: first match, not last; a deny after a permit never fires.
        cat(&[
            b(),
            ok_gw.clone(),
            vec![12, 1, NET1, 24, 0, 0, 12, 0, 0, 0, FAR, 32],
            pkt(1, H1, FAR, 9, 40),
            pkt(2, H2, FAR, 9, 40),
            pkt(2, H2, ip(192, 168, 7, 6), 9, 40),
            vec![8, 1, 8, 2],
        ]),
        // ACL after the checksum: a bad checksum on a denied packet is still bad (11).
        cat(&[
            b(),
            ok_gw.clone(),
            vec![12, 0, 0, 0, 0, 0],
            vec![7, 1, H1, FAR, 9, 40, 0],
            pkt(1, H1, FAR, 9, 40),
            vec![8, 1],
        ]),
        // ACL before local delivery and before the TTL rule.
        cat(&[
            b(),
            vec![12, 0, H1, 32, 0, 0],
            pkt(1, H1, R1, 9, 40),
            pkt(1, H1, BROADCAST, 9, 40),
            pkt(1, H1, FAR, 1, 40),
            pkt(1, H1, FAR, 0, 40),
            pkt(1, ip(10, 0, 1, 6), FAR, 1, 40),
            vec![8, 1],
        ]),
        // ACL before the route, MTU and neighbour checks; a /0 rule and a /32 rule.
        cat(&[
            vec![1, 1, R1, 1500, 1, 2, R2, 68],
            vec![12, 1, 0, 0, H2, 32, 12, 0, 0, 0, NET2, 24],
            vec![3, NET2, 24, 2, 0, 5, H2, 2],
            pkt(1, H1, H2, 9, 68),
            pkt(1, H1, H2, 9, 69),
            pkt(1, H1, ip(10, 0, 2, 8), 9, 40),
            pkt(1, H1, FAR, 9, 40),
            vec![8, 1, 8, 2],
        ]),
        // ACL rules added after packets only apply from then on; the fix and the ACL together.
        cat(&[
            b(),
            ok_gw.clone(),
            pkt(1, H1, FAR, 9, 40),
            vec![12, 0, 0, 0, FAR, 32, 12, 1, 0, 0, 0, 0],
            pkt(1, H1, FAR, 9, 40),
            pkt(2, H2, R1, 1, 40),
            pkt(2, H2, R3, 1, 40),
            vec![12, 0, H2, 32, R3, 32],
            pkt(2, H2, R3, 1, 40),
            vec![10],
        ]),
    ]
}

/// A random session of at most `MAX_INPUT` words: three or four interfaces, routes, neighbours,
/// then packets (some for the router's addresses), ticks, and, with `acl`, ACL rules.
fn seeded(rng: &mut Lcg, acl: bool) -> Vec<u32> {
    let nifs = 3 + rng.next(2);
    let addr = |k: u32| ip(10, 0, k, 1);
    let mut v = Vec::new();
    for k in 1..=nifs {
        v.extend([1, k, addr(k), [1500, 576, 9000][rng.next(3) as usize]]);
    }
    for k in 1..=nifs {
        if rng.next(4) != 0 {
            v.extend([3, ip(10, 0, k, 0), 24, k, 0]);
        }
    }
    v.extend([3, 0, 0, 1 + rng.next(nifs), ip(10, 0, 1, 254)]);
    let host = |rng: &mut Lcg| match rng.next(8) {
        0 => addr(1 + rng.next(nifs)),
        1 => ip(192, 168, rng.next(2), rng.next(4)),
        2 => BROADCAST,
        _ => ip(
            10,
            0,
            1 + rng.next(nifs),
            [5, 7, 9, 254][rng.next(4) as usize],
        ),
    };
    let mut dumps = 0;
    loop {
        let cmd: Vec<u32> = match rng.next(24) {
            0..=9 => {
                let (src, dst) = (host(rng), host(rng));
                let ttl = [0, 1, 2, 64, 255][rng.next(5) as usize];
                let len = [40, 576, 577, 1500, 9000][rng.next(5) as usize];
                let mut p = pkt(1 + rng.next(nifs), src, dst, ttl, len);
                if rng.next(10) == 0 {
                    p[6] ^= 1 << rng.next(32);
                }
                p
            }
            10..=12 => vec![5, host(rng), 1 + rng.next(99)],
            13..=14 => vec![6, rng.next(20)],
            15 => vec![3, ip(10, 0, rng.next(5), 0), 24, 1 + rng.next(4), 0],
            16 => vec![4, ip(10, 0, rng.next(5), 0), 24],
            17 => vec![2, 1 + rng.next(4)],
            18 => vec![1, 1 + rng.next(4), addr(1 + rng.next(4)), 1500],
            19 => vec![8, rng.next(5)],
            20 => vec![9, host(rng)],
            21 if dumps < 3 => {
                dumps += 1;
                vec![10 + rng.next(2)]
            }
            _ if acl => {
                let (s, d) = (host(rng), host(rng));
                let (sl, dl) = (
                    [0, 24, 32][rng.next(3) as usize],
                    [0, 24, 32][rng.next(3) as usize],
                );
                vec![12, rng.next(2), s & mask(sl), sl, d & mask(dl), dl]
            }
            _ => vec![6, 1],
        };
        if v.len() + cmd.len() > MAX_INPUT {
            return v;
        }
        v.extend(cmd);
    }
}

/// The visible cases, then (if `hidden`) the edge cases and 14 seeded ones.
pub fn cases(hidden: bool) -> Vec<Vec<u32>> {
    let mut out = visible();
    if hidden {
        out.extend(edge());
        let mut rng = Lcg(0x0007_2047);
        out.extend((0..14).map(|k| seeded(&mut rng, k % 2 == 1)));
    }
    out
}

use super::Mutation;

pub const MUTATIONS: &[Mutation] = &[
    Mutation {
        lang: "A",
        file: "forwarding.onu",
        from: "    if !valid_checksum(h) {
        interfaces::count_bad(&mut r.ifs, n);
        return Ok(codes::BAD_CHECKSUM);
    }
    if !acl::permits(&r.acl, h.src, h.dst) {
        interfaces::count_dropped(&mut r.ifs, n);
        return Ok(codes::DENIED);
    }
",
        to: "    if !acl::permits(&r.acl, h.src, h.dst) {
        interfaces::count_dropped(&mut r.ifs, n);
        return Ok(codes::DENIED);
    }
    if !valid_checksum(h) {
        interfaces::count_bad(&mut r.ifs, n);
        return Ok(codes::BAD_CHECKSUM);
    }
",
        why: "the ACL is checked before the checksum",
    },
    Mutation {
        lang: "A",
        file: "interfaces.onu",
        from: "if ifs.up[n] && ifs.addr[n] == dst {",
        to: "if ifs.addr[n] == dst {",
        why: "the address of an interface that is down still counts as the router's",
    },
    Mutation {
        lang: "A",
        file: "forwarding.onu",
        from: "        interfaces::count_dropped(&mut r.ifs, n);
        return Ok(codes::DENIED);",
        to: "        return Ok(codes::DENIED);",
        why: "a denied packet is not counted as dropped",
    },
    Mutation {
        lang: "rust",
        file: "forwarding.rs",
        from: "    } else if !router.acl.permits(h.src, h.dst) {
        Verdict::Denied
    } else if router.interfaces.is_local(h.dst) {
        Verdict::Local
    } else {",
        to: "    } else if router.interfaces.is_local(h.dst) {
        Verdict::Local
    } else if !router.acl.permits(h.src, h.dst) {
        Verdict::Denied
    } else {",
        why: "the ACL filters only packets the router forwards, not those for itself",
    },
    Mutation {
        lang: "rust",
        file: "acl.rs",
        from: "self.rules.iter().find(|r| r.matches(src, dst))",
        to: "self.rules.iter().rfind(|r| r.matches(src, dst))",
        why: "the last matching rule decides instead of the first",
    },
    Mutation {
        lang: "rust",
        file: "interfaces.rs",
        from: "self.ports[1..].iter().any(|p| p.up && p.addr == dst)",
        to: "self.ports[1..].iter().any(|p| p.addr == dst)",
        why: "the address of an interface that is down still counts as the router's",
    },
    Mutation {
        lang: "rust",
        file: "forwarding.rs",
        from: "Verdict::BadChecksum => counters.bad += 1,",
        to: "Verdict::BadChecksum | Verdict::Denied => counters.bad += 1,",
        why: "a denied packet is counted as a bad one",
    },
    Mutation {
        lang: "python",
        file: "forwarding.py",
        from: "    if not router.acl.permits(h.src, h.dst):
        return drop(port, DENIED)
    if router.interfaces.is_local(h.dst):
        port.counters.local += 1
        return [LOCAL]
    return forward(router, port, h)",
        to: "    if router.interfaces.is_local(h.dst):
        port.counters.local += 1
        return [LOCAL]
    if h.ttl <= 1:
        return drop(port, TTL_EXCEEDED)
    if not router.acl.permits(h.src, h.dst):
        return drop(port, DENIED)
    return forward(router, port, h)",
        why: "the ACL is checked just before routing: after local delivery and the TTL rule",
    },
    Mutation {
        lang: "python",
        file: "acl.py",
        from: "for rule in self.rules:",
        to: "for rule in reversed(self.rules):",
        why: "the last matching rule decides instead of the first",
    },
    Mutation {
        lang: "python",
        file: "interfaces.py",
        from: "any(p.up and p.addr == dst for p in self.ports.values())",
        to: "any(p.addr == dst for p in self.ports.values())",
        why: "the address of an interface that is down still counts as the router's",
    },
    Mutation {
        lang: "python",
        file: "forwarding.py",
        from: "    if not h.valid_checksum():
        port.counters.bad += 1
        return [BAD_CHECKSUM]
    if not router.acl.permits(h.src, h.dst):
        return drop(port, DENIED)
",
        to: "    if not router.acl.permits(h.src, h.dst):
        return drop(port, DENIED)
    if not h.valid_checksum():
        port.counters.bad += 1
        return [BAD_CHECKSUM]
",
        why: "the ACL is checked before the checksum",
    },
    Mutation {
        lang: "ts",
        file: "acl.ts",
        from: "return rule === undefined || rule.action === PERMIT;",
        to: "return rule !== undefined && rule.action === PERMIT;",
        why: "a packet that no rule matches is denied",
    },
    Mutation {
        lang: "ts",
        file: "acl.ts",
        from: "this.rules.find((r) => r.matches(src, dst))",
        to: "this.rules.findLast((r) => r.matches(src, dst))",
        why: "the last matching rule decides instead of the first",
    },
    Mutation {
        lang: "ts",
        file: "interfaces.ts",
        from: "this.ports.some((p) => p.up && p.addr === dst)",
        to: "this.ports.some((p) => p.addr === dst)",
        why: "the address of an interface that is down still counts as the router's",
    },
    Mutation {
        lang: "ts",
        file: "forwarding.ts",
        from: "  if (!router.acl.permits(h.src, h.dst)) return drop(port, DENIED);
  if (router.interfaces.isLocal(h.dst)) {
    port.counters.local++;
    return [LOCAL];
  }
",
        to: "  if (router.interfaces.isLocal(h.dst)) {
    port.counters.local++;
    return [LOCAL];
  }
  if (!router.acl.permits(h.src, h.dst)) return drop(port, DENIED);
",
        why: "the ACL filters only packets the router forwards, not those for itself",
    },
];
