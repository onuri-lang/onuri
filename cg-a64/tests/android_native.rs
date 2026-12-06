//! Criterion 1b's native test host (ADR-0010; ADR-0026): L1 and L2 as `.so` files, loaded by
//! the system's dynamic loader on arm64 Linux, bound to stub `libandroid.so`, `liblog.so` and
//! `libc.so`, and driven through the NativeActivity callback table (A1) by a host executable.
//! The host and the stubs are assembled by `cg_a64` itself (`native_host/hostgen.rs`), so no
//! outside build tool is involved (CONSTITUTION 2.1); the stubs answer through the same
//! platform model the interpreter runs (`onuri_interp::native_activity`), so the traces must
//! be equal event by event.
//!
//! - `native_host` runs on an arm64 Linux machine (the `a64-native` CI job).
//! - `qemu_host` runs the same under `qemu-aarch64` when `ONURI_QEMU_AARCH64=1`
//!   (`ONURI_A64_LOADER` names an arm64 `ld-linux-aarch64.so.1`, `ONURI_QEMU_LD_PREFIX` its
//!   root for `-L`).
//!
//! Each prints fixed pass lines that CI greps, so a skipped run cannot pass:
//! `cg-a64 android native host: L1 PASS (2 scripts) on <on>`,
//! `cg-a64 android native host: L2 PASS (3 scripts, <n> background threads) on <on>`,
//! `cg-a64 android native host: attacks PASS (<k> cases) on <on>`.

mod so_check;

mod android_common;
mod native_host;

use android_common::{
    L1, L2, build_as, clobbering_sos, l2_run_time_attacks, misaligned_so, module, step_of, variant,
};
use native_host::{Native, Runner, hostgen, native_trace};
use onuri_interp::interp::Machine as Vm;
use onuri_interp::native_activity::{
    Ev, NativeActivityHost, Script, Step, destroy_while_shown_script, drive, l1_script,
    l2_destroy_while_pending_script, l2_destroy_with_undelivered_result_script, l2_script,
};

#[path = "../../interp/tests/android_l1_breaches/mod.rs"]
mod interp_l1;

fn interp_trace(src: &str, script: &Script) -> Result<Vec<Ev>, String> {
    let m = module(src);
    let mut vm = Vm::new(&m, NativeActivityHost::new()).unwrap();
    drive(&mut vm, script)?;
    Ok(vm.host.world.trace)
}

fn l2_scripts() -> [Script; 3] {
    [
        l2_script(),
        l2_destroy_while_pending_script(),
        l2_destroy_with_undelivered_result_script(),
    ]
}

/// L1 and L2: the native trace equals the interpreter's for every script.
fn litmus(runner: &Runner) {
    let on = runner.name();
    let m = module(L1);
    let so = build_as(&m, "libonuri_l1.so");
    let scripts = [l1_script(), destroy_while_shown_script()];
    for script in &scripts {
        let want = interp_trace(L1, script).unwrap();
        let got = native_trace(runner, &so, "libonuri_l1.so", m.clone(), script)
            .unwrap_or_else(|e| panic!("L1 on {on}: {e}"));
        assert_eq!(got, want, "L1 on {on}, script {script:?}");
    }
    println!(
        "cg-a64 android native host: L1 PASS ({} scripts) on {on}",
        scripts.len()
    );

    let m = module(L2);
    let so = build_as(&m, "libonuri_l2.so");
    let mut threads = 0;
    for script in &l2_scripts() {
        let want = interp_trace(L2, script).unwrap();
        let mut n = Native::start(runner.clone(), &so, "libonuri_l2.so", m.clone())
            .unwrap_or_else(|e| panic!("L2 on {on}: {e}"));
        drive(&mut n, script).unwrap_or_else(|e| panic!("L2 on {on}: {e}"));
        // Every background thread ran on a real thread of its own.
        let mut tids = n.bg_tids.clone();
        threads += tids.len();
        tids.sort();
        tids.dedup();
        assert_eq!(tids.len(), n.bg_tids.len(), "thread ids {:?}", n.bg_tids);
        let got = n.finish().unwrap().trace;
        assert_eq!(got, want, "L2 on {on}, script {script:?}");
    }
    assert_eq!(threads, 5 + 1 + 1);
    println!(
        "cg-a64 android native host: L2 PASS ({} scripts, {threads} background threads) on {on}",
        l2_scripts().len()
    );
}

