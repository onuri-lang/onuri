//! IR v0 to a bare-metal ARMv7-M image for QEMU `mps2-an385` (Cortex-M3).
//!
//! A deliberately simple code generator: every SSA value lives in an 8-byte
//! stack slot, each instruction loads its operands into r0-r3, computes, and
//! stores the result back. Calls between Onuri functions follow AAPCS
//! (arguments in r0-r3 then the stack, 64-bit values in even register pairs,
//! results in r0 or r0:r1). Generated code only uses r0-r3, r12 and LR, so
//! it never has to save callee-saved registers beyond the frame push.
//!
//! Values of 8 and 16 bits are kept normalized in their 32-bit slot:
//! sign-extended for signed types, zero-extended otherwise. Booleans are 0/1.
//!
//! Traps (`trap`, overflow in `.trap` arithmetic, division by zero, a shift
//! by the width or more, a failed `bounds.check`) execute `UDF`, which
//! escalates to HardFault; the fault handler checks that the faulting
//! instruction is UDF (any other fault prints `crash`), prints `trap` on UART0 and ends
//! the run through semihosting `SYS_EXIT` with a failure status.
//!
//! Image layout (`elf::FLASH_BASE` = 0): vector table with 32 IRQs, then
//! the initial RAM image (runtime state and globals, copied to
//! [`DATA_BASE`] by the reset handler), then the runtime routines, then the
//! functions.
//!
//! RAM layout (the first 64 KiB of SRAM, which `lm3s6965evb` also has):
//!
//! ```text
//! 0x2000_0000 RAM_BASE     stack limit; the stack grows down towards it
//! 0x2000_7000 DATA_BASE    initial SP (elf::INITIAL_SP); runtime state, globals, input words
//! 0x2000_F000 GPIO_SHADOW  trace-mode GPIO window (4 KiB)
//! ```
//!
//! Stack overflow. The stack sits at the bottom of RAM (a "flipped"
//! stack), so it can only overflow downwards, out of RAM, never into the
//! globals. The reset handler makes MPU region 0 a no-access guard over the
//! 256 MiB below RAM (0x1000_0000..[`RAM_BASE`]; on `mps2-an385` that range
//! is "RESERVED" and would otherwise ignore writes and read as zero), with
//! the default map elsewhere (PRIVDEFENA) and the MPU off in HardFault
//! (HFNMIENA clear). The first stack access past [`RAM_BASE`] is then a
//! MemManage fault, escalated to HardFault; stacking its exception frame
//! fails too (the frame lies below RAM), but the core still enters the
//! handler, with SP below [`RAM_BASE`]. The fault handler checks SP first
//! and, without touching the stack, prints `stack overflow` and exits with
//! the trap status. This costs no instruction outside the reset and fault
//! handlers: function prologues are unchanged. No frame is larger than the
//! stack (checked per function, see below) and the guard is far larger
//! than the stack, so no access from an overflowing frame skips the guard.
//!
//! Stack bound. Each function's whole frame (pushed r4/LR, outgoing
//! arguments, value slots, scratch, saved PRIMASK words and `stack.alloc`
//! objects) must fit the [`STACK_BYTES`] stack, or lowering fails. The
//! depth of a call chain is the capability checker's job: under `no_heap`
//! it computes a stack bound and rejects unbounded recursion (E3). Other
//! code may recurse without a static bound; on this target that is caught
//! at run time by the guard above, as a deterministic `stack overflow`
//! instead of silent corruption.
//!
//! Host mapping (spec/ir-v0.md section 7, `host.embedded`):
//! - `@timer_start(period_ms, irq)` programs SysTick. SysTick runs only
//!   inside `@wfi`, like the interpreter's clock: each `@wfi` waits for one
//!   tick, whose SysTick handler pends IRQ `irq`, so the program's
//!   `handler(interrupt(irq))` runs. After `max_ticks` ticks `@wfi` halts.
//! - `@uart_start(irq)` enables CMSDK UART0 (0x4000_4000) receive
//!   interrupts and forwards them to IRQ `irq`. Then `@wfi` sleeps until an
//!   interrupt, returns at once if one came since the previous `@wfi`, and
//!   halts once [`Options::uart_rx`] bytes have arrived and none came since
//!   the previous `@wfi` (the interpreter's rule, with the byte count baked in
//!   because the image cannot see the host's queue).
//! - With [`Options::trace`], `volatile.store` prints `W <addr> <value>` on
//!   UART0 and device addresses are remapped: the interpreter's GPIO-like
//!   window 0x4002_0000..0x4002_1000 goes to byte-addressed RAM
//!   ([`GPIO_SHADOW`]; reads give the bytes last written) and its
//!   UART data register 0x4001_1004 to UART0 DATA (reads only; writes are
//!   the trace line).
//!
//! 64-bit integers live in register pairs. ARMv7-M has no 64-bit divide, so
//! `div`/`rem` call a shift-subtract routine (`divmod64u`/`divmod64s`) and
//! `mul.trap` calls `mul64u`/`mul64s`; these runtime routines are emitted
//! once per image and execute `UDF` themselves on overflow.
//!
//! Not supported (rejected with a `codegen` diagnostic): f32/f64 (no FPU on
//! Cortex-M3), `heap.*` (embedded is `no_heap`), GPU instructions, atomics
//! wider or narrower than 32 bits for `atomic.rmw`, volatile accesses
//! other than to 8 to 32-bit integers (bool included), `copy.bytes` of
//! mixed-size scalars (a struct or enum value) with a count that is not a
//! constant, a function whose frame is larger than the stack, and `inttoptr`
//! to a pointer that is not volatile (an integer address is a device
//! address; the interpreter stops a plain access there with E7, #207).

use std::collections::HashMap;

use onuri_interp::Diag;
use onuri_interp::ir::{BinOp, CmpOp, Func, Lit, Module, Op, Overflow, Space, Term, Ty};

use crate::elf::{self, INITIAL_SP, Vectors};
use crate::{Addr, Asm, Cond, DpOp, Inst, Label, MemOp, Operand, Reg, ShiftOp};

/// Start of RAM, and the stack limit (see the module docs).
pub const RAM_BASE: u32 = 0x2000_0000;
/// The stack: the bottom 28 KiB of RAM, from [`DATA_BASE`] down to [`RAM_BASE`].
pub const STACK_BYTES: u32 = 0x7000;
/// Runtime state, then globals and input words, right above the stack.
pub const DATA_BASE: u32 = RAM_BASE + STACK_BYTES;
/// CMSDK UART0 on `mps2-an385`.
pub const UART0: u32 = 0x4000_4000;
/// RAM that stands in for the interpreter's GPIO-like window in trace mode
/// (one word per word address; QEMU's `mps2-an385` GPIOs are not modelled).
pub const GPIO_SHADOW: u32 = DATA_BASE + MAX_GLOBALS;
/// The interpreter's GPIO-like device window (4 KiB) and UART data register.
pub const SIM_GPIO: u32 = 0x4002_0000;
pub const SIM_UART_DR: u32 = 0x4001_1004;
/// IRQ vectors in the table (`mps2-an385` has 32 external interrupts).
pub const IRQS: u32 = 32;

/// Runtime state at [`DATA_BASE`]: tick count, timer on, timer IRQ, UART IRQ, UART on,
/// bytes received, and whether a receive interrupt came since the previous `@wfi`.
const TICKS: i32 = 0;
const TIMER_ON: i32 = 4;
const TIMER_IRQ: i32 = 8;
const UART_IRQ: i32 = 12;
const UART_ON: i32 = 16;
const RX_COUNT: i32 = 20;
const RX_SEEN: i32 = 24;
const STATE_SIZE: u32 = 32;
/// The stack (28 KiB), globals (32 KiB) and the trace-mode GPIO shadow
/// (4 KiB) share the first 64 KiB of SRAM.
const MAX_GLOBALS: u32 = 0x8000;
const _: () = assert!(INITIAL_SP == DATA_BASE && GPIO_SHADOW + 0x1000 == RAM_BASE + 0x1_0000);

/// MPU registers (ARMv7-M PMSAv7): CTRL, then RNR, RBAR, RASR.
const MPU_CTRL: u32 = 0xE000_ED94;
/// Stack guard, MPU region 0: base 0x1000_0000 (RBAR.VALID, REGION 0) and
/// RASR = XN, AP 0b000 (no access), SIZE 27 (256 MiB), ENABLE. RASR is
/// RBAR + [`GUARD_RASR_DELTA`] so the reset handler builds it in one add.
const GUARD_RBAR: u32 = 0x1000_0000 | 1 << 4;
const GUARD_RASR: u32 = 1 << 28 | 27 << 1 | 1;
const GUARD_RASR_DELTA: u32 = GUARD_RASR - GUARD_RBAR;
const _: () = assert!(GUARD_RBAR & !0x1F == RAM_BASE - (1 << 28));
/// MPU_CTRL: ENABLE, PRIVDEFENA (default map behind the regions), HFNMIENA
/// clear (HardFault runs with the MPU off).
const MPU_ON: u32 = 1 | 1 << 2;

const SYST_CSR: u32 = 0xE000_E010;
const SYST_RVR: u32 = 0xE000_E014;
const SYST_CVR: u32 = 0xE000_E018;
const ICSR: u32 = 0xE000_ED04;
const NVIC_ISER: u32 = 0xE000_E100;
const NVIC_ISPR: u32 = 0xE000_E200;
/// Semihosting `SYS_EXIT` reasons: QEMU exits 0 for the first, 1 otherwise.
const EXIT_OK: u32 = 0x2_0026;
const EXIT_TRAP: u32 = 0x2_0023;

#[derive(Clone, Debug)]
pub struct Options {
    /// Log every `volatile.store` on UART0 and remap the interpreter's
    /// device addresses (see the module docs). Off: volatile accesses go
    /// straight to the address in the program.
    pub trace: bool,
    /// `@wfi` halts once this many timer ticks have happened.
    pub max_ticks: u32,
    /// SysTick cycles per millisecond of `@timer_start` period. The real
    /// board runs at 25 MHz (25 000); tests shrink it to run fast.
    pub cycles_per_ms: u32,
    /// Words for the interpreter's task-host externs `@input_len() -> u32`
    /// and `@input(u32) -> u32` (baked into the image; an index out of
    /// range traps). `@output(u32)` prints `O <value>` on UART0.
    pub input: Vec<u32>,
    /// Bytes the host will send to UART0 after `@uart_start`: `@wfi` halts
    /// once that many have arrived (see the module docs).
    pub uart_rx: u32,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            trace: false,
            max_ticks: u32::MAX,
            cycles_per_ms: 25_000,
            input: Vec::new(),
            uart_rx: 0,
        }
    }
}

/// A finished image.
pub struct Image {
    /// ELF32 file for `qemu-system-arm -M mps2-an385 -kernel`.
    pub elf: Vec<u8>,
    /// Address (without the Thumb bit) of every function (`@name`) and of
    /// the runtime routines (`reset`, `fault`, `systick`, ...); also the
    /// flash address of every `rodata` global.
    pub symbols: Vec<(String, u32)>,
    /// End address (exclusive, literal pools included) of every function.
    pub ends: Vec<(String, u32)>,
    /// Bytes of static RAM: the RAM image the reset handler copies to
    /// [`DATA_BASE`] (runtime state, globals, input words; zero-initialized
    /// globals are in it too, so there is no separate `.bss`). Trace mode
    /// also uses [`GPIO_SHADOW`]. The stack comes on top (below [`DATA_BASE`]).
    pub ram_bytes: u32,
}

impl Image {
    pub fn symbol(&self, name: &str) -> Option<u32> {
        self.symbols.iter().find(|s| s.0 == name).map(|s| s.1)
    }
}

const R0: Reg = Reg::R0;
const R1: Reg = Reg::R1;
const R2: Reg = Reg::R2;
const R3: Reg = Reg::R3;
const R4: Reg = Reg::R4;
const R5: Reg = Reg::R5;
const R6: Reg = Reg::R6;
const R12: Reg = Reg::R12;
const SP: Reg = Reg::SP;

type R<T> = Result<T, Diag>;

fn cg(line: usize, f: &str, msg: impl Into<String>) -> Diag {
    let d = Diag::new("codegen", line, msg);
    if f.is_empty() { d } else { d.with("fn", f) }
}

// ---------------------------------------------------------------- types

fn no_float(t: &Ty) -> Result<(), String> {
    match t {
        Ty::Float { .. } => Err(
            "f32/f64 are not supported: the Cortex-M3 has no FPU and cg-thumb has no soft-float yet"
                .into(),
        ),
        Ty::Array(e, _) => no_float(e),
        Ty::Struct(_, fs) => fs.iter().try_for_each(no_float),
        Ty::Ptr { pointee, .. } => no_float(pointee),
        _ => Ok(()),
    }
}

fn align(t: &Ty) -> u32 {
    match t {
        Ty::Int { bits, .. } => *bits as u32 / 8,
        Ty::Float { bits } => *bits as u32 / 8,
        Ty::Bool | Ty::Unit => 1,
        Ty::Ptr { .. } | Ty::FnPtr(_) => 4,
        Ty::Array(e, _) => align(e),
        Ty::Struct(_, fs) => fs.iter().map(align).max().unwrap_or(1),
    }
}

/// The largest object (and type) cg-thumb lays out: every offset and size inside one then fits
/// `u32` arithmetic. [`check_sizes`] rejects any larger type before lowering.
const MAX_OBJECT: u32 = 1 << 31;

/// [`size`] with checked arithmetic: `None` when the type takes more than [`MAX_OBJECT`] bytes,
/// or any type it contains or points to does.
fn checked_size(t: &Ty) -> Option<u32> {
    let s = match t {
        Ty::Int { bits, .. } | Ty::Float { bits } => *bits as u32 / 8,
        Ty::Bool => 1,
        Ty::Unit => 0,
        Ty::Ptr { pointee, .. } => {
            checked_size(pointee)?;
            4
        }
        Ty::FnPtr(_) => 4,
        Ty::Array(e, n) => checked_size(e)?.checked_mul(u32::try_from(*n).ok()?)?,
        Ty::Struct(_, fs) => {
            let mut at = 0u32;
            for f in fs {
                at = at
                    .checked_next_multiple_of(align(f))?
                    .checked_add(checked_size(f)?)?;
            }
            at.checked_next_multiple_of(align(t))?
        }
    };
    (s <= MAX_OBJECT).then_some(s)
}

