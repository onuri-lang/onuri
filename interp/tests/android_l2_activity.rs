//! Android L2 in the NativeActivity form (litmus/android/l2-activity.onu) on the interpreter,
//! through `host.native_activity`: the reference trace for criterion 1b's L2, which
//! `cg-a64/tests/android_so.rs` (a64-sim) and `cg-a64/tests/android_native.rs` (the native
//! test host) compare the `.so` against. A background thread computes a color; the result
//! is posted to the UI thread through a pipe the UI looper watches, and drawn.

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_library};
use onuri_interp::interp::Machine;
use onuri_interp::ir::Module;
use onuri_interp::native_activity::{
    Ev, NativeActivityHost, Script, l2_destroy_while_pending_script,
    l2_destroy_with_undelivered_result_script, l2_script,
};

const L2: &str = include_str!("../../litmus/android/l2-activity.onu");

fn module(src: &str) -> Module {
    let m = compile_library(src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    assert!(m.c_library);
    check(&m).unwrap();
    m
}

fn run(src: &str, script: &Script) -> Result<Vec<Ev>, String> {
    let m = module(src);
    let mut vm = Machine::new(&m, NativeActivityHost::new()).unwrap();
    let r = onuri_interp::native_activity::drive(&mut vm, script);
    assert_eq!(vm.stats.heap_ops, 0);
    // A6: no runtime to initialize.
    assert_eq!(vm.stats.runtime_steps, 0);
    r.map(|()| vm.host.world.trace)
}

/// The color job `job` computes (the litmus's `shade`).
pub fn shade(job: u64) -> u32 {
    let mut h = (job as u32).wrapping_mul(2654435761).wrapping_add(12345);
    for _ in 0..512 {
        h ^= h << 13;
        h ^= h >> 17;
        h ^= h << 5;
    }
    0xff00_0000 | (h & 0x00ff_ffff)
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
fn l2_draws_the_background_result_on_the_ui_thread() {
    let t = run(L2, &l2_script()).unwrap();
    let black = 0xff00_0000;
    assert_eq!(
        posts(&t),
        vec![
            (1, black),
            (1, shade(1)),
            (1, shade(2)),
            // Job 3's result came while paused: drawn on resume.
            (1, shade(3)),
            // Job 4's came with no window: drawn when window 2 is created, and on redraw.
            (2, shade(4)),
            (2, shade(4)),
            (2, shade(5)),
        ]
    );
}

#[test]
fn l2_destroy_variants_leave_nothing() {
    for script in [
        l2_destroy_while_pending_script(),
        l2_destroy_with_undelivered_result_script(),
    ] {
        let t = run(L2, &script).unwrap();
        // The thread ran (inside the join, or before onDestroy) and was joined; its
        // result was never drawn.
        assert!(t.contains(&Ev::Joined(1)), "{t:?}");
        assert!(
            !t.iter().any(|e| matches!(e, Ev::FdCallback { .. })),
            "{t:?}"
        );
        assert_eq!(posts(&t), vec![(1, 0xff00_0000)]);
    }
}

/// The A7 rule in `check` (spec/ir-v0.md section 5): a `#[cap(ui_thread)]` function or extern
/// is called only from `ui_thread` code or the `#[entry]` function (the main thread).
#[test]
fn a7_ui_thread_calls_are_checked() {
    let lib = |body: &str| {
        let src = format!(
            "#[cap(ui_thread)] extern fn ui_only(x: u64);\n\
             #[cap(ui_thread)] fn draw() {{ unsafe {{ ui_only(1u64); }} }}\n\
             fn helper() {{ {body} }}\n\
             #[cap(ui_thread)] #[export(\"cb\")] pub fn cb() {{ helper(); }}\n"
        );
        let m = compile_library(&src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
        check(&m).map_err(|ds| ds[0].to_json())
    };
    lib("").unwrap();
    let e = lib("draw();").unwrap_err();
    assert!(
        e.contains("calls `draw`, which is `#[cap(ui_thread)]`") && e.contains("(A7)"),
        "{e}"
    );
    let e = lib("unsafe { ui_only(2u64); }").unwrap_err();
    assert!(
        e.contains("calls `ui_only`, which is `#[cap(ui_thread)]`"),
        "{e}"
    );
    // A `ui_thread` export is UI code too: calling it from code that is not is an error.
    let e = lib("cb();").unwrap_err();
    assert!(e.contains("calls `cb`"), "{e}");
    // `#[entry]` is the main thread (RFC-0012 4.7.3): it may call UI code.
    let src = "#[cap(ui_thread)] fn draw() {}\n#[entry] fn main() { draw(); }\n";
    let m = onuri_interp::front::compile_with(src, Candidate::A).unwrap();
    check(&m).unwrap();
}
