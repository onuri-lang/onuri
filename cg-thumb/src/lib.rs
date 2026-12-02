//! ARMv7-M (Cortex-M3/M4) Thumb-2 back end pieces: an instruction encoder,
//! a label assembler with literal pools, and a bare-metal ELF32 writer.
//!
//! - [`Inst`] is one machine instruction; [`encode`] turns it into bytes,
//!   choosing a 16-bit encoding when one exists and a 32-bit one otherwise.
//!   Offsets in branch and literal instructions are already resolved.
//! - [`Asm`] builds a code blob from instructions plus label branches and
//!   literal loads, and resolves them in [`Asm::finish`].
//! - [`lower`] turns an IR v0 module into a bare-metal image.
//! - [`elf`] puts a vector table in front of the code and wraps it in an ELF
//!   file that `qemu-system-arm -kernel` loads.
//!
//! Flag rule (no IT blocks are ever emitted): the `s` field of an
//! instruction says whether it sets the APSR flags. `s: true` may use a
//! 16-bit flag-setting form; `s: false` never touches the flags.

mod asm;
pub mod elf;
mod inst;
pub mod lower;

pub use asm::{Asm, Code, Label};
pub use inst::{
    Addr, Cond, DpOp, Inst, MemOp, Operand, Reg, ShiftOp, encode, to_words as inst_to_words,
    try_encode,
};

use std::fmt;

/// Every failure in this crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The register cannot be used in this operand position.
    BadReg(Reg),
    /// The immediate has no encoding for this instruction.
    BadImm(u32),
    /// A branch, literal or memory offset is out of range or misaligned.
    BadOffset(i32),
    /// The PUSH/POP register list is empty or contains a forbidden register.
    BadRegList(u16),
    /// A label was used but never bound.
    UnboundLabel(Label),
    /// A label was bound twice.
    LabelRebound(Label),
    /// An exception number is reserved or outside the vector table.
    BadVector(u32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Error {}
