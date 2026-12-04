//! User-mode AArch64 Linux simulator: the local runner for the Android
//! backend (RFC-0010 §3.3, ADR-0010 decision 7). It stands in for
//! `qemu-aarch64`; the arm64 CI runner is the ground truth. This crate must
//! stay independent of `cg-a64` so each can check the other.
//!
//! Model, and its deliberate limits:
//! - One thread, one core, little-endian, EL0. Loads a static `ET_EXEC`
//!   ELF64 for `EM_AARCH64` ([`Machine::load_elf`]) or a raw image
//!   ([`Machine::load_raw`]), with a Linux initial stack (argc, argv, envp,
//!   auxv with `AT_PAGESZ`, `AT_RANDOM`, `AT_PHDR`, `AT_ENTRY`).
//! - Memory: 4 KiB pages with `PROT_*` permissions (`AT_PAGESZ` is 4096).
//!   Fetch needs `PROT_EXEC`, a load `PROT_READ` (or `PROT_WRITE`, which
//!   implies read on arm64 Linux), a store `PROT_WRITE`; a
//!   miss is SIGSEGV. Normal accesses may be unaligned (Linux user mode);
//!   exclusives, load-acquire/store-release and atomics must be naturally
//!   aligned and SP used as a base must be 16-byte aligned (SCTLR_EL1.SA0),
//!   else SIGBUS. A misaligned PC is SIGBUS.
//! - Instructions: the A64 base integer set: data processing (immediate,
//!   shifted and extended register, logical immediates, bitfield, EXTR,
//!   MOVZ/MOVN/MOVK, ADC/SBC, conditional compare and select, multiply and
//!   divide, CLZ/CLS/RBIT/REV*), every load/store addressing mode of
//!   LDR/STR/LDP/STP and their widths, literals, exclusives, acquire/release,
//!   LSE atomics and CAS, branches, `SVC #0`, `BRK`, `UDF`, hints and
//!   barriers (no-ops), CLREX, and MRS/MSR of TPIDR_EL0, NZCV and FPCR (MRS
//!   only: TPIDRRO_EL0, CNTFRQ_EL0, CNTVCT_EL0 = instructions retired).
//! - Scalar floating point, single and double precision: FADD, FSUB, FMUL,
//!   FDIV, FNMUL, FMOV (register and general), FABS, FNEG, FSQRT, FCVT,
//!   FCMP/FCMPE, FCSEL, SCVTF, UCVTF, FCVTZS, FCVTZU, with FPCR at its
//!   Linux reset value (round to nearest even, IEEE NaN propagation;
//!   writing FPCR with any nonzero value stops as unsupported) and no FPSR
//!   flags. No half precision,
//!   no FP loads or stores, no Advanced SIMD, no pointer authentication
//!   beyond the hint-space no-ops, no MTE.
//! - Any other word stops the machine with [`Stop::Unsupported`] naming the
//!   word and PC; it is never skipped. Constrained-unpredictable forms
//!   (writeback onto the base register, `LDP` of one register twice, an
//!   exclusive store whose status register overlaps) stop with
//!   [`Stop::Unpredictable`]: hardware may do anything there, so the
//!   compiler must never emit them.
//! - Syscalls (AArch64 numbers): read, write, writev, close, exit,
//!   exit_group, nanosleep (returns at once), clock_gettime (host clocks),
//!   rt_sigaction and rt_sigprocmask (accepted; no signal is ever
//!   delivered), getrlimit, setrlimit, prlimit64, getpid, brk, mmap
//!   (anonymous only), munmap, mprotect, getrandom (a seeded generator, so
//!   runs repeat), and openat of `/dev/urandom` only (read-only; its reads
//!   come from the same generator, and any other path is `ENOENT`).
//!   [`Config::getrandom_errno`] and [`Config::urandom`] model a kernel
//!   without `getrandom` and a system without `/dev/urandom`. Any other
//!   syscall stops with [`Stop::Syscall`]. The
//!   exclusive monitor is cleared by every syscall, as by an exception
//!   return.
//! - Shared libraries: [`Machine::load_so`] is a minimal dynamic loader
//!   for an `ET_DYN` with no startup work, and [`Machine::call`] calls its
//!   exports with host functions written in Rust ([`dynload`]).

