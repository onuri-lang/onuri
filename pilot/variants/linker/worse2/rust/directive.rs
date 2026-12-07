//! Directives: decoding the words of the input into typed directives, with the reading checks
//! in the order of the task text (1, 2, 4, 3, 5; section rules are checked by the assembler).

use crate::error::{ReadError, Stop};

/// The largest symbol number.
pub const MAX_SYMBOL: u32 = 31;
/// The largest register number.
pub const MAX_REGISTER: u32 = 15;
/// The largest base address.
pub const MAX_BASE: u32 = 0xFFFF;
/// The largest `ALIGN` power and `SPACE` count.
pub const MAX_ALIGN_POWER: u32 = 4;
pub const MAX_SPACE: u32 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionKind {
    Text,
    Data,
    Bss,
}

impl SectionKind {
    pub const ALL: [SectionKind; 3] = [SectionKind::Text, SectionKind::Data, SectionKind::Bss];

    pub fn index(self) -> usize {
        self as usize
    }

    fn from_number(n: u32) -> Option<SectionKind> {
        match n {
            0 => Some(SectionKind::Text),
            1 => Some(SectionKind::Data),
            2 => Some(SectionKind::Bss),
            _ => None,
        }
    }

    /// The word that pads this kind of section.
    pub fn fill(self) -> u32 {
        match self {
            SectionKind::Text => crate::object::NOP,
            SectionKind::Data | SectionKind::Bss => 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Directive {
    Obj,
    Section(SectionKind),
    Align(u32),
    Local(u32),
    Global(u32),
    Word(u32),
    Space(u32),
    Addr { s: u32, k: u32 },
    Diff { s: u32, t: u32 },
    Nop,
    Br(u32),
    Call(u32),
    Lda { r: u32, s: u32, k: u32 },
    Lea { r: u32, s: u32 },
}

impl Directive {
    /// Instructions are allowed in text only.
    pub fn is_instruction(self) -> bool {
        matches!(
            self,
            Directive::Nop
                | Directive::Br(_)
                | Directive::Call(_)
                | Directive::Lda { .. }
                | Directive::Lea { .. }
        )
    }

    /// Data words are allowed in text and data, not in bss.
    pub fn is_data_word(self) -> bool {
        matches!(
            self,
            Directive::Word(_) | Directive::Addr { .. } | Directive::Diff { .. }
        )
    }

    /// Whether the directive may appear in a section of kind `k`.
    pub fn allowed_in(self, k: SectionKind) -> bool {
        if self.is_instruction() {
            return k == SectionKind::Text;
        }
        if self.is_data_word() {
            return k != SectionKind::Bss;
        }
        true
    }
}

/// The operand count of a directive code, or `None` for an unknown code.
pub fn arity(code: u32) -> Option<usize> {
    match code {
        1 | 10 => Some(0),
        2..=7 | 11 | 12 => Some(1),
        8 | 9 | 14 => Some(2),
        13 => Some(3),
        _ => None,
    }
}

fn symbol(s: u32) -> Result<u32, ReadError> {
    if s > MAX_SYMBOL {
        return Err(ReadError::BadOperand);
    }
    Ok(s)
}

fn register(r: u32) -> Result<u32, ReadError> {
    if r > MAX_REGISTER {
        return Err(ReadError::BadOperand);
    }
    Ok(r)
}

/// Builds the directive of `code` from its operands `a`, checking their bounds in order.
pub fn decode(code: u32, a: &[u32]) -> Result<Directive, ReadError> {
    let d = match code {
        1 => Directive::Obj,
        2 => Directive::Section(SectionKind::from_number(a[0]).ok_or(ReadError::BadOperand)?),
        3 => {
            if a[0] > MAX_ALIGN_POWER {
                return Err(ReadError::BadOperand);
            }
            Directive::Align(a[0])
        }
        4 => Directive::Local(symbol(a[0])?),
        5 => Directive::Global(symbol(a[0])?),
        6 => Directive::Word(a[0]),
        7 => {
            if a[0] == 0 || a[0] > MAX_SPACE {
                return Err(ReadError::BadOperand);
            }
            Directive::Space(a[0])
        }
        8 => Directive::Addr {
            s: symbol(a[0])?,
            k: a[1],
        },
        9 => Directive::Diff {
            s: symbol(a[0])?,
            t: symbol(a[1])?,
        },
        10 => Directive::Nop,
        11 => Directive::Br(symbol(a[0])?),
        12 => Directive::Call(symbol(a[0])?),
        13 => Directive::Lda {
            r: register(a[0])?,
            s: symbol(a[1])?,
            k: a[2],
        },
        14 => Directive::Lea {
            r: register(a[0])?,
            s: symbol(a[1])?,
        },
        _ => return Err(ReadError::BadDirective),
    };
    Ok(d)
}

/// The input words: the base, then directives with their positions.
pub struct Reader {
    words: Vec<u32>,
    pos: usize,
    seen_obj: bool,
}

impl Reader {
    pub fn new(words: Vec<u32>) -> Reader {
        Reader {
            words,
            pos: 0,
            seen_obj: false,
        }
    }

    /// Word 0: the base.
    pub fn base(&mut self) -> Result<u32, Stop> {
        let base = *self
            .words
            .first()
            .ok_or(Stop::new(ReadError::Truncated, 0))?;
        if base > MAX_BASE {
            return Err(Stop::new(ReadError::BadOperand, 0));
        }
        self.pos = 1;
        Ok(base)
    }

    /// The next directive and its position, `None` at the end of the input.
    pub fn next(&mut self) -> Option<Result<(u32, Directive), Stop>> {
        if self.pos >= self.words.len() {
            return None;
        }
        let at = self.pos as u32;
        let code = self.words[self.pos];
        let stop = |e| Some(Err(Stop::new(e, at)));
        let Some(n) = arity(code) else {
            return stop(ReadError::BadDirective);
        };
        if self.pos + 1 + n > self.words.len() {
            return stop(ReadError::Truncated);
        }
        let operands = self.words[self.pos + 1..self.pos + 1 + n].to_vec();
        self.pos += 1 + n;
        if code == 1 {
            self.seen_obj = true;
        } else if !self.seen_obj {
            return stop(ReadError::NoObject);
        }
        match decode(code, &operands) {
            Ok(d) => Some(Ok((at, d))),
            Err(e) => stop(e),
        }
    }
}
