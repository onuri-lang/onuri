//! ADR-0001 graduation criterion 3: the capability check accepts the L1 litmus program of each
//! core domain (embedded, server, Android, AI/GPU) and rejects, per domain, a realistic variant
//! that breaks the capability the program declares.

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::ir::{Module, Op};

const EMBEDDED: &str = include_str!("../../litmus/embedded/l1-blink.onu");
const SERVER_A: &str = include_str!("../../litmus/server/l1-http.a.onu");
const ANDROID_A: &str = include_str!("../../litmus/android/l1-touch.a.onu");
const GPU_A: &str = include_str!("../../litmus/ai-gpu/l1-matmul.a.onu");
const GPU_B: &str = include_str!("../../litmus/ai-gpu/l1-matmul.b.onu");

fn compile(src: &str, cand: Candidate) -> Module {
    compile_with(src, cand).unwrap_or_else(|d| panic!("{}", d.to_json()))
}

/// `src` with `from` replaced by `to`; fails if `from` is not in `src`.
fn edit(src: &str, from: &str, to: &str) -> String {
    assert!(src.contains(from), "variant anchor not found: {from:?}");
    src.replacen(from, to, 1)
}

/// The variant must fail the check with a capability error for `cap` in `func`.
fn rejects(m: &Module, cap: &str, func: &str) {
    let errs = check(m).expect_err("violating variant was accepted");
    assert!(
        errs.iter().any(|d| d.kind == "capability"
            && d.extra.contains(&("cap", cap.into()))
            && d.extra.contains(&("fn", func.into()))),
        "no `{cap}` error in `{func}`: {:?}",
        errs.iter().map(|d| d.to_json()).collect::<Vec<_>>()
    );
}

fn allocates(m: &Module, func: &str) -> bool {
    m.func(func)
        .unwrap()
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .any(|i| matches!(i.op, Op::HeapAlloc(_)))
}

#[test]
fn accepts_the_four_litmus_programs() {
    // Embedded L1 has no references, so one source serves every candidate.
    for src in [EMBEDDED, SERVER_A, ANDROID_A, GPU_A] {
        let m = compile(src, Candidate::A);
        check(&m)
            .unwrap_or_else(|e| panic!("{:?}", e.iter().map(|d| d.to_json()).collect::<Vec<_>>()));
    }
}

// Embedded (E1, E2): the timer interrupt logs each tick through an allocating helper.
// Candidate A has no heap construct, so the variant uses candidate C's reference-counted class.
#[test]
fn embedded_rejects_an_interrupt_handler_calling_an_unmarked_allocating_fn() {
    let src = edit(
        EMBEDDED,
        "    flag.store(!flag.load());\n",
        "    flag.store(!flag.load());\n    log_tick();\n",
    ) + "mod log { #![memory(rc)] class Tick { n: u32 } fn log_tick() { let t = Tick { n: 1u32 }; } }\n";
    let m = compile(&src, Candidate::C);
    assert!(allocates(&m, "@log_tick"));
    rejects(&m, "no_heap", "@on_tick");
}

// Server: the `no_heap` request handler calls an access logger that is not `no_heap`.
#[test]
fn server_rejects_a_heap_capable_call_in_the_request_handler() {
    let src = edit(
        SERVER_A,
        "    respond(c, 200, id);\n}",
        "    access_log(id);\n    respond(c, 200, id);\n}\n\nextern fn log_write(id: u32);\nfn access_log(id: u32) { log_write(id); }",
    );
    rejects(&compile(&src, Candidate::A), "no_heap", "@serve");
}

// Android: the `no_heap` draw path calls a helper that is not `no_heap`.
#[test]
fn android_rejects_a_heap_capable_call_in_the_draw_path() {
    let src = edit(
        ANDROID_A,
        "fn draw(s: &Surface, color: u32) { ui_fill(s.id, color); }",
        "fn draw(s: &Surface, color: u32) { trace_frame(color); ui_fill(s.id, color); }\n\nextern fn trace_write(c: u32);\nfn trace_frame(c: u32) { trace_write(c); }",
    );
    rejects(&compile(&src, Candidate::A), "no_heap", "@draw");
}

// AI/GPU (G1): the kernel calls a recursive helper, even a bounded one.
#[test]
fn gpu_rejects_recursion_in_a_kernel() {
    let src = edit(
        GPU_A,
        "    var acc = 0.0f32;\n",
        "    var acc = 0.0f32;\n    let d = depth(3u32);\n",
    ) + "#[cap(gpu)] #[bound(4)] fn depth(x: u32) -> u32 { if x == 0 { return 0; } return depth(x - 1) + 1; }\n";
    rejects(&compile(&src, Candidate::A), "gpu", "@depth");
}

// AI/GPU (G1): the kernel calls a helper that allocates (candidate C class, as for embedded).
#[test]
fn gpu_rejects_a_kernel_calling_an_unmarked_allocating_fn() {
    let src = edit(
        GPU_B,
        "    var acc = 0.0f32;\n",
        "    var acc = 0.0f32;\n    note();\n",
    ) + "mod log { #![memory(rc)] class Note { n: u32 } fn note() { let t = Note { n: 1u32 }; } }\n";
    let m = compile(&src, Candidate::C);
    assert!(allocates(&m, "@note"));
    rejects(&m, "gpu", "@matmul");
}
