//! Android L1 in the NativeActivity form (litmus/android/l1-activity.onu) on the interpreter,
//! through `host.native_activity`: the reference trace for criterion 1b, which
//! `cg-a64/tests/android_so.rs` compares the `.so` against on a64-sim; and the RFC-0014
//! rules of a C library.

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_library, compile_with};
use onuri_interp::interp::Machine;
use onuri_interp::ir::Module;
use onuri_interp::native_activity::{
    Ev, NativeActivityHost, Script, Step, destroy_while_shown_script, drive, l1_script,
};

const L1: &str = include_str!("../../litmus/android/l1-activity.onu");

#[path = "android_l1_breaches/mod.rs"]
mod breaches;
use breaches::{A4_BREACHES, breach};

const RED: u32 = 0xff00_00ff;
const GREEN: u32 = 0xff00_ff00;
const BLUE: u32 = 0xffff_0000;
const WHITE: u32 = 0xffff_ffff;

fn module(src: &str) -> Module {
    let m = compile_library(src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    assert!(m.c_library);
    check(&m).unwrap();
    m
}

fn run(src: &str, script: &Script) -> Result<Vec<Ev>, String> {
    let m = module(src);
    let mut vm = Machine::new(&m, NativeActivityHost::new()).unwrap();
    let r = drive(&mut vm, script);
    assert_eq!(vm.stats.heap_ops, 0);
    // A6: the program has no runtime to initialize, and the interpreter ran none.
    assert_eq!(vm.stats.runtime_steps, 0);
    r.map(|()| vm.host.world.trace)
}

fn posts(t: &[Ev]) -> Vec<(u32, u32)> {
    t.iter()
        .filter_map(|e| match e {
            Ev::Post { window, color } => Some((*window, *color)),
            _ => None,
        })
        .collect()
}

#[test]
fn l1_cycles_colors_and_survives_pause_and_resume() {
    let t = run(L1, &l1_script()).unwrap();
    // Window 1: red at first; the touch made before the queue existed arrives once the
    // program attaches it (green); a redraw; two touches around an IME key; a resize. Window 2
    // after resume keeps the color, then one more touch.
    assert_eq!(
        posts(&t),
        vec![
            (1, RED),
            (1, GREEN),
            (1, GREEN),
            (1, BLUE),
            (1, WHITE),
            (1, WHITE),
            (2, WHITE),
            (2, RED)
        ]
    );
    assert_eq!(t[0], Ev::Callback("onCreate"));
    assert_eq!(t[1], Ev::Log(4, "onuri".into(), "L1 created".into()));
    assert_eq!(t[2], Ev::Skipped("onStart"));
    for skipped in ["onConfigurationChanged", "onLowMemory", "onStop"] {
        assert!(t.contains(&Ev::Skipped(skipped)), "{skipped}");
    }
    assert!(t.contains(&Ev::Callback("onWindowFocusChanged")));
    assert!(t.contains(&Ev::Saved { size: 0 }));
    // Every frame acquires the window and releases it again (A4).
    let acq = t.iter().filter(|e| matches!(e, Ev::Acquire(_))).count();
    let rel = t.iter().filter(|e| matches!(e, Ev::Release(_))).count();
    assert_eq!((acq, rel), (8, 8));
    // Each touch is a DOWN and an UP, both finished as handled; the IME key is not finished.
    let fin = t
        .iter()
        .filter(|e| matches!(e, Ev::Finish { handled: true, .. }))
        .count();
    assert_eq!(fin, 8);
    assert_eq!(
        t.iter().filter(|e| matches!(e, Ev::ImeConsumed(_))).count(),
        1
    );
    assert_eq!(t.last(), Some(&Ev::Callback("onDestroy")));
}

#[test]
fn destroy_while_shown_releases_everything() {
    let t = run(L1, &destroy_while_shown_script()).unwrap();
    assert_eq!(posts(&t), vec![(1, RED), (1, GREEN)]);
    assert!(t.contains(&Ev::DetachLooper));
}

#[test]
fn touch_while_paused_draws_nothing() {
    use Step::*;
    let script = vec![
        Create,
        Start,
        Resume,
        WindowCreated,
        QueueCreated,
        Pause,
        Touch,
        Resume,
        Touch,
        Pause,
        Stop,
        WindowDestroyed,
        QueueDestroyed,
        Destroy,
    ];
    let t = run(L1, &script).unwrap();
    // The paused touch is consumed but changes nothing; on resume the frame is redrawn.
    assert_eq!(posts(&t), vec![(1, RED), (1, RED), (1, GREEN)]);
}

#[test]
fn a4_breaches_are_caught() {
    for (k, (_, _, want)) in A4_BREACHES.iter().enumerate() {
        let e = run(&breach(k), &l1_script()).unwrap_err();
        assert!(e.contains(want) && e.contains("A4"), "{k}: {e}");
    }
}

#[test]
fn a_missing_callback_is_skipped_and_shows_in_the_trace() {
    let no_resume = L1.replace(
        "    set_callback(table, ON_RESUME, export_addr(on_resume));\n",
        "",
    );
    assert_ne!(no_resume, L1);
    let t = run(&no_resume, &l1_script()).unwrap();
    assert!(t.contains(&Ev::Skipped("onResume")));
    // Never resumed, so never drawn.
    assert!(posts(&t).is_empty());
}

#[test]
fn finishing_an_ime_event_is_caught() {
    let bad = L1.replace(
        "if unsafe { AInputQueue_preDispatchEvent(QUEUE, e) } != 0 { continue; }",
        "unsafe { AInputQueue_preDispatchEvent(QUEUE, e); }",
    );
    assert_ne!(bad, L1);
    let e = run(&bad, &l1_script()).unwrap_err();
    assert!(e.contains("gave to the IME"), "{e}");
}

#[test]
fn an_extern_with_the_wrong_c_signature_is_caught() {
    // Experiment A: `int AInputQueue_getEvent(...)` declared as returning a 64-bit value.
    let bad = L1.replace(
        "extern fn AInputQueue_getEvent(queue: u64, out: *u64) -> i32;",
        "extern fn AInputQueue_getEvent(queue: u64, out: *u64) -> i64;",
    );
    assert_ne!(bad, L1);
    let e = run(&bad, &l1_script()).unwrap_err();
    assert!(
        e.contains("AInputQueue_getEvent") && e.contains("C signature"),
        "{e}"
    );
    // A callback whose C signature differs (an `int` focus flag taken as a u64).
    let bad = L1.replace(
        "pub fn on_focus_changed(activity: u64, has_focus: i32)",
        "pub fn on_focus_changed(activity: u64, has_focus: u64)",
    );
    let e = run(&bad, &l1_script()).unwrap_err();
    assert!(e.contains("C signature mismatch"), "{e}");
}

#[test]
fn export_addr_needs_an_export() {
    let bad = L1.replace("export_addr(on_resume)", "export_addr(draw)");
    let e = compile_library(&bad, Candidate::A).unwrap_err();
    assert!(e.msg.contains("`draw` is not exported"), "{e:?}");
    let bad = L1.replace("export_addr(on_resume)", "export_addr(nowhere)");
    let e = compile_library(&bad, Candidate::A).unwrap_err();
    assert!(e.msg.contains("not a function in scope"), "{e:?}");
    // A local named like a function is not the function.
    let bad = L1.replace(
        "    set_callback(table, ON_RESUME, export_addr(on_resume));",
        "    let on_pause = 5u64;\n    set_callback(table, ON_RESUME, export_addr(on_pause));",
    );
    let e = compile_library(&bad, Candidate::A).unwrap_err();
    assert!(e.msg.contains("is a local, not a function"), "{e:?}");
}

/// RFC-0014 §3.2: in a C library every source form that reaches C memory or calls C is
/// written inside `unsafe`: taking an address (`Volatile::at`, which lowers to `inttoptr`),
/// reading or writing through it, `addr_of` for an out-parameter, and every extern call
/// (C trusts its arguments, `u64` handles and code addresses included). `export_addr`
/// stays safe: it only yields an integer.
#[test]
fn c_library_needs_unsafe() {
    let cases = [
        (
            "    unsafe {\n        let p = Volatile<u64>::at(table + 8 * slot);\n        p.write(f);\n    }",
            "    let p = Volatile<u64>::at(table + 8 * slot);\n    p.write(f);",
            "`Volatile::at` needs `unsafe`",
        ),
        (
            "    unsafe {\n        let p = Volatile<u64>::at(table + 8 * slot);\n        p.write(f);\n    }",
            "    let p = unsafe { Volatile<u64>::at(table + 8 * slot) };\n    p.write(f);",
            "`Volatile::write` needs `unsafe` in a C library",
        ),
        (
            "let table = unsafe { Volatile<u64>::at(activity).read() };",
            "let table = unsafe { Volatile<u64>::at(activity) }.read();",
            "`Volatile::read` needs `unsafe` in a C library",
        ),
        (
            "while unsafe { AInputQueue_getEvent(QUEUE, addr_of(e)) } >= 0 {",
            "while AInputQueue_getEvent(QUEUE, addr_of(e)) >= 0 {",
            "needs `unsafe`",
        ),
        (
            "    unsafe { AInputQueue_detachLooper(queue); }",
            "    AInputQueue_detachLooper(queue);",
            "calling the C function `AInputQueue_detachLooper` needs `unsafe` in a C library",
        ),
        (
            "    unsafe {\n        AInputQueue_attachLooper(queue, ALooper_forThread(), 1, export_addr(on_input), 0u64);\n    }",
            "    AInputQueue_attachLooper(queue, 0u64, 1, 0x4141u64, 0u64);",
            "calling the C function `AInputQueue_attachLooper` needs `unsafe`",
        ),
        (
            "    unsafe { ANativeWindow_acquire(WINDOW); }",
            "    ANativeWindow_acquire(12345u64);",
            "calling the C function `ANativeWindow_acquire` needs `unsafe`",
        ),
    ];
    for (from, to, want) in cases {
        let bad = L1.replace(from, to);
        assert_ne!(bad, L1, "{from}");
        let e = compile_library(&bad, Candidate::A).unwrap_err();
        assert!(e.msg.contains(want), "{to}: {e:?}");
    }
    // `export_addr` outside `unsafe` is accepted.
    assert!(L1.contains("set_callback(table, ON_RESUME, export_addr(on_resume));"));
    module(L1);
}

/// Experiment G: an export's pointer-sized C result reaches C as a pointer or handle
/// (`onSaveInstanceState` returns `void*`), so safe code cannot forge one. Each `return`
/// of such an export produces its value inside `unsafe` (RFC-0014 §3.2).
#[test]
fn a_pointer_sized_export_result_needs_unsafe() {
    let from = "    return unsafe { 0u64 };";
    for to in ["    return 0x4141u64;", "    return 0u64;"] {
        let bad = L1.replace(from, to);
        assert_ne!(bad, L1);
        let e = compile_library(&bad, Candidate::A).unwrap_err();
        assert!(e.msg.contains("pointer-sized"), "{to}: {e:?}");
        // Not a C library: unchanged rules.
        compile_with(&bad, Candidate::A).unwrap();
    }
    // `unsafe { return …; }` is accepted too.
    let ok = L1.replace(from, "    unsafe { return 0x4141u64; }");
    compile_library(&ok, Candidate::A).unwrap();
    // An `int` result is not pointer-sized: `on_input` returns `1` from safe code.
    assert!(L1.contains("pub fn on_input(fd: i32, events: i32, data: u64) -> i32 {"));
}

/// The rules are those of a C library, not of every program with exports: compiled as an
/// ordinary module, safe `Volatile` access and integer-only extern calls stay allowed (Web
/// modules call their imports safely; embedded E7 is unchanged), and the module is not
/// marked `c_library`, so `lower_so` refuses it.
#[test]
fn the_rules_are_scoped_to_c_libraries() {
    let relaxed = L1.replace(
        "    unsafe { AInputQueue_detachLooper(queue); }",
        "    AInputQueue_detachLooper(queue);",
    );
    let m = compile_with(&relaxed, Candidate::A).unwrap();
    assert!(!m.c_library);
    assert!(compile_library(&relaxed, Candidate::A).is_err());
}

/// In a C library the host may call back into any export while an extern runs (framework
/// and looper callbacks), so an extern call touches every global any export (or
/// `export_addr` target) touches, transitively (RFC-0014 §4.3). This is RFC-0012's B3 rule
/// (`foreign_call_under_global_borrow`), which applies to every program: foreign code may
/// re-enter through an export on every target. A view of a global held across an extern
/// call is rejected when some export clears it.
#[test]
fn an_extern_call_may_reenter_exports_that_change_globals() {
    let lib = |clear: &str| {
        format!(
            "global var G: FixedVec<u32, 4> = FixedVec::new();
extern fn host_poll(t: u64) -> i32;
fn wipe() {{ {clear} }}
#[export(\"lib_clear\")]
pub fn on_clear(a: u64) {{ wipe(); }}
#[export(\"lib_read\")]
pub fn on_read(a: u64) -> i32 {{
    var r = 0i32;
    critical {{
        let s = G.as_slice();
        unsafe {{ host_poll(a); }}
        r = s[0] as i32;
    }}
    return r;
}}
"
        )
    };
    // `on_clear` (through `wipe`) clears `G` while `on_read` holds a view of it.
    let bad = lib("critical { G.clear(); }");
    let rule = |e: &onuri_interp::Diag| {
        e.extra
            .iter()
            .any(|(k, v)| *k == "rule" && v == "foreign_call_under_global_borrow")
    };
    let e = compile_library(&bad, Candidate::A).unwrap_err();
    assert!(rule(&e), "{e:?}");
    // Outside a C library too (RFC-0012 §4.7.3 B3: exports are enterable roots).
    let e = compile_with(&bad, Candidate::A).unwrap_err();
    assert!(rule(&e), "{e:?}");
    // An export that only reads `G` does not change it: accepted.
    let ok = lib("critical { let _ = G.len(); }");
    compile_library(&ok, Candidate::A).unwrap();
    // The reader itself is an export the host may re-enter: if it changes `G`, it is
    // rejected too.
    let own = ok.replace(
        "        let s = G.as_slice();",
        "        let _ = G.push(7);\n        let s = G.as_slice();",
    );
    assert_ne!(own, ok);
    let e = compile_library(&own, Candidate::A).unwrap_err();
    assert!(rule(&e), "{e:?}");
}
