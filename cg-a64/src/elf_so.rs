//! The shared-library writer: an ELF64 AArch64 `ET_DYN` for the Android NDK
//! (RFC-0010 §3.3, ADR-0010 criterion 1d).
//!
//! The interface is narrow on purpose, so lowering and this writer can
//! change apart: [`SharedObject`] holds the code bytes, read-only, relro,
//! writable and zero-filled data, the exported and imported symbols, the
//! needed libraries and the relocations. [`write_so`] lays it out and
//! returns the file. No external linker is used (CONSTITUTION 2.1, 2.5).
//!
//! # Layout
//!
//! | Segment | Flags | Contents |
//! |---|---|---|
//! | `PT_LOAD` 1 | R | ELF and program headers, `.dynsym`, `.dynstr`, `.hash`, `.rela.dyn`, `.rela.plt`, `.rodata` |
//! | `PT_LOAD` 2 | R+X | `.text`, `.plt` |
//! | `PT_LOAD` 3 | R+W, all `PT_GNU_RELRO` | `.dynamic`, `.got`, `.got.plt`, `.data.rel.ro` |
//! | `PT_LOAD` 4 | R+W (only if there is data) | `.data`, `.bss` |
//!
//! plus `PT_DYNAMIC`, `PT_GNU_RELRO` and `PT_GNU_STACK` (R+W: the stack is
//! not executable). After the segments come `.shstrtab` and the section
//! headers, which are not loaded.
//!
//! - **16 KiB pages, no file padding.** Every `PT_LOAD` has `p_align` =
//!   16 KiB and `p_offset ≡ p_vaddr (mod 16 KiB)`. File offsets are packed
//!   (only 16-byte alignment between sections); the virtual addresses
//!   jump to the next 16 KiB boundary at each segment, keeping the file's
//!   in-page offset. So no two segments share a 16 KiB page in memory
//!   (they never need two permissions on one page, on 4 KiB or 16 KiB
//!   kernels), and the file stays small. As with any unpadded layout, a
//!   page-granular `mmap` of one segment also maps the neighbouring file
//!   bytes of the next and previous segments with that segment's
//!   permissions; they are headers, tables and data, which is the trade
//!   lld makes by default too.
//! - **RELRO in its own segment.** Bionic rounds the end of `PT_GNU_RELRO`
//!   *up* to a page before `mprotect` (glibc rounds it down). Putting
//!   writable `.data` in a separate segment that starts on a new 16 KiB
//!   page keeps it writable under either rule.
//! - **Section headers are emitted.** Bionic (`ElfReader::ReadSectionHeaders`
//!   and `ReadDynamicSection`) refuses a library without section headers,
//!   without a `SHT_DYNAMIC` header matching `PT_DYNAMIC` whose `sh_link`
//!   is a `SHT_STRTAB`, or (target SDK ≥ 26) with `e_shstrndx` = 0.
//!
//! # Symbols and the hash table
//!
//! `.dynsym` holds the null symbol, the imports (undefined) and the
//! exports, and nothing else: no section symbols, no `_DYNAMIC`. So the
//! defined dynamic symbols are exactly the `#[export]` symbols (1d).
//!
//! The lookup table is `DT_HASH`, not `DT_GNU_HASH`. Android's linker reads
//! `DT_GNU_HASH` only from API 23; arm64 apps can target API 21, and the
//! NDK emits `DT_HASH` (`--hash-style=both`) below 23 for that reason.
//! glibc, which the arm64 CI test host loads through, reads both. The GNU
//! table's advantages (a Bloom filter, sorted chains) pay off for libraries
//! with thousands of exports that many lookups miss; an Onuri `.so` has a
//! handful and is looked up by `dlsym` a few times at load. `DT_HASH` is
//! also simpler to write and to check (its `nchain` is the symbol count,
//! which loaders read).
//!
//! # Relocations
//!
//! Code is position-independent only; nothing in a non-writable segment
//! is ever relocated at load, so there is no `DT_TEXTREL` (Android rejects
//! text relocations from API 23).
//! - Code reaches its own data with `ADRP` + `ADD`/`LDR`/`STR` (`:lo12:`)
//!   and its own functions with `BL`/`B`: [`RelocKind::AdrpPage`],
//!   [`RelocKind::AddLo12`], [`RelocKind::LdstLo12`],
//!   [`RelocKind::Branch26`]. The writer resolves these when it lays out
//!   the file; none reaches the loader.
//! - Imported data and imported function addresses go through the GOT:
//!   `ADRP xN, :got:sym` + `LDR xN, [xN, :got_lo12:sym]`
//!   ([`RelocKind::GotPage`], [`RelocKind::GotLo12`]); the loader fills the
//!   slot with `R_AARCH64_GLOB_DAT`.
//! - A direct `BL` to an import goes to a 16-byte PLT stub (`ADRP x16;
//!   LDR x17; ADD x16; BR x17`) that jumps through a `.got.plt` slot filled
//!   with `R_AARCH64_JUMP_SLOT`.
//! - A pointer in `.data.rel.ro` or `.data` to a local address
//!   ([`RelocKind::Abs64`]) becomes `R_AARCH64_RELATIVE`. They come first
//!   in `.rela.dyn`, counted by `DT_RELACOUNT`.
//!
//! **Binding is always immediate** (`DT_FLAGS` = `DF_BIND_NOW`,
//! `DT_FLAGS_1` = `DF_1_NOW`). Bionic never binds lazily anyway; glibc
//! would, without the flag, and there is no lazy-binding `PLT0`. The three
//! reserved `.got.plt` words of the psABI are kept (24 bytes), so a loader
//! that writes them anyway corrupts nothing.
//!
//! **The library is never unmapped** (`DT_FLAGS_1` also has
//! `DF_1_NODELETE`, RFC-0011 section 4.5, pass 6 B6-1). Onuri hands C code
//! pointers into its `.text` (a NativeActivity callback table, a looper
//! callback) and a JVM may `dlclose` a library whose `JNI_OnLoad` failed
//! or whose class loader was collected while such a pointer, or a thread
//! inside one of its functions, is still live. With the flag, `dlclose`
//! never unmaps it (glibc; bionic from API level 23).
//!
//! # No startup work (A6)
//!
//! The writer never emits `DT_INIT`, `DT_INIT_ARRAY`, `DT_PREINIT_ARRAY`,
//! `DT_FINI` or `DT_FINI_ARRAY`: [`SharedObject`] has no way to ask for
//! them. When a runtime feature needs initialization, that is a new field
//! here and a conscious change to criterion 1d's check.
//!
//! # What only an arm64 machine checks (ADR-0010 decision 7)
//!
//! The tests of this crate parse and validate every structural property
//! with their own ELF reader, and run the library in `a64-sim` through its
//! minimal dynamic loader. Left for the `a64-native` CI job:
//! - loading by the real glibc loader: the native test host of 1b
//!   (`tests/android_native.rs`, ADR-0026) has the system's `ld.so` map L1
//!   and L2, bind their imports to stub libraries this writer also wrote,
//!   and bind `ANativeActivity_onCreate` for the host; `JNI_OnLoad` (1c);
//! - `System.loadLibrary` by a real arm64 JVM, which also runs
//!   `JNI_OnLoad` (1c);
//! - a run on a kernel with 16 KiB pages, if the runner has one (GitHub's
//!   arm64 runners use 4 KiB; the 16 KiB property is otherwise checked
//!   structurally only);
//! - bionic itself (`android_dlopen_ext` on a device or emulator) is not in
//!   stage 2 (ADR-0010 decision 8); the bionic-specific rules above are
//!   followed from its source and checked structurally.