/// Every type the module names fits [`MAX_OBJECT`]: globals, parameters, results, block
/// parameters and the types instructions carry. Past that, `size` and the frame and image
/// arithmetic would wrap (a frame of 0 bytes for a huge local: silent memory corruption).
fn check_sizes(m: &Module) -> R<()> {
    let bad = |t: &Ty, line: usize, f: &str| {
        Err(cg(
            line,
            f,
            format!("{t:?} takes more than 2^31 bytes; a 32-bit target cannot hold it"),
        ))
    };
    for g in &m.globals {
        if checked_size(&g.ty).is_none() {
            return bad(&g.ty, 0, &g.name);
        }
    }
    for e in &m.externs {
        for t in e.params.iter().chain([&e.ret]) {
            if checked_size(t).is_none() {
                return bad(t, 0, &e.name);
            }
        }
    }
    for f in &m.fns {
        for t in f.params.iter().map(|p| &p.1).chain([&f.ret]) {
            if checked_size(t).is_none() {
                return bad(t, f.line, &f.name);
            }
        }
        for b in &f.blocks {
            for (_, t) in &b.params {
                if checked_size(t).is_none() {
                    return bad(t, b.term_line, &f.name);
                }
            }
            for i in &b.insts {
                let t = match &i.op {
                    Op::Const(t, _)
                    | Op::Zext(t, _)
                    | Op::Sext(t, _)
                    | Op::Trunc(t, _)
                    | Op::FCvt(t, _)
                    | Op::IntToPtr(_, t)
                    | Op::StackAlloc(t)
                    | Op::HeapAlloc(t)
                    | Op::HeapAllocN(t, _)
                    | Op::HeapTryAllocN(t, _, _)
                    | Op::GpuSharedAlloc(t) => t,
                    _ => continue,
                };
                if checked_size(t).is_none() {
                    return bad(t, i.line, &f.name);
                }
            }
        }
    }
    Ok(())
}

/// Size in target memory (natural alignment, pointers are 4 bytes). Only for types that
/// [`check_sizes`] accepted: within [`MAX_OBJECT`], so no step overflows.
fn size(t: &Ty) -> u32 {
    match t {
        Ty::Int { bits, .. } | Ty::Float { bits } => *bits as u32 / 8,
        Ty::Bool => 1,
        Ty::Unit => 0,
        Ty::Ptr { .. } | Ty::FnPtr(_) => 4,
        Ty::Array(e, n) => size(e) * *n as u32,
        Ty::Struct(_, fs) => {
            let end = field_offsets(fs).last().map_or(0, |&o| o) + fs.last().map_or(0, size);
            end.next_multiple_of(align(t))
        }
    }
}

fn field_offsets(fs: &[Ty]) -> Vec<u32> {
    let mut at = 0u32;
    fs.iter()
        .map(|f| {
            at = at.next_multiple_of(align(f));
            let o = at;
            at += size(f);
            o
        })
        .collect()
}

/// Words a value of this type takes in registers (0 for unit).
fn words(t: &Ty) -> Result<u32, String> {
    no_float(t)?;
    match t {
        Ty::Unit => Ok(0),
        Ty::Int { bits: 64, .. } => Ok(2),
        Ty::Int { .. } | Ty::Bool | Ty::Ptr { .. } => Ok(1),
        _ => Err(format!("a value of type {t:?} cannot live in registers")),
    }
}

/// (signed, bits) of a scalar; bool and pointers act as unsigned 32-bit words.
fn int(t: &Ty) -> (bool, u8) {
    match t {
        Ty::Int { signed, bits } => (*signed, *bits),
        _ => (false, 32),
    }
}

fn pointee(t: &Ty) -> Option<&Ty> {
    match t {
        Ty::Ptr { pointee, .. } => Some(pointee),
        _ => None,
    }
}

fn ptr_to(t: Ty) -> Ty {
    Ty::Ptr {
        volatile: false,
        pointee: Box::new(t),
        space: Space::Private,
    }
}

/// (offset, size) of every scalar in `t` in memory order: the interpreter's
/// slots, which `copy.bytes` counts.
fn scalars(t: &Ty, at: u32, out: &mut Vec<(u32, u32)>) {
    match t {
        Ty::Array(e, n) => (0..*n as u32).for_each(|k| scalars(e, at + k * size(e), out)),
        Ty::Struct(_, fs) => {
            for (f, o) in fs.iter().zip(field_offsets(fs)) {
                scalars(f, at + o, out);
            }
        }
        t => out.push((at, size(t))),
    }
}

/// Bytes from the start of a `t` to the end of its `k`-th scalar, counting
/// on into the following `t`s of an array (`copy.bytes` of `k` slots).
fn slot_span(t: &Ty, k: i128) -> Option<u32> {
    let mut s = Vec::new();
    scalars(t, 0, &mut s);
    if k <= 0 {
        return Some(0);
    }
    let j = u32::try_from(k - 1).ok()?;
    let n = u32::try_from(s.len()).ok()?;
    let (off, sz) = *s.get(j.checked_rem(n)? as usize)?;
    j.checked_div(n)?
        .checked_mul(size(t))?
        .checked_add(off + sz)
}

/// The value of `v` when a `const` instruction of `f` defines it.
fn const_of(f: &Func, v: &str) -> Option<i128> {
    f.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .find_map(|i| match (&i.dest, &i.op) {
            (Some(d), Op::Const(_, Lit::Int(k))) if d == v => Some(*k),
            _ => None,
        })
}

/// Types `volatile.load` and `volatile.store` lower for: 8 to 32-bit
/// integers. Not bool: the interpreter has no volatile bool either, and a
/// device byte other than 0 or 1 would break the 0/1 invariant.
pub fn volatile_supported(t: &Ty) -> bool {
    matches!(t, Ty::Int { .. }) && size(t) <= 4
}

/// Types `atomic.load` and `atomic.store` lower for: up to 32-bit integers, bool and pointers.
pub fn atomic_supported(t: &Ty) -> bool {
    matches!(t, Ty::Int { .. } | Ty::Bool | Ty::Ptr { .. }) && size(t) <= 4
}

/// Types `atomic.rmw add` lowers for: 32-bit integers.
pub fn atomic_rmw_supported(t: &Ty) -> bool {
    matches!(t, Ty::Int { bits: 32, .. })
}

/// Size of every scalar in `t`, when they are all the same (what `copy.bytes`
/// counts). `None` is a mixed-size element, which needs a constant count.
pub fn leaf_size(t: &Ty) -> Option<u32> {
    match t {
        Ty::Array(e, _) => leaf_size(e),
        Ty::Struct(_, fs) => {
            let s: Vec<_> = fs.iter().map(leaf_size).collect::<Option<_>>()?;
            s.windows(2)
                .all(|w| w[0] == w[1])
                .then(|| s.first().copied())?
        }
        t => Some(size(t)),
    }
}

/// The literal as (low word, high word), normalized for the type.
fn lit_words(t: &Ty, l: &Lit) -> Result<(u32, u32), String> {
    match (t, l) {
        (Ty::Bool, Lit::Bool(b)) => Ok((*b as u32, 0)),
        (Ty::Int { signed, bits }, Lit::Int(i)) => {
            let v = *i as u64;
            Ok(match bits {
                64 => (v as u32, (v >> 32) as u32),
                32 => (v as u32, 0),
                b => {
                    let sh = 32 - *b as u32;
                    let x = (v as u32) << sh;
                    (
                        if *signed {
                            ((x as i32) >> sh) as u32
                        } else {
                            x >> sh
                        },
                        0,
                    )
                }
            })
        }
        _ => Err(format!("literal {l:?} does not fit type {t:?}")),
    }
}

/// AAPCS locations: `Ok(reg)` for r0-r3 (first of a pair for 64-bit), `Err(offset)` on the stack.
fn aapcs(tys: &[Ty]) -> Result<(Vec<Result<u8, u32>>, u32), String> {
    let (mut ncrn, mut nsaa) = (0u8, 0u32);
    let mut out = Vec::new();
    for t in tys {
        let w = words(t)?;
        if w == 2 {
            ncrn = ncrn.next_multiple_of(2);
        }
        if w == 0 {
            out.push(Ok(0));
        } else if ncrn as u32 + w <= 4 {
            out.push(Ok(ncrn));
            ncrn += w as u8;
        } else {
            ncrn = 4;
            nsaa = nsaa.next_multiple_of(4 * w);
            out.push(Err(nsaa));
            nsaa += 4 * w;
        }
    }
    Ok((out, nsaa.next_multiple_of(8)))
}

// ---------------------------------------------------------------- emitter

struct Runtime {
    putc: Label,
    puthex: Label,
    copy: Label,
    exit: Label,
    fault: Label,
    halt: Label,
    reset: Label,
    systick: Label,
    uart_rx: Label,
    timer_start: Label,
    wfi: Label,
    uart_start: Label,
    mmio_st: Label,
    mmio_ld: Label,
    mul64u: Label,
    mul64s: Label,
    divmod64u: Label,
    divmod64s: Label,
}

struct E<'m> {
    a: Asm,
    m: &'m Module,
    /// The module's struct definitions: `field.addr` through a struct written without
    /// fields steps by the definition of its name (ADR-0038 decision 8).
    structs: onuri_interp::ir::Structs<'m>,
    o: &'m Options,
    fns: HashMap<&'m str, Label>,
    globals: HashMap<&'m str, u32>,
    rt: Runtime,
    /// RAM address of `Options::input`.
    input_at: u32,
}

/// Per-function state.
struct F<'m> {
    f: &'m Func,
    slots: HashMap<&'m str, (u32, Ty)>,
    blocks: HashMap<&'m str, Label>,
    allocs: HashMap<&'m str, u32>,
    frame: u32,
    tmp: u32,
    crit: u32,
    depth: Vec<Vec<u32>>,
    ret: Label,
    trap: Label,
    line: usize,
}

impl F<'_> {
    fn err(&self, msg: impl Into<String>) -> Diag {
        cg(self.line, &self.f.name, msg)
    }
    fn slot(&self, v: &str) -> R<(u32, Ty)> {
        self.slots
            .get(v)
            .cloned()
            .ok_or_else(|| self.err(format!("undefined value `{v}`")))
    }
    fn ty(&self, v: &str) -> R<Ty> {
        Ok(self.slot(v)?.1)
    }
}

fn dp(op: DpOp, rd: Reg, rn: Reg, op2: Operand, s: bool) -> Inst {
    Inst::Dp { op, rd, rn, op2, s }
}
fn mem(op: MemOp, rt: Reg, rn: Reg, off: i32) -> Inst {
    Inst::Mem {
        op,
        rt,
        addr: Addr::Imm { rn, off },
    }
}
fn regs(rs: &[Reg]) -> u16 {
    rs.iter().fold(0, |m, r| m | 1 << r.0)
}
fn hi(r: Reg) -> Reg {
    Reg(r.0 + 1)
}

impl<'m> E<'m> {
    fn i(&mut self, i: Inst) {
        self.a.inst(i);
    }

    fn mov(&mut self, rd: Reg, v: u32) {
        if v <= 0xFFFF {
            self.i(Inst::Movw { rd, imm: v as u16 });
        } else {
            // MOVW/MOVT instead of a literal pool: no 4 KiB reach limit in long functions.
            self.i(Inst::Movw { rd, imm: v as u16 });
            self.i(Inst::Movt {
                rd,
                imm: (v >> 16) as u16,
            });
        }
    }

    fn movr(&mut self, rd: Reg, rm: Reg) {
        self.i(Inst::Mov {
            rd,
            op2: Operand::Reg(rm),
            s: false,
        });
    }

    fn call(&mut self, l: Label) {
        self.a.bl(l);
    }

    fn puts(&mut self, s: &str) {
        for c in s.bytes() {
            self.mov(R0, c as u32);
            let l = self.rt.putc;
            self.call(l);
        }
    }

    /// `rd = rn + v` (rd may equal rn; uses r12 for large `v`).
    fn add_imm(&mut self, rd: Reg, rn: Reg, v: u32) {
        if v < 4096 {
            if v != 0 || rd != rn {
                self.i(dp(DpOp::Add, rd, rn, Operand::Imm(v), false));
            }
        } else {
            self.mov(R12, v);
            self.i(dp(DpOp::Add, rd, rn, Operand::Reg(R12), false));
        }
    }

    /// Load or store `rt` at `[sp, #off]`.
    fn sp_mem(&mut self, op: MemOp, rt: Reg, off: u32) {
        if off < 4096 {
            self.i(mem(op, rt, SP, off as i32));
        } else {
            self.add_imm(R12, SP, off);
            self.i(mem(op, rt, R12, 0));
        }
    }

    /// Sign- or zero-extend `r` from its low `bits` (no-op for 32 and up).
    fn ext(&mut self, r: Reg, bits: u8, signed: bool) {
        if bits >= 32 {
            return;
        }
        let sh = Reg::R12;
        self.mov(sh, 32 - bits as u32);
        self.i(Inst::Shift {
            op: ShiftOp::Lsl,
            rd: r,
            rn: r,
            rm: sh,
            s: false,
        });
        let op = if signed { ShiftOp::Asr } else { ShiftOp::Lsr };
        self.i(Inst::Shift {
            op,
            rd: r,
            rn: r,
            rm: sh,
            s: false,
        });
    }

    /// Normalize `r` for type `t`.
    fn norm(&mut self, r: Reg, t: &Ty) {
        if let Ty::Int { signed, bits } = t {
            self.ext(r, *bits, *signed);
        }
    }

    /// The raw bit pattern of `r` (zero-extended from the type's width).
    fn raw(&mut self, r: Reg, t: &Ty) {
        if let Ty::Int { bits, .. } = t {
            self.ext(r, *bits, false);
        }
    }

