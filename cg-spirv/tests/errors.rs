//! Everything outside cg-spirv's subset is a compile error `unsupported_spirv` naming the
//! instruction and the function: never a host fallback (G1, the VALUES red flag; ADR-0025
//! 5e). One program per rejected class, and the attack list of the first cg-spirv PR.

mod common;

use common::{module, spirv_val};
use onuri_interp::front::{Candidate, compile_with};

/// A kernel `@k` with these parameters and body (the body ends the function).
fn kernel(params: &str, body: &str) -> String {
    format!(
        "onuri.ir 0\ncap(gpu)\nhandler(kernel)\nfn @k({params}) -> unit {{\n^entry:\n{body}}}\n"
    )
}

const OUT: &str = "%out: ptr<i32, global>, %v: i32";

/// Lowers `src` and expects `unsupported_spirv` naming `inst` (and `@k`), with `why` in the
/// message.
fn rejects(src: &str, inst: &str, why: &str) {
    let m = module(src);
    let e = cg_spirv::lower(&m, &cg_spirv::Options::default())
        .err()
        .unwrap_or_else(|| panic!("lowered, but should reject `{inst}`:\n{src}"));
    assert_eq!(e.kind, cg_spirv::UNSUPPORTED, "{}", e.to_json());
    assert!(
        e.extra.contains(&("inst", inst.to_string())),
        "wanted inst {inst}: {}",
        e.to_json()
    );
    assert!(e.msg.contains(why), "wanted `{why}`: {}", e.to_json());
}

/// Lowers `src` (it must lower) and runs `spirv-val` on it when available.
fn lowers(name: &str, src: &str) -> Vec<u32> {
    let w = cg_spirv::lower(&module(src), &cg_spirv::Options::default())
        .unwrap_or_else(|e| panic!("{name}: {}", e.to_json()));
    if let Some(r) = spirv_val(name, &w) {
        r.unwrap();
    }
    w
}

fn store_v(op: &str) -> String {
    format!(
        "    %z = const u32 0\n    %p = elem.addr %out, %z\n    %r = {op}\n    store %p, %r\n    ret\n"
    )
}

#[test]
fn traps_are_unsupported_until_rfc_a() {
    rejects(
        &kernel(OUT, &store_v("add.trap %v, %v")),
        "add.trap",
        "RFC-A item 3",
    );
    rejects(
        &kernel(OUT, &store_v("mul.trap %v, %v")),
        "mul.trap",
        "RFC-A item 3",
    );
    rejects(
        &kernel(OUT, &store_v("sub.trap %v, %v")),
        "sub.trap",
        "RFC-A item 3",
    );
    // Division traps on a zero divisor; only a constant divisor that cannot trap lowers.
    rejects(
        &kernel(OUT, &store_v("div.wrap %v, %v")),
        "div.wrap",
        "not a constant",
    );
    rejects(
        &kernel(OUT, &store_v("rem.wrap %v, %v")),
        "rem.wrap",
        "not a constant",
    );
    let c = |c: &str, op: &str| {
        format!(
            "    %c = const i32 {c}\n    %z = const u32 0\n    %p = elem.addr %out, %z\n    %r = {op} %v, %c\n    store %p, %r\n    ret\n"
        )
    };
    rejects(&kernel(OUT, &c("0", "div.wrap")), "div.wrap", "constant 0");
    rejects(&kernel(OUT, &c("0", "rem.trap")), "rem.trap", "constant 0");
    rejects(
        &kernel(OUT, &c("-1", "div.trap")),
        "div.trap",
        "minimum value",
    );
    // ...while these never trap and lower.
    lowers("div_wrap_m1", &kernel(OUT, &c("-1", "div.wrap")));
    lowers("rem_trap_m1", &kernel(OUT, &c("-1", "rem.trap")));
    lowers("div_trap_7", &kernel(OUT, &c("7", "div.trap")));
    // Shifts trap on an amount not below the width.
    rejects(&kernel(OUT, &store_v("shl %v, %v")), "shl", "below 32");
    rejects(&kernel(OUT, &c("32", "shl")), "shl", "below 32");
    rejects(&kernel(OUT, &c("-1", "shr")), "shr", "below 32");
    lowers("shr_31", &kernel(OUT, &c("31", "shr")));
    rejects(
        &kernel(
            OUT,
            "    %z = const u32 0\n    bounds.check %z, %z\n    ret\n",
        ),
        "bounds.check",
        "RFC-A item 3",
    );
    rejects(&kernel(OUT, "    trap 3\n"), "trap", "RFC-A item 3");
}

