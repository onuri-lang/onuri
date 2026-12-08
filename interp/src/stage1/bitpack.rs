//! Stage-1 task `bitpack`: decode bit-packed records from a schema (MSB first, signed and
//! reserved fields), then delta- and zigzag-encode them and pack them LSB first.

use crate::bench::{Task, build};
use crate::pilot::Lcg;

pub static TASK: Task = Task {
    name: "bitpack",
    text: include_str!("../../../pilot/tasks/bitpack.md"),
    cases,
    expected,
    trace: None,
    no_heap: false,
    contract: None,
};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Unsigned,
    Signed,
    Reserved,
}

fn field(d: u32) -> (Kind, u32) {
    match d {
        1..=32 => (Kind::Unsigned, d),
        65..=96 => (Kind::Signed, d - 64),
        _ => (Kind::Reserved, d - 128),
    }
}

fn mask(w: u32) -> u64 {
    (1u64 << w) - 1
}

pub fn expected(input: &[u32]) -> Vec<u32> {
    let f = input[0] as usize;
    let fields: Vec<(Kind, u32)> = input[1..1 + f].iter().map(|&d| field(d)).collect();
    let r = input[1 + f] as usize;
    let bytes = &input[2 + f..];
    let width: usize = fields.iter().map(|x| x.1 as usize).sum();
    let nbits = bytes.len() * 8;
    if nbits < r * width {
        return vec![u32::MAX, (nbits / width) as u32];
    }
    let bit = |i: usize| ((bytes[i / 8] >> (7 - i % 8)) & 1) as u64;
    // Raw values (the low `w` bits), record by record.
    let mut raw = vec![vec![0u64; f]; r];
    let mut pos = 0;
    for rec in raw.iter_mut() {
        for (j, &(_, w)) in fields.iter().enumerate() {
            let mut v = 0;
            for _ in 0..w {
                v = v << 1 | bit(pos);
                pos += 1;
            }
            rec[j] = v;
        }
    }
    for (i, rec) in raw.iter().enumerate() {
        for (j, &(k, _)) in fields.iter().enumerate() {
            if k == Kind::Reserved && rec[j] != 0 {
                return vec![u32::MAX - 1, i as u32, j as u32];
            }
        }
    }
    let mut out = Vec::new();
    let signed = |v: u64, w: u32| ((v << (64 - w)) as i64) >> (64 - w);
    if r > 0 {
        for (j, &(k, w)) in fields.iter().enumerate() {
            match k {
                Kind::Reserved => {}
                Kind::Unsigned => {
                    out.push(raw.iter().map(|x| x[j]).min().unwrap() as u32);
                    out.push(raw.iter().map(|x| x[j]).max().unwrap() as u32);
                }
                Kind::Signed => {
                    out.push(raw.iter().map(|x| signed(x[j], w)).min().unwrap() as u32);
                    out.push(raw.iter().map(|x| signed(x[j], w)).max().unwrap() as u32);
                }
            }
        }
    }
    let mut bits = Vec::new();
    for i in 0..r {
        for j in (0..f).rev() {
            let (k, w) = fields[j];
            if k == Kind::Reserved {
                continue;
            }
            let prev = if i == 0 { 0 } else { raw[i - 1][j] };
            let d = raw[i][j].wrapping_sub(prev) & mask(w);
            let v = if k == Kind::Signed {
                let neg = if d >> (w - 1) & 1 == 1 { mask(w) } else { 0 };
                ((d << 1) ^ neg) & mask(w)
            } else {
                d
            };
            bits.extend((0..w).map(|b| v >> b & 1));
        }
    }
    let packed: Vec<u32> = bits
        .chunks(8)
        .map(|c| {
            c.iter()
                .enumerate()
                .fold(0, |a, (b, &x)| a | (x as u32) << b)
        })
        .collect();
    out.extend(&packed);
    out.push(packed.len() as u32);
    out
}

/// Pack fields MSB first (the input format).
fn pack(fields: &[u32], values: &[Vec<u64>]) -> Vec<u32> {
    let mut bits = Vec::new();
    for rec in values {
        for (j, &d) in fields.iter().enumerate() {
            let w = field(d).1;
            bits.extend((0..w).rev().map(|b| rec[j] >> b & 1));
        }
    }
    bits.chunks(8)
        .map(|c| {
            c.iter()
                .enumerate()
                .fold(0, |a, (b, &x)| a | (x as u32) << (7 - b))
        })
        .collect()
}

