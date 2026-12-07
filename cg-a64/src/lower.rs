//! IR v0 -> AArch64 lowering (spec/ir-v0.md): a simple, correct code
//! generator that turns an `onuri_interp::ir::Module` into a static Linux
//! AArch64 ELF ([`lower`]) or an Android shared library ([`lower_so`]). It
//! mirrors `cg-x64`'s lowering (the same value model, runtime, traps and
//! stack policy); the calling convention is AAPCS64.
//!
//! **Values.** Every SSA value (parameter, block parameter, result) has an
//! 8-byte slot in the frame. Integers are kept sign- or zero-extended to 64
//! bits by their type, bools are 0/1, pointers are addresses, `f32`/`f64` are
//! their IEEE bits (an `f32` zero-extended). Each `stack.alloc` gets a fixed
//! region of the frame (re-executing it reuses the region). Memory layout is
//! packed: `Ty::size` bytes, struct fields back to back, no padding.
//!
//! **Frame.** `stp x29, x30, [sp, #-16]!; mov x29, sp`, then SP drops by the
//! frame size once and stays there for the whole body: from SP upwards lie
//! the outgoing stack-argument area, the value slots, a block-argument move
//! area (only for jumps with more than 16 arguments) and the `stack.alloc`
//! regions. SP is 16-byte aligned at every instruction.
//!
//! **Calls: AAPCS64** (IHI 0055). Integer, bool and pointer arguments go in
//! X0..X7, `f32`/`f64` in S0..S7/D0..D7, counted separately; the rest go
//! on the stack in 8-byte slots in order (the callee finds them at
//! `[x29 + 16 + 8k]`). Results come back in X0 or S0/D0. A callee does not
//! trust the bits above an argument's or result's width: integers narrower
//! than 64 bits and bools are re-extended on entry and after each call.
//! The lowering itself uses only the caller-saved registers X0..X17 and
//! V0..V7, so the callee-saved X19..X28 and D8..D15 are preserved by
//! construction, and X29/X30 are saved in the frame record. X8, the
//! indirect-result register, is never needed: IR v0 values are scalars,
//! and the frontend passes and returns aggregates through pointers (an
//! aggregate result is an out-pointer argument).
//!
//! **Stack.** At start the program raises the soft RLIMIT_STACK to the hard
//! limit, as the interpreter (the oracle) has no stack limit. Frames over a
//! page are allocated with stack probes (one store per page, then the rest),
//! so running out of stack always faults on the guard below the stack
//! (SIGSEGV) instead of reaching past it into other memory.
//!
//! **Traps.** `trap`, integer overflow in `.trap` mode, division by zero, a
//! shift not less than the width, a failed `bounds.check`, an out-of-range
//! float -> int conversion and the heap's failures end in `udf #k`: the
//! process dies by SIGILL, as `ud2` does on x86-64. The immediate `k` names
//! the kind ([`trap_kind`]), so a simulator or debugger can tell the traps
//! apart, and a jump into zeroed memory (`udf #0`) is never taken for one.
//! A conditional branch reaches only +-1 MiB, so the `udf` stubs are placed
//! near their branches: a stub is reused while it is in reach, and pending
//! stubs are emitted at the end of each function or, in a long one, behind
//! a branch over them every 256 KiB.
//!
//! **Runtime.** `@input_len() -> u32`, `@input(u32) -> u32` and
//! `@output(u32)` (the pilot `TaskHost` externs) are small assembly routines:
//! inputs are the decimal command-line arguments, each output is one decimal
//! line on stdout. `@input(i)` with `i >= input_len` exits with status 2
//! (the interpreter reports a runtime error there). After `entry` returns
//! the process exits with status 0. `@rand_seed() -> u64` is `getrandom`,
//! or 8 bytes of `/dev/urandom` when that fails (ADR-0030 amendment 2);
//! `@clock_now_ms() -> u64` is `clock_gettime(CLOCK_MONOTONIC)` in ms since
//! start. host.net is not supported yet.
//!
//! **Heap.** As on x86-64: `heap.alloc T` takes `max(8, size)` bytes rounded
//! up to 8 behind a 16-byte header (a liveness tag and the size);
//! `heap.free` pushes the block on a free list. Allocation takes the first
//! free block that is big enough, else bumps a pointer through 1 MiB chunks
//! from `mmap`. A failed `mmap` traps (RFC-0007 F3), except under
//! `heap.try_alloc_n`, which gets a null pointer back and gives `false`.
//! `heap.free` of a pointer that is not live from `heap.alloc*` traps too;
//! both first write the same `trap: ...` line to stderr as x86-64.
//!
//! **Atomics.** ARMv8.0 only (see the crate docs): `atomic.load` is LDAR,
//! `atomic.store` STLR, `atomic.rmw add` an LDAXR/STLXR loop. They need a
//! naturally aligned address (a misaligned one is SIGBUS), which the IR
//! verifier guarantees (spec/ir-v0.md, alignment of atomics).
//!
//! **Function pointers** (RFC-0011 section 4.2, Android step 1). Every
//! address-taken function has an entry in a jump table at the end of
//! `.text`, one `B fn` each, ordered by class (ADR-0022): by parameter and
//! result types, then `plain`, `no_heap`, `no_heap + ui_thread`,
//! `ui_thread`, so the functions a pointer type accepts are one contiguous
//! range. `func.addr` is a PC-relative `ADR` of the entry, and
//! `call_indirect` loads the pointer into X16 after the arguments are in
//! place and calls it with `BLR`: the same AAPCS64 call as `call`. Through a
//! type with `cap(no_heap)` or `cap(ui_thread)` the call first checks that
//! X16 lies in that type's range (`ADR`, `SUB`, `CMP`, `B.HS`) at an entry
//! boundary (`TST #3`, `B.NE`), else it traps `fnptr_class` (`udf #11`); null
//! and any forged address that is not a class entry fail it. (An address that
//! is another entry of the same class calls that function, where the
//! interpreter traps: ADR-0022 allows it, the class is what the rules read.) A
//! plain pointer type may hold a C function, so an address outside the table
//! is called unchecked (foreign code); an address inside the table must lie in
//! the plain type's own range too, so a capability-typed function or one of
//! another signature relabelled through memory into a plain slot traps.
//! `fnptr.null` is 0 and `fnptr.is_null` compares with 0.
//!
//! **Boundary checks** (RFC-0011 sections 4.1, 4.11 N2b). Foreign code may
//! enter an export or an address-taken function (`func.addr`) with any bits
//! in its argument registers, and a C function or a foreign pointer may
//! return any. Narrow integers are already re-extended at every entry and
//! after every call (above). In addition, at the entry of such a function
//! and after each `call_indirect` and `call_extern`, a `bool` above 1 traps
//! `boundary_bool` (`udf #9`) and a `ptr` that is 0 traps `boundary_null`
//! (`udf #10`): IR v0 has no null `ptr` and no `bool` but 0 and 1, so a
//! foreign value that is neither never becomes an IR value. A nullable
//! pointer crosses as `u64` or as a `fnptr` (`fnptr.null`). Calls between
//! IR functions are checked by the verifier instead and pay nothing.
//!
//! **Shared libraries.** [`lower_so`] builds an `ET_DYN` for the NDK from
//! the same lowering: position-independent data access, externs as imports
//! through the PLT, exports in `.dynsym`, no `_start` and no startup work.
//! Only there, `inttoptr` and `volatile.load`/`volatile.store` reach the
//! host's C memory by address (one access of the integer's width), a
//! plain `load` through an `inttoptr` to a struct reads a field of a
//! `#[layout(c)]` struct that foreign code gave (a `JNIEnv`'s function
//! table, ADR-0024), and
//! `func.addr` of an export gives its address for a C callback table as a
//! `u64` (the interim form of RFC-0014, until the frontend's function
//! pointers replace `export_addr`).
//!
//! **Not supported** (rejected with an error): `volatile.*` and `inttoptr`
//! in an executable, `gpu.*`, `handler(...)` functions, host.net and any
//! other extern of an executable. `critical.enter`/`critical.exit` are
//! no-ops.

use std::collections::HashMap;

use onuri_interp::ir::{BinOp, CmpOp, FOp, Func, Lit, Module, Op, Overflow, Space, Term, Ty};

use crate::Width::{W, X};
use crate::alias;
use crate::asm::{Asm, Label};
use crate::elf::{DATA_VADDR, TEXT_VADDR, write_exec_with_symbols};
use crate::elf_so::{
    Export, Import, Loc, Reloc, RelocKind, SharedObject, SymKind, Target, write_so,
};
use crate::{
    AddSub, Addr, Cond, Dp2Op, Dp3Op, Extend, FpOp2, FpSize, IndexExt, Inst, LogicOp, MemOp,
    MemSize, Reg, Shift, VReg, Width,
};

type R<T> = Result<T, String>;

const X0: Reg = Reg::X0;
const X1: Reg = Reg::X1;
const X2: Reg = Reg::X2;
const X8: Reg = Reg::X8;
/// Scratch registers of the instruction lowering.
const T0: Reg = Reg::X9;
const T1: Reg = Reg::X10;
const T2: Reg = Reg::X11;
const T3: Reg = Reg::X12;
const T4: Reg = Reg::X13;
const T5: Reg = Reg::X14;
const T6: Reg = Reg::X15;
/// IP0/IP1: address and constant scratch, never live across helpers.
const IP0: Reg = Reg::X16;
const IP1: Reg = Reg::X17;
const SP: Reg = Reg::SP;
const FP: Reg = Reg::FP;
const LR: Reg = Reg::LR;
const ZR: Reg = Reg::ZR;
const V0: VReg = VReg::V0;
const V1: VReg = VReg::V1;

/// Data segment: input count, pointer to argv[1], heap bump pointer, end of
/// the bump chunk, free-list head, clock origin, the `heap.try_alloc_n`
/// flag, the trap messages, then the IR globals.
const D_LEN: u64 = DATA_VADDR;
const D_ARGV: u64 = D_LEN + 8;
const D_CUR: u64 = D_LEN + 16;
const D_END: u64 = D_LEN + 24;
const D_FREE: u64 = D_LEN + 32;
const D_T0: u64 = D_LEN + 40;
/// Nonzero while `heap.try_alloc_n` calls the allocator: a failed `mmap`
/// returns 0 instead of trapping.
const D_TRY: u64 = D_LEN + 48;
const D_OOM: u64 = D_LEN + 56;
const D_BAD_FREE: u64 = D_OOM + OOM.len() as u64;
/// Written to stderr before the heap traps (the same text as x86-64).
const OOM: &[u8] = b"trap: heap allocation failed\n";
const BAD_FREE: &[u8] = b"trap: heap.free of a pointer not live from heap.alloc\n";
/// A live block's tag is its address XOR this; a freed block's tag is 0.
const LIVE: i64 = 0x5A3C_96E1_0F4B_D287u64 as i64;
/// Bytes the heap takes from `mmap` at a time (more for a bigger block).
const CHUNK: i64 = 1 << 20;
const PAGE: i64 = 4096;

/// The `udf` immediates of the trap kinds.
pub mod trap {
    /// The `trap` terminator.
    pub const TRAP: u16 = 1;
    /// Integer overflow in `.trap` mode.
    pub const OVERFLOW: u16 = 2;
    pub const DIV_ZERO: u16 = 3;
    /// A shift amount not less than the width.
    pub const SHIFT: u16 = 4;
    /// A failed `bounds.check`.
    pub const BOUNDS: u16 = 5;
    /// A float -> int conversion of NaN or an out-of-range value.
    pub const FCVT: u16 = 6;
    /// A failed heap allocation (after its message on stderr).
    pub const HEAP_OOM: u16 = 7;
    /// `heap.free` of a pointer that is not live (after its message on stderr).
    pub const BAD_FREE: u16 = 8;
    /// A `bool` from foreign code (an entry argument, a `call_indirect` or
    /// `call_extern` result) that is not 0 or 1 (RFC-0011 `boundary_bool`).
    pub const BOUNDARY_BOOL: u16 = 9;
    /// A null `ptr` from foreign code at the same places (RFC-0011
    /// `boundary_null`).
    pub const BOUNDARY_NULL: u16 = 10;
    /// A `call_indirect` through a `cap(no_heap)` or `cap(ui_thread)` type whose
    /// target is not in that type's class table (ADR-0022).
    pub const FNPTR_CLASS: u16 = 11;
}

/// The kind of trap a `udf` word stands for, in the oracle's words
/// (`cg-x64/tests/corpus`), or `None` if the word is not one of the
/// lowering's trap instructions (`udf #0`, zeroed memory, included).
pub fn trap_kind(word: u32) -> Option<&'static str> {
    if word >> 16 != 0 {
        return None;
    }
    Some(match word as u16 {
        trap::TRAP => "trap",
        trap::OVERFLOW => "overflow",
        trap::DIV_ZERO => "divide by zero",
        trap::SHIFT => "shift amount",
        trap::BOUNDS => "bounds",
        trap::FCVT => "fcvt",
        trap::HEAP_OOM => "heap allocation failed",
        trap::BAD_FREE => "bad heap.free",
        trap::BOUNDARY_BOOL => "boundary_bool",
        trap::BOUNDARY_NULL => "boundary_null",
        trap::FNPTR_CLASS => "fnptr_class",
        _ => return None,
    })
}

/// A pending trap stub is emitted once its first branch is this far back.
const STUB_FLUSH: usize = 256 << 10;
/// An emitted stub is reused by branches at most this far after it
/// (B.cond, CBZ and CBNZ reach 1 MiB).
const STUB_REUSE: usize = 768 << 10;

/// The trap stubs within reach of the code being emitted.
#[derive(Default)]
struct Stubs {
    /// Kind -> (label, byte offset) of the last stub emitted.
    bound: HashMap<u16, (Label, usize)>,
    /// Stubs branched to but not emitted yet: (kind, label, first branch).
    pending: Vec<(u16, Label, usize)>,
}

/// Linux AArch64 syscall numbers (asm-generic).
mod nr {
    pub const OPENAT: i64 = 56;
    pub const CLOSE: i64 = 57;
    pub const READ: i64 = 63;
    pub const WRITE: i64 = 64;
    pub const EXIT: i64 = 93;
    pub const CLOCK_GETTIME: i64 = 113;
    pub const GETRLIMIT: i64 = 163;
    pub const SETRLIMIT: i64 = 164;
    pub const MMAP: i64 = 222;
    pub const GETRANDOM: i64 = 278;
}

fn fp_size(t: &Ty) -> R<FpSize> {
    match t {
        Ty::Float { bits: 32 } => Ok(FpSize::S),
        Ty::Float { bits: 64 } => Ok(FpSize::D),
        _ => Err(format!("expected f32 or f64, got {t:?}")),
    }
}

/// The general-register width that holds a float's bits.
fn fp_w(s: FpSize) -> Width {
    match s {
        FpSize::S => W,
        FpSize::D => X,
    }
}

fn is_float(t: &Ty) -> bool {
    matches!(t, Ty::Float { .. })
}

fn int(t: &Ty) -> R<(bool, u8)> {
    match t {
        Ty::Int { signed, bits } => Ok((*signed, *bits)),
        _ => Err(format!("expected an integer, got {t:?}")),
    }
}

fn pointee(t: &Ty) -> R<&Ty> {
    match t {
        Ty::Ptr { pointee, .. } => Ok(pointee),
        _ => Err(format!("expected a pointer, got {t:?}")),
    }
}

fn ptr_to(like: &Ty, t: Ty) -> Ty {
    match like {
        Ty::Ptr {
            volatile, space, ..
        } => Ty::Ptr {
            volatile: *volatile,
            pointee: Box::new(t),
            space: *space,
        },
        _ => unreachable!("checked by pointee()"),
    }
}

fn private_ptr(t: Ty) -> Ty {
    Ty::Ptr {
        volatile: false,
        pointee: Box::new(t),
        space: Space::Private,
    }
}