use crate::{AddSub, Addr, Inst, MemOp, Reg, Width, encode};
use std::collections::{HashMap, HashSet};
use std::fmt;

/// The load-segment alignment: Android's 16 KiB page size, which also
/// serves 4 KiB kernels.
pub const SEG_ALIGN: u64 = 0x4000;

// Dynamic tags.
pub const DT_NULL: u64 = 0;
pub const DT_NEEDED: u64 = 1;
pub const DT_PLTRELSZ: u64 = 2;
pub const DT_PLTGOT: u64 = 3;
pub const DT_HASH: u64 = 4;
pub const DT_STRTAB: u64 = 5;
pub const DT_SYMTAB: u64 = 6;
pub const DT_RELA: u64 = 7;
pub const DT_RELASZ: u64 = 8;
pub const DT_RELAENT: u64 = 9;
pub const DT_STRSZ: u64 = 10;
pub const DT_SYMENT: u64 = 11;
pub const DT_SONAME: u64 = 14;
pub const DT_PLTREL: u64 = 20;
pub const DT_JMPREL: u64 = 23;
pub const DT_FLAGS: u64 = 30;
pub const DT_RELACOUNT: u64 = 0x6fff_fff9;
pub const DT_FLAGS_1: u64 = 0x6fff_fffb;
pub const DF_BIND_NOW: u64 = 0x8;
pub const DF_1_NOW: u64 = 0x1;
/// `dlclose` never unmaps the object (RFC-0011 section 4.5, pass 6 B6-1).
pub const DF_1_NODELETE: u64 = 0x8;

// AArch64 dynamic relocation types.
pub const R_AARCH64_GLOB_DAT: u32 = 1025;
pub const R_AARCH64_JUMP_SLOT: u32 = 1026;
pub const R_AARCH64_RELATIVE: u32 = 1027;

const EHDR: u64 = 64;
const PHDR: u64 = 56;
const SHDR: u64 = 64;
const SYM: u64 = 24;
const RELA: u64 = 24;
const PLT_STUB: u64 = 16;
/// Reserved words at the start of `.got.plt` (psABI).
const GOTPLT_RESERVED: u64 = 3;

/// A section of the library that the caller fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    /// Code: read and execute.
    Text,
    /// Read-only data.
    Rodata,
    /// Data written only by load-time relocations, then read-only
    /// (`.data.rel.ro`): tables of pointers, such as a static callback
    /// table.
    RelRo,
    /// Writable initialized data.
    Data,
    /// Writable data that starts as zeros; it takes no file space.
    Bss,
}

/// An offset in one of the caller's sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Loc {
    pub section: Section,
    pub offset: u64,
}

impl Loc {
    pub const fn text(offset: u64) -> Loc {
        Loc {
            section: Section::Text,
            offset,
        }
    }
    pub const fn rodata(offset: u64) -> Loc {
        Loc {
            section: Section::Rodata,
            offset,
        }
    }
    pub const fn relro(offset: u64) -> Loc {
        Loc {
            section: Section::RelRo,
            offset,
        }
    }
    pub const fn data(offset: u64) -> Loc {
        Loc {
            section: Section::Data,
            offset,
        }
    }
    pub const fn bss(offset: u64) -> Loc {
        Loc {
            section: Section::Bss,
            offset,
        }
    }
}

/// What a symbol names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymKind {
    Func,
    Object,
}

/// A defined symbol in `.dynsym`, under its unmangled name (RFC-0008 §9.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Export {
    pub name: String,
    pub at: Loc,
    pub kind: SymKind,
    /// `st_size`: the function's or object's size in bytes.
    pub size: u64,
}

/// An undefined symbol that the loader resolves in the `needed` libraries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import {
    pub name: String,
    pub kind: SymKind,
}

/// What a relocation refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Local(Loc),
    /// An index into [`SharedObject::imports`].
    Import(usize),
}

/// A place in the caller's bytes to patch. The code kinds patch an
/// instruction already in `text` (its immediate field must be zero) and
/// check its opcode; the names follow the AArch64 ELF psABI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelocKind {
    /// `ADRP` to the 4 KiB page of a local target
    /// (`R_AARCH64_ADR_PREL_PG_HI21`).
    AdrpPage,
    /// `ADD xd, xn, #:lo12:target` (`R_AARCH64_ADD_ABS_LO12_NC`).
    AddLo12,
    /// The unsigned-offset field of an integer `LDR`/`STR`, scaled by its
    /// access size (`R_AARCH64_LDST{8,16,32,64}_ABS_LO12_NC`). The target
    /// must be aligned to the access size.
    LdstLo12,
    /// `ADRP` to the page of an import's GOT slot
    /// (`R_AARCH64_ADR_GOT_PAGE`).
    GotPage,
    /// `LDR xt, [xn, #:got_lo12:sym]` (`R_AARCH64_LD64_GOT_LO12_NC`).
    GotLo12,
    /// `BL` or `B` (`R_AARCH64_CALL26`/`JUMP26`): to a local function in
    /// `.text`, or to an import through its PLT stub.
    Branch26,
    /// A 64-bit pointer in `.data.rel.ro` or `.data` to a local address:
    /// `R_AARCH64_RELATIVE` at load. A pointer to an import in data
    /// (`R_AARCH64_ABS64` against a symbol) is not supported yet: it is
    /// rejected; load the address through the GOT in code instead.
    Abs64,
}

/// One relocation: patch `at` with the address of `target` + `addend`.
/// A local target is an offset in a non-empty section, up to one past its
/// end. The addend must be 0 when the target is an import.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reloc {
    pub at: Loc,
    pub kind: RelocKind,
    pub target: Target,
    pub addend: i64,
}

