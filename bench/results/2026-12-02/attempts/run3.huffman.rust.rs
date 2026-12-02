#[allow(unused_unsafe)]
fn inp(i: u32) -> u32 {
    unsafe { host::input(i) }
}

#[allow(unused_unsafe)]
fn inlen() -> u32 {
    unsafe { host::input_len() }
}

#[allow(unused_unsafe)]
fn out(v: u32) {
    unsafe { host::output(v) }
}

fn canonical(lens: &[u32; 16], n: usize) -> [u32; 16] {
    let mut bl = [0u32; 18];
    for s in 0..n {
        let l = lens[s] as usize;
        if l > 0 && l < 18 {
            bl[l] += 1;
        }
    }
    bl[0] = 0;
    let mut next = [0u32; 18];
    let mut code: u32 = 0;
    for l in 1..18 {
        code = (code + bl[l - 1]) << 1;
        next[l] = code;
    }
    let mut codes = [0u32; 16];
    for s in 0..n {
        let l = lens[s] as usize;
        if l > 0 && l < 18 {
            codes[s] = next[l];
            next[l] += 1;
        }
    }
    codes
}

fn main() {
    let total = inlen() as usize;
    if total == 0 {
        return;
    }
    let mut n = inp(0) as usize;
    if n > 16 {
        n = 16;
    }
    let mut lens = [0u32; 16];
    for i in 0..n {
        lens[i] = if 1 + i < total { inp((1 + i) as u32) } else { 0 };
    }
    let count = if n + 1 < total { inp((n + 1) as u32) as usize } else { 0 };
    let sbase = n + 2;
    let nbytes = if total > sbase { total - sbase } else { 0 };
    let nbits = nbytes * 8;

    let mut k: u32 = 0;
    for s in 0..n {
        let l = lens[s];
        if l > 0 && l <= 7 {
            k += 1 << (7 - l);
        }
    }
    if k > 128 {
        out(1);
        return;
    }
    if k == 0 && count > 0 {
        out(4);
        return;
    }

    let codes = canonical(&lens, n);

    let mut decoded = [0u8; 256];
    let mut ndec: usize = 0;
    let mut pos: usize = 0;

    for _ in 0..count {
        let mut cur: u32 = 0;
        let mut l: u32 = 0;
        loop {
            if pos >= nbits {
                out(3);
                return;
            }
            let byte = inp((sbase + pos / 8) as u32);
            let bit = (byte >> (7 - (pos % 8) as u32)) & 1;
            pos += 1;
            cur = cur * 2 + bit;
            l += 1;
            let mut found: Option<usize> = None;
            for s in 0..n {
                if lens[s] == l && codes[s] == cur {
                    found = Some(s);
                    break;
                }
            }
            if let Some(s) = found {
                out(s as u32);
                if ndec < decoded.len() {
                    decoded[ndec] = s as u8;
                    ndec += 1;
                }
                break;
            }
            let mut prefix = false;
            for s in 0..n {
                if lens[s] > l && (codes[s] >> (lens[s] - l)) == cur {
                    prefix = true;
                    break;
                }
            }
            if !prefix {
                out(2);
                return;
            }
        }
    }

    out(0);
    out((nbits - pos) as u32);

    // Frequencies
    let mut freq = [0u32; 16];
    for i in 0..ndec {
        freq[decoded[i] as usize] += 1;
    }

    // Huffman
    let mut weight = [0u32; 40];
    let mut alive = [false; 40];
    let mut parent = [usize::MAX; 40];
    let mut nalive = 0;
    for s in 0..n {
        if freq[s] > 0 {
            weight[s] = freq[s];
            alive[s] = true;
            nalive += 1;
        }
    }
    let mut newlens = [0u32; 16];
    if nalive == 1 {
        for s in 0..n {
            if freq[s] > 0 {
                newlens[s] = 1;
            }
        }
    } else if nalive > 1 {
        let mut next_id = 16usize;
        while nalive > 1 {
            let mut a = usize::MAX;
            for i in 0..next_id {
                if alive[i] && (a == usize::MAX || weight[i] < weight[a]) {
                    a = i;
                }
            }
            alive[a] = false;
            let mut b = usize::MAX;
            for i in 0..next_id {
                if alive[i] && (b == usize::MAX || weight[i] < weight[b]) {
                    b = i;
                }
            }
            alive[b] = false;
            weight[next_id] = weight[a] + weight[b];
            alive[next_id] = true;
            parent[a] = next_id;
            parent[b] = next_id;
            next_id += 1;
            nalive -= 1;
        }
        for s in 0..n {
            if freq[s] > 0 {
                let mut d = 0u32;
                let mut x = s;
                while parent[x] != usize::MAX {
                    x = parent[x];
                    d += 1;
                }
                newlens[s] = d;
            }
        }
    }

    let mut totbits: u32 = 0;
    for s in 0..n {
        out(newlens[s]);
        totbits += freq[s] * newlens[s];
    }
    out(totbits);

    // Encoding
    let ncodes = canonical(&newlens, n);
    let mut acc: u32 = 0;
    let mut nb: u32 = 0;
    let mut bytes_out: u32 = 0;
    for i in 0..ndec {
        let s = decoded[i] as usize;
        let l = newlens[s];
        let c = ncodes[s];
        let mut j = l;
        while j > 0 {
            j -= 1;
            let bit = (c >> j) & 1;
            acc = (acc << 1) | bit;
            nb += 1;
            if nb == 8 {
                out(acc);
                bytes_out += 1;
                acc = 0;
                nb = 0;
            }
        }
    }
    if nb > 0 {
        acc <<= 8 - nb;
        out(acc);
        bytes_out += 1;
    }
    out(bytes_out);
}
