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

struct Line<'a> {
    label: Option<&'a [u8]>,
    instr: &'a [u8],
    addr: u32,
}

fn lookup(labels: &Vec<(Vec<u8>, u32)>, n: &[u8]) -> Option<u32> {
    for (k, v) in labels.iter() {
        if k.as_slice() == n {
            return Some(*v);
        }
    }
    None
}

fn parse_reg(s: &[u8]) -> Result<u32, u32> {
    if s.len() == 2 && s[0] == b'r' && s[1] >= b'0' && s[1] <= b'7' {
        Ok((s[1] - b'0') as u32)
    } else {
        Err(2)
    }
}

fn parse_imm(s: &[u8], labels: &Vec<(Vec<u8>, u32)>) -> Result<u32, u32> {
    if !s.is_empty() && s[0].is_ascii_digit() {
        if !s.iter().all(|c| c.is_ascii_digit()) {
            return Err(1);
        }
        let mut i = 0;
        while i < s.len() && s[i] == b'0' {
            i += 1;
        }
        let d = &s[i..];
        if d.len() > 3 {
            return Err(3);
        }
        let mut v: u32 = 0;
        for &c in d {
            v = v * 10 + (c - b'0') as u32;
        }
        if v > 255 {
            return Err(3);
        }
        Ok(v)
    } else if is_name(s) {
        match lookup(labels, s) {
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

fn parse_lab(s: &[u8], labels: &Vec<(Vec<u8>, u32)>) -> Result<u32, u32> {
    if !is_name(s) {
        return Err(1);
    }
    match lookup(labels, s) {
        None => Err(4),
        Some(v) => Ok(v),
    }
}

fn assemble(ins: &[u8], addr: u32, labels: &Vec<(Vec<u8>, u32)>) -> Result<u32, u32> {
    let (mn, rest): (&[u8], &[u8]) = match ins.iter().position(|&c| c == b' ') {
        Some(p) => (&ins[..p], &ins[p + 1..]),
        None => (ins, &ins[ins.len()..]),
    };
    let nops: usize = match mn {
        b"halt" | b"nop" => 0,
        b"ldi" | b"mov" | b"jz" => 2,
        b"add" | b"sub" | b"and" | b"or" => 3,
        b"jmp" => 1,
        _ => return Err(1),
    };
    let mut ops: Vec<&[u8]> = Vec::new();
    if rest.iter().any(|&c| c != b' ') {
        for part in rest.split(|&c| c == b',') {
            ops.push(trim(part));
        }
    }
    if ops.len() != nops {
        return Err(1);
    }
    match mn {
        b"halt" => Ok(0),
        b"nop" => Ok(0x5000),
        b"ldi" => {
            let d = parse_reg(ops[0])?;
            let i = parse_imm(ops[1], labels)?;
            Ok(0x1000 | d << 8 | i)
        }
        b"mov" => {
            let d = parse_reg(ops[0])?;
            let a = parse_reg(ops[1])?;
            Ok(0x5000 | d << 8 | a << 4 | a)
        }
        b"add" | b"sub" | b"and" | b"or" => {
            let base = match mn {
                b"add" => 0x2000,
                b"sub" => 0x3000,
                b"and" => 0x4000,
                _ => 0x5000,
            };
            let d = parse_reg(ops[0])?;
            let a = parse_reg(ops[1])?;
            let b = parse_reg(ops[2])?;
            Ok(base | d << 8 | a << 4 | b)
        }
        b"jmp" => {
            let l = parse_lab(ops[0], labels)?;
            Ok(0x6000 | l)
        }
        b"jz" => {
            let a = parse_reg(ops[0])?;
            let l = parse_lab(ops[1], labels)?;
            let off = l as i64 - (addr as i64 + 1);
            if off < -16 || off > 15 {
                return Err(6);
            }
            Ok(0x7000 | a << 8 | ((off & 31) as u32))
        }
        _ => Err(1),
    }
}

fn main() {
    let n = host::input_len();
    let mut src: Vec<u8> = Vec::new();
    for i in 0..n {
        src.push(host::input(i) as u8);
    }
    let mut lines: Vec<Line> = Vec::new();
    let mut addr: u32 = 0;
    for raw in src.split(|&c| c == 10) {
        let mut l: &[u8] = raw;
        if let Some(p) = l.iter().position(|&c| c == b';') {
            l = &l[..p];
        }
        let (label, instr) = match l.iter().position(|&c| c == b':') {
            Some(p) => (Some(trim(&l[..p])), trim(&l[p + 1..])),
            None => (None, trim(l)),
        };
        lines.push(Line { label, instr, addr });
        if !instr.is_empty() {
            addr += 1;
        }
    }
    let total = addr;

    let mut labels: Vec<(Vec<u8>, u32)> = Vec::new();
    let mut label_err: Vec<u32> = Vec::new();
    for ln in lines.iter() {
        let mut e = 0;
        if let Some(lb) = ln.label {
            if !is_name(lb) {
                e = 1;
            } else if lookup(&labels, lb).is_some() {
                e = 5;
            } else {
                labels.push((lb.to_vec(), ln.addr));
            }
        }
        label_err.push(e);
    }

    let mut words: Vec<u32> = Vec::new();
    let mut errs: Vec<(u32, u32)> = Vec::new();
    for (idx, ln) in lines.iter().enumerate() {
        let lineno = idx as u32 + 1;
        if label_err[idx] != 0 {
            errs.push((lineno, label_err[idx]));
            continue;
        }
        if ln.instr.is_empty() {
            continue;
        }
        match assemble(ln.instr, ln.addr, &labels) {
            Ok(w) => words.push(w),
            Err(e) => errs.push((lineno, e)),
        }
    }

    if errs.is_empty() {
        for &w in words.iter() {
            host::output(w);
        }
        host::output(total);
    } else {
        host::output(65536);
        for &(l, e) in errs.iter() {
            host::output(l);
            host::output(e);
        }
        host::output(errs.len() as u32);
    }
}
