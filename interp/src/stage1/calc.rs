//! Stage-1 task `calc`: a calculator with variables, operator precedence and exact error
//! positions (a parser; errors found by a full parse before evaluation, then left to right).

use crate::bench::{Task, build};
use crate::pilot::Lcg;

pub static TASK: Task = Task {
    name: "calc",
    text: include_str!("../../../pilot/tasks/calc.md"),
    cases,
    expected: calc,
    trace: None,
    no_heap: false,
    contract: None,
};

/// Whether a case is within the limits the task text states.
pub fn within(c: &[u32]) -> bool {
    c.len() <= 200 && c.iter().all(|&b| b < 128)
}

/// Plausible mistakes in the Onuri reference (`from`, `to`); each must fail the grader.
pub const MUTATIONS: &[(&str, &str)] = &[
    // Shifts by 32 or more give 0, not the shift modulo 32.
    (
        "if r >= 32u32 { return 0u32; }",
        "if r >= 64u32 { return 0u32; }",
    ),
    // Shifts binding tighter than `+` and `-` (the levels swapped).
    (
        "if lvl == 3u32 { return k == 60 || k == 62; }\n    if lvl == 4u32 { return k == 43 || k == 45; }",
        "if lvl == 3u32 { return k == 43 || k == 45; }\n    if lvl == 4u32 { return k == 60 || k == 62; }",
    ),
    // A variable without a value read as 0.
    ("if p.eval { return Err(Fail { code: 3, pos: pos }); }", ""),
    // Evaluation errors reported before parse errors (no separate parse pass).
    (
        "let parsed = run(&mut p, false);",
        "let parsed = run(&mut p, true);",
    ),
    // The end-of-statement position is the separator, not one past it.
    ("p.tpos[p.ntok] = e;", "p.tpos[p.ntok] = e + 1;"),
];

fn b(s: &str) -> Vec<u32> {
    s.bytes().map(u32::from).collect()
}

fn cases(hidden: bool) -> Vec<Vec<u32>> {
    build(
        "calc",
        hidden,
        [b("x=5;x*2+1;y"), b("-1 >> 28\n7/(1-1)")],
        || {
            [
                "",
                " ; ;\n\n",
                "a=4294967295;a+1;-a;~0;5%0;a*a",
                "99999999999+(;4294967295;4294967296",
                "1 2;(1;1 < 2;x == 1;q = 3 = 4;3 = 4;=",
                "1/0+z;z+1/0;z=2;1/(z-2)+w;(8%z)/0",
                "x=1;x=x+zz;x;A=1;b\t;b=2;b",
                "1<<32;1<<31;256>>8;2>>33;1<<31<<1;-1>>31;3<<-1",
                "1|2^3&4<<1+2*3;((1|2)^3)&4;--3;~-1;-~0;7-2-1;100/7/2;100%7%3",
                "a=7\nb=a*a*a*a*a*a*a*a*a*a*a*a*a*a*a*a*a*a*a\nb;b-b*b;(b",
                "c=1;c=c+c;c=c+c;c=c+c;c;d=c<<c;d;e=d/c/c%5;e|(d^c)&255;f",
                "( ( 1 ) ) ;()\n(\n)\n1+\n+1\n-\n~(-(~2))\n12 34",
            ]
            .map(b)
            .to_vec()
        },
        seeded,
    )
}

/// A random expression (depth at most `d`).
fn expr(rng: &mut Lcg, d: u32, s: &mut String) {
    let sp = |rng: &mut Lcg, s: &mut String| {
        if rng.next(4) == 0 {
            s.push(' ');
        }
    };
    if d == 0 || rng.next(3) == 0 {
        match rng.next(10) {
            0..=3 => s.push_str(&rng.next(20).to_string()),
            4 => s.push_str(&any_small(rng).to_string()),
            5..=8 => s.push((b'a' + rng.next(5) as u8) as char),
            _ => {
                s.push(['-', '~'][rng.next(2) as usize]);
                expr(rng, d.saturating_sub(1), s);
            }
        }
        return;
    }
    if rng.next(4) == 0 {
        s.push('(');
        expr(rng, d - 1, s);
        s.push(')');
        return;
    }
    expr(rng, d - 1, s);
    sp(rng, s);
    let op = ["|", "^", "&", "<<", ">>", "+", "-", "*", "/", "%"][rng.next(10) as usize];
    s.push_str(op);
    sp(rng, s);
    expr(rng, d - 1, s);
}

/// A number for the generated programs: mostly small, sometimes at the limits.
fn any_small(rng: &mut Lcg) -> u64 {
    match rng.next(8) {
        0 => [4294967295, 4294967296, 65536, 0, 31, 32][rng.next(6) as usize],
        _ => rng.next(300) as u64,
    }
}

fn seeded(rng: &mut Lcg) -> Vec<u32> {
    let mut out = String::new();
    // Most variables get a value first, so evaluation (not only checking) is exercised.
    for v in ["a", "b", "c", "d"] {
        if rng.next(4) != 0 {
            out.push_str(&format!("{v}={};", any_small(rng)));
        }
    }
    loop {
        let mut st = String::new();
        if rng.next(5) < 2 {
            st.push((b'a' + rng.next(5) as u8) as char);
            st.push_str([" = ", "=", "= "][rng.next(3) as usize]);
        }
        let depth = 1 + rng.next(3);
        expr(rng, depth, &mut st);
        if rng.next(4) == 0 && !st.is_empty() {
            // Corrupt the statement: insert or delete one character.
            let at = rng.next(st.len() as u32 + 1) as usize;
            if rng.next(2) == 0 {
                let c = [')', '(', '+', '=', '<', '?', 'A', ' ', '0', 'b'][rng.next(10) as usize];
                st.insert(at, c);
            } else if at < st.len() {
                st.remove(at);
            }
        }
        let sep = ["; ", ";", "\n"][rng.next(3) as usize];
        if out.len() + st.len() + sep.len() > 200 {
            break;
        }
        out.push_str(&st);
        out.push_str(sep);
        if rng.next(8) == 0 {
            break;
        }
    }
    b(out.trim_end_matches(['\n', ';', ' ']))
}

