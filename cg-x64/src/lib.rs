//! x86-64 code generation: an instruction encoder, an assembler with label
//! fixups and a static ELF64 writer for Linux (no libc, no dynamic section).

pub mod asm;
pub mod elf;
pub mod inst;
pub mod lower;

pub use asm::{Asm, Label};
pub use inst::{AluOp, Cc, Fp, Inst, Mem, Reg, Rm, ShiftOp, SseOp, UnOp, Width, XRm, Xmm, encode};

/// An encoding, assembly or layout error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub &'static str);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Error {}