    fn ld(&mut self, fx: &F, v: &str, r: Reg) -> R<Ty> {
        let (off, t) = fx.slot(v)?;
        let w = words(&t).map_err(|m| fx.err(m))?;
        for k in 0..w {
            self.sp_mem(MemOp::Ldr, Reg(r.0 + k as u8), off + 4 * k);
        }
        Ok(t)
    }

    fn st(&mut self, fx: &F, v: &str, r: Reg) -> R<()> {
        let (off, t) = fx.slot(v)?;
        let w = words(&t).map_err(|m| fx.err(m))?;
        for k in 0..w {
            self.sp_mem(MemOp::Str, Reg(r.0 + k as u8), off + 4 * k);
        }
        Ok(())
    }

    /// Load the scalar `t` at `[rn]` into `rt` (and `rt+1`), normalized.
    fn load(&mut self, fx: &F, t: &Ty, rt: Reg, rn: Reg) -> R<()> {
        let op = match t {
            Ty::Bool => MemOp::Ldrb,
            Ty::Ptr { .. } => MemOp::Ldr,
            Ty::Int { bits: 64, .. } => {
                self.i(mem(MemOp::Ldr, hi(rt), rn, 4));
                MemOp::Ldr
            }
            Ty::Int { signed, bits } => match (bits, signed) {
                (8, true) => MemOp::Ldrsb,
                (8, false) => MemOp::Ldrb,
                (16, true) => MemOp::Ldrsh,
                (16, false) => MemOp::Ldrh,
                _ => MemOp::Ldr,
            },
            t => return Err(fx.err(format!("cannot load a value of type {t:?}"))),
        };
        self.i(mem(op, rt, rn, 0));
        Ok(())
    }

    fn store(&mut self, fx: &F, t: &Ty, rt: Reg, rn: Reg) -> R<()> {
        let op = match size(t) {
            1 if matches!(t, Ty::Bool | Ty::Int { .. }) => MemOp::Strb,
            2 => MemOp::Strh,
            4 => MemOp::Str,
            8 if matches!(t, Ty::Int { .. }) => {
                self.i(mem(MemOp::Str, hi(rt), rn, 4));
                MemOp::Str
            }
            _ => return Err(fx.err(format!("cannot store a value of type {t:?}"))),
        };
        self.i(mem(op, rt, rn, 0));
        Ok(())
    }

    /// r0 = 1 if `cond` holds on the current flags, else 0.
    fn set_bool(&mut self, cond: Cond) {
        let done = self.a.label();
        self.i(Inst::Mov {
            rd: R0,
            op2: Operand::Imm(1),
            s: false,
        });
        self.a.b(cond, done);
        self.i(Inst::Mov {
            rd: R0,
            op2: Operand::Imm(0),
            s: false,
        });
        self.a.bind(done);
    }

    /// Trap unless r0 already holds a normalized value of type `t`.
    fn fits(&mut self, fx: &F, t: &Ty) {
        self.movr(R2, R0);
        self.norm(R2, t);
        self.i(Inst::Cmp {
            rn: R0,
            op2: Operand::Reg(R2),
        });
        self.a.b(Cond::Ne, fx.trap);
    }

    // ------------------------------------------------------------ runtime
}

fn runtime_labels(a: &mut Asm) -> Runtime {
    Runtime {
        putc: a.label(),
        puthex: a.label(),
        copy: a.label(),
        exit: a.label(),
        fault: a.label(),
        halt: a.label(),
        reset: a.label(),
        systick: a.label(),
        uart_rx: a.label(),
        timer_start: a.label(),
        wfi: a.label(),
        uart_start: a.label(),
        mmio_st: a.label(),
        mmio_ld: a.label(),
        mul64u: a.label(),
        mul64s: a.label(),
        divmod64u: a.label(),
        divmod64s: a.label(),
    }
}

impl<'m> E<'m> {
    fn emit_runtime(&mut self) {
        let rt = &self.rt;
        let (putc, puthex, copy, exit, fault, halt) =
            (rt.putc, rt.puthex, rt.copy, rt.exit, rt.fault, rt.halt);
        use Operand::{Imm, Reg as Rg};

        // putc(r0): wait until UART0 TX is not full, then send.
        self.a.bind(putc);
        let wait = self.a.label();
        self.mov(R1, UART0);
        self.a.bind(wait);
        self.i(mem(MemOp::Ldr, R2, R1, 4));
        self.i(dp(DpOp::And, R2, R2, Imm(1), true));
        self.a.b(Cond::Ne, wait);
        self.i(mem(MemOp::Str, R0, R1, 0));
        self.i(Inst::Bx { rm: Reg::LR });
        self.a.pool();

        // puthex(r0): eight lowercase hex digits.
        self.a.bind(puthex);
        let (lp, digit, put) = (self.a.label(), self.a.label(), self.a.label());
        self.i(Inst::Push {
            regs: regs(&[R4, R5, R6, Reg::LR]),
        });
        self.movr(R4, R0);
        self.mov(R5, 28);
        self.a.bind(lp);
        self.i(Inst::Shift {
            op: ShiftOp::Lsr,
            rd: R0,
            rn: R4,
            rm: R5,
            s: false,
        });
        self.i(dp(DpOp::And, R0, R0, Imm(15), false));
        self.i(Inst::Cmp {
            rn: R0,
            op2: Imm(10),
        });
        self.a.b(Cond::Lo, digit);
        self.i(dp(DpOp::Add, R0, R0, Imm(b'a' as u32 - 10), false));
        self.a.b(Cond::Al, put);
        self.a.bind(digit);
        self.i(dp(DpOp::Add, R0, R0, Imm(b'0' as u32), false));
        self.a.bind(put);
        self.call(putc);
        self.i(dp(DpOp::Sub, R5, R5, Imm(4), true));
        self.a.b(Cond::Pl, lp);
        self.i(Inst::Pop {
            regs: regs(&[R4, R5, R6, Reg::PC]),
        });

        // copy(r0 dst, r1 src, r2 bytes): forward byte copy.
        self.a.bind(copy);
        let (lp, done) = (self.a.label(), self.a.label());
        self.a.bind(lp);
        self.i(Inst::Cmp {
            rn: R2,
            op2: Imm(0),
        });
        self.a.b(Cond::Eq, done);
        self.i(mem(MemOp::Ldrb, R3, R1, 0));
        self.i(mem(MemOp::Strb, R3, R0, 0));
        self.i(dp(DpOp::Add, R0, R0, Imm(1), false));
        self.i(dp(DpOp::Add, R1, R1, Imm(1), false));
        self.i(dp(DpOp::Sub, R2, R2, Imm(1), false));
        self.a.b(Cond::Al, lp);
        self.a.bind(done);
        self.i(Inst::Bx { rm: Reg::LR });

        // exit(r1 reason): semihosting SYS_EXIT.
        self.a.bind(exit);
        self.mov(R0, 0x18);
        self.i(Inst::Bkpt(0xAB));
        self.a.b(Cond::Al, exit);

        // Every fault ends here. SP below RAM is a stack overflow (the MPU
        // guard faulted, see the module docs): the exception frame could not
        // be stacked, so report it without touching the stack. Otherwise a
        // trap is UDF (escalated to HardFault): the stacked PC (MSP + 24;
        // only the main stack is used) points at a 0xDExx halfword.
        // Anything else is a crash, reported as such.
        self.a.bind(fault);
        let (crash, overflow) = (self.a.label(), self.a.label());
        self.i(Inst::Cpsid);
        self.movr(R0, SP);
        self.mov(R1, RAM_BASE);
        self.i(Inst::Cmp {
            rn: R0,
            op2: Rg(R1),
        });
        self.a.b(Cond::Lo, overflow);
        self.i(mem(MemOp::Ldr, R0, SP, 24));
        self.i(mem(MemOp::Ldrh, R0, R0, 0));
        self.mov(R1, 8);
        self.i(Inst::Shift {
            op: ShiftOp::Lsr,
            rd: R0,
            rn: R0,
            rm: R1,
            s: false,
        });
        self.i(Inst::Cmp {
            rn: R0,
            op2: Imm(0xDE),
        });
        self.a.b(Cond::Ne, crash);
        self.puts("trap\n");
        self.mov(R1, EXIT_TRAP);
        self.a.b(Cond::Al, exit);
        self.a.bind(crash);
        self.puts("crash\n");
        self.mov(R1, EXIT_TRAP);
        self.a.b(Cond::Al, exit);
        self.a.bind(overflow);
        self.puts("stack overflow\n");
        self.mov(R1, EXIT_TRAP);
        self.a.b(Cond::Al, exit);
        self.a.pool();

        self.a.bind(halt);
        self.i(Inst::Cpsid);
        self.puts("halt\n");
        self.mov(R1, EXIT_OK);
        self.a.b(Cond::Al, exit);
        self.a.pool();

        // SysTick: stop the timer, count the tick, pend the program's IRQ.
        let systick = self.rt.systick;
        self.a.bind(systick);
        self.mov(R0, SYST_CSR);
        self.mov(R1, 0);
        self.i(mem(MemOp::Str, R1, R0, 0));
        self.clear_systick_pending();
        self.mov(R0, DATA_BASE);
        self.i(mem(MemOp::Ldr, R1, R0, TICKS));
        self.i(dp(DpOp::Add, R1, R1, Imm(1), false));
        self.i(mem(MemOp::Str, R1, R0, TICKS));
        self.i(mem(MemOp::Ldr, R1, R0, TIMER_IRQ));
        self.pend(R1);
        self.i(Inst::Bx { rm: Reg::LR });
        self.a.pool();

        // UART0 RX interrupt (IRQ 0): acknowledge, count the byte, note it for
        // `wfi`, and pend the program's IRQ (whose handler reads DATA).
        let uart_rx = self.rt.uart_rx;
        self.a.bind(uart_rx);
        self.mov(R3, UART0);
        self.mov(R2, 2);
        self.i(mem(MemOp::Str, R2, R3, 0xC));
        self.mov(R0, DATA_BASE);
        self.i(mem(MemOp::Ldr, R1, R0, RX_COUNT));
        self.i(dp(DpOp::Add, R1, R1, Imm(1), false));
        self.i(mem(MemOp::Str, R1, R0, RX_COUNT));
        self.mov(R1, 1);
        self.i(mem(MemOp::Str, R1, R0, RX_SEEN));
        self.i(mem(MemOp::Ldr, R1, R0, UART_IRQ));
        self.pend(R1);
        self.i(Inst::Bx { rm: Reg::LR });
        self.a.pool();

        // timer_start(r0 period_ms, r1 irq)
        let l = self.rt.timer_start;
        self.a.bind(l);
        self.mov(R2, self.o.cycles_per_ms);
        self.i(Inst::Mul {
            rd: R0,
            rn: R0,
            rm: R2,
            s: false,
        });
        self.i(dp(DpOp::Sub, R0, R0, Imm(1), false));
        self.mov(R2, SYST_RVR);
        self.i(mem(MemOp::Str, R0, R2, 0));
        self.mov(R2, DATA_BASE);
        self.i(mem(MemOp::Str, R1, R2, TIMER_IRQ));
        self.mov(R3, 1);
        self.i(mem(MemOp::Str, R3, R2, TIMER_ON));
        self.enable(R1);
        self.i(Inst::Bx { rm: Reg::LR });
        self.a.pool();

        // wfi(): one timer tick (its handlers run), or halt.
        let l = self.rt.wfi;
        self.a.bind(l);
        let (timer, lp, done) = (self.a.label(), self.a.label(), self.a.label());
        self.mov(R0, DATA_BASE);
        self.i(mem(MemOp::Ldr, R1, R0, UART_ON));
        self.i(Inst::Cmp {
            rn: R1,
            op2: Imm(0),
        });
        self.a.b(Cond::Eq, timer);
        // UART on, masked so no byte slips between the checks and WFI (which
        // wakes on a pending interrupt even while masked): return at once if a
        // byte came since the previous wfi, halt if all `uart_rx` came, else
        // sleep until the next byte.
        let seen = self.a.label();
        self.i(Inst::Cpsid);
        self.i(mem(MemOp::Ldr, R1, R0, RX_SEEN));
        self.i(Inst::Cmp {
            rn: R1,
            op2: Imm(0),
        });
        self.a.b(Cond::Ne, seen);
        self.i(mem(MemOp::Ldr, R1, R0, RX_COUNT));
        self.mov(R2, self.o.uart_rx);
        self.i(Inst::Cmp {
            rn: R1,
            op2: Rg(R2),
        });
        self.a.b(Cond::Hs, halt);
        self.i(Inst::Wfi);
        self.a.bind(seen);
        self.mov(R1, 0);
        self.i(mem(MemOp::Str, R1, R0, RX_SEEN));
        self.i(Inst::Cpsie);
        self.i(Inst::Bx { rm: Reg::LR });
        self.a.bind(timer);
        self.i(mem(MemOp::Ldr, R1, R0, TIMER_ON));
        self.i(Inst::Cmp {
            rn: R1,
            op2: Imm(0),
        });
        self.a.b(Cond::Eq, halt);
        self.i(mem(MemOp::Ldr, R1, R0, TICKS));
        self.mov(R2, self.o.max_ticks);
        self.i(Inst::Cmp {
            rn: R1,
            op2: Rg(R2),
        });
        self.a.b(Cond::Hs, halt);
        // Mask, start SysTick, and sleep until the tick count moves: WFI wakes
        // on a pending interrupt even while masked, so no tick is missed.
        self.i(Inst::Cpsid);
        self.mov(R2, SYST_CVR);
        self.i(mem(MemOp::Str, R2, R2, 0));
        self.mov(R2, SYST_CSR);
        self.mov(R3, 7);
        self.i(mem(MemOp::Str, R3, R2, 0));
        self.a.bind(lp);
        self.i(mem(MemOp::Ldr, R2, R0, TICKS));
        self.i(Inst::Cmp {
            rn: R2,
            op2: Rg(R1),
        });
        self.a.b(Cond::Ne, done);
        self.i(Inst::Wfi);
        self.i(Inst::Cpsie);
        self.i(Inst::Nop);
        self.i(Inst::Cpsid);
        self.a.b(Cond::Al, lp);
        self.a.bind(done);
        self.i(Inst::Cpsie);
        self.i(Inst::Bx { rm: Reg::LR });
        self.a.pool();

        // uart_start(r0 irq)
        let l = self.rt.uart_start;
        self.a.bind(l);
        self.mov(R1, DATA_BASE);
        self.i(mem(MemOp::Str, R0, R1, UART_IRQ));
        self.mov(R2, 1);
        self.i(mem(MemOp::Str, R2, R1, UART_ON));
        self.mov(R1, UART0);
        self.mov(R2, 0b1011); // TX enable, RX enable, RX interrupt enable
        self.i(mem(MemOp::Str, R2, R1, 8));
        self.enable(R0);
        self.mov(R0, 0); // UART0 RX is IRQ 0
        self.enable(R0);
        self.i(Inst::Bx { rm: Reg::LR });
        self.a.pool();

        // mmio_st(r0 addr, r1 value, r2 size): trace line, then the mapped device write.
        let l = self.rt.mmio_st;
        self.a.bind(l);
        let skip = self.a.label();
        self.i(Inst::Push {
            regs: regs(&[R4, R5, R6, Reg::R7, Reg::R8, Reg::LR]),
        });
        self.movr(R4, R0);
        self.movr(R5, R1);
        self.movr(Reg::R7, R2);
        self.i(Inst::MrsPrimask { rd: R6 });
        self.i(Inst::Cpsid);
        self.puts("W ");
        self.movr(R0, R4);
        self.call(puthex);
        self.puts(" ");
        self.movr(R0, R5);
        self.call(puthex);
        self.puts("\n");
        self.in_gpio(R4, skip);
        self.shadow(R4);
        self.sized(Reg::R7, R5, false);
        self.a.bind(skip);
        self.i(Inst::MsrPrimask { rn: R6 });
        self.i(Inst::Pop {
            regs: regs(&[R4, R5, R6, Reg::R7, Reg::R8, Reg::PC]),
        });
        self.a.pool();

        // mmio_ld(r0 addr, r1 size) -> r0: mapped device read, 0 for unmapped addresses.
        let l = self.rt.mmio_ld;
        self.a.bind(l);
        let (not_gpio, zero) = (self.a.label(), self.a.label());
        self.movr(R3, R1);
        self.in_gpio(R0, not_gpio);
        self.shadow(R0);
        self.sized(R3, R0, true);
        self.i(Inst::Bx { rm: Reg::LR });
        self.a.bind(not_gpio);
        self.mov(R1, SIM_UART_DR);
        self.i(Inst::Cmp {
            rn: R0,
            op2: Rg(R1),
        });
        self.a.b(Cond::Ne, zero);
        self.mov(R1, UART0);
        self.i(mem(MemOp::Ldr, R0, R1, 0));
        self.i(Inst::Bx { rm: Reg::LR });
        self.a.bind(zero);
        self.mov(R0, 0);
        self.i(Inst::Bx { rm: Reg::LR });
        self.a.pool();

        self.emit_i64_runtime();
    }