/// Everything the writer needs. Section contents are placed with 16-byte
/// alignment; offsets in [`Loc`] are relative to each section's start.
#[derive(Clone, Debug, Default)]
pub struct SharedObject {
    /// `DT_SONAME`, for example `libonuri_l1.so`.
    pub soname: String,
    /// `DT_NEEDED`, in order (for example `libandroid.so`, `liblog.so`).
    pub needed: Vec<String>,
    pub text: Vec<u8>,
    pub rodata: Vec<u8>,
    pub relro: Vec<u8>,
    pub data: Vec<u8>,
    /// Size of `.bss` in bytes.
    pub bss: u64,
    pub exports: Vec<Export>,
    pub imports: Vec<Import>,
    pub relocs: Vec<Reloc>,
}

/// Why the library cannot be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoError(pub String);

impl fmt::Display for SoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "shared library: {}", self.0)
    }
}

impl std::error::Error for SoError {}

fn err<T>(msg: impl Into<String>) -> Result<T, SoError> {
    Err(SoError(msg.into()))
}

fn align(n: u64, a: u64) -> u64 {
    n.div_ceil(a) * a
}

/// The SysV ELF hash of `DT_HASH`.
pub fn elf_hash(name: &[u8]) -> u32 {
    let mut h: u32 = 0;
    for &c in name {
        h = (h << 4).wrapping_add(c as u32);
        let g = h & 0xf000_0000;
        if g != 0 {
            h ^= g >> 24;
        }
        h &= !g;
    }
    h
}

fn check_name(what: &str, name: &str) -> Result<(), SoError> {
    if name.is_empty() || name.contains('\0') {
        return err(format!("{what} name {name:?} is empty or contains NUL"));
    }
    Ok(())
}

/// String table builder: one copy of each string.
struct StrTab {
    bytes: Vec<u8>,
    seen: HashMap<String, u32>,
}

impl StrTab {
    fn new() -> Self {
        StrTab {
            bytes: vec![0],
            seen: HashMap::new(),
        }
    }
    fn add(&mut self, s: &str) -> u32 {
        if let Some(&o) = self.seen.get(s) {
            return o;
        }
        let o = self.bytes.len() as u32;
        self.bytes.extend_from_slice(s.as_bytes());
        self.bytes.push(0);
        self.seen.insert(s.to_string(), o);
        o
    }
}

fn put(f: &mut [u8], at: u64, bytes: &[u8]) {
    f[at as usize..at as usize + bytes.len()].copy_from_slice(bytes);
}

fn put_u64s(f: &mut [u8], at: u64, words: &[u64]) {
    for (i, w) in words.iter().enumerate() {
        put(f, at + 8 * i as u64, &w.to_le_bytes());
    }
}

/// A section of the output: name, type, flags, file offset, address, size,
/// link, info, alignment, entry size.
struct Shdr {
    name: &'static str,
    ty: u32,
    flags: u64,
    off: u64,
    addr: u64,
    size: u64,
    link: u32,
    info: u32,
    align: u64,
    entsize: u64,
}

const SHT_PROGBITS: u32 = 1;
const SHT_STRTAB: u32 = 3;
const SHT_RELA: u32 = 4;
const SHT_HASH: u32 = 5;
const SHT_DYNAMIC: u32 = 6;
const SHT_NOBITS: u32 = 8;
const SHT_DYNSYM: u32 = 11;
const SHF_WRITE: u64 = 1;
const SHF_ALLOC: u64 = 2;
const SHF_EXECINSTR: u64 = 4;
const SHF_INFO_LINK: u64 = 0x40;

