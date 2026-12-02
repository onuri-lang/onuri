//! AArch64 (A64) code generation: the instruction encoder, an assembler
//! with label fixups ([`asm`]), a static ELF64 writer ([`elf`]), a shared
//! library writer ([`elf_so`]) and the IR lowering with the AAPCS64 calling
//! convention ([`lower`]) to either.
//!
//! - [`Inst`] is one machine instruction with typed operands: [`Reg`] for
//!   general registers (ZR and SP are distinct values, and each operand
//!   accepts only the one its encoding reads), [`VReg`] for FP registers,
//!   [`Width`] and [`FpSize`] for the operand width.
//! - [`encode`] checks every operand (register class, immediate range,
//!   alignment, bitmask encodability) and returns the 32-bit word, or an
//!   [`Error`] that names the form, the operand and the allowed range.
//! - [`Form`] lists every encoding form the encoder emits, with its fixed
//!   bits, for decoders that want to cross-check (`a64-sim`).
//! - [`elf_so`] writes an `ET_DYN` shared library for the NDK.
//! - [`alias`] builds the usual assembler aliases (MOV, CMP, LSL, SXTW,
//!   CSET, ...) and multi-instruction constant loads.
//!
//! # Atomics and the Android baseline
//!
//! Android's arm64 ABI baseline is ARMv8.0. The ARMv8.1 LSE instructions
//! ([`Inst::Cas`] and [`Inst::AtomicRmw`]: CAS, LDADD, LDCLR, LDEOR, LDSET,
//! SWP) fault with an undefined instruction on v8.0 cores, so lowering must
//! not emit them unconditionally. The default is an exclusive loop
//! (LDAXR/STLXR + CBNZ); LSE is used only behind a runtime check of
//! `HWCAP_ATOMICS` (`getauxval(AT_HWCAP)`), or for an explicit target of
//! ARMv8.1 or later. The encoder emits both; choosing is the lowering's job.
//!
//! Encodings follow the Arm Architecture Reference Manual for A-profile
//! (DDI 0487), chapter C4. No external assembler is used to build or test
//! this crate (CONSTITUTION 2.5): the tests derive every expected word from
//! the encoding diagrams, field by field, and from well-known encodings.

pub mod alias;
pub mod asm;
mod bitmask;
pub mod elf;
pub mod elf_so;
mod encode;
mod form;
mod inst;
pub mod lower;
mod reg;

pub use bitmask::encode_bitmask;
pub use encode::{encode, encode_bytes};
pub use form::Form;
pub use inst::{
    AddSub, Addr, Barrier, BitfieldOp, CcmpOp, Cond, CondSelOp, Dp1Op, Dp2Op, Dp3Op, Extend, FpOp1,
    FpOp2, IndexExt, Inst, LogicOp, MemOp, MemSize, MovOp, PairMode, PairOp, RmwOp, Shift, SysReg,
};
pub use reg::{FpSize, Reg, VReg, Width};

use std::fmt;

/// An operand that the instruction cannot encode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The register is not allowed in this operand position (for example
    /// SP where the encoding reads ZR).
    Reg {
        form: Form,
        operand: &'static str,
        reg: Reg,
        allowed: &'static str,
    },
    /// An immediate or offset is outside `min..=max`.
    Range {
        form: Form,
        operand: &'static str,
        value: i64,
        min: i64,
        max: i64,
    },
    /// An offset is not a multiple of `align`.
    Align {
        form: Form,
        operand: &'static str,
        value: i64,
        align: u32,
    },
    /// An immediate has no encoding in this form; `expect` says which
    /// values do.
    Imm {
        form: Form,
        operand: &'static str,
        value: i64,
        expect: &'static str,
    },
    /// The value is not a logical (bitmask) immediate of this width.
    Bitmask { value: u64, width: Width },
    /// An operand combination the architecture forbids or leaves
    /// UNPREDICTABLE.
    Operand { form: Form, why: &'static str },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Reg {
                form,
                operand,
                reg,
                allowed,
            } => write!(
                f,
                "{}: {operand} cannot be {reg} (allowed: {allowed})",
                form.name()
            ),
            Error::Range {
                form,
                operand,
                value,
                min,
                max,
            } => write!(
                f,
                "{}: {operand} {value} is out of range {min}..={max}",
                form.name()
            ),
            Error::Align {
                form,
                operand,
                value,
                align,
            } => write!(
                f,
                "{}: {operand} {value} is not a multiple of {align}",
                form.name()
            ),
            Error::Imm {
                form,
                operand,
                value,
                expect,
            } => write!(
                f,
                "{}: {operand} {value:#x} has no encoding (expected {expect})",
                form.name()
            ),
            Error::Bitmask { value, width } => write!(
                f,
                "logical (immediate): {value:#x} is not a {}-bit bitmask immediate \
                 (a rotated run of ones, replicated in 2, 4, 8, 16, 32 or 64-bit elements; \
                 not 0 or all ones)",
                width.bits()
            ),
            Error::Operand { form, why } => write!(f, "{}: {why}", form.name()),
        }
    }
}

impl std::error::Error for Error {}
