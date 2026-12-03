//! Android L1 as a shared library (ADR-0010 criteria 1b, 1d, 1e; RFC-0014):
//! the NativeActivity litmus `litmus/android/l1-activity.onu`, compiled as a
//! C library and lowered by `cg_a64::lower::lower_so`, then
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
//!   interpreter's for the same script. The host plays a hostile but
//!   conforming C caller and callee (AAPCS64): junk above bit 31 of every
//!   `int` argument and result, junk in the callee-saved X19–X28 and
//!   D8–D15 and in the platform register X18 (all checked after every
//!   call), clobbered caller-saved registers after every stub, and a
//!   16-byte aligned SP checked at every call into the host;
//! - checked on the generated code for 1e: the touch callback reaches no
//!   runtime-inserted routine and no std helper.
//!
//! L2 (`litmus/android/l2-activity.onu`: background work, the result posted
//! to the UI thread) runs here the same way, with its A4 variants, the A7
//! compile errors and the run-time attack list (ADR-0026). The real loader
//! and CPU run both in `android_native.rs` (natively on arm64, or under
//! `qemu-aarch64`).

use std::collections::{BTreeMap, BTreeSet};

use a64_sim::{Config, HostFns, Machine, SharedLib, mem};
use cg_a64::elf_so::R_AARCH64_JUMP_SLOT;
use cg_a64::lower::{CodeKind, SoImage, SoOptions, lower_so, trap_kind};
use onuri_interp::front::Candidate;
use onuri_interp::interp::Machine as Vm;
use onuri_interp::ir::Module;
use onuri_interp::native_activity::{
    Args, C, Ev, Foreign, NativeActivityHost, Platform, Reply, SIGNATURES, Script, World,
    check_callee, check_externs, check_start, destroy_while_shown_script, drive, l1_script,
    l2_destroy_while_pending_script, l2_destroy_with_undelivered_result_script, l2_script,
};

mod so_check;
use so_check::*;

mod android_common;
use android_common::{
    CodeMap, L1, L1_IMPORTS, L2, build_as, compile_and_lower, l2_a7_attacks, l2_run_time_attacks,
    module,
};

const NEEDED: [&str; 2] = ["libandroid.so", "liblog.so"];
const EXPORTS: [&str; 13] = [
    "ANativeActivity_onCreate",
    "onuri_l1_resume",
    "onuri_l1_save_instance_state",
    "onuri_l1_pause",
    "onuri_l1_destroy",
    "onuri_l1_focus_changed",
    "onuri_l1_window_created",
    "onuri_l1_window_resized",
    "onuri_l1_redraw_needed",
    "onuri_l1_window_destroyed",
    "onuri_l1_queue_created",
    "onuri_l1_queue_destroyed",
    "onuri_l1_input",
];
/// The touch callback (ALooper_callbackFunc of the input queue).
const TOUCH: &str = "onuri_l1_input";

const LIB_BASE: u64 = 0x4000_0000;
const HOST_FNS: u64 = 0x6000_0000;
/// The stack a background thread runs on (a64-sim has one CPU; the thread gets a stack of
/// its own, as `pthread_create` gives it).
const BG_STACK: u64 = 0x5000_0000;
const BG_STACK_SIZE: u64 = 0x1_0000;
/// Instructions one callback may run.
const LIMIT: u64 = 1_000_000;
/// Junk the host leaves in registers the callee must not trust or must keep.
const JUNK: u64 = 0x5a5a_a5a5_0000_0000;

fn build(src: &str) -> SoImage {
    build_module(&module(src))
}

fn build_module(m: &Module) -> SoImage {
    build_as(m, "libonuri_l1.so")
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
    /// The program as compiled, whose extern declarations the host checks.
    module: Module,
    /// The IR function each code address the program hands C reaches.
    code: CodeMap,
}

