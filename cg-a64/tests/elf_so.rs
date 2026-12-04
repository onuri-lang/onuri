//! The shared-library writer (ADR-0010 criterion 1d), checked without
//! external tools:
//! - `check_so` (`so_check/mod.rs`, shared with `android_so.rs`), an ELF
//!   reader written from the ELF and AArch64 psABI specifications, checks
//!   every structural property 1d lists and the loader rules of bionic and
//!   glibc the writer follows;
//! - `a64-sim`'s minimal dynamic loader maps the library into a simulated
//!   host process (4 KiB and 16 KiB pages), applies its relocations
//!   against stub `libandroid` and `liblog` functions written in Rust, and
//!   calls its exports, including through the NativeActivity callback
//!   table (A1).

use a64_sim::{CallError, Config, Machine, SharedLib};
use cg_a64::elf_so::*;
use cg_a64::{AddSub, Addr, Inst, MemOp, MovOp, PairMode, PairOp, Reg, Width, alias, encode};
use std::collections::{BTreeMap, BTreeSet, HashMap};

mod so_check;
use so_check::*;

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

/// RFC-0011 pass 6, B6-1: the dynamic section has `FLAGS_1` with `NODELETE`
/// (and `NOW`), as `readelf -d` shows it, so `dlclose` never unmaps a library
/// whose code C or a JVM thread may still run. The ELF reader checks every
/// library this way (`so_check`); this asks the system's `readelf` too when
/// it is installed.
#[test]
fn dynamic_section_has_nodelete() {
    let f = write_so(&demo()).unwrap();
    let p = check_so(&f, &EXPORTS, &NEEDED);
    assert_eq!(p.dt(DT_FLAGS_1), Some(DF_1_NOW | DF_1_NODELETE));
    let path = std::env::temp_dir().join(format!("cg-a64-nodelete-{}.so", std::process::id()));
    std::fs::write(&path, &f).unwrap();
    let out = std::process::Command::new("readelf")
        .arg("-d")
        .arg(&path)
        .output();
    let _ = std::fs::remove_file(&path);
    match out {
        Ok(o) if o.status.success() => {
            let text = String::from_utf8_lossy(&o.stdout);
            let line = text
                .lines()
                .find(|l| l.contains("FLAGS_1"))
                .unwrap_or_else(|| panic!("no FLAGS_1 in readelf -d:\n{text}"));
            assert!(line.contains("NODELETE"), "{line}");
            assert!(line.contains("NOW"), "{line}");
        }
        _ => eprintln!("skipped: readelf is not installed; the ELF reader checked FLAGS_1"),
    }
}

