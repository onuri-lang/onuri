//! Stage-2 build task `regex` (ADR-0010 decision 5): a regular-expression engine over bytes,
//! a parser with 11 positioned syntax errors and a backtracking matcher with leftmost-first
//! priority, captures that a repeat resets, an empty-iteration rule and a step budget. The
//! references are packages of at least 4 files (`pilot/reference/regex/`).
//!
//! This is the grader's model: a recursive-descent parser to a tree and a matcher written in
//! continuation-passing style straight from the text's rules, so that it is easy to check
//! against the text. It copies the captures instead of undoing changes.

use crate::bench::Task;
use crate::pilot::Lcg;

pub static TASK: Task = Task {
    name: "regex",
    text: include_str!("../../../pilot/tasks/regex.md"),
    cases,
    expected,
    trace: None,
    no_heap: false,
    contract: None,
};

/// The most input words a case has (the text's limit).
pub const MAX_INPUT: usize = 200;
const MAX_PATTERN: usize = 40;
const MAX_SUBJECT: usize = 32;
const MAX_SUBJECTS: u32 = 8;
const MAX_BUDGET: u32 = 1000;
const MAX_GROUPS: usize = 9;
const UNSET: u32 = u32::MAX;

// The error codes of the text.
const UNMATCHED_PAREN: u32 = 1;
const UNCLOSED_GROUP: u32 = 2;
const NOTHING_TO_REPEAT: u32 = 3;
const BAD_REPEAT: u32 = 4;
const REPEAT_ORDER: u32 = 5;
const UNCLOSED_CLASS: u32 = 6;
const BAD_RANGE: u32 = 7;
const BAD_ESCAPE: u32 = 8;
const BAD_BACKREF: u32 = 9;
const TOO_MANY_GROUPS: u32 = 10;
const BAD_GROUP: u32 = 11;

type Set = [bool; 256];

enum Node {
    /// One byte from the set (a literal, `.`, a class or a class escape).
    Byte(Box<Set>),
    Start,
    End,
    /// `\b` (true) or `\B` (false).
    Boundary(bool),
    Backref(usize),
    Group(usize, Box<Node>),
    Cat(Vec<Node>),
    Alt(Vec<Node>),
    Rep {
        body: Box<Node>,
        min: u32,
        max: Option<u32>,
        greedy: bool,
        /// The capture groups inside `body`.
        groups: std::ops::RangeInclusive<usize>,
    },
}

/// A syntax error: (code, position).
type Fail = (u32, u32);

struct Parser<'a> {
    p: &'a [u32],
    i: usize,
    groups: usize,
    closed: [bool; MAX_GROUPS + 1],
}

fn set_of(f: impl Fn(u32) -> bool) -> Set {
    std::array::from_fn(|b| f(b as u32))
}

fn word(b: u32) -> bool {
    b == b'_' as u32 || alnum(b)
}

/// `\d \D \w \W \s \S` as a set, if `c` is one of them.
fn class_escape(c: u32) -> Option<Set> {
    let (base, neg): (fn(u32) -> bool, bool) = match c as u8 {
        b'd' => (|b| (48..=57).contains(&b), false),
        b'D' => (|b| (48..=57).contains(&b), true),
        b'w' => (word, false),
        b'W' => (word, true),
        b's' => (|b| b == 32 || (9..=13).contains(&b), false),
        b'S' => (|b| b == 32 || (9..=13).contains(&b), true),
        _ => return None,
    };
    Some(set_of(|b| base(b) != neg))
}

fn control(c: u32) -> Option<u32> {
    match c as u8 {
        b'n' => Some(10),
        b't' => Some(9),
        b'r' => Some(13),
        _ => None,
    }
}

fn alnum(c: u32) -> bool {
    c < 128 && (c as u8).is_ascii_alphanumeric()
}