    /// `-(lo:hi)` in place.
    fn neg64(&mut self, lo: Reg, hi_: Reg) {
        self.i(dp(DpOp::Rsb, lo, lo, Operand::Imm(0), true));
        self.i(Inst::Mvn {
            rd: hi_,
            op2: Operand::Reg(hi_),
            s: false,
        });
        self.i(dp(DpOp::Adc, hi_, hi_, Operand::Imm(0), false));
    }

    /// `lo:hi = |lo:hi|` (as unsigned; |MIN| is 2^63).
    fn abs64(&mut self, lo: Reg, hi_: Reg) {
        let pos = self.a.label();
        self.i(Inst::Cmp {
            rn: hi_,
            op2: Operand::Imm(0),
        });
        self.a.b(Cond::Pl, pos);
        self.neg64(lo, hi_);
        self.a.bind(pos);
    }

    /// 64-bit runtime routines. Arguments in r0:r1 and r2:r3, results in
    /// r0:r1 (and the remainder in r2:r3). Overflow executes `UDF`.
    fn emit_i64_runtime(&mut self) {
        use Operand::{Imm, Reg as Rg};
        let rt = &self.rt;
        let (mul64u, mul64s, divu, divs) = (rt.mul64u, rt.mul64s, rt.divmod64u, rt.divmod64s);
        let (r7, lr) = (Reg::R7, Reg::LR);
        let cmp0 = |e: &mut Self, r: Reg| e.i(Inst::Cmp { rn: r, op2: Imm(0) });

        // mul64u: r0:r1 * r2:r3, trapping unless the product fits in 64 bits.
        self.a.bind(mul64u);
        let (small, ovf) = (self.a.label(), self.a.label());
        self.i(Inst::Push {
            regs: regs(&[R4, R5, R6, lr]),
        });
        cmp0(self, R1);
        self.a.b(Cond::Eq, small);
        cmp0(self, R3);
        self.a.b(Cond::Ne, ovf); // both high words set: >= 2^64
        self.a.bind(small);
        self.i(Inst::Umull {
            rdlo: R4,
            rdhi: R5,
            rn: R1,
            rm: R2,
        });
        cmp0(self, R5);
        self.a.b(Cond::Ne, ovf);
        self.i(Inst::Umull {
            rdlo: R6,
            rdhi: R5,
            rn: R0,
            rm: R3,
        });
        cmp0(self, R5);
        self.a.b(Cond::Ne, ovf);
        self.i(dp(DpOp::Add, R4, R4, Rg(R6), true));
        self.a.b(Cond::Hs, ovf);
        self.i(Inst::Umull {
            rdlo: R0,
            rdhi: R5,
            rn: R0,
            rm: R2,
        });
        self.i(dp(DpOp::Add, R1, R5, Rg(R4), true));
        self.a.b(Cond::Hs, ovf);
        self.i(Inst::Pop {
            regs: regs(&[R4, R5, R6, Reg::PC]),
        });
        self.a.bind(ovf);
        self.i(Inst::Udf(0));

        // mul64s: multiply the magnitudes, then the result must fit i64.
        self.a.bind(mul64s);
        let (neg, ovf, done) = (self.a.label(), self.a.label(), self.a.label());
        self.i(Inst::Push {
            regs: regs(&[R4, R6, r7, lr]),
        });
        self.i(dp(DpOp::Eor, r7, R1, Rg(R3), false));
        self.abs64(R0, R1);
        self.abs64(R2, R3);
        self.call(mul64u);
        cmp0(self, r7);
        self.a.b(Cond::Mi, neg);
        cmp0(self, R1); // positive: at most 2^63 - 1
        self.a.b(Cond::Mi, ovf);
        self.a.b(Cond::Al, done);
        self.a.bind(neg); // negative: magnitude at most 2^63
        self.neg64(R0, R1);
        cmp0(self, R1);
        self.a.b(Cond::Mi, done);
        self.i(dp(DpOp::Orr, R12, R0, Rg(R1), true));
        self.a.b(Cond::Ne, ovf);
        self.a.bind(done);
        self.i(Inst::Pop {
            regs: regs(&[R4, R6, r7, Reg::PC]),
        });
        self.a.bind(ovf);
        self.i(Inst::Udf(0));

        // divmod64u: r0:r1 / r2:r3 -> quotient r0:r1, remainder r2:r3.
        // Shift-subtract long division, one quotient bit per round; the
        // divisor is nonzero (callers check).
        self.a.bind(divu);
        let (lp, next) = (self.a.label(), self.a.label());
        self.i(Inst::Push {
            regs: regs(&[R4, R5, R6, lr]),
        });
        self.mov(R4, 0);
        self.mov(R5, 0);
        self.mov(R6, 64);
        self.a.bind(lp);
        // rem:n <<= 1. Before round k (1-based) rem holds at most k - 1
        // bits of n, so rem < 2^(k-1): before the last shift rem < 2^63 and
        // 2 * rem + 1 < 2^64, hence no carry out of r5 and no 65th bit.
        self.i(dp(DpOp::Add, R0, R0, Rg(R0), true));
        self.i(dp(DpOp::Adc, R1, R1, Rg(R1), true));
        self.i(dp(DpOp::Adc, R4, R4, Rg(R4), true));
        self.i(dp(DpOp::Adc, R5, R5, Rg(R5), false));
        self.i(Inst::Cmp {
            rn: R4,
            op2: Rg(R2),
        });
        self.i(dp(DpOp::Sbc, R12, R5, Rg(R3), true));
        self.a.b(Cond::Lo, next);
        self.i(dp(DpOp::Sub, R4, R4, Rg(R2), true));
        self.i(dp(DpOp::Sbc, R5, R5, Rg(R3), false));
        self.i(dp(DpOp::Orr, R0, R0, Imm(1), false));
        self.a.bind(next);
        self.i(dp(DpOp::Sub, R6, R6, Imm(1), true));
        self.a.b(Cond::Ne, lp);
        self.movr(R2, R4);
        self.movr(R3, R5);
        self.i(Inst::Pop {
            regs: regs(&[R4, R5, R6, Reg::PC]),
        });

        // divmod64s: truncating; the quotient takes sign(n) ^ sign(d), the
        // remainder sign(n). MIN / -1 wraps to MIN (callers trap first in
        // trap mode).
        self.a.bind(divs);
        let (qpos, rpos) = (self.a.label(), self.a.label());
        self.i(Inst::Push {
            regs: regs(&[R4, R6, r7, lr]),
        });
        self.i(dp(DpOp::Eor, r7, R1, Rg(R3), false));
        self.movr(R6, R1);
        self.abs64(R0, R1);
        self.abs64(R2, R3);
        self.call(divu);
        cmp0(self, r7);
        self.a.b(Cond::Pl, qpos);
        self.neg64(R0, R1);
        self.a.bind(qpos);
        cmp0(self, R6);
        self.a.b(Cond::Pl, rpos);
        self.neg64(R2, R3);
        self.a.bind(rpos);
        self.i(Inst::Pop {
            regs: regs(&[R4, R6, r7, Reg::PC]),
        });
    }

    /// Branch to `out` unless `addr` lies in the interpreter's GPIO window. Clobbers r1, r2.
    fn in_gpio(&mut self, addr: Reg, out: Label) {
        self.mov(R1, !0xFFF);
        self.i(dp(DpOp::And, R2, addr, Operand::Reg(R1), false));
        self.mov(R1, SIM_GPIO);
        self.i(Inst::Cmp {
            rn: R2,
            op2: Operand::Reg(R1),
        });
        self.a.b(Cond::Ne, out);
    }

    /// ICSR.PENDSTCLR: drop a SysTick that fired again before the timer stopped. Clobbers r2, r3.
    fn clear_systick_pending(&mut self) {
        self.mov(R2, ICSR);
        self.mov(R3, 1 << 25);
        self.i(mem(MemOp::Str, R3, R2, 0));
    }

    /// r1 = GPIO_SHADOW, r2 = byte offset of `addr` in the window.
    fn shadow(&mut self, addr: Reg) {
        self.mov(R1, 0xFFF);
        self.i(dp(DpOp::And, R2, addr, Operand::Reg(R1), false));
        self.mov(R1, GPIO_SHADOW);
    }

    /// Load or store `rt` at `[r1, r2]` with the access size in `size` (1, 2 or 4).
    fn sized(&mut self, size: Reg, rt: Reg, load: bool) {
        let (two, four, done) = (self.a.label(), self.a.label(), self.a.label());
        let at = |e: &mut Self, op| {
            e.i(Inst::Mem {
                op,
                rt,
                addr: Addr::Reg {
                    rn: R1,
                    rm: R2,
                    shift: 0,
                },
            })
        };
        let ops = if load {
            [MemOp::Ldrb, MemOp::Ldrh, MemOp::Ldr]
        } else {
            [MemOp::Strb, MemOp::Strh, MemOp::Str]
        };
        self.i(Inst::Cmp {
            rn: size,
            op2: Operand::Imm(1),
        });
        self.a.b(Cond::Ne, two);
        at(self, ops[0]);
        self.a.b(Cond::Al, done);
        self.a.bind(two);
        self.i(Inst::Cmp {
            rn: size,
            op2: Operand::Imm(2),
        });
        self.a.b(Cond::Ne, four);
        at(self, ops[1]);
        self.a.b(Cond::Al, done);
        self.a.bind(four);
        at(self, ops[2]);
        self.a.bind(done);
    }

    /// NVIC: set the bit for IRQ `irq` in the register at `base`. Clobbers r2, r3.
    fn nvic(&mut self, base: u32, irq: Reg) {
        self.mov(R3, 1);
        self.i(Inst::Shift {
            op: ShiftOp::Lsl,
            rd: R3,
            rn: R3,
            rm: irq,
            s: false,
        });
        self.mov(R2, base);
        self.i(mem(MemOp::Str, R3, R2, 0));
    }
    fn pend(&mut self, irq: Reg) {
        self.nvic(NVIC_ISPR, irq);
    }
    fn enable(&mut self, irq: Reg) {
        self.nvic(NVIC_ISER, irq);
    }

    fn emit_reset(&mut self, entry: &Func, data_len: u32, data_at: u32) -> R<()> {
        let reset = self.rt.reset;
        self.a.bind(reset);
        // The stack guard (module docs): region 0 below RAM, then the MPU on.
        self.mov(R0, MPU_CTRL);
        self.mov(R1, GUARD_RBAR);
        self.i(mem(MemOp::Str, R1, R0, 8)); // RBAR (selects region 0)
        self.i(dp(DpOp::Add, R1, R1, Operand::Imm(GUARD_RASR_DELTA), true));
        self.i(mem(MemOp::Str, R1, R0, 12)); // RASR
        self.mov(R1, MPU_ON);
        self.i(mem(MemOp::Str, R1, R0, 0)); // CTRL
        self.i(Inst::Dsb);
        self.i(Inst::Isb);
        self.mov(R0, DATA_BASE);
        self.mov(R1, data_at);
        self.mov(R2, data_len);
        let copy = self.rt.copy;
        self.call(copy);
        self.mov(R1, UART0);
        self.mov(R0, 16);
        self.i(mem(MemOp::Str, R0, R1, 0x10)); // BAUDDIV
        self.mov(R0, 1);
        self.i(mem(MemOp::Str, R0, R1, 8)); // CTRL: TX enable
        let f = self.fns[entry.name.as_str()];
        self.call(f);
        let w = words(&entry.ret).map_err(|m| cg(entry.line, &entry.name, m))?;
        self.raw(R0, &entry.ret);
        self.movr(R4, R0);
        self.movr(R5, R1);
        self.puts(if w == 0 { "ret" } else { "ret " });
        let puthex = self.rt.puthex;
        if w == 2 {
            self.movr(R0, R5);
            self.call(puthex);
        }
        if w > 0 {
            self.movr(R0, R4);
            self.call(puthex);
        }
        self.puts("\n");
        self.mov(R1, EXIT_OK);
        let exit = self.rt.exit;
        self.a.b(Cond::Al, exit);
        self.a.pool();
        Ok(())
    }

