//! A minimal dynamic loader and a host-call bridge, so tests can load an
//! AArch64 `ET_DYN` shared library into a host-provided process and call
//! its exports, as the NativeActivity and JNI hosts do (ADR-0010 criteria
//! 1b–1d). It stands in for `dlopen` until the arm64 CI runner runs the
//! real one.
//!
//! [`Machine::load_so`] does what a loader does for a library with no
//! startup work, and refuses anything else so a test cannot pass by
//! accident:
//! - maps every `PT_LOAD` at `base + p_vaddr` with the page size the caller
//!   picks (4 KiB or 16 KiB), as `mmap` does: whole pages, the file bytes
//!   from the page-aligned file offset, zeros past `p_filesz`. Two
//!   segments that would share a page, or a segment whose offset and
//!   address differ modulo the page size or its `p_align`, are errors;
//! - reads `PT_DYNAMIC` from the mapped image, needs `DT_HASH` (for the
//!   symbol count), `DT_SYMTAB`, `DT_STRTAB`, `DT_STRSZ`;
//! - applies `R_AARCH64_RELATIVE`, `GLOB_DAT`, `JUMP_SLOT` and `ABS64` from
//!   `DT_RELA` and `DT_JMPREL` (which must be `DT_PLTREL` = `DT_RELA`).
//!   An undefined symbol is resolved by the host's resolver; a defined one
//!   to its address in the library. Relocations are written with the
//!   page permissions of the mapping, so a text relocation faults;
//! - `mprotect`s `PT_GNU_RELRO` read-only, rounding its end **up** to a page
//!   as bionic does (glibc rounds down), so data that shares the last RELRO
//!   page becomes read-only and the test catches it;
//! - refuses `DT_TEXTREL` (or `DF_TEXTREL`), `DT_INIT`, `DT_INIT_ARRAY`,
//!   `DT_PREINIT_ARRAY`, `DT_FINI`, `DT_FINI_ARRAY`, `DT_REL` and
//!   `DT_GNU_HASH` without `DT_HASH`.
//!
//! [`Machine::map_host_fns`] maps entry points for functions the host
//! implements in Rust (stub `libandroid`, `liblog`): each is a `BRK` the
//! bridge recognizes by its address. [`Machine::call`] calls a guest
//! function with AAPCS64 arguments, runs host functions when the guest
//! calls them, and checks on return that the callee-saved registers
//! (X19–X29) and SP are preserved.

use crate::mem::{PAGE, PROT_EXEC, PROT_READ, PROT_WRITE};
use crate::{Machine, Stop};
use std::collections::BTreeMap;
use std::fmt;

const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_GNU_RELRO: u32 = 0x6474_e552;

const DT_NULL: u64 = 0;
const DT_NEEDED: u64 = 1;
const DT_PLTRELSZ: u64 = 2;
const DT_HASH: u64 = 4;
const DT_STRTAB: u64 = 5;
const DT_SYMTAB: u64 = 6;
const DT_RELA: u64 = 7;
const DT_RELASZ: u64 = 8;
const DT_RELAENT: u64 = 9;
const DT_STRSZ: u64 = 10;
const DT_SYMENT: u64 = 11;
const DT_INIT: u64 = 12;
const DT_FINI: u64 = 13;
const DT_SONAME: u64 = 14;
const DT_REL: u64 = 17;
const DT_PLTREL: u64 = 20;
const DT_TEXTREL: u64 = 22;
const DT_JMPREL: u64 = 23;
const DT_INIT_ARRAY: u64 = 25;
const DT_FINI_ARRAY: u64 = 26;
const DT_FLAGS: u64 = 30;
const DT_PREINIT_ARRAY: u64 = 32;
const DF_TEXTREL: u64 = 0x4;

const R_AARCH64_ABS64: u32 = 257;
const R_AARCH64_GLOB_DAT: u32 = 1025;
const R_AARCH64_JUMP_SLOT: u32 = 1026;
const R_AARCH64_RELATIVE: u32 = 1027;

/// `BRK #0xa64` marks a host entry point or the return trampoline.
const HOST_BRK: u32 = 0xD420_0000 | (0xa64 << 5);