enum Item {
    One(u32),
    Many(Box<Set>),
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.p.get(self.i).map(|&w| w as u8)
    }
    fn err<T>(code: u32, at: usize) -> Result<T, Fail> {
        Err((code, at as u32))
    }

    fn alt(&mut self) -> Result<Node, Fail> {
        let mut alts = vec![self.cat()?];
        while self.peek() == Some(b'|') {
            self.i += 1;
            alts.push(self.cat()?);
        }
        Ok(if alts.len() == 1 {
            alts.pop().unwrap()
        } else {
            Node::Alt(alts)
        })
    }

    fn cat(&mut self) -> Result<Node, Fail> {
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if c == b'|' || c == b')' {
                break;
            }
            if matches!(c, b'*' | b'+' | b'?' | b'{') {
                return Self::err(NOTHING_TO_REPEAT, self.i);
            }
            let g0 = self.groups;
            let (node, repeatable) = self.atom()?;
            let Some(q) = self
                .peek()
                .filter(|q| matches!(q, b'*' | b'+' | b'?' | b'{'))
            else {
                items.push(node);
                continue;
            };
            if !repeatable {
                return Self::err(NOTHING_TO_REPEAT, self.i);
            }
            let (min, max) = match q {
                b'*' => (0, None),
                b'+' => (1, None),
                b'?' => (0, Some(1)),
                _ => self.braces()?,
            };
            if q != b'{' {
                self.i += 1;
            }
            let greedy = self.peek() != Some(b'?');
            if !greedy {
                self.i += 1;
            }
            items.push(Node::Rep {
                body: Box::new(node),
                min,
                max,
                greedy,
                groups: g0 + 1..=self.groups,
            });
        }
        Ok(Node::Cat(items))
    }

    /// `{m}`, `{m,}` or `{m,n}` at `self.i`; moves past the `}`.
    fn braces(&mut self) -> Result<(u32, Option<u32>), Fail> {
        let at = self.i;
        self.i += 1;
        let m = self.number().ok_or((BAD_REPEAT, at as u32))?;
        let max = match self.peek() {
            Some(b'}') => Some(Some(m)),
            Some(b',') => {
                self.i += 1;
                if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.number().map(Some)
                } else {
                    Some(None)
                }
            }
            _ => None,
        };
        let Some(max) = max.filter(|_| self.peek() == Some(b'}')) else {
            return Self::err(BAD_REPEAT, at);
        };
        self.i += 1;
        if m > 255 || max.is_some_and(|n| n > 255) {
            return Self::err(BAD_REPEAT, at);
        }
        if max.is_some_and(|n| n < m) {
            return Self::err(REPEAT_ORDER, at);
        }
        Ok((m, max))
    }

    /// 1 to 3 decimal digits.
    fn number(&mut self) -> Option<u32> {
        let start = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        let digits = &self.p[start..self.i];
        if digits.is_empty() || digits.len() > 3 {
            return None;
        }
        Some(digits.iter().fold(0, |n, &d| n * 10 + d - 48))
    }

    /// One item and whether a quantifier may follow it.
    fn atom(&mut self) -> Result<(Node, bool), Fail> {
        let at = self.i;
        let c = self.p[at];
        self.i += 1;
        let node = match c as u8 {
            b'(' => {
                let k = if self.peek() == Some(b'?') {
                    if self.p.get(at + 2) != Some(&(b':' as u32)) {
                        return Self::err(BAD_GROUP, at);
                    }
                    self.i += 2;
                    0
                } else {
                    if self.groups == MAX_GROUPS {
                        return Self::err(TOO_MANY_GROUPS, at);
                    }
                    self.groups += 1;
                    self.groups
                };
                let inner = self.alt()?;
                if self.peek() != Some(b')') {
                    return Self::err(UNCLOSED_GROUP, at);
                }
                self.i += 1;
                if k == 0 {
                    inner
                } else {
                    self.closed[k] = true;
                    Node::Group(k, Box::new(inner))
                }
            }
            b'[' => Node::Byte(Box::new(self.class(at)?)),
            b'.' => Node::Byte(Box::new([true; 256])),
            b'^' => return Ok((Node::Start, false)),
            b'$' => return Ok((Node::End, false)),
            b'\\' => {
                let Some(&e) = self.p.get(self.i) else {
                    return Self::err(BAD_ESCAPE, at);
                };
                self.i += 1;
                if let Some(s) = class_escape(e) {
                    Node::Byte(Box::new(s))
                } else if e == b'b' as u32 || e == b'B' as u32 {
                    return Ok((Node::Boundary(e == b'b' as u32), false));
                } else if (49..=57).contains(&e) {
                    let k = (e - 48) as usize;
                    if !self.closed[k] {
                        return Self::err(BAD_BACKREF, at);
                    }
                    Node::Backref(k)
                } else if let Some(b) = control(e) {
                    Node::Byte(Box::new(set_of(|x| x == b)))
                } else if alnum(e) {
                    return Self::err(BAD_ESCAPE, at);
                } else {
                    Node::Byte(Box::new(set_of(|x| x == e)))
                }
            }
            _ => Node::Byte(Box::new(set_of(|x| x == c))),
        };
        Ok((node, true))
    }

    fn class_item(&mut self) -> Result<Item, Fail> {
        let at = self.i;
        let c = self.p[at];
        self.i += 1;
        if c != b'\\' as u32 {
            return Ok(Item::One(c));
        }
        let Some(&e) = self.p.get(self.i) else {
            return Self::err(BAD_ESCAPE, at);
        };
        self.i += 1;
        if let Some(s) = class_escape(e) {
            Ok(Item::Many(Box::new(s)))
        } else if let Some(b) = control(e) {
            Ok(Item::One(b))
        } else if alnum(e) {
            Self::err(BAD_ESCAPE, at)
        } else {
            Ok(Item::One(e))
        }
    }

    /// The class whose `[` is at `start`; `self.i` is just after it.
    fn class(&mut self, start: usize) -> Result<Set, Fail> {
        let neg = self.peek() == Some(b'^');
        if neg {
            self.i += 1;
        }
        let mut set = [false; 256];
        let mut first = true;
        loop {
            let Some(c) = self.peek() else {
                return Self::err(UNCLOSED_CLASS, start);
            };
            if c == b']' && !first {
                self.i += 1;
                break;
            }
            first = false;
            let at = self.i;
            match self.class_item()? {
                Item::Many(s) => (0..256).for_each(|b| set[b] |= s[b]),
                Item::One(lo) => {
                    let range = self.peek() == Some(b'-')
                        && self.p.get(self.i + 1).is_some_and(|&n| n != b']' as u32);
                    let hi = if range {
                        self.i += 1;
                        match self.class_item()? {
                            Item::One(hi) if hi >= lo => hi,
                            _ => return Self::err(BAD_RANGE, at),
                        }
                    } else {
                        lo
                    };
                    (lo..=hi).for_each(|b| set[b as usize] = true);
                }
            }
        }
        Ok(set_of(|b| set[b as usize] != neg))
    }
}

