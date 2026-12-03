//! The native test host's AArch64 side (criterion 1b), assembled here with `cg_a64::asm` and
//! written with `cg_a64::elf_so`: no C compiler, linker or other outside build tool
//! (CONSTITUTION 2.1). Built on any machine; it runs on an arm64 Linux machine (the
//! `a64-native` CI job), or under `qemu-aarch64`.
//!
//! - **The host** is a position-independent executable (`ET_DYN` with an entry point) whose
//!   one `DT_NEEDED` is the Onuri library under test. The system's dynamic loader runs it
//!   (`ld-linux-aarch64.so.1 --library-path DIR host`): the loader maps the library and its
//!   own `DT_NEEDED` stubs, binds every import (`DF_BIND_NOW`), and resolves the host's one
//!   import, `ANativeActivity_onCreate`, through a GOT slot (`R_AARCH64_GLOB_DAT`), as
//!   `dlsym` would.
//! - **The stub libraries** `libandroid.so`, `liblog.so` and `libc.so` define every function
//!   of the platform model (`onuri_interp::native_activity::SIGNATURES`), each under its
//!   NDK library's `DT_SONAME`. A stub does no platform work itself: it sends its arguments
//!   to the test process, which runs the same model the interpreter and a64-sim run, and
//!   returns the model's answer. So all three traces come from one model.
//!
//! Every object holds a copy of the same small engine that speaks the protocol below on its
//! standard input and output. The test process drives it:
//! - `CALL` calls a library function with a hostile but conforming register state: junk in
//!   X8–X17, in X18 and in the callee-saved X19–X28 and D8–D15, all checked after the call,
//!   as is SP. `int` arguments come with junk above bit 31 from the test process.
//! - A stub, when the library calls it, reports its SP (16-byte alignment is checked before
//!   the stub touches the stack), its thread id (`gettid`) and X18, waits for the answer
//!   while it serves memory requests, and returns junk in X1–X17, in the upper half of an
//!   `int` result, and in every caller-saved vector register.
//! - `THREAD` runs a start routine on a new thread (`clone` with the flags `pthread_create`
//!   uses) with a stack of its own, and waits for it to exit (`CLONE_CHILD_CLEARTID` and a
//!   futex), so the background thread is a real one with its own id, while the order of
//!   events stays the one the script asks for.
//! - `READ`, `WRITE`, `MAP` and `UNMAP` reach the host's C memory (the activity, the callback
//!   table, window pixels) and the program's memory (out-parameters, log strings). A freed
//!   region is unmapped, so a later access by the library is a real fault.

#![allow(dead_code)]

use cg_a64::alias;
use cg_a64::asm::{Asm, Label};
use cg_a64::elf_so::{
    Export, Import, Loc, Reloc, RelocKind, SharedObject, SymKind, Target, write_so,
};
use cg_a64::{
    AddSub, Addr, Barrier, Cond, FpSize, Inst, LogicOp, MemOp, PairMode, PairOp, Reg, Shift, VReg,
    Width,
};

use onuri_interp::native_activity::{SIGNATURES, library};