#[test]
fn floats_follow_the_exactness_rule() {
    let f = "%out: ptr<f32, global>, %x: f32";
    let st = |op: &str| store_v(op);
    rejects(
        &kernel(f, &st("fdiv %x, %x")),
        "fdiv",
        "not correctly rounded",
    );
    rejects(
        &kernel(
            OUT.replace("%v: i32", "%x: f32").as_str(),
            &st("fcvt.i32 %x"),
        ),
        "fcvt.i32",
        "traps on NaN",
    );
    // The allowed operations lower with NoContraction and the two execution modes.
    lowers("fmul", &kernel(f, &st("fmul %x, %x")));
}

#[test]
fn types_and_parameters_outside_the_subset() {
    rejects(
        &kernel("%out: ptr<i64, global>", "    ret\n"),
        "kernel parameter",
        "`%out: ptr<i64, global>`",
    );
    rejects(
        &kernel("%b: bool", "    ret\n"),
        "kernel parameter",
        "`%b: bool`",
    );
    // G2: a kernel buffer is `global`; the frontend's `private` buffers wait for RFC-A.
    rejects(
        &kernel("%out: ptr<i32, private>", "    ret\n"),
        "kernel parameter",
        "RFC-A item 1",
    );
    rejects(
        &kernel("%out: ptr<i32, host>", "    ret\n"),
        "kernel parameter",
        "G2",
    );
    rejects(
        &kernel(OUT, "    %c = const i64 1\n    ret\n"),
        "const",
        "32-bit scalars only",
    );
    rejects(
        &kernel(OUT, "    %s = gpu.shared_alloc [[i32; 2]; 2]\n    ret\n"),
        "gpu.shared_alloc",
        "one-dimensional",
    );
    rejects(
        &kernel(
            OUT,
            "    %c = const i32 1\n    %t = trunc.i16 %c\n    ret\n",
        ),
        "trunc.i16",
        "narrower",
    );
    // A pointer as a block parameter: SPIR-V's logical addressing has no pointer variable.
    rejects(
        &kernel(OUT, "    br ^b(%out)\n^b(%q: ptr<i32, global>):\n    ret\n"),
        "block parameter",
        "logical addressing",
    );
    // An access to a whole array object.
    rejects(
        &kernel(
            OUT,
            "    %s = stack.alloc [i32; 4]\n    %t = stack.alloc [i32; 4]\n    %z = const u32 0\n    %n = const u32 4\n    copy.bytes %s, %t, %n\n    ret\n",
        ),
        "copy.bytes",
        "subset",
    );
}

#[test]
fn atomics_map_scopes_exactly_or_are_rejected() {
    let at = |order: &str, scope: &str| {
        kernel(
            "%out: ptr<u32, global>",
            &format!(
                "    %z = const u32 0\n    %p = elem.addr %out, %z\n    %one = const u32 1\n    %o = atomic.rmw add %p, %one, {order}, {scope}\n    ret\n"
            ),
        )
    };
    // G7: Vulkan has no CrossDevice scope.
    rejects(&at("relaxed", "system"), "atomic.rmw add", "RFC-A item 8");
    rejects(
        &kernel(
            "%out: ptr<f32, global>",
            "    %z = const u32 0\n    %p = elem.addr %out, %z\n    %one = const f32 1.0\n    %o = atomic.rmw add %p, %one, relaxed, device\n    ret\n",
        ),
        "atomic.rmw add",
        "VK_EXT_shader_atomic_float",
    );
    rejects(
        &kernel(
            "%out: ptr<u32, global>",
            "    %z = const u32 0\n    %p = elem.addr %out, %z\n    %o = atomic.load %p, acquire, device\n    ret\n",
        ),
        "atomic.load",
        "does not keep the order and scope",
    );
    // An atomic on a stack slot (Function storage) has no Vulkan meaning.
    rejects(
        &kernel(
            "%out: ptr<u32, global>",
            "    %s = stack.alloc u32\n    %one = const u32 1\n    %o = atomic.rmw add %s, %one, relaxed, workgroup\n    ret\n",
        ),
        "atomic.rmw add",
        "buffer or shared memory",
    );
    for o in ["relaxed", "acquire", "release", "acq_rel", "seq_cst"] {
        for s in ["workgroup", "device"] {
            lowers(&format!("atomic_{o}_{s}"), &at(o, s));
        }
    }
}