    // ------------------------------------------------------------ functions

    fn func(&mut self, f: &'m Func) -> R<()> {
        let mut fx = frame(self.m, &self.structs, f, &mut self.a)?;
        let label = self.fns[f.name.as_str()];
        self.a.bind(label);
        self.i(Inst::Push {
            regs: regs(&[R4, Reg::LR]),
        });
        self.sp_adjust(DpOp::Sub, fx.frame);
        // Incoming arguments into their slots.
        let tys: Vec<Ty> = f.params.iter().map(|p| p.1.clone()).collect();
        let (locs, _) = aapcs(&tys).map_err(|m| fx.err(m))?;
        for ((name, t), loc) in f.params.iter().zip(locs) {
            let w = words(t).map_err(|m| fx.err(m))?;
            match loc {
                Ok(r) => self.st(&fx, name, Reg(r))?,
                Err(o) => {
                    for k in 0..w {
                        self.sp_mem(MemOp::Ldr, R0, fx.frame + 8 + o + 4 * k);
                        self.sp_mem(MemOp::Str, R0, fx.slot(name)?.0 + 4 * k);
                    }
                }
            }
        }
        for (b, bl) in f.blocks.iter().enumerate() {
            let l = fx.blocks[bl.label.as_str()];
            self.a.bind(l);
            for (k, inst) in bl.insts.iter().enumerate() {
                fx.line = inst.line;
                self.inst(&fx, inst, fx.depth[b][k])?;
            }
            fx.line = bl.term_line;
            self.term(&fx, &bl.term)?;
            self.a.pool();
        }
        self.a.bind(fx.ret);
        self.sp_adjust(DpOp::Add, fx.frame);
        self.i(Inst::Pop {
            regs: regs(&[R4, Reg::PC]),
        });
        self.a.bind(fx.trap);
        self.i(Inst::Udf(0));
        self.a.pool();
        Ok(())
    }

    fn sp_adjust(&mut self, op: DpOp, n: u32) {
        if n == 0 {
            return;
        }
        if n < 4096 {
            self.i(dp(op, SP, SP, Operand::Imm(n), false));
        } else {
            self.mov(R12, n);
            self.i(dp(op, SP, SP, Operand::Reg(R12), false));
        }
    }

    /// Copy `args` into the parameters of block `to`, then jump there.
    fn jump(&mut self, fx: &F, to: &str, args: &[String]) -> R<()> {
        let bl =
            fx.f.blocks
                .iter()
                .find(|b| b.label == to)
                .ok_or_else(|| fx.err(format!("unknown block `^{to}`")))?;
        if bl.params.len() != args.len() {
            return Err(fx.err(format!("`^{to}` takes {} argument(s)", bl.params.len())));
        }
        // Parallel copy through the scratch area: a block may pass its own parameters.
        for (k, a) in args.iter().enumerate() {
            let w = words(&self.ld(fx, a, R0)?).map_err(|m| fx.err(m))?;
            for j in 0..w {
                self.sp_mem(MemOp::Str, Reg(j as u8), fx.tmp + 8 * k as u32 + 4 * j);
            }
        }
        for (k, (p, _)) in bl.params.iter().enumerate() {
            let w = words(&fx.ty(p)?).map_err(|m| fx.err(m))?;
            for j in 0..w {
                self.sp_mem(MemOp::Ldr, Reg(j as u8), fx.tmp + 8 * k as u32 + 4 * j);
            }
            self.st(fx, p, R0)?;
        }
        self.a.b(Cond::Al, fx.blocks[to]);
        Ok(())
    }

    fn term(&mut self, fx: &F, t: &Term) -> R<()> {
        match t {
            Term::Br(l, a) => self.jump(fx, l, a)?,
            Term::CondBr(c, (tl, ta), (el, ea)) => {
                let other = self.a.label();
                self.ld(fx, c, R0)?;
                self.i(Inst::Cmp {
                    rn: R0,
                    op2: Operand::Imm(0),
                });
                self.a.b(Cond::Eq, other);
                self.jump(fx, tl, ta)?;
                self.a.bind(other);
                self.jump(fx, el, ea)?;
            }
            Term::Switch(v, (dl, da), cases) => {
                let t = fx.ty(v)?;
                for (k, (l, a)) in cases {
                    let next = self.a.label();
                    let (lo, hi_) = lit_words(&t, &Lit::Int(*k)).map_err(|m| fx.err(m))?;
                    self.ld(fx, v, R0)?;
                    self.mov(R2, lo);
                    self.i(Inst::Cmp {
                        rn: R0,
                        op2: Operand::Reg(R2),
                    });
                    self.a.b(Cond::Ne, next);
                    if words(&t) == Ok(2) {
                        self.mov(R2, hi_);
                        self.i(Inst::Cmp {
                            rn: R1,
                            op2: Operand::Reg(R2),
                        });
                        self.a.b(Cond::Ne, next);
                    }
                    self.jump(fx, l, a)?;
                    self.a.bind(next);
                }
                self.jump(fx, dl, da)?;
            }
            Term::Ret(v) => {
                if let Some(v) = v {
                    self.ld(fx, v, R0)?;
                }
                self.a.b(Cond::Al, fx.ret);
            }
            Term::Trap(_) => self.a.b(Cond::Al, fx.trap),
        }
        Ok(())
    }

    /// Marshal `args` for a call with parameter types `tys` (AAPCS) and branch to `l`.
    fn call_with(&mut self, fx: &F, l: Label, tys: &[Ty], args: &[String]) -> R<()> {
        if tys.len() != args.len() {
            return Err(fx.err(format!(
                "call takes {} argument(s), got {}",
                tys.len(),
                args.len()
            )));
        }
        let (locs, _) = aapcs(tys).map_err(|m| fx.err(m))?;
        for (a, loc) in args.iter().zip(&locs) {
            if let Err(o) = loc {
                let w = words(&self.ld(fx, a, R0)?).map_err(|m| fx.err(m))?;
                for k in 0..w {
                    self.sp_mem(MemOp::Str, Reg(k as u8), o + 4 * k);
                }
            }
        }
        for (a, loc) in args.iter().zip(&locs) {
            if let Ok(r) = loc {
                self.ld(fx, a, Reg(*r))?;
            }
        }
        self.call(l);
        Ok(())
    }

