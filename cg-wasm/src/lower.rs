//! IR v0 -> WebAssembly lowering, first step (RFC-0010 §3.4, after the Web
//! gate of ADR-0010 decision 2; decisions in ADR-0019).
//!
//! [`lower`] turns an `onuri_interp::ir::Module` into a Wasm module for
//! the subset the Web L1 litmus needs, and rejects everything else with a
//! diagnostic of kind `unsupported_wasm`, never with a module that might
//! compute something else.
//!
//! **Subset.** Integer arithmetic of every width in both overflow modes,
//! bitwise operations, shifts, comparisons, conversions, `f32`/`f64`
//! arithmetic and conversions, `bounds.check`, `stack.alloc`, `load`,
//! `store`, `elem.addr`, `field.addr`, `copy.bytes`, `global.addr` of
//! globals and `rodata` (text literals and typed `const` tables),
//! `call`, `call_extern`, `br`, `cond_br`, `switch`, `ret`, `trap`, the
//! single-threaded forms of `atomic.load`/`atomic.store`/`atomic.rmw add`
//! and the no-op `critical.enter`/`critical.exit` (a Wasm instance has one
//! thread and no interrupts, W10). Rejected: `heap.*` (the allocator is a
//! later step), `volatile.*`, `inttoptr`, `func.addr`, `gpu.*`, `handler`
//! functions, `f16`/`bf16`, 8- and 16-bit integers in an import or export
//! signature (the shim has no range check for them yet), pointers in an
//! export signature or an import result (JS never gets or gives an Onuri
//! address, RFC-0011 §4.5), and an import pointer parameter that does not
//! start a (pointer, 32-bit length) pair, the Wasm form of `&str` and
//! `&[u8]`.
//!
//! **Values.** Every SSA value with a non-`unit` type is a Wasm local.
//! Integers up to 32 bits are `i32`, kept sign- or zero-extended from their
//! width by their type (as `cg-a64` keeps them in 64-bit registers), so
//! comparisons and division need no fix-up; `i64`/`u64` are `i64`; `bool`
//! is `i32` 0 or 1; pointers are `i32` addresses (wasm32); floats are
//! `f32`/`f64`. Memory layout is the IR's packed layout (`Ty::size`), so a
//! pointer in memory still takes 8 bytes (stored zero-extended). Address
//! arithmetic is modulo 2^32; it differs from the IR's only for an access
//! outside its object, which is already an error (spec/ir-v0.md §4).
//!
//! **Control flow.** Structured from the CFG by the dominator tree
//! (Ramsey's "Beyond Relooper", ICFP 2022; see [`crate::cfg`]): a block
//! reached by two or more forward edges gets a Wasm `block` that ends right
//! before it, a loop header a Wasm `loop`, a block with one forward
//! predecessor is emitted inline at its branch. No block is duplicated and
//! no label variable is needed, so code size stays linear. Block
//! parameters are locals; a branch pushes every argument and then sets the
//! parameters in reverse, which is a parallel copy. A function whose graph
//! is irreducible (the frontend's async `poll` state machines) is not
//! rejected: its blocks are dispatched through one `loop` and a `br_table`
//! on a label local. The emitter walks the tree with an explicit work
//! stack, so a long function cannot overflow the compiler's stack.
//!
//! **Memory.** One linear memory, exported as `memory` only when an import
//! takes a (pointer, length) pair (the generated shim reads text and bytes
//! through it). Addresses `[0, 16)` are unused, the stack
//! region follows (`Options::stack_size`, growing down), then the IR
//! globals and `rodata`, each 8-aligned, initialized by active data
//! segments (no start function, W2). The stack pointer is a mutable Wasm
//! global. A function with `stack.alloc` drops it by its frame size on
//! entry, after checking that the frame fits (else it traps with
//! `stack overflow`), and restores it before each `ret`.
//!
//! **Traps.** Each trap kind the module needs is one small function whose
//! body is `unreachable` ([`TRAP_KINDS`], [`Lowered::traps`]); a trap
//! calls it. Integer overflow in `.trap` mode, division by zero, `MIN / -1`,
//! a shift not less than the width, a failed `bounds.check` and an
//! out-of-range float -> int conversion are checked explicitly, so in a
//! correct program no Wasm instruction traps on its own except through a
//! stub (only an access outside every object, already an error, can hit
//! the engine's own out-of-bounds trap); the host tells the kind from the
//! stub's function index in the trap's stack trace. Running
//! out of the engine's call stack is a `RangeError` in JS. Every trap
//! leaves Wasm as an exception, which the shim's export glue turns into a
//! stopped instance (the shim's trap path).
//!
//! **Imports and exports.** Every `extern fn` kept code calls is an import
//! of module `js`, named by the extern, with the Wasm type its IR
//! signature gives (a pointer is an `i32`); these are the names and types
//! the shim generator's [`ShimImport`]s produce. Every `export("sym")`
//! function is a Wasm export `sym`, and the `entry` function, if any, is
//! exported as `_start` (it is not a start function). [`Lowered::shim_spec`]
//! builds the shim description from the lowered module and the JS binding
//! of each import.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use onuri_interp::Diag;
use onuri_interp::ir::{
    BinOp, CmpOp, FOp, Func, Global, Lit, Module as IrModule, Op, Overflow, Space, Term, Ty,
};

use crate::cfg::Cfg;
use crate::shim::{ImportParam, JsType, ShimExport, ShimImport, ShimSpec};
use crate::{
    BlockType, ConstExpr, DataMode, DataSegment, Error, ExportKind, FuncBuilder, FuncIdx, FuncType,
    GlobalIdx, GlobalType, Instr, Label, Limits, LoadOp, LocalIdx, MemArg, MemoryType, Module,
    NumOp, StoreOp, ValType,
};

type R<T> = Result<T, Diag>;

/// The kind of every diagnostic for IR outside the lowered subset.
pub const UNSUPPORTED: &str = "unsupported_wasm";

/// IR symbols the lowering names besides `entry` and the exports (roots of
/// `ir::prune`, RFC-0012 §4.9): none, there is no runtime.
pub const IR_ROOTS: &[&str] = &[];

/// The trap kinds, named as the oracle names them (the interpreter's trap
/// messages), in the order their stubs are placed.
pub const TRAP_KINDS: &[&str] = &[
    "trap",
    "overflow",
    "divide by zero",
    "shift amount",
    "bounds",
    "fcvt",
    "stack overflow",
];

const T_TRAP: usize = 0;
const T_OVERFLOW: usize = 1;
const T_DIV0: usize = 2;
const T_SHIFT: usize = 3;
const T_BOUNDS: usize = 4;
const T_FCVT: usize = 5;
const T_STACK: usize = 6;
/// Not a trap: the forward copy helper of `copy.bytes`, placed only when
/// used, like the stubs.
const H_COPY: usize = 7;

/// The lowest stack address: `[0, 16)` stays unused.
const STACK_LIMIT: u32 = 16;

/// The name of the memory export, as the shim reads it (`$I.memory`).
pub const MEMORY_EXPORT: &str = "memory";

/// The Wasm export name of the `entry` function.
pub const ENTRY_EXPORT: &str = "_start";

#[derive(Clone, Debug)]
pub struct Options {
    /// Bytes of linear memory for `stack.alloc` frames (rounded up to 16).
    pub stack_size: u32,
    /// Emit a name section (IR function names, `trap.<kind>` stubs).
    pub names: bool,
}

impl Default for Options {
    /// A 64 KiB stack (one page, as `wasm-ld` gives by default) and no
    /// name section.
    fn default() -> Options {
        Options {
            stack_size: 64 * 1024,
            names: false,
        }
    }
}