/// The protocol: every message is 16 little-endian 64-bit words; `READ` is answered with the
/// raw bytes and `WRITE` is followed by them.
pub mod proto {
    pub const WORDS: usize = 16;
    pub const MSG: usize = 8 * WORDS;
    // From the host process.
    pub const HELLO: u64 = 1;
    pub const IMPORT: u64 = 2;
    pub const DONE: u64 = 3;
    pub const ACK: u64 = 5;
    // To the host process.
    pub const CALL: u64 = 1;
    pub const READ: u64 = 2;
    pub const WRITE: u64 = 3;
    pub const MAP: u64 = 4;
    pub const UNMAP: u64 = 5;
    pub const RET: u64 = 6;
    pub const THREAD: u64 = 7;
    pub const EXIT: u64 = 8;
    /// The most bytes one `READ` or `WRITE` carries.
    pub const DATA_MAX: u64 = 4096;
    /// Junk the host leaves in registers the callee must not trust or must keep.
    pub const JUNK: u64 = 0x5a5a_a5a5_0000_0000;
    /// The value of X18 (the platform register, which Android reserves) during every call.
    pub const X18: u64 = 0x1818_5a5a_a5a5_1818;
    /// The junk in callee-saved X`k` (19..=28) and D`k` (8..=15) during a call.
    pub const fn jx(k: u64) -> u64 {
        JUNK | k << 8 | 0x5
    }
    pub const fn jd(k: u64) -> u64 {
        JUNK | k << 12 | 0xd
    }
    /// `DONE`'s flags: bit `k - 19` for X`k` (19..=28), bit `10 + k - 8` for D`k`, bit 18
    /// for X18, bit 19 for SP.
    pub fn flag_names(flags: u64) -> Vec<String> {
        let mut out = Vec::new();
        for k in 19..=28 {
            if flags >> (k - 19) & 1 != 0 {
                out.push(format!("x{k}"));
            }
        }
        for k in 8..=15 {
            if flags >> (10 + k - 8) & 1 != 0 {
                out.push(format!("d{k}"));
            }
        }
        if flags >> 18 & 1 != 0 {
            out.push("x18".into());
        }
        if flags >> 19 & 1 != 0 {
            out.push("sp".into());
        }
        out
    }
    /// `MAP` flags: `MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE`.
    pub const MAP_FLAGS: u64 = 0x2 | 0x20 | 0x10_0000;
}

use proto::*;

// `.bss` of every object.
const OUT: u32 = 0x0;
const IN: u32 = 0x80;
/// The background thread's id, set by the kernel and cleared when it exits (a futex word).
const TID: u32 = 0x100;
const TRES: u32 = 0x108;
const TSTART: u32 = 0x110;
const TARG: u32 = 0x118;
const TIDCOPY: u32 = 0x120;
const SAVED_SP: u32 = 0x128;
/// The background thread's SP at its start, and the registers it broke (`DONE` flags).
const TSP: u32 = 0x130;
const TFLAGS: u32 = 0x138;
const DATA: u32 = 0x200;
const STACK_TOP: u64 = 0x12000;
const BSS: u64 = 0x12000;

/// `clone` flags of a thread: `CLONE_VM | CLONE_FS | CLONE_FILES | CLONE_SIGHAND |
/// CLONE_THREAD | CLONE_SYSVSEM | CLONE_PARENT_SETTID | CLONE_CHILD_CLEARTID`.
const CLONE_THREAD_FLAGS: u64 =
    0x100 | 0x200 | 0x400 | 0x800 | 0x1_0000 | 0x4_0000 | 0x10_0000 | 0x20_0000;

// Linux system call numbers (arm64).
const SYS_READ: u64 = 63;
const SYS_WRITE: u64 = 64;
const SYS_EXIT: u64 = 93;
const SYS_EXIT_GROUP: u64 = 94;
const SYS_FUTEX: u64 = 98;
const SYS_GETTID: u64 = 178;
const SYS_MUNMAP: u64 = 215;
const SYS_CLONE: u64 = 220;
const SYS_MMAP: u64 = 222;

/// Exit statuses of the host process when the protocol breaks.
pub const EXIT_PARENT_GONE: i32 = 70;
pub const EXIT_TOP_RET: i32 = 72;
pub const EXIT_BAD_CMD: i32 = 73;
pub const EXIT_CLONE: i32 = 74;
pub const EXIT_MISALIGNED: i32 = 75;

const fn x(n: u8) -> Reg {
    match Reg::x(n) {
        Some(r) => r,
        None => panic!("register"),
    }
}

const fn d(n: u8) -> VReg {
    match VReg::new(n) {
        Some(r) => r,
        None => panic!("register"),
    }
}

/// An assembler with the relocations `elf_so` resolves.
struct G {
    a: Asm,
    relocs: Vec<Reloc>,
}

