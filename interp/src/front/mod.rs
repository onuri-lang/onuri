//! v0 frontend: temporary surface syntax → IR v0 (spec/syntax-v0.md).
//! Ownership checking (RFC-0001 candidates A/B/C) is a separate pass, not here yet.

pub mod lex;
pub mod lower;
pub mod parse;

use crate::{Diag, ir::Module};

/// Lex, parse and lower one source file.
pub fn compile(src: &str) -> Result<Module, Diag> {
    lower::lower(&parse::parse(lex::lex(src)?)?)
}
