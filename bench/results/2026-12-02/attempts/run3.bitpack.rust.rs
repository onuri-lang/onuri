fn read_bit(base: u32, p: u32) -> u64 {
    let byte = host::input(base + p / 8) & 0xFF;
    ((byte >> (7 - (p % 8))) & 1) as u64
}

struct Writer {
    acc: u32,
    pos: u32,
    count: u32,
}

impl Writer {
    fn put_bit(&mut self, b: u64) {
        if b & 1 == 1 {
            self.acc |= 1 << self.pos;
        }
        self.pos += 1;
        if self.pos == 8 {
            host::output(self.acc);
            self.count += 1;
            self.acc = 0;
            self.pos = 0;
        }
    }
    fn finish(&mut self) {
        if self.pos > 0 {
            host::output(self.acc);
            self.count += 1;
            self.acc = 0;
            self.pos = 0;
        }
    }
}

fn main() {
    let n = host::input_len();
    if n == 0 {
        return;
    }
    let f = host::input(0) as usize;
    let mut kind = [0u8; 8]; // 0 unsigned, 1 signed, 2 reserved
    let mut width = [0u32; 8];
    let mut total_w: u32 = 0;
    for i in 0..f {
        let d = host::input(1 + i as u32);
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
    let r = host::input(1 + f as u32) as usize;
    let base = 2 + f as u32;
    let nbytes = if n > base { n - base } else { 0 };
    let nbits = nbytes as u64 * 8;
    let need = r as u64 * total_w as u64;
    if nbits < need {
        host::output(4294967295);
        let whole = if total_w > 0 { nbits / total_w as u64 } else { 0 };
        host::output(whole as u32);
        return;
    }

    let mut vals = [[0u64; 8]; 12];
    let mut p: u32 = 0;
    for rec in 0..r {
        for fi in 0..f {
            let w = width[fi];
            let mut v: u64 = 0;
            for _ in 0..w {
                v = (v << 1) | read_bit(base, p);
                p += 1;
            }
            vals[rec][fi] = v;
        }
    }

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
            host::output(mn as u32);
            host::output(mx as u32);
        }
    }

    let mut wr = Writer { acc: 0, pos: 0, count: 0 };
    for rec in 0..r {
        for fi in (0..f).rev() {
            if kind[fi] == 2 {
                continue;
            }
            let w = width[fi];
            let mask: u64 = (1u64 << w) - 1;
            let u = vals[rec][fi];
            let prev = if rec == 0 { 0 } else { vals[rec - 1][fi] };
            let d = (u.wrapping_sub(prev)) & mask;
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
                wr.put_bit((z >> b) & 1);
            }
        }
    }
    wr.finish();
    host::output(wr.count);
}