// The reference.

const NUM: u8 = b'0';
const VAR: u8 = b'a';
const SHL: u8 = b'<';
const SHR: u8 = b'>';
const END: u8 = b'$';
const BAD: u8 = b'!'; // a lexical error; `val` holds its code

#[derive(Clone, Copy)]
struct Tok {
    kind: u8,
    val: u32,
    pos: u32,
}

struct Parser<'a> {
    toks: Vec<Tok>,
    at: usize,
    eval: bool,
    vars: &'a [Option<u32>; 26],
}

type Fail = (u32, u32); // (code, position)

fn tokens(src: &[u32], s: usize, e: usize) -> Vec<Tok> {
    let mut t = Vec::new();
    let mut i = s;
    while i < e {
        let c = src[i] as u8;
        let pos = i as u32;
        if c == b' ' {
            i += 1;
        } else if c.is_ascii_digit() {
            let mut v: u64 = 0;
            while i < e && (src[i] as u8).is_ascii_digit() {
                v = (v * 10 + (src[i] - 48) as u64).min(1 << 33);
                i += 1;
            }
            if v > u32::MAX as u64 {
                t.push(Tok {
                    kind: BAD,
                    val: 2,
                    pos,
                });
                break;
            }
            t.push(Tok {
                kind: NUM,
                val: v as u32,
                pos,
            });
        } else if c.is_ascii_lowercase() {
            t.push(Tok {
                kind: VAR,
                val: (c - b'a') as u32,
                pos,
            });
            i += 1;
        } else if (c == b'<' || c == b'>') && i + 1 < e && src[i + 1] as u8 == c {
            t.push(Tok {
                kind: c,
                val: 0,
                pos,
            });
            i += 2;
        } else if b"|^&+-*/%~()=".contains(&c) {
            t.push(Tok {
                kind: c,
                val: 0,
                pos,
            });
            i += 1;
        } else {
            t.push(Tok {
                kind: BAD,
                val: 1,
                pos,
            });
            break;
        }
    }
    t.push(Tok {
        kind: END,
        val: 0,
        pos: e as u32,
    });
    t
}

const LEVELS: [&[u8]; 6] = [b"|", b"^", b"&", &[SHL, SHR], b"+-", b"*/%"];

impl Parser<'_> {
    fn tok(&self) -> Tok {
        self.toks[self.at]
    }
    fn fail(&self) -> Fail {
        let t = self.tok();
        (if t.kind == BAD { t.val } else { 1 }, t.pos)
    }
    fn bin(&mut self, lvl: usize) -> Result<u32, Fail> {
        if lvl == LEVELS.len() {
            return self.unary();
        }
        let mut l = self.bin(lvl + 1)?;
        while LEVELS[lvl].contains(&self.tok().kind) {
            let op = self.tok();
            self.at += 1;
            let r = self.bin(lvl + 1)?;
            if !self.eval {
                continue;
            }
            l = match op.kind {
                b'|' => l | r,
                b'^' => l ^ r,
                b'&' => l & r,
                SHL => l.checked_shl(r).unwrap_or(0),
                SHR => l.checked_shr(r).unwrap_or(0),
                b'+' => l.wrapping_add(r),
                b'-' => l.wrapping_sub(r),
                b'*' => l.wrapping_mul(r),
                _ if r == 0 => return Err((4, op.pos)),
                b'/' => l / r,
                _ => l % r,
            };
        }
        Ok(l)
    }
    fn unary(&mut self) -> Result<u32, Fail> {
        let t = self.tok();
        match t.kind {
            b'-' | b'~' => {
                self.at += 1;
                let v = self.unary()?;
                Ok(if t.kind == b'-' { v.wrapping_neg() } else { !v })
            }
            NUM => {
                self.at += 1;
                Ok(t.val)
            }
            VAR => {
                self.at += 1;
                match self.vars[t.val as usize] {
                    Some(v) => Ok(v),
                    None if self.eval => Err((3, t.pos)),
                    None => Ok(0),
                }
            }
            b'(' => {
                self.at += 1;
                let v = self.bin(0)?;
                if self.tok().kind != b')' {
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
        let v = self.bin(0)?;
        if self.tok().kind != END {
            return Err(self.fail());
        }
        Ok(v)
    }
}

fn calc(input: &[u32]) -> Vec<u32> {
    let mut vars = [None; 26];
    let (mut out, mut ok, mut start) = (Vec::new(), 0, 0);
    for i in 0..=input.len() {
        if i < input.len() && input[i] != b';' as u32 && input[i] != b'\n' as u32 {
            continue;
        }
        let toks = tokens(input, start, i);
        start = i + 1;
        if toks.len() == 1 {
            continue; // empty statement
        }
        let assign = toks[0].kind == VAR && toks[1].kind == b'=';
        let name = toks[0].val as usize;
        let mut p = Parser {
            toks,
            at: 0,
            eval: false,
            vars: &vars,
        };
        let r = p.statement(assign).and_then(|_| {
            p.eval = true;
            p.statement(assign)
        });
        match r {
            Err((code, pos)) => out.extend([1, code, pos]),
            Ok(v) => {
                ok += 1;
                if assign {
                    vars[name] = Some(v);
                } else {
                    out.extend([0, v]);
                }
            }
        }
    }
    out.push(ok);
    out
}