/// The whole pattern: its tree and number of capture groups, or the first syntax error.
fn parse(p: &[u32]) -> Result<(Node, usize), Fail> {
    let mut ps = Parser {
        p,
        i: 0,
        groups: 0,
        closed: [false; MAX_GROUPS + 1],
    };
    let node = ps.alt()?;
    if ps.i < p.len() {
        // Only an unmatched `)` stops the top-level alternation early.
        return Err((UNMATCHED_PAREN, ps.i as u32));
    }
    Ok((node, ps.groups))
}

type Caps = Vec<Option<(usize, usize)>>;
type Cont<'k> = &'k dyn Fn(&mut Matcher, usize, &Caps) -> bool;

struct Matcher<'s> {
    s: &'s [u32],
    steps: u32,
    budget: u32,
    /// Set when the budget ran out; every continuation then returns `true` to unwind.
    over: bool,
}

impl Matcher<'_> {
    /// Counts one step; false (and `over`) if the budget is spent.
    fn step(&mut self) -> bool {
        if self.steps == self.budget {
            self.over = true;
            return false;
        }
        self.steps += 1;
        true
    }

    fn is_word(&self, i: usize) -> bool {
        i < self.s.len() && word(self.s[i])
    }

    /// Matches `n` at `i`, then the rest `k`; true on success (or when the budget ran out).
    fn m(&mut self, n: &Node, i: usize, caps: &Caps, k: Cont) -> bool {
        match n {
            Node::Byte(set) => {
                if !self.step() {
                    return true;
                }
                i < self.s.len() && set[self.s[i] as usize] && k(self, i + 1, caps)
            }
            Node::Start | Node::End | Node::Boundary(_) => {
                if !self.step() {
                    return true;
                }
                let ok = match n {
                    Node::Start => i == 0,
                    Node::End => i == self.s.len(),
                    Node::Boundary(b) => ((i > 0 && self.is_word(i - 1)) != self.is_word(i)) == *b,
                    _ => unreachable!(),
                };
                ok && k(self, i, caps)
            }
            Node::Backref(g) => {
                if !self.step() {
                    return true;
                }
                let Some((a, b)) = caps[*g] else {
                    return false;
                };
                let j = i + (b - a);
                j <= self.s.len() && self.s[a..b] == self.s[i..j] && k(self, j, caps)
            }
            Node::Group(g, body) => self.m(body, i, caps, &|me, j, c: &Caps| {
                let mut c = c.clone();
                c[*g] = Some((i, j));
                k(me, j, &c)
            }),
            Node::Cat(items) => self.cat(items, i, caps, k),
            Node::Alt(alts) => alts.iter().any(|a| self.m(a, i, caps, k)),
            Node::Rep { .. } => self.rep(n, 0, i, caps, k),
        }
    }

    fn cat(&mut self, items: &[Node], i: usize, caps: &Caps, k: Cont) -> bool {
        match items.split_first() {
            None => k(self, i, caps),
            Some((first, rest)) => self.m(first, i, caps, &|me, j, c| me.cat(rest, j, c, k)),
        }
    }

    /// The repeat `r` after `count` iterations, at `i`.
    fn rep(&mut self, r: &Node, count: u32, i: usize, caps: &Caps, k: Cont) -> bool {
        let Node::Rep {
            body,
            min,
            max,
            greedy,
            groups,
        } = r
        else {
            unreachable!()
        };
        let iterate = |me: &mut Self| {
            if max.is_some_and(|n| count == n) {
                return false;
            }
            if !me.step() {
                return true;
            }
            let mut c = caps.clone();
            for g in groups.clone() {
                c[g] = None;
            }
            me.m(body, i, &c, &|me, j, c| {
                // An iteration past the first `min` must consume a byte.
                if count >= *min && j == i {
                    return false;
                }
                me.rep(r, count + 1, j, c, k)
            })
        };
        // Greedy: one more iteration first, then stop; lazy: the other way round.
        if count < *min {
            iterate(self)
        } else if *greedy {
            iterate(self) || k(self, i, caps)
        } else if k(self, i, caps) {
            true
        } else {
            iterate(self)
        }
    }
}

