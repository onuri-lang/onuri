#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Num(u32),
    Var(usize),
    Op(Op),
    LParen,
    RParen,
    Assign,
    Bad(u32),
    End,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Op {
    Or,
    Xor,
    And,
    Shl,
    Shr,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Not,
}

#[derive(Clone, Copy)]
struct Tok {
    kind: Kind,
    pos: u32,
}

/// An error: (code, position).
type Fail = (u32, u32);

fn tokenize(src: &[u32], start: usize, end: usize) -> Vec<Tok> {
    let mut toks = Vec::new();
    let mut i = start;
    while i < end {
        let c = src[i] as u8;
        let pos = i as u32;
        let kind = match c {
            b' ' => {
                i += 1;
                continue;
            }
            b'0'..=b'9' => {
                let mut v: u64 = 0;
                while i < end && (src[i] as u8).is_ascii_digit() {
                    v = (v * 10 + (src[i] as u64 - 48)).min(u32::MAX as u64 + 1);
                    i += 1;
                }
                if v > u32::MAX as u64 {
                    toks.push(Tok { kind: Kind::Bad(2), pos });
                    break;
                }
                toks.push(Tok { kind: Kind::Num(v as u32), pos });
                continue;
            }
            b'a'..=b'z' => Kind::Var((c - b'a') as usize),
            b'<' | b'>' if i + 1 < end && src[i + 1] as u8 == c => {
                i += 1;
                Kind::Op(if c == b'<' { Op::Shl } else { Op::Shr })
            }
            b'|' => Kind::Op(Op::Or),
            b'^' => Kind::Op(Op::Xor),
            b'&' => Kind::Op(Op::And),
            b'+' => Kind::Op(Op::Add),
            b'-' => Kind::Op(Op::Sub),
            b'*' => Kind::Op(Op::Mul),
            b'/' => Kind::Op(Op::Div),
            b'%' => Kind::Op(Op::Rem),
            b'~' => Kind::Op(Op::Not),
            b'(' => Kind::LParen,
            b')' => Kind::RParen,
            b'=' => Kind::Assign,
            _ => {
                toks.push(Tok { kind: Kind::Bad(1), pos });
                break;
            }
        };
        toks.push(Tok { kind, pos });
        i += 1;
    }
    toks.push(Tok { kind: Kind::End, pos: end as u32 });
    toks
}

/// The precedence level of a binary operator (0 is the lowest).
fn level(op: Op) -> Option<usize> {
    match op {
        Op::Or => Some(0),
        Op::Xor => Some(1),
        Op::And => Some(2),
        Op::Shl | Op::Shr => Some(3),
        Op::Add | Op::Sub => Some(4),
        Op::Mul | Op::Div | Op::Rem => Some(5),
        Op::Not => None,
    }
}

const LEVELS: usize = 6;

struct Parser<'a> {
    toks: &'a [Tok],
    at: usize,
    vars: &'a [Option<u32>; 26],
    eval: bool,
}

impl Parser<'_> {
    fn peek(&self) -> Tok {
        self.toks[self.at]
    }

    fn fail(&self) -> Fail {
        let t = self.peek();
        match t.kind {
            Kind::Bad(code) => (code, t.pos),
            _ => (1, t.pos),
        }
    }

    fn binary(&mut self, lvl: usize) -> Result<u32, Fail> {
        if lvl == LEVELS {
            return self.unary();
        }
        let mut left = self.binary(lvl + 1)?;
        loop {
            let t = self.peek();
            let op = match t.kind {
                Kind::Op(op) if level(op) == Some(lvl) => op,
                _ => return Ok(left),
            };
            self.at += 1;
            let right = self.binary(lvl + 1)?;
            if self.eval {
                left = apply(op, left, right).ok_or((4, t.pos))?;
            }
        }
    }

    fn unary(&mut self) -> Result<u32, Fail> {
        let t = self.peek();
        match t.kind {
            Kind::Op(Op::Sub) => {
                self.at += 1;
                Ok(self.unary()?.wrapping_neg())
            }
            Kind::Op(Op::Not) => {
                self.at += 1;
                Ok(!self.unary()?)
            }
            Kind::Num(v) => {
                self.at += 1;
                Ok(v)
            }
            Kind::Var(i) => {
                self.at += 1;
                match self.vars[i] {
                    Some(v) => Ok(v),
                    None if self.eval => Err((3, t.pos)),
                    None => Ok(0),
                }
            }
            Kind::LParen => {
                self.at += 1;
                let v = self.binary(0)?;
                if self.peek().kind != Kind::RParen {
                    return Err(self.fail());
                }
                self.at += 1;
                Ok(v)
            }
            _ => Err(self.fail()),
        }
    }

    fn statement(&mut self, assign: bool) -> Result<u32, Fail> {
        self.at = if assign { 2 } else { 0 };
        let v = self.binary(0)?;
        if self.peek().kind != Kind::End {
            return Err(self.fail());
        }
        Ok(v)
    }
}

/// `None` on a division or remainder by zero.
fn apply(op: Op, a: u32, b: u32) -> Option<u32> {
    Some(match op {
        Op::Or => a | b,
        Op::Xor => a ^ b,
        Op::And => a & b,
        Op::Shl => a.checked_shl(b).unwrap_or(0),
        Op::Shr => a.checked_shr(b).unwrap_or(0),
        Op::Add => a.wrapping_add(b),
        Op::Sub => a.wrapping_sub(b),
        Op::Mul => a.wrapping_mul(b),
        Op::Div => a.checked_div(b)?,
        Op::Rem => a.checked_rem(b)?,
        Op::Not => unreachable!(),
    })
}

fn run(toks: &[Tok], vars: &[Option<u32>; 26], assign: bool) -> Result<u32, Fail> {
    Parser { toks, at: 0, vars, eval: false }.statement(assign)?;
    Parser { toks, at: 0, vars, eval: true }.statement(assign)
}

fn main() {
    let n = host::input_len() as usize;
    let src: Vec<u32> = (0..n as u32).map(host::input).collect();
    let mut vars = [None; 26];
    let mut good = 0;
    let mut start = 0;
    for i in 0..=n {
        if i < n && src[i] != b';' as u32 && src[i] != b'\n' as u32 {
            continue;
        }
        let toks = tokenize(&src, start, i);
        start = i + 1;
        if toks.len() == 1 {
            continue;
        }
        let target = match (toks[0].kind, toks[1].kind) {
            (Kind::Var(v), Kind::Assign) => Some(v),
            _ => None,
        };
        match run(&toks, &vars, target.is_some()) {
            Err((code, pos)) => {
                host::output(1);
                host::output(code);
                host::output(pos);
            }
            Ok(v) => {
                good += 1;
                match target {
                    Some(t) => vars[t] = Some(v),
                    None => {
                        host::output(0);
                        host::output(v);
                    }
                }
            }
        }
    }
    host::output(good);
}
