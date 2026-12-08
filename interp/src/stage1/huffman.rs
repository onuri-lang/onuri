//! Stage-1 task `huffman`: decode a canonical Huffman bit stream, then build a new code from
//! the decoded symbols' frequencies and encode them again (bit-level work, error statuses).

use crate::bench::{Task, build};
use crate::pilot::Lcg;

pub static TASK: Task = Task {
    name: "huffman",
    text: include_str!("../../../pilot/tasks/huffman.md"),
    cases,
    expected,
    trace: None,
    no_heap: false,
    contract: None,
};

/// Canonical codes for `lens` (DEFLATE order: by length, then by symbol); 0 = unused.
fn canonical(lens: &[u32]) -> Vec<u32> {
    let mut count = [0u32; 17];
    for &l in lens {
        if l > 0 {
            count[l as usize] += 1;
        }
    }
    let mut next = [0u32; 17];
    let mut code = 0;
    for l in 1..17 {
        code = (code + count[l - 1]) << 1;
        next[l] = code;
    }
    lens.iter()
        .map(|&l| {
            if l == 0 {
                0
            } else {
                let c = next[l as usize];
                next[l as usize] += 1;
                c
            }
        })
        .collect()
}

/// Huffman code lengths from frequencies, ties broken by (weight, id) as the text says.
fn huffman_lengths(freq: &[u32]) -> Vec<u32> {
    let n = freq.len();
    let mut lens = vec![0u32; n];
    // Active nodes: (weight, id); parent[id] for every node.
    let mut active: Vec<(u32, usize)> = (0..n)
        .filter(|&s| freq[s] > 0)
        .map(|s| (freq[s], s))
        .collect();
    match active.len() {
        0 => return lens,
        1 => {
            lens[active[0].1] = 1;
            return lens;
        }
        _ => {}
    }
    let mut parent = vec![usize::MAX; 64];
    let mut next_id = 16;
    while active.len() > 1 {
        active.sort();
        let a = active.remove(0);
        let b = active.remove(0);
        parent[a.1] = next_id;
        parent[b.1] = next_id;
        active.push((a.0 + b.0, next_id));
        next_id += 1;
    }
    for s in 0..n {
        if freq[s] > 0 {
            let (mut d, mut v) = (0, s);
            while parent[v] != usize::MAX {
                v = parent[v];
                d += 1;
            }
            lens[s] = d;
        }
    }
    lens
}

pub fn expected(input: &[u32]) -> Vec<u32> {
    let n = input[0] as usize;
    let lens = &input[1..1 + n];
    let count = input[1 + n];
    let bytes = &input[2 + n..];
    let mut out = Vec::new();
    let kraft: u32 = lens.iter().filter(|&&l| l > 0).map(|&l| 1 << (7 - l)).sum();
    if kraft > 128 {
        return vec![1];
    }
    if kraft == 0 && count > 0 {
        return vec![4];
    }
    let codes = canonical(lens);
    let nbits = bytes.len() * 8;
    let bit = |i: usize| (bytes[i / 8] >> (7 - i % 8)) & 1;
    let mut pos = 0;
    let mut freq = vec![0u32; n];
    for _ in 0..count {
        let (mut c, mut k) = (0u32, 0u32);
        let sym = loop {
            if pos == nbits {
                out.push(3);
                return out;
            }
            c = c << 1 | bit(pos);
            pos += 1;
            k += 1;
            if let Some(s) = (0..n).find(|&s| lens[s] == k && codes[s] == c) {
                break s;
            }
            if !(0..n).any(|s| lens[s] > k && codes[s] >> (lens[s] - k) == c) {
                out.push(2);
                return out;
            }
        };
        out.push(sym as u32);
        freq[sym] += 1;
    }
    out.push(0);
    out.push((nbits - pos) as u32);
    let new = huffman_lengths(&freq);
    out.extend(&new);
    let total: u32 = (0..n).map(|s| freq[s] * new[s]).sum();
    out.push(total);
    let codes = canonical(&new);
    let mut bits = Vec::new();
    for &s in &out[..count as usize] {
        let s = s as usize;
        for j in (0..new[s]).rev() {
            bits.push((codes[s] >> j) & 1);
        }
    }
    let packed: Vec<u32> = bits
        .chunks(8)
        .map(|ch| ch.iter().enumerate().fold(0, |b, (j, &x)| b | x << (7 - j)))
        .collect();
    out.extend(&packed);
    out.push(packed.len() as u32);
    out
}

/// Pack symbols with the code `lens` MSB first.
fn encode(lens: &[u32], syms: &[usize]) -> Vec<u32> {
    let codes = canonical(lens);
    let mut bits = Vec::new();
    for &s in syms {
        for j in (0..lens[s]).rev() {
            bits.push((codes[s] >> j) & 1);
        }
    }
    bits.chunks(8)
        .map(|ch| ch.iter().enumerate().fold(0, |b, (j, &x)| b | x << (7 - j)))
        .collect()
}