fn seeded(rng: &mut Lcg) -> Vec<u32> {
    let f = 1 + rng.next(8) as usize;
    let fields: Vec<u32> = (0..f)
        .map(|_| {
            let w = match rng.next(4) {
                0 => 1 + rng.next(3),
                1 => 29 + rng.next(4),
                _ => 1 + rng.next(32),
            };
            match rng.next(6) {
                0..=2 => w,
                3 | 4 => w + 64,
                _ => w + 128,
            }
        })
        .collect();
    let width: u32 = fields.iter().map(|&d| field(d).1).sum();
    let r = rng.next(13).min(1280 / width) as usize;
    let mut values = Vec::new();
    for _ in 0..r {
        let rec: Vec<u64> = fields
            .iter()
            .map(|&d| {
                let (k, w) = field(d);
                let v = ((rng.next(1 << 16) as u64) << 16 | rng.next(1 << 16) as u64) & mask(w);
                // Reserved bits are almost always 0; small values are common.
                match k {
                    Kind::Reserved if rng.next(12) > 0 => 0,
                    _ if rng.next(3) == 0 => v & 7,
                    _ => v,
                }
            })
            .collect();
        values.push(rec);
    }
    let mut bytes = pack(&fields, &values);
    match rng.next(6) {
        0 if !bytes.is_empty() => {
            bytes.truncate(rng.next(bytes.len() as u32) as usize);
        }
        1 => bytes.extend((0..1 + rng.next(3)).map(|_| rng.next(256))),
        _ => {}
    }
    bytes.truncate(160);
    [vec![f as u32], fields, vec![r as u32], bytes].concat()
}

fn cases(hidden: bool) -> Vec<Vec<u32>> {
    build(
        "bitpack",
        hidden,
        [vec![2, 4, 67, 2, 92, 100], vec![1, 32, 2, 1, 2, 3, 4, 5]],
        || {
            vec![
                // No records.
                vec![1, 8, 0],
                vec![2, 96, 130, 0, 1, 2],
                // Width 32, signed and unsigned, extreme values.
                [
                    vec![2, 32, 96, 3],
                    pack(
                        &[32, 96],
                        &[
                            vec![u32::MAX as u64, 1 << 31],
                            vec![0, (1 << 31) - 1],
                            vec![1 << 31, u32::MAX as u64],
                        ],
                    ),
                ]
                .concat(),
                // Width 1 signed (0 and -1) and unsigned.
                [
                    vec![2, 65, 1, 4],
                    pack(&[65, 1], &[vec![1, 0], vec![0, 1], vec![1, 1], vec![0, 0]]),
                ]
                .concat(),
                // A reserved field that is not 0 (record 1, field 1).
                [
                    vec![3, 5, 131, 70, 2],
                    pack(&[5, 131, 70], &[vec![31, 0, 63], vec![2, 4, 1]]),
                ]
                .concat(),
                // Out of bits by one bit (3 * 11 bits = 33 > 32).
                vec![2, 3, 72, 3, 255, 0, 255, 1],
                // Trailing bytes are ignored; a reserved field of 32 bits.
                [
                    vec![3, 160, 7, 71, 2],
                    pack(&[160, 7, 71], &[vec![0, 100, 64], vec![0, 3, 63]]),
                    vec![255, 255],
                ]
                .concat(),
                // Eight fields, 9 records (1188 bits), deltas that wrap.
                {
                    let fields = [3, 67, 12, 76, 20, 84, 31, 95];
                    let values: Vec<Vec<u64>> = (0..9u64)
                        .map(|i| {
                            fields
                                .iter()
                                .map(|&d| (i * 2654435761 + d as u64 * 40503) & mask(field(d).1))
                                .collect()
                        })
                        .collect();
                    [vec![8], fields.to_vec(), vec![9], pack(&fields, &values)].concat()
                },
            ]
        },
        seeded,
    )
}

pub fn within(c: &[u32]) -> bool {
    let Some(&f) = c.first() else { return false };
    let f = f as usize;
    if !(1..=8).contains(&f) || c.len() < f + 2 {
        return false;
    }
    let ok = |d: u32| (1..=32).contains(&d) || (65..=96).contains(&d) || (129..=160).contains(&d);
    let width: u32 = c[1..1 + f].iter().map(|&d| d % 64).sum();
    let r = c[1 + f];
    c[1..1 + f].iter().all(|&d| ok(d))
        && r <= 12
        && r * width <= 1280
        && c.len() - f - 2 <= 160
        && c[f + 2..].iter().all(|&b| b < 256)
}

pub const MUTATIONS: &[(&str, &str)] = &[
    // Sign extension.
    (
        "if (v >> ((w - 1) as u64)) == 1",
        "if (v >> (w as u64)) == 1",
    ),
    // Fields are repacked in reverse order.
    ("let j = f - 1 - k;", "let j = k;"),
    // Deltas are taken against the previous record.
    ("prev[j] = raw;", ""),
    // Zigzag: the sign is the top bit of the delta.
    ("let neg = (d >> ((w - 1) as u64)) & 1;", "let neg = d & 1;"),
];
