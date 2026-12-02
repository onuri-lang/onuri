#[derive(Clone, Copy, PartialEq)]
enum Tk {
    Num(u32),
    Over,
    Var(u8),
    Op(u8),
    Bad,
    End,
}

#[derive(Clone, Copy)]
struct Tok {
    k: Tk,
    pos: u32,
}

enum Node {
    Num(u32),
    Var(u8, u32),
    Un(u8, Box<Node>),
    Bin(u8, u32, Box<Node>, Box<Node>),
}

fn tokenize(b: &[u8], s: usize, e: usize) -> Vec<Tok> {
    let mut t = Vec::new();
    let mut i = s;
    while i < e {
        let c = b[i];
        if c == b' ' {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() {
            let st = i;
            let mut v: u64 = 0;
            while i < e && b[i].is_ascii_digit() {
                v = v * 10 + (b[i] - b'0') as u64;
                if v > 0xFFFF_FFFF {
                    v = 0x1_0000_0000;
                }
                i += 1;
            }
            if v > 0xFFFF_FFFF {
                t.push(Tok { k: Tk::Over, pos: st as u32 });
                return t;
            }
            t.push(Tok { k: Tk::Num(v as u32), pos: st as u32 });
            continue;
        }
        if c >= b'a' && c <= b'z' {
            t.push(Tok { k: Tk::Var(c - b'a'), pos: i as u32 });
            i += 1;
            continue;
        }
        match c {
            b'|' | b'^' | b'&' | b'+' | b'-' | b'*' | b'/' | b'%' | b'~' | b'(' | b')' | b'=' => {
                t.push(Tok { k: Tk::Op(c), pos: i as u32 });
                i += 1;
            }
            b'<' | b'>' => {
                if i + 1 < e && b[i + 1] == c {
                    t.push(Tok { k: Tk::Op(c), pos: i as u32 });
                    i += 2;
                } else {
                    t.push(Tok { k: Tk::Bad, pos: i as u32 });
                    return t;
                }
            }
            _ => {
                t.push(Tok { k: Tk::Bad, pos: i as u32 });
                return t;
            }
        }
    }
    t.push(Tok { k: Tk::End, pos: e as u32 });
    t
}

struct P<'a> {
    t: &'a [Tok],
    i: usize,
}

type Err = (u32, u32);

fn err_of(t: Tok) -> Err {
    match t.k {
        Tk::Over => (2, t.pos),
        _ => (1, t.pos),
    }
}

const LEVELS: [&[u8]; 6] = [b"|", b"^", b"&", b"<>", b"+-", b"*/%"];

impl<'a> P<'a> {
    fn peek(&self) -> Tok {
        self.t[self.i]
    }
    fn bin(&mut self, lv: usize) -> Result<Node, Err> {
        if lv == LEVELS.len() {
            return self.unary();
        }
        let mut left = self.bin(lv + 1)?;
        loop {
            let tk = self.peek();
            if let Tk::Op(c) = tk.k {
                if LEVELS[lv].contains(&c) {
                    self.i += 1;
                    let right = self.bin(lv + 1)?;
                    left = Node::Bin(c, tk.pos, Box::new(left), Box::new(right));
                    continue;
                }
            }
            break;
        }
        Ok(left)
    }
    fn unary(&mut self) -> Result<Node, Err> {
        let tk = self.peek();
        if let Tk::Op(c) = tk.k {
            if c == b'-' || c == b'~' {
                self.i += 1;
                let inner = self.unary()?;
                return Ok(Node::Un(c, Box::new(inner)));
            }
        }
        self.primary()
    }
    fn primary(&mut self) -> Result<Node, Err> {
        let tk = self.peek();
        match tk.k {
            Tk::Num(v) => {
                self.i += 1;
                Ok(Node::Num(v))
            }
            Tk::Var(v) => {
                self.i += 1;
                Ok(Node::Var(v, tk.pos))
            }
            Tk::Op(b'(') => {
                self.i += 1;
                let e = self.bin(0)?;
                let t2 = self.peek();
                if t2.k == Tk::Op(b')') {
                    self.i += 1;
                    Ok(e)
                } else {
                    Err(err_of(t2))
                }
            }
            _ => Err(err_of(tk)),
        }
    }
}

fn eval(n: &Node, vars: &[Option<u32>; 26]) -> Result<u32, Err> {
    match n {
        Node::Num(v) => Ok(*v),
        Node::Var(v, p) => match vars[*v as usize] {
            Some(x) => Ok(x),
            None => Err((3, *p)),
        },
        Node::Un(c, inner) => {
            let x = eval(inner, vars)?;
            Ok(if *c == b'-' { x.wrapping_neg() } else { !x })
        }
        Node::Bin(c, p, l, r) => {
            let a = eval(l, vars)?;
            let b = eval(r, vars)?;
            Ok(match *c {
                b'|' => a | b,
                b'^' => a ^ b,
                b'&' => a & b,
                b'<' => {
                    if b >= 32 {
                        0
                    } else {
                        a << b
                    }
                }
                b'>' => {
                    if b >= 32 {
                        0
                    } else {
                        a >> b
                    }
                }
                b'+' => a.wrapping_add(b),
                b'-' => a.wrapping_sub(b),
                b'*' => a.wrapping_mul(b),
                b'/' => {
                    if b == 0 {
                        return Err((4, *p));
                    }
                    a / b
                }
                b'%' => {
                    if b == 0 {
                        return Err((4, *p));
                    }
                    a % b
                }
                _ => 0,
            })
        }
    }
}

fn main() {
    let n = host::input_len() as usize;
    let mut b: Vec<u8> = Vec::with_capacity(n);
    for i in 0..n {
        b.push(host::input(i as u32) as u8);
    }
    let mut vars: [Option<u32>; 26] = [None; 26];
    let mut ok_count: u32 = 0;
    let mut s = 0usize;
    while s <= n {
        let mut e = s;
        while e < n && b[e] != b';' && b[e] != b'\n' {
            e += 1;
        }
        let empty = b[s..e].iter().all(|&c| c == b' ');
        if !empty {
            let toks = tokenize(&b, s, e);
            let mut assign: Option<u8> = None;
            let mut start = 0;
            if toks.len() >= 2 {
                if let (Tk::Var(v), Tk::Op(b'=')) = (toks[0].k, toks[1].k) {
                    assign = Some(v);
                    start = 2;
                }
            }
            let mut p = P { t: &toks, i: start };
            let parsed = match p.bin(0) {
                Ok(node) => {
                    let t = p.peek();
                    if t.k == Tk::End {
                        Ok(node)
                    } else {
                        Err(err_of(t))
                    }
                }
                Err(er) => Err(er),
            };
            let res = match parsed {
                Ok(node) => eval(&node, &vars),
                Err(er) => Err(er),
            };
            match res {
                Ok(v) => {
                    ok_count += 1;
                    match assign {
                        Some(var) => vars[var as usize] = Some(v),
                        None => {
                            host::output(0);
                            host::output(v);
                        }
                    }
                }
                Err((code, pos)) => {
                    host::output(1);
                    host::output(code);
                    host::output(pos);
                }
            }
        }
        s = e + 1;
    }
    host::output(ok_count);
}