/// `Ty::size` of a type the verifier accepted.
fn size(t: &Ty) -> u64 {
    t.size()
        .expect("the verifier rejects types whose size overflows")
}

fn scalar(t: &Ty) -> bool {
    matches!(
        t,
        Ty::Int { .. } | Ty::Bool | Ty::Float { .. } | Ty::Ptr { .. } | Ty::FnPtr(_)
    )
}

/// The scalars of `t` in memory order (what the interpreter calls slots).
fn flat<'t>(t: &'t Ty, out: &mut Vec<&'t Ty>) {
    match t {
        Ty::Array(e, n) => (0..*n).for_each(|_| flat(e, out)),
        Ty::Struct(_, fs) => fs.iter().for_each(|f| flat(f, out)),
        _ => out.push(t),
    }
}

/// A constant's 64-bit slot value; `None` if the literal does not fit `t`.
fn lit_bits(t: &Ty, l: Lit) -> Option<i64> {
    match (t, l) {
        (Ty::Int { signed, bits }, Lit::Int(i)) => {
            let fits = if *signed {
                i >= -(1i128 << (bits - 1)) && i < (1i128 << (bits - 1))
            } else {
                i >= 0 && i < (1i128 << bits)
            };
            fits.then_some(i as i64)
        }
        (Ty::Bool, Lit::Bool(b)) => Some(b as i64),
        (Ty::Float { bits: 32 }, Lit::Float(_, f)) => Some(f.to_bits() as i64),
        (Ty::Float { bits: 64 }, Lit::Float(d, _)) => Some(d.to_bits() as i64),
        // One rounding, as the interpreter does.
        (Ty::Float { bits: 32 }, Lit::Int(i)) if i < 0 => Some((i as i64 as f32).to_bits() as i64),
        (Ty::Float { bits: 32 }, Lit::Int(i)) => Some((i as u64 as f32).to_bits() as i64),
        (Ty::Float { bits: 64 }, Lit::Int(i)) if i < 0 => Some((i as i64 as f64).to_bits() as i64),
        (Ty::Float { bits: 64 }, Lit::Int(i)) => Some((i as u64 as f64).to_bits() as i64),
        _ => None,
    }
}

/// Where AAPCS64 puts each argument of these types: `Reg(n)` is X`n` or
/// V`n` (by the type), `Stack(k)` the 8-byte stack slot `k`. Also returns
/// the number of stack slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArgLoc {
    Reg(u8),
    Stack(u32),
}

fn arg_locs<'t>(tys: impl Iterator<Item = &'t Ty>) -> (Vec<ArgLoc>, u32) {
    let (mut ngrn, mut nsrn, mut nstack) = (0u8, 0u8, 0u32);
    let locs = tys
        .map(|t| {
            let next = if is_float(t) { &mut nsrn } else { &mut ngrn };
            if *next < 8 {
                *next += 1;
                ArgLoc::Reg(*next - 1)
            } else {
                nstack += 1;
                ArgLoc::Stack(nstack - 1)
            }
        })
        .collect();
    (locs, nstack)
}

/// IR symbols this backend's runtime names besides `entry`, handlers and exports: roots of
/// `ir::prune` (RFC-0012 §4.9 roots 5 and 6). The runtime is machine code that implements
/// externs and calls only `entry`, so the list is empty; a routine that calls or reads an IR
/// item by name must add it here.
pub const IR_ROOTS: &[&str] = &[];

/// Lowers `m` to a static Linux AArch64 executable.
///
/// The module is pruned first (`ir::prune`, RFC-0012 §4.9): an item no root reaches is not
/// in the image, and an extern no kept code calls gets no runtime routine. Extern
/// declarations are checked on the module as written, so an unsupported or mistyped extern is
/// an error even when nothing calls it (spec/ir-v0.md section 8.1). No runtime mode depends
/// on which externs are declared (the clock origin set at start is read only by
/// `@clock_now_ms`).
pub fn lower(m: &Module) -> R<Vec<u8>> {
    onuri_interp::check::verify(m).map_err(|e| e[0].to_json())?;
    // RFC-0011 sections 4.5 and 4.6: an import is bound by the dynamic loader, and this form
    // is a static executable with none. A shared library has them (`lower_so`). Read from
    // the module as written (spec/ir-v0.md section 8.1).
    if let Some((item, lib)) = m.import_use() {
        return Err(onuri_interp::Diag::new(
            "unsupported_target",
            0,
            format!(
                "import(\"{lib}\", …) needs a shared library: a static AArch64 executable has no dynamic imports (RFC-0011 4.5); build the program as a C library"
            ),
        )
        .with("target", "aarch64 static executable")
        .with("inst", "import")
        .with("fn", item)
        .to_json());
    }
    // A native target: an export not `cap(ui_thread)` is any-thread (RFC-0012 §4.7.3).
    onuri_interp::check::threads(m, false).map_err(|e| e[0].to_json())?;
    let declared = m;
    let pruned = onuri_interp::ir::prune(m, IR_ROOTS).map_err(|d| d.to_json())?;
    onuri_interp::ir::prune::require(&pruned, "cg-a64", IR_ROOTS).map_err(|d| d.to_json())?;
    let m = &pruned;
    let mut cg = Cg::new(m, declared, None)?;
    let entry = m
        .fns
        .iter()
        .find(|f| f.attrs.entry)
        .ok_or("no `entry` function")?;
    if !entry.params.is_empty() {
        return Err(format!(
            "{}: the entry function takes no parameters",
            entry.name
        ));
    }
    let data = cg.globals()?;
    cg.start(cg.fns[&entry.name])?;
    cg.runtime()?;
    cg.funcs()?;
    // RFC-0008 9.1: an exported function keeps its symbol in the image.
    let exports: Vec<(String, u64)> = cg
        .exports()
        .into_iter()
        .map(|(sym, at, _)| (sym, at))
        .collect();
    let text = cg.a.finish()?;
    write_exec_with_symbols(&text, &data, 0, &exports)
}

/// What [`lower_so`] builds: the library's name and the libraries its
/// imports come from.
#[derive(Clone, Debug)]
pub struct SoOptions {
    /// `DT_SONAME`, for example `libonuri_l1.so`.
    pub soname: String,
    /// `DT_NEEDED`, in order (for example `libandroid.so`, `liblog.so`): the libraries of the
    /// externs that carry no `import("lib", "sym")`. The library of each import that kept
    /// code calls is added after these (RFC-0011 4.5).
    pub needed: Vec<String>,
}

/// What a range of `.text` holds, for checks on the generated code (ADR-0010
/// criterion 1e).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeKind {
    /// An IR function lowered from the program's own source (exported or
    /// not, its drop glue included), with its trap stubs.
    Func,
    /// A std function the frontend adds (`onuri_interp::front::is_std_helper`:
    /// the text library, collection methods).
    Std,
    /// A routine the lowering inserts (`heap.alloc`, `heap.free`, the
    /// static runtime's externs).
    Runtime,
}

/// A shared library from [`lower_so`] and the map of its `.text`.
#[derive(Clone, Debug)]
pub struct SoImage {
    /// The ELF file.
    pub file: Vec<u8>,
    /// (name, kind, start, end): byte ranges in `.text`, in address order.
    /// A function's name is its IR name (`@sym` for an export).
    pub code: Vec<(String, CodeKind, u64, u64)>,
}

/// `@rand_seed() -> u64`, the `Map` hash seed (spec/ir-v0.md §7): the runtime's `getrandom`
/// routine in an executable and in a shared library alike.
fn is_seed(name: &str, params: &[Ty], ret: &Ty) -> bool {
    name == "rand_seed"
        && params.is_empty()
        && *ret
            == (Ty::Int {
                signed: false,
                bits: 64,
            })
}

/// Lowers `m` to an AArch64 `ET_DYN` shared library for the NDK (ADR-0010
/// criteria 1b, 1d), written by [`crate::elf_so`].
///
/// - **Position-independent.** Data is reached with `ADRP` + `ADD`
///   (`:pg_hi21:`, `:lo12:`), which the writer resolves; a function
///   address (`func.addr`, RFC-0014) is a PC-relative `ADR`, which reaches
///   +-1 MiB, so a library whose `.text` is larger fails to build with an
///   offset error rather than miscompiling (ADRP + ADD lifts the limit when
///   one needs it); calls are `BL`. Nothing in `.text` is relocated at
///   load (no `DT_TEXTREL`).
/// - **C library only.** The module must come from
///   `onuri_interp::front::compile_library` (`Module::c_library`): its
///   extern calls and `Volatile` accesses were checked to be in `unsafe`.
/// - **Imports.** Every `extern fn` is an undefined symbol that the
///   `needed` libraries define, and a `call_extern` is a `BL` to its PLT
///   stub, which jumps through the GOT. The static runtime's externs
///   (`input`, `output`, ...) have no meaning in a library and are imports
///   like any other, except `@rand_seed() -> u64` (the `Map` seed), which
///   is the runtime's own `getrandom` routine here too: no host provides
///   it, so none can call back from it (ADR-0030).
/// - **Exports.** Exactly the `export("sym")` functions are defined in
///   `.dynsym` (RFC-0008 9.1). They follow AAPCS64, as every lowered
///   function does, so C calls them directly.
/// - **No startup work (A6).** There is no `_start` and no initializer: an
///   `entry` function is rejected, globals are initialized data, and the
///   heap (only if the module uses `heap.*`) starts empty and maps its
///   first chunk on the first allocation.
pub fn lower_so(m: &Module, opts: &SoOptions) -> R<SoImage> {
    if let Some(f) = m.fns.iter().find(|f| f.attrs.entry) {
        return Err(format!(
            "{}: a shared library has no `entry` function; the host calls its exports",
            f.name
        ));
    }
    if !m.c_library {
        return Err(
            "a shared library needs a module compiled as a C library (front::compile_library, RFC-0014)"
                .into(),
        );
    }
    onuri_interp::check::verify(m).map_err(|e| e[0].to_json())?;
    // A C library on a native target: an export not `cap(ui_thread)` may be called from any
    // thread (RFC-0012 §4.7.3, B2); NativeActivity callbacks are `ui_thread`.
    onuri_interp::check::threads(m, false).map_err(|e| e[0].to_json())?;
    // Pruned like an executable (spec/ir-v0.md section 8.1): the roots are the exports, and
    // an extern no kept code calls is not imported.
    let declared = m;
    let pruned = onuri_interp::ir::prune(m, IR_ROOTS).map_err(|d| d.to_json())?;
    onuri_interp::ir::prune::require(&pruned, "cg-a64", IR_ROOTS).map_err(|d| d.to_json())?;
    let m = &pruned;
    let mut cg = Cg::new(m, declared, Some(Pic::default()))?;
    let data = cg.globals()?;
    cg.runtime()?;
    cg.funcs()?;
    let exports = cg.exports();
    let mut code = std::mem::take(&mut cg.code);
    code.sort_by_key(|c| c.2);
    let pic = cg.pic.take().expect("PIC state");
    let relocs = pic
        .relocs
        .into_iter()
        .map(|(at, kind, target)| Reloc {
            at: Loc::text(at as u64),
            kind,
            target: match target {
                PicTarget::Data(off) => Target::Local(Loc::data(off)),
                PicTarget::Import(i) => Target::Import(i),
            },
            addend: 0,
        })
        .collect();
    // `DT_NEEDED`: the caller's list, then the library of each `import("lib", "sym")` that
    // kept code calls, in declaration order, once each (RFC-0011 4.5). An import nothing
    // calls was pruned and adds no library.
    let mut needed = opts.needed.clone();
    for e in &m.externs {
        if let Some((lib, _)) = &e.attrs.import
            && !needed.contains(lib)
        {
            needed.push(lib.clone());
        }
    }
    let so = SharedObject {
        soname: opts.soname.clone(),
        needed,
        text: cg.a.finish()?,
        data,
        exports: exports
            .into_iter()
            .map(|(name, at, size)| Export {
                name,
                at: Loc::text(at),
                kind: SymKind::Func,
                size,
            })
            .collect(),
        imports: pic
            .imports
            .into_iter()
            .map(|name| Import {
                name,
                kind: SymKind::Func,
            })
            .collect(),
        relocs,
        ..Default::default()
    };
    let file = write_so(&so).map_err(|e| e.to_string())?;
    Ok(SoImage { file, code })
}

/// What a relocation of position-independent code refers to.
#[derive(Clone, Copy, Debug)]
enum PicTarget {
    /// A byte offset in the data section.
    Data(u64),
    /// An index into [`Pic::imports`].
    Import(usize),
}

/// The state of a shared-library lowering.
#[derive(Default)]
struct Pic {
    /// (byte offset in `.text`, kind, target), for the writer to resolve.
    relocs: Vec<(usize, RelocKind, PicTarget)>,
    /// Imported symbols: the externs, in declaration order.
    imports: Vec<String>,
    by_name: HashMap<String, usize>,
}

/// What a call goes to.
#[derive(Clone, Copy)]
enum Callee {
    Label(Label),
    /// An import's PLT stub (shared library).
    Import(usize),
    /// The function pointer in this value slot (SP offset): `call_indirect`, with the class
    /// check its type needs.
    Slot(i64, Option<ClassCheck>),
}

/// What a `call_indirect` checks before `BLR` (ADR-0022).
#[derive(Clone, Copy)]
struct ClassCheck {
    /// The class range the target must lie in: first entry, length in bytes.
    first: Label,
    len: i64,
    /// A plain type: an address outside the whole table (first entry, length) is foreign and
    /// passes; only an address inside it must lie in the class range.
    plain: Option<(Label, i64)>,
}

/// The class table of the address-taken functions (ADR-0022): entries in table order, each
/// with its function's name, signature and entry label.
#[derive(Default)]
struct Classes {
    entries: Vec<(String, onuri_interp::ir::FnSig, Label)>,
    /// The label just past the last entry.
    end: Option<Label>,
}

impl Classes {
    fn new(m: &Module, a: &mut Asm) -> Self {
        let rank = |s: &onuri_interp::ir::FnSig| match (s.no_heap, s.ui_thread) {
            (false, false) => 0,
            (true, false) => 1,
            (true, true) => 2,
            (false, true) => 3,
        };
        // Shapes (parameter and result types) in first-seen order, then the four groups.
        let taken = m.address_taken();
        let mut shapes: Vec<(Vec<Ty>, Ty)> = Vec::new();
        for g in &taken {
            let s = g.sig();
            if !shapes.iter().any(|(p, r)| *p == s.params && *r == s.ret) {
                shapes.push((s.params, s.ret));
            }
        }
        let mut entries = Vec::new();
        for (p, r) in &shapes {
            let mut group: Vec<_> = taken
                .iter()
                .map(|g| (g.name.clone(), g.sig()))
                .filter(|(_, s)| s.params == *p && s.ret == *r)
                .collect();
            group.sort_by_key(|(_, s)| rank(s));
            entries.extend(group.into_iter().map(|(n, s)| (n, s, a.label())));
        }
        Classes {
            end: Some(a.label()),
            entries,
        }
    }

    /// The whole table: first entry and length in bytes, `None` when it is empty.
    fn table(&self) -> Option<(Label, i64)> {
        let first = self.entries.first()?;
        Some((first.2, 4 * self.entries.len() as i64))
    }

    fn entry(&self, f: &str) -> Option<Label> {
        self.entries.iter().find(|e| e.0 == f).map(|e| e.2)
    }

    /// The range a checked pointer of type `sig` must lie in: its first entry and its length in
    /// bytes (0 when no function is in the class, so every call traps).
    fn range(&self, sig: &onuri_interp::ir::FnSig) -> R<(Label, i64)> {
        let at: Vec<usize> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, (_, s, _))| {
                onuri_interp::check::coerces(
                    &Ty::FnPtr(Box::new(s.clone())),
                    &Ty::FnPtr(Box::new(sig.clone())),
                )
            })
            .map(|(k, _)| k)
            .collect();
        let Some(&lo) = at.first() else {
            return Ok((self.end.expect("labels"), 0));
        };
        if at.iter().enumerate().any(|(k, &i)| i != lo + k) {
            return Err(format!("internal: the class of {sig:?} is not contiguous"));
        }
        Ok((self.entries[lo].2, 4 * at.len() as i64))
    }
}

