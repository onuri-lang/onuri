//! Android L1 as a shared library (ADR-0010 criteria 1b, 1d, 1e): the
//! NativeActivity litmus `litmus/android/l1-activity.onu`, lowered by
//! `cg_a64::lower::lower_so`, then
//! - checked structurally by the 1d validator (`so_check`): `ET_DYN`, no
//!   text relocations, every load segment 16 KiB-aligned, exactly the
//!   `#[export]` symbols defined, no `DT_INIT`/`DT_INIT_ARRAY` (A6), and at
//!   most 16 KiB;
//! - loaded by a64-sim's dynamic loader into a simulated host process
//!   (4 KiB and 16 KiB pages) whose stub `libandroid` and `liblog` are the
//!   interpreter's platform model (`onuri_interp::native_activity`), and
//!   driven through the NativeActivity callback table that its
//!   `ANativeActivity_onCreate` fills (A1). The trace (callbacks, frames
//!   posted, window references, input events) must equal the
//!   interpreter's for the same script;
//! - checked on the generated code for 1e: the touch callback reaches no
//!   runtime-inserted routine.
//!
//! What only the arm64 CI job can add is listed in `cg_a64::elf_so` and in
//! the PR: `dlopen` by the real loader from a natively built host, and a
//! 16 KiB-page kernel if the runner has one.

use std::collections::{BTreeMap, BTreeSet};

use a64_sim::{Config, HostFns, Machine, SharedLib, mem};
use cg_a64::elf_so::R_AARCH64_JUMP_SLOT;
use cg_a64::lower::{CodeKind, SoImage, SoOptions, lower_so, trap_kind};
use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::interp::Machine as Vm;
use onuri_interp::ir::Module;
use onuri_interp::native_activity::{
    Args, Ev, FUNCTIONS, Foreign, NativeActivityHost, Platform, Script, World,
    destroy_while_shown_script, drive, l1_script,
};

mod so_check;
use so_check::*;

const L1: &str = include_str!("../../litmus/android/l1-activity.onu");

const NEEDED: [&str; 2] = ["libandroid.so", "liblog.so"];
const EXPORTS: [&str; 9] = [
    "ANativeActivity_onCreate",
    "onuri_l1_resume",
    "onuri_l1_pause",
    "onuri_l1_destroy",
    "onuri_l1_window_created",
    "onuri_l1_window_destroyed",
    "onuri_l1_queue_created",
    "onuri_l1_queue_destroyed",
    "onuri_l1_input",
];
/// The touch callback (ALooper_callbackFunc of the input queue).
const TOUCH: &str = "onuri_l1_input";

const LIB_BASE: u64 = 0x4000_0000;
const HOST_FNS: u64 = 0x6000_0000;
/// Instructions one callback may run.
const LIMIT: u64 = 1_000_000;

fn module(src: &str) -> Module {
    let m = compile_with(src, Candidate::A).unwrap();
    check(&m).unwrap();
    m
}

fn build(src: &str) -> SoImage {
    lower_so(
        &module(src),
        &SoOptions {
            soname: "libonuri_l1.so".into(),
            needed: NEEDED.iter().map(|s| s.to_string()).collect(),
        },
    )
    .unwrap()
}

fn interp_trace(src: &str, script: &Script) -> Result<Vec<Ev>, String> {
    let m = module(src);
    let mut vm = Vm::new(&m, NativeActivityHost::new()).unwrap();
    drive(&mut vm, script)?;
    Ok(vm.host.world.trace)
}

// ---------------------------------------------------------------------------
// The simulated host process: a64-sim with the platform model behind the
// stub libraries.

struct Sim {
    m: Machine,
    fns: HostFns,
    lib: SharedLib,
    world: World,
}

/// The guest's view of one host-function call: X0..X7 and its memory.
struct SimArgs<'a> {
    m: &'a mut Machine,
}

impl Foreign for SimArgs<'_> {
    fn read(&self, addr: u64, buf: &mut [u8]) -> Result<(), String> {
        self.m
            .mem
            .read(addr, buf, mem::PROT_READ)
            .map_err(|a| format!("host read of unmapped {a:#x}"))
    }
    fn write(&mut self, addr: u64, bytes: &[u8]) -> Result<(), String> {
        self.m
            .mem
            .write(addr, bytes, false)
            .map_err(|a| format!("host write of unwritable {a:#x}"))
    }
}

impl Args for SimArgs<'_> {
    fn int(&self, i: usize) -> Result<u64, String> {
        Ok(self.m.x[i])
    }
    fn cstr(&self, i: usize) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut at = self.m.x[i];
        loop {
            let mut c = [0u8];
            self.read(at, &mut c)?;
            if c[0] == 0 {
                return Ok(out);
            }
            out.push(c[0]);
            at += 1;
        }
    }
    fn write_out(&mut self, i: usize, bytes: &[u8]) -> Result<(), String> {
        let at = self.m.x[i];
        self.write(at, bytes)
    }
}