pub mod dynload;
mod exec;
mod fp;
pub mod mem;

pub use dynload::{CallError, HostFns, SharedLib};

use exec::Trap;
use mem::{Memory, PAGE, PROT_EXEC, PROT_READ, PROT_WRITE, page_down, page_up};
use std::fmt;
use std::io::{Read, Write};

/// The frequency CNTFRQ_EL0 reports; CNTVCT_EL0 counts instructions.
pub const CNTFRQ: u64 = 1_000_000_000;

/// The initial stack ends here (exclusive).
pub const STACK_TOP: u64 = 0x0000_7FFF_FFFF_0000;
/// Anonymous `mmap`s without a usable hint are placed below this,
/// top-down.
pub const MMAP_TOP: u64 = 0x0000_7F00_0000_0000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// Bytes reserved for the stack below [`STACK_TOP`] (pages are only
    /// allocated when touched).
    pub stack_size: u64,
    /// Stream fd 1 and 2 to the host's stdout and stderr and read fd 0 from
    /// the host's stdin, instead of the in-memory [`Machine::stdout`],
    /// [`Machine::stderr`] and [`Machine::stdin`].
    pub passthrough: bool,
    /// Seed of the `getrandom` and `AT_RANDOM` bytes.
    pub seed: u64,
    /// When nonzero, `getrandom` fails with this errno instead of filling the
    /// buffer: `ENOSYS` (38) models a kernel older than Linux 3.17, which some
    /// devices of Android API levels 21 to 25 run.
    pub getrandom_errno: u64,
    /// Whether `/dev/urandom` exists (`openat` of it fails with `ENOENT`
    /// otherwise).
    pub urandom: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            stack_size: 256 << 20,
            passthrough: false,
            seed: 0x0123_4567_89AB_CDEF,
            getrandom_errno: 0,
            urandom: true,
        }
    }
}

/// The Linux signals a run can end with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    Ill = 4,
    Trap = 5,
    Bus = 7,
    Segv = 11,
}

impl Signal {
    pub fn name(self) -> &'static str {
        match self {
            Signal::Ill => "SIGILL",
            Signal::Trap => "SIGTRAP",
            Signal::Bus => "SIGBUS",
            Signal::Segv => "SIGSEGV",
        }
    }
}

/// Why `run` or `step` stopped. On every stop except `Exit` and
/// `StepLimit`, `pc` is the address of the instruction that stopped and the
/// machine's `pc` points at it; that instruction has not changed any
/// register or memory. After `Breakpoint` a host may set `pc += 4` and run
/// on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// `exit` or `exit_group`; the status is the low 8 bits, as `wait` sees.
    Exit(u8),
    /// `BRK #imm` (a process would get SIGTRAP).
    Breakpoint {
        pc: u64,
        imm: u16,
    },
    /// The process would be killed by `sig`. `addr` is the faulting address
    /// for SIGSEGV and SIGBUS, else `pc`.
    Signal {
        sig: Signal,
        pc: u64,
        addr: u64,
    },
    /// An encoding this simulator does not implement, or an unallocated one.
    Unsupported {
        pc: u64,
        word: u32,
    },
    /// A constrained-unpredictable encoding (see the crate docs).
    Unpredictable {
        pc: u64,
        word: u32,
    },
    /// A syscall, or syscall arguments, this simulator does not implement.
    Syscall {
        pc: u64,
        nr: u64,
        why: &'static str,
    },
    StepLimit,
}

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match *self {
            Stop::Exit(c) => write!(f, "exited with status {c}"),
            Stop::Breakpoint { pc, imm } => write!(f, "BRK #{imm:#x} at pc {pc:#x}"),
            Stop::Signal { sig, pc, addr } => {
                write!(f, "{} at pc {pc:#x} (address {addr:#x})", sig.name())
            }
            Stop::Unsupported { pc, word } => {
                write!(f, "unsupported instruction {word:#010x} at pc {pc:#x}")
            }
            Stop::Unpredictable { pc, word } => {
                write!(
                    f,
                    "constrained-unpredictable instruction {word:#010x} at pc {pc:#x}"
                )
            }
            Stop::Syscall { pc, nr, why } => {
                write!(f, "unsupported syscall {nr} ({why}) at pc {pc:#x}")
            }
            Stop::StepLimit => write!(f, "step limit reached"),
        }
    }
}