#[test]
fn calls_switches_and_heap_are_rejected() {
    let src = "onuri.ir 0
cap(gpu)
fn @h(%x: i32) -> i32 {
^entry(%x: i32):
    ret %x
}
cap(gpu)
handler(kernel)
fn @k(%out: ptr<i32, global>, %v: i32) -> unit {
^entry:
    %r = call @h(%v)
    ret
}
";
    rejects(src, "call", "only kernel bodies");
    rejects(
        &kernel(OUT, "    switch %v, ^d, 1: ^d\n^d:\n    ret\n"),
        "switch",
        "cond_br",
    );
    // heap use is rejected by the capability checker before lowering (G1).
    let e = cg_spirv::lower(
        &module(&kernel(OUT, "    %h = heap.alloc i32\n    ret\n")),
        &cg_spirv::Options::default(),
    )
    .unwrap_err();
    assert_eq!(e.kind, "capability", "{}", e.to_json());
}

/// Issue #115: a const table and a text literal (like every global) are host memory. The
/// verifier and the interpreter accept a kernel that reads one (the interpreter's GPU host
/// shares the host's memory), so the backend must refuse the address: a lowered kernel never
/// reads a host address (G2). The same table in device memory (a stack slot) lowers.
#[test]
fn host_rodata_and_globals_are_refused_in_kernels_issue_115() {
    const P: &str = "%out: ptr<i32, global>, %a: ptr<u32, global>";
    let with = |decl: &str, body: &str| {
        format!(
            "onuri.ir 0\n{decl}\ncap(gpu)\nhandler(kernel)\nfn @k({P}) -> unit {{\n^entry:\n{body}}}\n"
        )
    };
    let read = |elem: &str| {
        format!(
            "    %t = global.addr @T\n    %l = gpu.local_id 0\n    %pa = elem.addr %a, %l\n    %x = load %pa\n    %c3 = const u32 3\n    %i = and %x, %c3\n    %p = elem.addr %t, %i\n    %v = load %p\n{elem}    %po = elem.addr %out, %l\n    store %po, %v\n    ret\n"
        )
    };
    let why = "host address is never valid on the device (G2, issue #115)";
    // A typed const table (`const T: [i32; 4]` in the frontend).
    let table = with("rodata @T: [i32; 4] = [10, -20, 30, -40]", &read(""));
    // Today the verifier accepts it and the interpreter runs it: only the backend refuses.
    let m = module(&table);
    onuri_interp::check::check(&m).unwrap_or_else(|e| panic!("{}", e[0].to_json()));
    rejects(&table, "global.addr", why);
    // A text literal's bytes.
    let text = with(
        "rodata @T: [u8; 4] = b\"abcd\"",
        "    %t = global.addr @T\n    ret\n",
    );
    rejects(&text, "global.addr", why);
    // The address alone is refused, also when nothing is read through it.
    rejects(
        &with(
            "rodata @T: [i32; 4] = [10, -20, 30, -40]",
            "    %t = global.addr @T\n    ret\n",
        ),
        "global.addr",
        why,
    );

    // The positive counterpart: the table as device memory, filled from constants.
    let mut body = String::from("    %t = stack.alloc [i32; 4]\n");
    for (k, v) in [10, -20, 30, -40].iter().enumerate() {
        body += &format!(
            "    %k{k} = const u32 {k}\n    %e{k} = const i32 {v}\n    %q{k} = elem.addr %t, %k{k}\n    store %q{k}, %e{k}\n"
        );
    }
    body += "    %l = gpu.local_id 0\n    %pa = elem.addr %a, %l\n    %x = load %pa\n    %c3 = const u32 3\n    %i = and %x, %c3\n    %p = elem.addr %t, %i\n    %v = load %p\n    %po = elem.addr %out, %l\n    store %po, %v\n    ret\n";
    let device = with("", &body);
    lowers("table_in_device_memory", &device);
    // Both forms mean the same on the interpreter, so the refusal loses no meaning.
    let run = |src: &str| {
        common::interp(&common::corpus::Case {
            name: "issue_115".into(),
            src: src.into(),
            kernel: "k",
            args: vec![
                common::corpus::A::Buf(vec![0; 8]),
                common::corpus::A::Buf(vec![0, 1, 2, 3, 7, 6, 5, 4]),
            ],
            groups: [1, 1],
            size: [8, 1],
        })
        .unwrap()
    };
    assert_eq!(run(&table), run(&device));
    assert_eq!(
        run(&device)[0],
        [10, -20, 30, -40, -40, 30, -20, 10].map(|v: i32| v as u32)
    );
}

