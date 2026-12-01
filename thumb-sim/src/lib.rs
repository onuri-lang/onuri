//! ARMv7-M Thumb-2 subset simulator: the local runner for the embedded
//! backend. QEMU in CI is the ground truth for hardware semantics; this crate
//! must stay independent of `cg-thumb` so each can check the other.
//!
//! Model, and its deliberate limits:
//! - One board: QEMU `mps2-an385` (Cortex-M3), the CI target. A writable
//!   code region (4 MiB SSRAM1 at 0) and RAM (4 MiB SSRAM2/3 at
//!   0x2000_0000), both at configurable bases. Everything else goes to the
//!   SCS or to the host's [`Mmio`]; [`CmsdkUart`] models UART0 at
//!   [`UART0_BASE`]. An address nothing answers is a bus fault (QEMU maps
//!   some of those ranges as "unimplemented" devices that ignore writes).
//! - SCS: SysTick, NVIC enable/pending, ICSR (VECTACTIVE, VECTPENDING,
//!   PENDSTSET/CLR), VTOR, CCR and the MPU have semantics. NVIC_IPR and
//!   SHPR are plain storage. Any other SCS address is a bus fault.
//! - MPU (PMSAv7, 8 regions, privileged access only): CTRL (ENABLE,
//!   HFNMIENA, PRIVDEFENA), RNR, RBAR and RASR (SIZE, SRD, AP, ENABLE; XN
//!   and the memory attributes are storage). Region checks apply to every
//!   core access except in HardFault with HFNMIENA clear; a violation is
//!   [`Fault::MemManage`].
//! - Only the main stack, privileged thread mode. All exceptions run at the
//!   reset priority, so one handler never preempts another and pending ones
//!   are taken lowest number first.
//! - Faults (bus, MPU, alignment, divide by zero, bad state) and UDF stop the
//!   machine, unless [`Config::vector_faults`] is set: then they enter
//!   HardFault as QEMU does (every configurable fault escalates; a failed
//!   stacking write is dropped and SP moves anyway), and only a fault in
//!   HardFault itself (lockup) stops the machine.
//! - One instruction is one SysTick clock.

mod decode;
pub use decode::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub code_base: u32,
    pub code_size: u32,
    pub ram_base: u32,
    pub ram_size: u32,
    /// CCR.UNALIGN_TRP: fault on unaligned LDR/STR/LDRH/STRH. LDREX/STREX,
    /// PUSH/POP and exception stacking always fault when unaligned.
    pub unaligned_trap: bool,
    /// CCR.DIV_0_TRP: fault on SDIV/UDIV by zero (otherwise the result is 0).
    pub div0_trap: bool,
    /// Take HardFault on a fault or UDF instead of stopping (see the crate docs).
    pub vector_faults: bool,
}

impl Default for Config {
    /// QEMU `mps2-an385`, with CCR at its reset value (no traps).
    fn default() -> Self {
        Config {
            code_base: 0,
            code_size: 4 << 20,
            ram_base: 0x2000_0000,
            ram_size: 4 << 20,
            unaligned_trap: false,
            div0_trap: false,
            vector_faults: false,
        }
    }
}

/// Host-modelled peripherals. `size` is 1, 2 or 4. Returning `None`/`false`
/// means nothing answers at `addr`, which is a bus fault.
pub trait Mmio {
    fn read(&mut self, addr: u32, size: u32) -> Option<u32>;
    fn write(&mut self, addr: u32, size: u32, value: u32) -> bool;
}

/// No peripherals.
impl Mmio for () {
    fn read(&mut self, _: u32, _: u32) -> Option<u32> {
        None
    }
    fn write(&mut self, _: u32, _: u32, _: u32) -> bool {
        false
    }
}

/// UART0 of `mps2-an385`.
pub const UART0_BASE: u32 = 0x4000_4000;

/// A CMSDK APB UART, as QEMU models it. Transmit: a DATA (+0x0) write sends
/// a byte only when CTRL.TXEN (+0x8, bit 0) is set; STATE (+0x4) never
/// reports TX busy. Receive: [`CmsdkUart::receive`] fills the one-byte
/// holding register (STATE.RXFULL, bit 1) and, with CTRL.RXINTEN (bit 3),
/// raises INTSTATUS.RX (+0xC, bit 1) until a write of 1 there clears it; a
/// DATA read empties the register. The UART has no NVIC link: the host
/// pends IRQ 0 while [`CmsdkUart::rx_irq`] holds. BAUDDIV (+0x10) is storage.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CmsdkUart {
    pub base: u32,
    pub ctrl: u32,
    pub bauddiv: u32,
    /// Bytes transmitted so far.
    pub out: Vec<u8>,
    /// The receive holding register.
    pub rx: Option<u8>,
    pub intstatus: u32,
}

impl CmsdkUart {
    pub fn uart0() -> Self {
        CmsdkUart {
            base: UART0_BASE,
            ..Default::default()
        }
    }