/// What [`Machine::load_elf`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ElfInfo {
    pub entry: u64,
    /// Address of the program headers in memory, if a segment holds them.
    pub phdr: Option<u64>,
    pub phnum: u64,
    /// One past the highest loaded byte.
    pub end: u64,
}

pub struct Machine {
    /// X0..X30.
    pub x: [u64; 31],
    /// The low 64 bits of V0..V31 (S`n` is the low 32 bits of D`n`); the
    /// upper half is always zero in this scalar-only model.
    pub vreg: [u64; 32],
    pub sp: u64,
    pub pc: u64,
    pub n: bool,
    pub z: bool,
    pub c: bool,
    pub v: bool,
    pub tpidr: u64,
    pub fpcr: u64,
    pub mem: Memory,
    /// Instructions retired.
    pub steps: u64,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// Input for fd 0 when not in passthrough mode.
    pub stdin: Vec<u8>,
    stdin_pos: usize,
    pub cfg: Config,
    /// The exclusive monitor: (address, bytes) of the last load-exclusive.
    monitor: Option<(u64, u32)>,
    brk_start: u64,
    brk: u64,
    mmap_top: u64,
    rng: u64,
    start: std::time::Instant,
    /// The open descriptors of `/dev/urandom` (each `openat` takes the lowest
    /// free descriptor from 3).
    pub urandom_fds: Vec<u64>,
}

const ENOENT: u64 = 2;
const EBADF: u64 = 9;
const ENOMEM: u64 = 12;
const EFAULT: u64 = 14;
const EEXIST: u64 = 17;
const EINVAL: u64 = 22;
const EACCES: u64 = 13;
const EMFILE: u64 = 24;
const ENAMETOOLONG: u64 = 36;

fn err(e: u64) -> u64 {
    e.wrapping_neg()
}

fn u16_at(b: &[u8], at: usize) -> u64 {
    u16::from_le_bytes([b[at], b[at + 1]]) as u64
}
fn u32_at(b: &[u8], at: usize) -> u64 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as u64
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

impl Machine {
    pub fn new(cfg: Config) -> Self {
        Machine {
            x: [0; 31],
            vreg: [0; 32],
            sp: 0,
            pc: 0,
            n: false,
            z: false,
            c: false,
            v: false,
            tpidr: 0,
            fpcr: 0,
            mem: Memory::new(),
            steps: 0,
            stdout: Vec::new(),
            stderr: Vec::new(),
            stdin: Vec::new(),
            stdin_pos: 0,
            rng: cfg.seed | 1,
            cfg,
            monitor: None,
            brk_start: 0,
            brk: 0,
            mmap_top: MMAP_TOP,
            start: std::time::Instant::now(),
            urandom_fds: Vec::new(),
        }
    }

    /// NZCV as an array, for tests.
    pub fn nzcv(&self) -> [bool; 4] {
        [self.n, self.z, self.c, self.v]
    }