impl Sim {
    fn new(file: &[u8], page: u64) -> Sim {
        let mut m = Machine::new(Config::default());
        m.setup_stack(&[b"host"], &[], None).unwrap();
        let fns = m.map_host_fns(HOST_FNS, FUNCTIONS.len()).unwrap();
        let mut resolve = |name: &str| {
            FUNCTIONS
                .iter()
                .position(|f| *f == name)
                .map(|i| fns.addr(i))
        };
        let lib = m.load_so(file, LIB_BASE, page, &mut resolve).unwrap();
        // The host's C memory: the activity, its callback table, window pixels.
        for (a, n) in World::regions() {
            let mut p = a & !0xfff;
            while p < a + n {
                if m.mem.prot(p).is_none() {
                    assert!(m.mem.map(p, 0x1000, mem::PROT_READ | mem::PROT_WRITE));
                }
                p += 0x1000;
            }
        }
        World::init_memory(&mut SimArgs { m: &mut m }).unwrap();
        Sim {
            m,
            fns,
            lib,
            world: World::new(),
        }
    }
}

impl Platform for Sim {
    fn world(&mut self) -> &mut World {
        &mut self.world
    }
    fn read_u64(&mut self, addr: u64) -> Result<u64, String> {
        let mut b = [0u8; 8];
        SimArgs { m: &mut self.m }.read(addr, &mut b)?;
        Ok(u64::from_le_bytes(b))
    }
    fn dlsym(&mut self, sym: &str) -> Result<u64, String> {
        self.lib
            .export(sym)
            .ok_or_else(|| format!("dlsym({sym}) failed"))
    }
    fn call(&mut self, addr: u64, args: &[u64]) -> Result<u64, String> {
        let Sim { m, fns, world, .. } = self;
        let mut host = |m: &mut Machine, i: usize| -> Result<(), String> {
            let r = world
                .call(FUNCTIONS[i], &mut SimArgs { m })
                .ok_or_else(|| format!("no stub for {}", FUNCTIONS[i]))??;
            m.x[0] = r;
            // Clobber the other caller-saved registers, as a real callee may.
            for (k, x) in m.x.iter_mut().enumerate().take(19).skip(1) {
                *x = 0xdead_0000 + k as u64;
            }
            Ok(())
        };
        m.call(fns, addr, args, LIMIT, &mut host)
            .map_err(|e| e.to_string())
    }
}

fn sim_trace(file: &[u8], page: u64, script: &Script) -> Result<Vec<Ev>, String> {
    let mut sim = Sim::new(file, page);
    drive(&mut sim, script)?;
    Ok(sim.world.trace)
}

// ---------------------------------------------------------------------------
// 1b, 1d

#[test]
fn l1_so_has_the_1d_form() {
    let so = build(L1);
    if let Some(dir) = std::env::var_os("ONURI_SO_DUMP") {
        std::fs::write(std::path::Path::new(&dir).join("libonuri_l1.so"), &so.file).unwrap();
    }
    println!("libonuri_l1.so: {} bytes", so.file.len());
    assert!(so.file.len() <= 16 * 1024, "{} bytes", so.file.len());
    let p = check_so(&so.file, &EXPORTS, &NEEDED);
    // Code reaches its data and functions PC-relative: the only dynamic
    // relocations are the imports' PLT slots.
    assert!(
        p.relocs.iter().all(|r| r.1 == R_AARCH64_JUMP_SLOT),
        "{:?}",
        p.relocs
    );
    let imports: BTreeSet<&str> = p.syms[1..]
        .iter()
        .filter(|s| s.shndx == 0)
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(imports, FUNCTIONS.iter().copied().collect());
}

#[test]
fn l1_so_matches_the_interpreter() {
    let so = build(L1);
    for script in [l1_script(), destroy_while_shown_script()] {
        let want = interp_trace(L1, &script).unwrap();
        for page in [4096, 16384] {
            let got = sim_trace(&so.file, page, &script).unwrap();
            assert_eq!(got, want, "page {page}, script {script:?}");
        }
    }
    // The trace is the one the litmus asks for (as the interpreter test checks).
    let t = interp_trace(L1, &l1_script()).unwrap();
    let posts: Vec<(u32, u32)> = t
        .iter()
        .filter_map(|e| match e {
            Ev::Post { window, color } => Some((*window, *color)),
            _ => None,
        })
        .collect();
    assert_eq!(
        posts,
        [
            (1, 0xff00_00ff),
            (1, 0xff00_ff00),
            (1, 0xffff_0000),
            (1, 0xffff_ffff),
            (2, 0xffff_ffff),
            (2, 0xff00_00ff)
        ]
    );
}