    fn inst(&mut self, fx: &F, inst: &onuri_interp::ir::Inst, depth: u32) -> R<()> {
        use Operand::{Imm, Reg as Rg};
        let dest = inst.dest.as_deref();
        let store = |e: &mut Self, r: Reg| match dest {
            Some(d) => e.st(fx, d, r),
            None => Ok(()),
        };
        match &inst.op {
            Op::Const(t, l) => {
                let (lo, hi_) = lit_words(t, l).map_err(|m| fx.err(m))?;
                self.mov(R0, lo);
                self.mov(R1, hi_);
                store(self, R0)?;
            }
            Op::Bin(op, ovf, a, b) => {
                self.bin(fx, *op, *ovf, a, b)?;
                store(self, R0)?;
            }
            Op::Not(a) => {
                let t = self.ld(fx, a, R0)?;
                if t == Ty::Bool {
                    self.i(dp(DpOp::Eor, R0, R0, Imm(1), false));
                } else {
                    for r in [R0, R1].iter().take(words(&t).unwrap_or(1) as usize) {
                        self.i(Inst::Mvn {
                            rd: *r,
                            op2: Rg(*r),
                            s: false,
                        });
                    }
                    self.norm(R0, &t);
                }
                store(self, R0)?;
            }
            Op::Cmp(c, a, b) => {
                let t = self.ld(fx, a, R0)?;
                self.ld(fx, b, R2)?;
                let (signed, bits) = int(&t);
                let cond = |lt: bool| match (lt, signed) {
                    (true, true) => Cond::Lt,
                    (true, false) => Cond::Lo,
                    (false, true) => Cond::Ge,
                    (false, false) => Cond::Hs,
                };
                let cc = if bits == 64 {
                    match c {
                        CmpOp::Eq | CmpOp::Ne => {
                            self.i(dp(DpOp::Eor, R0, R0, Rg(R2), false));
                            self.i(dp(DpOp::Eor, R1, R1, Rg(R3), false));
                            self.i(dp(DpOp::Orr, R0, R0, Rg(R1), true));
                            if *c == CmpOp::Eq { Cond::Eq } else { Cond::Ne }
                        }
                        CmpOp::Lt | CmpOp::Ge => {
                            self.i(Inst::Cmp {
                                rn: R0,
                                op2: Rg(R2),
                            });
                            self.i(dp(DpOp::Sbc, R12, R1, Rg(R3), true));
                            cond(*c == CmpOp::Lt)
                        }
                        CmpOp::Gt | CmpOp::Le => {
                            self.i(Inst::Cmp {
                                rn: R2,
                                op2: Rg(R0),
                            });
                            self.i(dp(DpOp::Sbc, R12, R3, Rg(R1), true));
                            cond(*c == CmpOp::Gt)
                        }
                    }
                } else {
                    self.i(Inst::Cmp {
                        rn: R0,
                        op2: Rg(R2),
                    });
                    match (c, signed) {
                        (CmpOp::Eq, _) => Cond::Eq,
                        (CmpOp::Ne, _) => Cond::Ne,
                        (CmpOp::Lt, _) => cond(true),
                        (CmpOp::Ge, _) => cond(false),
                        (CmpOp::Gt, true) => Cond::Gt,
                        (CmpOp::Gt, false) => Cond::Hi,
                        (CmpOp::Le, true) => Cond::Le,
                        (CmpOp::Le, false) => Cond::Ls,
                    }
                };
                self.set_bool(cc);
                store(self, R0)?;
            }
            Op::Zext(t, a) | Op::Sext(t, a) | Op::Trunc(t, a) => {
                let Ty::Int { .. } = t else {
                    return Err(fx.err("conversion target must be an integer type"));
                };
                let s = self.ld(fx, a, R0)?;
                let (ssigned, sbits) = int(&s);
                if sbits < 64 {
                    if matches!(inst.op, Op::Sext(..)) && ssigned {
                        self.mov(R12, 31);
                        self.i(Inst::Shift {
                            op: ShiftOp::Asr,
                            rd: R1,
                            rn: R0,
                            rm: R12,
                            s: false,
                        });
                    } else {
                        if !matches!(inst.op, Op::Sext(..)) {
                            self.raw(R0, &s);
                        }
                        self.mov(R1, 0);
                    }
                }
                self.norm(R0, t);
                store(self, R0)?;
            }
            Op::IntToPtr(a, t) => {
                // Every integer address is a device address in an executable (spec/ir-v0.md
                // section 3), and a plain access to one is the interpreter's E7 error. A
                // non-volatile pointer from `inttoptr` has no use but such an access (also
                // after `field.addr`/`elem.addr`, a call or a store to memory), and those
                // flows are not tracked, so the conversion itself is refused (#207). This
                // closes the direct route only: an out-of-bounds `elem.addr` or `copy.bytes`
                // that the verifier accepts can still read a stored volatile pointer back as
                // a plain one (#259).
                if !matches!(t, Ty::Ptr { volatile: true, .. }) {
                    return Err(fx.err(format!(
                        "inttoptr to {}: this target supports only a volatile pointer (a device register, `Volatile<T>::at`); a plain access through an integer address is E7, use volatile.load/store",
                        onuri_interp::ir::print::ty(t)
                    )));
                }
                self.ld(fx, a, R0)?;
                store(self, R0)?;
            }
            Op::GlobalAddr(g) => {
                let addr = *self
                    .globals
                    .get(g.as_str())
                    .ok_or_else(|| fx.err(format!("unknown global `{g}`")))?;
                self.mov(R0, addr);
                store(self, R0)?;
            }
            Op::StackAlloc(_) => {
                let d = dest.ok_or_else(|| fx.err("stack.alloc needs a result"))?;
                self.add_imm(R0, SP, fx.allocs[d]);
                store(self, R0)?;
            }
            Op::ElemAddr(p, i) => {
                let pt = self.ld(fx, p, R0)?;
                // The slot holds the index normalized (sign-extended if signed, zero-extended
                // if unsigned), as the elem.addr rule needs; a 64-bit index uses its low word.
                self.ld(fx, i, R1)?;
                let elem = match pointee(&pt) {
                    Some(Ty::Array(e, _)) => e,
                    Some(t) => t,
                    None => return Err(fx.err("elem.addr needs a pointer")),
                };
                self.mov(R2, size(elem));
                self.i(Inst::Mul {
                    rd: R1,
                    rn: R1,
                    rm: R2,
                    s: false,
                });
                self.i(dp(DpOp::Add, R0, R0, Rg(R1), false));
                store(self, R0)?;
            }
            Op::FieldAddr(p, k) => {
                let pt = self.ld(fx, p, R0)?;
                let Some(Ty::Struct(n, fs)) = pointee(&pt) else {
                    return Err(fx.err("field.addr needs a pointer to a struct"));
                };
                let off = *field_offsets(self.structs.fields(n, fs))
                    .get(*k as usize)
                    .ok_or_else(|| fx.err(format!("no field {k}")))?;
                self.add_imm(R0, R0, off);
                store(self, R0)?;
            }
            Op::CopyBytes(d, s, n) => {
                let pt = self.ld(fx, d, R0)?;
                let t = pointee(&pt).ok_or_else(|| fx.err("copy.bytes needs a pointer"))?;
                self.ld(fx, s, R1)?;
                if let Some(leaf) = leaf_size(t) {
                    self.ld(fx, n, R2)?;
                    self.mov(R3, leaf);
                    self.i(Inst::Mul {
                        rd: R2,
                        rn: R2,
                        rm: R3,
                        s: false,
                    });
                } else {
                    // Mixed scalar sizes (a struct or enum value): the count
                    // is a constant, so copy the bytes up to the end of its
                    // last scalar, padding included.
                    let k = const_of(fx.f, n).ok_or_else(|| {
                        fx.err("copy.bytes of mixed-size elements needs a constant count")
                    })?;
                    let bytes =
                        slot_span(t, k).ok_or_else(|| fx.err("copy.bytes count out of range"))?;
                    self.mov(R2, bytes);
                }
                let copy = self.rt.copy;
                self.call(copy);
            }
            Op::Load(p) => {
                let pt = self.ld(fx, p, R0)?;
                let t = pointee(&pt).ok_or_else(|| fx.err("load needs a pointer"))?;
                self.load(fx, t, R0, R0)?;
                store(self, R0)?;
            }
            Op::Store(p, v) => {
                self.ld(fx, p, R0)?;
                let t = self.ld(fx, v, R1)?;
                self.store(fx, &t, R1, R0)?;
            }
            Op::VolatileLoad(p) => {
                let pt = self.ld(fx, p, R0)?;
                let t = self.volatile_ty(fx, &pt)?;
                if self.o.trace {
                    self.mov(R1, size(&t));
                    let l = self.rt.mmio_ld;
                    self.call(l);
                    self.raw(R0, &t);
                    self.norm(R0, &t);
                } else {
                    self.load(fx, &t, R0, R0)?;
                }
                store(self, R0)?;
            }
            Op::VolatileStore(p, v) => {
                let pt = self.ld(fx, p, R0)?;
                let t = self.volatile_ty(fx, &pt)?;
                let vt = self.ld(fx, v, R1)?;
                if self.o.trace {
                    self.raw(R1, &vt);
                    self.mov(R2, size(&t));
                    let l = self.rt.mmio_st;
                    self.call(l);
                } else {
                    self.store(fx, &t, R1, R0)?;
                }
            }
            Op::AtomicLoad(p) => {
                let pt = self.ld(fx, p, R0)?;
                let t = self.atomic_ty(fx, &pt)?;
                self.i(Inst::Dmb);
                self.load(fx, &t, R0, R0)?;
                self.i(Inst::Dmb);
                store(self, R0)?;
            }
            Op::AtomicStore(p, v) => {
                let pt = self.ld(fx, p, R0)?;
                let t = self.atomic_ty(fx, &pt)?;
                self.ld(fx, v, R1)?;
                self.i(Inst::Dmb);
                self.store(fx, &t, R1, R0)?;
                self.i(Inst::Dmb);
            }
            Op::AtomicAdd { ptr, val, .. } => {
                let pt = self.ld(fx, ptr, R0)?;
                let t = self.atomic_ty(fx, &pt)?;
                if !atomic_rmw_supported(&t) {
                    return Err(fx.err(format!(
                        "atomic.rmw add on {t:?} is not supported yet (32-bit integers only)"
                    )));
                }
                self.ld(fx, val, R1)?;
                let retry = self.a.label();
                self.i(Inst::Dmb);
                self.a.bind(retry);
                self.i(Inst::Ldrex {
                    rt: R2,
                    rn: R0,
                    offset: 0,
                });
                self.i(dp(DpOp::Add, R3, R2, Rg(R1), false));
                self.i(Inst::Strex {
                    rd: R12,
                    rt: R3,
                    rn: R0,
                    offset: 0,
                });
                self.i(Inst::Cmp {
                    rn: R12,
                    op2: Imm(0),
                });
                self.a.b(Cond::Ne, retry);
                self.i(Inst::Dmb);
                store(self, R2)?;
            }
            Op::CriticalEnter => {
                self.i(Inst::MrsPrimask { rd: R0 });
                self.sp_mem(MemOp::Str, R0, fx.crit + 4 * depth);
                self.i(Inst::Cpsid);
            }
            Op::CriticalExit => {
                let d = depth
                    .checked_sub(1)
                    .ok_or_else(|| fx.err("critical.exit without critical.enter"))?;
                self.sp_mem(MemOp::Ldr, R0, fx.crit + 4 * d);
                self.i(Inst::MsrPrimask { rn: R0 });
            }
            Op::Call(name, args) => {
                let f = self
                    .m
                    .func(name)
                    .ok_or_else(|| fx.err(format!("unknown function `{name}`")))?;
                let tys: Vec<Ty> = f.params.iter().map(|p| p.1.clone()).collect();
                let l = self.fns[f.name.as_str()];
                self.call_with(fx, l, &tys, args)?;
                store(self, R0)?;
            }
            Op::CallExtern(name, args) => {
                let e = self
                    .m
                    .ext(name)
                    .ok_or_else(|| fx.err(format!("unknown extern `{name}`")))?;
                let n = self.o.input.len() as u32;
                let l = match name.trim_start_matches('@') {
                    "input_len" => {
                        self.mov(R0, n);
                        return store(self, R0);
                    }
                    "input" => {
                        let [a] = args.as_slice() else {
                            return Err(fx.err("input takes one argument"));
                        };
                        self.ld(fx, a, R0)?;
                        self.mov(R1, n);
                        self.i(Inst::Cmp {
                            rn: R0,
                            op2: Rg(R1),
                        });
                        self.a.b(Cond::Hs, fx.trap);
                        self.mov(R1, self.input_at);
                        self.i(Inst::Mem {
                            op: MemOp::Ldr,
                            rt: R0,
                            addr: Addr::Reg {
                                rn: R1,
                                rm: R0,
                                shift: 2,
                            },
                        });
                        return store(self, R0);
                    }
                    "output" => {
                        let [a] = args.as_slice() else {
                            return Err(fx.err("output takes one argument"));
                        };
                        self.puts("O ");
                        self.ld(fx, a, R0)?;
                        let l = self.rt.puthex;
                        self.call(l);
                        self.puts("\n");
                        return Ok(());
                    }
                    "timer_start" => self.rt.timer_start,
                    "wfi" => self.rt.wfi,
                    "uart_start" => self.rt.uart_start,
                    n => {
                        return Err(fx.err(format!(
                            "extern `{n}` has no implementation on mps2-an385 (host.embedded provides timer_start, wfi, uart_start; the test host input_len, input, output)"
                        )));
                    }
                };
                self.call_with(fx, l, &e.params, args)?;
                store(self, R0)?;
            }
            Op::BoundsCheck(i, n) => {
                let it = self.ld(fx, i, R0)?;
                let nt = self.ld(fx, n, R2)?;
                for (r, t) in [(R0, &it), (R2, &nt)] {
                    if int(t).1 < 64 {
                        self.raw(r, t);
                        self.mov(hi(r), 0);
                    }
                }
                self.i(Inst::Cmp {
                    rn: R0,
                    op2: Rg(R2),
                });
                self.i(dp(DpOp::Sbc, R12, R1, Rg(R3), true));
                self.a.b(Cond::Hs, fx.trap);
            }
            Op::HeapAlloc(_) | Op::HeapAllocN(..) | Op::HeapTryAllocN(..) | Op::HeapFree(_) => {
                return Err(fx.err(
                    "heap.alloc/heap.free are not supported: embedded targets are no_heap (E1)",
                ));
            }
            Op::FBin(..) | Op::FNeg(_) | Op::FCvt(..) => {
                return Err(fx.err(
                    "f32/f64 are not supported: the Cortex-M3 has no FPU and cg-thumb has no soft-float yet",
                ));
            }
            Op::GpuLocalId(_) | Op::GpuWorkgroupId(_) | Op::GpuBarrier | Op::GpuSharedAlloc(_) => {
                return Err(fx.err("GPU instructions have no meaning on Cortex-M"));
            }
            Op::FuncAddr(_) | Op::CallIndirect(..) | Op::FnPtrNull(_) | Op::FnPtrIsNull(_) => {
                return Err(fx.err("function pointers are not supported by the Thumb backend"));
            }
        }
        Ok(())
    }

    fn volatile_ty(&self, fx: &F, pt: &Ty) -> R<Ty> {
        match pointee(pt) {
            Some(t) if volatile_supported(t) => Ok(t.clone()),
            t => Err(fx.err(format!(
                "volatile access to {t:?} is not supported (8 to 32-bit integers only)"
            ))),
        }
    }

    fn atomic_ty(&self, fx: &F, pt: &Ty) -> R<Ty> {
        match pointee(pt) {
            Some(t) if atomic_supported(t) => Ok(t.clone()),
            t => Err(fx.err(format!(
                "atomic access to {t:?} is not supported (up to 32 bits)"
            ))),
        }
    }

    fn bin(&mut self, fx: &F, op: BinOp, ovf: Option<Overflow>, a: &str, b: &str) -> R<()> {
        use Operand::{Imm, Reg as Rg};
        let t = self.ld(fx, a, R0)?;
        self.ld(fx, b, R2)?;
        let (signed, bits) = int(&t);
        let trap = ovf == Some(Overflow::Trap);
        if bits == 64 {
            let pair = |e: &mut Self, lo: DpOp, hi_: DpOp, s: bool| {
                e.i(dp(lo, R0, R0, Rg(R2), s));
                e.i(dp(hi_, R1, R1, Rg(R3), s));
            };
            match op {
                BinOp::Add | BinOp::Sub => {
                    let (lo, h) = if op == BinOp::Add {
                        (DpOp::Add, DpOp::Adc)
                    } else {
                        (DpOp::Sub, DpOp::Sbc)
                    };
                    self.i(dp(lo, R0, R0, Rg(R2), true));
                    self.i(dp(h, R1, R1, Rg(R3), trap));
                    if trap {
                        self.a.b(ovf_cond(op, signed), fx.trap);
                    }
                }
                BinOp::And => pair(self, DpOp::And, DpOp::And, false),
                BinOp::Or => pair(self, DpOp::Orr, DpOp::Orr, false),
                BinOp::Xor => pair(self, DpOp::Eor, DpOp::Eor, false),
                BinOp::Mul if !trap => {
                    let mul = |rd, rn, rm| Inst::Mul {
                        rd,
                        rn,
                        rm,
                        s: false,
                    };
                    self.i(mul(R1, R1, R2));
                    self.i(mul(R3, R0, R3));
                    self.i(dp(DpOp::Add, R1, R1, Rg(R3), false));
                    self.i(Inst::Umull {
                        rdlo: R0,
                        rdhi: R3,
                        rn: R0,
                        rm: R2,
                    });
                    self.i(dp(DpOp::Add, R1, R1, Rg(R3), false));
                }
                BinOp::Mul => {
                    let l = if signed {
                        self.rt.mul64s
                    } else {
                        self.rt.mul64u
                    };
                    self.call(l);
                }
                BinOp::Div | BinOp::Rem => {
                    self.i(dp(DpOp::Orr, R12, R2, Rg(R3), true));
                    self.a.b(Cond::Eq, fx.trap);
                    if op == BinOp::Div && signed && trap {
                        // MIN / -1 is the only overflow.
                        let ok = self.a.label();
                        self.i(dp(DpOp::And, R12, R2, Rg(R3), false));
                        self.i(Inst::Cmp {
                            rn: R12,
                            op2: Imm(u32::MAX),
                        });
                        self.a.b(Cond::Ne, ok);
                        self.i(Inst::Cmp {
                            rn: R0,
                            op2: Imm(0),
                        });
                        self.a.b(Cond::Ne, ok);
                        self.i(Inst::Cmp {
                            rn: R1,
                            op2: Imm(0x8000_0000),
                        });
                        self.a.b(Cond::Eq, fx.trap);
                        self.a.bind(ok);
                    }
                    let l = if signed {
                        self.rt.divmod64s
                    } else {
                        self.rt.divmod64u
                    };
                    self.call(l);
                    if op == BinOp::Rem {
                        self.movr(R0, R2);
                        self.movr(R1, R3);
                    }
                }
                BinOp::Shl | BinOp::Shr => {
                    // Amounts of 64 and up (or negative) trap.
                    self.i(Inst::Cmp {
                        rn: R3,
                        op2: Imm(0),
                    });
                    self.a.b(Cond::Ne, fx.trap);
                    self.i(Inst::Cmp {
                        rn: R2,
                        op2: Imm(64),
                    });
                    self.a.b(Cond::Hs, fx.trap);
                    let sh = |e: &mut Self, op, rd, rn, rm| {
                        e.i(Inst::Shift {
                            op,
                            rd,
                            rn,
                            rm,
                            s: false,
                        })
                    };
                    let (small, done) = (self.a.label(), self.a.label());
                    // r12 = n - 32, r3 = 32 - n. Register shifts by 32 give 0.
                    self.i(dp(DpOp::Sub, R12, R2, Imm(32), true));
                    self.a.b(Cond::Mi, small);
                    if op == BinOp::Shl {
                        sh(self, ShiftOp::Lsl, R1, R0, R12);
                        self.mov(R0, 0);
                    } else if signed {
                        sh(self, ShiftOp::Asr, R0, R1, R12);
                        self.mov(R3, 31);
                        sh(self, ShiftOp::Asr, R1, R1, R3);
                    } else {
                        sh(self, ShiftOp::Lsr, R0, R1, R12);
                        self.mov(R1, 0);
                    }
                    self.a.b(Cond::Al, done);
                    self.a.bind(small);
                    self.i(dp(DpOp::Rsb, R3, R2, Imm(32), false));
                    if op == BinOp::Shl {
                        sh(self, ShiftOp::Lsl, R1, R1, R2);
                        sh(self, ShiftOp::Lsr, R3, R0, R3);
                        self.i(dp(DpOp::Orr, R1, R1, Rg(R3), false));
                        sh(self, ShiftOp::Lsl, R0, R0, R2);
                    } else {
                        sh(self, ShiftOp::Lsr, R0, R0, R2);
                        sh(self, ShiftOp::Lsl, R3, R1, R3);
                        self.i(dp(DpOp::Orr, R0, R0, Rg(R3), false));
                        let o = if signed { ShiftOp::Asr } else { ShiftOp::Lsr };
                        sh(self, o, R1, R1, R2);
                    }
                    self.a.bind(done);
                }
            }
            return Ok(());
        }
        // 32 bits and narrower: a in r0, b in r2.
        match op {
            BinOp::Add | BinOp::Sub => {
                let o = if op == BinOp::Add {
                    DpOp::Add
                } else {
                    DpOp::Sub
                };
                self.i(dp(o, R0, R0, Rg(R2), trap && bits == 32));
                if trap && bits == 32 {
                    self.a.b(ovf_cond(op, signed), fx.trap);
                } else if trap {
                    self.fits(fx, &t);
                }
            }
            BinOp::Mul if trap && bits == 32 => {
                let (rdlo, rdhi) = (R0, R1);
                if signed {
                    self.i(Inst::Smull {
                        rdlo,
                        rdhi,
                        rn: R0,
                        rm: R2,
                    });
                    self.mov(R12, 31);
                    self.i(Inst::Shift {
                        op: ShiftOp::Asr,
                        rd: R3,
                        rn: R0,
                        rm: R12,
                        s: false,
                    });
                    self.i(Inst::Cmp {
                        rn: R1,
                        op2: Rg(R3),
                    });
                } else {
                    self.i(Inst::Umull {
                        rdlo,
                        rdhi,
                        rn: R0,
                        rm: R2,
                    });
                    self.i(Inst::Cmp {
                        rn: R1,
                        op2: Imm(0),
                    });
                }
                self.a.b(Cond::Ne, fx.trap);
            }
            BinOp::Mul => {
                self.i(Inst::Mul {
                    rd: R0,
                    rn: R0,
                    rm: R2,
                    s: false,
                });
                if trap {
                    self.fits(fx, &t);
                }
            }
            BinOp::Div | BinOp::Rem => {
                self.i(Inst::Cmp {
                    rn: R2,
                    op2: Imm(0),
                });
                self.a.b(Cond::Eq, fx.trap);
                self.movr(R3, R0);
                let (rd, rn, rm) = (R0, R0, R2);
                self.i(if signed {
                    Inst::Sdiv { rd, rn, rm }
                } else {
                    Inst::Udiv { rd, rn, rm }
                });
                if op == BinOp::Div && signed && trap && bits == 32 {
                    // MIN / -1 is the only overflow; SDIV gives MIN for it.
                    let ok = self.a.label();
                    self.i(Inst::Cmp {
                        rn: R2,
                        op2: Imm(u32::MAX),
                    });
                    self.a.b(Cond::Ne, ok);
                    self.i(Inst::Cmp {
                        rn: R3,
                        op2: Imm(0x8000_0000),
                    });
                    self.a.b(Cond::Eq, fx.trap);
                    self.a.bind(ok);
                }
                if op == BinOp::Rem {
                    self.i(Inst::Mul {
                        rd: R0,
                        rn: R0,
                        rm: R2,
                        s: false,
                    });
                    self.i(dp(DpOp::Sub, R0, R3, Rg(R0), false));
                } else if trap {
                    self.fits(fx, &t);
                }
            }
            BinOp::Shl | BinOp::Shr => {
                self.i(Inst::Cmp {
                    rn: R2,
                    op2: Imm(bits as u32),
                });
                self.a.b(Cond::Hs, fx.trap);
                let s = match (op, signed) {
                    (BinOp::Shl, _) => ShiftOp::Lsl,
                    (_, true) => ShiftOp::Asr,
                    _ => ShiftOp::Lsr,
                };
                self.i(Inst::Shift {
                    op: s,
                    rd: R0,
                    rn: R0,
                    rm: R2,
                    s: false,
                });
            }
            BinOp::And => self.i(dp(DpOp::And, R0, R0, Rg(R2), false)),
            BinOp::Or => self.i(dp(DpOp::Orr, R0, R0, Rg(R2), false)),
            BinOp::Xor => self.i(dp(DpOp::Eor, R0, R0, Rg(R2), false)),
        }
        // Wrapping results (and trap results already checked) back to normal form.
        self.norm(R0, &t);
        Ok(())
    }
}