/// Two shapes a structured source program can have that `cfg` refuses today (found by the
/// `gpu` profile of `irsmith`, ADR-0033 decision 3; tracked in issue #173). A refusal is a
/// compile error, never a wrong module; the profile avoids both shapes until they lower. When
/// one starts to lower, move it to the corpus and let the profile make it.
#[test]
fn structured_shapes_that_are_still_refused() {
    // A `return` inside one arm of a selection whose arms otherwise join.
    let ret_in_arm = kernel(
        OUT,
        "    %z = const i32 0\n    %c = lt %v, %z\n    cond_br %c, ^t, ^e\n^t:\n    br ^j\n^e:\n    %d = gt %v, %z\n    cond_br %d, ^r, ^k\n^r:\n    ret\n^k:\n    br ^j\n^j:\n    ret\n",
    );
    rejects(
        &ret_in_arm,
        "control flow",
        "a join of two constructs that do not nest",
    );
    // A loop with both a `break` and a `return` in its body, in either order.
    let loop_with = |first: &str, second: &str| {
        kernel(
            OUT,
            &format!(
                "    %z = const u32 0\n    %zi = const i32 0\n    %q = eq %v, %zi\n    %q2 = lt %v, %zi\n    br ^h(%z)\n^h(%i: u32):\n    %n = const u32 4\n    %c = lt %i, %n\n    cond_br %c, ^b, ^x\n^b:\n    %one = const u32 1\n    %i1 = add.wrap %i, %one\n    cond_br %q, {first}, ^k\n^k:\n    cond_br %q2, {second}, ^k2\n^r:\n    ret\n^k2:\n    br ^h(%i1)\n^x:\n    ret\n"
            ),
        )
    };
    for (first, second) in [("^x", "^r"), ("^r", "^x")] {
        rejects(
            &loop_with(first, second),
            "control flow",
            "a block entered from two constructs",
        );
    }
    // Each alone lowers: the loop with only the `break`, and with only the `return`.
    lowers("loop_break_only", &loop_with("^x", "^k2"));
    lowers("loop_return_only", &loop_with("^r", "^k2"));
}

#[test]
fn unstructurable_control_flow_is_rejected() {
    // An irreducible cycle: ^a and ^b are both entered from the entry.
    let irreducible = kernel(
        OUT,
        "    %c = const bool true\n    cond_br %c, ^a, ^b\n^a:\n    cond_br %c, ^b, ^x\n^b:\n    cond_br %c, ^a, ^x\n^x:\n    ret\n",
    );
    rejects(&irreducible, "control flow", "irreducible");
    // A loop that leaves to two places that both continue the kernel.
    let two_exits = kernel(
        OUT,
        "    %z = const i32 0\n    br ^h(%z)\n^h(%i: i32):\n    %c = lt %i, %v\n    cond_br %c, ^b, ^x1\n^b:\n    %one = const i32 1\n    %i1 = add.wrap %i, %one\n    %d = eq %i1, %v\n    cond_br %d, ^x2, ^h(%i1)\n^x1:\n    br ^m\n^x2:\n    br ^m\n^m:\n    ret\n",
    );
    rejects(&two_exits, "control flow", "2 exits");
    // A block shared by the arms of two different selections.
    let shared_join = kernel(
        OUT,
        "    %c = lt %v, %v\n    cond_br %c, ^a, ^b\n^a:\n    cond_br %c, ^q, ^m\n^b:\n    cond_br %c, ^q, ^m\n^q:\n    br ^m\n^m:\n    ret\n",
    );
    rejects(&shared_join, "control flow", "two constructs");
}

