//! v0 frontend: temporary surface syntax → IR v0 (spec/syntax-v0.md).
//! The ownership rules differ per RFC-0001 candidate (spec/syntax-v0.md section 6).

pub mod lex;
pub mod lower;
pub mod parse;

use crate::{Diag, ir::Module};

/// Which RFC-0001 candidate's ownership rules to apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Candidate {
    /// References with lifetimes (`&T`, `&mut T`).
    A,
    /// Parameter modes (`let`, `inout`, `sink`) and views; no reference types.
    B,
    /// Candidate B plus reference-counted `class` types inside `#![memory(rc)]` modules.
    C,
}

/// Lex, parse and lower one source file under candidate B (the default for candidate-neutral code).
pub fn compile(src: &str) -> Result<Module, Diag> {
    compile_with(src, Candidate::B)
}

/// Lex, parse and lower one source file under the given candidate's rules.
pub fn compile_with(src: &str, cand: Candidate) -> Result<Module, Diag> {
    lower::lower(&parse::parse(lex::lex(src)?)?, cand)
}