/// The value that is the `JNIEnv*` of `#[jni_on_load]`, when `f` holds exactly what the
/// frontend's `jnix_env_call` generates in the generated load function (ADR-0041 decision 5):
///
/// ```text
/// fn @jnix_load(%env: u64) -> i32          ; not an export
///     %fp = func.addr @jnix_on_load_w      ; fn @jnix_on_load_w(ptr<{Env}, private>) -> i32
///     %p = inttoptr %env, ptr<{Env}, private>
///     %r = call_indirect %fp(%p)
/// ```
///
/// The three instructions are next to each other in one block; `%p` and `%fp` have no other
/// use; `%env` is the function's own parameter, the word `GetEnv` wrote; `Env` is the one-word
/// struct a `JNIEnv` is; the pointer is neither volatile nor in another space; and the function
/// holds no other `inttoptr` to a struct named `Env`; and `@jnix_load` is called only by the
/// exported `@JNI_OnLoad` and its address is never taken. `None` for every other shape: the
/// pointer is then foreign memory like any other, which no call takes. IR pointers carry no
/// mutability (`&Env` and `&mut Env` are one type), so what keeps the callee from writing
/// through it is the same as for a native's own `env`: the frontend, which generates
/// `@jnix_on_load_w` with a `&Env` parameter.
fn env_call<'f>(m: &Module, f: &'f Func) -> Option<&'f str> {
    let u64t = Ty::Int {
        signed: false,
        bits: 64,
    };
    let i32t = Ty::Int {
        signed: true,
        bits: 32,
    };
    let env_ptr = Ty::Ptr {
        volatile: false,
        pointee: Box::new(Ty::Struct("Env".into(), vec![u64t.clone()])),
        space: Space::Private,
    };
    let [(word, wt)] = f.params.as_slice() else {
        return None;
    };
    if f.name != "@jnix_load" || f.attrs.export.is_some() || *wt != u64t || f.ret != i32t {
        return None;
    }
    // Its callers: the word is what `GetEnv` wrote only when the generated `JNI_OnLoad` passes
    // it. So every `call @jnix_load` is in the function exported as `JNI_OnLoad`, and no
    // function takes its address (a pointer could be called with any word).
    let from_on_load = m.fns.iter().all(|g| {
        let on_load = g.name == "@JNI_OnLoad" && g.attrs.export.as_deref() == Some("JNI_OnLoad");
        g.blocks.iter().flat_map(|b| &b.insts).all(|i| match &i.op {
            Op::Call(n, _) => n != "@jnix_load" || on_load,
            Op::FuncAddr(n) => n != "@jnix_load",
            _ => true,
        })
    });
    if !from_on_load {
        return None;
    }
    let callee = m.func("@jnix_on_load_w")?;
    if callee.attrs.export.is_some()
        || callee.ret != i32t
        || callee.params.len() != 1
        || callee.params[0].1 != env_ptr
    {
        return None;
    }
    let is_env = |i: &onuri_interp::ir::Inst| {
        matches!(&i.op, Op::IntToPtr(_, Ty::Ptr { pointee, .. })
            if matches!(&**pointee, Ty::Struct(n, _) if n == "Env"))
    };
    let all = || f.blocks.iter().flat_map(|b| &b.insts);
    if all().filter(|i| is_env(i)).count() != 1 {
        return None;
    }
    let (b, k) = f
        .blocks
        .iter()
        .find_map(|b| b.insts.iter().position(is_env).map(|k| (b, k)))?;
    let (get, cast, call) = (
        b.insts.get(k.checked_sub(1)?)?,
        &b.insts[k],
        b.insts.get(k + 1)?,
    );
    let (fp, p) = (get.dest.as_deref()?, cast.dest.as_deref()?);
    let shape = matches!(&get.op, Op::FuncAddr(g) if g == "@jnix_on_load_w")
        && matches!(&cast.op, Op::IntToPtr(a, t) if a == word && *t == env_ptr)
        && matches!(&call.op, Op::CallIndirect(c, args) if c == fp && args.as_slice() == [p]);
    if !shape {
        return None;
    }
    // No other use of the pointer or of the code address, in an instruction or a terminator.
    let uses = |v: &str| {
        let in_insts = all()
            .flat_map(|i| onuri_interp::check::operands(&i.op))
            .filter(|o| *o == v)
            .count();
        let in_terms = f
            .blocks
            .iter()
            .flat_map(|b| term_operands(&b.term))
            .filter(|o| *o == v)
            .count();
        in_insts + in_terms
    };
    (uses(p) == 1 && uses(fp) == 1).then_some(p)
}

/// The values a terminator reads.
fn term_operands(t: &Term) -> Vec<&str> {
    match t {
        Term::Br(_, a) => a.iter().map(String::as_str).collect(),
        Term::CondBr(c, (_, a), (_, x)) => std::iter::once(c.as_str())
            .chain(a.iter().map(String::as_str))
            .chain(x.iter().map(String::as_str))
            .collect(),
        Term::Switch(c, (_, a), cs) => std::iter::once(c.as_str())
            .chain(a.iter().map(String::as_str))
            .chain(
                cs.iter()
                    .flat_map(|(_, (_, x))| x.iter().map(String::as_str)),
            )
            .collect(),
        Term::Ret(Some(v)) => vec![v.as_str()],
        Term::Ret(None) | Term::Trap(_) => vec![],
    }
}

/// The pointers into foreign C memory that an `inttoptr` to a non-volatile struct pointer
/// gives (a `#[layout(c)]` struct foreign code handed over, ADR-0024 decision 1), and every
/// `field.addr`/`elem.addr` derived from one, are only stepped through and read: such a value
/// may be the pointer of `field.addr`, `elem.addr` and `load`, and nothing else. No store,
/// atomic, `copy.bytes`, `heap.free`, call argument, return or block argument takes one, so
/// the IR-level relaxation is exactly the read the frontend's `(*s.f).g` makes
/// (spec/ir-v0.md section 4).
///
/// One more use is accepted (ADR-0037 decision 7, tightened by ADR-0041 decision 5): the
/// `JNIEnv*` that `GetEnv` wrote at load, given to `#[jni_on_load]` as the JVM gives a native
/// its `env`. It is accepted in exactly the form the frontend's `jnix_env_call` generates
/// ([`env_call`]) and in no other.
fn foreign_struct_ptrs(m: &Module, f: &Func, ty: &HashMap<String, Ty>) -> R<()> {
    let mut foreign: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let env_call = env_call(m, f);
    // `field.addr` may come before the `inttoptr` it uses in block order: repeat to a fixpoint.
    loop {
        let before = foreign.len();
        for i in f.blocks.iter().flat_map(|b| &b.insts) {
            let Some(d) = i.dest.as_deref() else { continue };
            let from = match &i.op {
                Op::IntToPtr(..) => matches!(
                    ty.get(d),
                    Some(Ty::Ptr {
                        volatile: false,
                        ..
                    })
                ),
                Op::FieldAddr(p, _) | Op::ElemAddr(p, _) => foreign.contains(p.as_str()),
                _ => false,
            };
            if from {
                foreign.insert(d);
            }
        }
        if foreign.len() == before {
            break;
        }
    }
    if foreign.is_empty() {
        return Ok(());
    }
    let bad = |what: &str, v: &str, line: usize| {
        Err(format!(
            "line {line}: `{v}` points into foreign C memory (`inttoptr` to a struct, ADR-0024): it is only read through `field.addr`, `elem.addr` and `load`, not used by {what}"
        ))
    };
    for b in &f.blocks {
        for i in &b.insts {
            let allowed: Option<&str> = match &i.op {
                Op::FieldAddr(p, _) | Op::ElemAddr(p, _) | Op::Load(p) => Some(p.as_str()),
                _ => None,
            };
            let env_arg = |v: &str| env_call == Some(v) && matches!(&i.op, Op::CallIndirect(..));
            for v in onuri_interp::check::operands(&i.op) {
                if foreign.contains(v) && allowed != Some(v) && !env_arg(v) {
                    return bad(op_name(&i.op), v, i.line);
                }
            }
        }
        if let Some(v) = term_operands(&b.term)
            .into_iter()
            .find(|v| foreign.contains(v))
        {
            return bad("a return or a block argument", v, b.term_line);
        }
    }
    Ok(())
}

/// The IR mnemonic of `op`, for errors.
fn op_name(op: &Op) -> &'static str {
    match op {
        Op::Store(..) => "store",
        Op::AtomicLoad(_) => "atomic.load",
        Op::AtomicStore(..) => "atomic.store",
        Op::AtomicAdd { .. } => "atomic.rmw",
        Op::CopyBytes(..) => "copy.bytes",
        Op::HeapFree(_) => "heap.free",
        Op::Call(..) | Op::CallExtern(..) | Op::CallIndirect(..) => "a call argument",
        _ => "this instruction",
    }
}

impl<'m> Cg<'m> {
    /// Verifies `m` and makes a label for every function and runtime
    /// routine it needs.
    /// `m` is the verified, pruned module; `declared` the module as written, whose
    /// externs an executable checks against its runtime (spec/ir-v0.md section 8.1).
    fn new(m: &'m Module, declared: &Module, pic: Option<Pic>) -> R<Self> {
        let mut cg = Cg {
            structs: m.structs(),
            a: Asm::new(),
            m,
            fns: HashMap::new(),
            globals: HashMap::new(),
            stubs: Stubs::default(),
            rt: HashMap::new(),
            pic,
            code: Vec::new(),
            classes: Classes::default(),
            foreign: m
                .fns
                .iter()
                .filter(|f| f.attrs.export.is_some())
                .chain(m.address_taken())
                .map(|f| f.name.clone())
                .collect(),
        };
        for f in &m.fns {
            if f.attrs.interrupt.is_some() || f.attrs.kernel {
                return Err(format!(
                    "{}: handler functions are not supported by the AArch64 backend",
                    f.name
                ));
            }
            let l = cg.a.label();
            cg.fns.insert(f.name.clone(), l);
        }
        if let Some(pic) = &mut cg.pic {
            // A library imports every extern that kept code calls from its `needed`
            // libraries, except the `Map` seed: `@rand_seed() -> u64` is the runtime's own
            // `getrandom` routine, as in an executable, so no host provides it and none can
            // call back from it (ADR-0030).
            for e in &m.externs {
                let name = e.name.trim_start_matches('@');
                if is_seed(name, &e.params, &e.ret) {
                    if e.attrs.import.is_some() {
                        return Err(format!(
                            "extern @{name}: the `Map` seed is the runtime's own routine and is never imported from a library (ADR-0030)"
                        ));
                    }
                    let l = cg.a.label();
                    cg.rt.insert(name.to_string(), l);
                    continue;
                }
                pic.by_name.insert(name.to_string(), pic.imports.len());
                pic.imports.push(name.to_string());
            }
        }
        for e in declared.externs.iter().filter(|_| cg.pic.is_none()) {
            let name = e.name.trim_start_matches('@');
            let int = |signed, bits| Ty::Int { signed, bits };
            let (u32t, u64t) = (int(false, 32), int(false, 64));
            let want = match name {
                "input_len" => (vec![], u32t.clone()),
                "input" => (vec![u32t.clone()], u32t.clone()),
                "output" => (vec![u32t.clone()], Ty::Unit),
                "clock_now_ms" | "rand_seed" => (vec![], u64t),
                _ => {
                    return Err(format!(
                        "extern @{name} is not supported by the native runtime"
                    ));
                }
            };
            if (e.params.clone(), e.ret.clone()) != want {
                return Err(format!("extern @{name} has the wrong signature"));
            }
            // A routine only for an extern that kept code calls.
            if m.ext(&e.name).is_some() {
                let l = cg.a.label();
                cg.rt.insert(name.to_string(), l);
            }
        }
        // A module with no heap.* instruction links no allocator (RFC-0007, E1).
        let heap = m
            .fns
            .iter()
            .flat_map(|f| &f.blocks)
            .flat_map(|b| &b.insts)
            .any(|i| {
                matches!(
                    i.op,
                    Op::HeapAlloc(_) | Op::HeapAllocN(..) | Op::HeapTryAllocN(..) | Op::HeapFree(_)
                )
            });
        let mut internal = vec![];
        if heap {
            internal.extend(["heap.alloc", "heap.free", "heap.oom"]);
        }
        if cg.rt.contains_key("clock_now_ms") {
            internal.push("clock.raw");
        }
        for n in internal {
            let l = cg.a.label();
            cg.rt.insert(n.to_string(), l);
        }
        Ok(cg)
    }

    /// Lowers every IR function, recording its range of `.text`.
    fn funcs(&mut self) -> R<()> {
        let m = self.m;
        self.classes = Classes::new(m, &mut self.a);
        for f in &m.fns {
            let start = self.a.here() as u64;
            self.func(f).map_err(|e| format!("{}: {e}", f.name))?;
            let end = self.a.here() as u64;
            let kind = if onuri_interp::front::is_std_helper(&f.name) {
                CodeKind::Std
            } else {
                CodeKind::Func
            };
            self.code.push((f.name.clone(), kind, start, end));
        }
        // The class table: one `B fn` per address-taken function, in class order.
        let start = self.a.here() as u64;
        let entries: Vec<(String, Label)> = self
            .classes
            .entries
            .iter()
            .map(|(n, _, l)| (n.clone(), *l))
            .collect();
        for (n, l) in entries {
            self.bind(l)?;
            let target = self.fns[n.as_str()];
            self.b(target)?;
        }
        self.bind(self.classes.end.expect("labels"))?;
        let end = self.a.here() as u64;
        if end > start {
            self.code
                .push(("fnptr.table".into(), CodeKind::Runtime, start, end));
        }
        Ok(())
    }

    /// (symbol, offset in `.text`, size) of every exported function.
    fn exports(&self) -> Vec<(String, u64, u64)> {
        self.m
            .fns
            .iter()
            .filter_map(|f| {
                let sym = f.attrs.export.as_ref()?;
                let &(_, _, start, end) = self.code.iter().find(|c| c.0 == f.name)?;
                Some((sym.clone(), start, end - start))
            })
            .collect()
    }
}

struct Cg<'m> {
    a: Asm,
    m: &'m Module,
    /// The module's struct definitions: `field.addr` through a struct written without
    /// fields steps by the definition of its name (ADR-0038 decision 8).
    structs: onuri_interp::ir::Structs<'m>,
    fns: HashMap<String, Label>,
    /// Address and type of each global.
    globals: HashMap<String, (u64, Ty)>,
    stubs: Stubs,
    /// Runtime routines by extern name.
    rt: HashMap<String, Label>,
    /// Set when lowering a shared library ([`lower_so`]).
    pic: Option<Pic>,
    /// (name, kind, start, end) of each function and runtime routine in `.text`.
    code: Vec<(String, CodeKind, u64, u64)>,
    /// Functions foreign code may enter: exports and address-taken functions, which check
    /// their arguments (RFC-0011 sections 4.1, 4.11).
    foreign: std::collections::HashSet<String>,
    /// The jump table of the address-taken functions (ADR-0022).
    classes: Classes,
}

/// One function being lowered: value slots (SP offsets), types, constants.
struct Frame {
    slot: HashMap<String, i64>,
    ty: HashMap<String, Ty>,
    konst: HashMap<String, i128>,
    /// SP offset of the block-argument move area (jumps with > 16 arguments).
    mv: i64,
}

impl Frame {
    fn at(&self, v: &str) -> R<i64> {
        self.slot
            .get(v)
            .copied()
            .ok_or_else(|| format!("undefined value `{v}`"))
    }
    fn ty(&self, v: &str) -> R<&Ty> {
        self.ty
            .get(v)
            .ok_or_else(|| format!("undefined value `{v}`"))
    }
}