/// Lays out and writes the library. Errors name the symbol, relocation or
/// section at fault.
pub fn write_so(so: &SharedObject) -> Result<Vec<u8>, SoError> {
    check_name("soname", &so.soname)?;
    if so.text.is_empty() {
        return err("empty .text");
    }
    let mut names = HashSet::new();
    for (i, n) in so.needed.iter().enumerate() {
        check_name("needed library", n)?;
        if so.needed[..i].contains(n) {
            return err(format!("needed library {n} listed twice"));
        }
    }
    for s in so
        .imports
        .iter()
        .map(|i| &i.name)
        .chain(so.exports.iter().map(|e| &e.name))
    {
        check_name("symbol", s)?;
        if !names.insert(s.clone()) {
            return err(format!(
                "symbol {s} is declared twice (as export or import)"
            ));
        }
    }
    let sec_len = |s: Section| -> u64 {
        match s {
            Section::Text => so.text.len() as u64,
            Section::Rodata => so.rodata.len() as u64,
            Section::RelRo => so.relro.len() as u64,
            Section::Data => so.data.len() as u64,
            Section::Bss => so.bss,
        }
    };
    // A local target may be one past the end of its section (an end
    // label), but the section must not be empty: an empty section has no
    // header and no place of its own in the layout.
    let check_loc = |l: Loc, what: &str| -> Result<(), SoError> {
        if sec_len(l.section) == 0 {
            return err(format!("{what}: {:?} is empty", l.section));
        }
        if l.offset > sec_len(l.section) {
            return err(format!(
                "{what}: offset {:#x} is past the end of {:?} ({:#x} bytes)",
                l.offset,
                l.section,
                sec_len(l.section)
            ));
        }
        Ok(())
    };
    for e in &so.exports {
        let len = sec_len(e.at.section);
        if e.at.offset >= len || e.size > len - e.at.offset {
            return err(format!(
                "export {}: {:#x}+{:#x} does not fit in {:?} ({len:#x} bytes)",
                e.name, e.at.offset, e.size, e.at.section
            ));
        }
        match (e.kind, e.at.section) {
            (SymKind::Func, Section::Text) => {}
            (SymKind::Func, s) => {
                return err(format!(
                    "export {}: a function must be in Text, not {s:?}",
                    e.name
                ));
            }
            (SymKind::Object, Section::Text) => {
                return err(format!("export {}: an object cannot be in Text", e.name));
            }
            _ => {}
        }
    }

    // GOT and PLT slots, one per import that needs one, in import order.
    let mut got_index: HashMap<usize, u64> = HashMap::new();
    let mut plt_index: HashMap<usize, u64> = HashMap::new();
    let mut needs_got = vec![false; so.imports.len()];
    let mut needs_plt = vec![false; so.imports.len()];
    for (n, r) in so.relocs.iter().enumerate() {
        let what = format!("relocation {n} ({:?})", r.kind);
        let code = !matches!(r.kind, RelocKind::Abs64);
        if code {
            if r.at.section != Section::Text {
                return err(format!("{what}: a code relocation must patch Text"));
            }
            if r.at.offset % 4 != 0 || r.at.offset + 4 > so.text.len() as u64 {
                return err(format!(
                    "{what}: text offset {:#x} is not an instruction",
                    r.at.offset
                ));
            }
        } else {
            match r.at.section {
                Section::RelRo | Section::Data => {}
                s => {
                    return err(format!(
                        "{what}: a pointer in {s:?} would need a text relocation; \
                         put it in RelRo or Data"
                    ));
                }
            }
            if r.at.offset % 8 != 0 || r.at.offset + 8 > sec_len(r.at.section) {
                return err(format!(
                    "{what}: offset {:#x} is not an aligned 8-byte slot",
                    r.at.offset
                ));
            }
        }
        match (r.kind, r.target) {
            (_, Target::Import(i)) if i >= so.imports.len() => {
                return err(format!("{what}: import index {i} out of range"));
            }
            (_, Target::Import(i)) if r.addend != 0 => {
                return err(format!(
                    "{what}: addend {} on import {}: a GOT slot or PLT stub has no \
                     offset; load the address and add it in code",
                    r.addend, so.imports[i].name
                ));
            }
            (RelocKind::Branch26, Target::Import(i)) if so.imports[i].kind == SymKind::Object => {
                return err(format!(
                    "{what}: import {} is an object, not a function",
                    so.imports[i].name
                ));
            }
            (RelocKind::GotPage | RelocKind::GotLo12, Target::Import(i)) => needs_got[i] = true,
            (RelocKind::Branch26, Target::Import(i)) => needs_plt[i] = true,
            (RelocKind::GotPage | RelocKind::GotLo12, Target::Local(_)) => {
                return err(format!(
                    "{what}: GOT relocations are for imports; use AdrpPage/AddLo12 locally"
                ));
            }
            (_, Target::Import(i)) => {
                return err(format!(
                    "{what}: import {} must be reached through the GOT \
                     (GotPage + GotLo12) or a call (Branch26)",
                    so.imports[i].name
                ));
            }
            (RelocKind::Branch26, Target::Local(l)) if l.section != Section::Text => {
                return err(format!("{what}: a branch target must be in Text"));
            }
            (_, Target::Local(l)) => check_loc(l, &what)?,
        }
    }
    for i in 0..so.imports.len() {
        if needs_got[i] {
            got_index.insert(i, got_index.len() as u64);
        }
        if needs_plt[i] {
            plt_index.insert(i, plt_index.len() as u64);
        }
    }
    let n_got = got_index.len() as u64;
    let n_plt = plt_index.len() as u64;
    let n_relative = so
        .relocs
        .iter()
        .filter(|r| r.kind == RelocKind::Abs64)
        .count() as u64;

    // Symbols: null, imports, exports.
    let mut dynstr = StrTab::new();
    let needed_off: Vec<u32> = so.needed.iter().map(|n| dynstr.add(n)).collect();
    let soname_off = dynstr.add(&so.soname);
    let sym_names: Vec<&str> = so
        .imports
        .iter()
        .map(|i| i.name.as_str())
        .chain(so.exports.iter().map(|e| e.name.as_str()))
        .collect();
    let sym_str: Vec<u32> = sym_names.iter().map(|n| dynstr.add(n)).collect();
    let nsym = 1 + sym_names.len() as u64;
    let import_sym = |i: usize| 1 + i as u64;

    // DT_HASH.
    let nbucket = nsym as u32;
    let mut buckets = vec![0u32; nbucket as usize];
    let mut chains = vec![0u32; nsym as usize];
    for (i, n) in sym_names.iter().enumerate() {
        let idx = i as u32 + 1;
        let b = (elf_hash(n.as_bytes()) % nbucket) as usize;
        chains[idx as usize] = buckets[b];
        buckets[b] = idx;
    }
    let mut hash = Vec::new();
    for w in [nbucket, nsym as u32].iter().chain(&buckets).chain(&chains) {
        hash.extend_from_slice(&w.to_le_bytes());
    }

    // Dynamic entry count (values filled later).
    let has_data = !so.data.is_empty() || so.bss > 0;
    let n_reladyn = n_relative + n_got;
    let n_dyn = so.needed.len() as u64
        + 1 // SONAME
        + 5 // HASH STRTAB SYMTAB STRSZ SYMENT
        + if n_reladyn > 0 { 3 } else { 0 }
        + if n_relative > 0 { 1 } else { 0 }
        + if n_plt > 0 { 4 } else { 0 }
        + 2 // FLAGS FLAGS_1
        + 1; // NULL
    let n_load = if has_data { 4 } else { 3 };
    let phnum = n_load + 3;

    // Segment 1 (R): file offset = address.
    let mut off = EHDR + PHDR * phnum;
    let dynsym_off = align(off, 8);
    off = dynsym_off + SYM * nsym;
    let dynstr_off = off;
    off += dynstr.bytes.len() as u64;
    let hash_off = align(off, 4);
    off = hash_off + hash.len() as u64;
    let reladyn_off = align(off, 8);
    off = reladyn_off + RELA * n_reladyn;
    let relaplt_off = off;
    off += RELA * n_plt;
    let rodata_off = align(off, 16);
    off = rodata_off + so.rodata.len() as u64;
    let seg1_end = off;

    // Each later segment starts at the next 16 KiB boundary above the
    // previous one's end, at the same in-page offset as its file offset.
    let delta_after = |file_off: u64, prev_vend: u64| -> u64 {
        align(prev_vend, SEG_ALIGN) + file_off % SEG_ALIGN - file_off
    };

    // Segment 2 (R+X).
    let text_off = align(seg1_end, 16);
    let d2 = delta_after(text_off, seg1_end);
    let plt_off = align(text_off + so.text.len() as u64, 16);
    let seg2_end = plt_off + PLT_STUB * n_plt;

    // Segment 3 (R+W, RELRO).
    let dynamic_off = align(seg2_end, 16);
    let d3 = delta_after(dynamic_off, seg2_end + d2);
    let got_off = dynamic_off + 16 * n_dyn;
    let gotplt_off = got_off + 8 * n_got;
    let gotplt_size = if n_plt > 0 {
        8 * (GOTPLT_RESERVED + n_plt)
    } else {
        0
    };
    let relro_off = align(gotplt_off + gotplt_size, 16);
    let seg3_end = relro_off + so.relro.len() as u64;

    // Segment 4 (R+W).
    let data_off = align(seg3_end, 16);
    let d4 = delta_after(data_off, seg3_end + d3);
    let data_end = data_off + so.data.len() as u64;
    let bss_vaddr = align(data_end + d4, 16);
    let seg4_vend = bss_vaddr + so.bss;

    let file_data_end = if has_data { data_end } else { seg3_end };

    let vaddr = |l: Loc| -> u64 {
        l.offset
            + match l.section {
                Section::Text => text_off + d2,
                Section::Rodata => rodata_off,
                Section::RelRo => relro_off + d3,
                Section::Data => data_off + d4,
                Section::Bss => bss_vaddr,
            }
    };
    let got_slot = |i: usize| got_off + d3 + 8 * got_index[&i];
    let gotplt_slot = |i: usize| gotplt_off + d3 + 8 * (GOTPLT_RESERVED + plt_index[&i]);
    let plt_stub = |i: usize| plt_off + d2 + PLT_STUB * plt_index[&i];

    // Sections.
    let mut shdrs: Vec<Shdr> = Vec::new();
    let mut add = |s: Shdr| -> u32 {
        shdrs.push(s);
        shdrs.len() as u32 // index, counting the null header first
    };
    let dynsym_idx = add(Shdr {
        name: ".dynsym",
        ty: SHT_DYNSYM,
        flags: SHF_ALLOC,
        off: dynsym_off,
        addr: dynsym_off,
        size: SYM * nsym,
        link: 0, // set below
        info: 1,
        align: 8,
        entsize: SYM,
    });
    let dynstr_idx = add(Shdr {
        name: ".dynstr",
        ty: SHT_STRTAB,
        flags: SHF_ALLOC,
        off: dynstr_off,
        addr: dynstr_off,
        size: dynstr.bytes.len() as u64,
        link: 0,
        info: 0,
        align: 1,
        entsize: 0,
    });
    add(Shdr {
        name: ".hash",
        ty: SHT_HASH,
        flags: SHF_ALLOC,
        off: hash_off,
        addr: hash_off,
        size: hash.len() as u64,
        link: dynsym_idx,
        info: 0,
        align: 4,
        entsize: 4,
    });
    if n_reladyn > 0 {
        add(Shdr {
            name: ".rela.dyn",
            ty: SHT_RELA,
            flags: SHF_ALLOC,
            off: reladyn_off,
            addr: reladyn_off,
            size: RELA * n_reladyn,
            link: dynsym_idx,
            info: 0,
            align: 8,
            entsize: RELA,
        });
    }
    let relaplt_pos = if n_plt > 0 {
        Some(add(Shdr {
            name: ".rela.plt",
            ty: SHT_RELA,
            flags: SHF_ALLOC | SHF_INFO_LINK,
            off: relaplt_off,
            addr: relaplt_off,
            size: RELA * n_plt,
            link: dynsym_idx,
            info: 0, // .got.plt, set below
            align: 8,
            entsize: RELA,
        }))
    } else {
        None
    };
    let mut sec_idx: HashMap<Section, u32> = HashMap::new();
    if !so.rodata.is_empty() {
        sec_idx.insert(
            Section::Rodata,
            add(Shdr {
                name: ".rodata",
                ty: SHT_PROGBITS,
                flags: SHF_ALLOC,
                off: rodata_off,
                addr: rodata_off,
                size: so.rodata.len() as u64,
                link: 0,
                info: 0,
                align: 16,
                entsize: 0,
            }),
        );
    }
    sec_idx.insert(
        Section::Text,
        add(Shdr {
            name: ".text",
            ty: SHT_PROGBITS,
            flags: SHF_ALLOC | SHF_EXECINSTR,
            off: text_off,
            addr: text_off + d2,
            size: so.text.len() as u64,
            link: 0,
            info: 0,
            align: 16,
            entsize: 0,
        }),
    );
    if n_plt > 0 {
        add(Shdr {
            name: ".plt",
            ty: SHT_PROGBITS,
            flags: SHF_ALLOC | SHF_EXECINSTR,
            off: plt_off,
            addr: plt_off + d2,
            size: PLT_STUB * n_plt,
            link: 0,
            info: 0,
            align: 16,
            entsize: PLT_STUB,
        });
    }
    add(Shdr {
        name: ".dynamic",
        ty: SHT_DYNAMIC,
        flags: SHF_ALLOC | SHF_WRITE,
        off: dynamic_off,
        addr: dynamic_off + d3,
        size: 16 * n_dyn,
        link: dynstr_idx,
        info: 0,
        align: 8,
        entsize: 16,
    });
    if n_got > 0 {
        add(Shdr {
            name: ".got",
            ty: SHT_PROGBITS,
            flags: SHF_ALLOC | SHF_WRITE,
            off: got_off,
            addr: got_off + d3,
            size: 8 * n_got,
            link: 0,
            info: 0,
            align: 8,
            entsize: 8,
        });
    }
    let gotplt_idx = if n_plt > 0 {
        Some(add(Shdr {
            name: ".got.plt",
            ty: SHT_PROGBITS,
            flags: SHF_ALLOC | SHF_WRITE,
            off: gotplt_off,
            addr: gotplt_off + d3,
            size: gotplt_size,
            link: 0,
            info: 0,
            align: 8,
            entsize: 8,
        }))
    } else {
        None
    };
    if !so.relro.is_empty() {
        sec_idx.insert(
            Section::RelRo,
            add(Shdr {
                name: ".data.rel.ro",
                ty: SHT_PROGBITS,
                flags: SHF_ALLOC | SHF_WRITE,
                off: relro_off,
                addr: relro_off + d3,
                size: so.relro.len() as u64,
                link: 0,
                info: 0,
                align: 16,
                entsize: 0,
            }),
        );
    }
    if !so.data.is_empty() {
        sec_idx.insert(
            Section::Data,
            add(Shdr {
                name: ".data",
                ty: SHT_PROGBITS,
                flags: SHF_ALLOC | SHF_WRITE,
                off: data_off,
                addr: data_off + d4,
                size: so.data.len() as u64,
                link: 0,
                info: 0,
                align: 16,
                entsize: 0,
            }),
        );
    }
    if so.bss > 0 {
        sec_idx.insert(
            Section::Bss,
            add(Shdr {
                name: ".bss",
                ty: SHT_NOBITS,
                flags: SHF_ALLOC | SHF_WRITE,
                off: bss_vaddr - d4,
                addr: bss_vaddr,
                size: so.bss,
                link: 0,
                info: 0,
                align: 16,
                entsize: 0,
            }),
        );
    }
    let shstrtab_pos = add(Shdr {
        name: ".shstrtab",
        ty: SHT_STRTAB,
        flags: 0,
        off: 0, // set below
        addr: 0,
        size: 0,
        link: 0,
        info: 0,
        align: 1,
        entsize: 0,
    });
    shdrs[0].link = dynstr_idx;
    if let (Some(p), Some(g)) = (relaplt_pos, gotplt_idx) {
        shdrs[p as usize - 1].info = g;
    }
    let mut shstr = StrTab::new();
    let sh_names: Vec<u32> = shdrs.iter().map(|s| shstr.add(s.name)).collect();
    let shstr_off = file_data_end;
    let shoff = align(shstr_off + shstr.bytes.len() as u64, 8);
    {
        let s = &mut shdrs[shstrtab_pos as usize - 1];
        s.off = shstr_off;
        s.size = shstr.bytes.len() as u64;
    }
    let shnum = shdrs.len() as u64 + 1;
    let file_len = shoff + SHDR * shnum;

    let mut f = vec![0u8; file_len as usize];

    // ELF header.
    let mut h = Vec::with_capacity(64);
    h.extend_from_slice(b"\x7fELF\x02\x01\x01"); // ELF64, little-endian, version 1
    h.resize(16, 0); // ELFOSABI_NONE
    h.extend_from_slice(&3u16.to_le_bytes()); // ET_DYN
    h.extend_from_slice(&183u16.to_le_bytes()); // EM_AARCH64
    h.extend_from_slice(&1u32.to_le_bytes());
    h.extend_from_slice(&0u64.to_le_bytes()); // e_entry: none
    h.extend_from_slice(&EHDR.to_le_bytes()); // e_phoff
    h.extend_from_slice(&shoff.to_le_bytes());
    h.extend_from_slice(&0u32.to_le_bytes()); // e_flags
    for v in [EHDR, PHDR, phnum, SHDR, shnum, shstrtab_pos as u64] {
        h.extend_from_slice(&(v as u16).to_le_bytes());
    }
    put(&mut f, 0, &h);

    // Program headers: (type, flags, offset, vaddr, filesz, memsz, align).
    let mut ph: Vec<(u32, u32, u64, u64, u64, u64, u64)> = vec![
        (1, 4, 0, 0, seg1_end, seg1_end, SEG_ALIGN),
        (
            1,
            5,
            text_off,
            text_off + d2,
            seg2_end - text_off,
            seg2_end - text_off,
            SEG_ALIGN,
        ),
        (
            1,
            6,
            dynamic_off,
            dynamic_off + d3,
            seg3_end - dynamic_off,
            seg3_end - dynamic_off,
            SEG_ALIGN,
        ),
    ];
    if has_data {
        ph.push((
            1,
            6,
            data_off,
            data_off + d4,
            data_end - data_off,
            seg4_vend - (data_off + d4),
            SEG_ALIGN,
        ));
    }
    ph.push((
        2, // PT_DYNAMIC
        6,
        dynamic_off,
        dynamic_off + d3,
        16 * n_dyn,
        16 * n_dyn,
        8,
    ));
    ph.push((
        0x6474_e552, // PT_GNU_RELRO
        4,
        dynamic_off,
        dynamic_off + d3,
        seg3_end - dynamic_off,
        seg3_end - dynamic_off,
        1,
    ));
    ph.push((0x6474_e551, 6, 0, 0, 0, 0, 16)); // PT_GNU_STACK: R+W, not X
    for (i, (ty, flags, o, v, fs, ms, al)) in ph.into_iter().enumerate() {
        let at = EHDR + PHDR * i as u64;
        put(&mut f, at, &ty.to_le_bytes());
        put(&mut f, at + 4, &flags.to_le_bytes());
        put_u64s(&mut f, at + 8, &[o, v, v, fs, ms, al]);
    }

    // .dynsym
    for (i, &name) in sym_str.iter().enumerate() {
        let at = dynsym_off + SYM * (i as u64 + 1);
        let (kind, shndx, value, size) = if i < so.imports.len() {
            (so.imports[i].kind, 0u16, 0u64, 0u64)
        } else {
            let e = &so.exports[i - so.imports.len()];
            let idx = sec_idx[&e.at.section]; // non-empty, checked above
            (e.kind, idx as u16, vaddr(e.at), e.size)
        };
        let ty = match kind {
            SymKind::Func => 2,
            SymKind::Object => 1,
        };
        put(&mut f, at, &name.to_le_bytes());
        f[at as usize + 4] = 0x10 | ty; // STB_GLOBAL
        f[at as usize + 5] = 0; // STV_DEFAULT
        put(&mut f, at + 6, &shndx.to_le_bytes());
        put_u64s(&mut f, at + 8, &[value, size]);
    }
    put(&mut f, dynstr_off, &dynstr.bytes);
    put(&mut f, hash_off, &hash);

    // Caller's sections.
    put(&mut f, rodata_off, &so.rodata);
    put(&mut f, text_off, &so.text);
    put(&mut f, relro_off, &so.relro);
    put(&mut f, data_off, &so.data);

    // Relocations: RELATIVE first (DT_RELACOUNT), then GLOB_DAT.
    let mut reladyn: Vec<(u64, u64, i64)> = Vec::new();
    let file_of = |l: Loc| -> u64 {
        l.offset
            + match l.section {
                Section::Text => text_off,
                Section::Rodata => rodata_off,
                Section::RelRo => relro_off,
                Section::Data => data_off,
                Section::Bss => unreachable!("no file bytes"),
            }
    };
    for (n, r) in so.relocs.iter().enumerate() {
        let what = || format!("relocation {n} ({:?}) at {:?}", r.kind, r.at);
        let s = match (r.kind, r.target) {
            (RelocKind::GotPage | RelocKind::GotLo12, Target::Import(i)) => got_slot(i),
            (RelocKind::Branch26, Target::Import(i)) => plt_stub(i),
            (_, Target::Local(l)) => vaddr(l),
            _ => unreachable!("checked above"),
        };
        let x = (s as i64).wrapping_add(r.addend) as u64;
        if r.kind == RelocKind::Abs64 {
            put(&mut f, file_of(r.at), &x.to_le_bytes());
            reladyn.push((vaddr(r.at), R_AARCH64_RELATIVE as u64, x as i64));
            continue;
        }
        let p = vaddr(r.at);
        let fo = file_of(r.at) as usize;
        let word = u32::from_le_bytes(f[fo..fo + 4].try_into().unwrap());
        let new = patch(word, r.kind, x, p).map_err(|m| SoError(format!("{}: {m}", what())))?;
        put(&mut f, fo as u64, &new.to_le_bytes());
    }
    for i in 0..so.imports.len() {
        if got_index.contains_key(&i) {
            reladyn.push((
                got_slot(i),
                (import_sym(i) << 32) | R_AARCH64_GLOB_DAT as u64,
                0,
            ));
        }
    }
    for (k, (o, info, a)) in reladyn.iter().enumerate() {
        put_u64s(
            &mut f,
            reladyn_off + RELA * k as u64,
            &[*o, *info, *a as u64],
        );
    }

    // PLT stubs and their JUMP_SLOT relocations.
    for i in 0..so.imports.len() {
        let Some(&k) = plt_index.get(&i) else {
            continue;
        };
        let stub = plt_stub(i);
        let slot = gotplt_slot(i);
        let lo12 = (slot & 0xfff) as u32;
        let insts = [
            Inst::Adrp {
                rd: Reg::X16,
                offset: (slot & !0xfff) as i64 - (stub & !0xfff) as i64,
            },
            Inst::Ldst {
                op: MemOp::Ldr64,
                rt: Reg::X17,
                addr: Addr::Uimm {
                    rn: Reg::X16,
                    off: lo12,
                },
            },
            Inst::AddSubImm {
                op: AddSub::Add,
                s: false,
                w: Width::X,
                rd: Reg::X16,
                rn: Reg::X16,
                imm: lo12,
            },
            Inst::Br { rn: Reg::X17 },
        ];
        for (j, inst) in insts.iter().enumerate() {
            let w = encode(inst).map_err(|e| SoError(format!("PLT stub: {e}")))?;
            put(
                &mut f,
                plt_off + PLT_STUB * k + 4 * j as u64,
                &w.to_le_bytes(),
            );
        }
        put_u64s(
            &mut f,
            relaplt_off + RELA * k,
            &[slot, (import_sym(i) << 32) | R_AARCH64_JUMP_SLOT as u64, 0],
        );
    }

    // .dynamic
    let mut dynamic: Vec<(u64, u64)> = needed_off.iter().map(|&o| (DT_NEEDED, o as u64)).collect();
    dynamic.push((DT_SONAME, soname_off as u64));
    dynamic.extend([
        (DT_HASH, hash_off),
        (DT_STRTAB, dynstr_off),
        (DT_SYMTAB, dynsym_off),
        (DT_STRSZ, dynstr.bytes.len() as u64),
        (DT_SYMENT, SYM),
    ]);
    if n_reladyn > 0 {
        dynamic.extend([
            (DT_RELA, reladyn_off),
            (DT_RELASZ, RELA * n_reladyn),
            (DT_RELAENT, RELA),
        ]);
    }
    if n_relative > 0 {
        dynamic.push((DT_RELACOUNT, n_relative));
    }
    if n_plt > 0 {
        dynamic.extend([
            (DT_PLTGOT, gotplt_off + d3),
            (DT_PLTRELSZ, RELA * n_plt),
            (DT_PLTREL, DT_RELA),
            (DT_JMPREL, relaplt_off),
        ]);
    }
    dynamic.extend([
        (DT_FLAGS, DF_BIND_NOW),
        (DT_FLAGS_1, DF_1_NOW | DF_1_NODELETE),
        (DT_NULL, 0),
    ]);
    debug_assert_eq!(dynamic.len() as u64, n_dyn);
    for (k, (tag, val)) in dynamic.iter().enumerate() {
        put_u64s(&mut f, dynamic_off + 16 * k as u64, &[*tag, *val]);
    }

    // .shstrtab and the section headers.
    put(&mut f, shstr_off, &shstr.bytes);
    for (k, s) in shdrs.iter().enumerate() {
        let at = shoff + SHDR * (k as u64 + 1);
        put(&mut f, at, &sh_names[k].to_le_bytes());
        put(&mut f, at + 4, &s.ty.to_le_bytes());
        put_u64s(&mut f, at + 8, &[s.flags, s.addr, s.off, s.size]);
        put(&mut f, at + 40, &s.link.to_le_bytes());
        put(&mut f, at + 44, &s.info.to_le_bytes());
        put_u64s(&mut f, at + 48, &[s.align, s.entsize]);
    }
    Ok(f)
}

