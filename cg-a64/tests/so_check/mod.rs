//! The ELF reader and validator of the shared-library tests (ADR-0010
//! criterion 1d), shared by `elf_so.rs` (the writer) and `android_so.rs`
//! (the L1 library built from Onuri source). Written from the ELF and
//! AArch64 psABI specifications, without external tools.

#![allow(dead_code)]

use cg_a64::elf_so::*;
use std::collections::BTreeSet;

pub fn u16_at(f: &[u8], at: u64) -> u64 {
    u16::from_le_bytes(f[at as usize..at as usize + 2].try_into().unwrap()) as u64
}
pub fn u32_at(f: &[u8], at: u64) -> u64 {
    u32::from_le_bytes(f[at as usize..at as usize + 4].try_into().unwrap()) as u64
}
pub fn u64_at(f: &[u8], at: u64) -> u64 {
    u64::from_le_bytes(f[at as usize..at as usize + 8].try_into().unwrap())
}
pub fn cstr(f: &[u8], at: u64) -> String {
    let s = &f[at as usize..];
    String::from_utf8(s[..s.iter().position(|&c| c == 0).unwrap()].to_vec()).unwrap()
}

#[derive(Clone, Copy, Debug)]
pub struct Phdr {
    pub ty: u32,
    pub flags: u32,
    pub off: u64,
    pub vaddr: u64,
    pub filesz: u64,
    pub memsz: u64,
    pub align: u64,
}

#[derive(Clone, Debug)]
pub struct Shdr {
    pub name: String,
    pub ty: u32,
    pub flags: u64,
    pub addr: u64,
    pub off: u64,
    pub size: u64,
    pub link: u32,
    pub info: u32,
}

#[derive(Clone, Debug)]
pub struct Sym {
    pub name: String,
    pub info: u8,
    /// `st_other`: the visibility in its low two bits (0 = `STV_DEFAULT`).
    pub other: u8,
    pub shndx: u16,
    pub value: u64,
}

#[derive(Debug)]
pub struct Parsed {
    pub ph: Vec<Phdr>,
    pub sh: Vec<Shdr>,
    pub dynamic: Vec<(u64, u64)>,
    pub syms: Vec<Sym>,
    /// (r_offset, type, symbol, addend), `.rela.dyn` then `.rela.plt`.
    pub relocs: Vec<(u64, u32, u64, i64)>,
}

pub const PT_LOAD: u32 = 1;
pub const PT_DYNAMIC: u32 = 2;
pub const PT_INTERP: u32 = 3;
pub const PT_GNU_STACK: u32 = 0x6474_e551;
pub const PT_GNU_RELRO: u32 = 0x6474_e552;
pub const PF_X: u32 = 1;
pub const PF_W: u32 = 2;
pub const PF_R: u32 = 4;
pub const PAGE16: u64 = 16384;

impl Parsed {
    pub fn loads(&self) -> impl Iterator<Item = &Phdr> {
        self.ph.iter().filter(|p| p.ty == PT_LOAD)
    }
    pub fn one(&self, ty: u32) -> Phdr {
        let v: Vec<_> = self.ph.iter().filter(|p| p.ty == ty).collect();
        assert_eq!(v.len(), 1, "exactly one program header of type {ty:#x}");
        *v[0]
    }
    pub fn dt(&self, tag: u64) -> Option<u64> {
        self.dynamic.iter().find(|d| d.0 == tag).map(|d| d.1)
    }
    /// The load segment holding `[addr, addr + len)` in memory.
    pub fn seg_of(&self, addr: u64, len: u64) -> Option<Phdr> {
        self.loads()
            .find(|p| addr >= p.vaddr && addr + len <= p.vaddr + p.memsz)
            .copied()
    }
    /// File offset of a mapped address that has file bytes.
    pub fn file_off(&self, addr: u64, len: u64) -> u64 {
        let p = self
            .loads()
            .find(|p| addr >= p.vaddr && addr + len <= p.vaddr + p.filesz)
            .unwrap_or_else(|| panic!("{addr:#x}+{len} has no file bytes"));
        p.off + (addr - p.vaddr)
    }
    pub fn section(&self, name: &str) -> Option<&Shdr> {
        self.sh.iter().find(|s| s.name == name)
    }
}

