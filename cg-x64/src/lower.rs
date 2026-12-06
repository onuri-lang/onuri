//! IR v0 -> x86-64 lowering (spec/ir-v0.md): a simple, correct code
//! generator that turns an `onuri_interp::ir::Module` into a static Linux ELF.
//!
//! **Values.** Every SSA value (parameter, block parameter, result) has an
//! 8-byte slot in the frame at `[rbp - 8k]`. Integers are kept sign- or
//! zero-extended to 64 bits by their type, bools are 0/1, pointers are
//! addresses, `f32`/`f64` are their IEEE bits. Each `stack.alloc` gets a fixed
//! region of the frame (re-executing it reuses the region). Memory layout is
//! packed: `Ty::size` bytes, struct fields back to back, no padding.
//!
//! **Stack.** At start the program raises the soft RLIMIT_STACK to the hard
//! limit, as the interpreter (the oracle) has no stack limit. The stack can then
//! grow up to the gap the kernel left below it at exec time. Frames and
//! argument areas over a page are allocated with stack probes (one touch per
//! page), so running out of stack always faults on the guard below the stack
//! (SIGSEGV) instead of reaching past it into other memory.
//!
//! **Calls (private convention).** The caller reserves `8 * n` bytes (rounded
//! up to 16), stores argument `i` at `[rsp + 8i]` and calls; the callee sees it
//! at `[rbp + 16 + 8i]`. The result comes back in RAX (floats as bits). No
//! register is preserved across a call.
//!
//! **Traps.** `trap`, integer overflow in `.trap` mode, division by zero, a
//! shift not less than the width, a failed `bounds.check` and an out-of-range
//! float -> int conversion all jump to one `ud2`: the process dies by SIGILL.
//!
//! **Runtime.** `@input_len() -> u32`, `@input(u32) -> u32` and
//! `@output(u32)` (the pilot `TaskHost` externs) are small assembly routines:
//! inputs are the decimal command-line arguments, each output is one decimal
//! line on stdout. `@input(i)` with `i >= input_len` exits with status 2
//! (the interpreter reports a runtime error there). After `entry` returns the
//! process exits with status 0.
//!
//! **host.net** (spec/ir-v0.md section 7) runs on real TCP sockets through raw
//! Linux syscalls. At start the program ignores SIGPIPE and listens on
//! `0.0.0.0:<port>`, the port being the first command-line argument (no
//! argument: exit 2; a port that is not 0..=65535 in decimal digits, or
//! socket, bind or listen failing: exit 3).
//! - `@net_accept() -> i32` blocks for the next connection and returns its fd.
//!   It retries when one connection failed (the errors accept(2) says to
//!   treat like EAGAIN, and ECONNABORTED) and, after 10 ms, when out of fds
//!   or memory. Only an unusable listener returns -1.
//! - `@net_recv(c, buf, cap) -> u32` is one `read`; an error counts as end of
//!   stream (0).
//! - `@net_emit(c, kind, value)` writes `HTTP/1.1 <kind> \r\nConnection:
//!   close\r\n\r\n<value>\n` (both decimal): an HTTP status line with an
//!   empty reason, and the value as the body. The interpreter's
//!   `NetEvent::Emit { kind, value }` maps to exactly these bytes.
//! - `@net_reject(c)` shuts the socket down both ways (the peer sees end of
//!   stream with no response); `@net_close(c)` must still release it.
//! - `@net_close(c)` is a lingering close: shut down writing, read and drop
//!   until the peer's end of stream, then `close`. Closing with unread input
//!   would reset the connection and could destroy the response in flight.
//!
//! **Async host.net** (RFC-0003 section 6). A module that declares
//! `@net_wait`, `@net_try_recv` or `@net_send` gets the async runtime instead,
//! and may not declare the blocking `@net_recv`. At start it raises the soft
//! RLIMIT_NOFILE to the hard limit (`setrlimit`), blocks SIGTERM and reads it
//! through a signalfd, and puts the signalfd (id -2, level-triggered) and a
//! non-blocking listener (id -1, edge-triggered) in one epoll set.
//! - `@clock_now_ms() -> u64`: `clock_gettime(CLOCK_MONOTONIC)` in ms since
//!   the process started.
//! - `@net_wait(ready, cap, until_ms) -> u32`: one `epoll_wait` of up to
//!   `min(cap, 64)` events with the timeout `until_ms - now` (0 if passed,
//!   none if over `i32::MAX`), retried on EINTR; writes each event's id.
//! - `@net_accept() -> i32`: `accept4(..., SOCK_NONBLOCK)` and adds the
//!   connection to the epoll set (EPOLLIN, level-triggered, id = fd). -1 when
//!   none is pending now (EAGAIN, or out of fds), -2 after a shutdown event or
//!   when the listener is unusable.
//! - `@net_try_recv(c, buf, cap) -> i32`: one `read`; EAGAIN is -1, a reset
//!   is end of stream (0).
//! - `@net_try_recv` with `cap` 0 is a protocol error (0 means end of stream).
//! - `@net_send(c, buf, len) -> u32`: `write` until all is sent; on EAGAIN it
//!   polls for writability and goes on, so it returns `len` as on the
//!   interpreter. A smaller count means the peer is gone (EPIPE, a reset); the
//!   program must treat it as a failed send.
//! - `@net_close(c)`: a plain `close` (a stalled peer must not hold the loop).
//!   Input the program has not read makes the kernel send RST instead of FIN,
//!   so such a peer sees a reset rather than end of stream.
//! - Accept starved of fds or memory (EMFILE, ENFILE, ENOMEM, ENOBUFS) returns
//!   -1 and marks the backlog pending: until an accept drains it (EAGAIN),
//!   `net_wait` sleeps at most 10 ms and reports -1 again.
//! - EBADF in `net_try_recv`, `net_send` or `net_close` (a handle that is not
//!   open) and a failing `epoll_wait` (`cap` 0) are protocol errors: a
//!   `trap: host.net protocol error ...` line on stderr, then the trap.
//! - `@net_emit` is unchanged; counters (conn -1) go nowhere natively.
//!
//! **Heap.** `heap.alloc T` takes `max(8, size)` bytes rounded up to 8 behind
//! a 16-byte header (a liveness tag and the size); `heap.free` pushes the
//! block on a free list. Allocation takes the first free block that is big
//! enough, else bumps a pointer through 1 MiB chunks from `mmap`. A failed
//! `mmap` traps (RFC-0007 F3), except under `heap.try_alloc_n`, which gets
//! a null pointer back and gives `false`. `heap.free` of a pointer that is
//! not live from `heap.alloc*` (double free, interior or stack pointer)
//! traps too; both first write a `trap: ...` line to stderr. `cap(no_heap)` is the checker's
//! job.
//!
//! **Not supported** (rejected with an error): `volatile.*`, `inttoptr`,
//! `gpu.*`, `handler(...)` functions and any other extern.
//! `critical.enter`/`critical.exit` are no-ops: a native process has no
//! interrupts to mask.

use std::collections::HashMap;

use onuri_interp::ir::{BinOp, CmpOp, FOp, Func, Lit, Module, Op, Overflow, Term, Ty};

use crate::elf::{DATA_VADDR, write_exec_with_symbols};
use crate::inst::Width::*;
use crate::inst::{AluOp, Cc, Fp, Inst, Mem, Reg, Rm, ShiftOp, SseOp, UnOp, Width, XRm, Xmm};
use crate::{Asm, Label};

type R<T> = Result<T, String>;

const RAX: Reg = Reg::RAX;
const RCX: Reg = Reg::RCX;
const RDX: Reg = Reg::RDX;
const RSI: Reg = Reg::RSI;
const RDI: Reg = Reg::RDI;
const RSP: Reg = Reg::RSP;
const RBP: Reg = Reg::RBP;
const R8: Reg = Reg::R8;
const R9: Reg = Reg::R9;
const R10: Reg = Reg::R10;

/// Data segment: input count, pointer to argv[1], heap bump pointer, end of
/// the bump chunk, free-list head, listening socket, epoll fd, shutdown flag,
/// clock origin, signalfd, accept-retry flag, the `heap.try_alloc_n` flag, the two constant parts of a `net_emit` message,
/// the trap messages, then the IR globals.
const D_LEN: i32 = DATA_VADDR as i32;
const D_ARGV: i32 = D_LEN + 8;
const D_CUR: i32 = D_LEN + 16;
const D_END: i32 = D_LEN + 24;
const D_FREE: i32 = D_LEN + 32;
const D_LISTEN: i32 = D_LEN + 40;
const D_EPOLL: i32 = D_LEN + 48;
const D_SHUT: i32 = D_LEN + 56;
const D_T0: i32 = D_LEN + 64;
const D_SIGFD: i32 = D_LEN + 72;
const D_PEND: i32 = D_LEN + 80;
/// Nonzero while `heap.try_alloc_n` calls the allocator: a failed `mmap` returns 0 instead of
/// trapping.
const D_TRY: i32 = D_LEN + 88;
const D_PRE: i32 = D_LEN + 96;
const D_MID: i32 = D_PRE + EMIT_PRE.len() as i32;
const D_OOM: i32 = D_MID + EMIT_MID.len() as i32;
const D_BAD_FREE: i32 = D_OOM + OOM.len() as i32;
const D_PROTO: i32 = D_BAD_FREE + BAD_FREE.len() as i32;
const EMIT_PRE: &[u8] = b"HTTP/1.1 ";
const EMIT_MID: &[u8] = b" \r\nConnection: close\r\n\r\n";
/// Written to stderr before the heap traps.
const OOM: &[u8] = b"trap: heap allocation failed\n";
const BAD_FREE: &[u8] = b"trap: heap.free of a pointer not live from heap.alloc\n";
/// Written to stderr before a host.net protocol error traps.
const PROTO: &[u8] = b"trap: host.net protocol error (handle not open, or net_wait failed)\n";
/// A live block's tag is its address XOR this; a freed block's tag is 0.
const LIVE: i64 = 0x5A3C_96E1_0F4B_D287u64 as i64;
const SOCK_NONBLOCK: i32 = 0x800;
const EPOLLIN: i32 = 1;
const EPOLLET: i32 = 1 << 31;
/// Bytes the heap takes from `mmap` at a time (more for a bigger block).
const CHUNK: i32 = 1 << 20;

fn xmm(n: u8) -> Xmm {
    Xmm::new(n).unwrap()
}

fn abs(disp: i32) -> Mem {
    Mem {
        base: None,
        index: None,
        disp,
    }
}

fn width(bytes: u64) -> R<Width> {
    Ok(match bytes {
        1 => B8,
        2 => B16,
        4 => B32,
        8 => B64,
        _ => return Err(format!("no scalar of {bytes} bytes")),
    })
}