/// Patches the immediate of `word` at address `p` so it refers to `x`.
/// The field must be zero and the opcode must match `kind`.
fn patch(word: u32, kind: RelocKind, x: u64, p: u64) -> Result<u32, String> {
    match kind {
        RelocKind::AdrpPage | RelocKind::GotPage => {
            if word & 0x9f00_0000 != 0x9000_0000 {
                return Err(format!("{word:#010x} is not ADRP"));
            }
            if word & 0x60ff_ffe0 != 0 {
                return Err("the ADRP immediate is not zero".into());
            }
            let pages = ((x & !0xfff) as i64 - (p & !0xfff) as i64) >> 12;
            if !(-(1 << 20)..(1 << 20)).contains(&pages) {
                return Err("target is more than 4 GiB away".into());
            }
            let imm = pages as u32 & 0x1f_ffff;
            Ok(word | (imm & 3) << 29 | (imm >> 2) << 5)
        }
        RelocKind::AddLo12 => {
            // ADD (immediate), either width, no shift, no flags.
            if word & 0x7fc0_0000 != 0x1100_0000 {
                return Err(format!("{word:#010x} is not ADD (immediate) without shift"));
            }
            if word & 0x003f_fc00 != 0 {
                return Err("the ADD immediate is not zero".into());
            }
            Ok(word | ((x & 0xfff) as u32) << 10)
        }
        RelocKind::LdstLo12 | RelocKind::GotLo12 => {
            // Integer LDR/STR (immediate, unsigned offset): size 111 0 01 opc.
            if word & 0x3f00_0000 != 0x3900_0000 {
                return Err(format!(
                    "{word:#010x} is not an integer LDR/STR with unsigned offset"
                ));
            }
            if word & 0x003f_fc00 != 0 {
                return Err("the offset field is not zero".into());
            }
            let size = word >> 30;
            if kind == RelocKind::GotLo12 && word & 0xffc0_0000 != 0xf940_0000 {
                return Err("a GOT load must be a 64-bit LDR".into());
            }
            let lo12 = x & 0xfff;
            if !lo12.is_multiple_of(1 << size) {
                return Err(format!(
                    "target {x:#x} is not aligned to the {}-byte access",
                    1 << size
                ));
            }
            Ok(word | ((lo12 >> size) as u32) << 10)
        }
        RelocKind::Branch26 => {
            let op = word & 0xfc00_0000;
            if op != 0x9400_0000 && op != 0x1400_0000 {
                return Err(format!("{word:#010x} is not B or BL"));
            }
            if word & 0x03ff_ffff != 0 {
                return Err("the branch offset is not zero".into());
            }
            let d = x.wrapping_sub(p) as i64;
            if d % 4 != 0 || !(-(1 << 27)..(1 << 27)).contains(&d) {
                return Err(format!("branch offset {d:#x} out of range or unaligned"));
            }
            Ok(word | ((d >> 2) as u32 & 0x03ff_ffff))
        }
        RelocKind::Abs64 => unreachable!("data relocation"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_matches_known_values() {
        // By hand: h = (h << 4) + c, folding the top nibble back in.
        assert_eq!(elf_hash(b""), 0);
        assert_eq!(elf_hash(b"a"), 0x61);
        assert_eq!(elf_hash(b"ab"), 0x672);
        // Eight characters: the first nibble reaches bits 28..31 and is
        // folded: 0x6161_6161 + ... computed step by step below.
        let mut h: u32 = 0;
        for c in b"abcdefgh" {
            h = (h << 4) + *c as u32;
            let g = h & 0xf000_0000;
            h ^= g >> 24;
            h &= !g;
        }
        assert_eq!(elf_hash(b"abcdefgh"), h);
    }

    #[test]
    fn patch_rejects_wrong_opcode_and_nonzero_field() {
        let nop = 0xd503_201f;
        for k in [
            RelocKind::AdrpPage,
            RelocKind::AddLo12,
            RelocKind::LdstLo12,
            RelocKind::Branch26,
        ] {
            assert!(patch(nop, k, 0, 0).is_err(), "{k:?}");
        }
        // ADD x0, x0, #1 already has an immediate.
        assert!(patch(0x9100_0400, RelocKind::AddLo12, 0x10, 0).is_err());
        // LDR w0, [x1] cannot take a misaligned target.
        assert!(patch(0xb940_0020, RelocKind::LdstLo12, 0x1002, 0).is_err());
        // A GOT load must be 64-bit.
        assert!(patch(0xb940_0020, RelocKind::GotLo12, 0x1000, 0).is_err());
    }

    #[test]
    fn patch_fills_fields() {
        // ADRP x0 at 0x1000 to 0x5123: +4 pages.
        let w = patch(0x9000_0000, RelocKind::AdrpPage, 0x5123, 0x1000).unwrap();
        assert_eq!(w, 0x9000_0000 | 0x20); // immhi = 1, immlo = 0
        // ADD x0, x0, :lo12:0x5123.
        assert_eq!(
            patch(0x9100_0000, RelocKind::AddLo12, 0x5123, 0).unwrap(),
            0x9100_0000 | 0x123 << 10
        );
        // LDR x0, [x1, :lo12:0x5128] scales by 8.
        assert_eq!(
            patch(0xf940_0020, RelocKind::LdstLo12, 0x5128, 0).unwrap(),
            0xf940_0020 | (0x128 >> 3) << 10
        );
        // BL backwards by 8.
        assert_eq!(
            patch(0x9400_0000, RelocKind::Branch26, 0x100, 0x108).unwrap(),
            0x97ff_fffe
        );
    }

    fn minimal() -> SharedObject {
        SharedObject {
            soname: "libt.so".into(),
            text: vec![0xc0, 0x03, 0x5f, 0xd6], // RET
            exports: vec![Export {
                name: "f".into(),
                at: Loc::text(0),
                kind: SymKind::Func,
                size: 4,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn rejects_bad_inputs() {
        let mut so = minimal();
        so.exports.push(so.exports[0].clone());
        assert!(write_so(&so).unwrap_err().0.contains("twice"));

        let mut so = minimal();
        so.relocs.push(Reloc {
            at: Loc::rodata(0),
            kind: RelocKind::Abs64,
            target: Target::Local(Loc::text(0)),
            addend: 0,
        });
        so.rodata = vec![0; 8];
        assert!(write_so(&so).unwrap_err().0.contains("text relocation"));

        let mut so = minimal();
        so.imports.push(Import {
            name: "g".into(),
            kind: SymKind::Object,
        });
        so.relocs.push(Reloc {
            at: Loc::text(0),
            kind: RelocKind::AddLo12,
            target: Target::Import(0),
            addend: 0,
        });
        assert!(write_so(&so).unwrap_err().0.contains("through the GOT"));

        let mut so = minimal();
        so.exports[0].at = Loc::text(8);
        assert!(write_so(&so).unwrap_err().0.contains("does not fit"));
        let mut so = minimal();
        so.exports[0].at = Loc::text(4); // offset == len
        so.exports[0].size = 0;
        assert!(write_so(&so).unwrap_err().0.contains("does not fit"));
        let mut so = minimal();
        so.exports[0].size = 8; // runs past the end
        assert!(write_so(&so).unwrap_err().0.contains("does not fit"));

        // A local target in an empty section.
        let mut so = minimal();
        so.text = vec![0, 0, 0, 0x90, 0xc0, 0x03, 0x5f, 0xd6]; // ADRP x0; RET
        so.relocs.push(Reloc {
            at: Loc::text(0),
            kind: RelocKind::AdrpPage,
            target: Target::Local(Loc::data(0)),
            addend: 0,
        });
        assert!(write_so(&so).unwrap_err().0.contains("Data is empty"));
        // One past the end of a non-empty section is allowed.
        so.data = vec![0; 8];
        so.relocs[0].target = Target::Local(Loc::data(8));
        assert!(write_so(&so).is_ok());

        // Addends on imports, and a call to an object import.
        let import_reloc = |kind, word: u32, addend, ikind| {
            let mut so = minimal();
            so.text = [word, 0xd65f_03c0]
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .collect();
            so.imports.push(Import {
                name: "g".into(),
                kind: ikind,
            });
            so.relocs.push(Reloc {
                at: Loc::text(0),
                kind,
                target: Target::Import(0),
                addend,
            });
            write_so(&so)
        };
        for (kind, word) in [
            (RelocKind::GotPage, 0x9000_0010),
            (RelocKind::GotLo12, 0xf940_0210),
            (RelocKind::Branch26, 0x9400_0000),
        ] {
            assert!(
                import_reloc(kind, word, 0, SymKind::Func).is_ok(),
                "{kind:?}"
            );
            let e = import_reloc(kind, word, 8, SymKind::Func).unwrap_err();
            assert!(e.0.contains("addend 8 on import g"), "{kind:?}: {e}");
        }
        let e = import_reloc(RelocKind::Branch26, 0x9400_0000, 0, SymKind::Object).unwrap_err();
        assert!(e.0.contains("is an object"), "{e}");

        // Abs64 to an import is not supported.
        let mut so = minimal();
        so.data = vec![0; 8];
        so.imports.push(Import {
            name: "g".into(),
            kind: SymKind::Func,
        });
        so.relocs.push(Reloc {
            at: Loc::data(0),
            kind: RelocKind::Abs64,
            target: Target::Import(0),
            addend: 0,
        });
        assert!(write_so(&so).unwrap_err().0.contains("through the GOT"));

        let mut so = minimal();
        so.relocs.push(Reloc {
            at: Loc::text(0),
            kind: RelocKind::Branch26,
            target: Target::Local(Loc::text(0)),
            addend: 0,
        });
        assert!(write_so(&so).unwrap_err().0.contains("not B or BL"));
    }

    #[test]
    fn minimal_library_is_small() {
        let f = write_so(&minimal()).unwrap();
        assert!(f.len() < 1536, "{} bytes", f.len());
    }
}