/// Random complete code lengths (at most 7) for `m` leaves, by splitting leaves.
fn complete_lengths(rng: &mut Lcg, m: usize) -> Vec<u32> {
    let mut leaves = vec![1u32, 1];
    while leaves.len() < m {
        let i = rng.next(leaves.len() as u32) as usize;
        if leaves[i] < 7 {
            let l = leaves.remove(i) + 1;
            leaves.extend([l, l]);
        }
    }
    leaves
}

fn seeded(rng: &mut Lcg) -> Vec<u32> {
    let n = 2 + rng.next(15) as usize;
    let m = 2 + rng.next(n as u32 - 1) as usize;
    let leaves = complete_lengths(rng, m);
    let mut lens = vec![0u32; n];
    let mut free: Vec<usize> = (0..n).collect();
    for l in leaves {
        let k = rng.next(free.len() as u32) as usize;
        lens[free.remove(k)] = l;
    }
    let used: Vec<usize> = (0..n).filter(|&s| lens[s] > 0).collect();
    let count = rng.next(41) as usize;
    // Skewed symbol choice, so the rebuilt code differs from the given one.
    let syms: Vec<usize> = (0..count)
        .map(|_| {
            used[(rng.next(used.len() as u32) * rng.next(used.len() as u32)) as usize / used.len()]
        })
        .collect();
    let mut bytes = encode(&lens, &syms);
    match rng.next(8) {
        // Truncate the stream: out of bits.
        0 if !bytes.is_empty() => {
            bytes.truncate(rng.next(bytes.len() as u32) as usize);
        }
        // Drop one code: the stream may now hold a bit pattern that is no code.
        1 => {
            let s = used[rng.next(used.len() as u32) as usize];
            lens[s] = 0;
        }
        // Shorten one code: maybe over-subscribed.
        2 => {
            let s = used[rng.next(used.len() as u32) as usize];
            if lens[s] > 1 {
                lens[s] -= 1;
            }
        }
        // Flip a bit.
        3 if !bytes.is_empty() => {
            let i = rng.next(bytes.len() as u32) as usize;
            bytes[i] ^= 1 << rng.next(8);
        }
        // Extra trailing bytes.
        4 => bytes.extend((0..1 + rng.next(3)).map(|_| rng.next(256))),
        _ => {}
    }
    bytes.truncate(40);
    [vec![n as u32], lens, vec![count as u32], bytes].concat()
}

fn cases(hidden: bool) -> Vec<Vec<u32>> {
    build(
        "huffman",
        hidden,
        [vec![3, 1, 2, 2, 5, 88], vec![4, 2, 2, 2, 0, 4, 44]],
        || {
            vec![
                // Over-subscribed.
                vec![3, 1, 1, 1, 0],
                // No used symbols: with and without symbols to decode.
                vec![2, 0, 0, 1, 255],
                vec![2, 0, 0, 0],
                // One symbol of length 1: "1" is no code.
                vec![1, 1, 3, 0b0010_0000],
                // Out of bits at once, and in the middle of a code.
                vec![2, 1, 1, 1],
                vec![4, 2, 2, 2, 2, 5, 0b0001_1011],
                // Sixteen symbols of length 4, every symbol once.
                [
                    vec![16],
                    vec![4; 16],
                    vec![16],
                    (0..8).map(|i| (2 * i) << 4 | (2 * i + 1)).collect(),
                ]
                .concat(),
                // Length 7 codes and a skewed rebuilt code (count 40).
                [
                    vec![8, 1, 2, 3, 4, 5, 6, 7, 7, 40],
                    encode(
                        &[1, 2, 3, 4, 5, 6, 7, 7],
                        &(0..40)
                            .map(|i| [7, 6, 5, 0, 1, 2, 3, 4][i % 8])
                            .collect::<Vec<_>>(),
                    ),
                ]
                .concat(),
                // Ties in the rebuild: equal weights everywhere.
                [
                    vec![5, 3, 3, 2, 2, 2, 10],
                    encode(&[3, 3, 2, 2, 2], &[0, 1, 2, 3, 4, 4, 3, 2, 1, 0]),
                ]
                .concat(),
                // Count 0 with a valid code: nothing decoded, all bits unread.
                vec![2, 1, 1, 0, 7, 9],
            ]
        },
        seeded,
    )
}

pub fn within(c: &[u32]) -> bool {
    let Some(&n) = c.first() else { return false };
    let n = n as usize;
    (1..=16).contains(&n)
        && c.len() >= n + 2
        && c[1..1 + n].iter().all(|&l| l <= 7)
        && c[1 + n] <= 40
        && c.len() - n - 2 <= 40
        && c[n + 2..].iter().all(|&b| b < 256)
}

pub const MUTATIONS: &[(&str, &str)] = &[
    // The canonical code: next code per length.
    (
        "code = (code + count[l - 1]) << 1;",
        "code = (code + count[l]) << 1;",
    ),
    // Bits are read MSB first.
    ("(7 - pos % 8)", "(pos % 8)"),
    // Ties are broken by id.
    (
        "w[j] < w[best] || (w[j] == w[best] && id[j] < id[best])",
        "w[j] < w[best]",
    ),
    // Kraft check boundary.
    ("if kraft > 128", "if kraft >= 128"),
];