/// Registers that carry block arguments in a jump with at most 16 of them.
const MOVE_REGS: [Reg; 16] = [
    Reg::X0,
    Reg::X1,
    Reg::X2,
    Reg::X3,
    Reg::X4,
    Reg::X5,
    Reg::X6,
    Reg::X7,
    Reg::X8,
    Reg::X9,
    Reg::X10,
    Reg::X11,
    Reg::X12,
    Reg::X13,
    Reg::X14,
    Reg::X15,
];

impl<'m> Cg<'m> {
    fn e(&mut self, i: Inst) -> R<()> {
        self.a.emit(i)
    }
    fn bind(&mut self, l: Label) -> R<()> {
        self.a.bind(l)
    }
    fn b(&mut self, l: Label) -> R<()> {
        self.a.branch(Inst::B { offset: 0 }, l)
    }
    fn bl(&mut self, l: Label) -> R<()> {
        self.a.branch(Inst::Bl { offset: 0 }, l)
    }
    fn bc(&mut self, cond: Cond, l: Label) -> R<()> {
        self.a.branch(Inst::BCond { cond, offset: 0 }, l)
    }
    fn cbz(&mut self, nz: bool, rt: Reg, l: Label) -> R<()> {
        self.a.branch(
            Inst::Cbz {
                nz,
                w: X,
                rt,
                offset: 0,
            },
            l,
        )
    }
    fn mov(&mut self, rd: Reg, rn: Reg) -> R<()> {
        self.e(alias::mov(X, rd, rn))
    }
    /// The branch `i` (B.cond, CBZ or CBNZ) to a trap stub of `kind`.
    fn trap_if(&mut self, i: Inst, kind: u16) -> R<()> {
        let here = self.a.here();
        let l = match self.stubs.bound.get(&kind) {
            Some(&(l, at)) if here - at < STUB_REUSE => l,
            _ => match self.stubs.pending.iter().find(|p| p.0 == kind) {
                Some(&(_, l, _)) => l,
                None => {
                    let l = self.a.label();
                    self.stubs.pending.push((kind, l, here));
                    l
                }
            },
        };
        self.a.branch(i, l)
    }
    fn trap_bc(&mut self, cond: Cond, kind: u16) -> R<()> {
        self.trap_if(Inst::BCond { cond, offset: 0 }, kind)
    }
    fn trap_cbz(&mut self, nz: bool, rt: Reg, kind: u16) -> R<()> {
        self.trap_if(
            Inst::Cbz {
                nz,
                w: X,
                rt,
                offset: 0,
            },
            kind,
        )
    }
    /// Emits the pending trap stubs: always at the end of a function
    /// (`end`, where no code falls through), else once the oldest branch to
    /// one is [`STUB_FLUSH`] back, behind a branch over them.
    fn flush_stubs(&mut self, end: bool) -> R<()> {
        let here = self.a.here();
        let Some(oldest) = self.stubs.pending.iter().map(|p| p.2).min() else {
            return Ok(());
        };
        if !end && here - oldest < STUB_FLUSH {
            return Ok(());
        }
        let over = self.a.label();
        if !end {
            self.b(over)?;
        }
        for (kind, l, _) in std::mem::take(&mut self.stubs.pending) {
            self.bind(l)?;
            let at = self.a.here();
            if kind == trap::HEAP_OOM {
                // The allocator's failure path writes the message first.
                self.b(self.rt["heap.oom"])?;
            } else {
                self.e(Inst::Udf { imm: kind })?;
            }
            self.stubs.bound.insert(kind, (l, at));
        }
        self.bind(over)
    }
    /// `rd = v`, in up to four instructions.
    fn imm(&mut self, rd: Reg, v: i64) -> R<()> {
        for i in alias::mov_imm(X, rd, v as u64).map_err(|e| e.to_string())? {
            self.e(i)?;
        }
        Ok(())
    }
    /// `rd = data address` (ADRP + ADD). In an executable the text and data
    /// addresses are fixed; in a shared library the writer resolves both
    /// instructions from the data offset (`:pg_hi21:`, `:lo12:`).
    fn addr(&mut self, rd: Reg, at: u64) -> R<()> {
        if self.pic.is_some() {
            let target = PicTarget::Data(at - DATA_VADDR);
            self.reloc(RelocKind::AdrpPage, target, Inst::Adrp { rd, offset: 0 })?;
            return self.reloc(
                RelocKind::AddLo12,
                target,
                Inst::AddSubImm {
                    op: AddSub::Add,
                    s: false,
                    w: X,
                    rd,
                    rn: rd,
                    imm: 0,
                },
            );
        }
        let pc = TEXT_VADDR + self.a.here() as u64;
        let offset = (at & !0xfff) as i64 - (pc & !0xfff) as i64;
        self.e(Inst::Adrp { rd, offset })?;
        if at & 0xfff != 0 {
            self.add_imm(rd, rd, (at & 0xfff) as i64)?;
        }
        Ok(())
    }
    /// Emits `i`, whose immediate is zero, for the shared-library writer to
    /// patch with `kind` against `target`.
    fn reloc(&mut self, kind: RelocKind, target: PicTarget, i: Inst) -> R<()> {
        let at = self.a.here();
        self.pic
            .as_mut()
            .ok_or("a relocation outside a shared library")?
            .relocs
            .push((at, kind, target));
        self.e(i)
    }
    fn alu(&mut self, op: AddSub, s: bool, rd: Reg, rn: Reg, rm: Reg) -> R<()> {
        self.e(Inst::AddSubShifted {
            op,
            s,
            w: X,
            rd,
            rn,
            rm,
            shift: Shift::Lsl,
            amount: 0,
        })
    }
    fn logic(&mut self, op: LogicOp, rd: Reg, rn: Reg, rm: Reg) -> R<()> {
        self.e(Inst::LogicalShifted {
            op,
            invert: false,
            w: X,
            rd,
            rn,
            rm,
            shift: Shift::Lsl,
            amount: 0,
        })
    }
    fn dp2(&mut self, op: Dp2Op, rd: Reg, rn: Reg, rm: Reg) -> R<()> {
        self.e(Inst::DataProc2 {
            op,
            w: X,
            rd,
            rn,
            rm,
        })
    }
    fn dp3(&mut self, op: Dp3Op, rd: Reg, rn: Reg, rm: Reg, ra: Reg) -> R<()> {
        self.e(Inst::DataProc3 {
            op,
            w: X,
            rd,
            rn,
            rm,
            ra,
        })
    }
    /// `rd = rn + off` for any `off` (rn and rd may be SP; clobbers IP1 for
    /// big offsets).
    fn add_imm(&mut self, rd: Reg, rn: Reg, off: i64) -> R<()> {
        let (op, mag) = if off < 0 {
            (AddSub::Sub, off.unsigned_abs())
        } else {
            (AddSub::Add, off as u64)
        };
        if mag < 4096 || (mag.is_multiple_of(4096) && mag >> 12 < 4096) {
            if mag == 0 && rd == rn {
                return Ok(());
            }
            return self.e(Inst::AddSubImm {
                op,
                s: false,
                w: X,
                rd,
                rn,
                imm: mag as u32,
            });
        }
        self.imm(IP1, off)?;
        self.e(Inst::AddSubExtended {
            op: AddSub::Add,
            s: false,
            w: X,
            rd,
            rn,
            rm: IP1,
            ext: Extend::Uxtx,
            amount: 0,
        })
    }
    fn cmp_imm(&mut self, rn: Reg, v: i64) -> R<()> {
        if (0..4096).contains(&v) {
            self.e(alias::cmp_imm(X, rn, v as u32))
        } else if (-4095..0).contains(&v) {
            self.e(alias::cmn_imm(X, rn, (-v) as u32))
        } else {
            self.imm(IP1, v)?;
            self.e(alias::cmp(X, rn, IP1))
        }
    }
    /// A load or store of `op` at `[base + off]` (clobbers IP1 when `off` does
    /// not fit an immediate form).
    fn mem(&mut self, op: MemOp, rt: Reg, base: Reg, off: i64) -> R<()> {
        let addr = match Addr::offset(base, off, op.bytes()) {
            Some(a) => a,
            None => {
                self.imm(IP1, off)?;
                Addr::Reg {
                    rn: base,
                    rm: IP1,
                    ext: IndexExt::Lsl,
                    shift: false,
                }
            }
        };
        self.e(Inst::Ldst { op, rt, addr })
    }
    fn ld(&mut self, rt: Reg, base: Reg, off: i64) -> R<()> {
        self.mem(MemOp::Ldr64, rt, base, off)
    }
    fn st(&mut self, rt: Reg, base: Reg, off: i64) -> R<()> {
        self.mem(MemOp::Str64, rt, base, off)
    }
    /// Loads value `v`'s slot.
    fn get(&mut self, fr: &Frame, rt: Reg, v: &str) -> R<()> {
        self.ld(rt, SP, fr.at(v)?)
    }
    /// Stores `rt` into value `v`'s slot.
    fn put(&mut self, fr: &Frame, rt: Reg, v: &str) -> R<()> {
        self.st(rt, SP, fr.at(v)?)
    }
    fn fmov_to(&mut self, s: FpSize, rd: VReg, rn: Reg) -> R<()> {
        self.e(Inst::FmovToFp { w: fp_w(s), rd, rn })
    }
    fn fmov_from(&mut self, s: FpSize, rd: Reg, rn: VReg) -> R<()> {
        self.e(Inst::FmovFromFp { w: fp_w(s), rd, rn })
    }
    /// `svc #0` with the syscall number in X8.
    fn sys(&mut self, n: i64) -> R<()> {
        self.imm(X8, n)?;
        self.e(Inst::Svc { imm: 0 })
    }
    fn exit(&mut self, code: i64) -> R<()> {
        self.imm(X0, code)?;
        self.sys(nr::EXIT)
    }

    /// `sub sp, sp, #n` with stack probes: past one page it moves down a
    /// page at a time and stores to each page, then the rest (clobbers IP0).
    /// An unprobed big frame could step over the guard gap below the stack
    /// into another mapping; probed, an overflow always faults on the guard.
    fn sub_sp(&mut self, n: i64) -> R<()> {
        if n <= PAGE {
            return self.add_imm(SP, SP, -n);
        }
        let probe = |cg: &mut Self| cg.st(ZR, SP, 0);
        let top = self.a.label();
        self.imm(IP0, n / PAGE)?;
        self.bind(top)?;
        self.add_imm(SP, SP, -PAGE)?;
        probe(self)?;
        self.e(Inst::AddSubImm {
            op: AddSub::Sub,
            s: true,
            w: X,
            rd: IP0,
            rn: IP0,
            imm: 1,
        })?;
        self.bc(Cond::Ne, top)?;
        if n % PAGE != 0 {
            self.add_imm(SP, SP, -(n % PAGE))?;
            probe(self)?;
        }
        Ok(())
    }

    /// `rd = rn` brought to the canonical form of an integer of `bits` bits.
    fn norm_to(&mut self, rd: Reg, rn: Reg, signed: bool, bits: u8) -> R<()> {
        let i = match (signed, bits) {
            (_, 64) if rd == rn => return Ok(()),
            (_, 64) => alias::mov(X, rd, rn),
            (true, 8) => alias::sxtb(X, rd, rn),
            (true, 16) => alias::sxth(X, rd, rn),
            (true, 32) => alias::sxtw(rd, rn),
            (false, 8) => alias::uxtb(rd, rn),
            (false, 16) => alias::uxth(rd, rn),
            (false, 32) => alias::uxtw(rd, rn),
            _ => return Err(format!("no integer of {bits} bits")),
        };
        self.e(i)
    }
    fn norm(&mut self, r: Reg, signed: bool, bits: u8) -> R<()> {
        self.norm_to(r, r, signed, bits)
    }
    /// `rd = rn` canonical for type `t`, from a register whose bits above
    /// the type's width are unspecified (AAPCS64 arguments and results).
    fn canon(&mut self, rd: Reg, rn: Reg, t: &Ty) -> R<()> {
        match t {
            Ty::Int { signed, bits } => self.norm_to(rd, rn, *signed, *bits),
            Ty::Bool => self.e(alias::uxtb(rd, rn)),
            Ty::Float { bits: 32 } => self.e(alias::uxtw(rd, rn)),
            _ => {
                if rd != rn {
                    self.mov(rd, rn)?;
                }
                Ok(())
            }
        }
    }

    /// Traps (as `kind`) unless T0 already fits an integer of `bits` bits.
    /// Uses T3.
    fn check_fit(&mut self, signed: bool, bits: u8, kind: u16) -> R<()> {
        if bits == 64 {
            return Ok(());
        }
        self.norm_to(T3, T0, signed, bits)?;
        self.e(alias::cmp(X, T3, T0))?;
        self.trap_bc(Cond::Ne, kind)
    }

    /// `rt = [base]` for a scalar of type `t`, into canonical form.
    fn load_mem(&mut self, rt: Reg, base: Reg, t: &Ty) -> R<()> {
        let op = match t {
            Ty::Int { bits: 64, .. } | Ty::Ptr { .. } | Ty::FnPtr(_) | Ty::Float { bits: 64 } => {
                MemOp::Ldr64
            }
            Ty::Int {
                signed: false,
                bits: 32,
            }
            | Ty::Float { bits: 32 } => MemOp::Ldr32,
            Ty::Int {
                signed: true,
                bits: 32,
            } => MemOp::Ldrsw,
            Ty::Int {
                signed: true,
                bits: 16,
            } => MemOp::Ldrsh64,
            Ty::Int {
                signed: true,
                bits: 8,
            } => MemOp::Ldrsb64,
            Ty::Int { bits: 16, .. } => MemOp::Ldrh,
            Ty::Int { bits: 8, .. } | Ty::Bool => MemOp::Ldrb,
            _ => return Err(format!("cannot load or store a {t:?} as one value")),
        };
        self.mem(op, rt, base, 0)
    }

    fn store_mem(&mut self, rt: Reg, base: Reg, t: &Ty) -> R<()> {
        if !scalar(t) {
            return Err(format!("cannot load or store a {t:?} as one value"));
        }
        let op = match size(t) {
            1 => MemOp::Strb,
            2 => MemOp::Strh,
            4 => MemOp::Str32,
            _ => MemOp::Str64,
        };
        self.mem(op, rt, base, 0)
    }

    fn mem_size(t: &Ty) -> R<MemSize> {
        Ok(match size(t) {
            1 => MemSize::B,
            2 => MemSize::H,
            4 => MemSize::W,
            8 => MemSize::X,
            n => return Err(format!("no atomic access of {n} bytes")),
        })
    }

    fn globals(&mut self) -> R<Vec<u8>> {
        let mut data = vec![0u8; (D_OOM - D_LEN) as usize];
        data.extend_from_slice(OOM);
        data.extend_from_slice(BAD_FREE);
        data.resize(data.len().div_ceil(8) * 8, 0);
        for g in &self.m.globals {
            let mut elems = Vec::new();
            flat(&g.ty, &mut elems);
            let mut el = &g.ty;
            while let Ty::Array(e, _) = el {
                el = e;
            }
            let in_struct = matches!(el, Ty::Struct(..));
            let mut bytes = Vec::new();
            // rodata sits in the writable data segment; the IR verifier rejects stores into it.
            if let Some(bs) = g.rodata_le() {
                elems.clear();
                bytes = bs;
            }
            for e in elems {
                // A `()` field (a unit payload in a task's state) is zero-sized: no bytes.
                if *e == Ty::Unit {
                    continue;
                }
                // `0` also makes a `bool` field of a struct false, as in the interpreter.
                let zero_bool = *e == Ty::Bool && g.init == Lit::Int(0) && in_struct;
                // A pointer field starts unset: zero bits (RFC-0012 §5; a global `Vec`/`Map`).
                let unset_ptr = matches!(e, Ty::Ptr { .. }) && in_struct;
                let v = lit_bits(e, g.init)
                    .filter(|_| !unset_ptr)
                    .or((zero_bool || unset_ptr).then_some(0))
                    .filter(|_| scalar(e))
                    .ok_or_else(|| format!("global {}: bad initializer for {e:?}", g.name))?;
                bytes.extend_from_slice(&v.to_le_bytes()[..size(e) as usize]);
            }
            let at = D_LEN + data.len() as u64;
            self.globals.insert(g.name.clone(), (at, g.ty.clone()));
            data.extend_from_slice(&bytes);
            data.resize(data.len().div_ceil(8) * 8, 0);
        }
        Ok(data)
    }

