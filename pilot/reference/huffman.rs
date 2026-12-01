/// Why decoding stopped early.
#[derive(Debug, Clone, Copy)]
enum Stop {
    NoCode = 2,
    OutOfBits = 3,
}

/// A code: one length per symbol (0 = no code) and the canonical code words.
struct Code {
    lens: Vec<u32>,
    codes: Vec<u32>,
}

impl Code {
    /// The canonical code for `lens`, in DEFLATE order (by length, then symbol).
    fn canonical(lens: &[u32]) -> Code {
        let longest = lens.iter().copied().max().unwrap_or(0) as usize;
        let mut bl = vec![0u32; longest + 1];
        for &l in lens {
            if l > 0 {
                bl[l as usize] += 1;
            }
        }
        let mut next = vec![0u32; longest + 1];
        let mut code = 0u32;
        for l in 1..=longest {
            code = (code + bl[l - 1]) << 1;
            next[l] = code;
        }
        let mut codes = Vec::with_capacity(lens.len());
        for &l in lens {
            if l == 0 {
                codes.push(0);
            } else {
                codes.push(next[l as usize]);
                next[l as usize] += 1;
            }
        }
        Code {
            lens: lens.to_vec(),
            codes,
        }
    }

    /// The symbol whose code is the `k` bits `c`, if any.
    fn symbol(&self, c: u32, k: u32) -> Option<usize> {
        (0..self.lens.len()).find(|&s| self.lens[s] == k && self.codes[s] == c)
    }

    /// Whether some longer code starts with the `k` bits `c`.
    fn is_prefix(&self, c: u32, k: u32) -> bool {
        (0..self.lens.len()).any(|s| self.lens[s] > k && self.codes[s] >> (self.lens[s] - k) == c)
    }
}

struct BitReader<'a> {
    bytes: &'a [u32],
    pos: usize,
}

impl<'a> BitReader<'a> {
    fn new(bytes: &'a [u32]) -> Self {
        BitReader { bytes, pos: 0 }
    }

    fn total(&self) -> usize {
        self.bytes.len() * 8
    }

    fn bit(&mut self) -> Result<u32, Stop> {
        if self.pos >= self.total() {
            return Err(Stop::OutOfBits);
        }
        let b = (self.bytes[self.pos / 8] >> (7 - self.pos % 8)) & 1;
        self.pos += 1;
        Ok(b)
    }

    fn decode(&mut self, code: &Code) -> Result<usize, Stop> {
        let (mut c, mut k) = (0u32, 0u32);
        loop {
            c = (c << 1) | self.bit()?;
            k += 1;
            if let Some(s) = code.symbol(c, k) {
                return Ok(s);
            }
            if !code.is_prefix(c, k) {
                return Err(Stop::NoCode);
            }
        }
    }
}

#[derive(Default)]
struct BitWriter {
    bytes: Vec<u32>,
    used: usize,
}

impl BitWriter {
    fn write(&mut self, code: u32, len: u32) {
        for j in (0..len).rev() {
            if self.used % 8 == 0 {
                self.bytes.push(0);
            }
            if (code >> j) & 1 == 1 {
                *self.bytes.last_mut().unwrap() |= 1 << (7 - self.used % 8);
            }
            self.used += 1;
        }
    }
}

/// Huffman lengths from frequencies; ties go to the smaller id, new nodes are 16, 17, ...
fn huffman_lengths(freq: &[u32]) -> Vec<u32> {
    let n = freq.len();
    let mut lens = vec![0u32; n];
    let mut nodes: Vec<(u32, usize)> = (0..n)
        .filter(|&s| freq[s] > 0)
        .map(|s| (freq[s], s))
        .collect();
    if nodes.is_empty() {
        return lens;
    }
    if nodes.len() == 1 {
        lens[nodes[0].1] = 1;
        return lens;
    }
    let mut parent = vec![None; 16 + n];
    let mut next_id = 16;
    while nodes.len() > 1 {
        nodes.sort();
        let a = nodes.remove(0);
        let b = nodes.remove(0);
        parent[a.1] = Some(next_id);
        parent[b.1] = Some(next_id);
        nodes.push((a.0 + b.0, next_id));
        next_id += 1;
    }
    for s in 0..n {
        if freq[s] > 0 {
            let mut depth = 0;
            let mut v = s;
            while let Some(p) = parent[v] {
                v = p;
                depth += 1;
            }
            lens[s] = depth;
        }
    }
    lens
}

fn run(input: &[u32]) -> Result<(), Stop> {
    let n = input[0] as usize;
    let lens = &input[1..1 + n];
    let count = input[1 + n];
    let stream = &input[2 + n..];

    let code = Code::canonical(lens);
    let mut reader = BitReader::new(stream);
    let mut decoded = Vec::new();
    for _ in 0..count {
        let s = reader.decode(&code)?;
        host::output(s as u32);
        decoded.push(s);
    }
    host::output(0);
    host::output((reader.total() - reader.pos) as u32);

    let mut freq = vec![0u32; n];
    for &s in &decoded {
        freq[s] += 1;
    }
    let new_lens = huffman_lengths(&freq);
    for &l in &new_lens {
        host::output(l);
    }
    let total: u32 = freq.iter().zip(&new_lens).map(|(f, l)| f * l).sum();
    host::output(total);

    let new_code = Code::canonical(&new_lens);
    let mut writer = BitWriter::default();
    for &s in &decoded {
        writer.write(new_code.codes[s], new_code.lens[s]);
    }
    for &b in &writer.bytes {
        host::output(b);
    }
    host::output(writer.bytes.len() as u32);
    Ok(())
}

fn main() {
    let input: Vec<u32> = (0..host::input_len()).map(host::input).collect();
    let n = input[0] as usize;
    let lens = &input[1..1 + n];
    let count = input[1 + n];
    let kraft: u32 = lens.iter().filter(|&&l| l > 0).map(|&l| 1 << (7 - l)).sum();
    if kraft > 128 {
        host::output(1);
        return;
    }
    if kraft == 0 && count > 0 {
        host::output(4);
        return;
    }
    if let Err(stop) = run(&input) {
        host::output(stop as u32);
    }
}