pub fn parse(f: &[u8]) -> Parsed {
    assert!(f.len() >= 64);
    assert_eq!(&f[..4], b"\x7fELF");
    assert_eq!((f[4], f[5], f[6]), (2, 1, 1), "ELF64, little-endian, v1");
    assert_eq!(u16_at(f, 16), 3, "ET_DYN");
    assert_eq!(u16_at(f, 18), 183, "EM_AARCH64");
    assert_eq!(u32_at(f, 20), 1);
    assert_eq!(u16_at(f, 52), 64, "e_ehsize");
    assert_eq!(u16_at(f, 54), 56, "e_phentsize");
    assert_eq!(u16_at(f, 58), 64, "e_shentsize (bionic checks it)");
    let (phoff, phnum) = (u64_at(f, 32), u16_at(f, 56));
    let (shoff, shnum, shstrndx) = (u64_at(f, 40), u16_at(f, 60), u16_at(f, 62));
    assert!(phoff + 56 * phnum <= f.len() as u64);
    assert!(
        shnum > 0,
        "bionic refuses a library without section headers"
    );
    assert!(shoff + 64 * shnum <= f.len() as u64);
    assert!(
        shstrndx != 0 && shstrndx < shnum,
        "e_shstrndx (bionic, SDK >= 26)"
    );
    let ph = (0..phnum)
        .map(|i| {
            let h = phoff + 56 * i;
            Phdr {
                ty: u32_at(f, h) as u32,
                flags: u32_at(f, h + 4) as u32,
                off: u64_at(f, h + 8),
                vaddr: u64_at(f, h + 16),
                filesz: u64_at(f, h + 32),
                memsz: u64_at(f, h + 40),
                align: u64_at(f, h + 48),
            }
        })
        .collect::<Vec<_>>();
    let raw_sh: Vec<_> = (0..shnum)
        .map(|i| {
            let h = shoff + 64 * i;
            (
                u32_at(f, h),
                Shdr {
                    name: String::new(),
                    ty: u32_at(f, h + 4) as u32,
                    flags: u64_at(f, h + 8),
                    addr: u64_at(f, h + 16),
                    off: u64_at(f, h + 24),
                    size: u64_at(f, h + 32),
                    link: u32_at(f, h + 40) as u32,
                    info: u32_at(f, h + 44) as u32,
                },
            )
        })
        .collect();
    let shstr = raw_sh[shstrndx as usize].1.off;
    let sh: Vec<Shdr> = raw_sh
        .into_iter()
        .map(|(n, mut s)| {
            s.name = cstr(f, shstr + n);
            s
        })
        .collect();
    let mut p = Parsed {
        ph,
        sh,
        dynamic: Vec::new(),
        syms: Vec::new(),
        relocs: Vec::new(),
    };
    let d = p.one(PT_DYNAMIC);
    let mut k = 0;
    loop {
        let (tag, val) = (u64_at(f, d.off + 16 * k), u64_at(f, d.off + 16 * k + 8));
        k += 1;
        if tag == DT_NULL {
            break;
        }
        p.dynamic.push((tag, val));
        assert!(16 * k < d.filesz, "DT_NULL inside PT_DYNAMIC");
    }
    let strtab = p.file_off(p.dt(DT_STRTAB).unwrap(), p.dt(DT_STRSZ).unwrap());
    let hash = p.file_off(p.dt(DT_HASH).expect("DT_HASH"), 8);
    let nsym = u32_at(f, hash + 4);
    let symtab = p.file_off(p.dt(DT_SYMTAB).unwrap(), 24 * nsym);
    p.syms = (0..nsym)
        .map(|i| {
            let s = symtab + 24 * i;
            Sym {
                name: cstr(f, strtab + u32_at(f, s)),
                info: f[s as usize + 4],
                other: f[s as usize + 5],
                shndx: u16_at(f, s + 6) as u16,
                value: u64_at(f, s + 8),
            }
        })
        .collect();
    for (tab, size) in [(DT_RELA, DT_RELASZ), (DT_JMPREL, DT_PLTRELSZ)] {
        if let Some(a) = p.dt(tab) {
            let n = p.dt(size).unwrap();
            let o = p.file_off(a, n);
            for k in 0..n / 24 {
                let r = o + 24 * k;
                let info = u64_at(f, r + 8);
                p.relocs.push((
                    u64_at(f, r),
                    info as u32,
                    info >> 32,
                    u64_at(f, r + 16) as i64,
                ));
            }
        }
    }
    p
}