    /// `_start`: record argc - 1 and &argv[1], raise the soft stack limit,
    /// call the entry function, exit(0).
    fn start(&mut self, entry: Label) -> R<()> {
        self.addr(T1, D_LEN)?;
        self.ld(T0, SP, 0)?;
        self.add_imm(T0, T0, -1)?;
        self.st(T0, T1, 0)?;
        self.add_imm(T0, SP, 16)?;
        self.st(T0, T1, (D_ARGV - D_LEN) as i64)?;
        // Raise the soft stack limit to the hard one (RLIMIT_STACK = 3): the
        // kernel checks it whenever the main stack grows, so deep recursion
        // and big frames are not cut short by the default soft 8 MiB.
        self.add_imm(SP, SP, -16)?;
        self.imm(X0, 3)?;
        self.mov(X1, SP)?;
        self.sys(nr::GETRLIMIT)?;
        self.ld(T0, SP, 8)?;
        self.st(T0, SP, 0)?;
        self.imm(X0, 3)?;
        self.mov(X1, SP)?;
        self.sys(nr::SETRLIMIT)?; // a refusal keeps the old limit
        self.add_imm(SP, SP, 16)?;
        if let Some(&l) = self.rt.get("clock.raw") {
            self.bl(l)?;
            self.addr(T0, D_T0)?;
            self.st(X0, T0, 0)?;
        }
        self.bl(entry)?;
        self.exit(0)
    }

    /// The routines of the runtime the module needs, as one range of
    /// [`CodeKind::Runtime`] code.
    fn runtime(&mut self) -> R<()> {
        let start = self.a.here() as u64;
        self.routines()?;
        // Trap stubs the routines branch to stay in the runtime's range, not the first
        // function's (every routine ends in `ret`, `b` or `udf`: nothing falls through).
        self.flush_stubs(true)?;
        let end = self.a.here() as u64;
        if end > start {
            self.code
                .push(("runtime".into(), CodeKind::Runtime, start, end));
        }
        Ok(())
    }

    fn routines(&mut self) -> R<()> {
        if let Some(&l) = self.rt.get("input_len") {
            self.bind(l)?;
            self.addr(T0, D_LEN)?;
            self.ld(X0, T0, 0)?;
            self.e(alias::ret())?;
        }
        if let Some(&l) = self.rt.get("input") {
            // Parse argv[i + 1] as a decimal u32 (wrapping).
            let (bad, top, done) = (self.a.label(), self.a.label(), self.a.label());
            self.bind(l)?;
            self.e(alias::uxtw(X0, X0))?;
            self.addr(T0, D_LEN)?;
            self.ld(T1, T0, 0)?;
            self.e(alias::cmp(X, X0, T1))?;
            self.bc(Cond::Hs, bad)?;
            self.ld(T1, T0, (D_ARGV - D_LEN) as i64)?;
            self.e(Inst::Ldst {
                op: MemOp::Ldr64,
                rt: T1,
                addr: Addr::Reg {
                    rn: T1,
                    rm: X0,
                    ext: IndexExt::Lsl,
                    shift: true,
                },
            })?;
            self.imm(X0, 0)?;
            self.imm(T3, 10)?;
            self.bind(top)?;
            self.e(Inst::Ldst {
                op: MemOp::Ldrb,
                rt: T2,
                addr: Addr::PostIndex { rn: T1, off: 1 },
            })?;
            self.add_imm(T2, T2, -(b'0' as i64))?;
            self.cmp_imm(T2, 9)?;
            self.bc(Cond::Hi, done)?;
            self.dp3(Dp3Op::Madd, X0, X0, T3, T2)?;
            self.b(top)?;
            self.bind(done)?;
            self.e(alias::uxtw(X0, X0))?;
            self.e(alias::ret())?;
            self.bind(bad)?;
            self.exit(2)?;
        }
        if let Some(&l) = self.rt.get("output") {
            // Format the u32 backwards into [sp, sp + 32) and write(1, ...).
            let top = self.a.label();
            self.bind(l)?;
            self.add_imm(SP, SP, -32)?;
            self.e(alias::uxtw(X0, X0))?;
            self.imm(T0, b'\n' as i64)?;
            self.mem(MemOp::Strb, T0, SP, 31)?;
            self.add_imm(X1, SP, 31)?;
            self.imm(T3, 10)?;
            self.bind(top)?;
            self.dp2(Dp2Op::Udiv, T1, X0, T3)?;
            self.dp3(Dp3Op::Msub, T2, T1, T3, X0)?;
            self.add_imm(T2, T2, b'0' as i64)?;
            self.e(Inst::Ldst {
                op: MemOp::Strb,
                rt: T2,
                addr: Addr::PreIndex { rn: X1, off: -1 },
            })?;
            self.mov(X0, T1)?;
            self.cbz(true, X0, top)?;
            self.add_imm(X2, SP, 32)?;
            self.alu(AddSub::Sub, false, X2, X2, X1)?;
            self.imm(X0, 1)?;
            self.sys(nr::WRITE)?;
            self.add_imm(SP, SP, 32)?;
            self.e(alias::ret())?;
        }
        if let Some(&l) = self.rt.get("rand_seed") {
            // getrandom(buf, 8, 0): the `Map` hash seed (RFC-0007 4.2). When it fails (a kernel
            // older than Linux 3.17, which some devices of Android API levels 21 to 25 run, gives
            // ENOSYS; no Android app seccomp filter blocks it, ADR-0030 amendment 2), 8 bytes of
            // /dev/urandom instead. When both fail the buffer keeps its zero: the seed is then
            // fixed, not unsafe. Frame: [sp] the seed, [sp+8] the fd, [sp+16] the path.
            let done = self.a.label();
            self.bind(l)?;
            self.add_imm(SP, SP, -32)?;
            self.st(ZR, SP, 0)?;
            self.mov(X0, SP)?;
            self.imm(X1, 8)?;
            self.imm(X2, 0)?;
            self.sys(nr::GETRANDOM)?;
            self.cmp_imm(X0, 8)?;
            self.bc(Cond::Eq, done)?;
            self.imm(T0, i64::from_le_bytes(*b"/dev/ura"))?;
            self.st(T0, SP, 16)?;
            self.imm(T0, i64::from(u32::from_le_bytes(*b"ndom")))?;
            self.st(T0, SP, 24)?;
            // openat(AT_FDCWD, "/dev/urandom", O_RDONLY | O_CLOEXEC, 0)
            self.imm(X0, -100)?;
            self.add_imm(X1, SP, 16)?;
            self.imm(X2, 0o2000000)?;
            self.imm(Reg::X3, 0)?;
            self.sys(nr::OPENAT)?;
            self.cmp_imm(X0, 0)?;
            self.bc(Cond::Lt, done)?;
            self.st(X0, SP, 8)?;
            self.mov(X1, SP)?;
            self.imm(X2, 8)?;
            self.sys(nr::READ)?;
            self.ld(X0, SP, 8)?;
            self.sys(nr::CLOSE)?;
            self.bind(done)?;
            self.ld(X0, SP, 0)?;
            self.add_imm(SP, SP, 32)?;
            self.e(alias::ret())?;
        }
        if let Some(&l) = self.rt.get("clock.raw") {
            // clock_gettime(CLOCK_MONOTONIC) in ms.
            self.bind(l)?;
            self.add_imm(SP, SP, -16)?;
            self.imm(X0, 1)?;
            self.mov(X1, SP)?;
            self.sys(nr::CLOCK_GETTIME)?;
            self.ld(T0, SP, 0)?;
            self.ld(T1, SP, 8)?;
            self.imm(T2, 1000)?;
            self.imm(T3, 1_000_000)?;
            self.dp2(Dp2Op::Udiv, T1, T1, T3)?;
            self.dp3(Dp3Op::Madd, X0, T0, T2, T1)?;
            self.add_imm(SP, SP, 16)?;
            self.e(alias::ret())?;
        }
        if let Some(&l) = self.rt.get("clock_now_ms") {
            self.bind(l)?;
            self.e(Inst::Pair {
                op: crate::PairOp::Stp64,
                mode: crate::PairMode::PreIndex,
                rt1: FP,
                rt2: LR,
                rn: SP,
                offset: -16,
            })?;
            self.bl(self.rt["clock.raw"])?;
            self.addr(T0, D_T0)?;
            self.ld(T0, T0, 0)?;
            self.alu(AddSub::Sub, false, X0, X0, T0)?;
            self.e(Inst::Pair {
                op: crate::PairOp::Ldp64,
                mode: crate::PairMode::PostIndex,
                rt1: FP,
                rt2: LR,
                rn: SP,
                offset: 16,
            })?;
            self.e(alias::ret())?;
        }
        if self.rt.contains_key("heap.alloc") {
            self.heap()?;
        }
        Ok(())
    }

    /// `write(2, msg)` then the trap `udf #kind`.
    fn trap_with(&mut self, msg: u64, len: usize, kind: u16) -> R<()> {
        self.imm(X0, 2)?;
        self.addr(X1, msg)?;
        self.imm(X2, len as i64)?;
        self.sys(nr::WRITE)?;
        self.e(Inst::Udf { imm: kind })
    }

    /// `heap.alloc` (X0 = size, a multiple of 8; returns X0) and `heap.free`
    /// (X0 = pointer). A block `p` has a 16-byte header: its tag at
    /// `[p - 16]` (`p ^ LIVE` while allocated, 0 when free) and its size at
    /// `[p - 8]`; a free block holds the next free block at `[p]`. Both are
    /// leaf routines that use only X0..X8 and X9..X17.
    // ponytail: first fit without splitting or coalescing, and the tail of a
    // chunk is dropped when a block does not fit; size classes if heap-heavy
    // programs waste too much.
    fn heap(&mut self) -> R<()> {
        let [top, take, bump, refill, big, bad, failed] = [(); 7].map(|_| self.a.label());
        // [p - 16] = p ^ LIVE
        let tag = |cg: &mut Self, p: Reg| -> R<()> {
            cg.imm(IP0, LIVE)?;
            cg.logic(LogicOp::Eor, IP0, IP0, p)?;
            cg.st(IP0, p, -16)
        };
        self.bind(self.rt["heap.alloc"])?;
        // T0: the link that points at T1, the free block under test.
        self.addr(T0, D_FREE)?;
        self.bind(top)?;
        self.ld(T1, T0, 0)?;
        self.cbz(false, T1, bump)?;
        self.ld(T2, T1, -8)?;
        self.e(alias::cmp(X, X0, T2))?;
        self.bc(Cond::Ls, take)?;
        self.mov(T0, T1)?;
        self.b(top)?;
        self.bind(take)?;
        self.ld(T2, T1, 0)?;
        self.st(T2, T0, 0)?;
        tag(self, T1)?;
        self.mov(X0, T1)?;
        self.e(alias::ret())?;

        // T3 = &cur (end is the next word).
        self.bind(bump)?;
        self.addr(T3, D_CUR)?;
        self.ld(T4, T3, 0)?;
        self.alu(AddSub::Add, false, T5, T4, X0)?;
        self.add_imm(T5, T5, 16)?;
        self.ld(T6, T3, (D_END - D_CUR) as i64)?;
        self.e(alias::cmp(X, T5, T6))?;
        self.bc(Cond::Hi, refill)?;
        self.st(T5, T3, 0)?;
        self.add_imm(T4, T4, 16)?;
        self.st(X0, T4, -8)?;
        tag(self, T4)?;
        self.mov(X0, T4)?;
        self.e(alias::ret())?;

        // mmap(0, max(CHUNK, size + 16), RW, PRIVATE | ANONYMOUS, -1, 0).
        self.bind(refill)?;
        self.mov(T6, X0)?;
        self.add_imm(X1, X0, 16)?;
        self.cmp_imm(X1, CHUNK)?;
        self.bc(Cond::Hs, big)?;
        self.imm(X1, CHUNK)?;
        self.bind(big)?;
        self.mov(T5, X1)?;
        self.imm(X0, 0)?;
        self.imm(X2, 3)?;
        self.imm(Reg::X3, 0x22)?;
        self.imm(Reg::X4, -1)?;
        self.imm(Reg::X5, 0)?;
        self.sys(nr::MMAP)?;
        // -4095..-1 is an error: allocation failure traps (RFC-0007 F3), or
        // gives a null pointer back to `heap.try_alloc_n`.
        self.imm(IP0, -4096)?;
        self.e(alias::cmp(X, X0, IP0))?;
        self.bc(Cond::Hi, failed)?;
        self.addr(T3, D_CUR)?;
        self.st(X0, T3, 0)?;
        self.alu(AddSub::Add, false, X0, X0, T5)?;
        self.st(X0, T3, (D_END - D_CUR) as i64)?;
        self.mov(X0, T6)?;
        self.b(bump)?;
        self.bind(failed)?;
        self.addr(T0, D_TRY)?;
        self.ld(T0, T0, 0)?;
        self.cbz(false, T0, self.rt["heap.oom"])?;
        self.imm(X0, 0)?;
        self.e(alias::ret())?;
        self.bind(self.rt["heap.oom"])?;
        self.trap_with(D_OOM, OOM.len(), trap::HEAP_OOM)?;

        // heap.free: trap unless the tag says `p` is live (a double free, an
        // interior pointer or a pointer from elsewhere).
        self.bind(self.rt["heap.free"])?;
        self.imm(IP0, LIVE)?;
        self.logic(LogicOp::Eor, IP0, IP0, X0)?;
        self.ld(T0, X0, -16)?;
        self.e(alias::cmp(X, IP0, T0))?;
        self.bc(Cond::Ne, bad)?;
        self.st(ZR, X0, -16)?;
        self.addr(T0, D_FREE)?;
        self.ld(T1, T0, 0)?;
        self.st(T1, X0, 0)?;
        self.st(X0, T0, 0)?;
        self.e(alias::ret())?;
        self.bind(bad)?;
        self.trap_with(D_BAD_FREE, BAD_FREE.len(), trap::BAD_FREE)
    }

    /// Infers the type of every value, rejecting unsupported instructions.
    fn types(&self, f: &Func) -> R<HashMap<String, Ty>> {
        let mut ty: HashMap<String, Ty> = f.params.iter().cloned().collect();
        for b in &f.blocks {
            ty.extend(b.params.iter().cloned());
        }
        // Values can be used in blocks listed before their definition, so
        // repeat until every result has a type.
        loop {
            let (mut progress, mut missing) = (false, None);
            for b in &f.blocks {
                for i in &b.insts {
                    let Some(d) = &i.dest else {
                        self.result_ty(&i.op, &ty)
                            .map_err(|e| format!("line {}: {e}", i.line))?;
                        continue;
                    };
                    if ty.contains_key(d) {
                        continue;
                    }
                    match self.result_ty(&i.op, &ty) {
                        Ok(t) => {
                            ty.insert(d.clone(), t);
                            progress = true;
                        }
                        Err(e) if e.starts_with("undefined") => missing = Some((i.line, e)),
                        Err(e) => return Err(format!("line {}: {e}", i.line)),
                    }
                }
            }
            match missing {
                None => return Ok(ty),
                Some((line, e)) if !progress => return Err(format!("line {line}: {e}")),
                _ => {}
            }
        }
    }