/// One subject's result words.
fn search(node: &Node, groups: usize, s: &[u32], budget: u32) -> Vec<u32> {
    let found = std::cell::RefCell::new(None);
    let mut me = Matcher {
        s,
        steps: 0,
        budget,
        over: false,
    };
    for start in 0..=s.len() {
        let caps: Caps = vec![None; groups + 1];
        let done = me.m(node, start, &caps, &|_, j, c| {
            *found.borrow_mut() = Some((start, j, c.clone()));
            true
        });
        if me.over {
            return vec![2];
        }
        if done {
            break;
        }
    }
    let Some((a, b, caps)) = found.into_inner() else {
        return vec![0];
    };
    let mut out = vec![1, a as u32, b as u32];
    for c in &caps[1..] {
        match c {
            Some((x, y)) => out.extend([*x as u32, *y as u32]),
            None => out.extend([UNSET, UNSET]),
        }
    }
    out
}

pub fn expected(input: &[u32]) -> Vec<u32> {
    // The matcher recurses once per step; give it room.
    let input = input.to_vec();
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || run(&input))
        .unwrap()
        .join()
        .unwrap()
}

fn run(input: &[u32]) -> Vec<u32> {
    let plen = input[0] as usize;
    let pattern = &input[1..1 + plen];
    let (node, groups) = match parse(pattern) {
        Ok(x) => x,
        Err((code, at)) => return vec![code, at],
    };
    let budget = input[1 + plen];
    let n = input[2 + plen];
    let mut out = vec![0, groups as u32];
    let mut pos = 3 + plen;
    for _ in 0..n {
        let len = input[pos] as usize;
        out.extend(search(
            &node,
            groups,
            &input[pos + 1..pos + 1 + len],
            budget,
        ));
        pos += 1 + len;
    }
    out
}