    /// Delivers `b` if the receiver is enabled (CTRL.RXEN, bit 1) and the
    /// holding register is empty, as QEMU's flow control does; else false.
    pub fn receive(&mut self, b: u8) -> bool {
        if self.ctrl & 2 == 0 || self.rx.is_some() {
            return false;
        }
        self.rx = Some(b);
        if self.ctrl & 8 != 0 {
            self.intstatus |= 2;
        }
        true
    }

    /// The receive interrupt line.
    pub fn rx_irq(&self) -> bool {
        self.intstatus & 2 != 0
    }
}

impl Mmio for CmsdkUart {
    fn read(&mut self, addr: u32, _: u32) -> Option<u32> {
        match addr.wrapping_sub(self.base) {
            0x0 => Some(self.rx.take().map_or(0, u32::from)),
            0x4 => Some(if self.rx.is_some() { 2 } else { 0 }),
            0xC => Some(self.intstatus),
            0x8 => Some(self.ctrl),
            0x10 => Some(self.bauddiv),
            _ => None,
        }
    }
    fn write(&mut self, addr: u32, _: u32, value: u32) -> bool {
        match addr.wrapping_sub(self.base) {
            0x0 if self.ctrl & 1 != 0 => self.out.push(value as u8),
            0x0 | 0x4 => {}
            0xC => self.intstatus &= !value,
            0x8 => self.ctrl = value & 0x7F,
            0x10 => self.bauddiv = value & 0xF_FFFF,
            _ => return false,
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Unsupported(DecodeError),
    Unaligned {
        addr: u32,
    },
    Bus {
        addr: u32,
    },
    /// An MPU violation (MemManage).
    MemManage {
        addr: u32,
    },
    DivideByZero,
    /// Interworking branch to an even address (UsageFault INVSTATE).
    InvalidState {
        target: u32,
    },
    BadExcReturn {
        value: u32,
    },
}

/// Why `run` or `step` stopped. On every stop `r[15]` is the address of the
/// instruction that stopped. Resuming is safe after `Breakpoint` (add 2 to
/// `r[15]` first), `StepLimit` and `Asleep`. After `Fault` or `Undefined` the
/// instruction may have partly run (for example a POP that faulted halfway),
/// so the state is for inspection only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Breakpoint {
        pc: u32,
        imm: u8,
    },
    /// UDF executed.
    Undefined {
        pc: u32,
        imm: u16,
    },
    Fault {
        pc: u32,
        fault: Fault,
    },
    StepLimit,
    /// WFI with nothing that could ever wake the core. The host may pend an
    /// IRQ and call `run` again.
    Asleep {
        pc: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadError {
    BadHeader(&'static str),
    /// A PT_LOAD segment that is truncated or outside the code region and RAM.
    BadSegment {
        paddr: u32,
    },
    BadVectorTable(Fault),
}

const SCS: std::ops::Range<u32> = 0xE000_E000..0xE000_F000;
const NUM_IRQS: u32 = 64;

/// What ends an instruction early; the step turns it into a [`Stop`].
enum Trap {
    Bkpt(u8),
    Udf(u16),
    Fault(Fault),
}

impl From<Fault> for Trap {
    fn from(f: Fault) -> Self {
        Trap::Fault(f)
    }
}

pub struct Machine<M: Mmio = ()> {
    /// r0-r15. `r[15]` is the address of the next instruction.
    pub r: [u32; 16],
    pub n: bool,
    pub z: bool,
    pub c: bool,
    pub v: bool,
    pub primask: bool,
    /// Current exception number, 0 in thread mode.
    pub ipsr: u32,
    pub steps: u64,
    pub mmio: M,
    cfg: Config,
    code: Vec<u8>,
    ram: Vec<u8>,
    monitor: Option<u32>,
    sleeping: bool,
    st_ctrl: u32,
    st_reload: u32,
    st_current: u32,
    st_countflag: bool,
    st_pending: bool,
    nvic_enabled: u64,
    nvic_pending: u64,
    vtor: u32,
    /// NVIC_IPR0-15 (bytes 0..64), then SHPR1-3 (bytes 64..76).
    priorities: [u8; 76],
    mpu: Mpu,
}

const MPU_REGIONS: usize = 8;

#[derive(Clone, Copy, Debug, Default)]
struct Mpu {
    ctrl: u32,
    rnr: u32,
    rbar: [u32; MPU_REGIONS],
    rasr: [u32; MPU_REGIONS],
}

impl Mpu {
    /// Whether a privileged access to `addr` is allowed (`write` for stores).
    /// `hard_fault`: the core runs at HardFault priority.
    fn allows(&self, addr: u32, write: bool, hard_fault: bool) -> bool {
        if self.ctrl & 1 == 0 || (hard_fault && self.ctrl & 2 == 0) {
            return true;
        }
        // The PPB (SCS included) always uses the default map.
        if (0xE000_0000..0xE010_0000).contains(&addr) {
            return true;
        }
        let hit = (0..MPU_REGIONS).rev().find(|&n| {
            let rasr = self.rasr[n];
            let bits = (rasr >> 1 & 0x1F) + 1;
            if rasr & 1 == 0 || bits < 5 {
                return false;
            }
            let size = 1u64 << bits;
            let base = self.rbar[n] as u64 & !(size - 1);
            let a = addr as u64;
            if a < base || a >= base + size {
                return false;
            }
            // Subregions (eighths) exist from 256 bytes up.
            let sub = ((a - base) / (size / 8)) as u32;
            bits < 8 || rasr >> (8 + sub) & 1 == 0
        });
        match hit {
            None => self.ctrl & 4 != 0,
            Some(n) => match self.rasr[n] >> 24 & 7 {
                1..=3 => true,
                5..=7 => !write,
                _ => false,
            },
        }
    }
}

impl Machine<()> {
    pub fn new(cfg: Config) -> Self {
        Machine::with_mmio(cfg, ())
    }
}

impl<M: Mmio> Machine<M> {
    pub fn with_mmio(cfg: Config, mmio: M) -> Self {
        Machine {
            r: [0; 16],
            n: false,
            z: false,
            c: false,
            v: false,
            primask: false,
            ipsr: 0,
            steps: 0,
            mmio,
            code: vec![0; cfg.code_size as usize],
            ram: vec![0; cfg.ram_size as usize],
            cfg,
            monitor: None,
            sleeping: false,
            st_ctrl: 0,
            st_reload: 0,
            st_current: 0,
            st_countflag: false,
            st_pending: false,
            nvic_enabled: 0,
            nvic_pending: 0,
            vtor: cfg.code_base,
            priorities: [0; 76],
            mpu: Mpu::default(),
        }
    }

    pub fn config(&self) -> Config {
        self.cfg
    }

    /// Resets the core (not memory): SP and PC come from the vector table
    /// at the code base, where VTOR points after reset.
    pub fn reset(&mut self) -> Result<(), Fault> {
        let base = self.cfg.code_base;
        let sp = self.read(base, 4)?;
        let pc = self.read(base.wrapping_add(4), 4)?;
        if pc & 1 == 0 {
            return Err(Fault::InvalidState { target: pc });
        }
        self.r = [0; 16];
        self.r[13] = sp & !3;
        self.r[14] = 0xFFFF_FFFF;
        self.r[15] = pc & !1;
        (self.n, self.z, self.c, self.v) = (false, false, false, false);
        (self.primask, self.ipsr, self.steps) = (false, 0, 0);
        (self.monitor, self.sleeping) = (None, false);
        (self.st_ctrl, self.st_reload, self.st_current) = (0, 0, 0);
        (self.st_countflag, self.st_pending) = (false, false);
        (self.nvic_enabled, self.nvic_pending) = (0, 0);
        (self.vtor, self.priorities) = (base, [0; 76]);
        self.mpu = Mpu::default();
        Ok(())
    }

    /// Loads the PT_LOAD segments of a little-endian ARM ELF32 image at
    /// their physical (load) addresses, then resets.
    pub fn load_elf(&mut self, bytes: &[u8]) -> Result<(), LoadError> {
        let u16_at = |o: usize| {
            bytes
                .get(o..o + 2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
        };
        let u32_at = |o: usize| {
            bytes
                .get(o..o + 4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        if bytes.len() < 52 || bytes[..4] != *b"\x7FELF" {
            return Err(LoadError::BadHeader("not an ELF file"));
        }
        if bytes[4] != 1 || bytes[5] != 1 {
            return Err(LoadError::BadHeader("not little-endian ELF32"));
        }
        if u16_at(18) != Some(40) {
            return Err(LoadError::BadHeader("not an ARM image"));
        }
        let phoff = u32_at(28).unwrap_or(0) as usize;
        let phentsize = u16_at(42).unwrap_or(0) as usize;
        let phnum = u16_at(44).unwrap_or(0) as usize;
        if phentsize < 32 {
            return Err(LoadError::BadHeader("bad program header size"));
        }
        for i in 0..phnum {
            let ph = phoff.saturating_add(i.saturating_mul(phentsize));
            let field = |k: usize| u32_at(ph.saturating_add(4 * k));
            let (Some(ty), Some(off), Some(paddr), Some(filesz), Some(memsz)) =
                (field(0), field(1), field(3), field(4), field(5))
            else {
                return Err(LoadError::BadHeader("truncated program header"));
            };
            if ty != 1 {
                continue;
            }
            let bad = LoadError::BadSegment { paddr };
            let data = bytes
                .get(off as usize..(off as usize).saturating_add(filesz as usize))
                .ok_or(bad)?;
            self.write_bytes(paddr, data).map_err(|_| bad)?;
            let zeros = vec![0; memsz.saturating_sub(filesz) as usize];
            self.write_bytes(paddr.wrapping_add(filesz), &zeros)
                .map_err(|_| bad)?;
        }
        self.reset().map_err(LoadError::BadVectorTable)
    }

    /// Host write into the code region or RAM.
    pub fn write_bytes(&mut self, addr: u32, bytes: &[u8]) -> Result<(), Fault> {
        match self.region(addr, bytes.len() as u32) {
            Some(mem) => {
                mem.copy_from_slice(bytes);
                Ok(())
            }
            None if bytes.is_empty() => Ok(()),
            None => Err(Fault::Bus { addr }),
        }
    }

    /// Word read as the core would see it (SCS and MMIO included).
    pub fn read_u32(&mut self, addr: u32) -> Result<u32, Fault> {
        self.read(addr, 4)
    }

    /// Word write as the core would see it (SCS and MMIO included).
    pub fn write_u32(&mut self, addr: u32, value: u32) -> Result<(), Fault> {
        self.write(addr, 4, value)
    }

    /// Marks external interrupt `n` (exception 16 + n) pending.
    pub fn pend_irq(&mut self, n: u32) {
        assert!(n < NUM_IRQS, "IRQ {n} out of range");
        self.nvic_pending |= 1 << n;
    }

    /// Enables external interrupt `n` in the NVIC, as a write to ISER would.
    pub fn enable_irq(&mut self, n: u32) {
        assert!(n < NUM_IRQS, "IRQ {n} out of range");
        self.nvic_enabled |= 1 << n;
    }

    /// Runs until a stop condition or until `limit` steps have run.
    pub fn run(&mut self, limit: u64) -> Stop {
        for _ in 0..limit {
            if let Err(stop) = self.step() {
                return stop;
            }
        }
        Stop::StepLimit
    }

    /// One step: take a pending exception, or execute one instruction.
    pub fn step(&mut self) -> Result<(), Stop> {
        let pc = self.r[15];
        self.steps += 1;
        self.tick();
        if self.sleeping {
            if self.pending().is_some() {
                self.sleeping = false;
            } else if self.st_ctrl & 3 == 3 {
                return Ok(());
            } else {
                return Err(Stop::Asleep { pc });
            }
        }
        let (result, entry) = match self.pending() {
            Some(n) if !self.primask && self.ipsr == 0 => {
                (self.enter_exception(n).map_err(Trap::from), true)
            }
            _ => (self.execute(pc), false),
        };
        let result = match result {
            Err(Trap::Udf(_) | Trap::Fault(_)) if self.cfg.vector_faults && self.ipsr != 3 => {
                // HardFault (MemManage, BusFault and UsageFault are disabled,
                // so they escalate). The stacked PC is the faulting
                // instruction. A failed exception entry has already moved SP
                // over its (partly written) frame: no second frame, as in QEMU.
                self.r[15] = pc;
                if !entry {
                    let _ = self.push_frame();
                }
                self.vector_to(3).map_err(Trap::from)
            }
            r => r,
        };
        // On a stop, PC points at the instruction that stopped (resume past a
        // BKPT by adding 2 to `r[15]`).
        result.map_err(|t| {
            self.r[15] = pc;
            match t {
                Trap::Bkpt(imm) => Stop::Breakpoint { pc, imm },
                Trap::Udf(imm) => Stop::Undefined { pc, imm },
                Trap::Fault(fault) => Stop::Fault { pc, fault },
            }
        })
    }

    fn execute(&mut self, pc: u32) -> Result<(), Trap> {
        let hw1 = self.read(pc, 2)? as u16;
        let hw2 = if is_wide(hw1) {
            self.read(pc.wrapping_add(2), 2)? as u16
        } else {
            0
        };
        let (insn, len) = decode(hw1, hw2).map_err(Fault::Unsupported)?;
        self.r[15] = pc.wrapping_add(len);
        self.exec(insn, pc)
    }

    // ---- registers and flags ----

    /// Register read as an operand: PC reads as the instruction address + 4.
    fn reg(&self, n: u8, pc: u32) -> u32 {
        if n == 15 {
            pc.wrapping_add(4)
        } else {
            self.r[n as usize]
        }
    }

    fn set_reg(&mut self, n: u8, value: u32) {
        // SP[1:0] are always zero on ARMv7-M.
        self.r[n as usize] = if n == 13 { value & !3 } else { value };
    }

    fn set_nz(&mut self, value: u32) {
        self.n = value >> 31 != 0;
        self.z = value == 0;
    }

    fn cond(&self, cond: u8) -> bool {
        let r = match cond >> 1 {
            0 => self.z,
            1 => self.c,
            2 => self.n,
            3 => self.v,
            4 => self.c && !self.z,
            5 => self.n == self.v,
            6 => self.n == self.v && !self.z,
            _ => true,
        };
        if cond & 1 == 1 && cond != 15 { !r } else { r }
    }

    fn xpsr(&self) -> u32 {
        (self.n as u32) << 31
            | (self.z as u32) << 30
            | (self.c as u32) << 29
            | (self.v as u32) << 28
            | 1 << 24
            | self.ipsr
    }

    /// BXWritePC: interworking branch, or exception return in handler mode.
    fn bx_write(&mut self, target: u32) -> Result<(), Fault> {
        if self.ipsr != 0 && target >> 28 == 0xF {
            return self.exception_return(target);
        }
        if target & 1 == 0 {
            return Err(Fault::InvalidState { target });
        }
        self.r[15] = target & !1;
        Ok(())
    }

    // ---- execution ----

    fn exec(&mut self, insn: Insn, pc: u32) -> Result<(), Trap> {
        match insn {
            Insn::Alu { op, s, rd, rn, op2 } => self.alu(op, s, rd, rn, op2, pc)?,
            Insn::Movt { rd, imm } => {
                self.set_reg(rd, (self.r[rd as usize] & 0xFFFF) | (imm as u32) << 16)
            }
            Insn::Adr { rd, imm } => self.set_reg(rd, (pc.wrapping_add(4) & !3).wrapping_add(imm)),
            Insn::Mul { s, rd, rn, rm } => {
                let v = self.reg(rn, pc).wrapping_mul(self.reg(rm, pc));
                self.set_reg(rd, v);
                if s {
                    self.set_nz(v);
                }
            }
            Insn::MulLong {
                signed,
                rdlo,
                rdhi,
                rn,
                rm,
            } => {
                let (a, b) = (self.reg(rn, pc), self.reg(rm, pc));
                let v = if signed {
                    (a as i32 as i64).wrapping_mul(b as i32 as i64) as u64
                } else {
                    a as u64 * b as u64
                };
                self.set_reg(rdlo, v as u32);
                self.set_reg(rdhi, (v >> 32) as u32);
            }
            Insn::Div { signed, rd, rn, rm } => {
                let (a, b) = (self.reg(rn, pc), self.reg(rm, pc));
                let v = if b == 0 {
                    if self.cfg.div0_trap {
                        return Err(Fault::DivideByZero.into());
                    }
                    0
                } else if signed {
                    (a as i32).wrapping_div(b as i32) as u32
                } else {
                    a / b
                };
                self.set_reg(rd, v);
            }
            Insn::B { cond, offset } => {
                if self.cond(cond) {
                    self.r[15] = pc.wrapping_add(4).wrapping_add(offset as u32);
                }
            }
            Insn::Bl { offset } => {
                self.r[14] = self.r[15] | 1;
                self.r[15] = pc.wrapping_add(4).wrapping_add(offset as u32);
            }
            Insn::Bx { rm } => self.bx_write(self.reg(rm, pc))?,
            Insn::Blx { rm } => {
                let target = self.reg(rm, pc);
                self.r[14] = self.r[15] | 1;
                self.bx_write(target)?;
            }
            Insn::Mem {
                load,
                size,
                signed,
                rt,
                rn,
                offset,
                index,
                add,
                wback,
            } => {
                let base = if rn == 15 {
                    pc.wrapping_add(4) & !3
                } else {
                    self.r[rn as usize]
                };
                let off = match offset {
                    Offset::Imm(i) => i,
                    Offset::Reg { rm, lsl } => self.r[rm as usize] << lsl,
                };
                let off_addr = if add {
                    base.wrapping_add(off)
                } else {
                    base.wrapping_sub(off)
                };
                let addr = if index { off_addr } else { base };
                let size = size as u32;
                if load {
                    let mut v = self.load(addr, size, false)?;
                    if signed {
                        let k = 32 - 8 * size;
                        v = (((v << k) as i32) >> k) as u32;
                    }
                    if wback {
                        self.set_reg(rn, off_addr);
                    }
                    if rt == 15 {
                        self.bx_write(v)?;
                    } else {
                        self.set_reg(rt, v);
                    }
                } else {
                    self.store(addr, size, self.reg(rt, pc), false)?;
                    if wback {
                        self.set_reg(rn, off_addr);
                    }
                }
            }
            Insn::Ldrex { rt, rn, imm } => {
                let addr = self.r[rn as usize].wrapping_add(imm);
                let v = self.load(addr, 4, true)?;
                self.set_reg(rt, v);
                self.monitor = Some(addr);
            }
            Insn::Strex { rd, rt, rn, imm } => {
                let addr = self.r[rn as usize].wrapping_add(imm);
                if addr & 3 != 0 {
                    return Err(Fault::Unaligned { addr }.into());
                }
                let ok = self.monitor == Some(addr);
                if ok {
                    self.store(addr, 4, self.r[rt as usize], true)?;
                }
                self.monitor = None;
                self.set_reg(rd, !ok as u32);
            }
            Insn::Push { regs } => {
                let sp = self.r[13].wrapping_sub(4 * regs.count_ones());
                let mut addr = sp;
                for i in (0..16).filter(|i| regs >> i & 1 == 1) {
                    self.store(addr, 4, self.r[i], true)?;
                    addr = addr.wrapping_add(4);
                }
                self.set_reg(13, sp);
            }
            Insn::Pop { regs } => {
                let mut addr = self.r[13];
                let mut new_pc = None;
                for i in (0..16).filter(|i| regs >> i & 1 == 1) {
                    let v = self.load(addr, 4, true)?;
                    if i == 15 {
                        new_pc = Some(v);
                    } else {
                        self.r[i] = v;
                    }
                    addr = addr.wrapping_add(4);
                }
                self.set_reg(13, addr);
                if let Some(target) = new_pc {
                    self.bx_write(target)?;
                }
            }
            Insn::Barrier | Insn::Nop => {}
            Insn::Cps { disable } => self.primask = disable,
            Insn::MrsPrimask { rd } => self.set_reg(rd, self.primask as u32),
            Insn::MsrPrimask { rn } => self.primask = self.r[rn as usize] & 1 == 1,
            Insn::Udf { imm } => return Err(Trap::Udf(imm)),
            Insn::Bkpt { imm } => return Err(Trap::Bkpt(imm)),
            Insn::Wfi => self.sleeping = true,
        }
        Ok(())
    }

    fn alu(&mut self, op: AluOp, s: bool, rd: u8, rn: u8, op2: Op2, pc: u32) -> Result<(), Fault> {
        use AluOp::*;
        let (b, sc) = match op2 {
            Op2::Imm { value, carry } => (value, carry.unwrap_or(self.c)),
            Op2::Reg { rm, shift, amount } => {
                shift_c(self.reg(rm, pc), shift, amount as u32, self.c)
            }
            Op2::RegReg { rm, shift, rs } => {
                shift_c(self.reg(rm, pc), shift, self.reg(rs, pc) & 0xFF, self.c)
            }
        };
        let a = self.reg(rn, pc);
        let logical = |r| (r, sc, self.v);
        let (res, c, v) = match op {
            And | Tst => logical(a & b),
            Eor | Teq => logical(a ^ b),
            Orr => logical(a | b),
            Orn => logical(a | !b),
            Bic => logical(a & !b),
            Mov => logical(b),
            Mvn => logical(!b),
            Add | Cmn => add_with_carry(a, b, false),
            Adc => add_with_carry(a, b, self.c),
            Sub | Cmp => add_with_carry(a, !b, true),
            Sbc => add_with_carry(a, !b, self.c),
            Rsb => add_with_carry(b, !a, true),
        };
        if !matches!(op, Tst | Teq | Cmp | Cmn) {
            if rd == 15 {
                // ALUWritePC = BranchWritePC: no interworking, no exception return.
                self.r[15] = res & !1;
            } else {
                self.set_reg(rd, res);
            }
        }
        if s {
            self.set_nz(res);
            self.c = c;
            self.v = v;
        }
        Ok(())
    }

    // ---- exceptions ----

    /// Highest-priority pending exception, ignoring PRIMASK.
    fn pending(&self) -> Option<u32> {
        if self.st_pending {
            return Some(15);
        }
        let p = self.nvic_pending & self.nvic_enabled;
        (p != 0).then(|| 16 + p.trailing_zeros())
    }

    fn enter_exception(&mut self, n: u32) -> Result<(), Fault> {
        self.push_frame()?;
        self.vector_to(n)
    }

    /// Stacks the exception frame (return address `r[15]`) and moves SP to
    /// it, even when a write fails (QEMU's behaviour; the first failure is
    /// returned and the later words are not written).
    fn push_frame(&mut self) -> Result<(), Fault> {
        let sp = self.r[13];
        let realign = sp & 4 != 0;
        let frame = sp.wrapping_sub(0x20) & !4;
        let xpsr = self.xpsr() | (realign as u32) << 9;
        let r = self.r;
        let words = [r[0], r[1], r[2], r[3], r[12], r[14], r[15], xpsr];
        self.r[13] = frame;
        for (i, w) in words.into_iter().enumerate() {
            self.store(frame.wrapping_add(4 * i as u32), 4, w, true)?;
        }
        Ok(())
    }

    /// Enters the handler of exception `n` (the frame is already stacked).
    fn vector_to(&mut self, n: u32) -> Result<(), Fault> {
        let vector = self.read(self.vtor.wrapping_add(4 * n), 4)?;
        if vector & 1 == 0 {
            return Err(Fault::InvalidState { target: vector });
        }
        if n == 15 {
            self.st_pending = false;
        } else if n >= 16 {
            self.nvic_pending &= !(1 << (n - 16));
        }
        self.r[14] = if self.ipsr == 0 {
            0xFFFF_FFF9
        } else {
            0xFFFF_FFF1
        };
        self.ipsr = n;
        self.monitor = None;
        self.r[15] = vector & !1;
        Ok(())
    }

    fn exception_return(&mut self, value: u32) -> Result<(), Fault> {
        // Only the main stack exists: 0xFFFFFFF1 (to handler) or 0xFFFFFFF9 (to thread).
        if value != 0xFFFF_FFF1 && value != 0xFFFF_FFF9 {
            return Err(Fault::BadExcReturn { value });
        }
        let frame = self.r[13];
        let mut w = [0u32; 8];
        for (i, slot) in w.iter_mut().enumerate() {
            *slot = self.load(frame.wrapping_add(4 * i as u32), 4, true)?;
        }
        let xpsr = w[7];
        let ipsr = xpsr & 0x1FF;
        if (value == 0xFFFF_FFF9) != (ipsr == 0) {
            return Err(Fault::BadExcReturn { value });
        }
        (self.r[0], self.r[1], self.r[2], self.r[3]) = (w[0], w[1], w[2], w[3]);
        (self.r[12], self.r[14], self.r[15]) = (w[4], w[5], w[6] & !1);
        self.r[13] = frame.wrapping_add(0x20) | (xpsr >> 9 & 1) << 2;
        (self.n, self.z, self.c, self.v) = (
            xpsr >> 31 != 0,
            xpsr >> 30 & 1 != 0,
            xpsr >> 29 & 1 != 0,
            xpsr >> 28 & 1 != 0,
        );
        self.ipsr = ipsr;
        self.monitor = None;
        Ok(())
    }

    /// One SysTick clock.
    fn tick(&mut self) {
        if self.st_ctrl & 1 == 0 {
            return;
        }
        if self.st_current == 0 {
            self.st_current = self.st_reload;
        } else {
            self.st_current -= 1;
            if self.st_current == 0 {
                self.st_countflag = true;
                self.st_pending |= self.st_ctrl & 2 != 0;
            }
        }
    }

    // ---- memory ----

    fn region(&mut self, addr: u32, size: u32) -> Option<&mut [u8]> {
        let (a, end) = (addr as u64, addr as u64 + size as u64);
        let c = self.cfg;
        for (base, mem) in [(c.code_base, &mut self.code), (c.ram_base, &mut self.ram)] {
            let base = base as u64;
            if a >= base && end <= base + mem.len() as u64 {
                let o = (a - base) as usize;
                return Some(&mut mem[o..o + size as usize]);
            }
        }
        None
    }

    /// Plain byte storage: code, RAM and the priority registers.
    fn backing(&mut self, addr: u32, size: u32) -> Option<&mut [u8]> {
        if self.region(addr, size).is_some() {
            return self.region(addr, size);
        }
        self.priority_bytes(addr, size)
    }

    /// Byte-addressable priority registers: NVIC_IPR and SHPR1-3.
    fn priority_bytes(&mut self, addr: u32, size: u32) -> Option<&mut [u8]> {
        let (o, size) = (addr as usize, size as usize);
        let at = match o {
            0xE000_E400..0xE000_E440 => o - 0xE000_E400,
            0xE000_ED18..0xE000_ED24 => o - 0xE000_ED18 + 64,
            _ => return None,
        };
        self.priorities.get_mut(at..at + size)
    }

    /// Naturally aligned access of 1, 2 or 4 bytes.
    fn read(&mut self, addr: u32, size: u32) -> Result<u32, Fault> {
        if !self.mpu.allows(addr, false, self.ipsr == 3) {
            return Err(Fault::MemManage { addr });
        }
        if let Some(mem) = self.backing(addr, size) {
            let mut w = [0u8; 4];
            w[..mem.len()].copy_from_slice(mem);
            return Ok(u32::from_le_bytes(w));
        }
        if SCS.contains(&addr) {
            return if size == 4 {
                self.scs_read(addr)
            } else {
                Err(Fault::Bus { addr })
            };
        }
        self.mmio.read(addr, size).ok_or(Fault::Bus { addr })
    }

    fn write(&mut self, addr: u32, size: u32, value: u32) -> Result<(), Fault> {
        if !self.mpu.allows(addr, true, self.ipsr == 3) {
            return Err(Fault::MemManage { addr });
        }
        if let Some(mem) = self.backing(addr, size) {
            let n = mem.len();
            mem.copy_from_slice(&value.to_le_bytes()[..n]);
            return Ok(());
        }
        if SCS.contains(&addr) {
            return if size == 4 {
                self.scs_write(addr, value)
            } else {
                Err(Fault::Bus { addr })
            };
        }
        if self.mmio.write(addr, size, value) {
            Ok(())
        } else {
            Err(Fault::Bus { addr })
        }
    }

    /// Data load with the alignment policy. `strict` accesses always need alignment.
    fn load(&mut self, addr: u32, size: u32, strict: bool) -> Result<u32, Fault> {
        if addr.is_multiple_of(size) {
            return self.read(addr, size);
        }
        if strict || self.cfg.unaligned_trap {
            return Err(Fault::Unaligned { addr });
        }
        let mut v = 0;
        for i in (0..size).rev() {
            v = v << 8 | self.read(addr.wrapping_add(i), 1)?;
        }
        Ok(v)
    }

    fn store(&mut self, addr: u32, size: u32, value: u32, strict: bool) -> Result<(), Fault> {
        if addr.is_multiple_of(size) {
            return self.write(addr, size, value);
        }
        if strict || self.cfg.unaligned_trap {
            return Err(Fault::Unaligned { addr });
        }
        for i in 0..size {
            self.write(addr.wrapping_add(i), 1, value >> (8 * i) & 0xFF)?;
        }
        Ok(())
    }

    fn scs_read(&mut self, addr: u32) -> Result<u32, Fault> {
        let k = (addr >> 2 & 1) as u64 * 32;
        Ok(match addr {
            0xE000_E010 => {
                let flag = std::mem::take(&mut self.st_countflag);
                self.st_ctrl | (flag as u32) << 16
            }
            0xE000_E014 => self.st_reload,
            0xE000_E018 => self.st_current,
            0xE000_E01C => 0,
            0xE000_E100 | 0xE000_E104 | 0xE000_E180 | 0xE000_E184 => {
                (self.nvic_enabled >> k) as u32
            }
            0xE000_E200 | 0xE000_E204 | 0xE000_E280 | 0xE000_E284 => {
                (self.nvic_pending >> k) as u32
            }
            // ICSR: PENDSTSET, ISRPENDING, VECTPENDING, VECTACTIVE.
            0xE000_ED04 => {
                let pending = self.pending().unwrap_or(0);
                (self.st_pending as u32) << 26
                    | ((pending != 0) as u32) << 22
                    | pending << 12
                    | self.ipsr
            }
            0xE000_ED08 => self.vtor,
            0xE000_ED14 => {
                (self.cfg.unaligned_trap as u32) << 3 | (self.cfg.div0_trap as u32) << 4 | 1 << 9
            }
            // MPU_TYPE: DREGION = 8, unified.
            0xE000_ED90 => (MPU_REGIONS as u32) << 8,
            0xE000_ED94 => self.mpu.ctrl,
            0xE000_ED98 => self.mpu.rnr,
            0xE000_ED9C => self.mpu.rbar[self.mpu.rnr as usize] | self.mpu.rnr,
            0xE000_EDA0 => self.mpu.rasr[self.mpu.rnr as usize],
            _ => return Err(Fault::Bus { addr }),
        })
    }

    fn scs_write(&mut self, addr: u32, value: u32) -> Result<(), Fault> {
        let bits = (value as u64) << ((addr >> 2 & 1) * 32);
        match addr {
            // CLKSOURCE, TICKINT, ENABLE
            0xE000_E010 => self.st_ctrl = value & 7,
            0xE000_E014 => self.st_reload = value & 0xFF_FFFF,
            0xE000_E018 => {
                self.st_current = 0;
                self.st_countflag = false;
            }
            0xE000_E100 | 0xE000_E104 => self.nvic_enabled |= bits,
            0xE000_E180 | 0xE000_E184 => self.nvic_enabled &= !bits,
            0xE000_E200 | 0xE000_E204 => self.nvic_pending |= bits,
            0xE000_E280 | 0xE000_E284 => self.nvic_pending &= !bits,
            // ICSR: PENDSTSET / PENDSTCLR. PendSV and NMI are not modelled.
            0xE000_ED04 => {
                if value & 1 << 26 != 0 {
                    self.st_pending = true;
                } else if value & 1 << 25 != 0 {
                    self.st_pending = false;
                }
            }
            0xE000_ED08 => self.vtor = value & 0xFFFF_FF80,
            0xE000_ED14 => {
                self.cfg.unaligned_trap = value >> 3 & 1 != 0;
                self.cfg.div0_trap = value >> 4 & 1 != 0;
            }
            0xE000_ED94 => self.mpu.ctrl = value & 7,
            0xE000_ED98 => self.mpu.rnr = value % MPU_REGIONS as u32,
            0xE000_ED9C => {
                if value & 0x10 != 0 {
                    if value & 0xF >= MPU_REGIONS as u32 {
                        return Err(Fault::Bus { addr });
                    }
                    self.mpu.rnr = value & 0xF;
                }
                self.mpu.rbar[self.mpu.rnr as usize] = value & !0x1F;
            }
            // XN, AP, TEX/S/C/B, SRD, SIZE, ENABLE.
            0xE000_EDA0 => self.mpu.rasr[self.mpu.rnr as usize] = value & 0x173F_FF3F,
            _ => return Err(Fault::Bus { addr }),
        }
        Ok(())
    }
}

/// AddWithCarry: (result, carry, overflow).
fn add_with_carry(x: u32, y: u32, carry_in: bool) -> (u32, bool, bool) {
    let unsigned = x as u64 + y as u64 + carry_in as u64;
    let signed = x as i32 as i64 + y as i32 as i64 + carry_in as i64;
    let r = unsigned as u32;
    (r, unsigned >> 32 != 0, r as i32 as i64 != signed)
}

/// Shift_C. An amount of 0 (only possible for register shifts) leaves the
/// value and carry unchanged.
fn shift_c(v: u32, shift: Shift, n: u32, carry_in: bool) -> (u32, bool) {
    if n == 0 && shift != Shift::Rrx {
        return (v, carry_in);
    }
    let bit = |i: u32| (v >> i) & 1 != 0;
    match shift {
        Shift::Lsl if n < 32 => (v << n, bit(32 - n)),
        Shift::Lsl => (0, n == 32 && bit(0)),
        Shift::Lsr if n < 32 => (v >> n, bit(n - 1)),
        Shift::Lsr => (0, n == 32 && bit(31)),
        Shift::Asr => {
            let n = n.min(32);
            (((v as i32) >> (n.min(31))) as u32, bit(n - 1))
        }
        Shift::Ror => {
            let r = v.rotate_right(n % 32);
            (r, r >> 31 != 0)
        }
        Shift::Rrx => ((carry_in as u32) << 31 | v >> 1, bit(0)),
    }
}
