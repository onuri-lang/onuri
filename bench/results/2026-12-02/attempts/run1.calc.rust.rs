#[derive(Clone, Copy, PartialEq, Debug)]
enum Tok {
    Num(u32),
    Var(usize),
    Or,
    Xor,
    And,
    Shl,
    Shr,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Tilde,
    LParen,
    RParen,
    Eq,
    End,
}

type E = (u32, u32);

struct P<'a> {
    s: &'a [u8],
    end: usize,
    pos: usize,
    cur: Tok,
    cur_pos: usize,
    ev: bool,
    vars: &'a mut [Option<u32>; 26],
}

impl<'a> P<'a> {
    fn lex(&mut self) -> Result<(), E> {
        let mut i = self.pos;
        while i < self.end && self.s[i] == b' ' {
            i += 1;
        }
        if i >= self.end {
            self.cur = Tok::End;
            self.cur_pos = self.end;
            self.pos = self.end;
            return Ok(());
        }
        let c = self.s[i];
        self.cur_pos = i;
        if c.is_ascii_digit() {
            let mut j = i;
            let mut val: u64 = 0;
            let mut over = false;
            while j < self.end && self.s[j].is_ascii_digit() {
                if !over {
                    val = val * 10 + (self.s[j] - b'0') as u64;
                    if val > u32::MAX as u64 {
                        over = true;
                    }
                }
                j += 1;
            }
            if over {
                return Err((2, i as u32));
            }
            self.cur = Tok::Num(val as u32);
            self.pos = j;
            return Ok(());
        }
        let mut len = 1;
        let t = match c {
            b'a'..=b'z' => Tok::Var((c - b'a') as usize),
            b'|' => Tok::Or,
            b'^' => Tok::Xor,
            b'&' => Tok::And,
            b'+' => Tok::Plus,
            b'-' => Tok::Minus,
            b'*' => Tok::Star,
            b'/' => Tok::Slash,
            b'%' => Tok::Percent,
            b'~' => Tok::Tilde,
            b'(' => Tok::LParen,
            b')' => Tok::RParen,
            b'=' => Tok::Eq,
            b'<' | b'>' => {
                if i + 1 < self.end && self.s[i + 1] == c {
                    len = 2;
                    if c == b'<' {
                        Tok::Shl
                    } else {
                        Tok::Shr
                    }
                } else {
                    return Err((1, i as u32));
                }
            }
            _ => return Err((1, i as u32)),
        };
        self.cur = t;
        self.pos = i + len;
        Ok(())
    }

    fn unexpected(&self) -> E {
        (1, self.cur_pos as u32)
    }

    fn expr(&mut self) -> Result<u32, E> {
        let mut l = self.xor()?;
        while self.cur == Tok::Or {
            self.lex()?;
            let r = self.xor()?;
            l |= r;
        }
        Ok(l)
    }

    fn xor(&mut self) -> Result<u32, E> {
        let mut l = self.and()?;
        while self.cur == Tok::Xor {
            self.lex()?;
            let r = self.and()?;
            l ^= r;
        }
        Ok(l)
    }

    fn and(&mut self) -> Result<u32, E> {
        let mut l = self.shift()?;
        while self.cur == Tok::And {
            self.lex()?;
            let r = self.shift()?;
            l &= r;
        }
        Ok(l)
    }

    fn shift(&mut self) -> Result<u32, E> {
        let mut l = self.add()?;
        while self.cur == Tok::Shl || self.cur == Tok::Shr {
            let op = self.cur;
            self.lex()?;
            let r = self.add()?;
            l = if r >= 32 {
                0
            } else if op == Tok::Shl {
                l << r
            } else {
                l >> r
            };
        }
        Ok(l)
    }

    fn add(&mut self) -> Result<u32, E> {
        let mut l = self.mul()?;
        while self.cur == Tok::Plus || self.cur == Tok::Minus {
            let op = self.cur;
            self.lex()?;
            let r = self.mul()?;
            l = if op == Tok::Plus {
                l.wrapping_add(r)
            } else {
                l.wrapping_sub(r)
            };
        }
        Ok(l)
    }