/// A lowered module.
#[derive(Clone, Debug)]
pub struct Lowered {
    /// The binary module.
    pub wasm: Vec<u8>,
    /// Imports of module `js`, in index order: (name, Wasm type).
    pub imports: Vec<(String, FuncType)>,
    /// The IR signature of each import, in the same order.
    pub import_sigs: Vec<(Vec<Ty>, Ty)>,
    /// Whether memory is exported (as [`MEMORY_EXPORT`]): only when an
    /// import takes a (pointer, length) pair.
    pub exports_memory: bool,
    /// Exported functions: (export name, IR parameter types, IR result).
    /// The `entry` function is listed as [`ENTRY_EXPORT`].
    pub exports: Vec<(String, Vec<Ty>, Ty)>,
    /// The trap stubs: (function index, trap kind).
    pub traps: Vec<(u32, &'static str)>,
    /// Whether the module has a start function (never: W2).
    pub has_start: bool,
}

impl Lowered {
    /// The shim description for this module: its exports, and its imports
    /// bound to JS by `bindings` (one per import, by `wasm_name`, whose
    /// [`ShimImport::wasm_type`] must be the import's Wasm type). Fails on
    /// an import without a binding, a binding of no import or of another
    /// type, and an export whose IR types have no JS boundary type.
    pub fn shim_spec(&self, bindings: &[ShimImport]) -> Result<ShimSpec, Error> {
        let mut imports = Vec::new();
        for (name, ty) in &self.imports {
            let b = bindings
                .iter()
                .find(|b| &b.wasm_name == name)
                .ok_or_else(|| Error::new(format!("import {name:?} has no JS binding")))?;
            if b.wasm_type() != *ty {
                return Err(Error::new(format!(
                    "import {name:?}: the binding's Wasm type {:?} is not the import's {ty:?}",
                    b.wasm_type()
                )));
            }
            let (params, ret) = &self.import_sigs[imports.len()];
            if !binding_matches(&b.params, b.result, params, ret) {
                return Err(Error::new(format!(
                    "import {name:?}: the binding {:?} -> {:?} does not match the IR signature \
                     {params:?} -> {ret:?}",
                    b.params, b.result
                )));
            }
            imports.push(b.clone());
        }
        if let Some(b) = bindings
            .iter()
            .find(|b| !self.imports.iter().any(|(n, _)| *n == b.wasm_name))
        {
            return Err(Error::new(format!(
                "binding {:?} names no import of the module",
                b.wasm_name
            )));
        }
        let mut exports = Vec::new();
        for (name, params, ret) in &self.exports {
            let mut ps = Vec::new();
            for (i, p) in params.iter().enumerate() {
                let t = js_type(p).ok_or_else(|| {
                    Error::new(format!("export {name:?}: parameter {i} has no JS type"))
                })?;
                ps.push((format!("p{i}"), t));
            }
            let result = match ret {
                Ty::Unit => None,
                t => Some(js_type(t).ok_or_else(|| {
                    Error::new(format!("export {name:?}: its result has no JS type"))
                })?),
            };
            exports.push(ShimExport {
                name: name.clone(),
                params: ps,
                result,
            });
        }
        Ok(ShimSpec {
            imports,
            exports,
            text_in: vec![],
        })
    }
}

/// Whether a binding's parameters and result are the IR signature's, kind
/// by kind: `Val(t)` for a scalar whose JS type is `t`, `Str` or `Bytes`
/// for a (pointer, 32-bit length) pair.
fn binding_matches(bp: &[ImportParam], br: Option<JsType>, params: &[Ty], ret: &Ty) -> bool {
    let mut k = 0;
    for b in bp {
        match b {
            ImportParam::Val(t) => {
                if params.get(k).and_then(js_type) != Some(*t) {
                    return false;
                }
                k += 1;
            }
            ImportParam::Str | ImportParam::Bytes => {
                let pair = matches!(params.get(k), Some(Ty::Ptr { .. }))
                    && matches!(params.get(k + 1), Some(Ty::Int { bits: 32, .. }));
                if !pair {
                    return false;
                }
                k += 2;
            }
        }
    }
    let r = match ret {
        Ty::Unit => None,
        t => match js_type(t) {
            Some(j) => Some(j),
            None => return false,
        },
    };
    k == params.len() && r == br
}

/// The JS boundary type of an IR type (RFC-0011 §4.6), if it has one.
fn js_type(t: &Ty) -> Option<JsType> {
    Some(match t {
        Ty::Int {
            signed: true,
            bits: 32,
        } => JsType::I32,
        Ty::Int {
            signed: false,
            bits: 32,
        } => JsType::U32,
        Ty::Int {
            signed: true,
            bits: 64,
        } => JsType::I64,
        Ty::Int {
            signed: false,
            bits: 64,
        } => JsType::U64,
        Ty::Float { bits: 32 } => JsType::F32,
        Ty::Float { bits: 64 } => JsType::F64,
        Ty::Bool => JsType::Bool,
        _ => return None,
    })
}

fn unsupported(line: usize, msg: impl Into<String>) -> Diag {
    Diag::new(UNSUPPORTED, line, msg)
}

fn internal(e: Error) -> Diag {
    Diag::new("internal", 0, format!("cg-wasm: {e}"))
}

/// The Wasm type of a value of IR type `t`; `None` for `unit`.
fn val_type(t: &Ty, line: usize) -> R<Option<ValType>> {
    Ok(Some(match t {
        Ty::Unit => return Ok(None),
        Ty::Int { bits, .. } if *bits <= 32 => ValType::I32,
        Ty::Int { bits: 64, .. } => ValType::I64,
        Ty::Bool | Ty::Ptr { .. } => ValType::I32,
        Ty::Float { bits: 32 } => ValType::F32,
        Ty::Float { bits: 64 } => ValType::F64,
        Ty::Float { bits } => return Err(unsupported(line, format!("f{bits} values"))),
        t => {
            return Err(unsupported(
                line,
                format!("a value of aggregate type {t:?}"),
            ));
        }
    }))
}

fn size_of(t: &Ty, line: usize) -> R<u32> {
    t.size()
        .and_then(|s| u32::try_from(s).ok())
        .ok_or_else(|| unsupported(line, format!("type {t:?} is larger than a 32-bit memory")))
}

/// Whether `t` is an integer of 8 or 16 bits (no JS boundary type).
fn is_narrow(t: &Ty) -> bool {
    matches!(t, Ty::Int { bits, .. } if *bits < 32)
}

/// `v` as the `i64` a normalized value of type `(signed, bits)` holds.
fn norm_lit(v: i128, signed: bool, bits: u8) -> i64 {
    if bits >= 64 {
        return v as i64;
    }
    let mask = (1u64 << bits) - 1;
    let m = (v as u64) & mask;
    if signed && (m >> (bits - 1)) & 1 == 1 {
        (m | !mask) as i64
    } else {
        m as i64
    }
}

fn ptr_to(t: Ty) -> Ty {
    Ty::Ptr {
        volatile: false,
        pointee: Box::new(t),
        space: Space::Private,
    }
}

fn pointee(t: Option<&Ty>) -> Option<&Ty> {
    match t {
        Some(Ty::Ptr { pointee, .. }) => Some(pointee),
        _ => None,
    }
}

/// The scalar leaves of `t` in memory order.
fn leaves<'a>(t: &'a Ty, out: &mut Vec<&'a Ty>) {
    match t {
        Ty::Array(e, n) => {
            let mut one = Vec::new();
            leaves(e, &mut one);
            for _ in 0..*n {
                out.extend(one.iter().copied());
            }
        }
        Ty::Struct(_, fs) => fs.iter().for_each(|f| leaves(f, out)),
        t => out.push(t),
    }
}

/// The size of every scalar leaf of `t` when they are all the same
/// (`None` for mixed sizes or no leaves).
fn uniform_leaf(t: &Ty) -> Option<u64> {
    match t {
        Ty::Array(e, _) => uniform_leaf(e),
        Ty::Struct(_, fs) => {
            let mut s = None;
            for f in fs {
                let x = uniform_leaf(f)?;
                if s.is_some_and(|s| s != x) {
                    return None;
                }
                s = Some(x);
            }
            s
        }
        t => t.size(),
    }
}

/// The initial bytes of a writable global (spec/ir-v0.md §2: every scalar
/// leaf is the literal; `0` also makes a `bool` false), or `None` when they
/// are all zero.
fn global_bytes(g: &Global) -> R<Option<Vec<u8>>> {
    if let Some(b) = g.rodata_le() {
        return Ok(Some(b));
    }
    if g.is_rodata() {
        return Err(unsupported(0, format!("rodata {} of this type", g.name)));
    }
    let zero = match g.init {
        Lit::Int(v) => v == 0,
        Lit::Bool(b) => !b,
        Lit::Float(d, _) => d.to_bits() == 0,
    };
    if zero {
        return Ok(None);
    }
    let mut ls = Vec::new();
    leaves(&g.ty, &mut ls);
    let mut out = Vec::new();
    for t in ls {
        let n = size_of(t, 0)? as usize;
        let bits: u64 = match (t, g.init) {
            (Ty::Unit, _) => continue,
            (Ty::Int { .. }, Lit::Int(v)) => v as u64,
            (Ty::Bool, Lit::Bool(b)) => b as u64,
            (Ty::Bool, Lit::Int(v)) => (v != 0) as u64,
            (Ty::Float { bits: 32 }, Lit::Float(_, f)) => f.to_bits() as u64,
            (Ty::Float { bits: 64 }, Lit::Float(d, _)) => d.to_bits(),
            (t, l) => {
                return Err(unsupported(
                    0,
                    format!("global {} of {t:?} initialized with {l:?}", g.name),
                ));
            }
        };
        out.extend_from_slice(&bits.to_le_bytes()[..n]);
    }
    Ok(Some(out))
}

/// Lowers `m`. The module is verified and pruned first (`ir::prune`,
/// RFC-0012 §4.9), as every backend does.
pub fn lower(m: &IrModule, opts: &Options) -> R<Lowered> {
    onuri_interp::check::verify(m).map_err(|e| e[0].clone())?;
    // RFC-0011 section 8, Web step 4: function pointers (a `funcref` table, `call_indirect`)
    // come after the Web gate. Until then every function-pointer form, including a `fnptr`
    // type only in a signature, is rejected as a whole, never lowered in part.
    if let Some((item, line, inst)) = m.fnptr_use() {
        return Err(unsupported(
            line,
            format!("{item}: {inst} (function pointers are Web step 4, RFC-0011 section 8)"),
        )
        .with("inst", inst)
        .with("fn", item));
    }
    let pruned = onuri_interp::ir::prune(m, IR_ROOTS)?;
    onuri_interp::ir::prune::require(&pruned, "cg-wasm", IR_ROOTS)?;
    // The first build offers every trap stub and records which ones the
    // code calls; the second places only those, so no unused stub ships
    // (W8). Both builds emit the same code otherwise.
    let copies = pruned
        .fns
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
        .any(|i| matches!(i.op, Op::CopyBytes(..)));
    let all: Vec<usize> = (0..=H_COPY).filter(|&k| k != H_COPY || copies).collect();
    let first = build(&pruned, opts, &all)?;
    let used: Vec<usize> = all.into_iter().filter(|k| first.used.contains(k)).collect();
    let out = build(&pruned, opts, &used)?;
    debug_assert_eq!(out.used.iter().copied().collect::<Vec<_>>(), used);
    Ok(out.lowered)
}

struct Built {
    lowered: Lowered,
    used: BTreeSet<usize>,
}

/// The module-level facts every function body needs.
struct Ctx<'a> {
    m: &'a IrModule,
    funcs: HashMap<&'a str, FuncIdx>,
    globals: HashMap<&'a str, u32>,
    sp: Option<GlobalIdx>,
    stack_top: u32,
    /// Stub function of each offered trap kind.
    traps: Vec<Option<FuncIdx>>,
}