#[test]
fn l1_so_a4_breaches_fail_as_on_the_interpreter() {
    // The A4 negative variants fail natively with the interpreter's message.
    for (from, to) in [
        ("#[drop(release)] resource struct", "resource struct"),
        ("    AInputQueue_detachLooper(queue);\n", ""),
    ] {
        let bad = L1.replace(from, to);
        assert_ne!(bad, L1);
        let want = interp_trace(&bad, &l1_script()).unwrap_err();
        let got = sim_trace(&build(&bad).file, 16384, &l1_script()).unwrap_err();
        assert_eq!(got, want);
        assert!(got.contains("A4"), "{got}");
    }
}

#[test]
fn no_entry_in_a_library() {
    let src = "#[entry]\nfn main() {}\n";
    let e = lower_so(
        &module(src),
        &SoOptions {
            soname: "libx.so".into(),
            needed: vec![],
        },
    )
    .unwrap_err();
    assert!(e.contains("no `entry` function"), "{e}");
}

// ---------------------------------------------------------------------------
// 1e: the touch callback runs no runtime-inserted routine.
//
// Definition: starting at the touch callback's symbol, follow every branch
// of the generated code. A runtime-inserted routine is any code that is not
// lowered from the program's own IR functions: here, a range the lowering
// marks `CodeKind::Runtime` (allocator, static runtime) or a system call.
// The walk accepts only
// - branches within the current function (its blocks and trap stubs), or
//   to a trap stub of an earlier function that the lowering shares while it
//   is in range: one `udf` of a trap kind, which never returns;
// - `BL` to the first instruction of another IR function, which is walked
//   in turn;
// - `BL` to a PLT stub, which jumps to an import the source names (it is
//   the C call the program wrote, not runtime work);
// - `RET`.
// It rejects `SVC`, `BR`/`BLR` (no indirect calls), and every branch into
// a runtime range or outside every function.

/// The decoded branches of one instruction word, as (kind, target offset).
fn branch(w: u32, pc: u64) -> Option<(&'static str, u64)> {
    let sx = |v: u32, bits: u32| ((v << (32 - bits)) as i32 >> (32 - bits)) as i64;
    let rel = |off: i64| pc.wrapping_add_signed(off * 4);
    if w & 0xfc00_0000 == 0x1400_0000 {
        return Some(("b", rel(sx(w & 0x03ff_ffff, 26))));
    }
    if w & 0xfc00_0000 == 0x9400_0000 {
        return Some(("bl", rel(sx(w & 0x03ff_ffff, 26))));
    }
    if w & 0xff00_0010 == 0x5400_0000 {
        return Some(("b.cond", rel(sx((w >> 5) & 0x7ffff, 19))));
    }
    if w & 0x7e00_0000 == 0x3400_0000 {
        return Some(("cbz", rel(sx((w >> 5) & 0x7ffff, 19))));
    }
    if w & 0x7e00_0000 == 0x3600_0000 {
        return Some(("tbz", rel(sx((w >> 5) & 0x3fff, 14))));
    }
    None
}

/// The import each PLT stub jumps to: `ADRP x16, slot; LDR x17, [x16, lo12]`
/// gives the `.got.plt` slot, and `.rela.plt` names its symbol.
fn plt_targets(f: &[u8], p: &Parsed) -> BTreeMap<u64, String> {
    let mut out = BTreeMap::new();
    let Some(plt) = p.section(".plt") else {
        return out;
    };
    for k in 0..plt.size / 16 {
        let at = plt.addr + 16 * k;
        let off = plt.off + 16 * k;
        let adrp = u32_at(f, off) as u32;
        let ldr = u32_at(f, off + 4) as u32;
        assert_eq!(adrp & 0x9f00_001f, 0x9000_0010, "ADRP x16");
        assert_eq!(ldr & 0xffc0_03ff, 0xf940_0211, "LDR x17, [x16, #imm]");
        let imm = (((adrp >> 29) & 3) | (((adrp >> 5) & 0x7ffff) << 2)) as u64;
        let page = (at & !0xfff).wrapping_add((imm << 44 >> 44) << 12);
        let slot = page + 8 * ((ldr >> 10) & 0xfff) as u64;
        let r = p
            .relocs
            .iter()
            .find(|r| r.0 == slot && r.1 == R_AARCH64_JUMP_SLOT)
            .unwrap_or_else(|| panic!("PLT stub {k}: no JUMP_SLOT at {slot:#x}"));
        out.insert(at, p.syms[r.2 as usize].name.clone());
    }
    out
}

