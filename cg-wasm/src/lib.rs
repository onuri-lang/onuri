//! WebAssembly backend (RFC-0010 §3.4): the binary module writer, the JS
//! shim generator and, since the Web gate of ADR-0010 decision 2 was met,
//! the IR lowering (ADR-0019, ADR-0021).
//!
//! - [`lower::lower`] lowers the IR subset of the Web litmus programs and
//!   the oracle corpus (integer and float arithmetic, locals, structured
//!   control flow, calls, linear-memory stack frames, globals and
//!   `rodata`, the heap, traps, imports and exports) and rejects the rest
//!   with `unsupported_wasm`. A private `cfg` module has the control-flow
//!   analysis it needs, and a private `rt` module the generated runtime
//!   helpers (allocator, handle tables).
//! - [`web`] binds the stage-0 `host.web` imports of the litmus programs to
//!   the shim (ADR-0021 decision 3).
//! - [`Module`] holds the index spaces (types, imports, functions, tables,
//!   memory, globals, exports, start, element and data segments, names) and
//!   writes the binary format of the core spec, chapter 5.
//! - [`FuncBuilder`] builds a function body one [`Instr`] at a time and
//!   type-checks each with the validation algorithm of the spec (appendix
//!   A.3). Structured control flow goes through [`Label`]s, so a branch to a
//!   closed construct is an error, not a branch to whatever sits at that
//!   depth. An invalid body cannot be built silently: the call that would
//!   make it invalid returns an [`Error`] and leaves the builder unchanged.
//! - [`leb128`] has the integer encoders.
//! - [`shim`] generates the JS glue (CONSTITUTION 2.4 as read by ADR-0010
//!   decision 10) from a description of the module's JS imports and exports.
//!
//! # Wasm features (W10)
//!
//! `domains/web/VALUES.md` W10: modules use Wasm 1.0 plus only features that
//! Node.js LTS ships. [`FEATURES`] is the list. The writer can express
//! nothing else: there is no instruction, type or section form for any other
//! feature, and [`Module::features`] reports which of the listed ones a
//! module uses. The Node.js test (`tests/node.rs`) validates one module per
//! feature with `WebAssembly.validate` on the local Node.js LTS.
//!
//! V8's implementation limits are W10 caps too ([`module::limits`]: table
//! size, memory pages, locals, parameters, counts of functions, imports,
//! exports, globals and segments, name and body sizes, `br_table` targets).
//! The writer rejects a module past one with an error that names it, rather
//! than producing a module Node.js would refuse to compile.

pub(crate) mod cfg;
pub mod func;
pub mod instr;
pub mod leb128;
pub mod lower;
pub mod module;
mod rt;
pub mod shim;
pub mod types;
pub mod web;

pub use func::{Body, FuncBuilder, Label};
pub use instr::{Instr, LoadOp, MemArg, NumOp, StoreOp};
pub use module::{
    ConstExpr, DataIdx, DataMode, DataSegment, ElemIdx, ElemMode, ElemSegment, Export, ExportKind,
    FuncIdx, GlobalIdx, Import, ImportKind, LocalIdx, Module, TableIdx, TypeIdx,
};
pub use types::{BlockType, FuncType, GlobalType, Limits, MemoryType, RefType, TableType, ValType};

use std::fmt;

/// A Wasm feature the writer may emit (W10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Feature {
    /// Wasm 1.0 (MVP).
    Mvp,
    /// Importing and exporting mutable globals.
    MutableGlobals,
    /// `i32.extend8_s` and the other sign-extension operators.
    SignExt,
    /// `i32.trunc_sat_f32_s` and the other saturating conversions.
    SatFloatToInt,
    /// `memory.copy`, `memory.fill`, `memory.init`, `data.drop`,
    /// `table.init`, `elem.drop`, `table.copy`, passive segments, the data
    /// count section.
    BulkMemory,
    /// `externref`, `ref.null`/`ref.is_null`/`ref.func`, `table.get`/`set`/
    /// `size`/`grow`/`fill`, typed `select`, several tables. RFC-0011 §4.6
    /// (candidate H2) keeps JS handles in `externref` tables.
    ReferenceTypes,
    /// JS API: `i64` crosses as `BigInt` (W5). Not a binary feature; a
    /// module with `i64` in an import or export signature needs it.
    BigIntIntegration,
}

/// One entry of the W10 list: the feature, the V8 (Chrome) version that
/// shipped it without a flag, and the first Node.js LTS line with that V8.
pub struct FeatureInfo {
    pub feature: Feature,
    pub name: &'static str,
    pub v8: &'static str,
    pub node_lts: u32,
}

/// The W10 list. Node.js 18 is the first LTS line that ships all of them
/// (reference types came with V8 9.6). Every Node.js LTS line in support
/// today (22, 24) ships them; `tests/node.rs` checks each on the local one.
///
/// Not used, and not expressible in this writer: threads and shared memory
/// (W10: they need cross-origin isolation), SIMD, multi-value, tail calls,
/// exception handling, GC (W6), memory64, multi-memory, extended constant
/// expressions, JS Promise Integration (W1), JS string builtins.
pub const FEATURES: &[FeatureInfo] = &[
    FeatureInfo {
        feature: Feature::Mvp,
        name: "Wasm 1.0 (MVP)",
        v8: "5.7",
        node_lts: 8,
    },
    FeatureInfo {
        feature: Feature::MutableGlobals,
        name: "import/export of mutable globals",
        v8: "7.4",
        node_lts: 12,
    },
    FeatureInfo {
        feature: Feature::SignExt,
        name: "sign-extension operators",
        v8: "7.4",
        node_lts: 12,
    },
    FeatureInfo {
        feature: Feature::SatFloatToInt,
        name: "non-trapping float-to-int conversions",
        v8: "7.5",
        node_lts: 12,
    },
    FeatureInfo {
        feature: Feature::BulkMemory,
        name: "bulk memory operations",
        v8: "7.5",
        node_lts: 14,
    },
    FeatureInfo {
        feature: Feature::BigIntIntegration,
        name: "JS BigInt to Wasm i64 integration",
        v8: "8.5",
        node_lts: 16,
    },
    FeatureInfo {
        feature: Feature::ReferenceTypes,
        name: "reference types (externref, table instructions)",
        v8: "9.6",
        node_lts: 18,
    },
];

/// An error from the writer: an invalid instruction sequence, a missing
/// index, a duplicate export, or a shim description outside decision 10.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub msg: String,
}

impl Error {
    pub fn new(msg: impl Into<String>) -> Error {
        Error { msg: msg.into() }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.msg)
    }
}

impl std::error::Error for Error {}