impl G {
    fn new() -> G {
        G {
            a: Asm::new(),
            relocs: Vec::new(),
        }
    }
    fn i(&mut self, i: Inst) {
        self.a.emit(i).unwrap();
    }
    fn mov(&mut self, rd: Reg, v: u64) {
        for i in alias::mov_imm(Width::X, rd, v).unwrap() {
            self.i(i);
        }
    }
    fn mov_reg(&mut self, rd: Reg, rm: Reg) {
        self.i(alias::mov(Width::X, rd, rm));
    }
    /// `ADD rd, rn, #imm` (either may be SP).
    fn add(&mut self, rd: Reg, rn: Reg, imm: u32) {
        self.i(Inst::AddSubImm {
            op: AddSub::Add,
            s: false,
            w: Width::X,
            rd,
            rn,
            imm,
        });
    }
    fn sub(&mut self, rd: Reg, rn: Reg, imm: u32) {
        self.i(Inst::AddSubImm {
            op: AddSub::Sub,
            s: false,
            w: Width::X,
            rd,
            rn,
            imm,
        });
    }
    fn addsub_reg(&mut self, op: AddSub, rd: Reg, rn: Reg, rm: Reg) {
        self.i(Inst::AddSubShifted {
            op,
            s: false,
            w: Width::X,
            rd,
            rn,
            rm,
            shift: Shift::Lsl,
            amount: 0,
        });
    }
    fn ld(&mut self, op: MemOp, rt: Reg, rn: Reg, off: u32) {
        self.i(Inst::Ldst {
            op,
            rt,
            addr: Addr::Uimm { rn, off },
        });
    }
    fn post(&mut self, op: MemOp, rt: Reg, rn: Reg, step: i32) {
        self.i(Inst::Ldst {
            op,
            rt,
            addr: Addr::PostIndex { rn, off: step },
        });
    }
    fn pair(&mut self, op: PairOp, mode: PairMode, a: Reg, b: Reg, rn: Reg, off: i32) {
        self.i(Inst::Pair {
            op,
            mode,
            rt1: a,
            rt2: b,
            rn,
            offset: off,
        });
    }
    fn pair_d(&mut self, load: bool, a: VReg, b: VReg, off: i32) {
        self.i(Inst::PairFp {
            load,
            size: FpSize::D,
            mode: PairMode::Offset,
            rt1: a,
            rt2: b,
            rn: Reg::SP,
            offset: off,
        });
    }
    fn cmp(&mut self, rn: Reg, rm: Reg) {
        self.i(alias::cmp(Width::X, rn, rm));
    }
    fn cmp_imm(&mut self, rn: Reg, imm: u32) {
        self.i(alias::cmp_imm(Width::X, rn, imm));
    }
    fn label(&mut self) -> Label {
        self.a.label()
    }
    fn bind(&mut self, l: Label) {
        self.a.bind(l).unwrap();
    }
    fn b(&mut self, l: Label) {
        self.a.branch(Inst::B { offset: 0 }, l).unwrap();
    }
    fn bl(&mut self, l: Label) {
        self.a.branch(Inst::Bl { offset: 0 }, l).unwrap();
    }
    fn bc(&mut self, cond: Cond, l: Label) {
        self.a.branch(Inst::BCond { cond, offset: 0 }, l).unwrap();
    }
    fn cbz(&mut self, nz: bool, w: Width, rt: Reg, l: Label) {
        self.a
            .branch(
                Inst::Cbz {
                    nz,
                    w,
                    rt,
                    offset: 0,
                },
                l,
            )
            .unwrap();
    }
    fn svc(&mut self, nr: u64) {
        self.mov(x(8), nr);
        self.i(Inst::Svc { imm: 0 });
    }
    fn exit(&mut self, code: i32) {
        self.mov(x(0), code as u64);
        self.svc(SYS_EXIT_GROUP);
    }
    fn ret(&mut self) {
        self.i(alias::ret());
    }
    fn reloc(&mut self, kind: RelocKind, target: Target) {
        self.relocs.push(Reloc {
            at: Loc::text(self.a.here() as u64),
            kind,
            target,
            addend: 0,
        });
    }
    /// `rd` = the start of `.bss`.
    fn bss(&mut self, rd: Reg) {
        self.reloc(RelocKind::AdrpPage, Target::Local(Loc::bss(0)));
        self.i(Inst::Adrp { rd, offset: 0 });
        self.reloc(RelocKind::AddLo12, Target::Local(Loc::bss(0)));
        self.add(rd, rd, 0);
    }
    /// `rd` = the address of import `i`, from its GOT slot.
    fn got(&mut self, rd: Reg, i: usize) {
        self.reloc(RelocKind::GotPage, Target::Import(i));
        self.i(Inst::Adrp { rd, offset: 0 });
        self.reloc(RelocKind::GotLo12, Target::Import(i));
        self.ld(MemOp::Ldr64, rd, rd, 0);
    }
    /// `flags |= (cond ? 1 : 0) << bit` (X11 is scratch).
    fn flag(&mut self, flags: Reg, cond: Cond, bit: u8) {
        self.i(alias::cset(Width::X, x(11), cond).unwrap());
        self.i(Inst::LogicalShifted {
            op: LogicOp::Orr,
            invert: false,
            w: Width::X,
            rd: flags,
            rn: flags,
            rm: x(11),
            shift: Shift::Lsl,
            amount: bit,
        });
    }
    fn finish(self) -> (Vec<u8>, Vec<Reloc>) {
        (self.a.finish().unwrap(), self.relocs)
    }
}