fn fp(t: &Ty) -> R<Fp> {
    match t {
        Ty::Float { bits: 32 } => Ok(Fp::F32),
        Ty::Float { bits: 64 } => Ok(Fp::F64),
        _ => Err(format!("expected f32 or f64, got {t:?}")),
    }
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

/// `Ty::size` of a type the verifier accepted.
fn size(t: &Ty) -> u64 {
    t.size()
        .expect("the verifier rejects types whose size overflows")
}

fn scalar(t: &Ty) -> bool {
    matches!(
        t,
        Ty::Int { .. } | Ty::Bool | Ty::Float { .. } | Ty::Ptr { .. }
    )
}

/// The largest stack frame: it must fit the i32 displacement of `sub rsp` and of every slot
/// access, a multiple of 16 below 2^31. A larger frame is a compile error, never a wrap.
const MAX_FRAME: i64 = (1 << 31) - 16;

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

/// IR symbols this backend's runtime names besides `entry`, handlers and exports: roots of
/// `ir::prune` (RFC-0012 §4.9 roots 5 and 6). The runtime (`_start`, the host.net and task
/// host routines, the allocator) is machine code that implements externs and calls only
/// `entry`, so the list is empty; a routine that calls or reads an IR item by name must add
/// it here.
pub const IR_ROOTS: &[&str] = &[];

/// Lowers `m` to a static Linux x86-64 executable.
///
/// The module is pruned first (`ir::prune`, RFC-0012 §4.9): an item no root reaches is not
/// in the image, and an extern no kept code calls gets no runtime routine. Pruning never
/// changes what a program does, so everything the runtime decides from the externs a program
/// *declares* (the extern checks, the async host.net mode, the listener set up at start, the
/// clock) is read from the module as written, before pruning.
pub fn lower(m: &Module) -> R<Vec<u8>> {
    onuri_interp::check::verify(m).map_err(|e| e[0].to_json())?;
    // RFC-0011 section 4.2: server is in maintenance, so this backend has no function
    // pointers in stage 2 and rejects them, never miscompiles them.
    if let Some((item, line, inst)) = m.fnptr_use() {
        return Err(onuri_interp::Diag::new(
            "unsupported_target",
            line,
            format!("{inst} is not supported by the x86-64 backend in stage 2 (RFC-0011 4.2)"),
        )
        .with("target", "x86-64")
        .with("inst", inst)
        .with("fn", item)
        .to_json());
    }
    // RFC-0011 sections 4.10 and 7: this backend writes static executables, so a C import
    // has nothing to bind it. Read from the module as written: an import no code calls is
    // refused too (spec/ir-v0.md section 8.1).
    if let Some((item, lib)) = m.import_use() {
        return Err(onuri_interp::Diag::new(
            "unsupported_target",
            0,
            format!(
                "import(\"{lib}\", …) is not supported by the x86-64 backend in stage 2: its images are static executables with no dynamic imports (RFC-0011 4.10)"
            ),
        )
        .with("target", "x86-64")
        .with("inst", "import")
        .with("fn", item)
        .to_json());
    }
    // A native target: an export not `cap(ui_thread)` is any-thread (RFC-0012 §4.7.3).
    onuri_interp::check::threads(m, false).map_err(|e| e[0].to_json())?;
    let declared = m;
    let pruned = onuri_interp::ir::prune(m, IR_ROOTS).map_err(|d| d.to_json())?;
    onuri_interp::ir::prune::require(&pruned, "cg-x64", IR_ROOTS).map_err(|d| d.to_json())?;
    let m = &pruned;
    let mut a = Asm::new();
    let trap = a.label();
    let mut cg = Cg {
        structs: m.structs(),
        a,
        m,
        fns: HashMap::new(),
        globals: HashMap::new(),
        trap,
        rt: HashMap::new(),
    };
    for f in &m.fns {
        if f.attrs.interrupt.is_some() || f.attrs.kernel {
            return Err(format!(
                "{}: handler functions are not supported by the x86-64 backend",
                f.name
            ));
        }
        let l = cg.a.label();
        cg.fns.insert(f.name.clone(), l);
    }
    let data = cg.globals()?;
    for e in &declared.externs {
        let name = e.name.trim_start_matches('@');
        let int = |signed, bits| Ty::Int { signed, bits };
        let (u32t, i32t) = (int(false, 32), int(true, 32));
        let buf = Ty::Ptr {
            volatile: false,
            pointee: Box::new(int(false, 8)),
            space: onuri_interp::ir::Space::Private,
        };
        let u64t = int(false, 64);
        let ready = Ty::Ptr {
            volatile: false,
            pointee: Box::new(i32t.clone()),
            space: onuri_interp::ir::Space::Private,
        };
        let want = match name {
            "input_len" => (vec![], u32t.clone()),
            "input" => (vec![u32t.clone()], u32t.clone()),
            "output" => (vec![u32t.clone()], Ty::Unit),
            "net_accept" => (vec![], i32t),
            "net_recv" => (vec![i32t, buf, u32t.clone()], u32t),
            "net_emit" => (vec![i32t, u32t.clone(), u32t], Ty::Unit),
            "net_reject" | "net_close" => (vec![i32t], Ty::Unit),
            "clock_now_ms" => (vec![], u64t.clone()),
            "rand_seed" => (vec![], u64t.clone()),
            "net_wait" => (vec![ready, u32t.clone(), u64t], u32t),
            "net_try_recv" => (vec![i32t.clone(), buf, u32t], i32t),
            "net_send" => (vec![i32t, buf, u32t.clone()], u32t),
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
    // The runtime's mode follows the declarations, not what survives pruning.
    let has = |n: &str| declared.ext(&format!("@{n}")).is_some();
    let async_net = has("net_wait") || has("net_try_recv") || has("net_send");
    if async_net && has("net_recv") {
        return Err(
            "extern @net_recv (blocking) cannot be used with the async host.net externs".into(),
        );
    }
    // Internal routines; their names cannot clash with an accepted extern.
    let mut internal = vec!["dec", "prepend"];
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
    if heap {
        internal.extend(["heap.alloc", "heap.free", "heap.oom"]);
    }
    if declared.externs.iter().any(|e| e.name.starts_with("@net_")) {
        internal.push("net.init");
    }
    if async_net {
        internal.push("net.async");
    }
    if has("clock_now_ms") || has("net_wait") {
        internal.push("clock.raw");
    }
    for n in internal {
        if !cg.rt.contains_key(n) {
            let l = cg.a.label();
            cg.rt.insert(n.to_string(), l);
        }
    }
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
    cg.start(cg.fns[&entry.name])?;
    cg.runtime()?;
    for f in &m.fns {
        cg.func(f).map_err(|e| format!("{}: {e}", f.name))?;
    }
    // RFC-0008 9.1: an exported function keeps its symbol in the image.
    let exports: Vec<(String, u64)> = m
        .fns
        .iter()
        .filter_map(|f| {
            let sym = f.attrs.export.as_ref()?;
            Some((sym.clone(), cg.a.bound(cg.fns[&f.name])? as u64))
        })
        .collect();
    let text = cg.a.finish().map_err(|e| e.0.to_string())?;
    write_exec_with_symbols(&text, &data, 0, &exports).map_err(|e| e.0.to_string())
}

struct Cg<'m> {
    a: Asm,
    m: &'m Module,
    /// The module's struct definitions: `field.addr` through a struct written without
    /// fields steps by the definition of its name (ADR-0038 decision 8).
    structs: onuri_interp::ir::Structs<'m>,
    fns: HashMap<String, Label>,
    /// Address and type of each global.
    globals: HashMap<String, (i32, Ty)>,
    trap: Label,
    /// Runtime routines by extern name.
    rt: HashMap<String, Label>,
}

/// One function being lowered: value slots (rbp offsets), types and constants.
struct Frame {
    slot: HashMap<String, i32>,
    ty: HashMap<String, Ty>,
    konst: HashMap<String, i128>,
    /// Two scratch slots for moving bits between general and SSE registers.
    s1: i32,
    s2: i32,
}

impl Frame {
    fn at(&self, v: &str) -> R<Mem> {
        self.slot
            .get(v)
            .map(|&o| Mem::at(RBP, o))
            .ok_or_else(|| format!("undefined value `{v}`"))
    }
    fn ty(&self, v: &str) -> R<&Ty> {
        self.ty
            .get(v)
            .ok_or_else(|| format!("undefined value `{v}`"))
    }
}

impl<'m> Cg<'m> {
    fn e(&mut self, i: Inst) -> R<()> {
        self.a.emit(&i).map_err(|e| format!("{} ({i:?})", e.0))
    }
    fn bind(&mut self, l: Label) -> R<()> {
        self.a.bind(l).map_err(|e| e.0.to_string())
    }
    fn jmp(&mut self, l: Label) -> R<()> {
        self.a.jmp(l).map_err(|e| e.0.to_string())
    }
    fn jcc(&mut self, cc: Cc, l: Label) -> R<()> {
        self.a.jcc(cc, l).map_err(|e| e.0.to_string())
    }
    fn call(&mut self, l: Label) -> R<()> {
        self.a.call(l).map_err(|e| e.0.to_string())
    }
    fn mov(&mut self, dst: Reg, src: Reg) -> R<()> {
        self.e(Inst::Mov {
            w: B64,
            dst: Rm::Reg(dst),
            src,
        })
    }
    fn ld(&mut self, dst: Reg, src: Mem) -> R<()> {
        self.e(Inst::Load { w: B64, dst, src })
    }
    fn st(&mut self, dst: Mem, src: Reg) -> R<()> {
        self.e(Inst::Mov {
            w: B64,
            dst: Rm::Mem(dst),
            src,
        })
    }
    fn imm(&mut self, dst: Reg, v: i64) -> R<()> {
        match i32::try_from(v) {
            Ok(v) => self.e(Inst::MovImm {
                w: B64,
                dst: Rm::Reg(dst),
                imm: v,
            }),
            Err(_) => self.e(Inst::MovAbs { dst, imm: v }),
        }
    }
    fn alu(&mut self, op: AluOp, dst: Reg, src: Reg) -> R<()> {
        self.e(Inst::Alu {
            op,
            w: B64,
            dst: Rm::Reg(dst),
            src,
        })
    }
    fn alu_imm(&mut self, op: AluOp, dst: Reg, imm: i32) -> R<()> {
        self.e(Inst::AluImm {
            op,
            w: B64,
            dst: Rm::Reg(dst),
            imm,
        })
    }
    /// `sub rsp, n` with stack probes: past one page it moves down a page at
    /// a time and touches each page, then the last one (clobbers RCX). An
    /// unprobed big frame could step over the guard gap below the stack into
    /// another mapping; probed, an overflow always faults on the guard.
    fn sub_rsp(&mut self, n: i32) -> R<()> {
        const PAGE: i32 = 4096;
        if n <= PAGE {
            return self.alu_imm(AluOp::Sub, RSP, n);
        }
        let probe = |cg: &mut Self| {
            cg.e(Inst::AluImm {
                op: AluOp::Or,
                w: B64,
                dst: Rm::Mem(Mem::at(RSP, 0)),
                imm: 0,
            })
        };
        let top = self.a.label();
        self.imm(RCX, (n / PAGE).into())?;
        self.bind(top)?;
        self.alu_imm(AluOp::Sub, RSP, PAGE)?;
        probe(self)?;
        self.alu_imm(AluOp::Sub, RCX, 1)?;
        self.jcc(Cc::Ne, top)?;
        if n % PAGE != 0 {
            self.alu_imm(AluOp::Sub, RSP, n % PAGE)?;
            probe(self)?;
        }
        Ok(())
    }

    fn exit(&mut self, code: i32) -> R<()> {
        self.e(Inst::MovImm {
            w: B32,
            dst: Rm::Reg(RDI),
            imm: code,
        })?;
        self.e(Inst::MovImm {
            w: B32,
            dst: Rm::Reg(RAX),
            imm: 60,
        })?;
        self.e(Inst::Syscall)
    }

    /// Brings `r` (holding an exact 64-bit result) to the canonical form of
    /// an integer of `bits` bits.
    fn norm(&mut self, r: Reg, signed: bool, bits: u8) -> R<()> {
        let src = Rm::Reg(r);
        match (signed, bits) {
            (_, 64) => Ok(()),
            (false, 32) => self.e(Inst::Mov {
                w: B32,
                dst: src,
                src: r,
            }),
            (true, b) => self.e(Inst::Movsx {
                w: B64,
                dst: r,
                src_w: width(b as u64 / 8)?,
                src,
            }),
            (false, b) => self.e(Inst::Movzx {
                w: B64,
                dst: r,
                src_w: width(b as u64 / 8)?,
                src,
            }),
        }
    }

    /// Traps unless RAX already fits an integer of `bits` bits. Uses RDX.
    fn check_fit(&mut self, signed: bool, bits: u8) -> R<()> {
        if bits == 64 {
            return Ok(());
        }
        self.mov(RDX, RAX)?;
        self.norm(RDX, signed, bits)?;
        self.alu(AluOp::Cmp, RDX, RAX)?;
        self.jcc(Cc::Ne, self.trap)
    }

    /// `mov dst, [src]` for a scalar of type `t`, into canonical form.
    fn load_mem(&mut self, dst: Reg, src: Mem, t: &Ty) -> R<()> {
        let i = match t {
            Ty::Int { bits: 64, .. } | Ty::Ptr { .. } | Ty::Float { bits: 64 } => {
                Inst::Load { w: B64, dst, src }
            }
            Ty::Int {
                signed: false,
                bits: 32,
            }
            | Ty::Float { bits: 32 } => Inst::Load { w: B32, dst, src },
            Ty::Int { signed: true, bits } => Inst::Movsx {
                w: B64,
                dst,
                src_w: width(*bits as u64 / 8)?,
                src: Rm::Mem(src),
            },
            Ty::Int { bits, .. } => Inst::Movzx {
                w: B64,
                dst,
                src_w: width(*bits as u64 / 8)?,
                src: Rm::Mem(src),
            },
            Ty::Bool => Inst::Movzx {
                w: B64,
                dst,
                src_w: B8,
                src: Rm::Mem(src),
            },
            _ => return Err(format!("cannot load or store a {t:?} as one value")),
        };
        self.e(i)
    }

    fn store_mem(&mut self, dst: Mem, src: Reg, t: &Ty) -> R<()> {
        if !scalar(t) {
            return Err(format!("cannot load or store a {t:?} as one value"));
        }
        self.e(Inst::Mov {
            w: width(size(t))?,
            dst: Rm::Mem(dst),
            src,
        })
    }

    fn globals(&mut self) -> R<Vec<u8>> {
        let mut data = vec![0u8; (D_PRE - D_LEN) as usize];
        data.extend_from_slice(EMIT_PRE);
        data.extend_from_slice(EMIT_MID);
        data.extend_from_slice(OOM);
        data.extend_from_slice(BAD_FREE);
        data.extend_from_slice(PROTO);
        data.resize(data.len().div_ceil(8) * 8, 0);
        for g in &self.m.globals {
            // The data segment is addressed with i32 displacements: check before laying it out.
            if (D_LEN as u64)
                .checked_add(data.len() as u64)
                .and_then(|a| a.checked_add(size(&g.ty)))
                .is_none_or(|end| end > i32::MAX as u64)
            {
                return Err(format!("globals too large (at `{}`)", g.name));
            }
            let at = D_LEN as usize + data.len();
            let addr = i32::try_from(at).map_err(|_| "globals too large")?;
            self.globals.insert(g.name.clone(), (addr, g.ty.clone()));
            // rodata sits in the writable data segment; the IR verifier rejects stores into it.
            if let Some(bs) = g.rodata_le() {
                data.extend_from_slice(&bs);
            } else if size(&g.ty) > 0 {
                // Every element of an array global starts from the one literal: lay out one
                // innermost element and repeat it (zero-fill in bulk), so a big array takes
                // no memory per element beyond its own bytes.
                let mut count = 1usize;
                let mut el = &g.ty;
                while let Ty::Array(e, n) = el {
                    count *= *n as usize;
                    el = e;
                }
                let in_struct = matches!(el, Ty::Struct(..));
                let mut elems = Vec::new();
                flat(el, &mut elems);
                let mut one = Vec::new();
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
                    one.extend_from_slice(&v.to_le_bytes()[..size(e) as usize]);
                }
                let total = one.len() * count;
                if one.iter().all(|b| *b == 0) {
                    data.resize(data.len() + total, 0);
                } else if count > 0 {
                    // Double the copied run until it covers the array.
                    data.reserve(total);
                    let start = data.len();
                    data.extend_from_slice(&one);
                    while data.len() - start < total {
                        let have = data.len() - start;
                        data.extend_from_within(start..start + have.min(total - have));
                    }
                }
            }
            data.resize(data.len().div_ceil(8) * 8, 0);
        }
        Ok(data)
    }

    /// `_start`: record argc - 1 and &argv[1], raise the soft stack limit,
    /// call the entry function, exit(0).
    fn start(&mut self, entry: Label) -> R<()> {
        self.ld(RAX, Mem::at(RSP, 0))?;
        self.alu_imm(AluOp::Sub, RAX, 1)?;
        self.st(abs(D_LEN), RAX)?;
        self.e(Inst::Lea {
            dst: RAX,
            src: Mem::at(RSP, 16),
        })?;
        self.st(abs(D_ARGV), RAX)?;
        self.alu_imm(AluOp::And, RSP, -16)?;
        // Raise the soft stack limit to the hard one (RLIMIT_STACK = 3): the
        // kernel checks it whenever the main stack grows, so deep recursion
        // and big frames are not cut short by the default soft 8 MiB.
        self.alu_imm(AluOp::Sub, RSP, 16)?;
        self.imm(RDI, 3)?;
        self.mov(RSI, RSP)?;
        self.sys(97)?; // getrlimit
        self.ld(RAX, Mem::at(RSP, 8))?;
        self.st(Mem::at(RSP, 0), RAX)?;
        self.imm(RDI, 3)?;
        self.mov(RSI, RSP)?;
        self.sys(160)?; // setrlimit; a refusal keeps the old limit
        self.alu_imm(AluOp::Add, RSP, 16)?;
        if let Some(&l) = self.rt.get("clock.raw") {
            self.call(l)?;
            self.st(abs(D_T0), RAX)?;
        }
        if let Some(&l) = self.rt.get("net.init") {
            self.call(l)?;
        }
        self.call(entry)?;
        self.exit(0)?;
        self.bind(self.trap)?;
        self.e(Inst::Ud2)
    }

    fn runtime(&mut self) -> R<()> {
        let prologue = |cg: &mut Self| -> R<()> {
            cg.e(Inst::Push(RBP))?;
            cg.mov(RBP, RSP)
        };
        let epilogue = |cg: &mut Self| -> R<()> {
            cg.mov(RSP, RBP)?;
            cg.e(Inst::Pop(RBP))?;
            cg.e(Inst::Ret)
        };
        if let Some(&l) = self.rt.get("input_len") {
            self.bind(l)?;
            self.ld(RAX, abs(D_LEN))?;
            self.e(Inst::Ret)?;
        }
        if let Some(&l) = self.rt.get("input") {
            // Parse argv[i + 1] as a decimal u32 (wrapping).
            let (bad, top, done) = (self.a.label(), self.a.label(), self.a.label());
            self.bind(l)?;
            prologue(self)?;
            self.ld(RCX, Mem::at(RBP, 16))?;
            self.e(Inst::AluLoad {
                op: AluOp::Cmp,
                w: B64,
                dst: RCX,
                src: abs(D_LEN),
            })?;
            self.jcc(Cc::Ae, bad)?;
            self.ld(RDX, abs(D_ARGV))?;
            self.ld(
                RSI,
                Mem {
                    base: Some(RDX),
                    index: Some((RCX, 8)),
                    disp: 0,
                },
            )?;
            self.imm(RAX, 0)?;
            self.imm(RDI, 10)?;
            self.bind(top)?;
            self.e(Inst::Movzx {
                w: B32,
                dst: RCX,
                src_w: B8,
                src: Rm::Mem(Mem::at(RSI, 0)),
            })?;
            self.alu_imm(AluOp::Sub, RCX, b'0' as i32)?;
            self.alu_imm(AluOp::Cmp, RCX, 9)?;
            self.jcc(Cc::A, done)?;
            self.e(Inst::Imul {
                w: B64,
                dst: RAX,
                src: Rm::Reg(RDI),
            })?;
            self.alu(AluOp::Add, RAX, RCX)?;
            self.alu_imm(AluOp::Add, RSI, 1)?;
            self.jmp(top)?;
            self.bind(done)?;
            self.norm(RAX, false, 32)?;
            epilogue(self)?;
            self.bind(bad)?;
            self.exit(2)?;
        }
        if let Some(&l) = self.rt.get("output") {
            // Format the u32 backwards into [rbp - 32, rbp) and write(1, ...).
            self.bind(l)?;
            prologue(self)?;
            self.alu_imm(AluOp::Sub, RSP, 32)?;
            self.ld(RAX, Mem::at(RBP, 16))?;
            self.norm(RAX, false, 32)?;
            self.e(Inst::Lea {
                dst: RSI,
                src: Mem::at(RBP, -1),
            })?;
            self.e(Inst::MovImm {
                w: B8,
                dst: Rm::Mem(Mem::at(RSI, 0)),
                imm: b'\n' as i32,
            })?;
            self.call(self.rt["dec"])?;
            self.mov(RDX, RBP)?;
            self.alu(AluOp::Sub, RDX, RSI)?;
            self.imm(RDI, 1)?;
            self.sys(1)?;
            epilogue(self)?;
        }
        self.helpers()?;
        if self.rt.contains_key("heap.alloc") {
            self.heap()?;
        }
        if self.rt.contains_key("net.init") {
            self.net()?;
        }
        if self.rt.contains_key("clock.raw") {
            self.clock()?;
        }
        if let Some(&l) = self.rt.get("rand_seed") {
            // getrandom(buf, 8, 0): the `Map` hash seed (RFC-0007 4.2). Clobbers RCX, RDX, RSI,
            // RDI, R11. A failed call keeps the buffer's zero; the seed is then fixed, not unsafe.
            self.bind(l)?;
            self.alu_imm(AluOp::Sub, RSP, 16)?;
            self.imm(RAX, 0)?;
            self.st(Mem::at(RSP, 0), RAX)?;
            self.mov(RDI, RSP)?;
            self.imm(RSI, 8)?;
            self.imm(RDX, 0)?;
            self.sys(318)?;
            self.ld(RAX, Mem::at(RSP, 0))?;
            self.alu_imm(AluOp::Add, RSP, 16)?;
            self.e(Inst::Ret)?;
        }
        Ok(())
    }

    /// `mov eax, n; syscall` (clobbers RCX and R11).
    fn sys(&mut self, n: i32) -> R<()> {
        self.imm(RAX, n as i64)?;
        self.e(Inst::Syscall)
    }

    fn test(&mut self, r: Reg) -> R<()> {
        self.e(Inst::Test {
            w: B64,
            dst: Rm::Reg(r),
            src: r,
        })
    }

    /// Register-convention helpers for the runtime.
    fn helpers(&mut self) -> R<()> {
        // dec: write RAX in decimal just before RSI; RSI ends at the first
        // digit. Clobbers RAX, RCX, RDX.
        let top = self.a.label();
        self.bind(self.rt["dec"])?;
        self.imm(RCX, 10)?;
        self.bind(top)?;
        self.imm(RDX, 0)?;
        self.e(Inst::Unary {
            op: UnOp::Div,
            w: B64,
            dst: Rm::Reg(RCX),
        })?;
        self.alu_imm(AluOp::Add, RDX, b'0' as i32)?;
        self.alu_imm(AluOp::Sub, RSI, 1)?;
        self.e(Inst::Mov {
            w: B8,
            dst: Rm::Mem(Mem::at(RSI, 0)),
            src: RDX,
        })?;
        self.test(RAX)?;
        self.jcc(Cc::Ne, top)?;
        self.e(Inst::Ret)?;

        // prepend: copy RCX bytes from R8 to just before RSI; RSI ends at
        // the first. Clobbers RAX, RCX.
        let (top, done) = (self.a.label(), self.a.label());
        self.bind(self.rt["prepend"])?;
        self.alu(AluOp::Sub, RSI, RCX)?;
        self.bind(top)?;
        self.test(RCX)?;
        self.jcc(Cc::E, done)?;
        self.alu_imm(AluOp::Sub, RCX, 1)?;
        let at = |base| Mem {
            base: Some(base),
            index: Some((RCX, 1)),
            disp: 0,
        };
        self.e(Inst::Load {
            w: B8,
            dst: RAX,
            src: at(R8),
        })?;
        self.e(Inst::Mov {
            w: B8,
            dst: Rm::Mem(at(RSI)),
            src: RAX,
        })?;
        self.jmp(top)?;
        self.bind(done)?;
        self.e(Inst::Ret)
    }

    /// `write(2, msg)` then trap.
    fn trap_with(&mut self, msg: i32, len: usize) -> R<()> {
        self.imm(RDI, 2)?;
        self.imm(RSI, msg as i64)?;
        self.imm(RDX, len as i64)?;
        self.sys(1)?;
        self.jmp(self.trap)
    }

    /// `heap.alloc` (RDI = size, a multiple of 8; returns RAX) and
    /// `heap.free` (RAX = pointer). A block `p` has a 16-byte header: its
    /// tag at `[p - 16]` (`p ^ LIVE` while allocated, 0 when free) and its
    /// size at `[p - 8]`; a free block holds the next free block at `[p]`.
    // ponytail: first fit without splitting or coalescing, and the tail of a
    // chunk is dropped when a block does not fit; size classes if heap-heavy
    // programs waste too much.
    fn heap(&mut self) -> R<()> {
        let (top, take, bump, refill, big, bad, failed) = (
            self.a.label(),
            self.a.label(),
            self.a.label(),
            self.a.label(),
            self.a.label(),
            self.a.label(),
            self.a.label(),
        );
        let tag = |cg: &mut Self, p: Reg| -> R<()> {
            // [p - 16] = p ^ LIVE (uses RCX)
            cg.imm(RCX, LIVE)?;
            cg.alu(AluOp::Xor, RCX, p)?;
            cg.st(Mem::at(p, -16), RCX)
        };
        self.bind(self.rt["heap.alloc"])?;
        // RSI: the link that points at RDX, the free block under test.
        self.imm(RSI, D_FREE as i64)?;
        self.bind(top)?;
        self.ld(RDX, Mem::at(RSI, 0))?;
        self.test(RDX)?;
        self.jcc(Cc::E, bump)?;
        self.e(Inst::AluLoad {
            op: AluOp::Cmp,
            w: B64,
            dst: RDI,
            src: Mem::at(RDX, -8),
        })?;
        self.jcc(Cc::Be, take)?;
        self.mov(RSI, RDX)?;
        self.jmp(top)?;
        self.bind(take)?;
        self.ld(RAX, Mem::at(RDX, 0))?;
        self.st(Mem::at(RSI, 0), RAX)?;
        self.mov(RAX, RDX)?;
        tag(self, RAX)?;
        self.e(Inst::Ret)?;

        self.bind(bump)?;
        self.ld(RAX, abs(D_CUR))?;
        self.e(Inst::Lea {
            dst: RCX,
            src: Mem {
                base: Some(RAX),
                index: Some((RDI, 1)),
                disp: 16,
            },
        })?;
        self.e(Inst::AluLoad {
            op: AluOp::Cmp,
            w: B64,
            dst: RCX,
            src: abs(D_END),
        })?;
        self.jcc(Cc::A, refill)?;
        self.st(abs(D_CUR), RCX)?;
        self.alu_imm(AluOp::Add, RAX, 16)?;
        self.st(Mem::at(RAX, -8), RDI)?;
        tag(self, RAX)?;
        self.e(Inst::Ret)?;

        // mmap(0, max(CHUNK, size + 16), RW, PRIVATE | ANONYMOUS, -1, 0).
        self.bind(refill)?;
        self.e(Inst::Push(RDI))?;
        self.e(Inst::Lea {
            dst: RSI,
            src: Mem::at(RDI, 16),
        })?;
        self.alu_imm(AluOp::Cmp, RSI, CHUNK)?;
        self.jcc(Cc::Ae, big)?;
        self.imm(RSI, CHUNK as i64)?;
        self.bind(big)?;
        self.e(Inst::Push(RSI))?;
        self.imm(RDI, 0)?;
        self.imm(RDX, 3)?;
        self.imm(R10, 0x22)?;
        self.imm(R8, -1)?;
        self.imm(R9, 0)?;
        self.sys(9)?;
        self.e(Inst::Pop(RSI))?;
        self.e(Inst::Pop(RDI))?;
        // -4095..-1 is an error: allocation failure traps (RFC-0007 F3), or gives a null
        // pointer back to `heap.try_alloc_n`.
        self.alu_imm(AluOp::Cmp, RAX, -4096)?;
        self.jcc(Cc::A, failed)?;
        self.st(abs(D_CUR), RAX)?;
        self.alu(AluOp::Add, RAX, RSI)?;
        self.st(abs(D_END), RAX)?;
        self.jmp(bump)?;
        self.bind(failed)?;
        self.e(Inst::AluImm {
            op: AluOp::Cmp,
            w: B64,
            dst: Rm::Mem(abs(D_TRY)),
            imm: 0,
        })?;
        self.jcc(Cc::E, self.rt["heap.oom"])?;
        self.imm(RAX, 0)?;
        self.e(Inst::Ret)?;
        self.bind(self.rt["heap.oom"])?;
        self.trap_with(D_OOM, OOM.len())?;

        // heap.free: trap unless the tag says `p` is live (a double free, an
        // interior pointer or a pointer from elsewhere).
        self.bind(self.rt["heap.free"])?;
        self.imm(RCX, LIVE)?;
        self.alu(AluOp::Xor, RCX, RAX)?;
        self.e(Inst::AluLoad {
            op: AluOp::Cmp,
            w: B64,
            dst: RCX,
            src: Mem::at(RAX, -16),
        })?;
        self.jcc(Cc::Ne, bad)?;
        self.e(Inst::MovImm {
            w: B64,
            dst: Rm::Mem(Mem::at(RAX, -16)),
            imm: 0,
        })?;
        self.ld(RCX, abs(D_FREE))?;
        self.st(Mem::at(RAX, 0), RCX)?;
        self.st(abs(D_FREE), RAX)?;
        self.e(Inst::Ret)?;
        self.bind(bad)?;
        self.trap_with(D_BAD_FREE, BAD_FREE.len())
    }

    /// host.net on Linux sockets; see the module comment.
    fn net(&mut self) -> R<()> {
        let prologue = |cg: &mut Self, frame: i32| -> R<()> {
            cg.e(Inst::Push(RBP))?;
            cg.mov(RBP, RSP)?;
            cg.alu_imm(AluOp::Sub, RSP, frame)
        };
        let epilogue = |cg: &mut Self| -> R<()> {
            cg.mov(RSP, RBP)?;
            cg.e(Inst::Pop(RBP))?;
            cg.e(Inst::Ret)
        };
        let arg = |i: i32| Mem::at(RBP, 16 + 8 * i);
        let put = |cg: &mut Self, disp: i32, w: Width, imm: i32| {
            cg.e(Inst::MovImm {
                w,
                dst: Rm::Mem(Mem::at(RSP, disp)),
                imm,
            })
        };

        // net.init: ignore SIGPIPE, then socket, SO_REUSEADDR, bind, listen.
        let fail = self.a.label();
        self.bind(self.rt["net.init"])?;
        prologue(self, 32)?;
        put(self, 0, B64, 1)?; // struct sigaction: SIG_IGN, no flags, empty mask
        for d in [8, 16, 24] {
            put(self, d, B64, 0)?;
        }
        self.imm(RDI, 13)?;
        self.mov(RSI, RSP)?;
        self.imm(RDX, 0)?;
        self.imm(R10, 8)?;
        self.sys(13)?; // rt_sigaction
        let async_net = self.rt.contains_key("net.async");
        if async_net {
            // Raise the soft file limit to the hard one (RLIMIT_NOFILE = 7).
            self.imm(RDI, 7)?;
            self.mov(RSI, RSP)?;
            self.sys(97)?; // getrlimit
            self.ld(RAX, Mem::at(RSP, 8))?;
            self.st(Mem::at(RSP, 0), RAX)?;
            self.imm(RDI, 7)?;
            self.mov(RSI, RSP)?;
            self.sys(160)?; // setrlimit; a refusal keeps the old limit
            // Shutdown is SIGTERM, read as an event: block it, take it through a signalfd.
            put(self, 0, B64, 1 << 14)?;
            self.imm(RDI, 0)?;
            self.mov(RSI, RSP)?;
            self.imm(RDX, 0)?;
            self.imm(R10, 8)?;
            self.sys(14)?; // rt_sigprocmask(SIG_BLOCK, {SIGTERM}, NULL, 8)
            self.imm(RDI, -1)?;
            self.mov(RSI, RSP)?;
            self.imm(RDX, 8)?;
            self.imm(R10, 0)?;
            self.sys(289)?; // signalfd4(-1, {SIGTERM}, 8, 0)
            self.test(RAX)?;
            self.jcc(Cc::S, fail)?;
            self.st(abs(D_SIGFD), RAX)?;
            self.imm(RDI, 0)?;
            self.sys(291)?; // epoll_create1(0)
            self.test(RAX)?;
            self.jcc(Cc::S, fail)?;
            self.st(abs(D_EPOLL), RAX)?;
            // The signalfd is never read, so shutdown stays ready (level-triggered).
            self.ld(RDX, abs(D_SIGFD))?;
            self.imm(R8, -2)?;
            self.epoll_add(EPOLLIN)?;
            self.test(RAX)?;
            self.jcc(Cc::Ne, fail)?;
        }
        // The port: argv[1], 1 to 5 decimal digits, at most 65535.
        let (no_arg, top, parsed) = (self.a.label(), self.a.label(), self.a.label());
        self.ld(RCX, abs(D_LEN))?;
        self.test(RCX)?;
        self.jcc(Cc::E, no_arg)?;
        self.ld(RSI, abs(D_ARGV))?;
        self.ld(RSI, Mem::at(RSI, 0))?;
        let byte = |cg: &mut Self| {
            cg.e(Inst::Movzx {
                w: B32,
                dst: RDX,
                src_w: B8,
                src: Rm::Mem(Mem::at(RSI, 0)),
            })
        };
        byte(self)?;
        self.test(RDX)?;
        self.jcc(Cc::E, fail)?; // empty
        self.imm(RAX, 0)?;
        self.imm(RDI, 10)?;
        self.bind(top)?;
        byte(self)?;
        self.test(RDX)?;
        self.jcc(Cc::E, parsed)?;
        self.alu_imm(AluOp::Sub, RDX, b'0' as i32)?;
        self.alu_imm(AluOp::Cmp, RDX, 9)?;
        self.jcc(Cc::A, fail)?; // not a digit
        self.e(Inst::Imul {
            w: B64,
            dst: RAX,
            src: Rm::Reg(RDI),
        })?;
        self.alu(AluOp::Add, RAX, RDX)?;
        self.alu_imm(AluOp::Cmp, RAX, 0xFFFF)?;
        self.jcc(Cc::A, fail)?;
        self.alu_imm(AluOp::Add, RSI, 1)?;
        self.jmp(top)?;
        self.bind(no_arg)?;
        self.exit(2)?;
        self.bind(parsed)?;
        // sockaddr_in: AF_INET, the port big-endian, INADDR_ANY.
        self.mov(RDX, RAX)?;
        self.alu_imm(AluOp::And, RAX, 0xFF)?;
        self.imm(RCX, 8)?;
        let shift = |cg: &mut Self, op, r| {
            cg.e(Inst::Shift {
                op,
                w: B64,
                dst: Rm::Reg(r),
            })
        };
        shift(self, ShiftOp::Shl, RAX)?;
        shift(self, ShiftOp::Shr, RDX)?;
        self.alu(AluOp::Or, RAX, RDX)?;
        self.imm(RCX, 16)?;
        shift(self, ShiftOp::Shl, RAX)?;
        self.alu_imm(AluOp::Or, RAX, 2)?;
        self.st(Mem::at(RSP, 0), RAX)?;
        put(self, 8, B64, 0)?;
        put(self, 16, B32, 1)?; // the SO_REUSEADDR value
        self.imm(RDI, 2)?;
        self.imm(
            RSI,
            if async_net {
                1 | SOCK_NONBLOCK as i64
            } else {
                1
            },
        )?;
        self.imm(RDX, 0)?;
        self.sys(41)?; // socket(AF_INET, SOCK_STREAM [| SOCK_NONBLOCK], 0)
        self.test(RAX)?;
        self.jcc(Cc::S, fail)?;
        self.st(abs(D_LISTEN), RAX)?;
        self.mov(RDI, RAX)?;
        self.imm(RSI, 1)?;
        self.imm(RDX, 2)?;
        self.e(Inst::Lea {
            dst: R10,
            src: Mem::at(RSP, 16),
        })?;
        self.imm(R8, 4)?;
        self.sys(54)?; // setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &1, 4)
        self.ld(RDI, abs(D_LISTEN))?;
        self.mov(RSI, RSP)?;
        self.imm(RDX, 16)?;
        self.sys(49)?; // bind
        self.test(RAX)?;
        self.jcc(Cc::Ne, fail)?;
        self.ld(RDI, abs(D_LISTEN))?;
        self.imm(RSI, if async_net { 4096 } else { 128 })?;
        self.sys(50)?; // listen
        self.test(RAX)?;
        self.jcc(Cc::Ne, fail)?;
        if async_net {
            // Edge-triggered, as in the interpreter: `-1` is reported once per batch of new
            // connections, so a program at its task limit is not woken for nothing.
            self.ld(RDX, abs(D_LISTEN))?;
            self.imm(R8, -1)?;
            self.epoll_add(EPOLLIN | EPOLLET)?;
            self.test(RAX)?;
            self.jcc(Cc::Ne, fail)?;
        }
        epilogue(self)?;
        self.bind(fail)?;
        self.exit(3)?;

        if async_net {
            self.net_async()?;
        }
        if let Some(&l) = self.rt.get("net_accept").filter(|_| !async_net) {
            let (top, done) = (self.a.label(), self.a.label());
            self.bind(l)?;
            self.bind(top)?;
            self.ld(RDI, abs(D_LISTEN))?;
            self.imm(RSI, 0)?;
            self.imm(RDX, 0)?;
            self.imm(R10, 0)?;
            self.sys(288)?; // accept4(fd, NULL, NULL, 0)
            self.test(RAX)?;
            self.jcc(Cc::Ns, done)?;
            // EPERM, EINTR, EAGAIN, ENONET, EPROTO, ENOPROTOOPT, EOPNOTSUPP,
            // ENETDOWN, ENETUNREACH, ECONNABORTED, EHOSTDOWN, EHOSTUNREACH:
            // that connection failed (accept(2)), try the next one.
            for errno in [1, 4, 11, 64, 71, 92, 95, 100, 101, 103, 112, 113] {
                self.alu_imm(AluOp::Cmp, RAX, -errno)?;
                self.jcc(Cc::E, top)?;
            }
            // ENOMEM, ENFILE, EMFILE, ENOBUFS: out of resources for now;
            // sleep 10 ms and try again.
            let wait = self.a.label();
            for errno in [12, 23, 24, 105] {
                self.alu_imm(AluOp::Cmp, RAX, -errno)?;
                self.jcc(Cc::E, wait)?;
            }
            // Anything else (EBADF, EINVAL, ...): the listener is unusable,
            // so there are no more connections.
            self.imm(RAX, -1)?;
            self.jmp(done)?;
            self.bind(wait)?;
            self.imm(RAX, 10_000_000)?;
            self.e(Inst::Push(RAX))?; // struct timespec { 0 s, 10^7 ns }
            self.imm(RAX, 0)?;
            self.e(Inst::Push(RAX))?;
            self.mov(RDI, RSP)?;
            self.imm(RSI, 0)?;
            self.sys(35)?; // nanosleep
            self.alu_imm(AluOp::Add, RSP, 16)?;
            self.jmp(top)?;
            self.bind(done)?;
            self.e(Inst::Ret)?;
        }
        if let Some(&l) = self.rt.get("net_recv") {
            let (top, done) = (self.a.label(), self.a.label());
            self.bind(l)?;
            prologue(self, 0)?;
            self.bind(top)?;
            self.ld(RDI, arg(0))?;
            self.ld(RSI, arg(1))?;
            self.ld(RDX, arg(2))?;
            self.sys(0)?; // read
            self.test(RAX)?;
            self.jcc(Cc::Ns, done)?;
            self.alu_imm(AluOp::Cmp, RAX, -4)?;
            self.jcc(Cc::E, top)?;
            self.imm(RAX, 0)?;
            self.bind(done)?;
            epilogue(self)?;
        }
        if let Some(&l) = self.rt.get("net_emit") {
            // Build the message backwards in [rbp - 64, rbp): at most
            // 9 + 10 + 24 + 10 + 1 bytes.
            self.bind(l)?;
            prologue(self, 64)?;
            self.e(Inst::Lea {
                dst: RSI,
                src: Mem::at(RBP, -1),
            })?;
            self.e(Inst::MovImm {
                w: B8,
                dst: Rm::Mem(Mem::at(RSI, 0)),
                imm: b'\n' as i32,
            })?;
            for (a, text, len) in [(2, D_MID, EMIT_MID.len()), (1, D_PRE, EMIT_PRE.len())] {
                self.ld(RAX, arg(a))?;
                self.call(self.rt["dec"])?;
                self.imm(R8, text as i64)?;
                self.imm(RCX, len as i64)?;
                self.call(self.rt["prepend"])?;
            }
            self.mov(RDX, RBP)?;
            self.alu(AluOp::Sub, RDX, RSI)?;
            self.ld(RDI, arg(0))?;
            // ponytail: one write, no retry on a short write; a blocking
            // socket takes 54 bytes whole unless a signal interrupts it.
            self.sys(1)?;
            epilogue(self)?;
        }
        if let Some(&l) = self.rt.get("net_reject") {
            self.bind(l)?;
            self.ld(RDI, Mem::at(RSP, 8))?;
            self.imm(RSI, 2)?;
            self.sys(48)?; // shutdown(fd, SHUT_RDWR)
            self.e(Inst::Ret)?;
        }
        if let Some(&l) = self.rt.get("net_close").filter(|_| !async_net) {
            let top = self.a.label();
            self.bind(l)?;
            prologue(self, 512)?;
            self.ld(RDI, arg(0))?;
            self.imm(RSI, 1)?;
            self.sys(48)?; // shutdown(fd, SHUT_WR)
            // ponytail: drains without a timeout, so a peer that never ends
            // its stream holds the (single-threaded) server; add a deadline
            // with RFC-0003 timers.
            self.bind(top)?;
            self.ld(RDI, arg(0))?;
            self.mov(RSI, RSP)?;
            self.imm(RDX, 512)?;
            self.sys(0)?; // read
            self.test(RAX)?;
            self.jcc(Cc::G, top)?;
            self.alu_imm(AluOp::Cmp, RAX, -4)?;
            self.jcc(Cc::E, top)?;
            self.ld(RDI, arg(0))?;
            self.sys(3)?; // close
            epilogue(self)?;
        }
        Ok(())
    }

    /// `epoll_ctl(epfd, EPOLL_CTL_ADD, RDX, &{events, data: R8})`, building the
    /// 12-byte packed `epoll_event` in the 16 bytes at `[rsp]`.
    fn epoll_add(&mut self, events: i32) -> R<()> {
        self.e(Inst::MovImm {
            w: B32,
            dst: Rm::Mem(Mem::at(RSP, 0)),
            imm: events,
        })?;
        self.st(Mem::at(RSP, 4), R8)?;
        self.ld(RDI, abs(D_EPOLL))?;
        self.imm(RSI, 1)?;
        self.mov(R10, RSP)?;
        self.sys(233)
    }

    /// `clock.raw` (CLOCK_MONOTONIC in ms) and `@clock_now_ms`.
    fn clock(&mut self) -> R<()> {
        if let Some(&l) = self.rt.get("clock.raw") {
            // clock_gettime(CLOCK_MONOTONIC) in ms. Clobbers RCX, RDX, RSI, RDI, R8, R11.
            self.bind(l)?;
            self.alu_imm(AluOp::Sub, RSP, 16)?;
            self.imm(RDI, 1)?;
            self.mov(RSI, RSP)?;
            self.sys(228)?;
            self.ld(RAX, Mem::at(RSP, 0))?;
            self.imm(RCX, 1000)?;
            self.e(Inst::Imul {
                w: B64,
                dst: RAX,
                src: Rm::Reg(RCX),
            })?;
            self.mov(RCX, RAX)?;
            self.ld(RAX, Mem::at(RSP, 8))?;
            self.imm(RDX, 0)?;
            self.imm(R8, 1_000_000)?;
            self.e(Inst::Unary {
                op: UnOp::Div,
                w: B64,
                dst: Rm::Reg(R8),
            })?;
            self.alu(AluOp::Add, RAX, RCX)?;
            self.alu_imm(AluOp::Add, RSP, 16)?;
            self.e(Inst::Ret)?;
        }
        if let Some(&l) = self.rt.get("clock_now_ms") {
            self.bind(l)?;
            self.call(self.rt["clock.raw"])?;
            self.e(Inst::AluLoad {
                op: AluOp::Sub,
                w: B64,
                dst: RAX,
                src: abs(D_T0),
            })?;
            self.e(Inst::Ret)?;
        }
        Ok(())
    }

    /// The async host.net externs (RFC-0003 section 6) on non-blocking sockets
    /// and epoll; see the module comment.
    fn net_async(&mut self) -> R<()> {
        let prologue = |cg: &mut Self, frame: i32| -> R<()> {
            cg.e(Inst::Push(RBP))?;
            cg.mov(RBP, RSP)?;
            cg.alu_imm(AluOp::Sub, RSP, frame)
        };
        let epilogue = |cg: &mut Self| -> R<()> {
            cg.mov(RSP, RBP)?;
            cg.e(Inst::Pop(RBP))?;
            cg.e(Inst::Ret)
        };
        let arg = |i: i32| Mem::at(RBP, 16 + 8 * i);
        let proto = self.a.label();

        if let Some(&l) = self.rt.get("net_wait") {
            // epoll_wait into a frame buffer of up to 64 events, then copy each
            // event's data (the id) to ready[i]. A shutdown event sets D_SHUT.
            const EV: i32 = -768;
            let (top, zero, forever, wait, capped, store, done) = (
                self.a.label(),
                self.a.label(),
                self.a.label(),
                self.a.label(),
                self.a.label(),
                self.a.label(),
                self.a.label(),
            );
            self.bind(l)?;
            prologue(self, 768)?;
            self.bind(top)?;
            self.call(self.rt["clock.raw"])?;
            self.e(Inst::AluLoad {
                op: AluOp::Sub,
                w: B64,
                dst: RAX,
                src: abs(D_T0),
            })?;
            self.ld(R10, arg(2))?;
            self.alu(AluOp::Cmp, R10, RAX)?;
            self.jcc(Cc::Be, zero)?;
            self.alu(AluOp::Sub, R10, RAX)?;
            self.imm(RAX, i32::MAX as i64)?;
            self.alu(AluOp::Cmp, R10, RAX)?;
            self.jcc(Cc::A, forever)?;
            self.jmp(wait)?;
            self.bind(zero)?;
            self.imm(R10, 0)?;
            self.jmp(wait)?;
            self.bind(forever)?;
            self.imm(R10, -1)?;
            self.bind(wait)?;
            // While accept is starved of fds (D_PEND), wake within 10 ms and report
            // -1 again, so the backlog is retried instead of stranded.
            let unstarved = self.a.label();
            self.e(Inst::AluImm {
                op: AluOp::Cmp,
                w: B64,
                dst: Rm::Mem(abs(D_PEND)),
                imm: 0,
            })?;
            self.jcc(Cc::E, unstarved)?;
            self.alu_imm(AluOp::Cmp, R10, 10)?;
            self.jcc(Cc::Be, unstarved)?;
            self.imm(R10, 10)?;
            self.bind(unstarved)?;
            // maxevents = min(cap, 64); cap 0 fails with EINVAL.
            self.ld(RDX, arg(1))?;
            self.imm(RAX, 64)?;
            self.alu(AluOp::Cmp, RDX, RAX)?;
            self.jcc(Cc::Be, capped)?;
            self.mov(RDX, RAX)?;
            self.bind(capped)?;
            self.ld(RDI, abs(D_EPOLL))?;
            self.e(Inst::Lea {
                dst: RSI,
                src: Mem::at(RBP, EV),
            })?;
            self.sys(232)?; // epoll_wait
            self.alu_imm(AluOp::Cmp, RAX, -4)?;
            self.jcc(Cc::E, top)?; // EINTR: wait again for the rest
            self.test(RAX)?;
            self.jcc(Cc::S, proto)?;
            let top2 = self.a.label();
            self.imm(RCX, 0)?;
            self.ld(RDI, arg(0))?;
            self.bind(top2)?;
            self.alu(AluOp::Cmp, RCX, RAX)?;
            self.jcc(Cc::Ae, done)?;
            self.e(Inst::Lea {
                dst: R8,
                src: Mem {
                    base: Some(RCX),
                    index: Some((RCX, 2)),
                    disp: 0,
                },
            })?;
            self.e(Inst::Load {
                w: B32,
                dst: RDX,
                src: Mem {
                    base: Some(RBP),
                    index: Some((R8, 4)),
                    disp: EV + 4,
                },
            })?;
            self.e(Inst::AluImm {
                op: AluOp::Cmp,
                w: B32,
                dst: Rm::Reg(RDX),
                imm: -2,
            })?;
            self.jcc(Cc::Ne, store)?;
            self.e(Inst::MovImm {
                w: B64,
                dst: Rm::Mem(abs(D_SHUT)),
                imm: 1,
            })?;
            self.bind(store)?;
            self.e(Inst::Mov {
                w: B32,
                dst: Rm::Mem(Mem {
                    base: Some(RDI),
                    index: Some((RCX, 4)),
                    disp: 0,
                }),
                src: RDX,
            })?;
            self.alu_imm(AluOp::Add, RCX, 1)?;
            self.jmp(top2)?;
            self.bind(done)?;
            let out = self.a.label();
            self.e(Inst::AluImm {
                op: AluOp::Cmp,
                w: B64,
                dst: Rm::Mem(abs(D_PEND)),
                imm: 0,
            })?;
            self.jcc(Cc::E, out)?;
            self.e(Inst::AluLoad {
                op: AluOp::Cmp,
                w: B64,
                dst: RAX,
                src: arg(1),
            })?;
            self.jcc(Cc::Ae, out)?;
            self.e(Inst::MovImm {
                w: B32,
                dst: Rm::Mem(Mem {
                    base: Some(RDI),
                    index: Some((RAX, 4)),
                    disp: 0,
                }),
                imm: -1,
            })?;
            self.alu_imm(AluOp::Add, RAX, 1)?;
            self.bind(out)?;
            epilogue(self)?;
        }
        if let Some(&l) = self.rt.get("net_accept") {
            let (top, got, none, never) = (
                self.a.label(),
                self.a.label(),
                self.a.label(),
                self.a.label(),
            );
            self.bind(l)?;
            prologue(self, 32)?;
            self.e(Inst::AluImm {
                op: AluOp::Cmp,
                w: B64,
                dst: Rm::Mem(abs(D_SHUT)),
                imm: 0,
            })?;
            self.jcc(Cc::Ne, never)?;
            self.bind(top)?;
            self.ld(RDI, abs(D_LISTEN))?;
            self.imm(RSI, 0)?;
            self.imm(RDX, 0)?;
            self.imm(R10, SOCK_NONBLOCK as i64)?;
            self.sys(288)?; // accept4(fd, NULL, NULL, SOCK_NONBLOCK)
            self.test(RAX)?;
            self.jcc(Cc::Ns, got)?;
            let (drained, starved) = (self.a.label(), self.a.label());
            self.alu_imm(AluOp::Cmp, RAX, -11)?;
            self.jcc(Cc::E, drained)?; // EAGAIN: none pending now
            // That connection failed (accept(2)): try the next one.
            for errno in [1, 4, 64, 71, 92, 95, 100, 101, 103, 112, 113] {
                self.alu_imm(AluOp::Cmp, RAX, -errno)?;
                self.jcc(Cc::E, top)?;
            }
            // Out of fds or memory: "none now", but the backlog stays pending
            // (D_PEND) until accept drains it, since the edge-triggered listener
            // would not report it again.
            for errno in [12, 23, 24, 105] {
                self.alu_imm(AluOp::Cmp, RAX, -errno)?;
                self.jcc(Cc::E, starved)?;
            }
            self.jmp(never)?; // the listener is unusable
            self.bind(drained)?;
            self.e(Inst::MovImm {
                w: B64,
                dst: Rm::Mem(abs(D_PEND)),
                imm: 0,
            })?;
            self.jmp(none)?;
            self.bind(starved)?;
            self.e(Inst::MovImm {
                w: B64,
                dst: Rm::Mem(abs(D_PEND)),
                imm: 1,
            })?;
            self.jmp(none)?;
            self.bind(got)?;
            self.st(Mem::at(RBP, -8), RAX)?;
            self.mov(RDX, RAX)?;
            self.mov(R8, RAX)?;
            // ponytail: a failed epoll_ctl is ignored; the connection then
            // never reads as ready and ends at its deadline.
            self.epoll_add(EPOLLIN)?;
            self.ld(RAX, Mem::at(RBP, -8))?;
            epilogue(self)?;
            self.bind(none)?;
            self.imm(RAX, -1)?;
            epilogue(self)?;
            self.bind(never)?;
            self.imm(RAX, -2)?;
            epilogue(self)?;
        }
        if let Some(&l) = self.rt.get("net_try_recv") {
            let (top, done, eof) = (self.a.label(), self.a.label(), self.a.label());
            self.bind(l)?;
            prologue(self, 0)?;
            self.e(Inst::AluImm {
                op: AluOp::Cmp,
                w: B64,
                dst: Rm::Mem(arg(2)),
                imm: 0,
            })?;
            self.jcc(Cc::E, proto)?; // cap 0 would read as end of stream
            self.bind(top)?;
            self.ld(RDI, arg(0))?;
            self.ld(RSI, arg(1))?;
            self.ld(RDX, arg(2))?;
            self.sys(0)?; // read
            self.test(RAX)?;
            self.jcc(Cc::Ns, done)?;
            self.alu_imm(AluOp::Cmp, RAX, -4)?;
            self.jcc(Cc::E, top)?;
            self.alu_imm(AluOp::Cmp, RAX, -9)?;
            self.jcc(Cc::E, proto)?; // EBADF: not open
            self.alu_imm(AluOp::Cmp, RAX, -11)?;
            self.jcc(Cc::Ne, eof)?; // a reset or other error ends the stream
            self.imm(RAX, -1)?;
            self.jmp(done)?;
            self.bind(eof)?;
            self.imm(RAX, 0)?;
            self.bind(done)?;
            epilogue(self)?;
        }
        if let Some(&l) = self.rt.get("net_send") {
            // write until all `len` bytes are sent; the count sent is at [rbp - 8].
            let (top, done) = (self.a.label(), self.a.label());
            self.bind(l)?;
            prologue(self, 16)?;
            self.e(Inst::MovImm {
                w: B64,
                dst: Rm::Mem(Mem::at(RBP, -8)),
                imm: 0,
            })?;
            self.bind(top)?;
            self.ld(RDX, arg(2))?;
            self.e(Inst::AluLoad {
                op: AluOp::Sub,
                w: B64,
                dst: RDX,
                src: Mem::at(RBP, -8),
            })?;
            self.jcc(Cc::E, done)?;
            self.ld(RSI, arg(1))?;
            self.e(Inst::AluLoad {
                op: AluOp::Add,
                w: B64,
                dst: RSI,
                src: Mem::at(RBP, -8),
            })?;
            self.ld(RDI, arg(0))?;
            self.sys(1)?; // write
            self.test(RAX)?;
            let err = self.a.label();
            self.jcc(Cc::Le, err)?;
            self.e(Inst::Alu {
                op: AluOp::Add,
                w: B64,
                dst: Rm::Mem(Mem::at(RBP, -8)),
                src: RAX,
            })?;
            self.jmp(top)?;
            self.bind(err)?;
            self.alu_imm(AluOp::Cmp, RAX, -4)?;
            self.jcc(Cc::E, top)?;
            self.alu_imm(AluOp::Cmp, RAX, -9)?;
            self.jcc(Cc::E, proto)?; // EBADF: not open
            // EAGAIN (a full socket buffer): poll(fd, POLLOUT, 1000 ms) and write
            // the rest, so the write completes as on the interpreter.
            // ponytail: this blocks the whole loop while one peer does not read.
            self.alu_imm(AluOp::Cmp, RAX, -11)?;
            self.jcc(Cc::Ne, done)?; // EPIPE, a reset: the peer is gone
            self.ld(RAX, arg(0))?;
            self.e(Inst::Mov {
                w: B32,
                dst: Rm::Mem(Mem::at(RBP, -16)),
                src: RAX,
            })?;
            self.e(Inst::MovImm {
                w: B32,
                dst: Rm::Mem(Mem::at(RBP, -12)),
                imm: 4, // events POLLOUT, revents 0
            })?;
            self.e(Inst::Lea {
                dst: RDI,
                src: Mem::at(RBP, -16),
            })?;
            self.imm(RSI, 1)?;
            self.imm(RDX, 1000)?;
            self.sys(7)?; // poll
            self.jmp(top)?;
            self.bind(done)?;
            self.ld(RAX, Mem::at(RBP, -8))?;
            epilogue(self)?;
        }
        if let Some(&l) = self.rt.get("net_close") {
            // A plain close: a stalled peer must not hold the event loop, as a
            // lingering close would. close also removes the fd from the epoll set.
            self.bind(l)?;
            self.ld(RDI, Mem::at(RSP, 8))?;
            self.sys(3)?;
            self.alu_imm(AluOp::Cmp, RAX, -9)?;
            self.jcc(Cc::E, proto)?; // EBADF: closed twice, or never open
            self.e(Inst::Ret)?;
        }
        self.bind(proto)?;
        self.trap_with(D_PROTO, PROTO.len())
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
        Ok(match op {
            Op::Const(t, _) => t.clone(),
            Op::Bin(_, _, a, b) => {
                get(b)?;
                get(a)?.clone()
            }
            Op::Not(a) | Op::FNeg(a) => get(a)?.clone(),
            Op::FBin(_, a, b) => {
                get(b)?;
                get(a)?.clone()
            }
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
                // buffer: a `&str` field holds either (spec/ir-v0.md section 2, `rodata`).
                let rodata = self.m.globals.iter().any(|x| &x.name == g && x.is_rodata());
                Ty::Ptr {
                    volatile: false,
                    pointee: Box::new(t.clone()),
                    space: if rodata {
                        onuri_interp::ir::Space::Private
                    } else {
                        onuri_interp::ir::Space::Global
                    },
                }
            }
            Op::StackAlloc(t) => Ty::Ptr {
                volatile: false,
                pointee: Box::new(t.clone()),
                space: onuri_interp::ir::Space::Private,
            },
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
            Op::HeapAlloc(t) => Ty::Ptr {
                volatile: false,
                pointee: Box::new(t.clone()),
                space: onuri_interp::ir::Space::Private,
            },
            Op::HeapTryAllocN(_, n, d) => {
                int(get(n)?)?;
                pointee(get(d)?)?;
                Ty::Bool
            }
            Op::HeapAllocN(t, n) => {
                int(get(n)?)?;
                Ty::Ptr {
                    volatile: false,
                    pointee: Box::new(t.clone()),
                    space: onuri_interp::ir::Space::Private,
                }
            }
            Op::HeapFree(p) => {
                pointee(get(p)?)?;
                Ty::Unit
            }
            Op::VolatileLoad(_) | Op::VolatileStore(..) | Op::IntToPtr(..) => {
                return Err(
                    "volatile access and inttoptr are not supported by the x86-64 backend".into(),
                );
            }
            Op::GpuLocalId(_) | Op::GpuWorkgroupId(_) | Op::GpuBarrier | Op::GpuSharedAlloc(_) => {
                return Err("gpu.* instructions are not supported by the x86-64 backend".into());
            }
            Op::FuncAddr(_) | Op::CallIndirect(..) | Op::FnPtrNull(_) | Op::FnPtrIsNull(_) => {
                return Err("function pointers are not supported by the x86-64 backend".into());
            }
        })
    }

    fn func(&mut self, f: &Func) -> R<()> {
        let ty = self.types(f)?;
        // Slots: parameters live in the caller's argument area.
        let mut slot: HashMap<String, i32> = HashMap::new();
        for (i, (p, _)) in f.params.iter().enumerate() {
            slot.insert(p.clone(), 16 + 8 * i as i32);
        }
        // Frame offsets below RBP, in i64 so that no step wraps; the whole frame must fit the
        // i32 displacement of `sub rsp` and of every slot access.
        let mut next = 0i64;
        let mut alloc = |slot: &mut HashMap<String, i64>, n: &str| {
            slot.entry(n.to_string()).or_insert_with(|| {
                next -= 8;
                next
            });
        };
        let mut wide: HashMap<String, i64> = HashMap::new();
        for (bi, b) in f.blocks.iter().enumerate() {
            // The entry block's parameters, when present, restate the function's (spec/ir-v0.md
            // section 8): they are the caller's argument slots above, not new values. A frame
            // slot for them would shadow the argument and read as garbage.
            if bi > 0 {
                for (p, _) in &b.params {
                    alloc(&mut wide, p);
                }
            }
            for i in &b.insts {
                if let Some(d) = &i.dest {
                    alloc(&mut wide, d);
                }
            }
        }
        let mut regions_wide = HashMap::new();
        for (bi, b) in f.blocks.iter().enumerate() {
            for (ii, i) in b.insts.iter().enumerate() {
                if let Op::StackAlloc(t) = &i.op {
                    let size = size(t)
                        .checked_next_multiple_of(8)
                        .and_then(|s| i64::try_from(s).ok())
                        .filter(|s| *s <= MAX_FRAME)
                        .ok_or_else(|| {
                            format!(
                                "line {}: a stack frame over {MAX_FRAME} bytes (stack.alloc of {} bytes)",
                                i.line,
                                size(t)
                            )
                        })?;
                    next -= size;
                    if -next > MAX_FRAME {
                        return Err(format!(
                            "line {}: a stack frame over {MAX_FRAME} bytes: its locals take {} bytes",
                            i.line, -next
                        ));
                    }
                    regions_wide.insert((bi, ii), next);
                }
            }
        }
        let frame = (-(next - 16) + 15) / 16 * 16;
        if frame > MAX_FRAME {
            // `lower` names the function.
            return Err(format!(
                "a stack frame of {frame} bytes is over {MAX_FRAME} bytes"
            ));
        }
        // Every offset is now within -MAX_FRAME..0.
        let narrow = |v: i64| i32::try_from(v).expect("checked against MAX_FRAME");
        for (k, v) in wide {
            slot.insert(k, narrow(v));
        }
        let regions: HashMap<(usize, usize), i32> = regions_wide
            .into_iter()
            .map(|(k, v)| (k, narrow(v)))
            .collect();
        let s1 = narrow(next - 8);
        let s2 = narrow(next - 16);
        let size = narrow(frame);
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
            s1,
            s2,
        };

        let labels: HashMap<&str, Label> = f
            .blocks
            .iter()
            .map(|b| (b.label.as_str(), self.a.label()))
            .collect();
        self.bind(self.fns[&f.name])?;
        self.e(Inst::Push(RBP))?;
        self.mov(RBP, RSP)?;
        self.sub_rsp(size)?;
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
                Term::Trap(_) => self.jmp(self.trap)?,
                Term::Ret(v) => {
                    if let Some(v) = v {
                        self.ld(RAX, fr.at(v)?)?;
                    }
                    self.mov(RSP, RBP)?;
                    self.e(Inst::Pop(RBP))?;
                    self.e(Inst::Ret)?;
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
                    self.ld(RAX, fr.at(c)?)?;
                    self.e(Inst::Test {
                        w: B64,
                        dst: Rm::Reg(RAX),
                        src: RAX,
                    })?;
                    self.jcc(Cc::E, other)?;
                    self.jump(&fr, ta, &tps, tlab)?;
                    self.bind(other)?;
                    self.jump(&fr, ea, &eps, elab)?;
                }
                Term::Switch(v, (dl, da), cases) => {
                    // A compare chain, O(cases): a jump table can replace it if dense switches get hot.
                    // Values are canonical (extended by their type) in 64 bits, so
                    // each literal is compared as its canonical 64-bit form.
                    let t = fr.ty(v)?.clone();
                    self.ld(RAX, fr.at(v)?)?;
                    for (k, (l, a)) in cases {
                        let k = lit_bits(&t, Lit::Int(*k)).ok_or_else(|| {
                            format!("line {line}: case {k} does not fit the switch type")
                        })?;
                        let (lab, ps) = target(l)?;
                        let next = self.a.label();
                        self.imm(RCX, k)?;
                        self.alu(AluOp::Cmp, RAX, RCX)?;
                        self.jcc(Cc::Ne, next)?;
                        self.jump(&fr, a, &ps, lab)?;
                        self.bind(next)?;
                    }
                    let (lab, ps) = target(dl)?;
                    self.jump(&fr, da, &ps, lab)?;
                }
            }
        }
        Ok(())
    }

    /// Copies `args` to the block parameters `ps` (through the stack, so a
    /// permutation of the same values is safe) and jumps to `l`.
    fn jump(&mut self, fr: &Frame, args: &[String], ps: &[String], l: Label) -> R<()> {
        if args.len() != ps.len() {
            return Err(format!("block takes {} argument(s)", ps.len()));
        }
        for a in args {
            self.ld(RAX, fr.at(a)?)?;
            self.e(Inst::Push(RAX))?;
        }
        for p in ps.iter().rev() {
            self.e(Inst::Pop(RAX))?;
            self.st(fr.at(p)?, RAX)?;
        }
        self.jmp(l)
    }

    fn inst(&mut self, fr: &Frame, op: &Op, dest: Option<&str>, region: Option<i32>) -> R<()> {
        // Most instructions leave their result in RAX.
        match op {
            Op::Const(t, l) => {
                let v =
                    lit_bits(t, *l).ok_or_else(|| format!("literal {l:?} does not fit {t:?}"))?;
                self.imm(RAX, v)?;
            }
            Op::Bin(op, ovf, a, b) => self.bin(fr, *op, *ovf, a, b)?,
            Op::Not(a) => {
                self.ld(RAX, fr.at(a)?)?;
                match fr.ty(a)? {
                    Ty::Bool => self.alu_imm(AluOp::Xor, RAX, 1)?,
                    t => {
                        let (s, bits) = int(t)?;
                        self.e(Inst::Unary {
                            op: UnOp::Not,
                            w: B64,
                            dst: Rm::Reg(RAX),
                        })?;
                        self.norm(RAX, s, bits)?;
                    }
                }
            }
            Op::Cmp(c, a, b) => self.cmp(fr, *c, a, b)?,
            Op::Zext(t, a) | Op::Sext(t, a) | Op::Trunc(t, a) => {
                let (s, bits) = int(t)?;
                self.ld(RAX, fr.at(a)?)?;
                let src = fr.ty(a)?;
                if src != &Ty::Bool {
                    let (_, sb) = int(src)?;
                    // zext extends the source's bits with zeros. Like the
                    // interpreter, sext extends by the source's own signedness,
                    // which the canonical form already did.
                    if matches!(op, Op::Zext(..)) {
                        self.norm(RAX, false, sb)?;
                    }
                }
                self.norm(RAX, s, bits)?;
            }
            Op::ElemAddr(p, i) => {
                let e = match pointee(fr.ty(p)?)? {
                    Ty::Array(e, _) => size(e),
                    t => size(t),
                };
                self.ld(RAX, fr.at(p)?)?;
                // The index is canonical (sign- or zero-extended by its type), so a
                // negative signed index moves backwards, as in the interpreter.
                self.ld(RCX, fr.at(i)?)?;
                if e != 1 {
                    self.imm(RDX, e as i64)?;
                    self.e(Inst::Imul {
                        w: B64,
                        dst: RCX,
                        src: Rm::Reg(RDX),
                    })?;
                }
                self.alu(AluOp::Add, RAX, RCX)?;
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
                self.ld(RAX, fr.at(p)?)?;
                // An offset past i32 (a field of a huge heap object) is added from a register.
                match i32::try_from(off) {
                    Ok(o) => self.alu_imm(AluOp::Add, RAX, o)?,
                    Err(_) => {
                        let o = i64::try_from(off).map_err(|_| "field offset too large")?;
                        self.imm(RCX, o)?;
                        self.alu(AluOp::Add, RAX, RCX)?;
                    }
                }
            }
            Op::GlobalAddr(g) => {
                let addr = self.globals[g].0;
                self.imm(RAX, addr as i64)?;
            }
            Op::StackAlloc(_) => self.e(Inst::Lea {
                dst: RAX,
                src: Mem::at(RBP, region.expect("region for every stack.alloc")),
            })?,
            Op::Load(p) | Op::AtomicLoad(p) => {
                let t = pointee(fr.ty(p)?)?.clone();
                self.ld(RCX, fr.at(p)?)?;
                self.load_mem(RAX, Mem::at(RCX, 0), &t)?;
            }
            Op::Store(p, v) | Op::AtomicStore(p, v) => {
                let t = fr.ty(v)?.clone();
                // Address spaces aside: CPU memory is flat (a `global` pointer into a `private`
                // pointer field, as for a view of a `global var` stored in a holder).
                if !onuri_interp::check::same_but_space(pointee(fr.ty(p)?)?, &t) {
                    return Err("store: value type does not match the pointer".into());
                }
                self.ld(RCX, fr.at(p)?)?;
                self.ld(RAX, fr.at(v)?)?;
                self.store_mem(Mem::at(RCX, 0), RAX, &t)?;
                if matches!(op, Op::AtomicStore(..)) {
                    self.e(Inst::Mfence)?;
                }
            }
            Op::AtomicAdd { ptr, val, .. } => self.atomic_add(fr, ptr, val)?,
            Op::CopyBytes(d, s, n) => self.copy(fr, d, s, n)?,
            Op::BoundsCheck(i, n) => {
                int(fr.ty(i)?)?;
                int(fr.ty(n)?)?;
                self.ld(RAX, fr.at(i)?)?;
                self.ld(RCX, fr.at(n)?)?;
                self.alu(AluOp::Cmp, RAX, RCX)?;
                self.jcc(Cc::Ae, self.trap)?;
            }
            Op::Call(f, args) => {
                let g = self
                    .m
                    .func(f)
                    .ok_or_else(|| format!("unknown function {f}"))?;
                if g.params.len() != args.len() {
                    return Err(format!("{f} takes {} argument(s)", g.params.len()));
                }
                let l = self.fns[f.as_str()];
                self.call_with(fr, args, l)?;
            }
            Op::CallExtern(f, args) => {
                let (Some(&l), Some(e)) = (self.rt.get(f.trim_start_matches('@')), self.m.ext(f))
                else {
                    return Err(format!("call_extern {f}: not an extern"));
                };
                if e.params.len() != args.len() {
                    return Err(format!("{f} takes {} argument(s)", e.params.len()));
                }
                self.call_with(fr, args, l)?;
            }
            Op::CriticalEnter | Op::CriticalExit => {}
            Op::FBin(o, a, b) => {
                let p = fp(fr.ty(a)?)?;
                self.e(Inst::SseMov {
                    fp: p,
                    dst: xmm(0),
                    src: XRm::Mem(fr.at(a)?),
                })?;
                let op = match o {
                    FOp::Add => SseOp::Add,
                    FOp::Sub => SseOp::Sub,
                    FOp::Mul => SseOp::Mul,
                    FOp::Div => SseOp::Div,
                };
                self.e(Inst::SseArith {
                    op,
                    fp: p,
                    dst: xmm(0),
                    src: XRm::Mem(fr.at(b)?),
                })?;
                return self.store_xmm(fr, p, dest);
            }
            Op::FNeg(a) => {
                let p = fp(fr.ty(a)?)?;
                self.ld(RAX, fr.at(a)?)?;
                if p == Fp::F64 {
                    self.imm(RCX, i64::MIN)?;
                    self.alu(AluOp::Xor, RAX, RCX)?;
                } else {
                    self.e(Inst::AluImm {
                        op: AluOp::Xor,
                        w: B32,
                        dst: Rm::Reg(RAX),
                        imm: i32::MIN,
                    })?;
                }
            }
            Op::FCvt(t, a) => return self.fcvt(fr, t, a, dest),
            Op::HeapAlloc(t) => {
                // Sizes beyond any address space fail like a failed mmap.
                match size(t).max(8).checked_next_multiple_of(8) {
                    Some(n) if n < 1 << 46 => {
                        self.imm(RDI, n as i64)?;
                        self.call(self.rt["heap.alloc"])?;
                    }
                    _ => self.jmp(self.rt["heap.oom"])?,
                }
            }
            Op::HeapAllocN(t, n) => {
                // n * size, rounded up to 8 and at least 8; a size past 2^46 fails like a
                // failed mmap (RFC-0007 F3).
                let sz = size(t).max(1);
                let ok = self.a.label();
                self.ld(RDI, fr.at(n)?)?;
                self.imm(RCX, ((1u64 << 46) / sz) as i64)?;
                self.alu(AluOp::Cmp, RDI, RCX)?;
                self.jcc(Cc::A, self.rt["heap.oom"])?;
                if sz != 1 {
                    self.imm(RCX, sz as i64)?;
                    self.e(Inst::Imul {
                        w: B64,
                        dst: RDI,
                        src: Rm::Reg(RCX),
                    })?;
                }
                self.alu_imm(AluOp::Add, RDI, 7)?;
                self.alu_imm(AluOp::And, RDI, -8)?;
                self.alu_imm(AluOp::Cmp, RDI, 8)?;
                self.jcc(Cc::Ae, ok)?;
                self.imm(RDI, 8)?;
                self.bind(ok)?;
                self.call(self.rt["heap.alloc"])?;
            }
            Op::HeapTryAllocN(t, n, d) => {
                // As `heap.alloc_n`, but a size past 2^46 or a failed mmap gives `false`.
                let sz = size(t).max(1);
                let (ok, fail, done) = (self.a.label(), self.a.label(), self.a.label());
                self.ld(RDI, fr.at(n)?)?;
                self.imm(RCX, ((1u64 << 46) / sz) as i64)?;
                self.alu(AluOp::Cmp, RDI, RCX)?;
                self.jcc(Cc::A, fail)?;
                if sz != 1 {
                    self.imm(RCX, sz as i64)?;
                    self.e(Inst::Imul {
                        w: B64,
                        dst: RDI,
                        src: Rm::Reg(RCX),
                    })?;
                }
                self.alu_imm(AluOp::Add, RDI, 7)?;
                self.alu_imm(AluOp::And, RDI, -8)?;
                self.alu_imm(AluOp::Cmp, RDI, 8)?;
                self.jcc(Cc::Ae, ok)?;
                self.imm(RDI, 8)?;
                self.bind(ok)?;
                let flag = |v| Inst::MovImm {
                    w: B64,
                    dst: Rm::Mem(abs(D_TRY)),
                    imm: v,
                };
                self.e(flag(1))?;
                self.call(self.rt["heap.alloc"])?;
                self.e(flag(0))?;
                self.test(RAX)?;
                self.jcc(Cc::E, fail)?;
                self.ld(RCX, fr.at(d)?)?;
                self.st(Mem::at(RCX, 0), RAX)?;
                self.imm(RAX, 1)?;
                self.jmp(done)?;
                self.bind(fail)?;
                self.imm(RAX, 0)?;
                self.bind(done)?;
            }
            Op::HeapFree(p) => {
                self.ld(RAX, fr.at(p)?)?;
                self.call(self.rt["heap.free"])?;
            }
            Op::VolatileLoad(_)
            | Op::VolatileStore(..)
            | Op::IntToPtr(..)
            | Op::GpuLocalId(_)
            | Op::GpuWorkgroupId(_)
            | Op::GpuBarrier
            | Op::GpuSharedAlloc(_)
            | Op::FuncAddr(_)
            | Op::CallIndirect(..)
            | Op::FnPtrNull(_)
            | Op::FnPtrIsNull(_) => unreachable!("rejected by types()"),
        }
        if let Some(d) = dest {
            self.st(fr.at(d)?, RAX)?;
        }
        Ok(())
    }

    fn store_xmm(&mut self, fr: &Frame, p: Fp, dest: Option<&str>) -> R<()> {
        match dest {
            Some(d) => self.e(Inst::SseStore {
                fp: p,
                dst: fr.at(d)?,
                src: xmm(0),
            }),
            None => Ok(()),
        }
    }

    fn call_with(&mut self, fr: &Frame, args: &[String], l: Label) -> R<()> {
        let space = (8 * args.len() as i32 + 15) / 16 * 16;
        if space > 0 {
            self.sub_rsp(space)?;
        }
        for (i, a) in args.iter().enumerate() {
            self.ld(RAX, fr.at(a)?)?;
            self.st(Mem::at(RSP, 8 * i as i32), RAX)?;
        }
        self.call(l)?;
        if space > 0 {
            self.alu_imm(AluOp::Add, RSP, space)?;
        }
        Ok(())
    }

    fn bin(&mut self, fr: &Frame, op: BinOp, ovf: Option<Overflow>, a: &str, b: &str) -> R<()> {
        let t = fr.ty(a)?.clone();
        if fr.ty(b)? != &t {
            return Err("operand types do not match".into());
        }
        self.ld(RAX, fr.at(a)?)?;
        self.ld(RCX, fr.at(b)?)?;
        let logic = match op {
            BinOp::And => Some(AluOp::And),
            BinOp::Or => Some(AluOp::Or),
            BinOp::Xor => Some(AluOp::Xor),
            _ => None,
        };
        if let Some(o) = logic {
            // Bitwise ops keep bools 0/1 and integers canonical.
            if t != Ty::Bool {
                int(&t)?;
            }
            return self.alu(o, RAX, RCX);
        }
        let (signed, bits) = int(&t)?;
        let trap = ovf == Some(Overflow::Trap);
        match op {
            BinOp::And | BinOp::Or | BinOp::Xor => unreachable!(),
            BinOp::Add | BinOp::Sub => {
                let o = if op == BinOp::Add {
                    AluOp::Add
                } else {
                    AluOp::Sub
                };
                self.alu(o, RAX, RCX)?;
                if trap && bits == 64 {
                    self.jcc(if signed { Cc::O } else { Cc::B }, self.trap)?;
                }
            }
            BinOp::Mul => {
                if trap && bits == 64 && !signed {
                    self.e(Inst::Unary {
                        op: UnOp::Mul,
                        w: B64,
                        dst: Rm::Reg(RCX),
                    })?;
                } else {
                    self.e(Inst::Imul {
                        w: B64,
                        dst: RAX,
                        src: Rm::Reg(RCX),
                    })?;
                }
                if trap && bits == 64 {
                    self.jcc(Cc::O, self.trap)?;
                }
            }
            BinOp::Div | BinOp::Rem => {
                self.e(Inst::Test {
                    w: B64,
                    dst: Rm::Reg(RCX),
                    src: RCX,
                })?;
                self.jcc(Cc::E, self.trap)?;
                if signed {
                    // x / -1 is -x (idiv would fault on MIN / -1); x % -1 is 0.
                    let (normal, done) = (self.a.label(), self.a.label());
                    self.alu_imm(AluOp::Cmp, RCX, -1)?;
                    self.jcc(Cc::Ne, normal)?;
                    if op == BinOp::Div {
                        self.e(Inst::Unary {
                            op: UnOp::Neg,
                            w: B64,
                            dst: Rm::Reg(RAX),
                        })?;
                        if trap && bits == 64 {
                            self.jcc(Cc::O, self.trap)?;
                        }
                    } else {
                        self.imm(RAX, 0)?;
                    }
                    self.jmp(done)?;
                    self.bind(normal)?;
                    self.e(Inst::Cqo)?;
                    self.e(Inst::Unary {
                        op: UnOp::Idiv,
                        w: B64,
                        dst: Rm::Reg(RCX),
                    })?;
                    if op == BinOp::Rem {
                        self.mov(RAX, RDX)?;
                    }
                    self.bind(done)?;
                } else {
                    self.imm(RDX, 0)?;
                    self.e(Inst::Unary {
                        op: UnOp::Div,
                        w: B64,
                        dst: Rm::Reg(RCX),
                    })?;
                    if op == BinOp::Rem {
                        self.mov(RAX, RDX)?;
                    }
                }
            }
            BinOp::Shl | BinOp::Shr => {
                self.alu_imm(AluOp::Cmp, RCX, bits as i32)?;
                self.jcc(Cc::Ae, self.trap)?;
                let s = match (op, signed) {
                    (BinOp::Shl, _) => ShiftOp::Shl,
                    (_, true) => ShiftOp::Sar,
                    _ => ShiftOp::Shr,
                };
                self.e(Inst::Shift {
                    op: s,
                    w: B64,
                    dst: Rm::Reg(RAX),
                })?;
            }
        }
        // RAX holds the exact result (or its low 64 bits for 64-bit types).
        if trap {
            self.check_fit(signed, bits)?;
        }
        self.norm(RAX, signed, bits)
    }

    fn cmp(&mut self, fr: &Frame, c: CmpOp, a: &str, b: &str) -> R<()> {
        let t = fr.ty(a)?.clone();
        if fr.ty(b)? != &t {
            return Err("compared types do not match".into());
        }
        let setcc = |cg: &mut Self, cc: Cc, r: Reg| {
            cg.e(Inst::Setcc {
                cc,
                dst: Rm::Reg(r),
            })
        };
        if let Ty::Float { .. } = t {
            let p = fp(&t)?;
            // a < b is b > a: CF/ZF are clear only when ordered and greater.
            let (x, y) = if matches!(c, CmpOp::Lt | CmpOp::Le) {
                (b, a)
            } else {
                (a, b)
            };
            self.e(Inst::SseMov {
                fp: p,
                dst: xmm(0),
                src: XRm::Mem(fr.at(x)?),
            })?;
            self.e(Inst::Ucomis {
                fp: p,
                a: xmm(0),
                b: XRm::Mem(fr.at(y)?),
            })?;
            match c {
                CmpOp::Eq | CmpOp::Ne => {
                    let (z, par, o) = if c == CmpOp::Eq {
                        (Cc::E, Cc::Np, AluOp::And)
                    } else {
                        (Cc::Ne, Cc::P, AluOp::Or)
                    };
                    setcc(self, z, RAX)?;
                    setcc(self, par, RCX)?;
                    self.e(Inst::Alu {
                        op: o,
                        w: B8,
                        dst: Rm::Reg(RAX),
                        src: RCX,
                    })?;
                }
                CmpOp::Lt | CmpOp::Gt => setcc(self, Cc::A, RAX)?,
                CmpOp::Le | CmpOp::Ge => setcc(self, Cc::Ae, RAX)?,
            }
        } else {
            let signed = match &t {
                Ty::Int { signed, .. } => *signed,
                Ty::Bool if matches!(c, CmpOp::Eq | CmpOp::Ne) => false,
                _ => return Err(format!("cannot compare {t:?}")),
            };
            self.ld(RAX, fr.at(a)?)?;
            self.ld(RCX, fr.at(b)?)?;
            self.alu(AluOp::Cmp, RAX, RCX)?;
            let cc = match (c, signed) {
                (CmpOp::Eq, _) => Cc::E,
                (CmpOp::Ne, _) => Cc::Ne,
                (CmpOp::Lt, true) => Cc::L,
                (CmpOp::Le, true) => Cc::Le,
                (CmpOp::Gt, true) => Cc::G,
                (CmpOp::Ge, true) => Cc::Ge,
                (CmpOp::Lt, false) => Cc::B,
                (CmpOp::Le, false) => Cc::Be,
                (CmpOp::Gt, false) => Cc::A,
                (CmpOp::Ge, false) => Cc::Ae,
            };
            setcc(self, cc, RAX)?;
        }
        self.e(Inst::Movzx {
            w: B32,
            dst: RAX,
            src_w: B8,
            src: Rm::Reg(RAX),
        })
    }

    fn atomic_add(&mut self, fr: &Frame, ptr: &str, val: &str) -> R<()> {
        let t = pointee(fr.ty(ptr)?)?.clone();
        if fr.ty(val)? != &t {
            return Err("atomic.rmw add: value type does not match the pointer".into());
        }
        let w = width(size(&t))?;
        self.ld(RDX, fr.at(ptr)?)?;
        match &t {
            Ty::Int { signed, bits } => {
                self.ld(RAX, fr.at(val)?)?;
                self.e(Inst::LockXadd {
                    w,
                    dst: Mem::at(RDX, 0),
                    src: RAX,
                })?;
                self.norm(RAX, *signed, *bits)
            }
            Ty::Float { .. } => {
                // Compare-and-swap loop on the bits; RAX ends with the old value.
                let p = fp(&t)?;
                let top = self.a.label();
                self.load_mem(RAX, Mem::at(RDX, 0), &t)?;
                self.bind(top)?;
                self.st(Mem::at(RBP, fr.s1), RAX)?;
                self.e(Inst::SseMov {
                    fp: p,
                    dst: xmm(0),
                    src: XRm::Mem(Mem::at(RBP, fr.s1)),
                })?;
                self.e(Inst::SseArith {
                    op: SseOp::Add,
                    fp: p,
                    dst: xmm(0),
                    src: XRm::Mem(fr.at(val)?),
                })?;
                self.e(Inst::SseStore {
                    fp: p,
                    dst: Mem::at(RBP, fr.s2),
                    src: xmm(0),
                })?;
                self.ld(RCX, Mem::at(RBP, fr.s2))?;
                self.e(Inst::LockCmpxchg {
                    w,
                    dst: Mem::at(RDX, 0),
                    src: RCX,
                })?;
                self.jcc(Cc::Ne, top)
            }
            _ => Err(format!("atomic.rmw add on {t:?}")),
        }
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
            self.ld(RCX, fr.at(n)?)?;
            if sizes[0] != 1 {
                self.imm(RDX, sizes[0] as i64)?;
                self.e(Inst::Imul {
                    w: B64,
                    dst: RCX,
                    src: Rm::Reg(RDX),
                })?;
            }
        } else if let Some(&k) = fr.konst.get(n) {
            let bytes: u64 = (0..k.max(0) as usize).map(|j| sizes[j % sizes.len()]).sum();
            self.imm(RCX, bytes as i64)?;
        } else {
            return Err("copy.bytes of mixed-size elements needs a constant count".into());
        }
        let (top, done) = (self.a.label(), self.a.label());
        self.ld(RSI, fr.at(s)?)?;
        self.ld(RDI, fr.at(d)?)?;
        self.bind(top)?;
        self.e(Inst::Test {
            w: B64,
            dst: Rm::Reg(RCX),
            src: RCX,
        })?;
        self.jcc(Cc::E, done)?;
        self.e(Inst::Load {
            w: B8,
            dst: RAX,
            src: Mem::at(RSI, 0),
        })?;
        self.e(Inst::Mov {
            w: B8,
            dst: Rm::Mem(Mem::at(RDI, 0)),
            src: RAX,
        })?;
        self.alu_imm(AluOp::Add, RSI, 1)?;
        self.alu_imm(AluOp::Add, RDI, 1)?;
        self.alu_imm(AluOp::Sub, RCX, 1)?;
        self.jmp(top)?;
        self.bind(done)
    }

    fn fcvt(&mut self, fr: &Frame, t: &Ty, a: &str, dest: Option<&str>) -> R<()> {
        let src = fr.ty(a)?.clone();
        let x0 = xmm(0);
        match (&src, t) {
            (Ty::Float { bits: b1 }, Ty::Float { bits: b2 }) => {
                let (p1, p2) = (fp(&src)?, fp(t)?);
                self.e(Inst::SseMov {
                    fp: p1,
                    dst: x0,
                    src: XRm::Mem(fr.at(a)?),
                })?;
                if b1 != b2 {
                    self.e(Inst::Cvts2s {
                        from: p1,
                        dst: x0,
                        src: XRm::Xmm(x0),
                    })?;
                }
                self.store_xmm(fr, p2, dest)
            }
            (Ty::Int { signed, bits }, Ty::Float { .. }) => {
                let p = fp(t)?;
                if *signed || *bits < 64 {
                    // Every canonical value fits i64: one exact conversion.
                    self.e(Inst::Cvtsi2s {
                        fp: p,
                        w: B64,
                        dst: x0,
                        src: Rm::Mem(fr.at(a)?),
                    })?;
                } else {
                    // u64 >= 2^63: halve keeping the sticky bit, convert, double.
                    let (big, done) = (self.a.label(), self.a.label());
                    self.ld(RAX, fr.at(a)?)?;
                    self.e(Inst::Test {
                        w: B64,
                        dst: Rm::Reg(RAX),
                        src: RAX,
                    })?;
                    self.jcc(Cc::S, big)?;
                    self.e(Inst::Cvtsi2s {
                        fp: p,
                        w: B64,
                        dst: x0,
                        src: Rm::Reg(RAX),
                    })?;
                    self.jmp(done)?;
                    self.bind(big)?;
                    self.mov(RDX, RAX)?;
                    self.alu_imm(AluOp::And, RDX, 1)?;
                    self.imm(RCX, 1)?;
                    self.e(Inst::Shift {
                        op: ShiftOp::Shr,
                        w: B64,
                        dst: Rm::Reg(RAX),
                    })?;
                    self.alu(AluOp::Or, RAX, RDX)?;
                    self.e(Inst::Cvtsi2s {
                        fp: p,
                        w: B64,
                        dst: x0,
                        src: Rm::Reg(RAX),
                    })?;
                    self.e(Inst::SseArith {
                        op: SseOp::Add,
                        fp: p,
                        dst: x0,
                        src: XRm::Xmm(x0),
                    })?;
                    self.bind(done)?;
                }
                self.store_xmm(fr, p, dest)
            }
            (Ty::Float { .. }, Ty::Int { signed, bits }) => {
                let p = fp(&src)?;
                let f32 = p == Fp::F32;
                self.e(Inst::SseMov {
                    fp: p,
                    dst: x0,
                    src: XRm::Mem(fr.at(a)?),
                })?;
                let cvt = |cg: &mut Self| {
                    cg.e(Inst::Cvtts2si {
                        fp: p,
                        w: B64,
                        dst: RAX,
                        src: XRm::Xmm(x0),
                    })
                };
                // Loads the float constant with these bits into XMM1.
                let fconst = |cg: &mut Self, b32: i64, b64: i64| {
                    cg.imm(RCX, if f32 { b32 } else { b64 })?;
                    cg.st(Mem::at(RBP, fr.s1), RCX)?;
                    cg.e(Inst::SseMov {
                        fp: p,
                        dst: xmm(1),
                        src: XRm::Mem(Mem::at(RBP, fr.s1)),
                    })
                };
                if *bits < 64 {
                    // In-range values convert exactly; NaN and huge values give
                    // i64::MIN, which fits no narrower type.
                    cvt(self)?;
                    self.check_fit(*signed, *bits)?;
                } else if *signed {
                    // i64::MIN is also the "invalid" result: valid only for -2^63.
                    let ok = self.a.label();
                    cvt(self)?;
                    self.imm(RCX, i64::MIN)?;
                    self.alu(AluOp::Cmp, RAX, RCX)?;
                    self.jcc(Cc::Ne, ok)?;
                    fconst(self, 0xDF00_0000, 0xC3E0_0000_0000_0000u64 as i64)?;
                    self.e(Inst::Ucomis {
                        fp: p,
                        a: x0,
                        b: XRm::Xmm(xmm(1)),
                    })?;
                    self.jcc(Cc::P, self.trap)?;
                    self.jcc(Cc::Ne, self.trap)?;
                    self.bind(ok)?;
                } else {
                    let (big, done) = (self.a.label(), self.a.label());
                    self.e(Inst::Ucomis {
                        fp: p,
                        a: x0,
                        b: XRm::Xmm(x0),
                    })?;
                    self.jcc(Cc::P, self.trap)?;
                    fconst(self, 0x5F00_0000, 0x43E0_0000_0000_0000)?; // 2^63
                    self.e(Inst::Ucomis {
                        fp: p,
                        a: x0,
                        b: XRm::Xmm(xmm(1)),
                    })?;
                    self.jcc(Cc::Ae, big)?;
                    cvt(self)?;
                    self.e(Inst::Test {
                        w: B64,
                        dst: Rm::Reg(RAX),
                        src: RAX,
                    })?;
                    self.jcc(Cc::S, self.trap)?;
                    self.jmp(done)?;
                    self.bind(big)?;
                    self.e(Inst::SseArith {
                        op: SseOp::Sub,
                        fp: p,
                        dst: x0,
                        src: XRm::Xmm(xmm(1)),
                    })?;
                    cvt(self)?;
                    self.e(Inst::Test {
                        w: B64,
                        dst: Rm::Reg(RAX),
                        src: RAX,
                    })?;
                    self.jcc(Cc::S, self.trap)?;
                    self.imm(RCX, i64::MIN)?;
                    self.alu(AluOp::Xor, RAX, RCX)?;
                    self.bind(done)?;
                }
                self.norm(RAX, *signed, *bits)?;
                match dest {
                    Some(d) => self.st(fr.at(d)?, RAX),
                    None => Ok(()),
                }
            }
            _ => Err(format!("fcvt from {src:?} to {t:?} is not supported")),
        }
    }
}