/// Whether a case is within the text's limits (and well formed).
pub fn within(c: &[u32]) -> bool {
    let word = |i: usize| c.get(i).copied();
    let Some(plen) = word(0).map(|p| p as usize) else {
        return false;
    };
    if plen > MAX_PATTERN || c.len() > MAX_INPUT || c.len() < plen + 3 {
        return false;
    }
    if c[1..1 + plen].iter().any(|&b| b > 255) {
        return false;
    }
    let (budget, n) = (c[1 + plen], c[2 + plen]);
    if !(1..=MAX_BUDGET).contains(&budget) || !(1..=MAX_SUBJECTS).contains(&n) {
        return false;
    }
    let mut pos = 3 + plen;
    for _ in 0..n {
        let Some(len) = word(pos).map(|l| l as usize) else {
            return false;
        };
        if len > MAX_SUBJECT || pos + 1 + len > c.len() {
            return false;
        }
        if c[pos + 1..pos + 1 + len].iter().any(|&b| b > 255) {
            return false;
        }
        pos += 1 + len;
    }
    pos == c.len()
}

/// A case: the pattern, the budget and the subjects, all as text.
fn case(pattern: &str, budget: u32, subjects: &[&str]) -> Vec<u32> {
    let mut v = vec![pattern.len() as u32];
    v.extend(pattern.bytes().map(u32::from));
    v.extend([budget, subjects.len() as u32]);
    for s in subjects {
        v.push(s.len() as u32);
        v.extend(s.bytes().map(u32::from));
    }
    assert!(within(&v), "{pattern}");
    v
}

/// The visible cases: the text's examples.
fn visible() -> Vec<Vec<u32>> {
    vec![
        case("a|ab", 100, &["ab", "xab", "b"]),
        case("(?:(a)|b)+", 100, &["ab", "ba"]),
        case("(a*)*b", 1000, &["aab", "c"]),
        case("x{3,2}", 50, &["xxx"]),
        case("(a+)+$", 40, &["aaaaaaab"]),
    ]
}