/// A shared library loaded by [`Machine::load_so`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedLib {
    /// The load bias: every `p_vaddr` and symbol value is relative to it.
    pub base: u64,
    pub soname: Option<String>,
    /// `DT_NEEDED`, in order.
    pub needed: Vec<String>,
    /// Defined global and weak symbols: name → address.
    pub exports: BTreeMap<String, u64>,
    /// Undefined symbols that relocations resolved through the host:
    /// name → address.
    pub imports: BTreeMap<String, u64>,
    /// Mapped ranges `(start, end, prot)` after RELRO protection.
    pub segments: Vec<(u64, u64, u8)>,
    /// Relocations applied, by type: (RELATIVE, GLOB_DAT, JUMP_SLOT, ABS64).
    pub reloc_counts: (usize, usize, usize, usize),
}

impl SharedLib {
    pub fn export(&self, name: &str) -> Option<u64> {
        self.exports.get(name).copied()
    }
}

fn rd_u16(b: &[u8], at: usize) -> u64 {
    u16::from_le_bytes([b[at], b[at + 1]]) as u64
}
fn rd_u32(b: &[u8], at: usize) -> u64 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as u64
}
fn rd_u64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

impl Machine {
    fn guest_u64(&self, addr: u64) -> Result<u64, String> {
        let mut b = [0u8; 8];
        self.mem
            .read(addr, &mut b, PROT_READ)
            .map_err(|a| format!("loader read of unmapped {a:#x}"))?;
        Ok(u64::from_le_bytes(b))
    }

    fn guest_u32(&self, addr: u64) -> Result<u64, String> {
        let mut b = [0u8; 4];
        self.mem
            .read(addr, &mut b, PROT_READ)
            .map_err(|a| format!("loader read of unmapped {a:#x}"))?;
        Ok(u32::from_le_bytes(b) as u64)
    }

    fn guest_str(&self, addr: u64, limit: u64) -> Result<String, String> {
        let mut out = Vec::new();
        for i in 0..limit {
            let mut c = [0u8];
            self.mem
                .read(addr + i, &mut c, PROT_READ)
                .map_err(|a| format!("string at unmapped {a:#x}"))?;
            if c[0] == 0 {
                return String::from_utf8(out).map_err(|_| "symbol name is not UTF-8".into());
            }
            out.push(c[0]);
        }
        Err(format!("string at {addr:#x} runs past DT_STRSZ"))
    }

