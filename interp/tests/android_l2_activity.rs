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

/// The A7 rule in `check` (spec/ir-v0.md section 5, ADR-0026 decision 3): UI-only code (a
/// `#[cap(ui_thread)]` function or extern, or the `#[entry]` function) is called only from code
/// that runs on the UI thread. A helper reached only from UI code needs no mark; code an
/// any-thread root reaches (an export without `ui_thread`, a thread start) is rejected, with
/// the error at the user's own call.
#[test]
fn a7_ui_thread_calls_are_checked() {
    let lib = |body: &str, caller: &str| {
        let src = format!(
            "#[cap(ui_thread)] extern fn ui_only(x: u64);\n\
             #[cap(ui_thread)] fn draw() {{ unsafe {{ ui_only(1u64); }} }}\n\
             fn helper() {{ {body} }}\n\
             {caller} #[export(\"cb\")] pub fn cb() {{ helper(); }}\n"
        );
        let m = compile_library(&src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
        check(&m).map(|_| ()).map_err(|ds| ds[0].to_json())
    };
    let ui = "#[cap(ui_thread)]";
    // Reached only from UI code: accepted without a mark.
    for body in ["", "draw();", "unsafe { ui_only(2u64); }", "cb();"] {
        lib(body, ui).unwrap_or_else(|e| panic!("{body}: {e}"));
    }
    // Reached from an export any thread may call: rejected at the helper's call.
    let e = lib("draw();", "").unwrap_err();
    assert!(
        e.contains("calls `draw`, which is `#[cap(ui_thread)]`")
            && e.contains("from `helper`")
            && e.contains("(A7)"),
        "{e}"
    );
    let e = lib("unsafe { ui_only(2u64); }", "").unwrap_err();
    assert!(
        e.contains("calls `ui_only`, which is `#[cap(ui_thread)]`"),
        "{e}"
    );
    // `#[entry]` is the main thread (RFC-0012 4.7.3): it may call UI code.
    let src = "#[cap(ui_thread)] fn draw() {}\n#[entry] fn main() { draw(); }\n";
    let m = onuri_interp::front::compile_with(src, Candidate::A).unwrap();
    check(&m).unwrap();
}

const SURFACE: &str = "#[cap(ui_thread)] extern fn ui_rel(w: u64);\n\
#[cap(ui_thread)] extern fn ui_only(x: u32);\n\
#[drop(release)] resource struct Surface { window: u64 }\n\
#[cap(ui_thread)] fn release(s: Surface) { unsafe { ui_rel(s.window); } }\n";

fn lib_check(src: &str) -> Result<(), String> {
    let m = compile_library(&format!("{SURFACE}{src}"), Candidate::A)
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
    check(&m).map(|_| ()).map_err(|ds| {
        ds.iter()
            .map(|d| d.to_json())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// Review of #154, B1: compiler-generated code (drop glue of a nested resource, of an
/// `Option` and of a `Vec`; `main.body` of a `Result` entry) inherits the UI context of the
/// user code that reaches it.
#[test]
fn a7_generated_code_inherits_the_callers_context() {
    lib_check(
        "resource struct Pair { a: Surface, b: Surface }\n\
         #[cap(ui_thread)] #[export(\"f\")] pub fn f() { let p = Pair { a: Surface { window: 1u64 }, b: Surface { window: 2u64 } }; }\n",
    )
    .unwrap();
    lib_check(
        "#[cap(ui_thread)] #[export(\"f\")] pub fn f() { let o: Option<Surface> = Some(Surface { window: 1u64 }); }\n",
    )
    .unwrap();
    lib_check(
        "#[cap(ui_thread)] #[export(\"f\")] pub fn f() { var v: Vec<Surface> = Vec::new(); v.push(Surface { window: 1u64 }); }\n",
    )
    .unwrap();
    let src = format!(
        "{SURFACE}#[entry] fn main() -> Result<u32, u32> {{ unsafe {{ ui_only(1u32); }} return Ok(0u32); }}\n"
    );
    let m = onuri_interp::front::compile_with(&src, Candidate::A)
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
    check(&m).unwrap();
}

/// B1's must-reject: an export any thread may call drops an `Option<Surface>`, whose drop
/// glue releases the surface with a UI-only call. The error is at the user's function, not
/// inside the glue.
#[test]
fn a7_a_background_drop_of_ui_resources_is_rejected_at_the_user_site() {
    let e = lib_check(
        "#[export(\"bg\")] pub fn bg() {\n    let o: Option<Surface> = Some(Surface { window: 1u64 });\n}\n",
    )
    .unwrap_err();
    assert!(
        e.contains("from `bg`")
            && e.contains("compiler-generated")
            && e.contains("\"fn\": \"@bg\"")
            && !e.contains("\"line\": 0"),
        "{e}"
    );
}

/// Review of #154, N2: the entry function is the UI thread's own code; an export any thread
/// may call cannot run it.
#[test]
fn a7_the_entry_is_not_callable_from_background_code() {
    let src = format!(
        "{SURFACE}#[entry] fn main() {{ unsafe {{ ui_only(1u32); }} }}\n#[export(\"bg\")] pub fn bg() {{ main(); }}\n"
    );
    let m = onuri_interp::front::compile_with(&src, Candidate::A)
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
    let e = check(&m).unwrap_err()[0].to_json();
    assert!(
        e.contains("calls `main`") && e.contains("`#[entry]`"),
        "{e}"
    );
}