/// ADR-0030: a C library with a seeded `Map` reads the seed with the runtime's own `getrandom`
/// routine, as an executable does. `@rand_seed` is not an import, so no host provides it and
/// none can call back into the library from it: the library loads with no symbol resolved and
/// its export runs (the simulator answers `getrandom` from its seeded generator).
#[test]
fn a_map_seed_is_not_imported_by_a_shared_library() {
    let src = "global var M: Map<u32, u32> = Map::new();
#[cap(ui_thread)] #[export(\"count\")] pub fn count(n: u32) -> u32 {
    var i = 0u32;
    while i < n { M.insert(i, i * 2); i = i + 1; }
    let k = 3u32;
    match M.get(&k) { Some(v) => { return M.len() + v; } None => { return 0; } }
}
";
    let m = onuri_interp::front::compile_library(src, onuri_interp::front::Candidate::A)
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
    assert!(
        m.fns.iter().any(|f| f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .any(|i| matches!(&i.op, onuri_interp::ir::Op::CallExtern(e, _) if e == "@rand_seed"))),
        "the map reads no seed"
    );
    let so = cg_a64::lower::lower_so(
        &m,
        &cg_a64::lower::SoOptions {
            soname: "libseed.so".into(),
            needed: vec![],
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let p = check_so(&so.file, &["count"], &[]);
    let imports: Vec<&str> = p.syms[1..]
        .iter()
        .filter(|s| s.shndx == 0)
        .map(|s| s.name.as_str())
        .collect();
    assert!(imports.is_empty(), "{imports:?}");
    let mut vm = Machine::new(Config::default());
    vm.setup_stack(&[b"host"], &[], None).unwrap();
    let fns = vm.map_host_fns(HOST_FNS, 0).unwrap();
    let lib = vm
        .load_so(&so.file, LIB_BASE, 16384, &mut |_| None)
        .unwrap();
    let r = vm.call(
        &fns,
        lib.export("count").unwrap(),
        &[5],
        10_000_000,
        &mut |_, i| Err(format!("no host function {i}")),
    );
    // Five entries, and `M[3] == 6`.
    assert_eq!(r, Ok(11));
}

/// #168: a function `@rand_seed` next to a seeded `Map`. The `Map` calls the extern
/// `@rand_seed() -> u64` and the code calls the function `@rand_seed() -> u32`; the backend typed
/// `call_extern @rand_seed` with the function's `u32` and refused the seed store. The frontend
/// now rejects a source `fn rand_seed` (`runtime_import_name`), so the module is built from
/// `fn local_seed` renamed in the IR, which the IR allows.
#[test]
fn a_function_named_rand_seed_is_not_the_map_seed() {
    let src = "global var M: Map<u32, u32> = Map::new();
fn local_seed() -> u32 { return 7u32; }
#[cap(ui_thread)] #[export(\"count\")] pub fn count(n: u32) -> u32 {
    var i = 0u32;
    while i < n { M.insert(i, i * 2); i = i + 1; }
    let k = 3u32;
    match M.get(&k) { Some(v) => { return M.len() + v + local_seed(); } None => { return 0; } }
}
";
    let d = onuri_interp::front::compile_library(
        &src.replace("local_seed", "rand_seed"),
        onuri_interp::front::Candidate::A,
    )
    .unwrap_err();
    assert!(d.msg.contains("`rand_seed`"), "{}", d.to_json());
    let mut m = onuri_interp::front::compile_library(src, onuri_interp::front::Candidate::A)
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
    for f in &mut m.fns {
        if f.name == "@local_seed" {
            f.name = "@rand_seed".into();
        }
        for i in f.blocks.iter_mut().flat_map(|b| &mut b.insts) {
            if let onuri_interp::ir::Op::Call(g, _) = &mut i.op
                && g == "@local_seed"
            {
                *g = "@rand_seed".into();
            }
        }
    }
    assert!(m.func("@rand_seed").is_some() && m.ext("@rand_seed").is_some());
    let so = cg_a64::lower::lower_so(
        &m,
        &cg_a64::lower::SoOptions {
            soname: "libseed.so".into(),
            needed: vec![],
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    // The local `rand_seed` is a function, not an import, and the seed is still not imported.
    let p = check_so(&so.file, &["count"], &[]);
    let imports: Vec<&str> = p.syms[1..]
        .iter()
        .filter(|s| s.shndx == 0)
        .map(|s| s.name.as_str())
        .collect();
    assert!(imports.is_empty(), "{imports:?}");
    let mut vm = Machine::new(Config::default());
    vm.setup_stack(&[b"host"], &[], None).unwrap();
    let fns = vm.map_host_fns(HOST_FNS, 0).unwrap();
    let lib = vm
        .load_so(&so.file, LIB_BASE, 16384, &mut |_| None)
        .unwrap();
    let r = vm.call(
        &fns,
        lib.export("count").unwrap(),
        &[5],
        10_000_000,
        &mut |_, i| Err(format!("no host function {i}")),
    );
    // Five entries, `M[3] == 6`, and the local `rand_seed()` is 7.
    assert_eq!(r, Ok(18));
}

/// #168: a shared library's seed routine falls back to `/dev/urandom` when `getrandom` fails
/// (`ENOSYS` on a kernel older than Linux 3.17, which some devices of Android API levels 21 to
/// 25 run), and closes it; with neither the seed is 0. The simulator answers `getrandom` and
/// `/dev/urandom` from one generator, so the fallback gives the same seed.
#[test]
fn a_shared_library_seed_falls_back_to_dev_urandom() {
    let src = "extern fn rand_seed() -> u64;
#[cap(ui_thread)] #[export(\"seed\")] pub fn seed() -> u32 { let s = unsafe { rand_seed() }; return s as u32; }
";
    let m = onuri_interp::front::compile_library(src, onuri_interp::front::Candidate::A)
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
    let so = cg_a64::lower::lower_so(
        &m,
        &cg_a64::lower::SoOptions {
            soname: "libseed.so".into(),
            needed: vec![],
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let p = check_so(&so.file, &["seed"], &[]);
    assert!(p.syms[1..].iter().all(|s| s.shndx != 0), "an import");
    let run = |cfg: Config| {
        let mut vm = Machine::new(cfg);
        vm.setup_stack(&[b"host"], &[], None).unwrap();
        let fns = vm.map_host_fns(HOST_FNS, 0).unwrap();
        let lib = vm
            .load_so(&so.file, LIB_BASE, 16384, &mut |_| None)
            .unwrap();
        let r = vm.call(
            &fns,
            lib.export("seed").unwrap(),
            &[],
            10_000_000,
            &mut |_, i| Err(format!("no host function {i}")),
        );
        assert!(vm.urandom_fds.is_empty(), "left open: {:?}", vm.urandom_fds);
        r.unwrap()
    };
    let seed = run(Config::default());
    assert_ne!(seed, 0);
    let enosys = Config {
        getrandom_errno: 38,
        ..Config::default()
    };
    assert_eq!(run(enosys), seed);
    let none = Config {
        getrandom_errno: 38,
        urandom: false,
        ..Config::default()
    };
    assert_eq!(run(none), 0);
}
