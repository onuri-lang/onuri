struct Labels {
    names: [[u8; 8]; 64],
    lens: [usize; 64],
    vals: [u32; 64],
    deflines: [usize; 64],
    cnt: usize,
}

impl Labels {
    fn find(&self, name: &[u8]) -> Option<usize> {
        for i in 0..self.cnt {
            if self.lens[i] == name.len() && &self.names[i][..self.lens[i]] == name {
                return Some(i);
            }
        }
        None
    }
    fn get(&self, name: &[u8]) -> Option<u32> {
        self.find(name).map(|i| self.vals[i])
    }
}

fn trim(s: &[u8]) -> &[u8] {
    let mut a = 0;
    let mut b = s.len();
    while a < b && s[a] == b' ' {
        a += 1;
    }
    while b > a && s[b - 1] == b' ' {
        b -= 1;
    }
    &s[a..b]
}

fn is_name(s: &[u8]) -> bool {
    if s.is_empty() || s.len() > 8 {
        return false;
    }
    if !(s[0] >= b'a' && s[0] <= b'z') {
        return false;
    }
    for &c in &s[1..] {
        if !((c >= b'a' && c <= b'z') || (c >= b'0' && c <= b'9')) {
            return false;
        }
    }
    true
}

fn split_line(line: &[u8]) -> (Option<&[u8]>, &[u8]) {
    let mut end = line.len();
    for i in 0..line.len() {
        if line[i] == b';' {
            end = i;
            break;
        }
    }
    let rest = &line[..end];
    for i in 0..rest.len() {
        if rest[i] == b':' {
            return (Some(trim(&rest[..i])), trim(&rest[i + 1..]));
        }
    }
    (None, trim(rest))
}

fn reg(s: &[u8]) -> Result<u32, u32> {
    if s.len() == 2 && s[0] == b'r' && s[1] >= b'0' && s[1] <= b'7' {
        Ok((s[1] - b'0') as u32)
    } else {
        Err(2)
    }
}

fn imm(s: &[u8], labels: &Labels) -> Result<u32, u32> {
    if !s.is_empty() && s[0].is_ascii_digit() {
        let mut v: u64 = 0;
        for &c in s {
            if !c.is_ascii_digit() {
                return Err(1);
            }
            v = v * 10 + (c - b'0') as u64;
            if v > 100000 {
                v = 100000;
            }
        }
        if v > 255 {
            return Err(3);
        }
        Ok(v as u32)
    } else if is_name(s) {
        match labels.get(s) {
            None => Err(4),
            Some(v) => {
                if v > 255 {
                    Err(3)
                } else {
                    Ok(v)
                }
            }
        }
    } else {
        Err(1)
    }
}

fn lab(s: &[u8], labels: &Labels) -> Result<u32, u32> {
    if !is_name(s) {
        return Err(1);
    }
    match labels.get(s) {
        None => Err(4),
        Some(v) => Ok(v),
    }
}