/// The guest's view of one host-function call: X0..X7 and its memory.
struct SimArgs<'a> {
    m: &'a mut Machine,
    /// The C parameter types of the function called, to narrow `int`s.
    params: &'a [C],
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
        // A C callee reads only the low 32 bits of an `int`.
        Ok(match self.params.get(i) {
            Some(C::I32) => self.m.x[i] as u32 as i32 as i64 as u64,
            _ => self.m.x[i],
        })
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
    fn read_in(&self, i: usize, n: usize) -> Result<Vec<u8>, String> {
        let mut b = vec![0u8; n];
        self.read(self.m.x[i], &mut b)?;
        Ok(b)
    }
}

/// Maps the whole pages of `[a, a + n)` read-write.
fn map_rw(m: &mut Machine, a: u64, n: u64) {
    let mut p = a & !0xfff;
    while p < a + n {
        if m.mem.prot(p).is_none() {
            assert!(m.mem.map(p, 0x1000, mem::PROT_READ | mem::PROT_WRITE));
        }
        p += 0x1000;
    }
}

impl Sim {
    fn new(so: &SoImage, module: Module, page: u64) -> Sim {
        let file = &so.file[..];
        let mut m = Machine::new(Config::default());
        m.setup_stack(&[b"host"], &[], None).unwrap();
        let fns = m.map_host_fns(HOST_FNS, SIGNATURES.len()).unwrap();
        let mut resolve = |name: &str| {
            SIGNATURES
                .iter()
                .position(|f| f.0 == name)
                .map(|i| fns.addr(i))
        };
        let lib = m.load_so(file, LIB_BASE, page, &mut resolve).unwrap();
        // The host's C memory: the activity, its callback table, window pixels (a page each).
        // Each C object is bounded byte-exactly (experiment E): an access past its end
        // faults as the interpreter's model reports it, not only one past its page.
        for (a, n) in World::regions() {
            map_rw(&mut m, a, n);
            m.mem.bound_exact(a, n);
        }
        World::init_memory(&mut SimArgs {
            m: &mut m,
            params: &[],
        })
        .unwrap();
        assert!(
            m.mem
                .map(BG_STACK, BG_STACK_SIZE, mem::PROT_READ | mem::PROT_WRITE)
        );
        let code = CodeMap::new(so, lib.base);
        Sim {
            m,
            fns,
            lib,
            world: World::new(),
            module,
            code,
        }
    }
}

/// What a call into the guest needs besides the machine: the model behind the stubs.
struct Cx<'a> {
    world: &'a mut World,
    fns: HostFns,
    module: &'a Module,
    code: &'a CodeMap,
}

/// One call of stub `i` (the guest called host entry point `i`).
fn stub(cx: &mut Cx, m: &mut Machine, i: usize) -> Result<(), String> {
    let (name, params, ret) = SIGNATURES[i];
    if !m.sp.is_multiple_of(16) {
        return Err(format!(
            "{name} called with SP {:#x} not 16-byte aligned",
            m.sp
        ));
    }
    let reply = cx
        .world
        .call(name, &mut SimArgs { m, params })
        .expect("a model function")?;
    let r = match reply {
        Reply::Ret(r) => r,
        // `pthread_join` of a thread that has not run: it runs to completion now.
        Reply::Run { start, arg, then } => {
            let v = thread(cx, m, start, arg)?;
            cx.world.thread_returned(v)?;
            then
        }
    };
    // A C callee leaves junk above an `int` result, and nothing for `void`.
    m.x[0] = match ret {
        C::I32 => JUNK | (r & 0xffff_ffff),
        C::Void => JUNK | 0xdead,
        C::Ptr | C::I64 => r,
    };
    // Clobber the other caller-saved registers, as a real callee may.
    for (k, x) in m.x.iter_mut().enumerate().take(18).skip(1) {
        *x = JUNK + k as u64;
    }
    for (k, v) in m
        .vreg
        .iter_mut()
        .enumerate()
        .filter(|(k, _)| !(8..16).contains(k))
    {
        *v = JUNK | 0xf0 | k as u64;
    }
    Ok(())
}

