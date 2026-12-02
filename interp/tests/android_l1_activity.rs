//! Android L1 in the NativeActivity form (litmus/android/l1-activity.onu) on the interpreter,
//! through `host.native_activity`: the reference trace for criterion 1b, which
//! `cg-a64/tests/android_so.rs` compares the `.so` against on a64-sim.

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::interp::Machine;
use onuri_interp::ir::Module;
use onuri_interp::native_activity::{
    Ev, NativeActivityHost, Script, Step, destroy_while_shown_script, drive, l1_script,
};

const L1: &str = include_str!("../../litmus/android/l1-activity.onu");

const RED: u32 = 0xff00_00ff;
const GREEN: u32 = 0xff00_ff00;
const BLUE: u32 = 0xffff_0000;
const WHITE: u32 = 0xffff_ffff;

fn module(src: &str) -> Module {
    let m = compile_with(src, Candidate::A).unwrap();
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
    // Window 1: red at first, then a frame per touch; window 2 after resume keeps the color.
    assert_eq!(
        posts(&t),
        vec![
            (1, RED),
            (1, GREEN),
            (1, BLUE),
            (1, WHITE),
            (2, WHITE),
            (2, RED)
        ]
    );
    assert_eq!(t[0], Ev::Callback("onCreate"));
    assert_eq!(t[1], Ev::Log(4, "onuri".into(), "L1 created".into()));
    assert_eq!(t[2], Ev::Skipped("onStart"));
    // Every frame acquires the window and releases it again (A4).
    let acq = t.iter().filter(|e| matches!(e, Ev::Acquire(_))).count();
    let rel = t.iter().filter(|e| matches!(e, Ev::Release(_))).count();
    assert_eq!((acq, rel), (6, 6));
    // Each touch is a DOWN and an UP, both finished as handled.
    let fin = t
        .iter()
        .filter(|e| matches!(e, Ev::Finish { handled: true, .. }))
        .count();
    assert_eq!(fin, 8);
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
fn a_window_reference_kept_past_its_destroy_is_caught() {
    // Without the destructor the reference taken for a frame is never released (A4).
    let leaky = L1.replace("#[drop(release)] resource struct", "resource struct");
    assert_ne!(leaky, L1);
    let e = run(&leaky, &l1_script()).unwrap_err();
    assert!(
        e.contains("onNativeWindowDestroyed") && e.contains("A4"),
        "{e}"
    );
}

#[test]
fn a_queue_left_attached_is_caught() {
    let leaky = L1.replace("    AInputQueue_detachLooper(queue);\n", "");
    assert_ne!(leaky, L1);
    let e = run(&leaky, &l1_script()).unwrap_err();
    assert!(e.contains("still attached") && e.contains("A4"), "{e}");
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
fn export_addr_needs_an_export() {
    let bad = L1.replace("export_addr(on_resume)", "export_addr(draw)");
    let e = compile_with(&bad, Candidate::A).unwrap_err();
    assert!(e.msg.contains("`draw` is not exported"), "{e:?}");
    let bad = L1.replace("export_addr(on_resume)", "export_addr(nowhere)");
    let e = compile_with(&bad, Candidate::A).unwrap_err();
    assert!(e.msg.contains("not a function in scope"), "{e:?}");
}

/// RFC-0014 safety: every source form that reaches C memory is written inside `unsafe`.
/// Taking the address of C memory (`Volatile::at`, which lowers to `inttoptr`), the address
/// of a local for an out-parameter (`addr_of`) and an extern call that passes a raw pointer
/// are each rejected outside it. `export_addr` stays safe: it only yields an integer.
#[test]
fn c_memory_needs_unsafe() {
    let cases = [
        (
            "    unsafe {\n        let p = Volatile<u64>::at(table + 8 * slot);\n        p.write(f);\n    }",
            "    let p = Volatile<u64>::at(table + 8 * slot);\n    p.write(f);",
            "`Volatile::at` needs `unsafe`",
        ),
        (
            "let table = unsafe { Volatile<u64>::at(activity).read() };",
            "let table = Volatile<u64>::at(activity).read();",
            "`Volatile::at` needs `unsafe`",
        ),
        (
            "while unsafe { AInputQueue_getEvent(QUEUE, addr_of(e)) } >= 0 {",
            "while AInputQueue_getEvent(QUEUE, addr_of(e)) >= 0 {",
            "needs `unsafe`",
        ),
        (
            "if unsafe { ANativeWindow_lock(s.window, addr_of(b), 0u64) } != 0 { return; }",
            "if ANativeWindow_lock(s.window, addr_of(b), 0u64) != 0 { return; }",
            "needs `unsafe`",
        ),
    ];
    for (from, to, want) in cases {
        let bad = L1.replace(from, to);
        assert_ne!(bad, L1, "{from}");
        let e = compile_with(&bad, Candidate::A).unwrap_err();
        assert!(e.msg.contains(want), "{to}: {e:?}");
    }
    // `export_addr` outside `unsafe` is accepted.
    assert!(L1.contains("set_callback(table, ON_RESUME, export_addr(on_resume));"));
    module(L1);
}
