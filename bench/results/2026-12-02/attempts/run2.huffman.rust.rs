fn canonical(lens: &[u32]) -> Vec<u64> {
    let mut maxl = 0usize;
    for &l in lens {
        if l as usize > maxl {
            maxl = l as usize;
        }
    }
    let mut bl = vec![0u64; maxl + 2];
    for &l in lens {
        if l > 0 {
            bl[l as usize] += 1;
        }
    }
    let mut next = vec![0u64; maxl + 2];
    let mut code: u64 = 0;
    for l in 1..=maxl {
        code = (code + bl[l - 1]) * 2;
        next[l] = code;
    }
    let mut codes = vec![0u64; lens.len()];
    for (s, &l) in lens.iter().enumerate() {
        if l > 0 {
            codes[s] = next[l as usize];
            next[l as usize] += 1;
        }
    }
    codes
}

fn main() {
    let total = host::input_len();
    let mut all: Vec<u32> = Vec::new();
    for i in 0..total {
        all.push(host::input(i));
    }
    let mut pos: usize = 0;
    let n = if pos < all.len() { all[pos] as usize } else { 0 };
    pos += 1;
    let mut lens = vec![0u32; n];
    for i in 0..n {
        lens[i] = if pos < all.len() { all[pos] } else { 0 };
        pos += 1;
    }
    let count = if pos < all.len() { all[pos] as usize } else { 0 };
    pos += 1;
    let mut stream: Vec<u32> = Vec::new();
    while pos < all.len() {
        stream.push(all[pos] & 255);
        pos += 1;
    }

    // Checks
    let mut k: u32 = 0;
    let mut any = false;
    for &l in &lens {
        if l > 0 {
            k += 1u32 << (7 - l);
            any = true;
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

    let codes = canonical(&lens);
    let total_bits = stream.len() * 8;
    let mut bitpos = 0usize;
    let mut decoded: Vec<usize> = Vec::new();
    for _ in 0..count {
        let mut acc: u64 = 0;
        let mut len: u32 = 0;
        loop {
            if bitpos >= total_bits {
                host::output(3);
                return;
            }
            let byte = stream[bitpos / 8];
            let bit = (byte >> (7 - (bitpos % 8))) & 1;
            bitpos += 1;
            acc = acc * 2 + bit as u64;
            len += 1;
            let mut found: Option<usize> = None;
            let mut prefix = false;
            for s in 0..n {
                let l = lens[s];
                if l == 0 {
                    continue;
                }
                if l == len && codes[s] == acc {
                    found = Some(s);
                    break;
                }
                if l > len && (codes[s] >> (l - len)) == acc {
                    prefix = true;
                }
            }
            if let Some(s) = found {
                host::output(s as u32);
                decoded.push(s);
                break;
            }
            if !prefix {
                host::output(2);
                return;
            }
        }
    }
    host::output(0);
    host::output((total_bits - bitpos) as u32);

    // New code
    let mut freq = vec![0u64; n];
    for &s in &decoded {
        freq[s] += 1;
    }
    // nodes: weight, id, alive, parent
    let mut weight: Vec<u64> = Vec::new();
    let mut ids: Vec<u64> = Vec::new();
    let mut alive: Vec<bool> = Vec::new();
    let mut parent: Vec<Option<usize>> = Vec::new();
    let mut leaf_idx: Vec<Option<usize>> = vec![None; n];
    for s in 0..n {
        if freq[s] > 0 {
            leaf_idx[s] = Some(weight.len());
            weight.push(freq[s]);
            ids.push(s as u64);
            alive.push(true);
            parent.push(None);
        }
    }
    let leaves = weight.len();
    let mut next_id: u64 = 16;
    let mut alive_count = leaves;
    while alive_count > 1 {
        let mut pick = |weight: &Vec<u64>, ids: &Vec<u64>, alive: &mut Vec<bool>| -> usize {
            let mut best: Option<usize> = None;
            for i in 0..weight.len() {
                if !alive[i] {
                    continue;
                }
                match best {
                    None => best = Some(i),
                    Some(b) => {
                        if (weight[i], ids[i]) < (weight[b], ids[b]) {
                            best = Some(i);
                        }
                    }
                }
            }
            let b = best.unwrap();
            alive[b] = false;
            b
        };
        let a = pick(&weight, &ids, &mut alive);
        let b = pick(&weight, &ids, &mut alive);
        let ni = weight.len();
        let w = weight[a] + weight[b];
        weight.push(w);
        ids.push(next_id);
        next_id += 1;
        alive.push(true);
        parent.push(None);
        parent[a] = Some(ni);
        parent[b] = Some(ni);
        alive_count -= 1;
    }
    let mut newlens = vec![0u32; n];
    for s in 0..n {
        if let Some(li) = leaf_idx[s] {
            if leaves == 1 {
                newlens[s] = 1;
            } else {
                let mut d = 0u32;
                let mut cur = li;
                while let Some(p) = parent[cur] {
                    d += 1;
                    cur = p;
                }
                newlens[s] = d;
            }
        }
    }
    let mut totbits: u64 = 0;
    for s in 0..n {
        host::output(newlens[s]);
        totbits += freq[s] * newlens[s] as u64;
    }
    host::output(totbits as u32);

    // Encoding
    let ncodes = canonical(&newlens);
    let mut cur: u32 = 0;
    let mut nb: u32 = 0;
    let mut bytes: u32 = 0;
    for &s in &decoded {
        let l = newlens[s];
        let c = ncodes[s];
        for i in (0..l).rev() {
            let bit = ((c >> i) & 1) as u32;
            cur = cur * 2 + bit;
            nb += 1;
            if nb == 8 {
                host::output(cur);
                bytes += 1;
                cur = 0;
                nb = 0;
            }
        }
    }
    if nb > 0 {
        cur <<= 8 - nb;
        host::output(cur);
        bytes += 1;
    }
    host::output(bytes);
}