    /// Maps `image` at `base` (page-aligned) with `prot`, plus `extra`
    /// zero bytes after it, and sets `pc` to `base`. The program break
    /// starts after it.
    pub fn load_raw(
        &mut self,
        base: u64,
        image: &[u8],
        extra: u64,
        prot: u8,
    ) -> Result<(), String> {
        if !base.is_multiple_of(PAGE) {
            return Err(format!("raw image base {base:#x} is not page-aligned"));
        }
        let len = (image.len() as u64)
            .checked_add(extra)
            .ok_or("image too large")?;
        let end = base
            .checked_add(len)
            .and_then(page_up)
            .ok_or("image too large")?;
        if !self.mem.map(base, end - base, prot) {
            return Err("image too large".into());
        }
        self.mem
            .write(base, image, true)
            .map_err(|a| format!("cannot write {a:#x}"))?;
        self.pc = base;
        self.set_brk(end);
        Ok(())
    }

    fn set_brk(&mut self, end: u64) {
        let end = page_up(end).unwrap_or(end);
        if end > self.brk_start {
            self.brk_start = end;
            self.brk = end;
        }
    }

    /// Loads the `PT_LOAD` segments of a static AArch64 ELF64 executable and
    /// sets `pc` to its entry point.
    pub fn load_elf(&mut self, image: &[u8]) -> Result<ElfInfo, String> {
        let b = image;
        if b.len() < 64 || &b[..4] != b"\x7fELF" {
            return Err("not an ELF file".into());
        }
        if b[4] != 2 || b[5] != 1 {
            return Err("not a little-endian ELF64 file".into());
        }
        if u16_at(b, 18) != 183 {
            return Err(format!(
                "e_machine {} is not EM_AARCH64 (183)",
                u16_at(b, 18)
            ));
        }
        if u16_at(b, 16) != 2 {
            return Err(format!(
                "e_type {} is not ET_EXEC (static executables only)",
                u16_at(b, 16)
            ));
        }
        let entry = u64_at(b, 24);
        let phoff = u64_at(b, 32);
        let phentsize = u16_at(b, 54);
        let phnum = u16_at(b, 56);
        if phentsize != 56 {
            return Err(format!("e_phentsize {phentsize} is not 56"));
        }
        let table_end = phoff.checked_add(phnum * 56).ok_or("bad program headers")?;
        if table_end > b.len() as u64 {
            return Err("program headers past the end of the file".into());
        }
        let mut phdr = None;
        let mut end = 0;
        for i in 0..phnum {
            let h = (phoff + i * 56) as usize;
            let kind = u32_at(b, h);
            if kind == 3 {
                return Err("PT_INTERP: dynamic executables are not supported".into());
            }
            if kind != 1 {
                continue;
            }
            let flags = u32_at(b, h + 4);
            let off = u64_at(b, h + 8);
            let vaddr = u64_at(b, h + 16);
            let filesz = u64_at(b, h + 32);
            let memsz = u64_at(b, h + 40);
            if filesz > memsz || off.checked_add(filesz).is_none_or(|e| e > b.len() as u64) {
                return Err(format!("segment {i}: bad sizes"));
            }
            let seg_end = vaddr.checked_add(memsz).ok_or("segment wraps")?;
            let top = page_up(seg_end).ok_or("segment wraps")?;
            let bottom = page_down(vaddr);
            // PF_X = 1, PF_W = 2, PF_R = 4
            let prot = (if flags & 4 != 0 { PROT_READ } else { 0 })
                | (if flags & 2 != 0 { PROT_WRITE } else { 0 })
                | (if flags & 1 != 0 { PROT_EXEC } else { 0 });
            if !self.mem.map_merge(bottom, top - bottom, prot) {
                return Err("segments too large".into());
            }
            self.mem
                .write(vaddr, &b[off as usize..(off + filesz) as usize], true)
                .map_err(|a| format!("cannot write {a:#x}"))?;
            if phoff >= off && table_end <= off + filesz {
                phdr = Some(vaddr + (phoff - off));
            }
            end = end.max(seg_end);
        }
        if end == 0 {
            return Err("no PT_LOAD segment".into());
        }
        self.pc = entry;
        self.set_brk(end);
        Ok(ElfInfo {
            entry,
            phdr,
            phnum,
            end,
        })
    }

