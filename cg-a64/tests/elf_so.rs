//! The shared-library writer (ADR-0010 criterion 1d), checked without
//! external tools:
//! - `check_so`, an ELF reader written here from the ELF and AArch64 psABI
//!   specifications, checks every structural property 1d lists and the
//!   loader rules of bionic and glibc the writer follows;
//! - `a64-sim`'s minimal dynamic loader maps the library into a simulated
//!   host process (4 KiB and 16 KiB pages), applies its relocations
//!   against stub `libandroid` and `liblog` functions written in Rust, and
//!   calls its exports, including through the NativeActivity callback
//!   table (A1).

use a64_sim::{CallError, Config, Machine, SharedLib};
use cg_a64::elf_so::*;
use cg_a64::{AddSub, Addr, Inst, MemOp, MovOp, PairMode, PairOp, Reg, Width, alias, encode};
use std::collections::{BTreeMap, BTreeSet, HashMap};

// ---------------------------------------------------------------------------
// The ELF reader and validator.

fn u16_at(f: &[u8], at: u64) -> u64 {
    u16::from_le_bytes(f[at as usize..at as usize + 2].try_into().unwrap()) as u64
}
fn u32_at(f: &[u8], at: u64) -> u64 {
    u32::from_le_bytes(f[at as usize..at as usize + 4].try_into().unwrap()) as u64
}
fn u64_at(f: &[u8], at: u64) -> u64 {
    u64::from_le_bytes(f[at as usize..at as usize + 8].try_into().unwrap())
}
fn cstr(f: &[u8], at: u64) -> String {
    let s = &f[at as usize..];
    String::from_utf8(s[..s.iter().position(|&c| c == 0).unwrap()].to_vec()).unwrap()
}

#[derive(Clone, Copy, Debug)]
struct Phdr {
    ty: u32,
    flags: u32,
    off: u64,
    vaddr: u64,
    filesz: u64,
    memsz: u64,
    align: u64,
}

#[derive(Clone, Debug)]
struct Shdr {
    name: String,
    ty: u32,
    flags: u64,
    addr: u64,
    off: u64,
    size: u64,
    link: u32,
    info: u32,
}

#[derive(Clone, Debug)]
struct Sym {
    name: String,
    info: u8,
    shndx: u16,
    value: u64,
}

#[derive(Debug)]
struct Parsed {
    ph: Vec<Phdr>,
    sh: Vec<Shdr>,
    dynamic: Vec<(u64, u64)>,
    syms: Vec<Sym>,
    /// (r_offset, type, symbol, addend), `.rela.dyn` then `.rela.plt`.
    relocs: Vec<(u64, u32, u64, i64)>,
}

const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_INTERP: u32 = 3;
const PT_GNU_STACK: u32 = 0x6474_e551;
const PT_GNU_RELRO: u32 = 0x6474_e552;
const PF_X: u32 = 1;
const PF_W: u32 = 2;
const PF_R: u32 = 4;
const PAGE16: u64 = 16384;

impl Parsed {
    fn loads(&self) -> impl Iterator<Item = &Phdr> {
        self.ph.iter().filter(|p| p.ty == PT_LOAD)
    }
    fn one(&self, ty: u32) -> Phdr {
        let v: Vec<_> = self.ph.iter().filter(|p| p.ty == ty).collect();
        assert_eq!(v.len(), 1, "exactly one program header of type {ty:#x}");
        *v[0]
    }
    fn dt(&self, tag: u64) -> Option<u64> {
        self.dynamic.iter().find(|d| d.0 == tag).map(|d| d.1)
    }
    /// The load segment holding `[addr, addr + len)` in memory.
    fn seg_of(&self, addr: u64, len: u64) -> Option<Phdr> {
        self.loads()
            .find(|p| addr >= p.vaddr && addr + len <= p.vaddr + p.memsz)
            .copied()
    }
    /// File offset of a mapped address that has file bytes.
    fn file_off(&self, addr: u64, len: u64) -> u64 {
        let p = self
            .loads()
            .find(|p| addr >= p.vaddr && addr + len <= p.vaddr + p.filesz)
            .unwrap_or_else(|| panic!("{addr:#x}+{len} has no file bytes"));
        p.off + (addr - p.vaddr)
    }
    fn section(&self, name: &str) -> Option<&Shdr> {
        self.sh.iter().find(|s| s.name == name)
    }
}