/// Hand-written cases: every error code at its position, and the rules first tries miss.
fn edge() -> Vec<Vec<u32>> {
    vec![
        // The pattern ends inside a class or a quantifier inside an open group: that error
        // (6, 4), not 2. (An escape at the end, error 8, is covered below.)
        case("([a", 10, &[""]),
        case("(a{2,", 10, &[""]),
        // `\` + a byte from 128 to 255 is that byte (such bytes are never letters).
        vec![2, 92, 233, 100, 2, 1, 233, 1, 97],
        // `$` only at the very end; `.` matches a newline (second cases for both rules).
        case("x$", 50, &["x\n", "x", "\nx"]),
        case("a.b", 50, &["a\nb", "a\rb"]),
        // Assertions are steps: budgets that succeeding assertions exhaust (4 and 5 steps).
        case("^^^a", 3, &["a"]),
        case("a$$$", 4, &["ba"]),
        // `{,n}` is error 4 also where `{0,n}` would make a valid pattern.
        case("(b{,1})", 10, &["b"]),
        // Syntax errors, one code at a time, and the first of several.
        case("ab)c", 10, &[""]),
        case("(a))", 10, &[""]),
        case("a(b(c)", 10, &[""]),
        case("(?:a", 10, &[""]),
        case("*a", 10, &[""]),
        case("a|+b", 10, &[""]),
        case("(?:)?(*)", 10, &[""]),
        case("^*", 10, &[""]),
        case("a\\b+", 10, &[""]),
        case("a**", 10, &[""]),
        case("a*??", 10, &[""]),
        case("a{2}{3}", 10, &[""]),
        case("a{,3}", 10, &[""]),
        case("a{1234}", 10, &[""]),
        case("a{256}", 10, &[""]),
        case("a{2,x}", 10, &[""]),
        case("a{2", 10, &[""]),
        case("a{2, 3}", 10, &[""]),
        case("ab{300,2}", 10, &[""]),
        case("(a{5,4})(", 10, &[""]),
        case("[abc", 10, &[""]),
        case("x[]", 10, &[""]),
        case("[^]", 10, &[""]),
        case("a[z-a]", 10, &[""]),
        case("[a-\\d]", 10, &[""]),
        case("[a-\\q]", 10, &[""]),
        case("[z-a", 10, &[""]),
        case("ab\\", 10, &[""]),
        case("\\0", 10, &[""]),
        case("a\\e", 10, &[""]),
        case("[\\b]", 10, &[""]),
        case("\\1(a)", 10, &[""]),
        case("(a\\1)", 10, &[""]),
        case("(a)\\2", 10, &[""]),
        case("()()()()()()()()()()", 10, &[""]),
        case("(?:)(?:)(?=a)", 10, &[""]),
        case("(?", 10, &[""]),
        // Leftmost first, not longest; lazy quantifiers; the first start that matches wins.
        case("(a|ab)(c|bcd)(d*)", 200, &["abcd", "zabcdd", "abd"]),
        case("a+?b??", 200, &["aaab", "b", "aab"]),
        case("<.*?>|<.*>", 200, &["<a><b>", "x<a", "<<>"]),
        // A group in a repeat: the last iteration only, unset when it did not take part.
        case("(?:(a)|(b))*", 200, &["ab", "ba", "aab", "", "c"]),
        case("((a)|b)+c", 200, &["abc", "bac", "c"]),
        case("(?:(x)?y)+", 200, &["xyy", "yxy"]),
        // Empty iterations: allowed up to `min`, then they fail.
        case("(a*)+b", 300, &["b", "aab", "a"]),
        case("(a|)*?b", 300, &["ab", "b"]),
        case("(a?){2,3}c", 300, &["c", "ac", "aac", "aaac"]),
        case("(?:()|a)*b", 300, &["aab", "b"]),
        case("(a*)*", 300, &["aa", "b"]),
        // Counted repeats.
        case("a{0}(b){0}c", 100, &["c", "ac"]),
        case("(ab){2,}?c", 300, &["abababc", "abc"]),
        case("a{2,3}?a", 300, &["aaaa", "aa"]),
        case("[0-9]{3}", 300, &["12a3456", "12"]),
        // Classes: `]` first, `-` at either end, ranges, negation, escapes, high bytes.
        case("[]a-c-]+", 200, &["x]-b-d", "q"]),
        case("[^]a]+", 200, &["]]xy]a", "]a"]),
        case("[\\d\\-.]+", 200, &["v1.2-3x", "ab"]),
        case("[\\w][\\W]\\S\\s", 200, &["ab-c d", "_- \t \t"]),
        case("[\\t-\\r ]+\\D", 200, &["1\t\n z", "9"]),
        // Anchors and word boundaries.
        case("^a|b$", 200, &["ba", "ab", "b\n", "ab\n"]),
        case("\\bfoo\\b", 300, &["foo", "a foo.", "foobar", "_foo"]),
        case("\\Bo\\B", 200, &["foo", "o", "oo"]),
        case("$a|^", 100, &["xyz"]),
        // Backreferences: the group's last capture; an unset group fails.
        case("(a|b)\\1+", 300, &["xabbb", "abab"]),
        case("(?:(a)|b)\\1", 300, &["aa", "ba", "baa"]),
        case("(x)?y\\1", 300, &["y", "xyx", "yxyx"]),
        case("(a*)b\\1$", 400, &["aabaa", "aaba", "ba"]),
        // `.` is every byte, escaped punctuation is literal.
        case("a.c\\.\\*", 200, &["a\nc.*", "abc.x", "a.c.*"]),
        case("\\(\\)\\[\\{\\|\\\\", 100, &["x()[{|\\"]),
        // The step budget, exactly: the same search with just enough and one step less.
        case("a*b", 9, &["aaab"]),
        case("a*b", 8, &["aaab"]),
        // Assertions and backreferences are steps too: `$` at 0, 1, 2 fails, at 3 it holds.
        case("$", 4, &["aaa", "ab"]),
        case("$", 3, &["aaa", "ab"]),
        case("(a)\\1", 2, &["aa"]),
        case("(a)\\1", 1, &["aa"]),
        case("(a|b)*c", 30, &["abab", "ababc"]),
        case("^(a+)+$", 60, &["aaaa", "aaab", "aaaab"]),
        case("(?:a*)*c", 1000, &["aaaaaaaa", "aac"]),
        case("(?:(?:){200}){200}", 1000, &["x"]),
        case("(|)(|)(|)(|)(|)$", 1000, &["x"]),
    ]
}