    fn result_ty(&self, op: &Op, ty: &HashMap<String, Ty>) -> R<Ty> {
        let get = |v: &str| ty.get(v).ok_or_else(|| format!("undefined value `{v}`"));
        // A volatile pointer (from `inttoptr`) is used only by `volatile.*`: no plain access,
        // copy or address arithmetic reaches host C memory or a device.
        let plain_ptr = match op {
            Op::Load(p)
            | Op::AtomicLoad(p)
            | Op::Store(p, _)
            | Op::AtomicStore(p, _)
            | Op::AtomicAdd { ptr: p, .. }
            | Op::ElemAddr(p, _)
            | Op::FieldAddr(p, _)
            | Op::HeapFree(p) => vec![p],
            Op::CopyBytes(d, s, _) => vec![d, s],
            _ => vec![],
        };
        for p in plain_ptr {
            if let Ok(Ty::Ptr { volatile: true, .. }) = get(p) {
                return Err(format!(
                    "`{p}` is a volatile pointer: only volatile.load and volatile.store may use it"
                ));
            }
        }
        Ok(match op {
            Op::Const(t, _) => t.clone(),
            Op::Bin(_, _, a, b) | Op::FBin(_, a, b) => {
                get(b)?;
                get(a)?.clone()
            }
            Op::Not(a) | Op::FNeg(a) => get(a)?.clone(),
            Op::Cmp(_, a, b) => {
                get(a)?;
                get(b)?;
                Ty::Bool
            }
            Op::Zext(t, a) | Op::Sext(t, a) | Op::Trunc(t, a) | Op::FCvt(t, a) => {
                get(a)?;
                t.clone()
            }
            Op::ElemAddr(p, i) => {
                get(i)?;
                let pt = get(p)?;
                let e = match pointee(pt)? {
                    Ty::Array(e, _) => (**e).clone(),
                    t => t.clone(),
                };
                ptr_to(pt, e)
            }
            Op::FieldAddr(p, k) => {
                let pt = get(p)?;
                match pointee(pt)? {
                    Ty::Struct(n, fs) if (*k as usize) < self.structs.fields(n, fs).len() => {
                        ptr_to(pt, self.structs.fields(n, fs)[*k as usize].clone())
                    }
                    t => return Err(format!("field.addr {k} on a pointer to {t:?}")),
                }
            }
            Op::GlobalAddr(g) => {
                let (_, t) = self
                    .globals
                    .get(g)
                    .ok_or_else(|| format!("unknown global {g}"))?;
                // `rodata` (text literals) is reached through `private` pointers, like a stack
                // buffer (spec/ir-v0.md section 2, `rodata`).
                let rodata = self.m.globals.iter().any(|x| &x.name == g && x.is_rodata());
                Ty::Ptr {
                    volatile: false,
                    pointee: Box::new(t.clone()),
                    space: if rodata {
                        Space::Private
                    } else {
                        Space::Global
                    },
                }
            }
            Op::StackAlloc(t) | Op::HeapAlloc(t) => private_ptr(t.clone()),
            Op::Load(p) | Op::AtomicLoad(p) => pointee(get(p)?)?.clone(),
            Op::AtomicAdd { ptr, val, .. } => {
                get(val)?;
                pointee(get(ptr)?)?.clone()
            }
            Op::Store(p, v) | Op::AtomicStore(p, v) => {
                get(p)?;
                get(v)?;
                Ty::Unit
            }
            Op::CopyBytes(d, s, n) => {
                get(d)?;
                get(s)?;
                get(n)?;
                Ty::Unit
            }
            Op::BoundsCheck(i, n) => {
                get(i)?;
                get(n)?;
                Ty::Unit
            }
            // A function and an extern may share a name (a source `fn rand_seed` next to the
            // `Map` seed import, #168): each call kind looks only in its own table.
            Op::Call(f, args) => {
                for a in args {
                    get(a)?;
                }
                match self.m.func(f) {
                    Some(g) => g.ret.clone(),
                    None => return Err(format!("unknown function {f}")),
                }
            }
            Op::CallExtern(f, args) => {
                for a in args {
                    get(a)?;
                }
                match self.m.ext(f) {
                    Some(e) => e.ret.clone(),
                    None => return Err(format!("call_extern {f}: not an extern")),
                }
            }
            Op::CriticalEnter | Op::CriticalExit => Ty::Unit,
            Op::HeapTryAllocN(_, n, d) => {
                int(get(n)?)?;
                pointee(get(d)?)?;
                Ty::Bool
            }
            Op::HeapAllocN(t, n) => {
                int(get(n)?)?;
                private_ptr(t.clone())
            }
            Op::HeapFree(p) => {
                pointee(get(p)?)?;
                Ty::Unit
            }
            Op::IntToPtr(..) | Op::VolatileLoad(_) | Op::VolatileStore(..)
                if self.pic.is_none() =>
            {
                return Err(
                    "volatile access and inttoptr are supported by the AArch64 backend only in a shared library (foreign C memory); an executable has no device memory".into(),
                );
            }
            Op::IntToPtr(a, t) => {
                int(get(a)?)?;
                // An integer address is host C memory: reached by `volatile.*` of an integer
                // (`Volatile<T>::at`), or by plain loads of the fields of a `#[layout(c)]`
                // struct that foreign code gave (`(*s.f).g`, RFC-0011 section 7, ADR-0024).
                let ok = match t {
                    Ty::Ptr {
                        volatile: true,
                        pointee,
                        ..
                    } => matches!(**pointee, Ty::Int { .. }),
                    Ty::Ptr {
                        volatile: false,
                        pointee,
                        space: Space::Private,
                    } => matches!(**pointee, Ty::Struct(..)),
                    _ => false,
                };
                if !ok {
                    return Err(format!(
                        "inttoptr to {t:?}: only a volatile integer pointer (`Volatile<T>::at`) or a private pointer to a struct is supported"
                    ));
                }
                t.clone()
            }
            Op::VolatileLoad(p) => match pointee(get(p)?)? {
                t @ Ty::Int { .. } => t.clone(),
                t => return Err(format!("volatile.load of {t:?}: integers only")),
            },
            Op::VolatileStore(p, v) => {
                pointee(get(p)?)?;
                int(get(v)?)?;
                Ty::Unit
            }
            Op::FuncAddr(f) => {
                if !self.fns.contains_key(f.as_str()) {
                    return Err(format!("func.addr of unknown function {f}"));
                }
                self.m
                    .func_addr_ty(f)
                    .ok_or_else(|| format!("func.addr of unknown function {f}"))?
            }
            Op::FnPtrNull(t @ Ty::FnPtr(_)) => t.clone(),
            Op::FnPtrNull(t) => return Err(format!("fnptr.null of {t:?}")),
            Op::FnPtrIsNull(p) => match get(p)? {
                Ty::FnPtr(_) => Ty::Bool,
                t => return Err(format!("fnptr.is_null of {t:?}")),
            },
            Op::CallIndirect(p, args) => {
                for a in args {
                    get(a)?;
                }
                match get(p)? {
                    Ty::FnPtr(s) if s.params.len() == args.len() => s.ret.clone(),
                    t => return Err(format!("call_indirect through {t:?}")),
                }
            }
            Op::GpuLocalId(_) | Op::GpuWorkgroupId(_) | Op::GpuBarrier | Op::GpuSharedAlloc(_) => {
                return Err("gpu.* instructions are not supported by the AArch64 backend".into());
            }
        })
    }

    /// The parameter types of the function or extern `f`.
    /// The parameter types of a call's callee: a function for `call`, an extern for
    /// `call_extern`, never the other (#168).
    fn sig(&self, op: &Op) -> Option<Vec<Ty>> {
        match op {
            Op::Call(f, _) => self
                .m
                .func(f)
                .map(|g| g.params.iter().map(|(_, t)| t.clone()).collect()),
            Op::CallExtern(f, _) => self.m.ext(f).map(|e| e.params.clone()),
            _ => None,
        }
    }

    fn func(&mut self, f: &Func) -> R<()> {
        let ty = self.types(f)?;
        foreign_struct_ptrs(self.m, f, &ty)?;
        // The outgoing stack-argument area: the most any call here needs.
        let mut out_slots = 0;
        let mut max_args = 0;
        for b in &f.blocks {
            for i in &b.insts {
                if let Op::Call(g, _) | Op::CallExtern(g, _) = &i.op {
                    let ps = self
                        .sig(&i.op)
                        .ok_or_else(|| format!("unknown function {g}"))?;
                    out_slots = out_slots.max(arg_locs(ps.iter()).1);
                }
                if let Op::CallIndirect(_, args) = &i.op {
                    let ps = args
                        .iter()
                        .map(|a| ty.get(a).ok_or_else(|| format!("undefined value `{a}`")))
                        .collect::<R<Vec<_>>>()?;
                    out_slots = out_slots.max(arg_locs(ps.into_iter()).1);
                }
            }
            let targets: Vec<&Vec<String>> = match &b.term {
                Term::Br(_, a) => vec![a],
                Term::CondBr(_, (_, a), (_, e)) => vec![a, e],
                Term::Switch(_, (_, d), cases) => std::iter::once(d)
                    .chain(cases.iter().map(|(_, (_, a))| a))
                    .collect(),
                _ => vec![],
            };
            max_args = targets.iter().map(|a| a.len()).fold(max_args, usize::max);
        }
        let mut next = (8 * out_slots as i64 + 15) / 16 * 16;
        let mut slot: HashMap<String, i64> = HashMap::new();
        let mut alloc = |slot: &mut HashMap<String, i64>, n: &str| {
            slot.entry(n.to_string()).or_insert_with(|| {
                next += 8;
                next - 8
            });
        };
        for (p, _) in &f.params {
            alloc(&mut slot, p);
        }
        for b in &f.blocks {
            for (p, _) in &b.params {
                alloc(&mut slot, p);
            }
            for i in &b.insts {
                if let Some(d) = &i.dest {
                    alloc(&mut slot, d);
                }
            }
        }
        let mv = next;
        if max_args > MOVE_REGS.len() {
            next += 8 * max_args as i64;
        }
        let mut regions = HashMap::new();
        for (bi, b) in f.blocks.iter().enumerate() {
            for (ii, i) in b.insts.iter().enumerate() {
                if let Op::StackAlloc(t) = &i.op {
                    let size = i64::try_from(size(t).div_ceil(8) * 8)
                        .ok()
                        .filter(|&s| s < 1 << 40)
                        .ok_or("stack.alloc too large")?;
                    regions.insert((bi, ii), next);
                    next += size;
                }
            }
        }
        let frame = (next + 15) / 16 * 16;
        let konst = f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .filter_map(|i| match (&i.dest, &i.op) {
                (Some(d), Op::Const(_, Lit::Int(v))) => Some((d.clone(), *v)),
                _ => None,
            })
            .collect();
        let fr = Frame {
            slot,
            ty,
            konst,
            mv,
        };

        let labels: HashMap<&str, Label> = f
            .blocks
            .iter()
            .map(|b| (b.label.as_str(), self.a.label()))
            .collect();
        self.bind(self.fns[&f.name])?;
        self.e(Inst::Pair {
            op: crate::PairOp::Stp64,
            mode: crate::PairMode::PreIndex,
            rt1: FP,
            rt2: LR,
            rn: SP,
            offset: -16,
        })?;
        self.mov(FP, SP)?;
        self.sub_sp(frame)?;
        // Parameters into their slots, canonical by type; checked when foreign code may
        // call this function.
        let foreign = self.foreign.contains(&f.name);
        let (locs, _) = arg_locs(f.params.iter().map(|(_, t)| t));
        for ((p, t), loc) in f.params.iter().zip(locs) {
            match loc {
                ArgLoc::Reg(n) if is_float(t) => {
                    let s = fp_size(t)?;
                    self.fmov_from(s, T0, VReg::new(n).unwrap())?;
                }
                ArgLoc::Reg(n) => self.canon(T0, Reg::x(n).unwrap(), t)?,
                ArgLoc::Stack(k) => {
                    self.ld(T0, FP, 16 + 8 * k as i64)?;
                    self.canon(T0, T0, t)?;
                }
            }
            if foreign {
                self.boundary(t)?;
            }
            self.put(&fr, T0, p)?;
        }
        for (bi, b) in f.blocks.iter().enumerate() {
            self.bind(labels[b.label.as_str()])?;
            for (ii, i) in b.insts.iter().enumerate() {
                self.inst(
                    &fr,
                    &i.op,
                    i.dest.as_deref(),
                    regions.get(&(bi, ii)).copied(),
                )
                .map_err(|e| format!("line {}: {e}", i.line))?;
                self.flush_stubs(false)?;
            }
            let line = b.term_line;
            let target = |l: &str| {
                let b = f
                    .blocks
                    .iter()
                    .find(|b| b.label == l)
                    .ok_or_else(|| format!("line {line}: unknown block ^{l}"))?;
                Ok::<_, String>((
                    labels[l],
                    b.params.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>(),
                ))
            };
            match &b.term {
                Term::Trap(_) => self.e(Inst::Udf { imm: trap::TRAP })?,
                Term::Ret(v) => {
                    if let Some(v) = v {
                        let t = fr.ty(v)?.clone();
                        if is_float(&t) {
                            self.get(&fr, T0, v)?;
                            self.fmov_to(fp_size(&t)?, V0, T0)?;
                        } else {
                            self.get(&fr, X0, v)?;
                        }
                    }
                    self.mov(SP, FP)?;
                    self.e(Inst::Pair {
                        op: crate::PairOp::Ldp64,
                        mode: crate::PairMode::PostIndex,
                        rt1: FP,
                        rt2: LR,
                        rn: SP,
                        offset: 16,
                    })?;
                    self.e(alias::ret())?;
                }
                Term::Br(l, args) => {
                    let (lab, ps) = target(l)?;
                    self.jump(&fr, args, &ps, lab)?;
                }
                Term::CondBr(c, (tl, ta), (el, ea)) => {
                    if fr.ty(c)? != &Ty::Bool {
                        return Err(format!("line {line}: cond_br needs a bool"));
                    }
                    let (tlab, tps) = target(tl)?;
                    let (elab, eps) = target(el)?;
                    let other = self.a.label();
                    self.get(&fr, T0, c)?;
                    self.cbz(false, T0, other)?;
                    self.jump(&fr, ta, &tps, tlab)?;
                    self.bind(other)?;
                    self.jump(&fr, ea, &eps, elab)?;
                }
                Term::Switch(v, (dl, da), cases) => {
                    // A compare chain, O(cases): a jump table can replace it if dense
                    // switches get hot. Values are canonical in 64 bits, so each literal
                    // is compared as its canonical 64-bit form.
                    let t = fr.ty(v)?.clone();
                    self.get(&fr, T0, v)?;
                    for (k, (l, a)) in cases {
                        let k = lit_bits(&t, Lit::Int(*k)).ok_or_else(|| {
                            format!("line {line}: case {k} does not fit the switch type")
                        })?;
                        let (lab, ps) = target(l)?;
                        let next = self.a.label();
                        self.imm(T1, k)?;
                        self.e(alias::cmp(X, T0, T1))?;
                        self.bc(Cond::Ne, next)?;
                        self.jump(&fr, a, &ps, lab)?;
                        self.bind(next)?;
                    }
                    let (lab, ps) = target(dl)?;
                    self.jump(&fr, da, &ps, lab)?;
                }
            }
        }
        self.flush_stubs(true)
    }

    /// Copies `args` to the block parameters `ps` (all loaded before any is
    /// stored, so a permutation of the same values is safe) and jumps to `l`.
    fn jump(&mut self, fr: &Frame, args: &[String], ps: &[String], l: Label) -> R<()> {
        if args.len() != ps.len() {
            return Err(format!("block takes {} argument(s)", ps.len()));
        }
        if args.len() <= MOVE_REGS.len() {
            for (a, &r) in args.iter().zip(&MOVE_REGS) {
                self.get(fr, r, a)?;
            }
            for (p, &r) in ps.iter().zip(&MOVE_REGS) {
                self.put(fr, r, p)?;
            }
        } else {
            for (k, a) in args.iter().enumerate() {
                self.get(fr, T0, a)?;
                self.st(T0, SP, fr.mv + 8 * k as i64)?;
            }
            for (k, p) in ps.iter().enumerate() {
                self.ld(T0, SP, fr.mv + 8 * k as i64)?;
                self.put(fr, T0, p)?;
            }
        }
        self.b(l)
    }

