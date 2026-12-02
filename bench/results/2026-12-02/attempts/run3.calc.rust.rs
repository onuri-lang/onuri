#[derive(Clone, Copy)]
struct Tok {
    k: u8, // 0 num, 1 var, 2 op, 3 end, 4 err
    v: u32,
    pos: u32,
}

const EMPTY: Tok = Tok { k: 3, v: 0, pos: 0 };

struct P<'a> {
    toks: &'a [Tok],
    i: usize,
    ev: bool,
    vars: &'a [Option<u32>; 26],
}

type R = Result<u32, (u32, u32)>;

impl<'a> P<'a> {
    fn cur(&self) -> Tok {
        self.toks[self.i]
    }
    fn err_at(&self) -> (u32, u32) {
        let t = self.cur();
        if t.k == 4 {
            (t.v, t.pos)
        } else {
            (1, t.pos)
        }
    }
    fn is_level_op(level: usize, c: u32) -> bool {
        let c = c as u8;
        match level {
            0 => c == b'|',
            1 => c == b'^',
            2 => c == b'&',
            3 => c == b'L' || c == b'R',
            4 => c == b'+' || c == b'-',
            5 => c == b'*' || c == b'/' || c == b'%',
            _ => false,
        }
    }
    fn bin(&mut self, level: usize) -> R {
        if level == 6 {
            return self.unary();
        }
        let mut left = self.bin(level + 1)?;
        loop {
            let t = self.cur();
            if t.k == 2 && Self::is_level_op(level, t.v) {
                self.i += 1;
                let right = self.bin(level + 1)?;
                if self.ev {
                    left = match t.v as u8 {
                        b'|' => left | right,
                        b'^' => left ^ right,
                        b'&' => left & right,
                        b'L' => {
                            if right >= 32 {
                                0
                            } else {
                                left << right
                            }
                        }
                        b'R' => {
                            if right >= 32 {
                                0
                            } else {
                                left >> right
                            }
                        }
                        b'+' => left.wrapping_add(right),
                        b'-' => left.wrapping_sub(right),
                        b'*' => left.wrapping_mul(right),
                        b'/' => {
                            if right == 0 {
                                return Err((4, t.pos));
                            }
                            left / right
                        }
                        b'%' => {
                            if right == 0 {
                                return Err((4, t.pos));
                            }
                            left % right
                        }
                        _ => 0,
                    };
                }
            } else {
                break;
            }
        }
        Ok(left)
    }
    fn unary(&mut self) -> R {
        let t = self.cur();
        if t.k == 2 && (t.v == b'-' as u32 || t.v == b'~' as u32) {
            self.i += 1;
            let v = self.unary()?;
            if t.v == b'-' as u32 {
                Ok(v.wrapping_neg())
            } else {
                Ok(!v)
            }
        } else {
            self.primary()
        }
    }
    fn primary(&mut self) -> R {
        let t = self.cur();
        match t.k {
            0 => {
                self.i += 1;
                Ok(t.v)
            }
            1 => {
                self.i += 1;
                if self.ev {
                    match self.vars[t.v as usize] {
                        Some(v) => Ok(v),
                        None => Err((3, t.pos)),
                    }
                } else {
                    Ok(0)
                }
            }
            2 if t.v == b'(' as u32 => {
                self.i += 1;
                let v = self.bin(0)?;
                let c = self.cur();
                if c.k == 2 && c.v == b')' as u32 {
                    self.i += 1;
                    Ok(v)
                } else {
                    Err(self.err_at())
                }
            }
            _ => Err(self.err_at()),
        }
    }
}

fn tokenize(buf: &[u8], s: usize, e: usize, toks: &mut [Tok; 210]) {
    let mut n = 0usize;
    let mut i = s;
    loop {
        while i < e && buf[i] == b' ' {
            i += 1;
        }
        if i >= e {
            toks[n] = Tok { k: 3, v: 0, pos: e as u32 };
            return;
        }
        let c = buf[i];
        let pos = i as u32;
        if c.is_ascii_digit() {
            let mut val: u64 = 0;
            let mut over = false;
            while i < e && buf[i].is_ascii_digit() {
                if !over {
                    val = val * 10 + (buf[i] - b'0') as u64;
                    if val > 4294967295 {
                        over = true;
                    }
                }
                i += 1;
            }
            if over {
                toks[n] = Tok { k: 4, v: 2, pos };
                return;
            }
            toks[n] = Tok { k: 0, v: val as u32, pos };
            n += 1;
        } else if c.is_ascii_lowercase() {
            toks[n] = Tok { k: 1, v: (c - b'a') as u32, pos };
            n += 1;
            i += 1;
        } else if c == b'<' || c == b'>' {
            if i + 1 < e && buf[i + 1] == c {
                let v = if c == b'<' { b'L' } else { b'R' };
                toks[n] = Tok { k: 2, v: v as u32, pos };
                n += 1;
                i += 2;
            } else {
                toks[n] = Tok { k: 4, v: 1, pos };
                return;
            }
        } else if matches!(
            c,
            b'|' | b'^' | b'&' | b'+' | b'-' | b'*' | b'/' | b'%' | b'~' | b'(' | b')' | b'='
        ) {
            toks[n] = Tok { k: 2, v: c as u32, pos };
            n += 1;
            i += 1;
        } else {
            toks[n] = Tok { k: 4, v: 1, pos };
            return;
        }
    }
}

fn run_stmt(toks: &[Tok], vars: &mut [Option<u32>; 26]) -> Result<Option<u32>, (u32, u32)> {
    let is_assign = toks[0].k == 1 && toks[1].k == 2 && toks[1].v == b'=' as u32;
    let start = if is_assign { 2 } else { 0 };
    // check pass
    {
        let mut p = P { toks, i: start, ev: false, vars };
        p.bin(0)?;
        if p.cur().k != 3 {
            return Err(p.err_at());
        }
    }
    let v = {
        let mut p = P { toks, i: start, ev: true, vars };
        p.bin(0)?
    };
    if is_assign {
        vars[toks[0].v as usize] = Some(v);
        Ok(None)
    } else {
        Ok(Some(v))
    }
}

fn main() {
    let n = host::input_len() as usize;
    let n = if n > 200 { 200 } else { n };
    let mut buf = [0u8; 200];
    for i in 0..n {
        buf[i] = host::input(i as u32) as u8;
    }
    let mut vars: [Option<u32>; 26] = [None; 26];
    let mut toks = [EMPTY; 210];
    let mut ok_count: u32 = 0;
    let mut s = 0usize;
    let mut i = 0usize;
    while i <= n {
        if i == n || buf[i] == b';' || buf[i] == 10 {
            let e = i;
            let mut empty = true;
            for j in s..e {
                if buf[j] != b' ' {
                    empty = false;
                    break;
                }
            }
            if !empty {
                tokenize(&buf, s, e, &mut toks);
                match run_stmt(&toks, &mut vars) {
                    Ok(Some(v)) => {
                        host::output(0);
                        host::output(v);
                        ok_count += 1;
                    }
                    Ok(None) => {
                        ok_count += 1;
                    }
                    Err((code, pos)) => {
                        host::output(1);
                        host::output(code);
                        host::output(pos);
                    }
                }
            }
            s = i + 1;
        }
        i += 1;
    }
    host::output(ok_count);
}
