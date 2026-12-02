fn canon(lens: &[u32; 16], n: usize, codes: &mut [u32; 16]) {
    let mut bl = [0u32; 32];
    for s in 0..n {
        if lens[s] > 0 {
            bl[lens[s] as usize] += 1;
        }
    }
    bl[0] = 0;
    let mut next = [0u32; 32];
    let mut code: u32 = 0;
    for l in 1..32 {
        code = (code + bl[l - 1]) * 2;
        next[l] = code;
    }
    for s in 0..n {
        let l = lens[s] as usize;
        if l > 0 {
            codes[s] = next[l];
            next[l] += 1;
        }
    }
}

fn main() {
    let total_in = host::input_len();
    let mut idx: u32 = 0;
    let mut rd = |idx: &mut u32| -> u32 {
        if *idx < total_in {
            let v = host::input(*idx);
            *idx += 1;
            v
        } else {
            *idx += 1;
            0
        }
    };
    let n = rd(&mut idx) as usize;
    let n = if n > 16 { 16 } else { n };
    let mut lens = [0u32; 16];
    for s in 0..n {
        lens[s] = rd(&mut idx);
    }
    let count = rd(&mut idx) as usize;
    let mut stream = [0u8; 64];
    let mut m = 0usize;
    while idx < total_in && m < 64 {
        stream[m] = (host::input(idx) & 0xFF) as u8;
        idx += 1;
        m += 1;
    }

    // Checks
    let mut k: u32 = 0;
    let mut any = false;
    for s in 0..n {
        if lens[s] > 0 {
            any = true;
            k += 1u32 << (7 - lens[s].min(7));
        }
    }
    if k > 128 {
        host::output(1);
        return;
    }
    if !any && count > 0 {
        host::output(4);
        return;
    }

    let mut codes = [0u32; 16];
    canon(&lens, n, &mut codes);

    let total_bits = m * 8;
    let mut pos = 0usize;
    let mut decoded = [0usize; 64];
    let mut freq = [0u32; 16];
    for i in 0..count {
        let mut v: u32 = 0;
        let mut l: u32 = 0;
        loop {
            if pos >= total_bits {
                host::output(3);
                return;
            }
            let bit = (stream[pos / 8] >> (7 - (pos % 8))) & 1;
            pos += 1;
            v = v * 2 + bit as u32;
            l += 1;
            let mut found: Option<usize> = None;
            let mut prefix = false;
            for s in 0..n {
                let sl = lens[s];
                if sl == 0 {
                    continue;
                }
                if sl == l && codes[s] == v {
                    found = Some(s);
                    break;
                }
                if sl > l && (codes[s] >> (sl - l)) == v {
                    prefix = true;
                }
            }
            if let Some(s) = found {
                host::output(s as u32);
                decoded[i] = s;
                freq[s] += 1;
                break;
            }
            if !prefix {
                host::output(2);
                return;
            }
        }
    }
    host::output(0);
    host::output((total_bits - pos) as u32);

    // Huffman
    let mut w = [0u32; 32];
    let mut id = [0u32; 32];
    let mut parent = [usize::MAX; 32];
    let mut alive = [false; 32];
    let mut leaf = [usize::MAX; 16];
    let mut nn = 0usize;
    let mut distinct = 0usize;
    for s in 0..n {
        if freq[s] > 0 {
            w[nn] = freq[s];
            id[nn] = s as u32;
            alive[nn] = true;
            leaf[s] = nn;
            nn += 1;
            distinct += 1;
        }
    }
    let mut alive_cnt = distinct;
    let mut next_id = 16u32;
    while alive_cnt > 1 {
        let mut pick = [usize::MAX; 2];
        for p in 0..2 {
            let mut best = usize::MAX;
            for j in 0..nn {
                if !alive[j] {
                    continue;
                }
                if best == usize::MAX || (w[j], id[j]) < (w[best], id[best]) {
                    best = j;
                }
            }
            alive[best] = false;
            pick[p] = best;
        }
        w[nn] = w[pick[0]] + w[pick[1]];
        id[nn] = next_id;
        next_id += 1;
        alive[nn] = true;
        parent[pick[0]] = nn;
        parent[pick[1]] = nn;
        nn += 1;
        alive_cnt -= 1;
    }
    let mut nl = [0u32; 16];
    for s in 0..n {
        if freq[s] > 0 {
            if distinct == 1 {
                nl[s] = 1;
            } else {
                let mut d = 0u32;
                let mut x = leaf[s];
                while parent[x] != usize::MAX {
                    d += 1;
                    x = parent[x];
                }
                nl[s] = d;
            }
        }
    }
    let mut tot: u32 = 0;
    for s in 0..n {
        host::output(nl[s]);
        tot += freq[s] * nl[s];
    }
    host::output(tot);

    // Encoding
    let mut ncodes = [0u32; 16];
    canon(&nl, n, &mut ncodes);
    let mut out = [0u8; 256];
    let mut bp = 0usize;
    for i in 0..count {
        let s = decoded[i];
        let l = nl[s];
        let c = ncodes[s];
        let mut b = l;
        while b > 0 {
            b -= 1;
            let bit = (c >> b) & 1;
            if bit == 1 {
                out[bp / 8] |= 1 << (7 - (bp % 8));
            }
            bp += 1;
        }
    }
    let nbytes = (bp + 7) / 8;
    for i in 0..nbytes {
        host::output(out[i] as u32);
    }
    host::output(nbytes as u32);
}