/// A random pattern made of the syntax's pieces (some of them malformed), and subjects over
/// a small alphabet so that matches are frequent.
fn seeded(rng: &mut Lcg) -> Vec<u32> {
    const PIECES: [&str; 34] = [
        "a", "b", "c", "ab", ".", "[ab]", "[^a]", "[a-c]", "\\d", "\\w", "(a)", "(b|c)", "(a|ab)",
        "(?:ab|a)", "(a*)", "(b?)", "|", "*", "+", "?", "*?", "+?", "{2}", "{1,3}", "{0,2}?",
        "{2,}", "^", "$", "\\b", "\\1", "(", ")", "[", "{3,1}",
    ];
    let mut p = String::new();
    let n = 2 + rng.next(6);
    for _ in 0..n {
        let piece = PIECES[rng.next(PIECES.len() as u32) as usize];
        if p.len() + piece.len() <= MAX_PATTERN {
            p.push_str(piece);
        }
    }
    let budget = [20, 60, 150, 400, 1000][rng.next(5) as usize];
    let count = 1 + rng.next(5);
    let subjects: Vec<String> = (0..count)
        .map(|_| {
            let len = rng.next(10);
            (0..len)
                .map(|_| ['a', 'b', 'c', '1', ' '][rng.next(5).min(rng.next(5)) as usize])
                .collect()
        })
        .collect();
    let refs: Vec<&str> = subjects.iter().map(String::as_str).collect();
    case(&p, budget, &refs)
}

/// The visible cases, then (if `hidden`) the edge cases and 16 seeded ones.
pub fn cases(hidden: bool) -> Vec<Vec<u32>> {
    let mut out = visible();
    if hidden {
        out.extend(edge());
        let mut rng = Lcg(0x7E6E_0001);
        out.extend((0..16).map(|_| seeded(&mut rng)));
    }
    out
}

use super::Mutation;