/// The engine's entry points.
struct Engine {
    send: Label,
    serve: Label,
    wr_full: Label,
}

/// Emits the engine: `rd_full`, `wr_full`, `send`, `serve` and the hostile call.
fn engine(g: &mut G) -> Engine {
    let (rd_full, wr_full, send, serve, hostile) =
        (g.label(), g.label(), g.label(), g.label(), g.label());

    // rd_full(x1 = buffer, x2 = length): reads exactly that many bytes from stdin.
    // Clobbers X0, X1, X2, X8.
    for (l, fd, nr, code) in [
        (rd_full, 0, SYS_READ, EXIT_PARENT_GONE),
        (wr_full, 1, SYS_WRITE, EXIT_PARENT_GONE + 1),
    ] {
        let (top, done, die) = (g.label(), g.label(), g.label());
        g.bind(l);
        g.bind(top);
        g.cbz(false, Width::X, x(2), done);
        g.mov(x(0), fd);
        g.svc(nr);
        g.cmp_imm(x(0), 0);
        g.bc(Cond::Le, die);
        g.addsub_reg(AddSub::Add, x(1), x(1), x(0));
        g.addsub_reg(AddSub::Sub, x(2), x(2), x(0));
        g.b(top);
        g.bind(done);
        g.ret();
        g.bind(die);
        g.exit(code);
    }

    // send: writes the OUT message.
    g.bind(send);
    g.bss(x(9));
    g.add(x(1), x(9), OUT);
    g.mov(x(2), MSG as u64);
    g.b(wr_full);

    // serve: answers commands until a RET, whose value it returns in X0.
    let top = g.label();
    let [
        c_call,
        c_read,
        c_write,
        c_map,
        c_unmap,
        c_ret,
        c_thread,
        c_exit,
    ] = std::array::from_fn(|_| g.label());
    let (ack, bad) = (g.label(), g.label());
    g.bind(serve);
    g.pair(
        PairOp::Stp64,
        PairMode::PreIndex,
        x(29),
        x(30),
        Reg::SP,
        -16,
    );
    g.add(x(29), Reg::SP, 0);
    g.bind(top);
    g.bss(x(9));
    g.add(x(1), x(9), IN);
    g.mov(x(2), MSG as u64);
    g.bl(rd_full);
    g.bss(x(9));
    g.ld(MemOp::Ldr64, x(10), x(9), IN);
    g.ld(MemOp::Ldr64, x(11), x(9), IN + 8);
    g.ld(MemOp::Ldr64, x(12), x(9), IN + 16);
    for (cmd, l) in [
        (CALL, c_call),
        (READ, c_read),
        (WRITE, c_write),
        (MAP, c_map),
        (UNMAP, c_unmap),
        (RET, c_ret),
        (THREAD, c_thread),
        (EXIT, c_exit),
    ] {
        g.cmp_imm(x(10), cmd as u32);
        g.bc(Cond::Eq, l);
    }
    g.bind(bad);
    g.exit(EXIT_BAD_CMD);

    // READ addr, len: the bytes, copied with byte loads (a fault is a real fault).
    {
        g.bind(c_read);
        g.mov(x(13), DATA_MAX);
        g.cmp(x(12), x(13));
        g.bc(Cond::Hi, bad);
        let (l, done) = (g.label(), g.label());
        g.add(x(13), x(9), DATA);
        g.mov_reg(x(14), x(12));
        g.bind(l);
        g.cbz(false, Width::X, x(14), done);
        g.post(MemOp::Ldrb, x(15), x(11), 1);
        g.post(MemOp::Strb, x(15), x(13), 1);
        g.sub(x(14), x(14), 1);
        g.b(l);
        g.bind(done);
        g.add(x(1), x(9), DATA);
        g.mov_reg(x(2), x(12));
        g.bl(wr_full);
        g.b(top);
    }
    // WRITE addr, len, then the bytes.
    {
        g.bind(c_write);
        g.mov(x(13), DATA_MAX);
        g.cmp(x(12), x(13));
        g.bc(Cond::Hi, bad);
        g.add(x(1), x(9), DATA);
        g.mov_reg(x(2), x(12));
        g.bl(rd_full);
        let l = g.label();
        g.add(x(13), x(9), DATA);
        g.mov_reg(x(14), x(12));
        g.bind(l);
        g.cbz(false, Width::X, x(14), top);
        g.post(MemOp::Ldrb, x(15), x(13), 1);
        g.post(MemOp::Strb, x(15), x(11), 1);
        g.sub(x(14), x(14), 1);
        g.b(l);
    }
    // MAP addr, len, flags: mmap read-write; ACK with the result.
    g.bind(c_map);
    g.mov_reg(x(0), x(11));
    g.mov_reg(x(1), x(12));
    g.mov(x(2), 3);
    g.ld(MemOp::Ldr64, x(3), x(9), IN + 24);
    g.mov(x(4), u64::MAX);
    g.mov(x(5), 0);
    g.svc(SYS_MMAP);
    g.b(ack);
    // UNMAP addr, len.
    g.bind(c_unmap);
    g.mov_reg(x(0), x(11));
    g.mov_reg(x(1), x(12));
    g.svc(SYS_MUNMAP);
    g.bind(ack);
    g.bss(x(9));
    g.mov(x(10), ACK);
    g.ld(MemOp::Str64, x(10), x(9), OUT);
    g.ld(MemOp::Str64, x(0), x(9), OUT + 8);
    g.bl(send);
    g.b(top);
    // RET value: back to the stub that waits.
    g.bind(c_ret);
    g.mov_reg(x(0), x(11));
    g.pair(
        PairOp::Ldp64,
        PairMode::PostIndex,
        x(29),
        x(30),
        Reg::SP,
        16,
    );
    g.ret();
    // EXIT.
    g.bind(c_exit);
    g.exit(0);
    // CALL fn, x0..x7: the hostile call, then DONE (result, flags, thread id).
    g.bind(c_call);
    g.bl(hostile);
    g.bss(x(9));
    g.mov(x(10), DONE);
    g.ld(MemOp::Str64, x(10), x(9), OUT);
    g.ld(MemOp::Str64, x(0), x(9), OUT + 8);
    g.ld(MemOp::Str64, x(1), x(9), OUT + 16);
    g.svc(SYS_GETTID);
    g.bss(x(9));
    g.ld(MemOp::Str64, x(0), x(9), OUT + 24);
    g.bl(send);
    g.b(top);
    // THREAD start, arg: run it on a new thread and wait for the thread to exit.
    {
        let (child, wait, joined, die) = (g.label(), g.label(), g.label(), g.label());
        g.bind(c_thread);
        g.ld(MemOp::Str64, x(11), x(9), TSTART);
        g.ld(MemOp::Str64, x(12), x(9), TARG);
        g.mov(x(0), CLONE_THREAD_FLAGS);
        g.mov(x(10), STACK_TOP);
        g.addsub_reg(AddSub::Add, x(1), x(9), x(10));
        g.add(x(2), x(9), TID);
        g.mov(x(3), 0);
        g.add(x(4), x(9), TID);
        g.svc(SYS_CLONE);
        g.cmp_imm(x(0), 0);
        g.bc(Cond::Lt, die);
        g.bc(Cond::Eq, child);
        g.bss(x(9));
        g.ld(MemOp::Str64, x(0), x(9), TIDCOPY);
        g.bind(wait);
        g.bss(x(9));
        g.add(x(0), x(9), TID);
        g.ld(MemOp::Ldr32, x(2), x(0), 0);
        g.cbz(false, Width::W, x(2), joined);
        g.mov(x(1), 0); // FUTEX_WAIT (shared, as CLONE_CHILD_CLEARTID wakes)
        g.mov(x(3), 0);
        g.svc(SYS_FUTEX);
        g.b(wait);
        g.bind(joined);
        g.i(Inst::Dmb { opt: Barrier::Ish });
        g.bss(x(9));
        g.mov(x(10), DONE);
        g.ld(MemOp::Str64, x(10), x(9), OUT);
        g.ld(MemOp::Ldr64, x(0), x(9), TRES);
        g.ld(MemOp::Str64, x(0), x(9), OUT + 8);
        g.ld(MemOp::Ldr64, x(0), x(9), TFLAGS);
        g.ld(MemOp::Str64, x(0), x(9), OUT + 16);
        g.ld(MemOp::Ldr64, x(0), x(9), TIDCOPY);
        g.ld(MemOp::Str64, x(0), x(9), OUT + 24);
        g.bl(send);
        g.b(top);
        g.bind(die);
        g.exit(EXIT_CLONE);
        // The new thread: its own stack; it runs the start routine and exits.
        g.bind(child);
        g.bss(x(9));
        g.ld(MemOp::Ldr64, x(16), x(9), TSTART);
        g.ld(MemOp::Ldr64, x(0), x(9), TARG);
        // The start routine is called like any C function: it must keep X18, X19–X28,
        // D8–D15 and SP, checked as after a CALL.
        g.add(x(10), Reg::SP, 0);
        g.ld(MemOp::Str64, x(10), x(9), TSP);
        g.mov(x(18), X18);
        for k in 8..=15u8 {
            g.mov(x(10), jd(k as u64));
            g.i(Inst::FmovToFp {
                w: Width::X,
                rd: d(k),
                rn: x(10),
            });
        }
        for k in 19..=28u8 {
            g.mov(x(k), jx(k as u64));
        }
        g.i(Inst::Blr { rn: x(16) });
        g.mov_reg(x(13), x(0));
        g.mov(x(12), 0);
        for k in 19..=28u8 {
            g.mov(x(10), jx(k as u64));
            g.cmp(x(k), x(10));
            g.flag(x(12), Cond::Ne, k - 19);
        }
        g.bss(x(9));
        g.ld(MemOp::Ldr64, x(10), x(9), TSP);
        g.add(x(14), Reg::SP, 0);
        g.cmp(x(14), x(10));
        g.flag(x(12), Cond::Ne, 19);
        for k in 8..=15u8 {
            g.i(Inst::FmovFromFp {
                w: Width::X,
                rd: x(10),
                rn: d(k),
            });
            g.mov(x(14), jd(k as u64));
            g.cmp(x(10), x(14));
            g.flag(x(12), Cond::Ne, 10 + k - 8);
        }
        g.mov(x(10), X18);
        g.cmp(x(18), x(10));
        g.flag(x(12), Cond::Ne, 18);
        g.ld(MemOp::Str64, x(13), x(9), TRES);
        g.ld(MemOp::Str64, x(12), x(9), TFLAGS);
        g.mov(x(0), 0);
        g.svc(SYS_EXIT);
    }

    // hostile: calls IN[1] with X0–X7 = IN[2..10]; gives X0 = its result, X1 = flags.
    {
        g.bind(hostile);
        g.pair(
            PairOp::Stp64,
            PairMode::PreIndex,
            x(29),
            x(30),
            Reg::SP,
            -16,
        );
        g.add(x(29), Reg::SP, 0);
        g.sub(Reg::SP, Reg::SP, 144);
        for (k, off) in [(19, 0), (21, 16), (23, 32), (25, 48), (27, 64)] {
            g.pair(
                PairOp::Stp64,
                PairMode::Offset,
                x(k),
                x(k + 1),
                Reg::SP,
                off,
            );
        }
        for (k, off) in [(8, 80), (10, 96), (12, 112), (14, 128)] {
            g.pair_d(false, d(k), d(k + 1), off);
        }
        g.bss(x(9));
        g.add(x(10), Reg::SP, 0);
        g.ld(MemOp::Str64, x(10), x(9), SAVED_SP);
        for k in 8..=15u8 {
            g.mov(x(10), jd(k as u64));
            g.i(Inst::FmovToFp {
                w: Width::X,
                rd: d(k),
                rn: x(10),
            });
        }
        g.ld(MemOp::Ldr64, x(16), x(9), IN + 8);
        for k in 0..8u8 {
            g.ld(MemOp::Ldr64, x(k), x(9), IN + 16 + 8 * k as u32);
        }
        g.mov(x(18), X18);
        for k in 19..=28u8 {
            g.mov(x(k), jx(k as u64));
        }
        for k in (8..=15u8).chain([17]) {
            g.mov(x(k), JUNK | 0xc0 | k as u64);
        }
        g.i(Inst::Blr { rn: x(16) });
        g.mov_reg(x(13), x(0));
        g.mov(x(12), 0);
        for k in 19..=28u8 {
            g.mov(x(10), jx(k as u64));
            g.cmp(x(k), x(10));
            g.flag(x(12), Cond::Ne, k - 19);
        }
        g.bss(x(9));
        g.ld(MemOp::Ldr64, x(10), x(9), SAVED_SP);
        g.add(x(14), Reg::SP, 0);
        g.cmp(x(14), x(10));
        g.flag(x(12), Cond::Ne, 19);
        g.add(Reg::SP, x(10), 0);
        for k in 8..=15u8 {
            g.i(Inst::FmovFromFp {
                w: Width::X,
                rd: x(10),
                rn: d(k),
            });
            g.mov(x(14), jd(k as u64));
            g.cmp(x(10), x(14));
            g.flag(x(12), Cond::Ne, 10 + k - 8);
        }
        g.mov(x(10), X18);
        g.cmp(x(18), x(10));
        g.flag(x(12), Cond::Ne, 18);
        for (k, off) in [(19, 0), (21, 16), (23, 32), (25, 48), (27, 64)] {
            g.pair(
                PairOp::Ldp64,
                PairMode::Offset,
                x(k),
                x(k + 1),
                Reg::SP,
                off,
            );
        }
        for (k, off) in [(8, 80), (10, 96), (12, 112), (14, 128)] {
            g.pair_d(true, d(k), d(k + 1), off);
        }
        g.add(Reg::SP, Reg::SP, 144);
        g.pair(
            PairOp::Ldp64,
            PairMode::PostIndex,
            x(29),
            x(30),
            Reg::SP,
            16,
        );
        g.mov_reg(x(0), x(13));
        g.mov_reg(x(1), x(12));
        g.ret();
    }
    Engine {
        send,
        serve,
        wr_full,
    }
}