/// Every property of ADR-0010 criterion 1d, plus the loader rules the
/// writer documents. Returns the parsed file for further checks.
pub fn check_so(f: &[u8], exports: &[&str], needed: &[&str]) -> Parsed {
    let p = parse(f);

    // Program headers.
    assert!(p.ph.iter().all(|h| h.ty != PT_INTERP), "no PT_INTERP");
    let loads: Vec<Phdr> = p.loads().copied().collect();
    assert!(loads.len() >= 3);
    assert_eq!((loads[0].off, loads[0].vaddr), (0, 0), "headers are mapped");
    let mut prev_end_page = 0;
    let mut prev_file_end = 0;
    for (i, l) in loads.iter().enumerate() {
        assert_eq!(l.align, PAGE16, "load {i}: p_align is 16 KiB");
        assert_eq!(l.off % PAGE16, l.vaddr % PAGE16, "load {i}: offset ≡ vaddr");
        assert!(l.filesz <= l.memsz);
        assert!(l.off + l.filesz <= f.len() as u64);
        assert!(
            !(l.flags & PF_W != 0 && l.flags & PF_X != 0),
            "load {i} is W+X"
        );
        assert!(l.flags & PF_R != 0);
        // Ascending, and no 16 KiB page holds two segments.
        let first_page = l.vaddr / PAGE16;
        if i > 0 {
            assert!(first_page >= prev_end_page, "load {i} shares a 16 KiB page");
            // No file padding: only small alignment gaps between segments.
            assert!(
                l.off >= prev_file_end && l.off - prev_file_end < 16,
                "load {i}: {} bytes of file padding",
                l.off - prev_file_end
            );
        }
        prev_end_page = (l.vaddr + l.memsz).div_ceil(PAGE16);
        prev_file_end = l.off + l.filesz;
    }
    let stack = p.one(PT_GNU_STACK);
    assert_eq!(stack.flags & PF_X, 0, "non-executable stack");

    // RELRO: inside one writable segment; rounding its end up to 16 KiB (as
    // bionic does) must not reach writable data outside it.
    let relro = p.one(PT_GNU_RELRO);
    let rseg = p.seg_of(relro.vaddr, relro.memsz).expect("RELRO is loaded");
    assert!(rseg.flags & PF_W != 0);
    let relro_end = (relro.vaddr + relro.memsz).div_ceil(PAGE16) * PAGE16;
    for l in &loads {
        if l.flags & PF_W != 0 && l.vaddr != rseg.vaddr {
            assert!(l.vaddr >= relro_end, "writable data in the last RELRO page");
        }
    }
    assert_eq!(
        (rseg.vaddr + rseg.memsz).div_ceil(PAGE16),
        relro_end / PAGE16,
        "the RELRO segment is all RELRO"
    );

    // PT_DYNAMIC matches the .dynamic section, which links to a STRTAB
    // (bionic's ReadDynamicSection).
    let d = p.one(PT_DYNAMIC);
    let dsec = p.sh.iter().find(|s| s.ty == 6).expect("SHT_DYNAMIC");
    assert_eq!((dsec.off, dsec.size), (d.off, d.filesz));
    assert_eq!(
        p.sh[dsec.link as usize].ty, 3,
        ".dynamic sh_link is SHT_STRTAB"
    );
    assert_eq!(p.sh[dsec.link as usize].addr, p.dt(DT_STRTAB).unwrap());
    assert!(p.seg_of(d.vaddr, d.memsz).unwrap().flags & PF_W != 0);

    // .rela.plt names .got.plt in sh_info (SHF_INFO_LINK).
    if let Some(rp) = p.section(".rela.plt") {
        assert_eq!(p.sh[rp.info as usize].name, ".got.plt");
    }

    // Sections lie in their segments at consistent addresses.
    for s in &p.sh[1..] {
        if s.flags & 2 == 0 {
            assert!(s.off + s.size <= f.len() as u64);
            continue;
        }
        let seg = p
            .seg_of(s.addr, s.size)
            .unwrap_or_else(|| panic!("{} outside every load", s.name));
        if s.ty != 8 {
            assert_eq!(s.off - seg.off, s.addr - seg.vaddr, "{}", s.name);
        }
        let exec = s.flags & 4 != 0;
        let write = s.flags & 1 != 0;
        assert_eq!(exec, seg.flags & PF_X != 0, "{} exec flag", s.name);
        assert_eq!(write, seg.flags & PF_W != 0, "{} write flag", s.name);
    }

    // Dynamic tags: no startup work, no text relocations, BIND_NOW.
    for (tag, name) in [
        (12, "DT_INIT"),
        (13, "DT_FINI"),
        (25, "DT_INIT_ARRAY"),
        (26, "DT_FINI_ARRAY"),
        (32, "DT_PREINIT_ARRAY"),
        (22, "DT_TEXTREL"),
        (17, "DT_REL"),
    ] {
        assert!(p.dt(tag).is_none(), "{name} present");
    }
    assert_eq!(p.dt(DT_FLAGS).unwrap_or(0) & 0x4, 0, "DF_TEXTREL");
    assert_ne!(p.dt(DT_FLAGS).unwrap() & DF_BIND_NOW, 0);
    // RFC-0011 B6-1: `dlclose` never unmaps a library whose code C may still call.
    assert_ne!(
        p.dt(DT_FLAGS_1).unwrap() & DF_1_NODELETE,
        0,
        "DF_1_NODELETE"
    );
    assert_eq!(p.dt(DT_SYMENT), Some(24));
    if p.dt(DT_RELA).is_some() {
        assert_eq!(p.dt(DT_RELAENT), Some(24));
    }
    if p.dt(DT_JMPREL).is_some() {
        assert_eq!(p.dt(DT_PLTREL), Some(DT_RELA));
    }
    let strtab = p.file_off(p.dt(DT_STRTAB).unwrap(), 1);
    let got_needed: Vec<String> = p
        .dynamic
        .iter()
        .filter(|d| d.0 == DT_NEEDED)
        .map(|d| cstr(f, strtab + d.1))
        .collect();
    assert_eq!(got_needed, needed);
    assert!(p.dt(DT_SONAME).is_some());

    // Exactly the exports are defined; they are global, default
    // visibility, in a segment of the right kind.
    let defined: BTreeSet<&str> = p.syms[1..]
        .iter()
        .filter(|s| s.shndx != 0)
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(defined, exports.iter().copied().collect());
    assert_eq!(p.syms[0].name, "");
    for s in &p.syms[1..] {
        assert_eq!(s.info >> 4, 1, "{} is STB_GLOBAL", s.name);
        assert_eq!(s.other & 3, 0, "{} has STV_DEFAULT visibility", s.name);
        if s.shndx == 0 {
            assert_eq!(s.value, 0);
            continue;
        }
        let seg = p.seg_of(s.value, 1).expect("export is mapped");
        let func = s.info & 0xf == 2;
        assert_eq!(func, seg.flags & PF_X != 0, "{}", s.name);
        let sec = &p.sh[s.shndx as usize];
        assert!(
            sec.addr <= s.value && s.value < sec.addr + sec.size,
            "{} lies in its st_shndx section {}",
            s.name,
            sec.name
        );
    }
    // DT_HASH finds every symbol.
    let hash = p.file_off(p.dt(DT_HASH).unwrap(), 8);
    let nbucket = u32_at(f, hash);
    assert_eq!(u32_at(f, hash + 4), p.syms.len() as u64, "nchain = symbols");
    for (i, s) in p.syms.iter().enumerate().skip(1) {
        let mut k = u32_at(
            f,
            hash + 8 + 4 * (elf_hash(s.name.as_bytes()) as u64 % nbucket),
        );
        while k != 0 && k as usize != i {
            k = u32_at(f, hash + 8 + 4 * nbucket + 4 * k);
        }
        assert_eq!(k as usize, i, "hash lookup of {}", s.name);
    }

    // Relocations: only RELATIVE, GLOB_DAT and JUMP_SLOT, all in writable
    // segments (no text relocations); RELATIVE first, counted.
    let n_rel = p.dt(DT_RELACOUNT).unwrap_or(0) as usize;
    for (k, &(off, ty, sym, _)) in p.relocs.iter().enumerate() {
        let seg = p.seg_of(off, 8).expect("relocation target mapped");
        assert!(seg.flags & PF_W != 0, "text relocation at {off:#x}");
        match ty {
            R_AARCH64_RELATIVE => {
                assert!(k < n_rel, "RELATIVE after DT_RELACOUNT");
                assert_eq!(sym, 0);
            }
            R_AARCH64_GLOB_DAT | R_AARCH64_JUMP_SLOT => {
                assert!(k >= n_rel);
                assert_eq!(p.syms[sym as usize].shndx, 0, "binds an import");
                let sec = if ty == R_AARCH64_GLOB_DAT {
                    ".got"
                } else {
                    ".got.plt"
                };
                let s = p.section(sec).unwrap();
                assert!(off >= s.addr && off + 8 <= s.addr + s.size);
            }
            t => panic!("relocation type {t}"),
        }
    }
    p
}