    fn inst(&mut self, fr: &Frame, op: &Op, dest: Option<&str>, region: Option<i64>) -> R<()> {
        // Most instructions leave their result in T0.
        match op {
            Op::Const(t, l) => {
                let v =
                    lit_bits(t, *l).ok_or_else(|| format!("literal {l:?} does not fit {t:?}"))?;
                self.imm(T0, v)?;
            }
            Op::Bin(op, ovf, a, b) => self.bin(fr, *op, *ovf, a, b)?,
            Op::Not(a) => {
                self.get(fr, T0, a)?;
                match fr.ty(a)? {
                    Ty::Bool => self.e(Inst::LogicalImm {
                        op: LogicOp::Eor,
                        w: X,
                        rd: T0,
                        rn: T0,
                        imm: 1,
                    })?,
                    t => {
                        let (s, bits) = int(t)?;
                        self.e(alias::mvn(X, T0, T0))?;
                        self.norm(T0, s, bits)?;
                    }
                }
            }
            Op::Cmp(c, a, b) => self.cmp(fr, *c, a, b)?,
            Op::Zext(t, a) | Op::Sext(t, a) | Op::Trunc(t, a) => {
                let (s, bits) = int(t)?;
                self.get(fr, T0, a)?;
                let src = fr.ty(a)?;
                if src != &Ty::Bool {
                    let (_, sb) = int(src)?;
                    // zext extends the source's bits with zeros. Like the
                    // interpreter, sext extends by the source's own signedness,
                    // which the canonical form already did.
                    if matches!(op, Op::Zext(..)) {
                        self.norm(T0, false, sb)?;
                    }
                }
                self.norm(T0, s, bits)?;
            }
            Op::ElemAddr(p, i) => {
                let e = match pointee(fr.ty(p)?)? {
                    Ty::Array(e, _) => size(e),
                    t => size(t),
                };
                self.get(fr, T0, p)?;
                // The index is canonical (sign- or zero-extended by its type), so a
                // negative signed index moves backwards, as in the interpreter.
                self.get(fr, T1, i)?;
                if e == 1 {
                    self.alu(AddSub::Add, false, T0, T0, T1)?;
                } else {
                    self.imm(T2, e as i64)?;
                    self.dp3(Dp3Op::Madd, T0, T1, T2, T0)?;
                }
            }
            Op::FieldAddr(p, k) => {
                let Ty::Struct(n, fs) = pointee(fr.ty(p)?)? else {
                    return Err("field.addr needs a struct pointer".into());
                };
                // Never an offset over an empty field list: a struct without a definition
                // has no field to point at.
                let fs = self.structs.fields(n, fs);
                if (*k as usize) >= fs.len() {
                    return Err(format!(
                        "field.addr {k}: struct {n} has {} field(s)",
                        fs.len()
                    ));
                }
                let off: u64 = fs[..*k as usize].iter().map(size).sum();
                self.get(fr, T0, p)?;
                self.add_imm(T0, T0, off as i64)?;
            }
            Op::GlobalAddr(g) => {
                let at = self.globals[g].0;
                self.addr(T0, at)?;
            }
            Op::StackAlloc(_) => {
                self.add_imm(T0, SP, region.expect("region for every stack.alloc"))?;
            }
            Op::Load(p) => {
                let t = pointee(fr.ty(p)?)?.clone();
                self.get(fr, T1, p)?;
                self.load_mem(T0, T1, &t)?;
            }
            Op::AtomicLoad(p) => {
                let t = pointee(fr.ty(p)?)?.clone();
                self.get(fr, T1, p)?;
                self.e(Inst::LoadAcquire {
                    size: Self::mem_size(&t)?,
                    rt: T0,
                    rn: T1,
                })?;
                if let Ty::Int { signed, bits } = t {
                    self.norm(T0, signed, bits)?;
                }
            }
            Op::Store(p, v) | Op::AtomicStore(p, v) => {
                let t = fr.ty(v)?.clone();
                // Address spaces aside: CPU memory is flat (a `global` pointer into a `private`
                // pointer field, as for a view of a `global var` stored in a holder). A function
                // pointer may be stored with the by-value coercion of RFC-0011 4.2 (dropping
                // `no_heap`, gaining `ui_thread`), as the verifier allows: what is called through
                // memory is checked at the call (ADR-0022).
                if !onuri_interp::check::coerces(&t, pointee(fr.ty(p)?)?) {
                    return Err("store: value type does not match the pointer".into());
                }
                self.get(fr, T1, p)?;
                self.get(fr, T0, v)?;
                if matches!(op, Op::AtomicStore(..)) {
                    self.e(Inst::StoreRelease {
                        size: Self::mem_size(&t)?,
                        rt: T0,
                        rn: T1,
                    })?;
                } else {
                    self.store_mem(T0, T1, &t)?;
                }
            }
            Op::AtomicAdd { ptr, val, .. } => self.atomic_add(fr, ptr, val)?,
            Op::CopyBytes(d, s, n) => self.copy(fr, d, s, n)?,
            Op::BoundsCheck(i, n) => {
                int(fr.ty(i)?)?;
                int(fr.ty(n)?)?;
                self.get(fr, T0, i)?;
                self.get(fr, T1, n)?;
                self.e(alias::cmp(X, T0, T1))?;
                self.trap_bc(Cond::Hs, trap::BOUNDS)?;
            }
            Op::Call(f, args) => {
                let g = self
                    .m
                    .func(f)
                    .ok_or_else(|| format!("unknown function {f}"))?;
                if g.params.len() != args.len() {
                    return Err(format!("{f} takes {} argument(s)", g.params.len()));
                }
                let l = Callee::Label(self.fns[f.as_str()]);
                let ret = g.ret.clone();
                self.call_with(fr, args, l, &ret)?;
            }
            Op::CallExtern(f, args) => {
                let name = f.trim_start_matches('@');
                let l = match &self.pic {
                    Some(pic) => pic
                        .by_name
                        .get(name)
                        .map(|&k| Callee::Import(k))
                        .or_else(|| self.rt.get(name).map(|&l| Callee::Label(l))),
                    None => self.rt.get(name).map(|&l| Callee::Label(l)),
                };
                let (Some(l), Some(e)) = (l, self.m.ext(f)) else {
                    return Err(format!("call_extern {f}: not an extern"));
                };
                if e.params.len() != args.len() {
                    return Err(format!("{f} takes {} argument(s)", e.params.len()));
                }
                let ret = e.ret.clone();
                self.call_with(fr, args, l, &ret)?;
                self.boundary(&ret)?;
            }
            Op::CallIndirect(p, args) => {
                let Ty::FnPtr(s) = fr.ty(p)? else {
                    return Err(format!("call_indirect through {p}, not a function pointer"));
                };
                let ret = s.ret.clone();
                let class = if onuri_interp::check::checks_class(s) {
                    let (first, len) = self.classes.range(s)?;
                    Some(ClassCheck {
                        first,
                        len,
                        plain: None,
                    })
                } else if let Some(table) = self.classes.table() {
                    let (first, len) = self.classes.range(s)?;
                    Some(ClassCheck {
                        first,
                        len,
                        plain: Some(table),
                    })
                } else {
                    None
                };
                self.call_with(fr, args, Callee::Slot(fr.at(p)?, class), &ret)?;
                // The pointer may come from foreign data: its result is checked like a C
                // function's (RFC-0011 N2b).
                self.boundary(&ret)?;
            }
            Op::FnPtrNull(_) => self.imm(T0, 0)?,
            Op::FnPtrIsNull(p) => {
                self.get(fr, T0, p)?;
                self.cmp_imm(T0, 0)?;
                self.e(alias::cset(X, T0, Cond::Eq).map_err(|e| e.to_string())?)?;
            }
            Op::CriticalEnter | Op::CriticalExit => {}
            Op::FBin(o, a, b) => {
                let s = fp_size(fr.ty(a)?)?;
                self.get(fr, T0, a)?;
                self.get(fr, T1, b)?;
                self.fmov_to(s, V0, T0)?;
                self.fmov_to(s, V1, T1)?;
                let op = match o {
                    FOp::Add => FpOp2::Fadd,
                    FOp::Sub => FpOp2::Fsub,
                    FOp::Mul => FpOp2::Fmul,
                    FOp::Div => FpOp2::Fdiv,
                };
                self.e(Inst::FpDp2 {
                    op,
                    size: s,
                    rd: V0,
                    rn: V0,
                    rm: V1,
                })?;
                self.fmov_from(s, T0, V0)?;
            }
            Op::FNeg(a) => {
                // Flip the sign bit of the bits (no FP instruction needed).
                let s = fp_size(fr.ty(a)?)?;
                self.get(fr, T0, a)?;
                self.e(Inst::LogicalImm {
                    op: LogicOp::Eor,
                    w: fp_w(s),
                    rd: T0,
                    rn: T0,
                    imm: if s == FpSize::D { 1 << 63 } else { 1 << 31 },
                })?;
            }
            Op::FCvt(t, a) => self.fcvt(fr, t, a)?,
            Op::HeapAlloc(t) => {
                // Sizes beyond any address space fail like a failed mmap.
                match size(t).max(8).checked_next_multiple_of(8) {
                    Some(n) if n < 1 << 46 => {
                        self.imm(X0, n as i64)?;
                        self.bl(self.rt["heap.alloc"])?;
                        self.mov(T0, X0)?;
                    }
                    _ => self.b(self.rt["heap.oom"])?,
                }
            }
            Op::HeapAllocN(t, n) => {
                // n * size, rounded up to 8 and at least 8; a size past 2^46 fails like a
                // failed mmap (RFC-0007 F3).
                self.alloc_size(fr, t, n, None)?;
                self.bl(self.rt["heap.alloc"])?;
                self.mov(T0, X0)?;
            }
            Op::HeapTryAllocN(t, n, d) => {
                // As `heap.alloc_n`, but a size past 2^46 or a failed mmap gives `false`.
                let (fail, done) = (self.a.label(), self.a.label());
                self.alloc_size(fr, t, n, Some(fail))?;
                self.addr(T1, D_TRY)?;
                self.imm(T2, 1)?;
                self.st(T2, T1, 0)?;
                self.bl(self.rt["heap.alloc"])?;
                self.addr(T1, D_TRY)?;
                self.st(ZR, T1, 0)?;
                self.cbz(false, X0, fail)?;
                self.get(fr, T1, d)?;
                self.st(X0, T1, 0)?;
                self.imm(T0, 1)?;
                self.b(done)?;
                self.bind(fail)?;
                self.imm(T0, 0)?;
                self.bind(done)?;
            }
            Op::HeapFree(p) => {
                self.get(fr, X0, p)?;
                self.bl(self.rt["heap.free"])?;
            }
            // Every address is the program's claim (spec/ir-v0.md section 4); a
            // shared library reaches foreign C memory this way (the NativeActivity
            // callback table, a window buffer). The access is one load or store of
            // the integer's width, never merged or omitted.
            Op::IntToPtr(a, _) => self.get(fr, T0, a)?,
            Op::VolatileLoad(p) => {
                let t = pointee(fr.ty(p)?)?.clone();
                self.get(fr, T1, p)?;
                self.load_mem(T0, T1, &t)?;
            }
            Op::VolatileStore(p, v) => {
                let t = pointee(fr.ty(p)?)?.clone();
                if fr.ty(v)? != &t {
                    return Err("volatile.store: value type does not match the pointer".into());
                }
                self.get(fr, T1, p)?;
                self.get(fr, T0, v)?;
                self.store_mem(T0, T1, &t)?;
            }
            Op::FuncAddr(f) => {
                // PC-relative (+-1 MiB of code), so no relocation in a library. An
                // address-taken function's address is its class-table entry (ADR-0022); an
                // export's interim `u64` (RFC-0014) is the function itself.
                let l = self
                    .classes
                    .entry(f)
                    .unwrap_or_else(|| self.fns[f.as_str()]);
                self.a.branch(Inst::Adr { rd: T0, offset: 0 }, l)?;
            }
            Op::GpuLocalId(_) | Op::GpuWorkgroupId(_) | Op::GpuBarrier | Op::GpuSharedAlloc(_) => {
                unreachable!("rejected by types()")
            }
        }
        if let Some(d) = dest {
            self.put(fr, T0, d)?;
        }
        Ok(())
    }

    /// X0 = `n * size(t)` rounded up to 8 and at least 8; when that is past
    /// 2^46 bytes, branches to `fail`, or to the allocation-failure trap.
    fn alloc_size(&mut self, fr: &Frame, t: &Ty, n: &str, fail: Option<Label>) -> R<()> {
        let sz = size(t).max(1);
        self.get(fr, X0, n)?;
        self.imm(T1, ((1u64 << 46) / sz) as i64)?;
        self.e(alias::cmp(X, X0, T1))?;
        match fail {
            Some(l) => self.bc(Cond::Hi, l)?,
            None => self.trap_bc(Cond::Hi, trap::HEAP_OOM)?,
        }
        if sz != 1 {
            self.imm(T1, sz as i64)?;
            self.e(alias::mul(X, X0, X0, T1))?;
        }
        self.add_imm(X0, X0, 7)?;
        self.e(Inst::LogicalImm {
            op: LogicOp::And,
            w: X,
            rd: X0,
            rn: X0,
            imm: !7,
        })?;
        self.imm(T1, 8)?;
        self.e(alias::cmp(X, X0, T1))?;
        self.e(Inst::CondSelect {
            op: crate::CondSelOp::Csel,
            w: X,
            rd: X0,
            rn: X0,
            rm: T1,
            cond: Cond::Hs,
        })
    }

    /// An AAPCS64 call: arguments into X0..X7 / V0..V7 and the outgoing
    /// stack area, then BL; the result (canonical) ends in T0.
    fn call_with(&mut self, fr: &Frame, args: &[String], to: Callee, ret: &Ty) -> R<()> {
        let tys: Vec<Ty> = args.iter().map(|a| fr.ty(a).cloned()).collect::<R<_>>()?;
        let (locs, _) = arg_locs(tys.iter());
        for ((a, t), loc) in args.iter().zip(&tys).zip(locs) {
            match loc {
                ArgLoc::Reg(n) if is_float(t) => {
                    self.get(fr, T0, a)?;
                    self.fmov_to(fp_size(t)?, VReg::new(n).unwrap(), T0)?;
                }
                ArgLoc::Reg(n) => self.get(fr, Reg::x(n).unwrap(), a)?,
                ArgLoc::Stack(k) => {
                    self.get(fr, T0, a)?;
                    self.st(T0, SP, 8 * k as i64)?;
                }
            }
        }
        match to {
            Callee::Label(l) => self.bl(l)?,
            Callee::Import(k) => self.reloc(
                RelocKind::Branch26,
                PicTarget::Import(k),
                Inst::Bl { offset: 0 },
            )?,
            Callee::Slot(at, class) => {
                // After the arguments, so no argument register is overwritten; `ld` may use
                // IP1 for a far slot, never IP0.
                self.ld(IP0, SP, at)?;
                if let Some(c) = class {
                    // ADR-0022: the target lies in its class's table range, or trap. T0..T6
                    // are free here (the arguments are in place). For a plain type, an
                    // address outside the whole table is foreign code and skips the check.
                    let call = self.a.label();
                    if let Some((table, size)) = c.plain {
                        self.a.branch(Inst::Adr { rd: T1, offset: 0 }, table)?;
                        self.alu(AddSub::Sub, false, T0, IP0, T1)?;
                        self.cmp_imm(T0, size)?;
                        self.bc(Cond::Hs, call)?;
                    }
                    self.a.branch(Inst::Adr { rd: T1, offset: 0 }, c.first)?;
                    self.alu(AddSub::Sub, false, T0, IP0, T1)?;
                    self.cmp_imm(T0, c.len)?;
                    self.trap_bc(Cond::Hs, trap::FNPTR_CLASS)?;
                    // Entries are 4-byte `B fn`s: an address 1-3 bytes into one is in range
                    // but would fault on `BLR` (PC alignment), not trap (#225 N1).
                    self.e(Inst::LogicalImm {
                        op: LogicOp::Ands,
                        w: X,
                        rd: Reg::ZR,
                        rn: T0,
                        imm: 3,
                    })?;
                    self.trap_bc(Cond::Ne, trap::FNPTR_CLASS)?;
                    self.bind(call)?;
                }
                self.e(Inst::Blr { rn: IP0 })?;
            }
        }
        if is_float(ret) {
            self.fmov_from(fp_size(ret)?, T0, V0)
        } else {
            self.canon(T0, X0, ret)
        }
    }