fn so(
    soname: &str,
    needed: Vec<String>,
    text: Vec<u8>,
    relocs: Vec<Reloc>,
    exports: Vec<Export>,
    imports: Vec<Import>,
) -> Vec<u8> {
    write_so(&SharedObject {
        soname: soname.into(),
        needed,
        text,
        rodata: Vec::new(),
        relro: Vec::new(),
        data: Vec::new(),
        bss: BSS,
        exports,
        imports,
        relocs,
    })
    .unwrap()
}

/// The stub library `soname` (`libandroid.so`, `liblog.so` or `libc.so`): every model
/// function [`library`] puts there. Stub `i` reports `SIGNATURES[i]`.
pub fn stub_lib(soname: &str) -> Vec<u8> {
    let mut g = G::new();
    let e = engine(&mut g);
    let common = g.label();
    let mut exports = Vec::new();
    for (i, (name, _, _)) in SIGNATURES.iter().enumerate() {
        if library(name) != soname {
            continue;
        }
        let at = g.a.here() as u64;
        g.mov(x(9), i as u64);
        g.b(common);
        exports.push(Export {
            name: name.to_string(),
            at: Loc::text(at),
            kind: SymKind::Func,
            size: g.a.here() as u64 - at,
        });
    }
    // The common stub: IMPORT (id, X0–X7, SP, thread id, X18) is built before the stack is
    // touched, so a misaligned SP is reported, not a SIGBUS.
    let misaligned = g.label();
    g.bind(common);
    g.add(x(10), Reg::SP, 0);
    g.bss(x(11));
    g.mov(x(12), IMPORT);
    g.ld(MemOp::Str64, x(12), x(11), OUT);
    g.ld(MemOp::Str64, x(9), x(11), OUT + 8);
    for k in 0..8u8 {
        g.ld(MemOp::Str64, x(k), x(11), OUT + 16 + 8 * k as u32);
    }
    g.ld(MemOp::Str64, x(10), x(11), OUT + 80);
    g.ld(MemOp::Str64, x(18), x(11), OUT + 96);
    g.svc(SYS_GETTID);
    g.bss(x(11));
    g.ld(MemOp::Str64, x(0), x(11), OUT + 88);
    g.add(x(10), Reg::SP, 0);
    g.i(alias::tst_imm(Width::X, x(10), 15));
    g.bc(Cond::Ne, misaligned);
    g.pair(
        PairOp::Stp64,
        PairMode::PreIndex,
        x(29),
        x(30),
        Reg::SP,
        -16,
    );
    g.add(x(29), Reg::SP, 0);
    g.bl(e.send);
    g.bl(e.serve);
    // Junk in every other caller-saved register, as a real callee may leave.
    g.mov(x(10), JUNK | 0xee);
    for k in (1..=17u8).filter(|&k| k != 10) {
        g.mov_reg(x(k), x(10));
    }
    for k in (0..8u8).chain(16..32) {
        g.i(Inst::FmovToFp {
            w: Width::X,
            rd: d(k),
            rn: x(10),
        });
    }
    g.pair(
        PairOp::Ldp64,
        PairMode::PostIndex,
        x(29),
        x(30),
        Reg::SP,
        16,
    );
    g.ret();
    g.bind(misaligned);
    g.bl(e.send);
    g.exit(EXIT_MISALIGNED);
    let (text, relocs) = g.finish();
    so(soname, Vec::new(), text, relocs, exports, Vec::new())
}