    /// Maps the stack and writes the Linux initial process stack: argc,
    /// argv, envp, auxv, the strings and 16 `AT_RANDOM` bytes. `sp` is left
    /// at argc, 16-byte aligned.
    pub fn setup_stack(
        &mut self,
        argv: &[&[u8]],
        envp: &[&[u8]],
        elf: Option<&ElfInfo>,
    ) -> Result<(), String> {
        let size = page_up(self.cfg.stack_size).ok_or("stack too large")?;
        let bottom = STACK_TOP.checked_sub(size).ok_or("stack too large")?;
        if !self.mem.map(bottom, size, PROT_READ | PROT_WRITE) {
            return Err("stack too large".into());
        }
        let mut top = STACK_TOP;
        let mut push = |m: &mut Machine, bytes: &[u8]| -> Result<u64, String> {
            top = top
                .checked_sub(bytes.len() as u64)
                .filter(|&t| t >= bottom)
                .ok_or("arguments do not fit the stack")?;
            m.mem
                .write(top, bytes, false)
                .map_err(|_| "arguments do not fit the stack")?;
            Ok(top)
        };
        let mut random = [0u8; 16];
        self.fill_random(&mut random);
        let at_random = push(self, &random)?;
        let mut strings = |m: &mut Machine, list: &[&[u8]]| -> Result<Vec<u64>, String> {
            let mut out = Vec::new();
            for s in list {
                let mut z = s.to_vec();
                z.push(0);
                out.push(push(m, &z)?);
            }
            Ok(out)
        };
        let argp = strings(self, argv)?;
        let envpp = strings(self, envp)?;
        let mut words = vec![argp.len() as u64];
        words.extend(&argp);
        words.push(0);
        words.extend(&envpp);
        words.push(0);
        if let Some(e) = elf {
            if let Some(p) = e.phdr {
                words.extend([3, p, 4, 56, 5, e.phnum]);
            }
            words.extend([9, e.entry]);
        }
        words.extend([6, PAGE, 25, at_random, 0, 0]);
        let sp = (top - 8 * words.len() as u64) & !15;
        if sp < bottom {
            return Err("arguments do not fit the stack".into());
        }
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.mem
            .write(sp, &bytes, false)
            .map_err(|_| "arguments do not fit the stack")?;
        self.sp = sp;
        Ok(())
    }

    /// A process for a static ELF: loaded, with its stack, ready to run.
    pub fn spawn(
        cfg: Config,
        image: &[u8],
        argv: &[&[u8]],
        envp: &[&[u8]],
    ) -> Result<Machine, String> {
        let mut m = Machine::new(cfg);
        let info = m.load_elf(image)?;
        m.setup_stack(argv, envp, Some(&info))?;
        Ok(m)
    }

    /// Runs one instruction.
    pub fn step(&mut self) -> Result<(), Stop> {
        let pc = self.pc;
        if !pc.is_multiple_of(4) {
            return Err(Stop::Signal {
                sig: Signal::Bus,
                pc,
                addr: pc,
            });
        }
        let mut b = [0u8; 4];
        self.mem
            .read(pc, &mut b, PROT_EXEC)
            .map_err(|addr| Stop::Signal {
                sig: Signal::Segv,
                pc,
                addr,
            })?;
        let word = u32::from_le_bytes(b);
        self.pc = pc.wrapping_add(4);
        match self.exec(word, pc) {
            Ok(()) => {
                self.steps += 1;
                Ok(())
            }
            Err(t) => {
                if !matches!(t, Trap::Exit(_)) {
                    self.pc = pc;
                }
                Err(match t {
                    Trap::Unsupported => Stop::Unsupported { pc, word },
                    Trap::Unpredictable => Stop::Unpredictable { pc, word },
                    Trap::Segv(addr) => Stop::Signal {
                        sig: Signal::Segv,
                        pc,
                        addr,
                    },
                    Trap::Bus(addr) => Stop::Signal {
                        sig: Signal::Bus,
                        pc,
                        addr,
                    },
                    Trap::Ill => Stop::Signal {
                        sig: Signal::Ill,
                        pc,
                        addr: pc,
                    },
                    Trap::Brk(imm) => Stop::Breakpoint { pc, imm },
                    Trap::Exit(c) => Stop::Exit(c as u8),
                    Trap::Syscall { nr, why } => Stop::Syscall { pc, nr, why },
                })
            }
        }
    }