#[test]
fn barriers_must_be_provably_uniform() {
    let gid = "    %l = gpu.local_id 0\n";
    // Under a branch on the local id.
    rejects(
        &kernel(
            OUT,
            &format!(
                "{gid}    %z = const u32 0\n    %c = eq %l, %z\n    cond_br %c, ^a, ^m\n^a:\n    gpu.barrier\n    br ^m\n^m:\n    ret\n"
            ),
        ),
        "gpu.barrier",
        "G3",
    );
    // After a divergent early return.
    rejects(
        &kernel(
            OUT,
            &format!(
                "{gid}    %z = const u32 0\n    %c = eq %l, %z\n    cond_br %c, ^r, ^m\n^r:\n    ret\n^m:\n    gpu.barrier\n    ret\n"
            ),
        ),
        "gpu.barrier",
        "G3",
    );
    // In a loop with a divergent `break`, though the barrier itself is outside the branch.
    rejects(
        &kernel(
            OUT,
            &format!(
                "{gid}    %z = const u32 0\n    br ^h(%z)\n^h(%i: u32):\n    gpu.barrier\n    %c = eq %i, %l\n    cond_br %c, ^x, ^n\n^n:\n    %one = const u32 1\n    %i1 = add.wrap %i, %one\n    br ^h(%i1)\n^x:\n    ret\n"
            ),
        ),
        "gpu.barrier",
        "G3",
    );
    // A loop count read from a buffer (another invocation may have written it).
    rejects(
        &kernel(
            "%out: ptr<u32, global>",
            "    %z = const u32 0\n    %p = elem.addr %out, %z\n    %n = load %p\n    br ^h(%z)\n^h(%i: u32):\n    %c = lt %i, %n\n    cond_br %c, ^b, ^x\n^b:\n    gpu.barrier\n    %one = const u32 1\n    %i1 = add.wrap %i, %one\n    br ^h(%i1)\n^x:\n    ret\n",
        ),
        "gpu.barrier",
        "G3",
    );
    // Accepted: after a divergent selection's merge; in a loop on a push constant; a loop
    // counter kept in a stack slot that only uniform stores write.
    lowers(
        "barrier_after_merge",
        &kernel(
            OUT,
            &format!(
                "{gid}    %z = const u32 0\n    %c = eq %l, %z\n    cond_br %c, ^a, ^m\n^a:\n    br ^m\n^m:\n    gpu.barrier\n    ret\n"
            ),
        ),
    );
    lowers(
        "barrier_in_uniform_loop",
        &kernel(
            "%out: ptr<u32, global>, %n: u32",
            "    %z = const u32 0\n    br ^h(%z)\n^h(%i: u32):\n    %c = lt %i, %n\n    cond_br %c, ^b, ^x\n^b:\n    gpu.barrier\n    %one = const u32 1\n    %i1 = add.wrap %i, %one\n    br ^h(%i1)\n^x:\n    ret\n",
        ),
    );
    lowers(
        "barrier_slot_counter",
        &kernel(
            "%out: ptr<u32, global>, %n: u32",
            "    %s = stack.alloc u32\n    %z = const u32 0\n    store %s, %z\n    br ^h\n^h:\n    %i = load %s\n    %c = lt %i, %n\n    cond_br %c, ^b, ^x\n^b:\n    gpu.barrier\n    %one = const u32 1\n    %i1 = add.wrap %i, %one\n    store %s, %i1\n    br ^h\n^x:\n    ret\n",
        ),
    );
    // The same slot written once under a divergent branch is no longer uniform.
    rejects(
        &kernel(
            "%out: ptr<u32, global>, %n: u32",
            &format!(
                "    %s = stack.alloc u32\n{gid}    %z = const u32 0\n    store %s, %z\n    %d = eq %l, %z\n    cond_br %d, ^w, ^h\n^w:\n    store %s, %n\n    br ^h\n^h:\n    %i = load %s\n    %c = lt %i, %n\n    cond_br %c, ^b, ^x\n^b:\n    gpu.barrier\n    %one = const u32 1\n    %i1 = add.wrap %i, %one\n    store %s, %i1\n    br ^h\n^x:\n    ret\n"
            ),
        ),
        "gpu.barrier",
        "G3",
    );
}