    fn mul(&mut self) -> Result<u32, E> {
        let mut l = self.unary()?;
        while self.cur == Tok::Star || self.cur == Tok::Slash || self.cur == Tok::Percent {
            let op = self.cur;
            let op_pos = self.cur_pos;
            self.lex()?;
            let r = self.unary()?;
            l = match op {
                Tok::Star => l.wrapping_mul(r),
                _ => {
                    if r == 0 {
                        if self.ev {
                            return Err((4, op_pos as u32));
                        }
                        0
                    } else if op == Tok::Slash {
                        l / r
                    } else {
                        l % r
                    }
                }
            };
        }
        Ok(l)
    }

    fn unary(&mut self) -> Result<u32, E> {
        match self.cur {
            Tok::Minus => {
                self.lex()?;
                let v = self.unary()?;
                Ok(v.wrapping_neg())
            }
            Tok::Tilde => {
                self.lex()?;
                let v = self.unary()?;
                Ok(!v)
            }
            _ => self.primary(),
        }
    }

    fn primary(&mut self) -> Result<u32, E> {
        match self.cur {
            Tok::Num(n) => {
                self.lex()?;
                Ok(n)
            }
            Tok::Var(k) => {
                let mut v = 0;
                if self.ev {
                    match self.vars[k] {
                        Some(x) => v = x,
                        None => return Err((3, self.cur_pos as u32)),
                    }
                }
                self.lex()?;
                Ok(v)
            }
            Tok::LParen => {
                self.lex()?;
                let v = self.expr()?;
                if self.cur != Tok::RParen {
                    return Err(self.unexpected());
                }
                self.lex()?;
                Ok(v)
            }
            _ => Err(self.unexpected()),
        }
    }

    fn statement(&mut self) -> Result<Option<u32>, E> {
        self.lex()?;
        if let Tok::Var(k) = self.cur {
            let save = (self.pos, self.cur, self.cur_pos);
            self.lex()?;
            if self.cur == Tok::Eq {
                self.lex()?;
                let v = self.expr()?;
                if self.cur != Tok::End {
                    return Err(self.unexpected());
                }
                if self.ev {
                    self.vars[k] = Some(v);
                }
                return Ok(None);
            }
            self.pos = save.0;
            self.cur = save.1;
            self.cur_pos = save.2;
        }
        let v = self.expr()?;
        if self.cur != Tok::End {
            return Err(self.unexpected());
        }
        Ok(Some(v))
    }
}

fn run(s: &[u8], start: usize, end: usize, ev: bool, vars: &mut [Option<u32>; 26]) -> Result<Option<u32>, E> {
    let mut p = P {
        s,
        end,
        pos: start,
        cur: Tok::End,
        cur_pos: start,
        ev,
        vars,
    };
    p.statement()
}

fn main() {
    let n = host::input_len() as usize;
    let mut s: Vec<u8> = Vec::with_capacity(n);
    for i in 0..n {
        s.push(host::input(i as u32) as u8);
    }
    let mut vars: [Option<u32>; 26] = [None; 26];
    let mut count: u32 = 0;
    let mut start = 0usize;
    while start <= n {
        let mut e = start;
        while e < n && s[e] != b';' && s[e] != b'\n' {
            e += 1;
        }
        let empty = s[start..e].iter().all(|&b| b == b' ');
        if !empty {
            match run(&s, start, e, false, &mut vars) {
                Err((c, p)) => {
                    host::output(1);
                    host::output(c);
                    host::output(p);
                }
                Ok(_) => match run(&s, start, e, true, &mut vars) {
                    Err((c, p)) => {
                        host::output(1);
                        host::output(c);
                        host::output(p);
                    }
                    Ok(Some(v)) => {
                        host::output(0);
                        host::output(v);
                        count += 1;
                    }
                    Ok(None) => {
                        count += 1;
                    }
                },
            }
        }
        start = e + 1;
    }
    host::output(count);
}
