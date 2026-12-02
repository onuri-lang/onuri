//! Recursive-descent parser: pattern bytes to a tree, or the first syntax error met reading
//! left to right.

use crate::ast::{control, Assertion, ByteSet, Node, Repeat};
use crate::error::{fail, Kind, Result};

const MAX_GROUPS: usize = 9;
const MAX_COUNT: u32 = 255;

fn is_quantifier(c: u8) -> bool {
    matches!(c, b'*' | b'+' | b'?' | b'{')
}

/// An item inside a class: one byte, or a whole set from a class escape.
enum ClassItem {
    Byte(u8),
    Set(ByteSet),
}

struct Parser<'a> {
    p: &'a [u8],
    i: usize,
    groups: usize,
    /// Which groups have seen their `)`: a backreference may name only those.
    closed: [bool; MAX_GROUPS + 1],
}

/// The tree and the number of capture groups.
pub fn parse(pattern: &[u8]) -> Result<(Node, usize)> {
    let mut p = Parser {
        p: pattern,
        i: 0,
        groups: 0,
        closed: [false; MAX_GROUPS + 1],
    };
    let tree = p.alternation()?;
    if p.i < pattern.len() {
        // The top level stops early only at a `)`.
        return fail(Kind::UnmatchedParen, p.i);
    }
    Ok((tree, p.groups))
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.p.get(self.i).copied()
    }

    fn peek_at(&self, ahead: usize) -> Option<u8> {
        self.p.get(self.i + ahead).copied()
    }

    fn eat(&mut self, c: u8) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn alternation(&mut self) -> Result<Node> {
        let mut alts = vec![self.concat()?];
        while self.eat(b'|') {
            alts.push(self.concat()?);
        }
        if alts.len() == 1 {
            Ok(alts.pop().unwrap())
        } else {
            Ok(Node::Alt(alts))
        }
    }

    fn concat(&mut self) -> Result<Node> {
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if c == b'|' || c == b')' {
                break;
            }
            if is_quantifier(c) {
                return fail(Kind::NothingToRepeat, self.i);
            }
            let first_group = self.groups + 1;
            let (atom, repeatable) = self.atom()?;
            let item = match self.peek() {
                Some(q) if is_quantifier(q) => {
                    if !repeatable {
                        return fail(Kind::NothingToRepeat, self.i);
                    }
                    let (min, max) = self.quantifier()?;
                    let greedy = !self.eat(b'?');
                    Node::Repeat(Box::new(Repeat {
                        body: atom,
                        min,
                        max,
                        greedy,
                        groups: first_group..self.groups + 1,
                    }))
                }
                _ => atom,
            };
            items.push(item);
        }
        Ok(Node::Concat(items))
    }

    /// `* + ?` or `{…}` at `self.i`: (min, max).
    fn quantifier(&mut self) -> Result<(u32, Option<u32>)> {
        let at = self.i;
        self.i += 1;
        match self.p[at] {
            b'*' => return Ok((0, None)),
            b'+' => return Ok((1, None)),
            b'?' => return Ok((0, Some(1))),
            _ => {}
        }
        let min = self.count(at)?;
        let max = if self.eat(b',') {
            if self.peek() == Some(b'}') {
                None
            } else {
                Some(self.count(at)?)
            }
        } else {
            Some(min)
        };
        if !self.eat(b'}') {
            return fail(Kind::BadRepeat, at);
        }
        if min > MAX_COUNT || max.is_some_and(|n| n > MAX_COUNT) {
            return fail(Kind::BadRepeat, at);
        }
        if max.is_some_and(|n| n < min) {
            return fail(Kind::RepeatOrder, at);
        }
        Ok((min, max))
    }

    /// 1 to 3 decimal digits; error 4 at the `{` (position `at`) otherwise.
    fn count(&mut self, at: usize) -> Result<u32> {
        let start = self.i;
        let mut n = 0u32;
        while let Some(d) = self.peek().filter(u8::is_ascii_digit) {
            n = n * 10 + (d - b'0') as u32;
            self.i += 1;
            if self.i - start > 3 {
                return fail(Kind::BadRepeat, at);
            }
        }
        if self.i == start {
            return fail(Kind::BadRepeat, at);
        }
        Ok(n)
    }

    /// One item, and whether a quantifier may follow it.
    fn atom(&mut self) -> Result<(Node, bool)> {
        let at = self.i;
        let c = self.p[at];
        self.i += 1;
        let node = match c {
            b'(' => self.group(at)?,
            b'[' => Node::Bytes(self.class(at)?),
            b'.' => Node::Bytes(ByteSet::all()),
            b'^' => return Ok((Node::Assert(Assertion::Start), false)),
            b'$' => return Ok((Node::Assert(Assertion::End), false)),
            b'\\' => return self.escape(at),
            _ => Node::Bytes(ByteSet::single(c)),
        };
        Ok((node, true))
    }

    fn group(&mut self, at: usize) -> Result<Node> {
        let index = if self.peek() == Some(b'?') {
            if self.peek_at(1) != Some(b':') {
                return fail(Kind::BadGroup, at);
            }
            self.i += 2;
            None
        } else {
            if self.groups == MAX_GROUPS {
                return fail(Kind::TooManyGroups, at);
            }
            self.groups += 1;
            Some(self.groups)
        };
        let body = self.alternation()?;
        if !self.eat(b')') {
            return fail(Kind::UnclosedGroup, at);
        }
        if let Some(k) = index {
            self.closed[k] = true;
        }
        Ok(Node::Group(index, Box::new(body)))
    }

    /// The escape whose `\` is at `at` (outside a class).
    fn escape(&mut self, at: usize) -> Result<(Node, bool)> {
        let Some(e) = self.peek() else {
            return fail(Kind::BadEscape, at);
        };
        self.i += 1;
        if let Some(set) = ByteSet::escape(e) {
            return Ok((Node::Bytes(set), true));
        }
        match e {
            b'b' => return Ok((Node::Assert(Assertion::Boundary), false)),
            b'B' => return Ok((Node::Assert(Assertion::NotBoundary), false)),
            b'1'..=b'9' => {
                let k = (e - b'0') as usize;
                if !self.closed[k] {
                    return fail(Kind::BadBackref, at);
                }
                return Ok((Node::Backref(k), true));
            }
            _ => {}
        }
        if let Some(b) = control(e) {
            return Ok((Node::Bytes(ByteSet::single(b)), true));
        }
        if e.is_ascii_alphanumeric() {
            return fail(Kind::BadEscape, at);
        }
        Ok((Node::Bytes(ByteSet::single(e)), true))
    }

    fn class_item(&mut self) -> Result<ClassItem> {
        let at = self.i;
        let c = self.p[at];
        self.i += 1;
        if c != b'\\' {
            return Ok(ClassItem::Byte(c));
        }
        let Some(e) = self.peek() else {
            return fail(Kind::BadEscape, at);
        };
        self.i += 1;
        if let Some(set) = ByteSet::escape(e) {
            return Ok(ClassItem::Set(set));
        }
        if let Some(b) = control(e) {
            return Ok(ClassItem::Byte(b));
        }
        if e.is_ascii_alphanumeric() {
            return fail(Kind::BadEscape, at);
        }
        Ok(ClassItem::Byte(e))
    }

    /// The class whose `[` is at `start`.
    fn class(&mut self, start: usize) -> Result<ByteSet> {
        let negate = self.eat(b'^');
        let mut set = ByteSet::empty();
        let mut first = true;
        loop {
            let Some(c) = self.peek() else {
                return fail(Kind::UnclosedClass, start);
            };
            if c == b']' && !first {
                self.i += 1;
                break;
            }
            first = false;
            let at = self.i;
            match self.class_item()? {
                ClassItem::Set(s) => set.union(&s),
                ClassItem::Byte(lo) => {
                    let ranged = self.peek() == Some(b'-')
                        && self.peek_at(1).is_some_and(|n| n != b']');
                    if !ranged {
                        set.add(lo);
                        continue;
                    }
                    self.i += 1;
                    match self.class_item()? {
                        ClassItem::Byte(hi) if hi >= lo => set.union(&ByteSet::range(lo, hi)),
                        _ => return fail(Kind::BadRange, at),
                    }
                }
            }
        }
        Ok(if negate { set.negated() } else { set })
    }
}