fn ovf_cond(op: BinOp, signed: bool) -> Cond {
    match (signed, op) {
        (true, _) => Cond::Vs,
        (false, BinOp::Add) => Cond::Hs,
        _ => Cond::Lo,
    }
}

// ---------------------------------------------------------------- analysis

/// Type of every value in `f`.
fn value_types<'m>(
    m: &'m Module,
    structs: &onuri_interp::ir::Structs<'m>,
    f: &'m Func,
) -> R<HashMap<&'m str, Ty>> {
    let mut ty: HashMap<&str, Ty> = HashMap::new();
    for (n, t) in f
        .params
        .iter()
        .chain(f.blocks.iter().flat_map(|b| &b.params))
    {
        ty.insert(n, t.clone());
    }
    let unit = Ty::Unit;
    loop {
        let mut changed = false;
        for inst in f.blocks.iter().flat_map(|b| &b.insts) {
            let Some(d) = inst.dest.as_deref() else {
                continue;
            };
            if ty.contains_key(d) {
                continue;
            }
            let get = |v: &str| ty.get(v).cloned();
            let pt = |v: &str| get(v).and_then(|t| pointee(&t).cloned());
            let t = match &inst.op {
                Op::Const(t, _) | Op::Zext(t, _) | Op::Sext(t, _) | Op::Trunc(t, _) => {
                    Some(t.clone())
                }
                Op::FCvt(t, _) | Op::IntToPtr(_, t) => Some(t.clone()),
                Op::Bin(_, _, a, _) | Op::Not(a) | Op::FBin(_, a, _) | Op::FNeg(a) => get(a),
                Op::Cmp(..) | Op::HeapTryAllocN(..) => Some(Ty::Bool),
                Op::ElemAddr(p, _) => get(p).and_then(|t| match t {
                    Ty::Ptr {
                        volatile,
                        pointee,
                        space,
                    } => Some(Ty::Ptr {
                        volatile,
                        pointee: match *pointee {
                            Ty::Array(e, _) => e,
                            t => Box::new(t),
                        },
                        space,
                    }),
                    _ => None,
                }),
                Op::FieldAddr(p, k) => match pt(p) {
                    Some(Ty::Struct(n, fs)) => structs
                        .fields(&n, &fs)
                        .get(*k as usize)
                        .cloned()
                        .map(ptr_to),
                    _ => None,
                },
                Op::GlobalAddr(g) => m
                    .globals
                    .iter()
                    .find(|x| &x.name == g)
                    .map(|x| ptr_to(x.ty.clone())),
                Op::StackAlloc(t)
                | Op::HeapAlloc(t)
                | Op::HeapAllocN(t, _)
                | Op::GpuSharedAlloc(t) => Some(ptr_to(t.clone())),
                Op::Load(p) | Op::VolatileLoad(p) | Op::AtomicLoad(p) => pt(p),
                Op::AtomicAdd { ptr, .. } => pt(ptr),
                Op::Call(n, _) => m.func(n).map(|f| f.ret.clone()),
                Op::CallExtern(n, _) => m.ext(n).map(|e| e.ret.clone()),
                Op::GpuLocalId(_) | Op::GpuWorkgroupId(_) => Some(Ty::Int {
                    signed: false,
                    bits: 32,
                }),
                _ => Some(unit.clone()),
            };
            if let Some(t) = t {
                ty.insert(d, t);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for inst in f.blocks.iter().flat_map(|b| &b.insts) {
        if let Some(d) = inst.dest.as_deref()
            && !ty.contains_key(d)
        {
            return Err(cg(
                inst.line,
                &f.name,
                format!("cannot find the type of `{d}`"),
            ));
        }
    }
    Ok(ty)
}

/// Critical-section depth before each instruction, `[block][inst]`, and the maximum.
fn critical_depths(f: &Func) -> R<(Vec<Vec<u32>>, u32)> {
    let mut at: Vec<Option<u32>> = vec![None; f.blocks.len()];
    let mut out = vec![Vec::new(); f.blocks.len()];
    let mut max = 0;
    let mut work = vec![0];
    if f.blocks.is_empty() {
        return Err(cg(f.line, &f.name, "function has no blocks"));
    }
    at[0] = Some(0);
    while let Some(b) = work.pop() {
        let bl = &f.blocks[b];
        let mut d = at[b].unwrap();
        out[b].clear();
        for i in &bl.insts {
            out[b].push(d);
            match i.op {
                Op::CriticalEnter => {
                    d += 1;
                    max = max.max(d);
                }
                Op::CriticalExit if d == 0 => {
                    return Err(cg(i.line, &f.name, "critical.exit without critical.enter"));
                }
                Op::CriticalExit => d -= 1,
                _ => {}
            }
        }
        let targets: Vec<&String> = match &bl.term {
            Term::Br(l, _) => vec![l],
            Term::CondBr(_, (a, _), (b, _)) => vec![a, b],
            Term::Switch(_, (d, _), cases) => std::iter::once(d)
                .chain(cases.iter().map(|c| &c.1.0))
                .collect(),
            _ => Vec::new(),
        };
        for l in targets {
            let t = f
                .blocks
                .iter()
                .position(|x| &x.label == l)
                .ok_or_else(|| cg(bl.term_line, &f.name, format!("unknown block `^{l}`")))?;
            match at[t] {
                None => {
                    at[t] = Some(d);
                    work.push(t);
                }
                Some(x) if x != d => {
                    return Err(cg(
                        bl.term_line,
                        &f.name,
                        "paths join at different critical-section depths",
                    ));
                }
                _ => {}
            }
        }
    }
    // Unreachable blocks never run, but they are still lowered: each starts at the depth its
    // own leading exits need (0 for a balanced section), so a `critical.exit` there always
    // has a saved PRIMASK slot, and its enters count towards the slots the frame reserves.
    for (b, bl) in f.blocks.iter().enumerate() {
        if at[b].is_some() {
            continue;
        }
        let (mut d, mut start) = (0i64, 0i64);
        for i in &bl.insts {
            match i.op {
                Op::CriticalEnter => d += 1,
                Op::CriticalExit => {
                    d -= 1;
                    start = start.max(-d);
                }
                _ => {}
            }
        }
        let mut d = start as u32;
        out[b].clear();
        for i in &bl.insts {
            out[b].push(d);
            match i.op {
                Op::CriticalEnter => {
                    d += 1;
                    max = max.max(d);
                }
                Op::CriticalExit => d -= 1,
                _ => {}
            }
        }
        max = max.max(start as u32);
    }
    Ok((out, max))
}

/// Frame layout, from SP up: outgoing stack arguments, value slots (8 bytes
/// each), block-argument scratch, saved PRIMASK per critical depth,
/// `stack.alloc` objects. Then the pushed r4 and LR, then incoming stack arguments.
fn frame<'m>(
    m: &'m Module,
    structs: &onuri_interp::ir::Structs<'m>,
    f: &'m Func,
    a: &mut Asm,
) -> R<F<'m>> {
    let err = |line: usize, msg: String| cg(line, &f.name, msg);
    let types = value_types(m, structs, f)?;
    let mut out = 0;
    for inst in f.blocks.iter().flat_map(|b| &b.insts) {
        let tys: Vec<Ty> = match &inst.op {
            Op::Call(n, _) => m
                .func(n)
                .map(|f| f.params.iter().map(|p| p.1.clone()).collect())
                .unwrap_or_default(),
            Op::CallExtern(n, _) => m.ext(n).map(|e| e.params.clone()).unwrap_or_default(),
            _ => continue,
        };
        out = out.max(aapcs(&tys).map_err(|e| err(inst.line, e))?.1);
    }
    let mut at = out;
    let mut slots = HashMap::new();
    let names = f
        .params
        .iter()
        .map(|p| (p.0.as_str(), f.line))
        .chain(f.blocks.iter().flat_map(|b| {
            b.params.iter().map(|p| (p.0.as_str(), f.line)).chain(
                b.insts
                    .iter()
                    .filter_map(|i| i.dest.as_deref().map(|d| (d, i.line))),
            )
        }));
    for (n, line) in names {
        if slots.contains_key(n) {
            continue;
        }
        let t = types[n].clone();
        words(&t).map_err(|e| err(line, format!("`{n}`: {e}")))?;
        slots.insert(n, (at, t));
        at += 8;
    }
    let tmp = at;
    at += 8 * f
        .blocks
        .iter()
        .map(|b| b.params.len() as u32)
        .max()
        .unwrap_or(0);
    let (depth, max) = critical_depths(f)?;
    let crit = at;
    at += 4 * max;
    let mut allocs = HashMap::new();
    for inst in f.blocks.iter().flat_map(|b| &b.insts) {
        if let (Op::StackAlloc(t), Some(d)) = (&inst.op, inst.dest.as_deref()) {
            no_float(t).map_err(|e| err(inst.line, e))?;
            at = at.next_multiple_of(align(t).max(4));
            allocs.insert(d, at);
            at = at
                .checked_add(size(t))
                .filter(|&end| end <= STACK_BYTES)
                .ok_or_else(|| {
                    err(
                        inst.line,
                        format!(
                            "`{d}`: a stack frame over {STACK_BYTES} bytes does not fit the stack"
                        ),
                    )
                })?;
        }
    }
    // The whole frame, value slots and the pushed r4/LR included, whether or
    // not the function has a `stack.alloc`.
    let frame = at.next_multiple_of(8);
    if frame + 8 > STACK_BYTES {
        return Err(err(
            f.line,
            format!(
                "a stack frame of {} bytes (with the 8-byte push) does not fit the stack ({STACK_BYTES} bytes)",
                frame + 8
            ),
        ));
    }
    let mut blocks = HashMap::new();
    for b in &f.blocks {
        if blocks.insert(b.label.as_str(), a.label()).is_some() {
            return Err(err(
                b.term_line,
                format!("block `^{}` defined twice", b.label),
            ));
        }
    }
    Ok(F {
        f,
        slots,
        blocks,
        allocs,
        frame,
        tmp,
        crit,
        depth,
        ret: a.label(),
        trap: a.label(),
        line: f.line,
    })
}