fn build(m: &IrModule, opts: &Options, kinds: &[usize]) -> R<Built> {
    for f in &m.fns {
        if f.attrs.interrupt.is_some() || f.attrs.kernel {
            return Err(unsupported(
                f.line,
                format!("{}: handler functions (interrupts, GPU kernels)", f.name),
            ));
        }
        if f.attrs.gpu {
            return Err(unsupported(f.line, format!("{}: cap(gpu)", f.name)));
        }
    }
    let has_entry = m.fns.iter().any(|f| f.attrs.entry);
    for f in &m.fns {
        if let Some(sym) = &f.attrs.export {
            if sym == MEMORY_EXPORT {
                return Err(unsupported(
                    f.line,
                    format!("export(\"{sym}\"): the name of the module's memory export"),
                ));
            }
            if sym == ENTRY_EXPORT && has_entry {
                return Err(unsupported(
                    f.line,
                    format!("export(\"{sym}\"): the name the `entry` function is exported as"),
                ));
            }
        }
    }
    let mut w = Module::new();
    let mut funcs = HashMap::new();
    let mut imports = Vec::new();
    let mut import_sigs = Vec::new();

    // Imports: the externs kept code calls.
    let mut host_reads_memory = false;
    for e in &m.externs {
        let name = e.name.trim_start_matches('@');
        if matches!(e.ret, Ty::Ptr { .. }) {
            return Err(unsupported(
                0,
                format!(
                    "import {name}: a pointer result (an address from the host could point \
                     anywhere, read-only data included)"
                ),
            ));
        }
        for (k, t) in e.params.iter().enumerate() {
            if matches!(t, Ty::Ptr { .. }) {
                let len = e.params.get(k + 1);
                if !matches!(len, Some(Ty::Int { bits: 32, .. })) {
                    return Err(unsupported(
                        0,
                        format!(
                            "import {name}: a pointer parameter must be the start of a \
                             (pointer, 32-bit length) pair, which the shim reads as text or bytes"
                        ),
                    ));
                }
                host_reads_memory = true;
            }
        }
        let mut ps = Vec::new();
        for t in &e.params {
            if is_narrow(t) {
                return Err(unsupported(
                    0,
                    format!("import {name}: an 8- or 16-bit integer at the JS boundary"),
                ));
            }
            ps.extend(val_type(t, 0)?);
        }
        if is_narrow(&e.ret) {
            return Err(unsupported(
                0,
                format!("import {name}: an 8- or 16-bit integer at the JS boundary"),
            ));
        }
        let rs: Vec<ValType> = val_type(&e.ret, 0)?.into_iter().collect();
        let ty = FuncType::new(&ps, &rs);
        let idx = w.import_func("js", name, ty.clone()).map_err(internal)?;
        funcs.insert(e.name.as_str(), idx);
        imports.push((name.to_string(), ty));
        import_sigs.push((e.params.clone(), e.ret.clone()));
    }

    // Functions.
    let mut fn_types = Vec::new();
    for f in &m.fns {
        let mut ps = Vec::new();
        for (_, t) in &f.params {
            ps.extend(val_type(t, f.line)?);
        }
        let rs: Vec<ValType> = val_type(&f.ret, f.line)?.into_iter().collect();
        let exported = f.attrs.export.is_some() || f.attrs.entry;
        if exported {
            for t in f.params.iter().map(|(_, t)| t).chain([&f.ret]) {
                if is_narrow(t) {
                    return Err(unsupported(
                        f.line,
                        format!("{}: an 8- or 16-bit integer in an export signature", f.name),
                    ));
                }
                if matches!(t, Ty::Ptr { .. }) {
                    return Err(unsupported(
                        f.line,
                        format!(
                            "{}: a pointer in an export signature (JS never gets an Onuri \
                             address, RFC-0011 §4.5)",
                            f.name
                        ),
                    ));
                }
            }
        }
        let ty = FuncType::new(&ps, &rs);
        let idx = w.declare_func(ty.clone()).map_err(internal)?;
        funcs.insert(f.name.as_str(), idx);
        fn_types.push(ty);
    }
    let mut traps = vec![None; H_COPY + 1];
    for &k in kinds {
        let ty = if k == H_COPY {
            FuncType::new(&[ValType::I32; 3], &[])
        } else {
            FuncType::new(&[], &[])
        };
        traps[k] = Some(w.declare_func(ty).map_err(internal)?);
    }

    // Memory layout: unused [0, 16), the stack, then globals and rodata.
    let stack_size = opts.stack_size.div_ceil(16) * 16;
    let stack_top = STACK_LIMIT
        .checked_add(stack_size)
        .ok_or_else(|| unsupported(0, "stack size past a 32-bit memory"))?;
    let mut image: Vec<u8> = Vec::new();
    let mut globals = HashMap::new();
    let mut end = stack_top as u64;
    for g in &m.globals {
        end = end.div_ceil(8) * 8;
        globals.insert(g.name.as_str(), end as u32);
        let size = g.ty.size().unwrap_or(u64::MAX);
        if let Some(bytes) = global_bytes(g)? {
            let at = (end - stack_top as u64) as usize;
            if image.len() < at + bytes.len() {
                image.resize(at + bytes.len(), 0);
            }
            image[at..at + bytes.len()].copy_from_slice(&bytes);
        }
        end = end.saturating_add(size);
        if end > u32::MAX as u64 {
            return Err(unsupported(0, "globals past a 32-bit memory"));
        }
    }
    let uses_memory = !m.globals.is_empty()
        || m.fns
            .iter()
            .flat_map(|f| &f.blocks)
            .flat_map(|b| &b.insts)
            .any(|i| {
                matches!(
                    i.op,
                    Op::StackAlloc(_)
                        | Op::Load(_)
                        | Op::Store(..)
                        | Op::CopyBytes(..)
                        | Op::AtomicLoad(_)
                        | Op::AtomicStore(..)
                        | Op::AtomicAdd { .. }
                )
            });
    let uses_stack = m
        .fns
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
        .any(|i| matches!(&i.op, Op::StackAlloc(t) if t.size() != Some(0)));
    if uses_memory {
        let pages = end.div_ceil(65536).max(1) as u32;
        w.add_memory(MemoryType {
            limits: Limits::new(pages, None),
        })
        .map_err(internal)?;
        // The host reads text and bytes through it; nothing else needs it.
        if host_reads_memory {
            w.export(MEMORY_EXPORT, ExportKind::Memory)
                .map_err(internal)?;
        }
    }
    let sp = if uses_stack {
        Some(
            w.add_global(
                GlobalType {
                    val: ValType::I32,
                    mutable: true,
                },
                ConstExpr::I32(stack_top as i32),
            )
            .map_err(internal)?,
        )
    } else {
        None
    };
    // Data segments: runs of the image, split at gaps of 8 or more zeros.
    let mut i = 0;
    while i < image.len() {
        if image[i] == 0 {
            i += 1;
            continue;
        }
        let start = i;
        let mut last = i;
        while i < image.len() && i - last < 8 {
            if image[i] != 0 {
                last = i;
            }
            i += 1;
        }
        w.add_data(DataSegment {
            mode: DataMode::Active {
                offset: ConstExpr::I32((stack_top as usize + start) as i32),
            },
            bytes: image[start..=last].to_vec(),
        })
        .map_err(internal)?;
        i = last + 1;
    }

    let cx = Ctx {
        m,
        funcs,
        globals,
        sp,
        stack_top,
        traps,
    };
    let mut used = BTreeSet::new();
    for f in &m.fns {
        let idx = cx.funcs[f.name.as_str()];
        let body = {
            let fb = w.func(idx).map_err(internal)?;
            let mut fx = Fx::new(&cx, f, fb, &mut used)?;
            fx.body()?;
            fx.f.finish().map_err(|e| at(f, e))?
        };
        w.set_body(body).map_err(internal)?;
    }
    let mut traps_out = Vec::new();
    for &k in kinds {
        let idx = cx.traps[k].unwrap();
        let body = {
            let mut fb = w.func(idx).map_err(internal)?;
            if k == H_COPY {
                copy_helper(&mut fb).map_err(internal)?;
            } else {
                fb.op(Instr::Unreachable).map_err(internal)?;
                traps_out.push((idx.0, TRAP_KINDS[k]));
            }
            fb.finish().map_err(internal)?
        };
        w.set_body(body).map_err(internal)?;
    }

    // Exports.
    let mut exports = Vec::new();
    for f in &m.fns {
        let idx = cx.funcs[f.name.as_str()];
        let params: Vec<Ty> = f.params.iter().map(|(_, t)| t.clone()).collect();
        if f.attrs.entry {
            w.export(ENTRY_EXPORT, ExportKind::Func(idx))
                .map_err(internal)?;
            exports.push((ENTRY_EXPORT.to_string(), params.clone(), f.ret.clone()));
        }
        if let Some(sym) = &f.attrs.export {
            w.export(sym, ExportKind::Func(idx)).map_err(internal)?;
            exports.push((sym.clone(), params, f.ret.clone()));
        }
    }
    if opts.names {
        for f in &m.fns {
            w.name_func(cx.funcs[f.name.as_str()], f.name.trim_start_matches('@'));
        }
        for &k in kinds {
            let name = match k {
                H_COPY => "copy.bytes".to_string(),
                k => format!("trap.{}", TRAP_KINDS[k]),
            };
            w.name_func(cx.traps[k].unwrap(), &name);
        }
    }
    let wasm = w.encode().map_err(internal)?;
    Ok(Built {
        lowered: Lowered {
            wasm,
            imports,
            import_sigs,
            exports_memory: host_reads_memory && uses_memory,
            exports,
            traps: traps_out,
            has_start: w.has_start(),
        },
        used,
    })
}

/// `copy(dst, src, n)`: copies `n` bytes going forward, element by element
/// as the interpreter does, so an overlapping copy to a higher address
/// repeats the first bytes. Where the two do not overlap that way it is
/// one `memory.copy`.
fn copy_helper(f: &mut FuncBuilder<'_>) -> Result<(), Error> {
    use NumOp::*;
    let (d, s, n) = (0, 1, 2);
    let m = MemArg::new(0, 0);
    f.ops([
        Instr::LocalGet(d),
        Instr::LocalGet(s),
        Instr::Num(I32LeU),
        Instr::LocalGet(d),
        Instr::LocalGet(s),
        Instr::LocalGet(n),
        Instr::Num(I32Add),
        Instr::Num(I32GeU),
        Instr::Num(I32Or),
    ])?;
    f.if_(BlockType::Empty)?;
    f.ops([
        Instr::LocalGet(d),
        Instr::LocalGet(s),
        Instr::LocalGet(n),
        Instr::MemoryCopy,
        Instr::Return,
    ])?;
    f.end()?;
    let done = f.block(BlockType::Empty)?;
    let top = f.loop_(BlockType::Empty)?;
    f.ops([Instr::LocalGet(n), Instr::Num(I32Eqz)])?;
    f.br_if(done)?;
    f.ops([
        Instr::LocalGet(d),
        Instr::LocalGet(s),
        Instr::Load(LoadOp::I32_8U, m),
        Instr::Store(StoreOp::I32_8, m),
        Instr::LocalGet(d),
        Instr::I32Const(1),
        Instr::Num(I32Add),
        Instr::LocalSet(d),
        Instr::LocalGet(s),
        Instr::I32Const(1),
        Instr::Num(I32Add),
        Instr::LocalSet(s),
        Instr::LocalGet(n),
        Instr::I32Const(1),
        Instr::Num(I32Sub),
        Instr::LocalSet(n),
    ])?;
    f.br(top)?;
    f.end()?;
    f.end()
}