/// The host executable for the library `lib` (its `DT_SONAME`): `_start` sends HELLO with
/// the address the loader bound `ANativeActivity_onCreate` to and its thread id, then serves.
pub fn host_exe(lib: &str) -> Vec<u8> {
    let mut g = G::new();
    let start = g.label();
    g.b(start);
    let e = engine(&mut g);
    g.bind(start);
    g.bss(x(9));
    g.mov(x(10), HELLO);
    g.ld(MemOp::Str64, x(10), x(9), OUT);
    g.got(x(11), 0);
    g.ld(MemOp::Str64, x(11), x(9), OUT + 8);
    g.svc(SYS_GETTID);
    g.bss(x(9));
    g.ld(MemOp::Str64, x(0), x(9), OUT + 16);
    g.bl(e.send);
    g.bl(e.serve);
    g.exit(EXIT_TOP_RET);
    let (text, relocs) = g.finish();
    let mut f = so(
        "onuri-native-host",
        vec![lib.into()],
        text,
        relocs,
        Vec::new(),
        vec![Import {
            name: "ANativeActivity_onCreate".into(),
            kind: SymKind::Func,
        }],
    );
    // The entry point: `_start` is the first instruction of `.text`.
    let p = crate::so_check::parse(&f);
    let text = p.section(".text").unwrap().addr;
    f[24..32].copy_from_slice(&text.to_le_bytes());
    f
}