/// Write the initial value of a global of type `t` (every scalar = `l`) at `buf[at..]`.
fn fill(buf: &mut [u8], at: u32, t: &Ty, l: &Lit) -> Result<(), String> {
    fill_in(buf, at, t, l, false)
}

/// [`fill`] of a value inside a struct when `in_struct`: there `0` also makes every `bool`
/// leaf false, in nested structs and arrays too (the interpreter's and cg-x64's rule for a
/// global whose element is a struct; spec/ir-v0.md section 2).
fn fill_in(buf: &mut [u8], at: u32, t: &Ty, l: &Lit, in_struct: bool) -> Result<(), String> {
    match t {
        Ty::Array(e, n) => {
            (0..*n as u32).try_for_each(|k| fill_in(buf, at + k * size(e), e, l, in_struct))
        }
        Ty::Struct(_, fs) => fs
            .iter()
            .zip(field_offsets(fs))
            .try_for_each(|(f, o)| fill_in(buf, at + o, f, l, true)),
        Ty::Bool if in_struct && *l == Lit::Int(0) => fill_in(buf, at, t, &Lit::Bool(false), false),
        // A `()` field (a unit payload in a task's state) is zero-sized: no bytes.
        Ty::Unit => Ok(()),
        t => {
            let (lo, hi_) = lit_words(t, l)?;
            let bytes = (lo as u64 | (hi_ as u64) << 32).to_le_bytes();
            let n = size(t) as usize;
            buf[at as usize..at as usize + n].copy_from_slice(&bytes[..n]);
            Ok(())
        }
    }
}

// ---------------------------------------------------------------- entry point

/// Lower a whole module to a bare-metal image.
pub fn lower(m: &Module, o: &Options) -> R<Image> {
    lower_with(m, o, false).map(|(img, _)| img)
}

/// What the assembler and the ELF writer of [`lower_traced`] were given and what the
/// assembler made: the input of the Onuri pipeline (`selfhost/thumb2`) and the Rust
/// assembler's output.
pub struct AsmTrace {
    /// [`Asm::to_words`] just before [`Asm::finish`].
    pub words: Vec<u32>,
    /// [`elf::to_words`] of the [`elf::write_with_labels`] call that wraps the code into
    /// [`Image::elf`].
    pub elf_words: Vec<u32>,
    /// The finished code; the image holds it right after the vector table.
    pub code: crate::Code,
}

/// [`lower`], also returning the assembler's input and output (ADR-0010 3b).
pub fn lower_traced(m: &Module, o: &Options) -> R<(Image, AsmTrace)> {
    lower_with(m, o, true).map(|(img, t)| (img, t.expect("traced")))
}

/// IR symbols this backend's runtime names besides `entry`, handlers and exports: roots of
/// `ir::prune` (RFC-0012 §4.9 roots 5 and 6). The vector table names the interrupt handlers
/// (roots by their attribute) and the runtime routines (`reset`, `fault`, `systick`,
/// `uart_rx`, `wfi`, the 64-bit helpers; `front::modules::RESERVED_SYMBOLS`), which are
/// machine code, not IR; the reset handler calls only `entry`. So the list is empty; a routine
/// that calls or reads an IR item by name must add it here.
pub const IR_ROOTS: &[&str] = &[];

/// Every extern this backend implements, with its signature (host.embedded and the test host).
fn supported_extern(name: &str) -> Option<(Vec<Ty>, Ty)> {
    let u32t = Ty::Int {
        signed: false,
        bits: 32,
    };
    Some(match name {
        "input_len" => (vec![], u32t),
        "input" => (vec![u32t.clone()], u32t),
        "output" | "uart_start" => (vec![u32t], Ty::Unit),
        "timer_start" => (vec![u32t.clone(), u32t], Ty::Unit),
        "wfi" => (vec![], Ty::Unit),
        _ => return None,
    })
}

/// The extern declarations of the module as written, before `ir::prune`: an unsupported or
/// mistyped extern is an error even when nothing calls it (spec/ir-v0.md section 8.1).
fn check_externs(m: &Module) -> R<()> {
    for e in &m.externs {
        let name = e.name.trim_start_matches('@');
        let Some(want) = supported_extern(name) else {
            return Err(cg(
                0,
                "",
                format!(
                    "extern `{name}` has no implementation on mps2-an385 (host.embedded provides timer_start, wfi, uart_start; the test host input_len, input, output)"
                ),
            ));
        };
        if (e.params.clone(), e.ret.clone()) != want {
            return Err(cg(
                0,
                "",
                format!("extern `{name}` has the wrong signature"),
            ));
        }
    }
    Ok(())
}

/// A type that holds a heap collection (the frontend's `Vec<…>` / `Map<…>` structs).
fn heap_struct(t: &Ty) -> bool {
    match t {
        Ty::Struct(n, fs) => {
            n.starts_with("Vec<") || n.starts_with("Map<") || fs.iter().any(heap_struct)
        }
        Ty::Array(e, _) => heap_struct(e),
        _ => false,
    }
}

fn lower_with(m: &Module, o: &Options, trace: bool) -> R<(Image, Option<AsmTrace>)> {
    onuri_interp::check::verify(m).map_err(|e| e[0].clone())?;
    // RFC-0011 section 4.2: embedded is in maintenance, so this backend has no function
    // pointers in stage 2 and rejects them, never miscompiles them.
    if let Some((item, line, inst)) = m.fnptr_use() {
        return Err(onuri_interp::Diag::new(
            "unsupported_target",
            line,
            format!("{inst} is not supported by the Thumb backend in stage 2 (RFC-0011 4.2)"),
        )
        .with("target", "thumbv7m")
        .with("inst", inst)
        .with("fn", item));
    }
    // RFC-0011 sections 4.6 and 4.10: Thumb has no foreign calls; an image is one flash
    // image with nothing to bind an import. Read from the module as written.
    if let Some((item, lib)) = m.import_use() {
        return Err(onuri_interp::Diag::new(
            "unsupported_target",
            0,
            format!(
                "import(\"{lib}\", …) is not supported by the Thumb backend: a flash image has no dynamic imports (RFC-0011 4.6, 4.10)"
            ),
        )
        .with("target", "thumbv7m")
        .with("inst", "import")
        .with("fn", item));
    }
    // A native target: an export not `cap(ui_thread)` is any-thread (RFC-0012 §4.7.3).
    onuri_interp::check::threads(m, false).map_err(|e| e[0].clone())?;
    // A global `Vec` or `Map` (RFC-0012 §4.7.1) is static data, but using it needs the heap.
    if let Some(g) = m.globals.iter().find(|g| heap_struct(&g.ty)) {
        return Err(Diag::new(
            "lower",
            0,
            format!(
                "global `{}` holds a `Vec` or `Map`, which needs the heap; this target has none (use `FixedVec` / `FixedMap`)",
                g.name
            ),
        ));
    }
    check_externs(m)?;
    // `ir::prune` (RFC-0012 §4.9): an item no root reaches is not in the image.
    let pruned = onuri_interp::ir::prune(m, IR_ROOTS)?;
    onuri_interp::ir::prune::require(&pruned, "cg-thumb", IR_ROOTS)?;
    let m = &pruned;
    check_sizes(m)?;
    // RAM image: runtime state, then globals.
    let mut init = vec![0u8; STATE_SIZE as usize];
    let mut globals = HashMap::new();
    for g in m.globals.iter().filter(|g| !g.is_rodata()) {
        no_float(&g.ty).map_err(|e| cg(0, "", format!("global `{}`: {e}", g.name)))?;
        let at = (init.len() as u32).next_multiple_of(align(&g.ty).max(4));
        let end = at
            .checked_add(size(&g.ty))
            .filter(|e| *e <= MAX_GLOBALS)
            .ok_or_else(|| {
                cg(
                    0,
                    "",
                    format!(
                        "globals take more than {MAX_GLOBALS} bytes (at `{}`); at most {MAX_GLOBALS} fit",
                        g.name
                    ),
                )
            })?;
        init.resize(end as usize, 0);
        fill(&mut init, at, &g.ty, &g.init)
            .map_err(|e| cg(0, "", format!("global `{}`: {e}", g.name)))?;
        globals.insert(g.name.as_str(), DATA_BASE + at);
    }
    if init.len() as u32 > MAX_GLOBALS {
        return Err(cg(
            0,
            "",
            format!(
                "globals take {} bytes; at most {MAX_GLOBALS} fit",
                init.len()
            ),
        ));
    }
    init.resize(init.len().next_multiple_of(4), 0);
    let input_at = DATA_BASE + init.len() as u32;
    init.extend(o.input.iter().flat_map(|w| w.to_le_bytes()));
    if init.len() as u32 > MAX_GLOBALS {
        return Err(cg(0, "", "globals and input do not fit in RAM"));
    }

    let entry = m
        .fns
        .iter()
        .find(|f| f.attrs.entry)
        .ok_or_else(|| cg(0, "", "no `entry` function"))?;
    if !entry.params.is_empty() {
        return Err(cg(
            entry.line,
            &entry.name,
            "the entry function takes no parameters",
        ));
    }

    let mut a = Asm::new();
    let rt = runtime_labels(&mut a);
    let fns = m.fns.iter().map(|f| (f.name.as_str(), a.label())).collect();
    let mut e = E {
        structs: m.structs(),
        a,
        m,
        o,
        fns,
        globals,
        rt,
        input_at,
    };
    // The RAM image comes first, so its flash address is known: right after the vector table.
    // Read-only data (`rodata`, RFC-0006 text literals) follows it and stays in flash: the reset
    // handler copies only the RAM image. mps2-an385 flash is writable SSRAM, so the IR verifier
    // (no store into rodata) is what keeps it read-only.
    let code_at = elf::FLASH_BASE + 4 * (16 + IRQS);
    e.a.data(&init);
    let (mut rodata, mut rodata_at) = (Vec::new(), Vec::new());
    for g in &m.globals {
        if let Some(bs) = g.rodata_le() {
            // A typed array (RFC-0012 `const` tables) has its element type's natural alignment
            // (E10: an unaligned word load faults on Cortex-M0+). Text literals are bytes.
            no_float(&g.ty).map_err(|e| cg(0, "", format!("rodata `{}`: {e}", g.name)))?;
            let base = code_at + init.len() as u32;
            let at = u32::try_from(rodata.len())
                .ok()
                .and_then(|n| base.checked_add(n))
                .and_then(|a| a.checked_next_multiple_of(g.rodata_align() as u32))
                .filter(|a| u64::from(*a) + bs.len() as u64 <= u64::from(u32::MAX))
                .ok_or_else(|| cg(0, "", "read-only data does not fit the flash"))?;
            rodata.resize((at - base) as usize, 0);
            e.globals.insert(g.name.as_str(), at);
            rodata_at.push((g.name.clone(), at));
            rodata.extend_from_slice(&bs);
        }
    }
    rodata.resize(rodata.len().next_multiple_of(4), 0);
    e.a.data(&rodata);
    e.emit_reset(entry, init.len() as u32, code_at)?;
    e.emit_runtime();

    let mut handlers = vec![(15, e.rt.systick)];
    let mut ends = Vec::new();
    for f in &m.fns {
        e.func(f)?;
        let end = e.a.label();
        e.a.bind(end);
        ends.push((f.name.clone(), end));
        if let Some(n) = f.attrs.interrupt {
            let bad = |msg: String| Err(cg(f.line, &f.name, msg));
            if n >= IRQS {
                return bad(format!(
                    "interrupt({n}): mps2-an385 has IRQs 0 to {}",
                    IRQS - 1
                ));
            }
            if !f.params.is_empty() || f.ret != Ty::Unit {
                return bad("an interrupt handler takes no parameters and returns unit".into());
            }
            if handlers.iter().any(|h| h.0 == 16 + n) {
                return bad(format!("two handlers for interrupt({n})"));
            }
            handlers.push((16 + n, e.fns[f.name.as_str()]));
        }
    }
    if !handlers.iter().any(|h| h.0 == 16) {
        handlers.push((16, e.rt.uart_rx));
    }
    let v = Vectors {
        initial_sp: INITIAL_SP,
        reset: e.rt.reset,
        default: e.rt.fault,
        handlers,
        irq_count: IRQS,
    };
    let asm_err = |er: crate::Error| cg(0, "", format!("assembler: {er}"));
    let rt = &e.rt;
    let named = [
        ("reset", rt.reset),
        ("fault", rt.fault),
        ("systick", rt.systick),
        ("uart_rx", rt.uart_rx),
        ("wfi", rt.wfi),
        ("timer_start", rt.timer_start),
        ("mul64u", rt.mul64u),
        ("mul64s", rt.mul64s),
        ("divmod64u", rt.divmod64u),
        ("divmod64s", rt.divmod64s),
    ];
    let fn_labels: Vec<(String, Label)> = m
        .fns
        .iter()
        .map(|f| (f.name.clone(), e.fns[f.name.as_str()]))
        .chain(named.iter().map(|(n, l)| (n.to_string(), *l)))
        .collect();
    // RFC-0008 9.1: an exported function keeps its symbol in the image.
    let exports: Vec<(String, Label)> = m
        .fns
        .iter()
        .filter_map(|f| Some((f.attrs.export.clone()?, e.fns[f.name.as_str()])))
        .collect();
    let words = trace.then(|| (e.a.to_words(), elf::to_words(elf::FLASH_BASE, &v, &exports)));
    let code = e.a.finish().map_err(asm_err)?;
    let elf = elf::write_with_labels(elf::FLASH_BASE, &v, &code, &exports).map_err(asm_err)?;
    let symbols = fn_labels
        .into_iter()
        .filter_map(|(n, l)| code.offset(l).map(|o| (n, code_at + o)))
        .chain(rodata_at)
        .collect();
    let ends = ends
        .into_iter()
        .filter_map(|(n, l)| code.offset(l).map(|o| (n, code_at + o)))
        .collect();
    let img = Image {
        elf,
        symbols,
        ends,
        ram_bytes: init.len() as u32,
    };
    Ok((
        img,
        words.map(|(words, elf_words)| AsmTrace {
            words,
            elf_words,
            code,
        }),
    ))
}