    /// Runs at most `limit` instructions.
    pub fn run(&mut self, limit: u64) -> Stop {
        for _ in 0..limit {
            if let Err(s) = self.step() {
                return s;
            }
        }
        Stop::StepLimit
    }

    /// `openat` of an absolute `path` (the directory descriptor is unused).
    fn sys_openat(&mut self, path: u64, flags: u64) -> u64 {
        let mut name = Vec::new();
        loop {
            if name.len() >= 4096 {
                return err(ENAMETOOLONG);
            }
            let mut b = [0u8];
            if self
                .mem
                .read(path.wrapping_add(name.len() as u64), &mut b, PROT_READ)
                .is_err()
            {
                return err(EFAULT);
            }
            if b[0] == 0 {
                break;
            }
            name.push(b[0]);
        }
        if name != b"/dev/urandom" || !self.cfg.urandom {
            return err(ENOENT);
        }
        // O_ACCMODE: only O_RDONLY.
        if flags & 3 != 0 {
            return err(EACCES);
        }
        let Some(fd) = (3..1024).find(|f| !self.urandom_fds.contains(f)) else {
            return err(EMFILE);
        };
        self.urandom_fds.push(fd);
        fd
    }

    fn fill_random(&mut self, buf: &mut [u8]) {
        for b in buf {
            // xorshift64*
            self.rng ^= self.rng >> 12;
            self.rng ^= self.rng << 25;
            self.rng ^= self.rng >> 27;
            *b = (self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 56) as u8;
        }
    }

    fn read_mem(&self, addr: u64, len: u64) -> Option<Vec<u8>> {
        let mut buf = vec![0; usize::try_from(len).ok()?];
        self.mem.read(addr, &mut buf, PROT_READ).ok()?;
        Some(buf)
    }

    fn write_fd(&mut self, fd: u64, data: &[u8]) -> u64 {
        let pass = self.cfg.passthrough;
        match fd {
            1 if pass => {
                let mut o = std::io::stdout();
                let _ = o.write_all(data).and_then(|_| o.flush());
            }
            2 if pass => {
                let _ = std::io::stderr().write_all(data);
            }
            1 => self.stdout.extend_from_slice(data),
            2 => self.stderr.extend_from_slice(data),
            _ => return err(EBADF),
        }
        data.len() as u64
    }

    fn syscall_unsupported(nr: u64, why: &'static str) -> Result<(), Trap> {
        Err(Trap::Syscall { nr, why })
    }