/// Calls the guest function at `addr` as a hostile C caller: junk in the callee-saved
/// X19–X28 (`Machine::call` checks them with X29 and SP), D8–D15 and the platform register
/// X18, all checked after the call.
fn guest_call(cx: &mut Cx, m: &mut Machine, addr: u64, args: &[u64]) -> Result<u64, String> {
    for (k, x) in m.x.iter_mut().enumerate().take(29).skip(18) {
        *x = JUNK | (k as u64) << 8;
    }
    for (k, v) in m.vreg.iter_mut().enumerate().take(16).skip(8) {
        *v = JUNK | (k as u64) << 12;
    }
    let x18 = m.x[18];
    let d: Vec<u64> = m.vreg[8..16].to_vec();
    let fns = cx.fns;
    let r = m
        .call(&fns, addr, args, LIMIT, &mut |m, i| stub(cx, m, i))
        .map_err(|e| e.to_string())?;
    if m.x[18] != x18 {
        return Err(format!(
            "x18 (platform register) changed: {x18:#x} -> {:#x}",
            m.x[18]
        ));
    }
    if m.vreg[8..16] != d[..] {
        return Err("a callee-saved D8–D15 register changed".into());
    }
    Ok(r)
}

/// Runs a background thread's start routine on the background stack.
fn thread(cx: &mut Cx, m: &mut Machine, start: u64, arg: u64) -> Result<u64, String> {
    let name = cx
        .code
        .fn_at(start)
        .ok_or_else(|| format!("{start:#x} is not a function of the library"))?;
    check_start(cx.module, name)?;
    let (sp, regs, vregs) = (m.sp, m.x, m.vreg);
    m.sp = BG_STACK + BG_STACK_SIZE;
    let r = guest_call(cx, m, start, &[arg]);
    // The UI thread's registers are its own: the thread ran elsewhere.
    m.sp = sp;
    m.x = regs;
    m.vreg = vregs;
    r
}

impl Platform for Sim {
    fn world(&mut self) -> &mut World {
        &mut self.world
    }
    fn check_imports(&mut self) -> Result<(), String> {
        check_externs(&self.module)?;
        // The library imports exactly what the model provides under those names.
        for i in self.lib.imports.keys() {
            if !SIGNATURES.iter().any(|s| s.0 == i) {
                return Err(format!("the library imports `{i}`, which no stub provides"));
            }
        }
        Ok(())
    }
    fn read_u64(&mut self, addr: u64) -> Result<u64, String> {
        let mut b = [0u8; 8];
        SimArgs {
            m: &mut self.m,
            params: &[],
        }
        .read(addr, &mut b)?;
        Ok(u64::from_le_bytes(b))
    }
    fn write_u64(&mut self, addr: u64, v: u64) -> Result<(), String> {
        SimArgs {
            m: &mut self.m,
            params: &[],
        }
        .write(addr, &v.to_le_bytes())
    }
    fn dlsym(&mut self, sym: &str) -> Result<u64, String> {
        self.lib
            .export(sym)
            .ok_or_else(|| format!("dlsym({sym}) failed"))
    }
    fn free(&mut self, addr: u64, len: u64) {
        // Each region has pages of its own: unmapping them makes a later access fault.
        let start = addr & !0xfff;
        let end = (addr + len).div_ceil(0x1000) * 0x1000;
        self.m.mem.unmap(start, end - start);
    }
    fn call(&mut self, addr: u64, args: &[u64], sig: (&[C], C)) -> Result<u64, String> {
        // The export at `addr` must have the slot's C signature, as on the interpreter
        // (experiment B).
        let sym = self
            .lib
            .exports
            .iter()
            .find(|e| *e.1 == addr)
            .map(|e| e.0.clone())
            .ok_or_else(|| format!("{addr:#x} is not the address of an export"))?;
        check_callee(&self.module, &sym, sig)?;
        let Sim {
            m,
            fns,
            world,
            module,
            code,
            ..
        } = self;
        let r = guest_call(
            &mut Cx {
                world,
                fns: *fns,
                module,
                code,
            },
            m,
            addr,
            args,
        )?;
        // The caller reads only the C result type's bits.
        Ok(match sig.1 {
            C::I32 => r as u32 as i32 as i64 as u64,
            C::Ptr | C::I64 => r,
            C::Void => 0,
        })
    }
    fn run_thread(&mut self, start: u64, arg: u64) -> Result<u64, String> {
        let Sim {
            m,
            fns,
            world,
            module,
            code,
            ..
        } = self;
        thread(
            &mut Cx {
                world,
                fns: *fns,
                module,
                code,
            },
            m,
            start,
            arg,
        )
    }
}