#[test]
fn constant_out_of_bounds_index_is_a_compile_error() {
    for (ix, ok) in [("15", true), ("16", false), ("-1", false)] {
        let src = kernel(
            OUT,
            &format!(
                "    %s = gpu.shared_alloc [i32; 16]\n    %c = const i32 {ix}\n    %p = elem.addr %s, %c\n    store %p, %v\n    ret\n"
            ),
        );
        if ok {
            lowers("shared_index_15", &src);
        } else {
            rejects(&src, "elem.addr", "outside the 16-element object");
        }
    }
    // A step off a scalar object: the verifier already rejects it, before lowering.
    let e = cg_spirv::lower(
        &module(&kernel(OUT, "    %s = stack.alloc i32\n    %one = const u32 1\n    %p = elem.addr %s, %one\n    store %p, %v\n    ret\n")),
        &cg_spirv::Options::default(),
    )
    .unwrap_err();
    assert_eq!(e.kind, "verify", "{}", e.to_json());
}

#[test]
fn the_frontends_l1_kernel_is_rejected_not_lowered_g2() {
    // The frontend gives L1's buffers `ptr<f32, private>` (G2) and uses `add.trap` and
    // `bounds.check`; until RFC-A, cg-spirv refuses it rather than lowering it wrongly.
    let src = include_str!("../../litmus/ai-gpu/l1-matmul.a.onu");
    let m = compile_with(src, Candidate::A).unwrap();
    let e = cg_spirv::lower(
        &m,
        &cg_spirv::Options {
            local_size: [4, 4],
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(e.kind, cg_spirv::UNSUPPORTED, "{}", e.to_json());
    assert!(e.msg.contains("private"), "{}", e.to_json());
}

#[test]
fn no_kernel_and_empty_workgroup() {
    let e = cg_spirv::lower(
        &module("onuri.ir 0\nentry\nfn @main() -> unit {\n^entry:\n    ret\n}\n"),
        &cg_spirv::Options::default(),
    )
    .unwrap_err();
    assert!(e.msg.contains("no `handler(kernel)`"), "{}", e.to_json());
    let e = cg_spirv::lower(
        &module(&kernel(OUT, "    ret\n")),
        &cg_spirv::Options {
            local_size: [0, 1],
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(e.msg.contains("must not be empty"), "{}", e.to_json());
}

#[test]
fn dynamic_out_of_bounds_is_an_interpreter_error() {
    // A dynamic index past a buffer is undefined natively (spec section 4, `elem.addr`), as on
    // every native backend; the interpreter reports it, so no oracle program can rely on it.
    use common::corpus::{A, Case};
    let src = kernel(
        "%out: ptr<i32, global>, %n: u32",
        "    %p = elem.addr %out, %n\n    %z = const i32 0\n    store %p, %z\n    ret\n",
    );
    lowers("dynamic_oob", &src);
    let c = Case {
        name: "dynamic_oob".into(),
        src,
        kernel: "k",
        args: vec![A::Buf(vec![0; 4]), A::Scalar(4)],
        groups: [1, 1],
        size: [1, 1],
    };
    assert!(common::interp(&c).is_err());
}

#[test]
fn literals_the_interpreter_refuses_are_refused() {
    // Review of #158, B1: each of these is a run-time error in the interpreter.
    for (decl, why) in [
        ("const bool 1", "not a `bool`"),
        ("const i32 3000000000", "does not fit `i32`"),
        ("const i32 -2147483649", "does not fit `i32`"),
        ("const u32 -1", "does not fit `u32`"),
        ("const u32 4294967296", "does not fit `u32`"),
        ("const i32 1.5", "not a `i32`"),
    ] {
        rejects(
            &kernel(OUT, &format!("    %c = {decl}\n    ret\n")),
            "const",
            why,
        );
    }
}

#[test]
fn more_than_32_scalar_parameters_are_refused() {
    let params: Vec<String> = (0..33).map(|k| format!("%s{k}: u32")).collect();
    rejects(
        &kernel(&params.join(", "), "    ret\n"),
        "kernel parameter",
        "holds 32",
    );
    let params: Vec<String> = (0..32).map(|k| format!("%s{k}: u32")).collect();
    lowers("push_32", &kernel(&params.join(", "), "    ret\n"));
}
