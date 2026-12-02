fn mask_of(w: u32) -> u32 {
    if w >= 32 {
        u32::MAX
    } else {
        (1u32 << w) - 1
    }
}

fn to_signed(u: u32, w: u32) -> i32 {
    if w >= 32 {
        u as i32
    } else if (u >> (w - 1)) & 1 == 1 {
        ((u as i64) - (1i64 << w)) as i32
    } else {
        u as i32
    }
}

fn main() {
    let n = host::input_len();
    let mut pos: u32 = 0;
    let mut next = || -> u32 {
        let v = if pos < n { host::input(pos) } else { 0 };
        pos += 1;
        v
    };

    let f = next() as usize;
    let f = if f > 8 { 8 } else { f };
    // kind: 0 unsigned, 1 signed, 2 reserved
    let mut kind = [0u8; 8];
    let mut width = [0u32; 8];
    let mut total_w: u32 = 0;
    for i in 0..f {
        let d = next();
        if d >= 129 {
            kind[i] = 2;
            width[i] = d - 128;
        } else if d >= 65 {
            kind[i] = 1;
            width[i] = d - 64;
        } else {
            kind[i] = 0;
            width[i] = d;
        }
        total_w += width[i];
    }
    let r = next() as usize;
    let r = if r > 12 { 12 } else { r };

    let mut stream = [0u8; 160];
    let mut nbytes: usize = 0;
    while pos < n && nbytes < 160 {
        stream[nbytes] = (next() & 0xFF) as u8;
        nbytes += 1;
    }
    let nbits = (nbytes as u32) * 8;

    let need = (r as u32) * total_w;
    if nbits < need {
        host::output(4294967295);
        let whole = if total_w == 0 { 0 } else { nbits / total_w };
        host::output(whole);
        return;
    }

    // Decode
    let mut vals = [[0u32; 8]; 12];
    let mut bp: u32 = 0;
    for rec in 0..r {
        for fi in 0..f {
            let w = width[fi];
            let mut u: u32 = 0;
            for _ in 0..w {
                let byte = stream[(bp / 8) as usize];
                let bit = (byte >> (7 - (bp % 8))) & 1;
                u = (u << 1) | bit as u32;
                bp += 1;
            }
            vals[rec][fi] = u;
        }
    }

    // Reserved check in stream order
    for rec in 0..r {
        for fi in 0..f {
            if kind[fi] == 2 && vals[rec][fi] != 0 {
                host::output(4294967294);
                host::output(rec as u32);
                host::output(fi as u32);
                return;
            }
        }
    }

    // Ranges
    if r > 0 {
        for fi in 0..f {
            match kind[fi] {
                0 => {
                    let mut mn = u32::MAX;
                    let mut mx = 0u32;
                    for rec in 0..r {
                        let v = vals[rec][fi];
                        if v < mn {
                            mn = v;
                        }
                        if v > mx {
                            mx = v;
                        }
                    }
                    host::output(mn);
                    host::output(mx);
                }
                1 => {
                    let mut mn = i32::MAX;
                    let mut mx = i32::MIN;
                    for rec in 0..r {
                        let v = to_signed(vals[rec][fi], width[fi]);
                        if v < mn {
                            mn = v;
                        }
                        if v > mx {
                            mx = v;
                        }
                    }
                    host::output(mn as u32);
                    host::output(mx as u32);
                }
                _ => {}
            }
        }
    }

    // Repack
    let mut out = [0u8; 168];
    let mut ob: usize = 0;
    let mut prev = [0u32; 8];
    for rec in 0..r {
        let mut fi = f;
        while fi > 0 {
            fi -= 1;
            if kind[fi] == 2 {
                continue;
            }
            let w = width[fi];
            let m = mask_of(w);
            let u = vals[rec][fi];
            let d = u.wrapping_sub(prev[fi]) & m;
            prev[fi] = u;
            let z = if kind[fi] == 1 {
                if (d >> (w - 1)) & 1 == 1 {
                    (d.wrapping_mul(2) ^ m) & m
                } else {
                    d.wrapping_mul(2) & m
                }
            } else {
                d
            };
            for b in 0..w {
                let bit = ((z >> b) & 1) as u8;
                if bit == 1 && ob / 8 < out.len() {
                    out[ob / 8] |= 1 << (ob % 8);
                }
                ob += 1;
            }
        }
    }
    let count = (ob + 7) / 8;
    for i in 0..count {
        host::output(out[i] as u32);
    }
    host::output(count as u32);
}