pub const MUTATIONS: &[Mutation] = &[
    Mutation {
        lang: "A",
        file: "vm.onu",
        from: "for g in p.lfirst[a]..p.lend[a] {",
        to: "for g in p.lfirst[a]..p.lfirst[a] {",
        why: "a group in a repeat keeps its capture from an earlier iteration",
    },
    Mutation {
        lang: "A",
        file: "vm.onu",
        from: "if n >= p.lmin[a] && pos == m.start[a] {",
        to: "if pos == m.start[a] {",
        why: "an empty iteration fails also before the minimum is reached",
    },
    Mutation {
        lang: "A",
        file: "vm.onu",
        from: "OP_REPBEGIN {\n            if !take(m) {\n                return OUT_OF_STEPS;\n            }\n",
        to: "OP_REPBEGIN {\n",
        why: "the beginning of an iteration is not counted as a step",
    },
    Mutation {
        lang: "A",
        file: "parser.onu",
        from: "if ps.p[ps.i] == 93 && !first {",
        to: "if ps.p[ps.i] == 93 {",
        why: "a `]` first in a class closes it (an empty class)",
    },
    Mutation {
        lang: "rust",
        file: "vm.rs",
        from: "let (a, b) = self.caps[g]?;",
        to: "let (a, b) = self.caps[g].unwrap_or((0, 0));",
        why: "a backreference to an unset group matches empty (as in JavaScript)",
    },
    Mutation {
        lang: "rust",
        file: "vm.rs",
        from: "Inst::Assert(a) => {\n                    if !budget.take() {\n                        return Run::OutOfSteps;\n                    }\n",
        to: "Inst::Assert(a) => {\n",
        why: "assertions are not counted as steps",
    },
    Mutation {
        lang: "rust",
        file: "vm.rs",
        from: "let mut m = Machine::new(prog, s);",
        to: "let mut m = Machine::new(prog, s);\n        budget.steps = 0;",
        why: "the budget starts again at each start position",
    },
    Mutation {
        lang: "rust",
        file: "parser.rs",
        from: "return fail(Kind::UnclosedGroup, at);",
        to: "return fail(Kind::UnclosedGroup, self.i);",
        why: "an unclosed group is reported at the end of the pattern, not at its `(`",
    },
    Mutation {
        lang: "python",
        file: "matcher.py",
        from: "return i == len(self.s)",
        to: "return i == len(self.s) or (i == len(self.s) - 1 and self.s[i] == 10)",
        why: "`$` also matches before a final newline (as in Python `re`)",
    },
    Mutation {
        lang: "python",
        file: "parser.py",
        from: "return Byte(ALL), True",
        to: "return Byte(ALL - {10}), True",
        why: "`.` does not match a newline",
    },
    Mutation {
        lang: "python",
        file: "matcher.py",
        from: "            for g in r.groups:\n                c[g] = None\n",
        to: "",
        why: "a group in a repeat keeps its capture from an earlier iteration (as in Python `re`)",
    },
    Mutation {
        lang: "python",
        file: "parser.py",
        from: "lo = self.number(at)",
        to: "lo = 0 if self.peek() == ord(\",\") else self.number(at)",
        why: "`{,n}` is read as `{0,n}` (as in Python `re`)",
    },
    Mutation {
        lang: "ts",
        file: "matcher.ts",
        from: "if (span === null) return false;",
        to: "if (span === null) return k(i, caps);",
        why: "a backreference to an unset group matches empty (as in JavaScript)",
    },
    Mutation {
        lang: "ts",
        file: "parser.ts",
        from: "if (c === ch(\"]\") && !first) {",
        to: "if (c === ch(\"]\")) {",
        why: "a `]` first in a class closes it (an empty class, as in JavaScript)",
    },
    Mutation {
        lang: "ts",
        file: "matcher.ts",
        from: "this.step();\n      const c = caps.slice();",
        to: "const c = caps.slice();",
        why: "the beginning of an iteration is not counted as a step",
    },
    Mutation {
        lang: "ts",
        file: "matcher.ts",
        from: "if (count >= r.lo && j === i) return false;",
        to: "if (j === i) return false;",
        why: "an empty iteration fails also before the minimum is reached",
    },
];