    /// Loads an AArch64 `ET_DYN` at load bias `base` (a multiple of `page`
    /// and of every `p_align`), with `page` = 4096 or 16384 for the
    /// kernel page size to model. `resolve` gives the address of each
    /// undefined symbol a relocation needs (a host function from
    /// [`Machine::map_host_fns`], or host data); `None` fails the load,
    /// as an unresolved symbol does under `RTLD_NOW`.
    pub fn load_so(
        &mut self,
        image: &[u8],
        base: u64,
        page: u64,
        resolve: &mut dyn FnMut(&str) -> Option<u64>,
    ) -> Result<SharedLib, String> {
        let b = image;
        if page != 4096 && page != 16384 {
            return Err(format!("page size {page} is not 4096 or 16384"));
        }
        if !base.is_multiple_of(page) {
            return Err(format!("base {base:#x} is not page-aligned"));
        }
        if b.len() < 64 || &b[..4] != b"\x7fELF" || b[4] != 2 || b[5] != 1 {
            return Err("not a little-endian ELF64 file".into());
        }
        if rd_u16(b, 16) != 3 {
            return Err(format!("e_type {} is not ET_DYN", rd_u16(b, 16)));
        }
        if rd_u16(b, 18) != 183 {
            return Err("e_machine is not EM_AARCH64".into());
        }
        let phoff = rd_u64(b, 32) as usize;
        let phnum = rd_u16(b, 56) as usize;
        if rd_u16(b, 54) != 56 || phoff + 56 * phnum > b.len() {
            return Err("bad program header table".into());
        }
        let round_down = |x: u64| x & !(page - 1);
        let round_up = |x: u64| x.div_ceil(page) * page;
        let mut segments = Vec::new();
        // (p_vaddr, p_memsz) of each PT_LOAD, to bound relocation targets.
        let mut loads: Vec<(u64, u64)> = Vec::new();
        let mut dynamic = None;
        let mut relro = None;
        for i in 0..phnum {
            let h = phoff + 56 * i;
            let ty = rd_u32(b, h) as u32;
            let flags = rd_u32(b, h + 4);
            let off = rd_u64(b, h + 8);
            let vaddr = rd_u64(b, h + 16);
            let filesz = rd_u64(b, h + 32);
            let memsz = rd_u64(b, h + 40);
            let palign = rd_u64(b, h + 48);
            match ty {
                PT_DYNAMIC => dynamic = Some((vaddr, memsz)),
                PT_GNU_RELRO => relro = Some((vaddr, memsz)),
                PT_LOAD => {}
                _ => continue,
            }
            if ty != PT_LOAD {
                continue;
            }
            if !palign.is_power_of_two() || palign < page {
                return Err(format!(
                    "segment {i}: p_align {palign:#x} is below the page size {page:#x}"
                ));
            }
            if !base.is_multiple_of(palign) {
                return Err(format!("base {base:#x} is not {palign:#x}-aligned"));
            }
            if off % palign != vaddr % palign {
                return Err(format!(
                    "segment {i}: offset {off:#x} and address {vaddr:#x} differ mod p_align"
                ));
            }
            if filesz > memsz || off.checked_add(filesz).is_none_or(|e| e > b.len() as u64) {
                return Err(format!("segment {i}: bad sizes"));
            }
            let start = base + round_down(vaddr);
            let end = base + round_up(vaddr + memsz);
            if !self.mem.is_free(start, end - start) {
                return Err(format!(
                    "segment {i}: page range {start:#x}..{end:#x} overlaps another mapping"
                ));
            }
            let prot = (if flags & 4 != 0 { PROT_READ } else { 0 })
                | (if flags & 2 != 0 { PROT_WRITE } else { 0 })
                | (if flags & 1 != 0 { PROT_EXEC } else { 0 });
            if prot & PROT_WRITE != 0 && prot & PROT_EXEC != 0 {
                return Err(format!("segment {i} is writable and executable"));
            }
            if !self.mem.map(start, end - start, prot) {
                return Err("out of memory".into());
            }
            // mmap of the file pages: from the page-aligned file offset.
            let fstart = round_down(off);
            self.mem
                .write(start, &b[fstart as usize..(off + filesz) as usize], true)
                .map_err(|a| format!("cannot write {a:#x}"))?;
            segments.push((start, end, prot));
            loads.push((vaddr, memsz));
        }
        if segments.is_empty() {
            return Err("no PT_LOAD segment".into());
        }
        let (dyn_vaddr, dyn_size) = dynamic.ok_or("no PT_DYNAMIC")?;

        let mut tags: Vec<(u64, u64)> = Vec::new();
        for k in 0..dyn_size / 16 {
            let at = base + dyn_vaddr + 16 * k;
            let tag = self.guest_u64(at)?;
            let val = self.guest_u64(at + 8)?;
            if tag == DT_NULL {
                break;
            }
            tags.push((tag, val));
        }
        let one = |t: u64| tags.iter().find(|(k, _)| *k == t).map(|&(_, v)| v);
        for (t, why) in [
            (DT_TEXTREL, "DT_TEXTREL (text relocations)"),
            (DT_INIT, "DT_INIT (startup work)"),
            (DT_INIT_ARRAY, "DT_INIT_ARRAY (startup work)"),
            (DT_PREINIT_ARRAY, "DT_PREINIT_ARRAY (startup work)"),
            (DT_FINI, "DT_FINI"),
            (DT_FINI_ARRAY, "DT_FINI_ARRAY"),
            (DT_REL, "DT_REL (AArch64 uses RELA)"),
        ] {
            if one(t).is_some() {
                return Err(format!("unsupported: {why}"));
            }
        }
        if one(DT_FLAGS).unwrap_or(0) & DF_TEXTREL != 0 {
            return Err("unsupported: DF_TEXTREL (text relocations)".into());
        }
        if one(DT_SYMENT).is_some_and(|v| v != 24) || one(DT_RELAENT).is_some_and(|v| v != 24) {
            return Err("DT_SYMENT or DT_RELAENT is not 24".into());
        }
        let hash = one(DT_HASH).ok_or("no DT_HASH (DT_GNU_HASH alone is not supported)")?;
        let symtab = one(DT_SYMTAB).ok_or("no DT_SYMTAB")?;
        let strtab = one(DT_STRTAB).ok_or("no DT_STRTAB")?;
        let strsz = one(DT_STRSZ).ok_or("no DT_STRSZ")?;
        let nsym = self.guest_u32(base + hash + 4)?;
        let name_at = |m: &Machine, off: u64| -> Result<String, String> {
            if off >= strsz {
                return Err(format!("string offset {off:#x} past DT_STRSZ"));
            }
            m.guest_str(base + strtab + off, strsz - off)
        };

        let soname = one(DT_SONAME).map(|o| name_at(self, o)).transpose()?;
        let needed = tags
            .iter()
            .filter(|(t, _)| *t == DT_NEEDED)
            .map(|&(_, o)| name_at(self, o))
            .collect::<Result<Vec<_>, _>>()?;

        // Symbols: (name, defined address or None).
        let mut syms = Vec::new();
        let mut exports = BTreeMap::new();
        for i in 0..nsym {
            let at = base + symtab + 24 * i;
            let name_off = self.guest_u32(at)?;
            let info_word = self.guest_u64(at + 4)?; // info, other, shndx, ...
            let info = info_word as u8;
            let shndx = (info_word >> 16) as u16;
            let value = self.guest_u64(at + 8)?;
            let name = if name_off == 0 {
                String::new()
            } else {
                name_at(self, name_off)?
            };
            let bind = info >> 4;
            let defined = (shndx != 0).then_some(base + value);
            if let Some(a) = defined
                && i != 0
                && (bind == 1 || bind == 2)
            {
                exports.insert(name.clone(), a);
            }
            syms.push((name, defined));
        }

        // Relocations.
        let mut tables = Vec::new();
        if let Some(rela) = one(DT_RELA) {
            tables.push((rela, one(DT_RELASZ).ok_or("DT_RELA without DT_RELASZ")?));
        }
        if let Some(jmp) = one(DT_JMPREL) {
            if one(DT_PLTREL) != Some(DT_RELA) {
                return Err("DT_PLTREL is not DT_RELA".into());
            }
            tables.push((
                jmp,
                one(DT_PLTRELSZ).ok_or("DT_JMPREL without DT_PLTRELSZ")?,
            ));
        }
        let mut imports = BTreeMap::new();
        let mut counts = (0, 0, 0, 0);
        for (table, size) in tables {
            for k in 0..size / 24 {
                let at = base + table + 24 * k;
                let r_offset = self.guest_u64(at)?;
                let r_info = self.guest_u64(at + 8)?;
                let addend = self.guest_u64(at + 16)?;
                let ty = r_info as u32;
                let sym = r_info >> 32;
                let value = match ty {
                    R_AARCH64_RELATIVE => {
                        counts.0 += 1;
                        base.wrapping_add(addend)
                    }
                    R_AARCH64_GLOB_DAT | R_AARCH64_JUMP_SLOT | R_AARCH64_ABS64 => {
                        match ty {
                            R_AARCH64_GLOB_DAT => counts.1 += 1,
                            R_AARCH64_JUMP_SLOT => counts.2 += 1,
                            _ => counts.3 += 1,
                        }
                        let (name, defined) = syms
                            .get(sym as usize)
                            .ok_or(format!("relocation symbol {sym} out of range"))?;
                        let s = match defined {
                            Some(a) => *a,
                            None => {
                                let a = resolve(name).ok_or(format!("undefined symbol {name}"))?;
                                imports.insert(name.clone(), a);
                                a
                            }
                        };
                        s.wrapping_add(addend)
                    }
                    t => return Err(format!("unsupported relocation type {t}")),
                };
                if !loads.iter().any(|&(v, m)| {
                    r_offset >= v && r_offset.checked_add(8).is_some_and(|e| e <= v + m)
                }) {
                    return Err(format!(
                        "relocation offset {r_offset:#x} is outside the library's segments"
                    ));
                }
                let p = base + r_offset;
                self.mem
                    .write(p, &value.to_le_bytes(), false)
                    .map_err(|_| {
                        format!(
                            "relocation at {p:#x} is not in a writable segment (text relocation)"
                        )
                    })?;
            }
        }

        if let Some((v, size)) = relro {
            let start = base + round_down(v);
            let end = base + round_up(v + size);
            if !self.mem.protect(start, end - start, PROT_READ) {
                return Err("PT_GNU_RELRO covers unmapped pages".into());
            }
            for s in &mut segments {
                if s.0 >= start && s.1 <= end {
                    s.2 = PROT_READ;
                }
            }
        }

        Ok(SharedLib {
            base,
            soname,
            needed,
            exports,
            imports,
            segments,
            reloc_counts: counts,
        })
    }