fn assemble(ins: &[u8], addr: u32, labels: &Labels) -> Result<u32, u32> {
    let mut sp = ins.len();
    for i in 0..ins.len() {
        if ins[i] == b' ' {
            sp = i;
            break;
        }
    }
    let mn = &ins[..sp];
    let rest: &[u8] = if sp < ins.len() { &ins[sp + 1..] } else { &[] };
    let expected = match mn {
        b"halt" | b"nop" => 0,
        b"ldi" | b"mov" | b"jz" => 2,
        b"add" | b"sub" | b"and" | b"or" => 3,
        b"jmp" => 1,
        _ => return Err(1),
    };
    let mut ops: [&[u8]; 3] = [&[], &[], &[]];
    let mut count = 0usize;
    if !trim(rest).is_empty() {
        let mut start = 0;
        for i in 0..=rest.len() {
            if i == rest.len() || rest[i] == b',' {
                if count < 3 {
                    ops[count] = trim(&rest[start..i]);
                }
                count += 1;
                start = i + 1;
            }
        }
    }
    if count != expected {
        return Err(1);
    }
    match mn {
        b"halt" => Ok(0x0000),
        b"nop" => Ok(0x5000),
        b"ldi" => {
            let d = reg(ops[0])?;
            let v = imm(ops[1], labels)?;
            Ok(0x1000 | d << 8 | v)
        }
        b"add" | b"sub" | b"and" | b"or" => {
            let base = match mn {
                b"add" => 0x2000,
                b"sub" => 0x3000,
                b"and" => 0x4000,
                _ => 0x5000,
            };
            let d = reg(ops[0])?;
            let a = reg(ops[1])?;
            let b = reg(ops[2])?;
            Ok(base | d << 8 | a << 4 | b)
        }
        b"mov" => {
            let d = reg(ops[0])?;
            let a = reg(ops[1])?;
            Ok(0x5000 | d << 8 | a << 4 | a)
        }
        b"jmp" => {
            let v = lab(ops[0], labels)?;
            Ok(0x6000 | v)
        }
        b"jz" => {
            let a = reg(ops[0])?;
            let v = lab(ops[1], labels)?;
            let off = v as i64 - (addr as i64 + 1);
            if off < -16 || off > 15 {
                return Err(6);
            }
            Ok(0x7000 | a << 8 | ((off & 31) as u32))
        }
        _ => Err(1),
    }
}

fn main() {
    let total = host::input_len() as usize;
    let n = if total > 1024 { 1024 } else { total };
    let mut buf = [0u8; 1024];
    for i in 0..n {
        buf[i] = host::input(i as u32) as u8;
    }
    let src = &buf[..n];

    let mut labels = Labels {
        names: [[0u8; 8]; 64],
        lens: [0; 64],
        vals: [0; 64],
        deflines: [0; 64],
        cnt: 0,
    };

    // Pass 1: labels
    let mut addr: u32 = 0;
    let mut ln = 0usize;
    for line in src.split(|&b| b == 10) {
        ln += 1;
        let (l, ins) = split_line(line);
        if let Some(l) = l {
            if is_name(l) && labels.find(l).is_none() && labels.cnt < 64 {
                let c = labels.cnt;
                labels.names[c][..l.len()].copy_from_slice(l);
                labels.lens[c] = l.len();
                labels.vals[c] = addr;
                labels.deflines[c] = ln;
                labels.cnt += 1;
            }
        }
        if !ins.is_empty() {
            addr += 1;
        }
    }

    // Pass 2
    let mut words = [0u32; 1100];
    let mut err_line = [0u32; 1100];
    let mut err_code = [0u32; 1100];
    let mut nerr = 0usize;
    let mut addr: u32 = 0;
    let mut ln = 0usize;
    for line in src.split(|&b| b == 10) {
        ln += 1;
        let (l, ins) = split_line(line);
        let mut err = 0u32;
        if let Some(l) = l {
            if !is_name(l) {
                err = 1;
            } else if let Some(i) = labels.find(l) {
                if labels.deflines[i] != ln {
                    err = 5;
                }
            }
        }
        if !ins.is_empty() {
            let a = addr;
            addr += 1;
            if err == 0 {
                match assemble(ins, a, &labels) {
                    Ok(w) => {
                        if (a as usize) < words.len() {
                            words[a as usize] = w;
                        }
                    }
                    Err(e) => err = e,
                }
            }
        }
        if err != 0 && nerr < err_line.len() {
            err_line[nerr] = ln as u32;
            err_code[nerr] = err;
            nerr += 1;
        }
    }

    if nerr == 0 {
        for i in 0..addr as usize {
            host::output(words[i]);
        }
        host::output(addr);
    } else {
        host::output(65536);
        for i in 0..nerr {
            host::output(err_line[i]);
            host::output(err_code[i]);
        }
        host::output(nerr as u32);
    }
}