fn at(f: &Func, e: Error) -> Diag {
    Diag::new("internal", f.line, format!("cg-wasm: {}: {e}", f.name))
}

/// A frame of the structured nesting: what a branch from inside can reach.
enum Nest {
    /// A `loop` headed by this block: a branch to its label repeats it.
    Loop(usize, Label),
    /// A `block` followed by this (merge) block: a branch to its label
    /// continues there.
    Follow(usize, Label),
    /// An `if` arm (not a branch target).
    If,
}

/// A step of the structured emission ([`Fx::run`]).
enum Task<'a> {
    /// Block `x` and the blocks it dominates.
    Tree(usize),
    /// Block `x` inside Wasm blocks for its merge children from index `i`.
    Within(usize, Rc<[usize]>, usize),
    /// The code of block `x` and its terminator.
    Block(usize),
    /// A branch from a block to a label, with arguments.
    Branch(usize, &'a str, &'a [String]),
    /// `if v == k` of a `switch` case.
    Case(&'a str, i128),
    Else,
    /// Pops a nesting frame and ends its construct.
    Close,
}

/// One function being lowered.
struct Fx<'a, 'm, 'u> {
    cx: &'a Ctx<'a>,
    func: &'a Func,
    f: FuncBuilder<'m>,
    cfg: Cfg,
    labels: HashMap<&'a str, usize>,
    ty: HashMap<&'a str, Ty>,
    local: HashMap<&'a str, LocalIdx>,
    consts: HashMap<&'a str, i128>,
    /// `stack.alloc` results: offset from the frame pointer.
    slots: HashMap<&'a str, u32>,
    frame: u32,
    fp: Option<LocalIdx>,
    scratch64: Option<LocalIdx>,
    scratch_f64: Option<LocalIdx>,
    nest: Vec<Nest>,
    /// For an irreducible graph: the label local, the dispatch loop and
    /// each block's index in it.
    dispatch: Option<(LocalIdx, Label, HashMap<usize, u32>)>,
    used: &'u mut BTreeSet<usize>,
    line: usize,
}

