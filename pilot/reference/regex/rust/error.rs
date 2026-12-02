//! Syntax errors: the kinds of the task text, each with the position the text gives.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    UnmatchedParen,
    UnclosedGroup,
    NothingToRepeat,
    BadRepeat,
    RepeatOrder,
    UnclosedClass,
    BadRange,
    BadEscape,
    BadBackref,
    TooManyGroups,
    BadGroup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyntaxError {
    pub kind: Kind,
    pub pos: u32,
}

impl SyntaxError {
    pub fn new(kind: Kind, pos: usize) -> SyntaxError {
        SyntaxError {
            kind,
            pos: pos as u32,
        }
    }

    pub fn code(&self) -> u32 {
        match self.kind {
            Kind::UnmatchedParen => 1,
            Kind::UnclosedGroup => 2,
            Kind::NothingToRepeat => 3,
            Kind::BadRepeat => 4,
            Kind::RepeatOrder => 5,
            Kind::UnclosedClass => 6,
            Kind::BadRange => 7,
            Kind::BadEscape => 8,
            Kind::BadBackref => 9,
            Kind::TooManyGroups => 10,
            Kind::BadGroup => 11,
        }
    }
}

pub type Result<T> = std::result::Result<T, SyntaxError>;

/// Fails with `kind` at `pos`.
pub fn fail<T>(kind: Kind, pos: usize) -> Result<T> {
    Err(SyntaxError::new(kind, pos))
}