/// The attack list, natively: each case fails, and at the step the interpreter fails.
fn attacks(runner: &Runner) {
    let on = runner.name();
    let mut cases = 0;
    // T6, T9–T11, T14: the model's checks, through the real loader and CPU.
    for (name, src, script, want) in l2_run_time_attacks() {
        let m = module(&src);
        let interp = interp_trace(&src, &script).unwrap_err();
        let so = build_as(&m, "libonuri_l2.so");
        let native = native_trace(runner, &so, "libonuri_l2.so", m, &script).unwrap_err();
        assert!(native.contains(want), "{name} on {on}: {native}");
        assert_eq!(step_of(&native), step_of(&interp), "{name} on {on}");
        cases += 1;
    }
    // A4 breaches of L1: a write to freed C memory is a real SIGSEGV; the others are the
    // model's errors.
    for (k, (_, _, want)) in interp_l1::A4_BREACHES.iter().enumerate() {
        let bad = interp_l1::breach(k);
        let m = module(&bad);
        let so = build_as(&m, "libonuri_l1.so");
        let interp = interp_trace(&bad, &l1_script()).unwrap_err();
        let native = native_trace(runner, &so, "libonuri_l1.so", m, &l1_script()).unwrap_err();
        if *want == "freed" {
            assert!(native.contains("SIGSEGV"), "{native}");
            assert!(
                native.contains("step 20 (Resume)") || native.starts_with("the host"),
                "{native}"
            );
        } else {
            assert_eq!(native, interp, "breach {k} on {on}");
        }
        cases += 1;
    }
    // Experiment B: a callback with the wrong C signature.
    {
        let bad = variant(
            L1,
            "pub fn on_focus_changed(activity: u64, has_focus: i32)",
            "pub fn on_focus_changed(activity: u64, has_focus: u64)",
        );
        let m = module(&bad);
        let so = build_as(&m, "libonuri_l1.so");
        let native = native_trace(runner, &so, "libonuri_l1.so", m, &l1_script()).unwrap_err();
        assert!(native.contains("C signature mismatch"), "{native}");
        assert_eq!(native, interp_trace(&bad, &l1_script()).unwrap_err());
        cases += 1;
    }
    // T12: SP not 16-byte aligned at a stub.
    {
        let m = module(android_common::LOG_ONLY);
        let e = native_trace(
            runner,
            &misaligned_so(),
            "libonuri_bad.so",
            m,
            &vec![Step::Create],
        )
        .unwrap_err();
        assert!(e.contains("not 16-byte aligned"), "T12 on {on}: {e}");
        cases += 1;
    }
    // T13: a callee-saved register, X18 or SP changed across a call.
    for (reg, so) in clobbering_sos() {
        let m = module(android_common::LOG_ONLY);
        let e = native_trace(runner, &so, "libonuri_bad.so", m, &vec![Step::Create]).unwrap_err();
        assert!(
            e.contains("AAPCS64 violation") && e.contains(&format!("{reg} changed")),
            "T13 {reg} on {on}: {e}"
        );
        cases += 1;
    }
    // T14: an import no stub defines: the real loader refuses the library (BIND_NOW).
    {
        let bad = variant(
            L1,
            "pub fn on_pause(activity: u64) {\n    RESUMED = false;",
            "pub fn on_pause(activity: u64) {\n    unsafe { ALooper_wake(0u64); }\n    RESUMED = false;",
        ) + "extern fn ALooper_wake(looper: u64);\n";
        let m = module(&bad);
        let so = build_as(&m, "libonuri_l1.so");
        let e: String = match Native::start(runner.clone(), &so, "libonuri_l1.so", m) {
            Ok(_) => panic!("T14 on {on}: the loader bound ALooper_wake"),
            Err(e) => e,
        };
        assert!(
            e.contains("undefined symbol") && e.contains("ALooper_wake"),
            "T14 on {on}: {e}"
        );
        cases += 1;
    }
    println!("cg-a64 android native host: attacks PASS ({cases} cases) on {on}");
}

fn suite(runner: Runner) {
    litmus(&runner);
    attacks(&runner);
}

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
#[test]
fn native_host() {
    suite(Runner::Native);
}

/// The same under `qemu-aarch64`, when asked for with `ONURI_QEMU_AARCH64=1`.
#[test]
fn qemu_host() {
    if std::env::var("ONURI_QEMU_AARCH64").as_deref() != Ok("1") {
        eprintln!(
            "skipped: set ONURI_QEMU_AARCH64=1 to run the native test host under qemu-aarch64"
        );
        return;
    }
    suite(Runner::Qemu);
}

/// Everywhere: the host and the stubs are well-formed shared objects with the right names.
#[test]
fn host_and_stubs_are_well_formed() {
    use onuri_interp::native_activity::{SIGNATURES, library};
    for lib in ["libandroid.so", "liblog.so", "libc.so"] {
        let f = hostgen::stub_lib(lib);
        let p = so_check::parse(&f);
        let defined: Vec<&str> = p
            .syms
            .iter()
            .filter(|s| s.shndx != 0 && !s.name.is_empty())
            .map(|s| s.name.as_str())
            .collect();
        let want: Vec<&str> = SIGNATURES
            .iter()
            .map(|s| s.0)
            .filter(|n| library(n) == lib)
            .collect();
        assert_eq!(defined, want, "{lib}");
        println!("{lib} (stub): {} bytes", f.len());
    }
    let f = hostgen::host_exe("libonuri_l1.so");
    let p = so_check::parse(&f);
    let entry = so_check::u64_at(&f, 24);
    assert_eq!(entry, p.section(".text").unwrap().addr);
    assert!(
        p.dynamic
            .iter()
            .any(|&(t, _)| t == cg_a64::elf_so::DT_NEEDED),
        "DT_NEEDED"
    );
    assert_eq!(
        p.relocs
            .iter()
            .filter(|r| r.1 == cg_a64::elf_so::R_AARCH64_GLOB_DAT)
            .count(),
        1
    );
    println!("host: {} bytes", f.len());
}