impl<'a, 'm, 'u> Fx<'a, 'm, 'u> {
    fn new(
        cx: &'a Ctx<'a>,
        func: &'a Func,
        mut f: FuncBuilder<'m>,
        used: &'u mut BTreeSet<usize>,
    ) -> R<Fx<'a, 'm, 'u>> {
        let cfg = Cfg::new(func).map_err(|e| unsupported(func.line, e))?;
        let mut ty: HashMap<&str, Ty> = HashMap::new();
        let mut local = HashMap::new();
        let mut consts = HashMap::new();
        let mut k = 0;
        for (n, t) in &func.params {
            ty.insert(n.as_str(), t.clone());
            if val_type(t, func.line)?.is_some() {
                local.insert(n.as_str(), f.param(k));
                k += 1;
            }
        }
        // Types and locals, in reverse postorder: a definition dominates its
        // uses, so it comes first.
        let mut order: Vec<usize> = (0..func.blocks.len())
            .filter(|&b| cfg.rpo[b].is_some())
            .collect();
        order.sort_by_key(|&b| cfg.rpo[b]);
        let mut slots = HashMap::new();
        let mut frame: u64 = 0;
        for &b in &order {
            let blk = &func.blocks[b];
            for (n, t) in &blk.params {
                if b == 0 && local.contains_key(n.as_str()) {
                    continue;
                }
                ty.insert(n.as_str(), t.clone());
                if let Some(v) = val_type(t, blk.term_line)? {
                    local.insert(n.as_str(), f.local(v));
                }
            }
            for i in &blk.insts {
                let t = match &i.op {
                    Op::Const(t, l) => {
                        if let (Some(d), Lit::Int(v)) = (&i.dest, l) {
                            consts.insert(d.as_str(), *v);
                        }
                        t.clone()
                    }
                    Op::Zext(t, _) | Op::Sext(t, _) | Op::Trunc(t, _) | Op::FCvt(t, _) => t.clone(),
                    Op::Bin(_, _, a, _) | Op::Not(a) | Op::FBin(_, a, _) | Op::FNeg(a) => {
                        ty.get(a.as_str()).cloned().unwrap_or(Ty::Unit)
                    }
                    Op::Cmp(..) => Ty::Bool,
                    Op::StackAlloc(t) => {
                        let sz = t.size().unwrap_or(u64::MAX);
                        frame = frame.div_ceil(8) * 8;
                        if let Some(d) = &i.dest {
                            slots.insert(d.as_str(), frame.min(u32::MAX as u64) as u32);
                        }
                        frame = frame.saturating_add(sz);
                        ptr_to(t.clone())
                    }
                    Op::GlobalAddr(g) => match cx.m.globals.iter().find(|x| &x.name == g) {
                        Some(g) => ptr_to(g.ty.clone()),
                        None => Ty::Unit,
                    },
                    Op::ElemAddr(p, _) => match pointee(ty.get(p.as_str())) {
                        Some(Ty::Array(e, _)) => ptr_to((**e).clone()),
                        _ => ty.get(p.as_str()).cloned().unwrap_or(Ty::Unit),
                    },
                    Op::FieldAddr(p, k) => match pointee(ty.get(p.as_str())) {
                        Some(Ty::Struct(_, fs)) => {
                            ptr_to(fs.get(*k as usize).cloned().unwrap_or(Ty::Unit))
                        }
                        _ => Ty::Unit,
                    },
                    Op::Load(p) | Op::AtomicLoad(p) => {
                        pointee(ty.get(p.as_str())).cloned().unwrap_or(Ty::Unit)
                    }
                    Op::AtomicAdd { val, .. } => ty.get(val.as_str()).cloned().unwrap_or(Ty::Unit),
                    Op::Call(g, _) => cx.m.func(g).map_or(Ty::Unit, |g| g.ret.clone()),
                    Op::CallExtern(g, _) => cx.m.ext(g).map_or(Ty::Unit, |g| g.ret.clone()),
                    _ => Ty::Unit,
                };
                if let Some(d) = &i.dest {
                    if let Some(v) = val_type(&t, i.line)? {
                        local.insert(d.as_str(), f.local(v));
                    }
                    ty.insert(d.as_str(), t);
                }
            }
        }
        let frame = frame.div_ceil(16) * 16;
        let frame = u32::try_from(frame)
            .map_err(|_| unsupported(func.line, "a stack frame past a 32-bit memory"))?;
        let fp = (frame > 0).then(|| f.local(ValType::I32));
        // A few scratch locals may follow; V8 takes at most LOCALS.
        if local.len() + 4 > crate::module::limits::LOCALS {
            return Err(unsupported(
                func.line,
                format!(
                    "{}: {} values need more Wasm locals than V8 allows ({})",
                    func.name,
                    local.len(),
                    crate::module::limits::LOCALS
                ),
            ));
        }
        Ok(Fx {
            cx,
            func,
            f,
            cfg,
            labels: crate::cfg::labels(func),
            ty,
            local,
            consts,
            slots,
            frame,
            fp,
            scratch64: None,
            scratch_f64: None,
            nest: Vec::new(),
            dispatch: None,
            used,
            line: func.line,
        })
    }

    // ---- small helpers ----

    fn op(&mut self, i: Instr) -> R<()> {
        let line = self.line;
        let name = &self.func.name;
        self.f
            .op(i)
            .map_err(|e| Diag::new("internal", line, format!("cg-wasm: {name}: {e}")))
    }

    fn ops(&mut self, is: impl IntoIterator<Item = Instr>) -> R<()> {
        for i in is {
            self.op(i)?;
        }
        Ok(())
    }

    fn num(&mut self, n: NumOp) -> R<()> {
        self.op(Instr::Num(n))
    }

    fn wrap<T>(&self, r: Result<T, Error>) -> R<T> {
        r.map_err(|e| {
            Diag::new(
                "internal",
                self.line,
                format!("cg-wasm: {}: {e}", self.func.name),
            )
        })
    }

    fn ty(&self, v: &str) -> R<Ty> {
        self.ty
            .get(v)
            .cloned()
            .ok_or_else(|| Diag::new("internal", self.line, format!("no type for %{v}")))
    }

    /// Pushes value `v` (nothing for a `unit` value).
    fn get(&mut self, v: &str) -> R<()> {
        match self.local.get(v) {
            Some(&l) => self.op(Instr::LocalGet(l.0)),
            None => Ok(()),
        }
    }

    /// Pops into the destination, or drops a result nobody names.
    fn set(&mut self, d: &Option<String>) -> R<()> {
        match d.as_deref().and_then(|d| self.local.get(d)) {
            Some(&l) => self.op(Instr::LocalSet(l.0)),
            None => self.op(Instr::Drop),
        }
    }

    fn dest(&self, d: &Option<String>) -> Option<LocalIdx> {
        d.as_deref().and_then(|d| self.local.get(d)).copied()
    }

    fn scratch64(&mut self) -> LocalIdx {
        *self
            .scratch64
            .get_or_insert_with(|| self.f.local(ValType::I64))
    }

    fn scratch_f64(&mut self) -> LocalIdx {
        *self
            .scratch_f64
            .get_or_insert_with(|| self.f.local(ValType::F64))
    }

    fn call_helper(&mut self, k: usize) -> R<()> {
        self.call_trap(k)
    }

    fn call_trap(&mut self, k: usize) -> R<()> {
        let idx = self.cx.traps[k].ok_or_else(|| {
            Diag::new(
                "internal",
                self.line,
                format!("cg-wasm: stub {k} not placed"),
            )
        })?;
        self.used.insert(k);
        self.op(Instr::Call(idx.0))
    }

    /// Traps with kind `k` if the `i32` on the stack is not zero.
    fn trap_if(&mut self, k: usize) -> R<()> {
        let r = self.f.if_(BlockType::Empty);
        self.wrap(r)?;
        self.call_trap(k)?;
        self.op(Instr::End)
    }

    /// Normalizes the `i32` on the stack to integer type `t` (sign- or
    /// zero-extends from an 8- or 16-bit width; nothing otherwise).
    fn norm(&mut self, t: &Ty) -> R<()> {
        match t {
            Ty::Int {
                signed: true,
                bits: 8,
            } => self.num(NumOp::I32Extend8S),
            Ty::Int {
                signed: true,
                bits: 16,
            } => self.num(NumOp::I32Extend16S),
            Ty::Int {
                signed: false,
                bits: 8,
            } => self.ops([Instr::I32Const(0xff), Instr::Num(NumOp::I32And)]),
            Ty::Int {
                signed: false,
                bits: 16,
            } => self.ops([Instr::I32Const(0xffff), Instr::Num(NumOp::I32And)]),
            _ => Ok(()),
        }
    }

    fn int_of(&self, t: &Ty) -> R<(bool, u8)> {
        match t {
            Ty::Int { signed, bits } => Ok((*signed, *bits)),
            t => Err(unsupported(
                self.line,
                format!("integer operation on {t:?}"),
            )),
        }
    }

    /// An integer constant of type `t` (normalized).
    fn iconst(&mut self, t: &Ty, v: i128) -> R<()> {
        match t {
            Ty::Int { signed, bits } if *bits <= 32 => {
                self.op(Instr::I32Const(norm_lit(v, *signed, *bits) as i32))
            }
            Ty::Int { signed, bits } => self.op(Instr::I64Const(norm_lit(v, *signed, *bits))),
            Ty::Bool => self.op(Instr::I32Const((v != 0) as i32)),
            t => Err(unsupported(self.line, format!("integer constant of {t:?}"))),
        }
    }

    // ---- the body ----

    fn body(&mut self) -> R<()> {
        if let Some(fp) = self.fp {
            let sp = self.cx.sp.expect("a stack pointer when a frame exists");
            // The frame must fit above STACK_LIMIT; a frame larger than the
            // whole stack always traps.
            match STACK_LIMIT.checked_add(self.frame) {
                Some(lim) if lim <= self.cx.stack_top => {
                    self.ops([
                        Instr::GlobalGet(sp.0),
                        Instr::I32Const(lim as i32),
                        Instr::Num(NumOp::I32LtU),
                    ])?;
                    self.trap_if(T_STACK)?;
                }
                _ => self.call_trap(T_STACK)?,
            }
            self.ops([
                Instr::GlobalGet(sp.0),
                Instr::I32Const(self.frame as i32),
                Instr::Num(NumOp::I32Sub),
                Instr::LocalTee(fp.0),
                Instr::GlobalSet(sp.0),
            ])?;
        }
        // An exported function's `bool` parameters arrive as any `i32`.
        if self.func.attrs.export.is_some() {
            for (n, t) in &self.func.params {
                if *t == Ty::Bool {
                    let l = self.local[n.as_str()];
                    self.ops([
                        Instr::LocalGet(l.0),
                        Instr::I32Const(0),
                        Instr::Num(NumOp::I32Ne),
                        Instr::LocalSet(l.0),
                    ])?;
                }
            }
        }
        if self.cfg.irreducible {
            self.dispatch_all()?;
        } else if !self.func.blocks.is_empty() {
            self.run(Task::Tree(0))?;
        }
        // Every path ended in a branch, `return` or a trap.
        self.op(Instr::Unreachable)
    }

    /// An irreducible graph: `loop { block … block { br_table $label } B0 }
    /// B1 } … }`. Each reachable block follows the end of its own Wasm
    /// block, and a branch sets the label local and repeats the loop. The
    /// entry block is index 0, the local's initial value (no branch goes
    /// back to the entry block, spec/ir-v0.md §8).
    fn dispatch_all(&mut self) -> R<()> {
        let order = self.cfg.order.clone();
        let label = self.f.local(ValType::I32);
        let top = self.f.loop_(BlockType::Empty);
        let top = self.wrap(top)?;
        let mut ls = Vec::new();
        for _ in &order {
            let l = self.f.block(BlockType::Empty);
            ls.push(self.wrap(l)?);
        }
        ls.reverse();
        let index = order
            .iter()
            .enumerate()
            .map(|(i, &b)| (b, i as u32))
            .collect();
        self.dispatch = Some((label, top, index));
        self.op(Instr::LocalGet(label.0))?;
        let r = self.f.br_table(&ls, ls[ls.len() - 1]);
        self.wrap(r)?;
        for &b in &order {
            self.op(Instr::End)?;
            self.run(Task::Block(b))?;
        }
        self.op(Instr::End)
    }

    /// Emits `first` and everything it leads to with an explicit work
    /// stack, not recursion: a chain of blocks each dominating the next is
    /// as deep as the function is long, and must not overflow the
    /// compiler's stack.
    fn run(&mut self, first: Task<'a>) -> R<()> {
        let mut work = vec![first];
        while let Some(t) = work.pop() {
            match t {
                Task::Tree(x) => {
                    let mut merges: Vec<usize> = self.cfg.children[x]
                        .iter()
                        .copied()
                        .filter(|&c| self.cfg.is_merge(c))
                        .collect();
                    // The latest merge block is the outermost Wasm block.
                    merges.sort_by_key(|&c| std::cmp::Reverse(self.cfg.rpo[c]));
                    let merges: Rc<[usize]> = merges.into();
                    if self.cfg.loop_header[x] {
                        let l = self.f.loop_(BlockType::Empty);
                        let l = self.wrap(l)?;
                        self.nest.push(Nest::Loop(x, l));
                        work.push(Task::Close);
                    }
                    work.push(Task::Within(x, merges, 0));
                }
                Task::Within(x, merges, i) => match merges.get(i) {
                    None => work.push(Task::Block(x)),
                    Some(&y) => {
                        let l = self.f.block(BlockType::Empty);
                        let l = self.wrap(l)?;
                        self.nest.push(Nest::Follow(y, l));
                        // block { x … } then y
                        work.push(Task::Tree(y));
                        work.push(Task::Close);
                        work.push(Task::Within(x, merges, i + 1));
                    }
                },
                Task::Close => {
                    self.nest.pop();
                    self.op(Instr::End)?;
                }
                Task::Else => self.op(Instr::Else)?,
                Task::Branch(from, to, args) => {
                    if let Some(t) = self.branch(from, to, args)? {
                        work.push(Task::Tree(t));
                    }
                }
                Task::Case(v, k) => {
                    let t = self.ty(v)?;
                    let eq = match val_type(&t, self.line)? {
                        Some(ValType::I64) => NumOp::I64Eq,
                        _ => NumOp::I32Eq,
                    };
                    self.get(v)?;
                    self.iconst(&t, k)?;
                    self.num(eq)?;
                    let r = self.f.if_(BlockType::Empty);
                    self.wrap(r)?;
                    self.nest.push(Nest::If);
                }
                Task::Block(x) => {
                    let func = self.func;
                    let blk = &func.blocks[x];
                    for i in &blk.insts {
                        self.line = i.line;
                        self.inst(&i.op, &i.dest)?;
                    }
                    self.line = blk.term_line;
                    match &blk.term {
                        Term::Br(t, args) => work.push(Task::Branch(x, t, args)),
                        Term::CondBr(c, (t, ta), (e, ea)) => {
                            self.get(c)?;
                            let r = self.f.if_(BlockType::Empty);
                            self.wrap(r)?;
                            self.nest.push(Nest::If);
                            work.push(Task::Close);
                            work.push(Task::Branch(x, e, ea));
                            work.push(Task::Else);
                            work.push(Task::Branch(x, t, ta));
                        }
                        Term::Switch(v, (d, da), cases) => {
                            // if v == k1 { … } if v == k2 { … } … default
                            work.push(Task::Branch(x, d, da));
                            for (k, (l, args)) in cases.iter().rev() {
                                work.push(Task::Close);
                                work.push(Task::Branch(x, l, args));
                                work.push(Task::Case(v, *k));
                            }
                        }
                        Term::Ret(v) => {
                            if let (Some(fp), Some(sp)) = (self.fp, self.cx.sp) {
                                self.ops([
                                    Instr::LocalGet(fp.0),
                                    Instr::I32Const(self.frame as i32),
                                    Instr::Num(NumOp::I32Add),
                                    Instr::GlobalSet(sp.0),
                                ])?;
                            }
                            if let Some(v) = v
                                && self.func.ret != Ty::Unit
                            {
                                self.get(v)?;
                            }
                            self.op(Instr::Return)?;
                        }
                        Term::Trap(_) => self.call_trap(T_TRAP)?,
                    }
                }
            }
        }
        Ok(())
    }

    /// Branches from `from` to `to` with `args`: sets the target's
    /// parameters, then branches to a label, or gives the target to emit
    /// inline (a block with one forward predecessor).
    fn branch(&mut self, from: usize, to: &str, args: &[String]) -> R<Option<usize>> {
        let t = self.labels[to];
        let func = self.func;
        let params = &func.blocks[t].params;
        // A parallel copy: every argument first, then the parameters.
        let mut sets = Vec::new();
        for ((p, _), a) in params.iter().zip(args) {
            if let Some(&l) = self.local.get(p.as_str()) {
                self.get(a)?;
                sets.push(l);
            }
        }
        for l in sets.into_iter().rev() {
            self.op(Instr::LocalSet(l.0))?;
        }
        if let Some((label, top, index)) = &self.dispatch {
            let (label, top, k) = (*label, *top, index[&t]);
            self.ops([Instr::I32Const(k as i32), Instr::LocalSet(label.0)])?;
            let r = self.f.br(top);
            return self.wrap(r).map(|_| None);
        }
        let want = |n: &Nest| match n {
            Nest::Loop(b, l) if *b == t && self.cfg.is_backward(from, t) => Some(*l),
            Nest::Follow(b, l) if *b == t && !self.cfg.is_backward(from, t) => Some(*l),
            _ => None,
        };
        if self.cfg.is_backward(from, t) || self.cfg.is_merge(t) {
            let l = self
                .nest
                .iter()
                .rev()
                .find_map(want)
                .ok_or_else(|| Diag::new("internal", self.line, "cg-wasm: no branch label"))?;
            let r = self.f.br(l);
            self.wrap(r).map(|_| None)
        } else {
            Ok(Some(t))
        }
    }

    fn inst(&mut self, op: &'a Op, d: &Option<String>) -> R<()> {
        use NumOp::*;
        match op {
            Op::Const(t, l) => {
                match (t, l) {
                    (Ty::Float { bits: 32 }, Lit::Float(_, f)) => self.op(Instr::F32Const(*f))?,
                    (Ty::Float { bits: 64 }, Lit::Float(x, _)) => self.op(Instr::F64Const(*x))?,
                    (_, Lit::Int(v)) => self.iconst(t, *v)?,
                    (_, Lit::Bool(b)) => self.op(Instr::I32Const(*b as i32))?,
                    (t, l) => {
                        return Err(unsupported(self.line, format!("constant {l:?} of {t:?}")));
                    }
                }
                self.set(d)
            }
            Op::Bin(o, ovf, a, b) => self.bin(*o, *ovf, a, b, d),
            Op::Not(a) => {
                let t = self.ty(a)?;
                self.get(a)?;
                match t {
                    Ty::Bool => self.num(I32Eqz)?,
                    Ty::Int { bits: 64, .. } => {
                        self.ops([Instr::I64Const(-1), Instr::Num(I64Xor)])?
                    }
                    Ty::Int { .. } => {
                        self.ops([Instr::I32Const(-1), Instr::Num(I32Xor)])?;
                        self.norm(&t)?;
                    }
                    t => return Err(unsupported(self.line, format!("not of {t:?}"))),
                }
                self.set(d)
            }
            Op::Cmp(c, a, b) => {
                let t = self.ty(a)?;
                let n = cmp_op(*c, &t)
                    .ok_or_else(|| unsupported(self.line, format!("comparison of {t:?}")))?;
                self.get(a)?;
                self.get(b)?;
                self.num(n)?;
                self.set(d)
            }
            Op::Zext(t, a) | Op::Sext(t, a) => {
                let s = self.ty(a)?;
                let sext = matches!(op, Op::Sext(..));
                self.get(a)?;
                let (ssigned, sbits) = match s {
                    Ty::Bool => (false, 1),
                    Ty::Int { signed, bits } => (signed, bits),
                    s => return Err(unsupported(self.line, format!("extension of {s:?}"))),
                };
                let (_, tbits) = self.int_of(t)?;
                if !sext && ssigned && sbits < 32 {
                    // zext fills the new bits with zeros: drop the sign.
                    self.ops([
                        Instr::I32Const(((1u64 << sbits) - 1) as i32),
                        Instr::Num(I32And),
                    ])?;
                }
                if sbits <= 32 && tbits == 64 {
                    self.num(if sext && ssigned {
                        I64ExtendI32S
                    } else {
                        I64ExtendI32U
                    })?;
                }
                self.norm(t)?;
                self.set(d)
            }
            Op::Trunc(t, a) => {
                let s = self.ty(a)?;
                self.get(a)?;
                let (_, sbits) = self.int_of(&s)?;
                let (_, tbits) = self.int_of(t)?;
                if sbits == 64 && tbits <= 32 {
                    self.num(I32WrapI64)?;
                }
                self.norm(t)?;
                self.set(d)
            }
            Op::FCvt(t, a) => self.fcvt(t, a, d),
            Op::FBin(o, a, b) => {
                let t = self.ty(a)?;
                let n = match (o, &t) {
                    (FOp::Add, Ty::Float { bits: 32 }) => F32Add,
                    (FOp::Sub, Ty::Float { bits: 32 }) => F32Sub,
                    (FOp::Mul, Ty::Float { bits: 32 }) => F32Mul,
                    (FOp::Div, Ty::Float { bits: 32 }) => F32Div,
                    (FOp::Add, Ty::Float { bits: 64 }) => F64Add,
                    (FOp::Sub, Ty::Float { bits: 64 }) => F64Sub,
                    (FOp::Mul, Ty::Float { bits: 64 }) => F64Mul,
                    (FOp::Div, Ty::Float { bits: 64 }) => F64Div,
                    (_, t) => return Err(unsupported(self.line, format!("float op on {t:?}"))),
                };
                self.get(a)?;
                self.get(b)?;
                self.num(n)?;
                self.set(d)
            }
            Op::FNeg(a) => {
                let n = match self.ty(a)? {
                    Ty::Float { bits: 32 } => F32Neg,
                    Ty::Float { bits: 64 } => F64Neg,
                    t => return Err(unsupported(self.line, format!("fneg of {t:?}"))),
                };
                self.get(a)?;
                self.num(n)?;
                self.set(d)
            }
            Op::StackAlloc(_) => {
                let off = d
                    .as_deref()
                    .and_then(|d| self.slots.get(d))
                    .copied()
                    .unwrap_or(0);
                match self.fp {
                    Some(fp) => {
                        self.op(Instr::LocalGet(fp.0))?;
                        if off != 0 {
                            self.ops([Instr::I32Const(off as i32), Instr::Num(I32Add)])?;
                        }
                    }
                    // Only zero-size slots: no byte is ever accessed through
                    // the address, so any in-bounds one does.
                    None => self.op(Instr::I32Const(self.cx.stack_top as i32))?,
                }
                self.set(d)
            }
            Op::GlobalAddr(g) => {
                let a = *self.cx.globals.get(g.as_str()).ok_or_else(|| {
                    Diag::new("internal", self.line, format!("cg-wasm: no global {g}"))
                })?;
                self.op(Instr::I32Const(a as i32))?;
                self.set(d)
            }
            Op::ElemAddr(p, i) => {
                let pt = self.ty(p)?;
                let elem = match pointee(Some(&pt)) {
                    Some(Ty::Array(e, _)) => (**e).clone(),
                    Some(t) => t.clone(),
                    None => return Err(unsupported(self.line, "elem.addr of a non-pointer")),
                };
                let stride = size_of(&elem, self.line)?;
                self.get(p)?;
                if let Some(&k) = self.consts.get(i.as_str()) {
                    let it = self.ty(i)?;
                    let (signed, bits) = self.int_of(&it)?;
                    let k = norm_lit(k, signed, bits);
                    let off = (k as i32).wrapping_mul(stride as i32);
                    if off != 0 {
                        self.ops([Instr::I32Const(off), Instr::Num(I32Add)])?;
                    }
                } else {
                    let it = self.ty(i)?;
                    let (_, bits) = self.int_of(&it)?;
                    self.get(i)?;
                    if bits == 64 {
                        self.num(I32WrapI64)?;
                    }
                    if stride != 1 {
                        self.ops([Instr::I32Const(stride as i32), Instr::Num(I32Mul)])?;
                    }
                    self.num(I32Add)?;
                }
                self.set(d)
            }
            Op::FieldAddr(p, k) => {
                let pt = self.ty(p)?;
                let fs = match pointee(Some(&pt)) {
                    Some(Ty::Struct(_, fs)) => fs.clone(),
                    _ => return Err(unsupported(self.line, "field.addr of a non-struct")),
                };
                let mut off = 0u32;
                for f in fs.iter().take(*k as usize) {
                    off = off
                        .checked_add(size_of(f, self.line)?)
                        .ok_or_else(|| unsupported(self.line, "a struct past 4 GiB"))?;
                }
                self.get(p)?;
                if off != 0 {
                    self.ops([Instr::I32Const(off as i32), Instr::Num(I32Add)])?;
                }
                self.set(d)
            }
            Op::Load(p) | Op::AtomicLoad(p) => {
                let t = pointee(Some(&self.ty(p)?)).cloned().unwrap_or(Ty::Unit);
                self.get(p)?;
                self.load(&t)?;
                self.set(d)
            }
            Op::Store(p, v) | Op::AtomicStore(p, v) => {
                let t = pointee(Some(&self.ty(p)?)).cloned().unwrap_or(Ty::Unit);
                self.get(p)?;
                self.get(v)?;
                self.store(&t)
            }
            Op::AtomicAdd { ptr, val, .. } => {
                // One thread (W10): a load, an add and a store.
                let t = self.ty(val)?;
                let Some(dl) = self.dest(d) else {
                    return Err(unsupported(self.line, "atomic.rmw without a result"));
                };
                self.get(ptr)?;
                self.load(&t)?;
                self.op(Instr::LocalSet(dl.0))?;
                self.get(ptr)?;
                self.op(Instr::LocalGet(dl.0))?;
                self.get(val)?;
                match &t {
                    Ty::Int { bits: 64, .. } => self.num(I64Add)?,
                    Ty::Int { .. } => {
                        self.num(I32Add)?;
                        self.norm(&t)?;
                    }
                    Ty::Float { bits: 32 } => self.num(F32Add)?,
                    Ty::Float { bits: 64 } => self.num(F64Add)?,
                    t => return Err(unsupported(self.line, format!("atomic add on {t:?}"))),
                }
                self.store(&t)
            }
            Op::CopyBytes(dst, src, n) => {
                // `n` counts scalar leaves (the interpreter's slots), as on
                // cg-a64: bytes are `n` times the leaf size, or for leaves
                // of mixed sizes, the sizes of the first `n` leaves.
                let t = pointee(Some(&self.ty(dst)?)).cloned().unwrap_or(Ty::Unit);
                let nt = self.ty(n)?;
                let (signed, bits) = self.int_of(&nt)?;
                let konst = self
                    .consts
                    .get(n.as_str())
                    .map(|&k| norm_lit(k, signed, bits));
                let mut ls = Vec::new();
                if uniform_leaf(&t).is_none() && konst.is_some() {
                    leaves(&t, &mut ls);
                }
                self.get(dst)?;
                self.get(src)?;
                match (uniform_leaf(&t), konst) {
                    (Some(size), Some(k)) => {
                        let b = (k as u64)
                            .checked_mul(size)
                            .filter(|&b| b <= u32::MAX as u64);
                        let b = b.ok_or_else(|| unsupported(self.line, "copy.bytes past 4 GiB"))?;
                        self.op(Instr::I32Const(b as i32))?;
                    }
                    (Some(size), None) => {
                        self.get(n)?;
                        if bits == 64 {
                            self.num(I32WrapI64)?;
                        }
                        if size != 1 {
                            self.ops([Instr::I32Const(size as i32), Instr::Num(I32Mul)])?;
                        }
                    }
                    (None, Some(k)) if !ls.is_empty() => {
                        let mut b = 0u64;
                        for j in 0..(k.max(0) as u64) {
                            b += size_of(ls[(j % ls.len() as u64) as usize], self.line)? as u64;
                            if b > u32::MAX as u64 {
                                return Err(unsupported(self.line, "copy.bytes past 4 GiB"));
                            }
                        }
                        self.op(Instr::I32Const(b as i32))?;
                    }
                    _ => {
                        return Err(unsupported(
                            self.line,
                            format!("copy.bytes of {t:?} with a count not known statically"),
                        ));
                    }
                }
                self.call_helper(H_COPY)
            }
            Op::CriticalEnter | Op::CriticalExit => Ok(()),
            Op::Call(g, args) => {
                let idx = self.cx.funcs[g.as_str()];
                for a in args {
                    self.get(a)?;
                }
                self.op(Instr::Call(idx.0))?;
                let ret = self.cx.m.func(g).map_or(Ty::Unit, |f| f.ret.clone());
                if ret != Ty::Unit {
                    self.set(d)?;
                }
                Ok(())
            }
            Op::CallExtern(g, args) => {
                let idx = self.cx.funcs[g.as_str()];
                for a in args {
                    self.get(a)?;
                }
                self.op(Instr::Call(idx.0))?;
                let ret = self.cx.m.ext(g).map_or(Ty::Unit, |e| e.ret.clone());
                match ret {
                    Ty::Unit => Ok(()),
                    // A host may give any `i32` for a bool.
                    Ty::Bool => {
                        self.ops([Instr::I32Const(0), Instr::Num(I32Ne)])?;
                        self.set(d)
                    }
                    _ => self.set(d),
                }
            }
            Op::BoundsCheck(i, n) => {
                let t = self.ty(i)?;
                let (_, bits) = self.int_of(&t)?;
                self.get(i)?;
                self.get(n)?;
                self.num(if bits == 64 { I64GeU } else { I32GeU })?;
                self.trap_if(T_BOUNDS)
            }
            Op::HeapAlloc(_) | Op::HeapAllocN(..) | Op::HeapTryAllocN(..) | Op::HeapFree(_) => {
                Err(unsupported(
                    self.line,
                    format!(
                        "{}: heap.* (no allocator in the Wasm lowering yet)",
                        self.func.name
                    ),
                ))
            }
            Op::VolatileLoad(_) | Op::VolatileStore(..) => Err(unsupported(
                self.line,
                format!(
                    "{}: volatile.* (no device memory on the web)",
                    self.func.name
                ),
            )),
            Op::IntToPtr(..) => Err(unsupported(
                self.line,
                format!("{}: inttoptr", self.func.name),
            )),
            Op::FuncAddr(_) | Op::CallIndirect(..) | Op::FnPtrNull(_) | Op::FnPtrIsNull(_) => {
                Err(unsupported(
                    self.line,
                    format!(
                        "{}: function pointers (RFC-0011 Web step 4)",
                        self.func.name
                    ),
                ))
            }
            Op::GpuLocalId(_) | Op::GpuWorkgroupId(_) | Op::GpuBarrier | Op::GpuSharedAlloc(_) => {
                Err(unsupported(self.line, format!("{}: gpu.*", self.func.name)))
            }
        }
    }

    fn load(&mut self, t: &Ty) -> R<()> {
        let m = MemArg::new(0, 0);
        let op = match t {
            Ty::Int {
                signed: true,
                bits: 8,
            } => LoadOp::I32_8S,
            Ty::Int {
                signed: false,
                bits: 8,
            }
            | Ty::Bool => LoadOp::I32_8U,
            Ty::Int {
                signed: true,
                bits: 16,
            } => LoadOp::I32_16S,
            Ty::Int {
                signed: false,
                bits: 16,
            } => LoadOp::I32_16U,
            Ty::Int { bits: 32, .. } => LoadOp::I32,
            Ty::Int { bits: 64, .. } => LoadOp::I64,
            Ty::Float { bits: 32 } => LoadOp::F32,
            Ty::Float { bits: 64 } => LoadOp::F64,
            Ty::Ptr { .. } => {
                return self.ops([Instr::Load(LoadOp::I64, m), Instr::Num(NumOp::I32WrapI64)]);
            }
            t => return Err(unsupported(self.line, format!("load of {t:?}"))),
        };
        self.op(Instr::Load(op, m))
    }

    fn store(&mut self, t: &Ty) -> R<()> {
        let m = MemArg::new(0, 0);
        let op = match t {
            Ty::Int { bits: 8, .. } | Ty::Bool => StoreOp::I32_8,
            Ty::Int { bits: 16, .. } => StoreOp::I32_16,
            Ty::Int { bits: 32, .. } => StoreOp::I32,
            Ty::Int { bits: 64, .. } => StoreOp::I64,
            Ty::Float { bits: 32 } => StoreOp::F32,
            Ty::Float { bits: 64 } => StoreOp::F64,
            Ty::Ptr { .. } => {
                return self.ops([
                    Instr::Num(NumOp::I64ExtendI32U),
                    Instr::Store(StoreOp::I64, m),
                ]);
            }
            t => return Err(unsupported(self.line, format!("store of {t:?}"))),
        };
        self.op(Instr::Store(op, m))
    }

    fn bin(
        &mut self,
        o: BinOp,
        ovf: Option<Overflow>,
        a: &str,
        b: &str,
        d: &Option<String>,
    ) -> R<()> {
        use NumOp::*;
        let t = self.ty(a)?;
        if t == Ty::Bool {
            let n = match o {
                BinOp::And => I32And,
                BinOp::Or => I32Or,
                BinOp::Xor => I32Xor,
                o => return Err(unsupported(self.line, format!("{o:?} on bool"))),
            };
            self.get(a)?;
            self.get(b)?;
            self.num(n)?;
            return self.set(d);
        }
        let (signed, bits) = self.int_of(&t)?;
        let w = bits == 64;
        let pick = |n32: NumOp, n64: NumOp| if w { n64 } else { n32 };
        let Some(dl) = self.dest(d) else {
            return Err(Diag::new(
                "internal",
                self.line,
                "cg-wasm: a binary op without a result",
            ));
        };
        let trap = ovf == Some(Overflow::Trap);
        let bconst = self.consts.get(b).map(|&v| norm_lit(v, signed, bits));
        match o {
            BinOp::And | BinOp::Or | BinOp::Xor => {
                let n = match o {
                    BinOp::And => pick(I32And, I64And),
                    BinOp::Or => pick(I32Or, I64Or),
                    _ => pick(I32Xor, I64Xor),
                };
                self.get(a)?;
                self.get(b)?;
                self.num(n)?;
                self.op(Instr::LocalSet(dl.0))
            }
            BinOp::Add | BinOp::Sub | BinOp::Mul => {
                let n = match o {
                    BinOp::Add => pick(I32Add, I64Add),
                    BinOp::Sub => pick(I32Sub, I64Sub),
                    _ => pick(I32Mul, I64Mul),
                };
                if !trap {
                    self.get(a)?;
                    self.get(b)?;
                    self.num(n)?;
                    self.norm(&t)?;
                    return self.op(Instr::LocalSet(dl.0));
                }
                if bits < 32 {
                    // Exact in i32: overflow iff normalizing changes it.
                    self.get(a)?;
                    self.get(b)?;
                    self.num(n)?;
                    self.op(Instr::LocalTee(dl.0))?;
                    self.op(Instr::LocalGet(dl.0))?;
                    self.norm(&t)?;
                    self.num(I32Ne)?;
                    return self.trap_if(T_OVERFLOW);
                }
                if bits == 32 {
                    // Exact in i64: overflow iff it leaves the 32-bit range.
                    let s = self.scratch64();
                    let ext = if signed { I64ExtendI32S } else { I64ExtendI32U };
                    let n64 = match o {
                        BinOp::Add => I64Add,
                        BinOp::Sub => I64Sub,
                        _ => I64Mul,
                    };
                    self.get(a)?;
                    self.num(ext)?;
                    self.get(b)?;
                    self.num(ext)?;
                    self.num(n64)?;
                    self.op(Instr::LocalTee(s.0))?;
                    if signed {
                        self.ops([
                            Instr::LocalGet(s.0),
                            Instr::Num(I32WrapI64),
                            Instr::Num(I64ExtendI32S),
                            Instr::Num(I64Ne),
                        ])?;
                    } else {
                        self.ops([Instr::I64Const(0xffff_ffff), Instr::Num(I64GtU)])?;
                    }
                    self.trap_if(T_OVERFLOW)?;
                    return self.ops([
                        Instr::LocalGet(s.0),
                        Instr::Num(I32WrapI64),
                        Instr::LocalSet(dl.0),
                    ]);
                }
                // 64 bits: the wrapped result, then the overflow test.
                self.get(a)?;
                self.get(b)?;
                self.num(n)?;
                self.op(Instr::LocalSet(dl.0))?;
                let r = Instr::LocalGet(dl.0);
                match (o, signed) {
                    (BinOp::Add, true) => {
                        // ((a ^ r) & (b ^ r)) < 0
                        self.get(a)?;
                        self.op(r.clone())?;
                        self.num(I64Xor)?;
                        self.get(b)?;
                        self.op(r)?;
                        self.num(I64Xor)?;
                        self.ops([Instr::Num(I64And), Instr::I64Const(0), Instr::Num(I64LtS)])?;
                        self.trap_if(T_OVERFLOW)
                    }
                    (BinOp::Sub, true) => {
                        // ((a ^ b) & (a ^ r)) < 0
                        self.get(a)?;
                        self.get(b)?;
                        self.num(I64Xor)?;
                        self.get(a)?;
                        self.op(r)?;
                        self.num(I64Xor)?;
                        self.ops([Instr::Num(I64And), Instr::I64Const(0), Instr::Num(I64LtS)])?;
                        self.trap_if(T_OVERFLOW)
                    }
                    (BinOp::Add, false) => {
                        self.op(r)?;
                        self.get(a)?;
                        self.num(I64LtU)?;
                        self.trap_if(T_OVERFLOW)
                    }
                    (BinOp::Sub, false) => {
                        self.get(a)?;
                        self.get(b)?;
                        self.num(I64LtU)?;
                        self.trap_if(T_OVERFLOW)
                    }
                    (_, false) => {
                        // a != 0 && r / a != b
                        self.get(a)?;
                        self.ops([Instr::I64Const(0), Instr::Num(I64Ne)])?;
                        let x = self.f.if_(BlockType::Empty);
                        self.wrap(x)?;
                        self.op(r)?;
                        self.get(a)?;
                        self.num(I64DivU)?;
                        self.get(b)?;
                        self.num(I64Ne)?;
                        self.trap_if(T_OVERFLOW)?;
                        self.op(Instr::End)
                    }
                    (_, true) => {
                        // a == -1: overflow iff b == MIN; else a != 0 && r / a != b
                        self.get(a)?;
                        self.ops([Instr::I64Const(-1), Instr::Num(I64Eq)])?;
                        let x = self.f.if_(BlockType::Empty);
                        self.wrap(x)?;
                        self.get(b)?;
                        self.ops([Instr::I64Const(i64::MIN), Instr::Num(I64Eq)])?;
                        self.trap_if(T_OVERFLOW)?;
                        self.op(Instr::Else)?;
                        self.get(a)?;
                        self.ops([Instr::I64Const(0), Instr::Num(I64Ne)])?;
                        let y = self.f.if_(BlockType::Empty);
                        self.wrap(y)?;
                        self.op(r)?;
                        self.get(a)?;
                        self.num(I64DivS)?;
                        self.get(b)?;
                        self.num(I64Ne)?;
                        self.trap_if(T_OVERFLOW)?;
                        self.op(Instr::End)?;
                        self.op(Instr::End)
                    }
                }
            }
            BinOp::Div | BinOp::Rem => {
                if bconst.is_none_or(|k| k == 0) {
                    self.get(b)?;
                    self.num(pick(I32Eqz, I64Eqz))?;
                    self.trap_if(T_DIV0)?;
                }
                let n = match (o, signed) {
                    (BinOp::Div, true) => pick(I32DivS, I64DivS),
                    (BinOp::Div, false) => pick(I32DivU, I64DivU),
                    (_, true) => pick(I32RemS, I64RemS),
                    (_, false) => pick(I32RemU, I64RemU),
                };
                let min_neg1 =
                    o == BinOp::Div && signed && bits >= 32 && bconst.is_none_or(|k| k == -1);
                let (min, neg1) = if w {
                    (Instr::I64Const(i64::MIN), Instr::I64Const(-1))
                } else {
                    (Instr::I32Const(i32::MIN), Instr::I32Const(-1))
                };
                let eq = pick(I32Eq, I64Eq);
                if min_neg1 && trap {
                    // MIN / -1 overflows.
                    self.get(a)?;
                    self.op(min)?;
                    self.num(eq)?;
                    self.get(b)?;
                    self.op(neg1)?;
                    self.num(eq)?;
                    self.num(I32And)?;
                    self.trap_if(T_OVERFLOW)?;
                    self.get(a)?;
                    self.get(b)?;
                    self.num(n)?;
                    return self.op(Instr::LocalSet(dl.0));
                }
                if min_neg1 {
                    // Wrapping: x / -1 is 0 - x (MIN stays MIN), which Wasm's
                    // div_s would trap on.
                    let vt = if w { ValType::I64 } else { ValType::I32 };
                    self.get(b)?;
                    self.op(neg1)?;
                    self.num(eq)?;
                    let x = self.f.if_(BlockType::Value(vt));
                    self.wrap(x)?;
                    self.op(if w {
                        Instr::I64Const(0)
                    } else {
                        Instr::I32Const(0)
                    })?;
                    self.get(a)?;
                    self.num(pick(I32Sub, I64Sub))?;
                    self.op(Instr::Else)?;
                    self.get(a)?;
                    self.get(b)?;
                    self.num(n)?;
                    self.op(Instr::End)?;
                    return self.op(Instr::LocalSet(dl.0));
                }
                self.get(a)?;
                self.get(b)?;
                self.num(n)?;
                if o == BinOp::Div && signed && bits < 32 {
                    // -128 / -1 is 128 in i32.
                    if trap {
                        self.op(Instr::LocalTee(dl.0))?;
                        self.op(Instr::LocalGet(dl.0))?;
                        self.norm(&t)?;
                        self.num(I32Ne)?;
                        return self.trap_if(T_OVERFLOW);
                    }
                    self.norm(&t)?;
                }
                self.op(Instr::LocalSet(dl.0))
            }
            BinOp::Shl | BinOp::Shr => {
                if bconst.is_none_or(|k| k < 0 || k >= bits as i64) {
                    self.get(b)?;
                    if w {
                        self.ops([Instr::I64Const(64), Instr::Num(I64GeU)])?;
                    } else {
                        self.ops([Instr::I32Const(bits as i32), Instr::Num(I32GeU)])?;
                    }
                    self.trap_if(T_SHIFT)?;
                }
                let n = match (o, signed) {
                    (BinOp::Shl, _) => pick(I32Shl, I64Shl),
                    (_, true) => pick(I32ShrS, I64ShrS),
                    (_, false) => pick(I32ShrU, I64ShrU),
                };
                self.get(a)?;
                self.get(b)?;
                self.num(n)?;
                if o == BinOp::Shl {
                    self.norm(&t)?;
                }
                self.op(Instr::LocalSet(dl.0))
            }
        }
    }

    fn fcvt(&mut self, t: &Ty, a: &str, d: &Option<String>) -> R<()> {
        use NumOp::*;
        let s = self.ty(a)?;
        self.get(a)?;
        match (&s, t) {
            (Ty::Float { bits: sb }, Ty::Float { bits: tb }) => match (sb, tb) {
                (32, 64) => self.num(F64PromoteF32)?,
                (64, 32) => self.num(F32DemoteF64)?,
                (x, y) if x == y && (*x == 32 || *x == 64) => {}
                _ => return Err(unsupported(self.line, format!("fcvt {s:?} -> {t:?}"))),
            },
            (Ty::Int { .. } | Ty::Bool, Ty::Float { bits: tb }) => {
                let (signed, bits) = match s {
                    Ty::Int { signed, bits } => (signed, bits),
                    _ => (false, 1),
                };
                let n = match (*tb, bits == 64, signed) {
                    (32, false, true) => F32ConvertI32S,
                    (32, false, false) => F32ConvertI32U,
                    (32, true, true) => F32ConvertI64S,
                    (32, true, false) => F32ConvertI64U,
                    (64, false, true) => F64ConvertI32S,
                    (64, false, false) => F64ConvertI32U,
                    (64, true, true) => F64ConvertI64S,
                    (64, true, false) => F64ConvertI64U,
                    _ => return Err(unsupported(self.line, format!("fcvt {s:?} -> {t:?}"))),
                };
                self.num(n)?;
            }
            (Ty::Float { bits: sb }, Ty::Int { signed, bits }) => {
                // Check in f64 (exact for both widths): NaN fails both tests.
                if *sb == 32 {
                    self.num(F64PromoteF32)?;
                } else if *sb != 64 {
                    return Err(unsupported(self.line, format!("fcvt {s:?} -> {t:?}")));
                }
                let x = self.scratch_f64();
                self.op(Instr::LocalTee(x.0))?;
                let half = 2f64.powi(*bits as i32 - 1);
                let (lo, lo_op, hi) = match (signed, bits) {
                    (true, 64) => (-half, F64Ge, half),
                    (true, _) => (-half - 1.0, F64Gt, half),
                    (false, _) => (-1.0, F64Gt, 2.0 * half),
                };
                self.ops([
                    Instr::F64Const(lo),
                    Instr::Num(lo_op),
                    Instr::LocalGet(x.0),
                    Instr::F64Const(hi),
                    Instr::Num(F64Lt),
                    Instr::Num(I32And),
                    Instr::Num(I32Eqz),
                ])?;
                self.trap_if(T_FCVT)?;
                self.op(Instr::LocalGet(x.0))?;
                self.num(match (*bits == 64, *signed) {
                    (false, true) => I32TruncF64S,
                    (false, false) => I32TruncF64U,
                    (true, true) => I64TruncF64S,
                    (true, false) => I64TruncF64U,
                })?;
            }
            _ => return Err(unsupported(self.line, format!("fcvt {s:?} -> {t:?}"))),
        }
        self.set(d)
    }
}

