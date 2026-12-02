#![allow(unused_unsafe)]

fn inp(i: u32) -> u32 {
    unsafe { host::input(i) }
}

fn out(v: u32) {
    unsafe { host::output(v) }
}

fn main() {
    let n = unsafe { host::input_len() };
    let f = inp(0) as usize;
    let mut kind = [0u8; 8]; // 0 unsigned, 1 signed, 2 reserved
    let mut width = [0u32; 8];
    let mut total_w: u64 = 0;
    for i in 0..f {
        let d = inp(1 + i as u32);
        if d >= 1 && d <= 32 {
            kind[i] = 0;
            width[i] = d;
        } else if d >= 65 && d <= 96 {
            kind[i] = 1;
            width[i] = d - 64;
        } else {
            kind[i] = 2;
            width[i] = d - 128;
        }
        total_w += width[i] as u64;
    }
    let r = inp(1 + f as u32) as usize;
    let base = 2 + f as u32;
    let slen = if n > base { n - base } else { 0 };
    let total_bits = slen as u64 * 8;

    if total_bits < r as u64 * total_w {
        out(4294967295);
        out((total_bits / total_w) as u32);
        return;
    }

    // read records
    let mut vals = [[0u64; 8]; 12];
    let mut pos: u64 = 0;
    for rec in 0..r {
        for fi in 0..f {
            let w = width[fi];
            let mut v: u64 = 0;
            for _ in 0..w {
                let byte = inp(base + (pos / 8) as u32);
                let bit = (byte >> (7 - (pos % 8) as u32)) & 1;
                v = (v << 1) | bit as u64;
                pos += 1;
            }
            vals[rec][fi] = v;
        }
    }

    for rec in 0..r {
        for fi in 0..f {
            if kind[fi] == 2 && vals[rec][fi] != 0 {
                out(4294967294);
                out(rec as u32);
                out(fi as u32);
                return;
            }
        }
    }

    if r > 0 {
        for fi in 0..f {
            if kind[fi] == 2 {
                continue;
            }
            let w = width[fi];
            let mut mn: i64 = i64::MAX;
            let mut mx: i64 = i64::MIN;
            for rec in 0..r {
                let u = vals[rec][fi];
                let v: i64 = if kind[fi] == 1 && (u >> (w - 1)) & 1 == 1 {
                    u as i64 - (1i64 << w)
                } else {
                    u as i64
                };
                if v < mn {
                    mn = v;
                }
                if v > mx {
                    mx = v;
                }
            }
            out(mn as u64 as u32);
            out(mx as u64 as u32);
        }
    }

    // repack
    let mut cur: u32 = 0;
    let mut nb: u32 = 0;
    let mut count: u32 = 0;
    for rec in 0..r {
        for fi in (0..f).rev() {
            if kind[fi] == 2 {
                continue;
            }
            let w = width[fi];
            let mask: u64 = (1u64 << w) - 1;
            let u = vals[rec][fi];
            let prev = if rec == 0 { 0 } else { vals[rec - 1][fi] };
            let d = u.wrapping_sub(prev) & mask;
            let z = if kind[fi] == 1 {
                if (d >> (w - 1)) & 1 == 1 {
                    ((d << 1) ^ mask) & mask
                } else {
                    (d << 1) & mask
                }
            } else {
                d
            };
            for b in 0..w {
                let bit = ((z >> b) & 1) as u32;
                cur |= bit << nb;
                nb += 1;
                if nb == 8 {
                    out(cur);
                    count += 1;
                    cur = 0;
                    nb = 0;
                }
            }
        }
    }
    if nb > 0 {
        out(cur);
        count += 1;
    }
    out(count);
}