fn sim_trace(so: &SoImage, module: Module, page: u64, script: &Script) -> Result<Vec<Ev>, String> {
    let mut sim = Sim::new(so, module, page);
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
    assert_eq!(imports, L1_IMPORTS.iter().copied().collect());
}

#[test]
fn l1_so_matches_the_interpreter() {
    let m = module(L1);
    let so = build_module(&m);
    for script in [l1_script(), destroy_while_shown_script()] {
        let want = interp_trace(L1, &script).unwrap();
        for page in [4096, 16384] {
            let got = sim_trace(&so, m.clone(), page, &script).unwrap();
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
    let (r, g, b, w) = (0xff00_00ff, 0xff00_ff00, 0xffff_0000, 0xffff_ffff);
    assert_eq!(
        posts,
        [
            (1, r),
            (1, g),
            (1, g),
            (1, b),
            (1, w),
            (1, w),
            (2, w),
            (2, r)
        ]
    );
}

#[path = "../../interp/tests/android_l1_breaches/mod.rs"]
mod interp_l1;

#[test]
fn l1_so_a4_breaches_fail_as_on_the_interpreter() {
    // The A4 negative variants fail natively too. The model's checks give the
    // interpreter's message; a write to freed C memory is a fault natively,
    // where the interpreter names it.
    for (k, (_, _, want)) in interp_l1::A4_BREACHES.iter().enumerate() {
        let bad = interp_l1::breach(k);
        let m = module(&bad);
        let interp = interp_trace(&bad, &l1_script()).unwrap_err();
        let native = sim_trace(&build_module(&m), m, 16384, &l1_script()).unwrap_err();
        assert!(interp.contains(want) && interp.contains("A4"), "{interp}");
        if *want == "freed" {
            assert!(
                native.contains("SIGSEGV") || native.contains("Segv"),
                "{native}"
            );
            assert!(native.contains("step 20 (Resume)"), "{native}");
            assert!(interp.contains("step 20 (Resume)"), "{interp}");
        } else {
            assert_eq!(native, interp);
        }
    }
}

/// Experiment B: a callback whose parameters differ from its slot's C signature (an `int`
/// focus flag taken as a `u64`) is an error natively too, before the call, as on the
/// interpreter.
#[test]
fn a_callback_with_the_wrong_c_signature_fails_natively() {
    let bad = L1.replace(
        "pub fn on_focus_changed(activity: u64, has_focus: i32)",
        "pub fn on_focus_changed(activity: u64, has_focus: u64)",
    );
    assert_ne!(bad, L1);
    let m = module(&bad);
    let interp = interp_trace(&bad, &l1_script()).unwrap_err();
    let native = sim_trace(&build_module(&m), m, 16384, &l1_script()).unwrap_err();
    assert!(native.contains("C signature mismatch"), "{native}");
    assert_eq!(native, interp);
}

/// Experiment E: the host's C objects are bounded byte-exactly on both runs. Reading the
/// 8 bytes just past `ANativeActivity` (80 bytes, on a page of its own) fails natively,
/// not only on the interpreter.
#[test]
fn c_memory_is_bounded_exactly_natively() {
    let from =
        "    let table = unsafe { Volatile<u64>::at(activity).read() }; // activity->callbacks";
    let bad = L1.replace(
        from,
        &format!(
            "{from}
    let past = unsafe {{ Volatile<u64>::at(activity + 80u64).read() }};"
        ),
    );
    assert_ne!(bad, L1);
    let m = module(&bad);
    let interp = interp_trace(&bad, &l1_script()).unwrap_err();
    let native = sim_trace(&build_module(&m), m, 16384, &l1_script()).unwrap_err();
    assert!(
        native.contains("SIGSEGV") || native.contains("Segv"),
        "{native}"
    );
    assert!(
        native.contains("step 0") && interp.contains("step 0"),
        "{interp} / {native}"
    );
    // The last byte of the object is still accessible.
    let ok = L1.replace(
        from,
        &format!(
            "{from}
    let last = unsafe {{ Volatile<u64>::at(activity + 72u64).read() }};"
        ),
    );
    let m = module(&ok);
    assert_eq!(
        sim_trace(&build_module(&m), m, 16384, &l1_script()).unwrap(),
        interp_trace(&ok, &l1_script()).unwrap()
    );
}

#[test]
fn library_rules_are_required_and_executables_still_reject_c_memory() {
    // `lower_so` takes only a module compiled as a C library (RFC-0014).
    let plain = onuri_interp::front::compile_with(L1, Candidate::A).unwrap();
    let e = lower_so(
        &plain,
        &SoOptions {
            soname: "libx.so".into(),
            needed: vec![],
        },
    )
    .unwrap_err();
    assert!(e.contains("compiled as a C library"), "{e}");
    // The mark is not in the IR text format: a parsed module is never a C library, so text
    // cannot claim the frontend's checks (fails closed).
    let text = "onuri.ir 0\nexport(\"cb\")\nfn @cb() -> unit {\n^entry:\n    ret\n}\n";
    let parsed = onuri_interp::parse::parse(text).unwrap();
    assert!(!parsed.c_library);
    let e = lower_so(
        &parsed,
        &SoOptions {
            soname: "libx.so".into(),
            needed: vec![],
        },
    )
    .unwrap_err();
    assert!(e.contains("compiled as a C library"), "{e}");
    // An executable still rejects `inttoptr` and `volatile.*` (server S1, RFC-0014 §3.2).
    let src = "#[entry]\nfn main() {\n    let p = unsafe { Volatile<u32>::at(4096u64) };\n    p.write(1u32);\n}\n";
    let m = onuri_interp::front::compile_with(src, Candidate::A).unwrap();
    let e = cg_a64::lower::lower(&m).unwrap_err();
    assert!(e.contains("volatile"), "{e}");
}

#[test]
fn volatile_pointers_only_reach_volatile_access() {
    // cg-a64 lowers `inttoptr` only to a volatile integer pointer, used only by
    // `volatile.*`: hand-written IR with a plain load through it is rejected.
    let lib = |body: &str| {
        let src = format!(
            "onuri.ir 0\nexport(\"f\")\nfn @f(%a: u64) -> unit {{\n^entry(%a: u64):\n{body}\n    ret\n}}\n"
        );
        let mut m = onuri_interp::parse::parse(&src).unwrap_or_else(|d| panic!("{}", d.to_json()));
        m.c_library = true;
        lower_so(
            &m,
            &SoOptions {
                soname: "libx.so".into(),
                needed: vec![],
            },
        )
    };
    lib("    %p = inttoptr %a, ptr<volatile u32, private>\n    %v = volatile.load %p").unwrap();
    let e = lib("    %p = inttoptr %a, ptr<u32, private>\n    %v = load %p").unwrap_err();
    assert!(e.contains("only a volatile integer pointer"), "{e}");
}

#[test]
fn native_activity_exports_are_ui_thread() {
    // RFC-0012 §4.7.3 (B2): an export a C caller may call from any thread is any-thread, so
    // the plain globals the L1 callbacks share would be a data race. NativeActivity calls them
    // only on the UI thread, which `#[cap(ui_thread)]` states; without it the `.so` is refused.
    let any = L1.replace("#[cap(ui_thread)] #[export(", "#[export(");
    assert_ne!(any, L1);
    let e = lower_so(
        &module(&any),
        &SoOptions {
            soname: "libonuri_l1.so".into(),
            needed: NEEDED.iter().map(|s| s.to_string()).collect(),
        },
    )
    .err()
    .unwrap();
    assert!(e.contains("thread_shared_global"), "{e}");
    build(L1);
}

#[test]
fn no_entry_in_a_library() {
    let src = "#[entry]\nfn main() {}\n";
    let e = lower_so(
        &onuri_interp::front::compile_with(src, Candidate::A).unwrap(),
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
// lowered from the program's own IR functions: a range the lowering marks
// `CodeKind::Runtime` (allocator, static runtime), a std helper the frontend
// adds (`CodeKind::Std`: the text library, collection methods), or a system
// call. The program's own drop glue (`@drop.Surface`) is its code.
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
        match kind {
            CodeKind::Func => {}
            CodeKind::Runtime => return Err(format!("reaches the runtime routine `{name}`")),
            CodeKind::Std => return Err(format!("reaches the std helper `{name}`")),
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
    // inserts: the walk must report it. (`ui_thread`: an any-thread export may
    // not allocate at all, RFC-0012 §10.12.)
    let src = "\
extern fn AInputQueue_getEvent(queue: u64, out: *u64) -> i32;
#[cap(ui_thread)] #[export(\"onuri_l1_input\")]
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
    assert!(so.code.iter().any(|c| c.1 == CodeKind::Std));
    let e = reach(&so, TOUCH).unwrap_err();
    assert!(e.contains("std helper `@") && e.contains("Vec<u32>"), "{e}");
    // The same check on the allocator itself: the collection's code reaches it.
    let alloc = so
        .code
        .iter()
        .find(|c| c.1 == CodeKind::Runtime)
        .map(|c| c.2)
        .unwrap();
    let calls_alloc = so.code.iter().filter(|c| c.1 == CodeKind::Std).any(|c| {
        let p = parse(&so.file);
        let text = p.section(".text").unwrap();
        (c.2..c.3).step_by(4).any(|o| {
            let w = u32_at(&so.file, text.off + o) as u32;
            branch(w, text.addr + o) == Some(("bl", text.addr + alloc))
        })
    });
    assert!(calls_alloc);
}

#[test]
fn the_1e_walk_rejects_text_helpers() {
    // Text validation is a std helper (RFC-0006): not allowed on the touch path.
    let src = "#[export(\"onuri_l1_input\")]
pub fn on_input(fd: i32, events: i32, data: u64) -> i32 {
    var b = [104u8; 4];
    match text::from_utf8(&b) {
        Ok(t) => { return t.byte_len() as i32; }
        Err(e) => { return 0; }
    }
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
    let e = reach(&so, TOUCH).unwrap_err();
    assert!(e.contains("std helper `@text."), "{e}");
}

#[test]
fn lower_so_prunes_unused_items_and_imports() {
    // spec/ir-v0.md section 8.1: the exports are the roots. A function nothing reaches is not
    // in `.text`, and an extern only it calls is not imported.
    let src = format!(
        "{L1}\nextern fn ALooper_wake(looper: u64);\nfn unused() {{ unsafe {{ ALooper_wake(0u64); }} }}\n"
    );
    let so = build(&src);
    assert!(so.code.iter().all(|c| c.0 != "@unused"), "{:?}", so.code);
    let p = check_so(&so.file, &EXPORTS, &NEEDED);
    assert!(p.syms.iter().all(|s| s.name != "ALooper_wake"));
    assert_eq!(so.file, build(L1).file);
}

// ---------------------------------------------------------------------------
// L2: background work, the result posted to the UI thread (criterion 1b).

const L2_EXPORTS: [&str; 11] = [
    "ANativeActivity_onCreate",
    "onuri_l2_resume",
    "onuri_l2_pause",
    "onuri_l2_destroy",
    "onuri_l2_window_created",
    "onuri_l2_redraw_needed",
    "onuri_l2_window_destroyed",
    "onuri_l2_queue_created",
    "onuri_l2_queue_destroyed",
    "onuri_l2_input",
    "onuri_l2_result",
];
const L2_NEEDED: [&str; 3] = ["libandroid.so", "liblog.so", "libc.so"];

fn l2_scripts() -> [Script; 3] {
    [
        l2_script(),
        l2_destroy_while_pending_script(),
        l2_destroy_with_undelivered_result_script(),
    ]
}

fn build_l2(m: &Module) -> SoImage {
    build_as(m, "libonuri_l2.so")
}

#[test]
fn l2_so_has_the_1d_form() {
    let so = build_l2(&module(L2));
    if let Some(dir) = std::env::var_os("ONURI_SO_DUMP") {
        std::fs::write(std::path::Path::new(&dir).join("libonuri_l2.so"), &so.file).unwrap();
    }
    println!("libonuri_l2.so: {} bytes", so.file.len());
    assert!(so.file.len() <= 16 * 1024, "{} bytes", so.file.len());
    let p = check_so(&so.file, &L2_EXPORTS, &L2_NEEDED);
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
    let model: BTreeSet<&str> = SIGNATURES.iter().map(|s| s.0).collect();
    assert!(imports.is_subset(&model), "{imports:?}");
    for i in [
        "pthread_create",
        "pthread_join",
        "pipe",
        "read",
        "write",
        "close",
        "ALooper_addFd",
    ] {
        assert!(imports.contains(i), "{i}");
    }
}

#[test]
fn l2_so_matches_the_interpreter() {
    let m = module(L2);
    let so = build_l2(&m);
    for script in l2_scripts() {
        let want = interp_trace(L2, &script).unwrap();
        for page in [4096, 16384] {
            let got = sim_trace(&so, m.clone(), page, &script).unwrap();
            assert_eq!(got, want, "page {page}, script {script:?}");
        }
    }
    println!("cg-a64 android L2: PASS on a64-sim");
}

/// A7 (attack list T1–T5): the L2 litmus as shipped builds, and each way its background
/// routine could reach UI code or UI state is a compile error.
#[test]
fn l2_a7_background_code_cannot_reach_the_ui() {
    compile_and_lower(L2).unwrap();
    for (name, src, want) in l2_a7_attacks() {
        let e = compile_and_lower(&src)
            .err()
            .unwrap_or_else(|| panic!("{name}: compiled"));
        assert!(e.contains(want), "{name}: {e}");
        if name.starts_with("T1") || name.starts_with("T2") || name.starts_with("T3") {
            assert!(e.contains("\"cap\": \"ui_thread\""), "{name}: {e}");
            assert!(e.contains("(A7)"), "{name}: {e}");
        }
    }
    println!(
        "cg-a64 android L2 A7: PASS ({} compile errors)",
        l2_a7_attacks().len()
    );
}

/// The run-time attacks of the list (T6, T9–T11, T14): each fails on a64-sim with exactly
/// the interpreter's error.
#[test]
fn l2_run_time_attacks_fail_as_on_the_interpreter() {
    for (name, src, script, want) in l2_run_time_attacks() {
        let m = module(&src);
        let interp = interp_trace(&src, &script).unwrap_err();
        assert!(interp.contains(want), "{name}: {interp}");
        for page in [4096, 16384] {
            let sim = sim_trace(&build_l2(&m), m.clone(), page, &script).unwrap_err();
            assert!(sim.contains(want), "{name}: {sim}");
            assert_eq!(
                android_common::step_of(&sim),
                android_common::step_of(&interp),
                "{name}"
            );
        }
    }
}

/// T12 on a64-sim: a library that calls a stub with SP not 16-byte aligned is caught.
#[test]
fn a_misaligned_stack_at_a_stub_is_caught_on_a64_sim() {
    let so = android_common::misaligned_so();
    let m = module(android_common::LOG_ONLY);
    let e = sim_trace(
        &so,
        m,
        16384,
        &vec![onuri_interp::native_activity::Step::Create],
    )
    .unwrap_err();
    assert!(e.contains("not 16-byte aligned"), "{e}");
}