fn cmp_op(c: CmpOp, t: &Ty) -> Option<NumOp> {
    use NumOp::*;
    let (w, signed) = match t {
        Ty::Int { signed, bits } => (if *bits == 64 { 64 } else { 32 }, *signed),
        Ty::Bool | Ty::Ptr { .. } => (32, false),
        Ty::Float { bits: 32 } => {
            return Some(match c {
                CmpOp::Eq => F32Eq,
                CmpOp::Ne => F32Ne,
                CmpOp::Lt => F32Lt,
                CmpOp::Le => F32Le,
                CmpOp::Gt => F32Gt,
                CmpOp::Ge => F32Ge,
            });
        }
        Ty::Float { bits: 64 } => {
            return Some(match c {
                CmpOp::Eq => F64Eq,
                CmpOp::Ne => F64Ne,
                CmpOp::Lt => F64Lt,
                CmpOp::Le => F64Le,
                CmpOp::Gt => F64Gt,
                CmpOp::Ge => F64Ge,
            });
        }
        _ => return None,
    };
    Some(match (c, w, signed) {
        (CmpOp::Eq, 32, _) => I32Eq,
        (CmpOp::Ne, 32, _) => I32Ne,
        (CmpOp::Lt, 32, true) => I32LtS,
        (CmpOp::Lt, 32, false) => I32LtU,
        (CmpOp::Le, 32, true) => I32LeS,
        (CmpOp::Le, 32, false) => I32LeU,
        (CmpOp::Gt, 32, true) => I32GtS,
        (CmpOp::Gt, 32, false) => I32GtU,
        (CmpOp::Ge, 32, true) => I32GeS,
        (CmpOp::Ge, 32, false) => I32GeU,
        (CmpOp::Eq, _, _) => I64Eq,
        (CmpOp::Ne, _, _) => I64Ne,
        (CmpOp::Lt, _, true) => I64LtS,
        (CmpOp::Lt, _, false) => I64LtU,
        (CmpOp::Le, _, true) => I64LeS,
        (CmpOp::Le, _, false) => I64LeU,
        (CmpOp::Gt, _, true) => I64GtS,
        (CmpOp::Gt, _, false) => I64GtU,
        (CmpOp::Ge, _, true) => I64GeS,
        (CmpOp::Ge, _, false) => I64GeU,
    })
}