fn parse(f: &[u8]) -> Parsed {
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
fn check_so(f: &[u8], exports: &[&str], needed: &[&str]) -> Parsed {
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

// ---------------------------------------------------------------------------
// A tiny assembler over `cg_a64::encode`, recording relocations.

enum Tgt {
    Label(&'static str),
    At(Loc),
    Import(usize),
}

#[derive(Default)]
struct Asm {
    text: Vec<u8>,
    labels: HashMap<&'static str, u64>,
    pending: Vec<(u64, RelocKind, Tgt)>,
}

impl Asm {
    fn label(&mut self, l: &'static str) {
        self.labels.insert(l, self.text.len() as u64);
    }
    fn i(&mut self, inst: Inst) {
        let w = encode(&inst).unwrap_or_else(|e| panic!("{inst:?}: {e}"));
        self.text.extend(w.to_le_bytes());
    }
    fn r(&mut self, inst: Inst, kind: RelocKind, t: Tgt) {
        self.pending.push((self.text.len() as u64, kind, t));
        self.i(inst);
    }
    fn finish(self) -> (Vec<u8>, Vec<Reloc>, HashMap<&'static str, u64>) {
        let relocs = self
            .pending
            .into_iter()
            .map(|(at, kind, t)| Reloc {
                at: Loc::text(at),
                kind,
                target: match t {
                    Tgt::Label(l) => Target::Local(Loc::text(self.labels[l])),
                    Tgt::At(l) => Target::Local(l),
                    Tgt::Import(i) => Target::Import(i),
                },
                addend: 0,
            })
            .collect();
        (self.text, relocs, self.labels)
    }
}

const X: Width = Width::X;

fn adrp(rd: Reg) -> Inst {
    Inst::Adrp { rd, offset: 0 }
}
fn add_imm(rd: Reg, rn: Reg, imm: u32) -> Inst {
    Inst::AddSubImm {
        op: AddSub::Add,
        s: false,
        w: X,
        rd,
        rn,
        imm,
    }
}
fn ldr(rt: Reg, rn: Reg, off: u32) -> Inst {
    Inst::Ldst {
        op: MemOp::Ldr64,
        rt,
        addr: Addr::Uimm { rn, off },
    }
}
fn str64(rt: Reg, rn: Reg, off: u32) -> Inst {
    Inst::Ldst {
        op: MemOp::Str64,
        rt,
        addr: Addr::Uimm { rn, off },
    }
}
fn push_frame(size: i32) -> Inst {
    Inst::Pair {
        op: PairOp::Stp64,
        mode: PairMode::PreIndex,
        rt1: Reg::FP,
        rt2: Reg::LR,
        rn: Reg::SP,
        offset: -size,
    }
}
fn pop_frame(size: i32) -> Inst {
    Inst::Pair {
        op: PairOp::Ldp64,
        mode: PairMode::PostIndex,
        rt1: Reg::FP,
        rt2: Reg::LR,
        rn: Reg::SP,
        offset: size,
    }
}

// Import indices.
const LOG_WRITE: usize = 0;
const ACTIVITY_FINISH: usize = 1;

const EXPORTS: [&str; 5] = [
    "onuri_add",
    "onuri_sum3",
    "JNI_OnLoad",
    "ANativeActivity_onCreate",
    "onuri_table",
];
const NEEDED: [&str; 2] = ["libandroid.so", "liblog.so"];
/// `.data` holds one u64 that `onuri_sum3` adds.
const DATA_BASE: u64 = 100;

/// The demo library:
/// - `onuri_add(a, b)`: a + b.
/// - `onuri_sum3(a, b, c)`: `onuri_add(a, b) + c + base` with `base` in
///   `.data`, keeping `c` in callee-saved X19 across the local call.
/// - `JNI_OnLoad(vm, reserved)`: `JNI_VERSION_1_6`.
/// - `ANativeActivity_onCreate(activity, state, size)`: stores `on_resume`
///   and `on_destroy` into `activity->callbacks` (A1).
/// - `on_resume(activity)`: increments a `.bss` counter, logs through
///   `__android_log_write` (PLT, JUMP_SLOT) with strings from `.rodata`,
///   returns the counter.
/// - `on_destroy(activity)`: calls `ANativeActivity_finish(activity)`
///   through the GOT (GLOB_DAT).
/// - `onuri_table`: `.data.rel.ro` pointers to `onuri_add` and
///   `JNI_OnLoad` (RELATIVE).
fn demo() -> SharedObject {
    let mut a = Asm::default();
    let rodata = b"onuri\0\0\0resumed\0".to_vec();
    const TAG: Loc = Loc::rodata(0);
    const MSG: Loc = Loc::rodata(8);
    const COUNTER: Loc = Loc::bss(0);
    const BASE: Loc = Loc::data(0);

    a.label("onuri_add");
    a.i(Inst::AddSubShifted {
        op: AddSub::Add,
        s: false,
        w: X,
        rd: Reg::X0,
        rn: Reg::X0,
        rm: Reg::X1,
        shift: cg_a64::Shift::Lsl,
        amount: 0,
    });
    a.i(alias::ret());

    a.label("onuri_sum3");
    a.i(push_frame(32));
    a.i(str64(Reg::X19, Reg::SP, 16));
    a.i(alias::mov(X, Reg::FP, Reg::SP));
    a.i(alias::mov(X, Reg::X19, Reg::X2));
    a.r(
        Inst::Bl { offset: 0 },
        RelocKind::Branch26,
        Tgt::Label("onuri_add"),
    );
    a.i(Inst::AddSubShifted {
        op: AddSub::Add,
        s: false,
        w: X,
        rd: Reg::X0,
        rn: Reg::X0,
        rm: Reg::X19,
        shift: cg_a64::Shift::Lsl,
        amount: 0,
    });
    a.r(adrp(Reg::X9), RelocKind::AdrpPage, Tgt::At(BASE));
    a.r(
        ldr(Reg::X10, Reg::X9, 0),
        RelocKind::LdstLo12,
        Tgt::At(BASE),
    );
    a.i(Inst::AddSubShifted {
        op: AddSub::Add,
        s: false,
        w: X,
        rd: Reg::X0,
        rn: Reg::X0,
        rm: Reg::X10,
        shift: cg_a64::Shift::Lsl,
        amount: 0,
    });
    a.i(Inst::Ldst {
        op: MemOp::Ldr64,
        rt: Reg::X19,
        addr: Addr::Uimm {
            rn: Reg::SP,
            off: 16,
        },
    });
    a.i(pop_frame(32));
    a.i(alias::ret());

    a.label("JNI_OnLoad");
    for inst in alias::mov_imm(Width::W, Reg::X0, 0x0001_0006).unwrap() {
        a.i(inst);
    }
    a.i(alias::ret());

    a.label("ANativeActivity_onCreate");
    a.i(ldr(Reg::X8, Reg::X0, 0)); // activity->callbacks
    a.r(adrp(Reg::X9), RelocKind::AdrpPage, Tgt::Label("on_resume"));
    a.r(
        add_imm(Reg::X9, Reg::X9, 0),
        RelocKind::AddLo12,
        Tgt::Label("on_resume"),
    );
    a.i(str64(Reg::X9, Reg::X8, 8)); // ->onResume
    a.r(adrp(Reg::X9), RelocKind::AdrpPage, Tgt::Label("on_destroy"));
    a.r(
        add_imm(Reg::X9, Reg::X9, 0),
        RelocKind::AddLo12,
        Tgt::Label("on_destroy"),
    );
    a.i(str64(Reg::X9, Reg::X8, 40)); // ->onDestroy
    a.i(alias::ret());

    a.label("on_resume");
    a.i(push_frame(16));
    a.i(alias::mov(X, Reg::FP, Reg::SP));
    a.r(adrp(Reg::X9), RelocKind::AdrpPage, Tgt::At(COUNTER));
    a.r(
        ldr(Reg::X10, Reg::X9, 0),
        RelocKind::LdstLo12,
        Tgt::At(COUNTER),
    );
    a.i(add_imm(Reg::X10, Reg::X10, 1));
    a.r(
        str64(Reg::X10, Reg::X9, 0),
        RelocKind::LdstLo12,
        Tgt::At(COUNTER),
    );
    a.i(Inst::MoveWide {
        op: MovOp::Movz,
        w: Width::W,
        rd: Reg::X0,
        imm: 4, // ANDROID_LOG_INFO
        shift: 0,
    });
    a.r(adrp(Reg::X1), RelocKind::AdrpPage, Tgt::At(TAG));
    a.r(
        add_imm(Reg::X1, Reg::X1, 0),
        RelocKind::AddLo12,
        Tgt::At(TAG),
    );
    a.r(adrp(Reg::X2), RelocKind::AdrpPage, Tgt::At(MSG));
    a.r(
        add_imm(Reg::X2, Reg::X2, 0),
        RelocKind::AddLo12,
        Tgt::At(MSG),
    );
    a.r(
        Inst::Bl { offset: 0 },
        RelocKind::Branch26,
        Tgt::Import(LOG_WRITE),
    );
    a.r(adrp(Reg::X9), RelocKind::AdrpPage, Tgt::At(COUNTER));
    a.r(
        ldr(Reg::X0, Reg::X9, 0),
        RelocKind::LdstLo12,
        Tgt::At(COUNTER),
    );
    a.i(pop_frame(16));
    a.i(alias::ret());

    a.label("on_destroy");
    a.i(push_frame(16));
    a.i(alias::mov(X, Reg::FP, Reg::SP));
    a.r(
        adrp(Reg::X16),
        RelocKind::GotPage,
        Tgt::Import(ACTIVITY_FINISH),
    );
    a.r(
        ldr(Reg::X16, Reg::X16, 0),
        RelocKind::GotLo12,
        Tgt::Import(ACTIVITY_FINISH),
    );
    a.i(Inst::Blr { rn: Reg::X16 });
    a.i(pop_frame(16));
    a.i(alias::ret());

    let (text, mut relocs, labels) = a.finish();
    let text_len = text.len() as u64;
    let size_of = |name: &str| {
        let start = labels[name];
        labels
            .values()
            .filter(|&&v| v > start)
            .min()
            .copied()
            .unwrap_or(text_len)
            - start
    };
    let func = |name: &'static str| Export {
        name: name.into(),
        at: Loc::text(labels[name]),
        kind: SymKind::Func,
        size: size_of(name),
    };
    for (slot, f) in ["onuri_add", "JNI_OnLoad"].iter().enumerate() {
        relocs.push(Reloc {
            at: Loc::relro(8 * slot as u64),
            kind: RelocKind::Abs64,
            target: Target::Local(Loc::text(labels[f])),
            addend: 0,
        });
    }
    SharedObject {
        soname: "libonuri_demo.so".into(),
        needed: NEEDED.iter().map(|s| s.to_string()).collect(),
        text,
        rodata,
        relro: vec![0; 16],
        data: DATA_BASE.to_le_bytes().to_vec(),
        bss: 16,
        exports: vec![
            func("onuri_add"),
            func("onuri_sum3"),
            func("JNI_OnLoad"),
            func("ANativeActivity_onCreate"),
            Export {
                name: "onuri_table".into(),
                at: Loc::relro(0),
                kind: SymKind::Object,
                size: 16,
            },
        ],
        imports: vec![
            Import {
                name: "__android_log_write".into(),
                kind: SymKind::Func,
            },
            Import {
                name: "ANativeActivity_finish".into(),
                kind: SymKind::Func,
            },
        ],
        relocs,
    }
}

// ---------------------------------------------------------------------------
// The simulated host process.

const LIB_BASE: u64 = 0x4000_0000;
const HOST_FNS: u64 = 0x6000_0000;
const HOST_DATA: u64 = 0x5000_0000;

/// Stub `liblog` and `libandroid`, recording their calls.
#[derive(Default)]
struct Host {
    log: Vec<(u64, String, String)>,
    finished: Vec<u64>,
}

fn guest_str(m: &Machine, mut at: u64) -> String {
    let mut s = Vec::new();
    loop {
        let mut c = [0u8];
        m.mem.read(at, &mut c, a64_sim::mem::PROT_READ).unwrap();
        if c[0] == 0 {
            return String::from_utf8(s).unwrap();
        }
        s.push(c[0]);
        at += 1;
    }
}

fn guest_u64(m: &Machine, at: u64) -> u64 {
    let mut b = [0u8; 8];
    m.mem.read(at, &mut b, a64_sim::mem::PROT_READ).unwrap();
    u64::from_le_bytes(b)
}

fn process(image: &[u8], page: u64) -> (Machine, SharedLib, a64_sim::HostFns) {
    let mut m = Machine::new(Config::default());
    m.setup_stack(&[b"host"], &[], None).unwrap();
    let fns = m.map_host_fns(HOST_FNS, 2).unwrap();
    let mut resolve = |name: &str| match name {
        "__android_log_write" => Some(fns.addr(LOG_WRITE)),
        "ANativeActivity_finish" => Some(fns.addr(ACTIVITY_FINISH)),
        _ => None,
    };
    let lib = m.load_so(image, LIB_BASE, page, &mut resolve).unwrap();
    (m, lib, fns)
}

fn handler(host: &mut Host) -> impl FnMut(&mut Machine, usize) -> Result<(), String> + '_ {
    move |m, i| {
        match i {
            LOG_WRITE => {
                let entry = (m.x[0], guest_str(m, m.x[1]), guest_str(m, m.x[2]));
                host.log.push(entry);
                m.x[0] = 1;
            }
            ACTIVITY_FINISH => host.finished.push(m.x[0]),
            _ => return Err(format!("no host function {i}")),
        }
        // Clobber the caller-saved registers, as a real callee may.
        for (r, x) in m.x.iter_mut().enumerate().take(19).skip(1) {
            *x = 0xdead_0000 + r as u64;
        }
        Ok(())
    }
}

#[test]
fn demo_library_has_the_1d_form() {
    let f = write_so(&demo()).unwrap();
    if let Some(dir) = std::env::var_os("ONURI_SO_DUMP") {
        std::fs::write(std::path::Path::new(&dir).join("libonuri_demo.so"), &f).unwrap();
    }
    assert!(f.len() <= 16 * 1024, "{} bytes", f.len());
    let p = check_so(&f, &EXPORTS, &NEEDED);
    // One relocation of each kind the demo needs.
    let kinds: Vec<u32> = p.relocs.iter().map(|r| r.1).collect();
    assert_eq!(
        kinds,
        [
            R_AARCH64_RELATIVE,
            R_AARCH64_RELATIVE,
            R_AARCH64_GLOB_DAT,
            R_AARCH64_JUMP_SLOT
        ]
    );
    assert_eq!(p.dt(DT_RELACOUNT), Some(2));
    // Four loads: R, R+X, R+W (RELRO), R+W.
    let flags: Vec<u32> = p.loads().map(|l| l.flags).collect();
    assert_eq!(flags, [PF_R, PF_R | PF_X, PF_R | PF_W, PF_R | PF_W]);
}

#[test]
fn smallest_library_has_the_1d_form() {
    // One exported function and nothing else: three loads, no relocations.
    let mut a = Asm::default();
    a.i(Inst::AddSubShifted {
        op: AddSub::Add,
        s: false,
        w: X,
        rd: Reg::X0,
        rn: Reg::X0,
        rm: Reg::X1,
        shift: cg_a64::Shift::Lsl,
        amount: 0,
    });
    a.i(alias::ret());
    let so = SharedObject {
        soname: "libonuri_add.so".into(),
        text: a.finish().0,
        exports: vec![Export {
            name: "onuri_add".into(),
            at: Loc::text(0),
            kind: SymKind::Func,
            size: 8,
        }],
        ..Default::default()
    };
    let f = write_so(&so).unwrap();
    let p = check_so(&f, &["onuri_add"], &[]);
    assert_eq!(p.loads().count(), 3);
    assert!(p.relocs.is_empty());
    assert!(f.len() < 2048, "{} bytes", f.len());

    for page in [4096, 16384] {
        let mut m = Machine::new(Config::default());
        m.setup_stack(&[b"host"], &[], None).unwrap();
        let fns = m.map_host_fns(HOST_FNS, 0).unwrap();
        let lib = m.load_so(&f, LIB_BASE, page, &mut |_| None).unwrap();
        let add = lib.export("onuri_add").unwrap();
        let mut none = |_: &mut Machine, _| Err("no host functions".to_string());
        assert_eq!(m.call(&fns, add, &[40, 2], 100, &mut none), Ok(42));
        assert_eq!(m.call(&fns, add, &[u64::MAX, 1], 100, &mut none), Ok(0));
    }
}

#[test]
fn demo_library_runs_in_the_simulated_host() {
    let f = write_so(&demo()).unwrap();
    for page in [4096, 16384] {
        let (mut m, lib, fns) = process(&f, page);
        assert_eq!(lib.soname.as_deref(), Some("libonuri_demo.so"));
        assert_eq!(lib.needed, NEEDED);
        assert_eq!(
            lib.exports
                .keys()
                .map(String::as_str)
                .collect::<BTreeSet<_>>(),
            EXPORTS.iter().copied().collect()
        );
        assert_eq!(lib.reloc_counts, (2, 1, 1, 0));
        assert_eq!(
            lib.imports,
            BTreeMap::from([
                (
                    "ANativeActivity_finish".to_string(),
                    fns.addr(ACTIVITY_FINISH)
                ),
                ("__android_log_write".to_string(), fns.addr(LOG_WRITE)),
            ])
        );
        let mut host = Host::default();
        let mut h = handler(&mut host);
        let e = |n: &str| lib.export(n).unwrap();

        assert_eq!(m.call(&fns, e("onuri_add"), &[40, 2], 100, &mut h), Ok(42));
        // X19 is callee-saved: `call` checks it is preserved.
        m.x[19] = 0x1919;
        assert_eq!(
            m.call(&fns, e("onuri_sum3"), &[1, 2, 3], 100, &mut h),
            Ok(6 + DATA_BASE)
        );
        assert_eq!(m.x[19], 0x1919);
        assert_eq!(
            m.call(&fns, e("JNI_OnLoad"), &[0, 0], 100, &mut h),
            Ok(0x0001_0006)
        );

        // The RELRO table holds the relocated addresses and is read-only.
        let table = e("onuri_table");
        assert_eq!(guest_u64(&m, table), e("onuri_add"));
        assert_eq!(guest_u64(&m, table + 8), e("JNI_OnLoad"));
        assert!(m.mem.write(table, &[0; 8], false).is_err(), "RELRO");
        let via_table = guest_u64(&m, table);
        assert_eq!(m.call(&fns, via_table, &[5, 6], 100, &mut h), Ok(11));

        // NativeActivity: the host owns ANativeActivity and its callback
        // table; onCreate fills the table; the host drives the callbacks.
        assert!(m.mem.map(
            HOST_DATA,
            4096,
            a64_sim::mem::PROT_READ | a64_sim::mem::PROT_WRITE
        ));
        let activity = HOST_DATA;
        let callbacks = HOST_DATA + 0x100;
        m.mem
            .write(activity, &callbacks.to_le_bytes(), false)
            .unwrap();
        assert_eq!(
            m.call(
                &fns,
                e("ANativeActivity_onCreate"),
                &[activity, 0, 0],
                100,
                &mut h
            )
            .map(|_| ()),
            Ok(())
        );
        let on_resume = guest_u64(&m, callbacks + 8);
        let on_destroy = guest_u64(&m, callbacks + 40);
        let text = lib.segments[1];
        for cb in [on_resume, on_destroy] {
            assert!(cb >= text.0 && cb < text.1, "callback {cb:#x} in .text");
        }
        assert_eq!(m.call(&fns, on_resume, &[activity], 100, &mut h), Ok(1));
        assert_eq!(m.call(&fns, on_resume, &[activity], 100, &mut h), Ok(2));
        m.call(&fns, on_destroy, &[activity], 100, &mut h).unwrap();
        drop(h);
        assert_eq!(
            host.log,
            vec![
                (4, "onuri".to_string(), "resumed".to_string()),
                (4, "onuri".to_string(), "resumed".to_string()),
            ]
        );
        assert_eq!(host.finished, vec![activity]);
    }
}

#[test]
fn loader_rejects_what_1d_forbids() {
    let f = write_so(&demo()).unwrap();
    let p = parse(&f);
    let mut resolve = |_: &str| Some(HOST_FNS);
    let load = |img: &[u8], page: u64, r: &mut dyn FnMut(&str) -> Option<u64>| {
        let mut m = Machine::new(Config::default());
        m.load_so(img, LIB_BASE, page, r)
    };
    assert!(load(&f, 16384, &mut resolve).is_ok());

    // An unresolved import fails the load (RTLD_NOW).
    let e = load(&f, 4096, &mut |n: &str| {
        (n != "__android_log_write").then_some(HOST_FNS)
    })
    .unwrap_err();
    assert!(e.contains("undefined symbol __android_log_write"), "{e}");

    // A relocation pointing into .text is a text relocation.
    let text = p.section(".text").unwrap().addr;
    let rela = p.file_off(p.dt(DT_RELA).unwrap(), 24) as usize;
    let mut bad = f.clone();
    bad[rela..rela + 8].copy_from_slice(&text.to_le_bytes());
    let e = load(&bad, 16384, &mut resolve).unwrap_err();
    assert!(e.contains("text relocation"), "{e}");

    // Startup work: turn DT_FLAGS_1 into DT_INIT.
    let dynamic = p.one(PT_DYNAMIC).off as usize;
    let k = p.dynamic.iter().position(|d| d.0 == DT_FLAGS_1).unwrap();
    let mut bad = f.clone();
    bad[dynamic + 16 * k..dynamic + 16 * k + 8].copy_from_slice(&12u64.to_le_bytes());
    let e = load(&bad, 16384, &mut resolve).unwrap_err();
    assert!(e.contains("DT_INIT"), "{e}");

    // A segment aligned for 4 KiB pages only does not load on 16 KiB.
    let mut bad = f.clone();
    let ph1 = 64 + 56 + 48; // second PT_LOAD's p_align
    bad[ph1..ph1 + 8].copy_from_slice(&4096u64.to_le_bytes());
    let e = load(&bad, 16384, &mut resolve).unwrap_err();
    assert!(e.contains("p_align"), "{e}");
}

#[test]
fn call_checks_callee_saved_registers() {
    // A function that clobbers X19 without saving it.
    let mut a = Asm::default();
    a.i(alias::mov(X, Reg::X19, Reg::X0));
    a.i(alias::ret());
    let so = SharedObject {
        soname: "libbad.so".into(),
        text: a.finish().0,
        exports: vec![Export {
            name: "bad".into(),
            at: Loc::text(0),
            kind: SymKind::Func,
            size: 8,
        }],
        ..Default::default()
    };
    let f = write_so(&so).unwrap();
    let mut m = Machine::new(Config::default());
    m.setup_stack(&[b"host"], &[], None).unwrap();
    let fns = m.map_host_fns(HOST_FNS, 0).unwrap();
    let lib = m.load_so(&f, LIB_BASE, 16384, &mut |_| None).unwrap();
    let r = m.call(&fns, lib.export("bad").unwrap(), &[7], 100, &mut |_, _| {
        Ok(())
    });
    assert!(
        matches!(r, Err(CallError::Abi(ref e)) if e.contains("x19")),
        "{r:?}"
    );
}
