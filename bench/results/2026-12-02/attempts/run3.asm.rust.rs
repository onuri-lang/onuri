fn trim(s: &[u8]) -> &[u8] {
    let mut a = 0;
    let mut b = s.len();
    while a < b && s[a] == 32 {
        a += 1;
    }
    while b > a && s[b - 1] == 32 {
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

struct Line {
    label: Option<Vec<u8>>,
    instr: Vec<u8>,
    addr: u32,
}

fn lookup(labels: &[(Vec<u8>, u32, usize)], name: &[u8]) -> Option<(u32, usize)> {
    for (n, v, l) in labels {
        if n.as_slice() == name {
            return Some((*v, *l));
        }
    }
    None
}

fn reg(s: &[u8]) -> Result<u32, u32> {
    if s.len() == 2 && s[0] == b'r' && s[1] >= b'0' && s[1] <= b'7' {
        Ok((s[1] - b'0') as u32)
    } else {
        Err(2)
    }
}

fn imm(s: &[u8], labels: &[(Vec<u8>, u32, usize)]) -> Result<u32, u32> {
    if !s.is_empty() && s[0].is_ascii_digit() {
        let mut v: u64 = 0;
        for &c in s {
            if !c.is_ascii_digit() {
                return Err(1);
            }
            v = v * 10 + (c - b'0') as u64;
            if v > 1000 {
                v = 1000;
            }
        }
        if v > 255 {
            return Err(3);
        }
        Ok(v as u32)
    } else if is_name(s) {
        match lookup(labels, s) {
            None => Err(4),
            Some((v, _)) => {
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

fn lab(s: &[u8], labels: &[(Vec<u8>, u32, usize)]) -> Result<u32, u32> {
    if !is_name(s) {
        return Err(1);
    }
    match lookup(labels, s) {
        None => Err(4),
        Some((v, _)) => Ok(v),
    }
}

fn assemble(
    ln: &Line,
    labels: &[(Vec<u8>, u32, usize)],
) -> Result<u32, u32> {
    let ins = &ln.instr[..];
    let (mn, rest): (&[u8], &[u8]) = match ins.iter().position(|&c| c == 32) {
        Some(p) => (&ins[..p], &ins[p + 1..]),
        None => (ins, &[]),
    };
    let expected = match mn {
        b"halt" | b"nop" => 0,
        b"ldi" | b"mov" | b"jz" => 2,
        b"add" | b"sub" | b"and" | b"or" => 3,
        b"jmp" => 1,
        _ => return Err(1),
    };
    let mut ops: Vec<&[u8]> = Vec::new();
    if rest.iter().any(|&c| c != 32) {
        for part in rest.split(|&c| c == b',') {
            ops.push(trim(part));
        }
    }
    if ops.len() != expected {
        return Err(1);
    }
    match mn {
        b"halt" => Ok(0),
        b"nop" => Ok(0x5000),
        b"ldi" => {
            let d = reg(ops[0])?;
            let i = imm(ops[1], labels)?;
            Ok(0x1000 | d << 8 | i)
        }
        b"add" | b"sub" | b"and" | b"or" => {
            let d = reg(ops[0])?;
            let a = reg(ops[1])?;
            let b = reg(ops[2])?;
            let base = match mn {
                b"add" => 0x2000,
                b"sub" => 0x3000,
                b"and" => 0x4000,
                _ => 0x5000,
            };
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
            let off = v as i64 - (ln.addr as i64 + 1);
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
        let mut s: &[u8] = raw;
        if let Some(p) = s.iter().position(|&c| c == b';') {
            s = &s[..p];
        }
        let (label, instr) = match s.iter().position(|&c| c == b':') {
            Some(p) => (Some(trim(&s[..p]).to_vec()), trim(&s[p + 1..]).to_vec()),
            None => (None, trim(s).to_vec()),
        };
        let a = addr;
        if !instr.is_empty() {
            addr += 1;
        }
        lines.push(Line { label, instr, addr: a });
    }
    let count = addr;

    // labels: (name, value, defining line index)
    let mut labels: Vec<(Vec<u8>, u32, usize)> = Vec::new();
    for (idx, ln) in lines.iter().enumerate() {
        if let Some(l) = &ln.label {
            if is_name(l) && lookup(&labels, l).is_none() {
                labels.push((l.clone(), ln.addr, idx));
            }
        }
    }

    let mut words: Vec<u32> = Vec::new();
    let mut errs: Vec<(u32, u32)> = Vec::new();
    for (idx, ln) in lines.iter().enumerate() {
        let lineno = idx as u32 + 1;
        if let Some(l) = &ln.label {
            if !is_name(l) {
                errs.push((lineno, 1));
                continue;
            }
            if let Some((_, def)) = lookup(&labels, l) {
                if def != idx {
                    errs.push((lineno, 5));
                    continue;
                }
            }
        }
        if ln.instr.is_empty() {
            continue;
        }
        match assemble(ln, &labels) {
            Ok(w) => words.push(w),
            Err(e) => errs.push((lineno, e)),
        }
    }

    if errs.is_empty() {
        for w in &words {
            host::output(*w);
        }
        host::output(count);
    } else {
        host::output(65536);
        for (l, e) in &errs {
            host::output(*l);
            host::output(*e);
        }
        host::output(errs.len() as u32);
    }
}