/// Walks the code reachable from export `root`; gives the IR functions and
/// imports it reaches, or the first runtime-inserted routine it finds.
fn reach(so: &SoImage, root: &str) -> Result<(BTreeSet<String>, BTreeSet<String>), String> {
    let f = &so.file;
    let p = parse(f);
    let text = p.section(".text").unwrap();
    let plt = plt_targets(f, &p);
    let range_at = |addr: u64| {
        so.code
            .iter()
            .find(|c| addr >= text.addr + c.2 && addr < text.addr + c.3)
    };
    let sym = p.syms.iter().find(|s| s.name == root).unwrap();
    let (mut funcs, mut imports) = (BTreeSet::new(), BTreeSet::new());
    let mut todo = vec![sym.value];
    while let Some(start) = todo.pop() {
        let (name, kind, lo, hi) = range_at(start).ok_or(format!("{start:#x} is in no range"))?;
        if *kind != CodeKind::Func {
            return Err(format!("reaches the runtime routine `{name}`"));
        }
        if text.addr + lo != start {
            return Err(format!("calls into the middle of {name}"));
        }
        if !funcs.insert(name.clone()) {
            continue;
        }
        for pc in (text.addr + lo..text.addr + hi).step_by(4) {
            let w = u32_at(f, text.off + (pc - text.addr)) as u32;
            if w & 0xffe0_001f == 0xd400_0001 {
                return Err(format!("{name}: a system call at {pc:#x}"));
            }
            if matches!(w & 0xffff_fc1f, 0xd61f_0000 | 0xd63f_0000) {
                return Err(format!("{name}: an indirect branch at {pc:#x}"));
            }
            let Some((k, to)) = branch(w, pc) else {
                continue;
            };
            if k == "bl" {
                if let Some(i) = plt.get(&to) {
                    imports.insert(i.clone());
                } else {
                    todo.push(to);
                }
            } else if !(text.addr + lo..text.addr + hi).contains(&to) {
                // A trap stub emitted with an earlier function may be shared
                // while it is in branch range: it is one `udf` that never
                // returns.
                let stub = (text.addr..text.addr + text.size)
                    .contains(&to)
                    .then(|| u32_at(f, text.off + (to - text.addr)) as u32)
                    .and_then(trap_kind);
                if stub.is_none() {
                    return Err(format!("{name}: a {k} out of the function at {pc:#x}"));
                }
            }
        }
    }
    Ok((funcs, imports))
}

#[test]
fn l1_touch_callback_runs_no_runtime_routine() {
    let so = build(L1);
    let (funcs, imports) = reach(&so, TOUCH).unwrap();
    // The program's own code: the callback, `draw`, `rgba` and the
    // `Surface` destructor (its drop glue and `release`).
    assert!(funcs.contains("@onuri_l1_input") && funcs.contains("@draw"));
    assert!(funcs.iter().all(|f| !f.starts_with("@text.")), "{funcs:?}");
    // Every import reached is a platform call the source writes on this path.
    let want: BTreeSet<String> = [
        "AInputQueue_getEvent",
        "AInputQueue_preDispatchEvent",
        "AInputQueue_finishEvent",
        "AInputEvent_getType",
        "AMotionEvent_getAction",
        "ANativeWindow_acquire",
        "ANativeWindow_release",
        "ANativeWindow_lock",
        "ANativeWindow_unlockAndPost",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(imports, want);
}

#[test]
fn the_1e_walk_finds_a_runtime_routine() {
    // A touch path that allocates reaches `heap.alloc`, which the lowering
    // inserts: the walk must report it.
    let src = "\
extern fn AInputQueue_getEvent(queue: u64, out: *u64) -> i32;
#[export(\"onuri_l1_input\")]
pub fn on_input(fd: i32, events: i32, data: u64) -> i32 {
    var v: Vec<u32> = Vec::new();
    v.push(1);
    return 1;
}
";
    let so = lower_so(
        &module(src),
        &SoOptions {
            soname: "libx.so".into(),
            needed: vec![],
        },
    )
    .unwrap();
    assert!(so.code.iter().any(|c| c.1 == CodeKind::Runtime));
    let e = reach(&so, TOUCH).unwrap_err();
    assert!(e.contains("runtime routine"), "{e}");
}

#[test]
fn lower_so_prunes_unused_items_and_imports() {
    // spec/ir-v0.md section 8.1: the exports are the roots. A function nothing reaches is not
    // in `.text`, and an extern only it calls is not imported.
    let src = format!(
        "{L1}\nextern fn ALooper_wake(looper: u64);\nfn unused() {{ ALooper_wake(0u64); }}\n"
    );
    let so = build(&src);
    assert!(so.code.iter().all(|c| c.0 != "@unused"), "{:?}", so.code);
    let p = check_so(&so.file, &EXPORTS, &NEEDED);
    assert!(p.syms.iter().all(|s| s.name != "ALooper_wake"));
    assert_eq!(so.file, build(L1).file);
}