    /// `SVC #0`: number in X8, arguments in X0..X5, result in X0.
    pub(crate) fn syscall(&mut self) -> Result<(), Trap> {
        let nr = self.x[8];
        let a = [
            self.x[0], self.x[1], self.x[2], self.x[3], self.x[4], self.x[5],
        ];
        let r = match nr {
            // read
            63 => {
                if self.urandom_fds.contains(&a[0]) {
                    let mut buf = vec![0u8; a[2].min(1 << 20) as usize];
                    self.fill_random(&mut buf);
                    match self.mem.write(a[1], &buf, false) {
                        Ok(()) => buf.len() as u64,
                        Err(_) => err(EFAULT),
                    }
                } else if a[0] != 0 {
                    err(EBADF)
                } else {
                    let len = a[2].min(1 << 20) as usize;
                    let data = if self.cfg.passthrough {
                        let mut buf = vec![0; len];
                        let n = std::io::stdin().read(&mut buf).unwrap_or(0);
                        buf.truncate(n);
                        buf
                    } else {
                        let end = (self.stdin_pos + len).min(self.stdin.len());
                        let d = self.stdin[self.stdin_pos..end].to_vec();
                        self.stdin_pos = end;
                        d
                    };
                    match self.mem.write(a[1], &data, false) {
                        Ok(()) => data.len() as u64,
                        Err(_) => err(EFAULT),
                    }
                }
            }
            // write
            64 => match self.read_mem(a[1], a[2]) {
                Some(d) => self.write_fd(a[0], &d),
                None => err(EFAULT),
            },
            // writev
            66 => {
                let mut total = 0u64;
                let mut res = None;
                for i in 0..a[2].min(1024) {
                    let Some(iov) = self.read_mem(a[1].wrapping_add(16 * i), 16) else {
                        res = Some(err(EFAULT));
                        break;
                    };
                    let Some(d) = self.read_mem(u64_at(&iov, 0), u64_at(&iov, 8)) else {
                        res = Some(err(EFAULT));
                        break;
                    };
                    let r = self.write_fd(a[0], &d);
                    if r > i64::MAX as u64 {
                        res = Some(r);
                        break;
                    }
                    total += r;
                }
                res.unwrap_or(total)
            }
            // close
            57 => {
                if a[0] <= 2 {
                    0
                } else if let Some(k) = self.urandom_fds.iter().position(|&f| f == a[0]) {
                    self.urandom_fds.remove(k);
                    0
                } else {
                    err(EBADF)
                }
            }
            // openat(dirfd, path, flags, mode): `/dev/urandom` read-only, nothing else.
            56 => self.sys_openat(a[1], a[2]),
            // exit, exit_group
            93 | 94 => return Err(Trap::Exit(a[0] as i32)),
            // nanosleep
            101 => 0,
            // clock_gettime
            113 => {
                let ns: u128 = match a[0] {
                    0 => std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_nanos()),
                    1 | 4 | 7 => self.start.elapsed().as_nanos(),
                    _ => return Self::syscall_unsupported(nr, "clock id"),
                };
                let mut ts = [0u8; 16];
                ts[..8].copy_from_slice(&((ns / 1_000_000_000) as u64).to_le_bytes());
                ts[8..].copy_from_slice(&((ns % 1_000_000_000) as u64).to_le_bytes());
                match self.mem.write(a[1], &ts, false) {
                    Ok(()) => 0,
                    Err(_) => err(EFAULT),
                }
            }
            // rt_sigaction(sig, act, oldact, 8), rt_sigprocmask(how, set, old, 8)
            134 | 135 => {
                let (old, len) = if nr == 134 { (a[2], 32) } else { (a[2], 8) };
                if old != 0 && self.mem.write(old, &[0; 32][..len], false).is_err() {
                    err(EFAULT)
                } else {
                    0
                }
            }
            // getrlimit, setrlimit, prlimit64
            163 | 164 | 261 => {
                let (res, new, old) = match nr {
                    163 => (a[0], 0, a[1]),
                    164 => (a[0], a[1], 0),
                    _ => {
                        if a[0] != 0 {
                            return Self::syscall_unsupported(nr, "prlimit64 of another process");
                        }
                        (a[1], a[2], a[3])
                    }
                };
                let _ = new; // limits are not enforced
                // RLIMIT_STACK: the reserved stack; anything else unlimited.
                let lim = if res == 3 {
                    self.cfg.stack_size
                } else {
                    u64::MAX
                };
                let mut buf = [0u8; 16];
                buf[..8].copy_from_slice(&lim.to_le_bytes());
                buf[8..].copy_from_slice(&lim.to_le_bytes());
                if old != 0 && self.mem.write(old, &buf, false).is_err() {
                    err(EFAULT)
                } else {
                    0
                }
            }
            // getpid
            172 => 1,
            // brk
            214 => self.sys_brk(a[0]),
            // munmap
            215 => match page_up(a[1]) {
                Some(len)
                    if a[0].is_multiple_of(PAGE) && len != 0 && a[0].checked_add(len).is_some() =>
                {
                    self.mem.unmap(a[0], len);
                    0
                }
                _ => err(EINVAL),
            },
            // mmap
            222 => self.sys_mmap(a)?,
            // mprotect
            226 => match page_up(a[1]) {
                Some(len) if a[0].is_multiple_of(PAGE) && a[0].checked_add(len).is_some() => {
                    if self.mem.protect(a[0], len, (a[2] & 7) as u8) {
                        0
                    } else {
                        err(ENOMEM)
                    }
                }
                _ => err(EINVAL),
            },
            // getrandom
            278 if self.cfg.getrandom_errno != 0 => err(self.cfg.getrandom_errno),
            278 => {
                let mut buf = vec![0u8; a[1].min(1 << 20) as usize];
                self.fill_random(&mut buf);
                match self.mem.write(a[0], &buf, false) {
                    Ok(()) => buf.len() as u64,
                    Err(_) => err(EFAULT),
                }
            }
            _ => return Self::syscall_unsupported(nr, "not implemented"),
        };
        // A completed syscall is an exception return, which clears the
        // local monitor. A stopped one changes nothing.
        self.monitor = None;
        self.x[0] = r;
        Ok(())
    }

    fn sys_brk(&mut self, addr: u64) -> u64 {
        if addr < self.brk_start {
            return self.brk;
        }
        let (Some(old), Some(new)) = (page_up(self.brk), page_up(addr)) else {
            return self.brk;
        };
        if new > old {
            if !self.mem.is_free(old, new - old)
                || !self.mem.map(old, new - old, PROT_READ | PROT_WRITE)
            {
                return self.brk;
            }
        } else if new < old {
            self.mem.unmap(new, old - new);
        }
        self.brk = addr;
        addr
    }

    fn sys_mmap(&mut self, a: [u64; 6]) -> Result<u64, Trap> {
        const MAP_FIXED: u64 = 0x10;
        const MAP_ANONYMOUS: u64 = 0x20;
        const MAP_FIXED_NOREPLACE: u64 = 0x10_0000;
        let (addr, flags) = (a[0], a[3]);
        if flags & MAP_ANONYMOUS == 0 {
            return Err(Trap::Syscall {
                nr: 222,
                why: "file-backed mmap",
            });
        }
        let prot = (a[2] & 7) as u8;
        let Some(len) = page_up(a[1]).filter(|&l| l != 0) else {
            return Ok(err(EINVAL));
        };
        let fits = |at: u64| {
            at.checked_add(len)
                .is_some_and(|e| e <= STACK_TOP - self.cfg.stack_size.min(STACK_TOP))
        };
        if flags & (MAP_FIXED | MAP_FIXED_NOREPLACE) != 0 {
            if addr % PAGE != 0 || addr.checked_add(len).is_none() {
                return Ok(err(EINVAL));
            }
            if flags & MAP_FIXED == 0 && !self.mem.is_free(addr, len) {
                return Ok(err(EEXIST));
            }
            return Ok(if self.mem.map(addr, len, prot) {
                addr
            } else {
                err(ENOMEM)
            });
        }
        let at = if addr != 0 && addr % PAGE == 0 && fits(addr) && self.mem.is_free(addr, len) {
            addr
        } else {
            let mut at = match self.mmap_top.checked_sub(len) {
                Some(v) => v,
                None => return Ok(err(ENOMEM)),
            };
            while !self.mem.is_free(at, len) {
                match at.checked_sub(PAGE) {
                    Some(v) if v >= PAGE => at = v,
                    _ => return Ok(err(ENOMEM)),
                }
            }
            self.mmap_top = at;
            at
        };
        Ok(if self.mem.map(at, len, prot) {
            at
        } else {
            err(ENOMEM)
        })
    }
}