    /// Maps `count` host function entry points and a return trampoline in
    /// one read-execute page range at `addr` (page-aligned and free).
    pub fn map_host_fns(&mut self, addr: u64, count: usize) -> Result<HostFns, String> {
        let len = (4 * (count as u64 + 1)).div_ceil(PAGE) * PAGE;
        if !addr.is_multiple_of(PAGE) || !self.mem.is_free(addr, len) {
            return Err(format!("host page {addr:#x} is not aligned or not free"));
        }
        if !self.mem.map(addr, len, PROT_READ | PROT_EXEC) {
            return Err("out of memory".into());
        }
        let code: Vec<u8> = (0..=count).flat_map(|_| HOST_BRK.to_le_bytes()).collect();
        self.mem
            .write(addr, &code, true)
            .map_err(|a| format!("cannot write {a:#x}"))?;
        Ok(HostFns { base: addr, count })
    }

    /// Calls the guest function at `func` with up to eight integer
    /// arguments (X0–X7) and returns X0. When the guest calls a host entry
    /// point `i`, `host(machine, i)` runs; it reads the arguments from
    /// `x[0..8]` and leaves its result in `x[0]`, and the guest resumes at
    /// its return address. `host` may itself call back into the guest.
    /// The machine needs a stack (`sp` 16-byte aligned and mapped), for
    /// example from [`Machine::setup_stack`].
    pub fn call(
        &mut self,
        fns: &HostFns,
        func: u64,
        args: &[u64],
        limit: u64,
        host: &mut dyn FnMut(&mut Machine, usize) -> Result<(), String>,
    ) -> Result<u64, CallError> {
        if args.len() > 8 {
            return Err(CallError::Abi("more than 8 integer arguments".into()));
        }
        if self.sp == 0 || !self.sp.is_multiple_of(16) {
            return Err(CallError::Abi(format!(
                "no 16-byte aligned stack (sp = {:#x})",
                self.sp
            )));
        }
        let saved: Vec<u64> = self.x[19..=29].to_vec();
        let (sp, pc, lr) = (self.sp, self.pc, self.x[30]);
        self.x[..args.len()].copy_from_slice(args);
        self.x[30] = fns.ret_addr();
        self.pc = func;
        let mut left = limit;
        loop {
            let before = self.steps;
            let stop = self.run(left);
            left = left.saturating_sub(self.steps - before);
            match stop {
                Stop::Breakpoint { pc: at, .. } if at == fns.ret_addr() => break,
                Stop::Breakpoint { pc: at, .. } if fns.index(at).is_some() => {
                    let i = fns.index(at).unwrap();
                    let ret = self.x[30];
                    host(self, i).map_err(CallError::Host)?;
                    self.pc = ret;
                    self.x[30] = ret;
                }
                s => return Err(CallError::Stop(s)),
            }
        }
        let result = self.x[0];
        for (k, v) in saved.iter().enumerate() {
            if self.x[19 + k] != *v {
                return Err(CallError::Abi(format!(
                    "callee-saved x{} changed: {v:#x} -> {:#x}",
                    19 + k,
                    self.x[19 + k]
                )));
            }
        }
        if self.sp != sp {
            return Err(CallError::Abi(format!(
                "sp changed: {sp:#x} -> {:#x}",
                self.sp
            )));
        }
        self.pc = pc;
        self.x[30] = lr;
        Ok(result)
    }
}

/// Host function entry points mapped by [`Machine::map_host_fns`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostFns {
    base: u64,
    count: usize,
}

impl HostFns {
    /// The guest address of host function `i`.
    pub fn addr(&self, i: usize) -> u64 {
        assert!(i < self.count, "host function {i} of {}", self.count);
        self.base + 4 * i as u64
    }

    fn ret_addr(&self) -> u64 {
        self.base + 4 * self.count as u64
    }

    fn index(&self, pc: u64) -> Option<usize> {
        let i = pc.checked_sub(self.base)? / 4;
        (pc.is_multiple_of(4) && (i as usize) < self.count).then_some(i as usize)
    }
}

/// Why [`Machine::call`] failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallError {
    /// The guest stopped (fault, unsupported instruction, step limit...).
    Stop(Stop),
    /// A host function failed.
    Host(String),
    /// The call or the callee broke AAPCS64 (stack, callee-saved registers).
    Abi(String),
}

impl fmt::Display for CallError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            CallError::Stop(s) => write!(f, "guest stopped: {s}"),
            CallError::Host(e) => write!(f, "host function failed: {e}"),
            CallError::Abi(e) => write!(f, "AAPCS64 violation: {e}"),
        }
    }
}

impl std::error::Error for CallError {}