    /// The boundary check of a value of type `t` in T0 (canonical) that came from foreign
    /// code: a `bool` above 1 traps `boundary_bool`, a null `ptr` traps `boundary_null`
    /// (RFC-0011 sections 4.1, 4.11 N2b). Other types need nothing beyond `canon`.
    fn boundary(&mut self, t: &Ty) -> R<()> {
        match t {
            Ty::Bool => {
                self.cmp_imm(T0, 1)?;
                self.trap_bc(Cond::Hi, trap::BOUNDARY_BOOL)
            }
            Ty::Ptr { .. } => self.trap_cbz(false, T0, trap::BOUNDARY_NULL),
            _ => Ok(()),
        }
    }

    fn bin(&mut self, fr: &Frame, op: BinOp, ovf: Option<Overflow>, a: &str, b: &str) -> R<()> {
        let t = fr.ty(a)?.clone();
        if fr.ty(b)? != &t {
            return Err("operand types do not match".into());
        }
        self.get(fr, T0, a)?;
        self.get(fr, T1, b)?;
        let logic = match op {
            BinOp::And => Some(LogicOp::And),
            BinOp::Or => Some(LogicOp::Orr),
            BinOp::Xor => Some(LogicOp::Eor),
            _ => None,
        };
        if let Some(o) = logic {
            // Bitwise ops keep bools 0/1 and integers canonical.
            if t != Ty::Bool {
                int(&t)?;
            }
            return self.logic(o, T0, T0, T1);
        }
        let (signed, bits) = int(&t)?;
        let trap = ovf == Some(Overflow::Trap);
        match op {
            BinOp::And | BinOp::Or | BinOp::Xor => unreachable!(),
            BinOp::Add | BinOp::Sub => {
                let o = if op == BinOp::Add {
                    AddSub::Add
                } else {
                    AddSub::Sub
                };
                self.alu(o, true, T0, T0, T1)?;
                if trap && bits == 64 {
                    // Signed: V. Unsigned add: carry out; sub: borrow (C clear).
                    let c = match (signed, o) {
                        (true, _) => Cond::Vs,
                        (false, AddSub::Add) => Cond::Hs,
                        (false, AddSub::Sub) => Cond::Lo,
                    };
                    self.trap_bc(c, trap::OVERFLOW)?;
                }
            }
            BinOp::Mul => {
                if trap && bits == 64 {
                    // The high half must be the sign (or zero) extension of the low half.
                    self.e(alias::mulh(signed, T2, T0, T1))?;
                    self.e(alias::mul(X, T0, T0, T1))?;
                    if signed {
                        self.e(Inst::AddSubShifted {
                            op: AddSub::Sub,
                            s: true,
                            w: X,
                            rd: ZR,
                            rn: T2,
                            rm: T0,
                            shift: Shift::Asr,
                            amount: 63,
                        })?;
                        self.trap_bc(Cond::Ne, trap::OVERFLOW)?;
                    } else {
                        self.trap_cbz(true, T2, trap::OVERFLOW)?;
                    }
                } else {
                    self.e(alias::mul(X, T0, T0, T1))?;
                }
            }
            BinOp::Div | BinOp::Rem => {
                self.trap_cbz(false, T1, trap::DIV_ZERO)?;
                if signed && op == BinOp::Div && trap && bits == 64 {
                    // MIN / -1 overflows (SDIV gives MIN).
                    let ok = self.a.label();
                    self.cmp_imm(T1, -1)?;
                    self.bc(Cond::Ne, ok)?;
                    self.imm(T2, i64::MIN)?;
                    self.e(alias::cmp(X, T0, T2))?;
                    self.trap_bc(Cond::Eq, trap::OVERFLOW)?;
                    self.bind(ok)?;
                }
                let d = if signed { Dp2Op::Sdiv } else { Dp2Op::Udiv };
                self.dp2(d, T2, T0, T1)?;
                if op == BinOp::Rem {
                    // a - (a / b) * b; MIN % -1 is 0.
                    self.dp3(Dp3Op::Msub, T0, T2, T1, T0)?;
                } else {
                    self.mov(T0, T2)?;
                }
            }
            BinOp::Shl | BinOp::Shr => {
                self.cmp_imm(T1, bits as i64)?;
                self.trap_bc(Cond::Hs, trap::SHIFT)?;
                let s = match (op, signed) {
                    (BinOp::Shl, _) => Dp2Op::Lslv,
                    (_, true) => Dp2Op::Asrv,
                    _ => Dp2Op::Lsrv,
                };
                self.dp2(s, T0, T0, T1)?;
            }
        }
        // T0 holds the exact result (or its low 64 bits for 64-bit types).
        if trap {
            self.check_fit(signed, bits, trap::OVERFLOW)?;
        }
        self.norm(T0, signed, bits)
    }

    fn cmp(&mut self, fr: &Frame, c: CmpOp, a: &str, b: &str) -> R<()> {
        let t = fr.ty(a)?.clone();
        if fr.ty(b)? != &t {
            return Err("compared types do not match".into());
        }
        self.get(fr, T0, a)?;
        self.get(fr, T1, b)?;
        let cond = if let Ty::Float { .. } = t {
            // FCMP: unordered sets NZCV = 0011, which none of these
            // conditions accept except NE (IEEE: NaN != x).
            let s = fp_size(&t)?;
            self.fmov_to(s, V0, T0)?;
            self.fmov_to(s, V1, T1)?;
            self.e(Inst::FpCmp {
                size: s,
                rn: V0,
                rm: Some(V1),
            })?;
            match c {
                CmpOp::Eq => Cond::Eq,
                CmpOp::Ne => Cond::Ne,
                CmpOp::Lt => Cond::Mi,
                CmpOp::Le => Cond::Ls,
                CmpOp::Gt => Cond::Gt,
                CmpOp::Ge => Cond::Ge,
            }
        } else {
            let signed = match &t {
                Ty::Int { signed, .. } => *signed,
                Ty::Bool if matches!(c, CmpOp::Eq | CmpOp::Ne) => false,
                _ => return Err(format!("cannot compare {t:?}")),
            };
            self.e(alias::cmp(X, T0, T1))?;
            match (c, signed) {
                (CmpOp::Eq, _) => Cond::Eq,
                (CmpOp::Ne, _) => Cond::Ne,
                (CmpOp::Lt, true) => Cond::Lt,
                (CmpOp::Le, true) => Cond::Le,
                (CmpOp::Gt, true) => Cond::Gt,
                (CmpOp::Ge, true) => Cond::Ge,
                (CmpOp::Lt, false) => Cond::Lo,
                (CmpOp::Le, false) => Cond::Ls,
                (CmpOp::Gt, false) => Cond::Hi,
                (CmpOp::Ge, false) => Cond::Hs,
            }
        };
        self.e(alias::cset(X, T0, cond).map_err(|e| e.to_string())?)
    }

    /// `atomic.rmw add`: an LDAXR/STLXR loop (ARMv8.0; no LSE). T0 ends
    /// with the old value.
    fn atomic_add(&mut self, fr: &Frame, ptr: &str, val: &str) -> R<()> {
        let t = pointee(fr.ty(ptr)?)?.clone();
        if fr.ty(val)? != &t {
            return Err("atomic.rmw add: value type does not match the pointer".into());
        }
        let size = Self::mem_size(&t)?;
        self.get(fr, T1, ptr)?;
        self.get(fr, T2, val)?;
        let top = self.a.label();
        self.bind(top)?;
        self.e(Inst::LoadExclusive {
            acquire: true,
            size,
            rt: T0,
            rn: T1,
        })?;
        match &t {
            Ty::Int { .. } => self.alu(AddSub::Add, false, T3, T0, T2)?,
            Ty::Float { .. } => {
                let s = fp_size(&t)?;
                self.fmov_to(s, V0, T0)?;
                self.fmov_to(s, V1, T2)?;
                self.e(Inst::FpDp2 {
                    op: FpOp2::Fadd,
                    size: s,
                    rd: V0,
                    rn: V0,
                    rm: V1,
                })?;
                self.fmov_from(s, T3, V0)?;
            }
            _ => return Err(format!("atomic.rmw add on {t:?}")),
        }
        self.e(Inst::StoreExclusive {
            release: true,
            size,
            rs: T4,
            rt: T3,
            rn: T1,
        })?;
        self.a.branch(
            Inst::Cbz {
                nz: true,
                w: W,
                rt: T4,
                offset: 0,
            },
            top,
        )?;
        if let Ty::Int { signed, bits } = t {
            self.norm(T0, signed, bits)?;
        }
        Ok(())
    }

    fn copy(&mut self, fr: &Frame, d: &str, s: &str, n: &str) -> R<()> {
        let t = pointee(fr.ty(d)?)?;
        if pointee(fr.ty(s)?)? != t {
            return Err("copy.bytes: pointer types do not match".into());
        }
        int(fr.ty(n)?)?;
        // `n` counts scalars (interpreter slots); convert it to bytes.
        let mut el = Vec::new();
        flat(t, &mut el);
        let sizes: Vec<u64> = el.iter().map(|e| size(e)).collect();
        if sizes.is_empty() {
            return Err("copy.bytes of a zero-sized type".into());
        }
        if sizes.iter().all(|&z| z == sizes[0]) {
            self.get(fr, T2, n)?;
            if sizes[0] != 1 {
                self.imm(T3, sizes[0] as i64)?;
                self.e(alias::mul(X, T2, T2, T3))?;
            }
        } else if let Some(&k) = fr.konst.get(n) {
            let bytes: u64 = (0..k.max(0) as usize).map(|j| sizes[j % sizes.len()]).sum();
            self.imm(T2, bytes as i64)?;
        } else {
            return Err("copy.bytes of mixed-size elements needs a constant count".into());
        }
        let (top, done) = (self.a.label(), self.a.label());
        self.get(fr, T0, s)?;
        self.get(fr, T1, d)?;
        self.bind(top)?;
        self.cbz(false, T2, done)?;
        self.e(Inst::Ldst {
            op: MemOp::Ldrb,
            rt: T3,
            addr: Addr::PostIndex { rn: T0, off: 1 },
        })?;
        self.e(Inst::Ldst {
            op: MemOp::Strb,
            rt: T3,
            addr: Addr::PostIndex { rn: T1, off: 1 },
        })?;
        self.add_imm(T2, T2, -1)?;
        self.b(top)?;
        self.bind(done)
    }

    /// V1 = the float of `size` with these bits (clobbers IP0).
    fn fconst(&mut self, s: FpSize, b32: u32, b64: u64) -> R<()> {
        let bits = if s == FpSize::S { b32 as u64 } else { b64 };
        self.imm(IP0, bits as i64)?;
        self.fmov_to(s, V1, IP0)
    }

    fn fcvt(&mut self, fr: &Frame, t: &Ty, a: &str) -> R<()> {
        let src = fr.ty(a)?.clone();
        self.get(fr, T0, a)?;
        match (&src, t) {
            (Ty::Float { .. }, Ty::Float { .. }) => {
                let (s1, s2) = (fp_size(&src)?, fp_size(t)?);
                if s1 != s2 {
                    self.fmov_to(s1, V0, T0)?;
                    self.e(Inst::FpCvt {
                        from: s1,
                        rd: V0,
                        rn: V0,
                    })?;
                    self.fmov_from(s2, T0, V0)?;
                }
                Ok(())
            }
            (Ty::Int { signed, bits }, Ty::Float { .. }) => {
                // Every canonical value but a u64 fits i64: one exact rounding
                // either way.
                let s = fp_size(t)?;
                self.e(Inst::IntToFp {
                    signed: *signed || *bits < 64,
                    w: X,
                    size: s,
                    rd: V0,
                    rn: T0,
                })?;
                self.fmov_from(s, T0, V0)
            }
            (Ty::Float { .. }, Ty::Int { signed, bits }) => {
                // FCVTZ* saturate and turn NaN into 0, so range and NaN are
                // checked here: the interpreter traps unless the truncated
                // value fits.
                let s = fp_size(&src)?;
                self.fmov_to(s, V0, T0)?;
                self.e(Inst::FpCmp {
                    size: s,
                    rn: V0,
                    rm: Some(V0),
                })?;
                self.trap_bc(Cond::Vs, trap::FCVT)?; // NaN
                match (*signed, *bits) {
                    (true, 64) => {
                        // -2^63 <= x < 2^63
                        self.fconst(s, 0xDF00_0000, 0xC3E0_0000_0000_0000)?;
                        self.e(Inst::FpCmp {
                            size: s,
                            rn: V0,
                            rm: Some(V1),
                        })?;
                        self.trap_bc(Cond::Mi, trap::FCVT)?;
                        self.fconst(s, 0x5F00_0000, 0x43E0_0000_0000_0000)?;
                        self.e(Inst::FpCmp {
                            size: s,
                            rn: V0,
                            rm: Some(V1),
                        })?;
                        self.trap_bc(Cond::Ge, trap::FCVT)?;
                    }
                    (false, 64) => {
                        // -1 < x < 2^64
                        self.fconst(s, 0xBF80_0000, 0xBFF0_0000_0000_0000)?;
                        self.e(Inst::FpCmp {
                            size: s,
                            rn: V0,
                            rm: Some(V1),
                        })?;
                        self.trap_bc(Cond::Ls, trap::FCVT)?;
                        self.fconst(s, 0x5F80_0000, 0x43F0_0000_0000_0000)?;
                        self.e(Inst::FpCmp {
                            size: s,
                            rn: V0,
                            rm: Some(V1),
                        })?;
                        self.trap_bc(Cond::Ge, trap::FCVT)?;
                    }
                    _ => {}
                }
                self.e(Inst::FpToInt {
                    signed: *signed || *bits < 64,
                    w: X,
                    size: s,
                    rd: T0,
                    rn: V0,
                })?;
                // Narrower types: an exact or saturated i64 that must fit.
                self.check_fit(*signed, *bits, trap::FCVT)?;
                self.norm(T0, *signed, *bits)
            }
            _ => Err(format!("fcvt from {src:?} to {t:?} is not supported")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aapcs64_argument_locations() {
        let i = Ty::Int {
            signed: false,
            bits: 32,
        };
        let f = Ty::Float { bits: 64 };
        // 9 integers and 9 floats interleaved: X0..X7 and D0..D7, then the stack in order.
        let tys: Vec<Ty> = (0..9).flat_map(|_| [i.clone(), f.clone()]).collect();
        let (locs, n) = arg_locs(tys.iter());
        assert_eq!(n, 2);
        for k in 0..8 {
            assert_eq!(locs[2 * k], ArgLoc::Reg(k as u8));
            assert_eq!(locs[2 * k + 1], ArgLoc::Reg(k as u8));
        }
        assert_eq!(locs[16], ArgLoc::Stack(0));
        assert_eq!(locs[17], ArgLoc::Stack(1));
    }
}
