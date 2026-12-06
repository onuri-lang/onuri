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
    let read = format!(
        "    %t = global.addr @T\n{}",
        common::corpus::DEVICE_TABLE_READ
    );
    let why = "host address is never valid on the device (G2, issue #115)";
    // A typed const table (`const T: [i32; 4]` in the frontend).
    let table = with("rodata @T: [i32; 4] = [10, -20, 30, -40]", &read);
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

    // The positive counterpart: the table as device memory, filled from constants. It is a
    // corpus kernel, so the oracle runs it on a device when one is configured
    // (`tests/vulkan.rs`); here it lowers and means the same as the `rodata` form on the
    // interpreter, so the refusal loses no meaning.
    let device = common::corpus::device_table_case();
    assert_eq!(device.src.matches("stack.alloc [i32; 4]").count(), 1);
    assert!(
        table.contains(common::corpus::DEVICE_TABLE_READ)
            && device.src.contains(common::corpus::DEVICE_TABLE_READ)
    );
    lowers("table_in_device_memory", &device.src);
    let host = common::corpus::Case {
        name: "issue_115".into(),
        src: table.clone(),
        ..device.clone()
    };
    let on_device_form = common::interp(&device).unwrap();
    assert_eq!(common::interp(&host).unwrap(), on_device_form);
    assert_eq!(
        on_device_form[0],
        [10, -20, 30, -40, -40, 30, -20, 10].map(|v: i32| v as u32)
    );
}

/// cg-spirv keeps a block parameter in a `Function` variable of the parameter's type and
/// stores each block argument into it. An argument of another type would be an `OpStore` of
/// the wrong type: `spirv-val` rejects that module, and the interpreter, lavapipe and the
/// NVIDIA driver gave three different answers for one (review of #184; the reducer of
/// `tests/smith.rs` had made it). The verifier does not check these types everywhere yet, so
/// cg-spirv refuses an ill-typed kernel itself, whatever the verifier accepts.
#[test]
fn ill_typed_kernels_are_refused_whatever_the_verifier_accepts() {
    // cg-spirv's own check (`value_types` is the scan `lower` runs after the verifier) gives
    // `unsupported_spirv` with `why`; `lower` refuses the kernel too, with that error or,
    // once the verifier checks the same rule, with the verifier's.
    fn ill_typed(src: &str, inst: &str, why: &str) {
        let m = module(src);
        let e = cg_spirv::lower::value_types(m.func("@k").expect("@k"))
            .err()
            .unwrap_or_else(|| panic!("cg-spirv accepts the ill-typed `{inst}`:\n{src}"));
        assert_eq!(e.kind, cg_spirv::UNSUPPORTED, "{}", e.to_json());
        assert!(
            e.extra.contains(&("inst", inst.to_string())),
            "wanted inst {inst}: {}",
            e.to_json()
        );
        assert!(e.msg.contains(why), "wanted `{why}`: {}", e.to_json());
        assert!(
            cg_spirv::lower(&m, &cg_spirv::Options::default()).is_err(),
            "lowered:\n{src}"
        );
    }
    // A `u32` argument for a `bool` parameter, on a `br` and on each edge of a `cond_br`.
    let tail = "^j(%m: bool):\n    %r = zext.i32 %m\n    %z = const u32 0\n    %p = elem.addr %out, %z\n    store %p, %r\n    ret\n";
    let why = "ill-typed: the argument `%u: u32` for the parameter `%m: bool` of `^j`";
    ill_typed(
        &kernel(OUT, &format!("    %u = const u32 0\n    br ^j(%u)\n{tail}")),
        "br",
        why,
    );
    for edges in ["^j(%u), ^j(%t)", "^j(%t), ^j(%u)"] {
        ill_typed(
            &kernel(
                OUT,
                &format!(
                    "    %u = const u32 0\n    %t = const bool true\n    cond_br %t, {edges}\n{tail}"
                ),
            ),
            "cond_br",
            why,
        );
    }
    // The same on two edges to different blocks, and with signedness as the only difference.
    ill_typed(
        &kernel(
            OUT,
            "    %t = const bool true\n    %u = const u32 1\n    cond_br %t, ^a, ^b(%u)\n^a:\n    ret\n^b(%w: i32):\n    %z = const u32 0\n    %p = elem.addr %out, %z\n    store %p, %w\n    ret\n",
        ),
        "cond_br",
        "ill-typed: the argument `%u: u32` for the parameter `%w: i32` of `^b`",
    );
    // A loop's back edge.
    ill_typed(
        &kernel(
            OUT,
            "    %z = const u32 0\n    br ^h(%z)\n^h(%i: u32):\n    %n = const u32 4\n    %c = lt %i, %n\n    cond_br %c, ^b, ^x\n^b:\n    br ^h(%v)\n^x:\n    ret\n",
        ),
        "br",
        "ill-typed: the argument `%v: i32` for the parameter `%i: u32` of `^h`",
    );
    // A condition that is not `bool`.
    ill_typed(
        &kernel(OUT, "    cond_br %v, ^a, ^a\n^a:\n    ret\n"),
        "cond_br",
        "ill-typed: the condition `%v` is `i32`, not `bool`",
    );
    // Operands of two types, and a stored value that is not the pointee's type.
    ill_typed(
        &kernel(OUT, &store_v("add.wrap %v, %z")),
        "add.wrap",
        "ill-typed: operands of `i32` and `u32`",
    );
    ill_typed(
        &kernel(
            OUT,
            "    %z = const u32 0\n    %c = lt %v, %z\n    %p = elem.addr %out, %z\n    store %p, %v\n    ret\n",
        ),
        "lt",
        "ill-typed: operands of `i32` and `u32`",
    );
    ill_typed(
        &kernel(
            OUT,
            "    %z = const u32 0\n    %p = elem.addr %out, %z\n    store %p, %z\n    ret\n",
        ),
        "store",
        "ill-typed: a `u32` value through `ptr<i32, global>`",
    );
    ill_typed(
        &kernel(
            OUT,
            "    %z = const u32 0\n    %t = const bool false\n    %p = elem.addr %out, %z\n    store %p, %t\n    ret\n",
        ),
        "store",
        "ill-typed: a `bool` value through `ptr<i32, global>`",
    );
    ill_typed(
        &kernel(
            OUT,
            "    %z = const u32 0\n    %p = elem.addr %out, %z\n    %o = atomic.rmw add %p, %z, seq_cst, device\n    ret\n",
        ),
        "atomic.rmw add",
        "ill-typed: a `u32` value through `ptr<i32, global>`",
    );
    // The well-typed neighbour lowers.
    lowers(
        "typed_edges",
        &kernel(
            OUT,
            &format!(
                "    %t = const bool true\n    %f = const bool false\n    cond_br %t, ^j(%t), ^j(%f)\n{tail}"
            ),
        ),
    );
}

/// The two shapes of issue #173 (found by the `gpu` profile of `irsmith`, ADR-0033 decision
/// 3) lower: a `return` inside one arm of a selection whose other paths join, and a loop with
/// both a `break` and a `return`. These are the minimal kernels `cfg` refused at first; the
/// corpus has kernels of the same shapes with results (`issue_173_cases`), and the profile
/// makes both shapes.
#[test]
fn the_structured_shapes_of_issue_173_lower() {
    // A `return` inside one arm of a selection whose arms otherwise join.
    let ret_in_arm = kernel(
        OUT,
        "    %z = const i32 0\n    %c = lt %v, %z\n    cond_br %c, ^t, ^e\n^t:\n    br ^j\n^e:\n    %d = gt %v, %z\n    cond_br %d, ^r, ^k\n^r:\n    ret\n^k:\n    br ^j\n^j:\n    ret\n",
    );
    lowers("return_in_arm", &ret_in_arm);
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
        lowers("loop_break_and_return", &loop_with(first, second));
    }
    lowers("loop_break_only", &loop_with("^x", "^k2"));
    lowers("loop_return_only", &loop_with("^r", "^k2"));
    // Two joins after one branch still do not structure: the paths that do not return must
    // meet at one block.
    let two_joins = kernel(
        OUT,
        "    %z = const i32 0\n    %c = lt %v, %z\n    %d = gt %v, %z\n    cond_br %c, ^a, ^b\n^a:\n    cond_br %d, ^j1, ^j2\n^b:\n    cond_br %d, ^j1, ^j2\n^j1:\n    ret\n^j2:\n    ret\n",
    );
    rejects(&two_joins, "control flow", "");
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
    // Review of #158, B1: each of these was a run-time error in the interpreter. The IR
    // verifier now refuses them before any consumer (spec/ir-v0.md section 8, ADR-0038).
    for decl in [
        "const bool 1",
        "const i32 3000000000",
        "const i32 -2147483649",
        "const u32 -1",
        "const u32 4294967296",
        "const i32 1.5",
    ] {
        let m = module(&kernel(OUT, &format!("    %c = {decl}\n    ret\n")));
        let e = cg_spirv::lower(&m, &cg_spirv::Options::default())
            .err()
            .unwrap_or_else(|| panic!("lowered `{decl}`"));
        assert_eq!(e.kind, "verify", "{}", e.to_json());
        assert!(
            e.msg.contains("is not a literal of that type"),
            "{decl}: {}",
            e.to_json()
        );
    }
}

/// The review that led to ADR-0038: a `u32` passed to a `bool` block parameter lowered to an
/// `OpStore` of a `u32` id into a `bool` variable (`scan` only looked at the parameter being a
/// scalar), which `spirv-val` rejects and drivers run anyway: 0xfffffffd on the interpreter, 1
/// on NVIDIA, 0 on lavapipe. `check::check` runs before lowering and now refuses the module.
#[test]
fn ill_typed_block_arguments_are_refused_by_the_verifier() {
    let tail = "    %nz = zext.i32 %n\n    %z = const u32 0\n    %p = elem.addr %out, %z\n    store %p, %nz\n    ret\n";
    let bad = kernel(
        OUT,
        &format!("    %two = const u32 2\n    br ^j(%two)\n^j(%b: bool):\n    %n = not %b\n{tail}"),
    );
    let e = cg_spirv::lower(&module(&bad), &cg_spirv::Options::default())
        .expect_err("an ill-typed block argument lowered");
    assert_eq!(e.kind, "verify", "{}", e.to_json());
    assert!(
        e.msg
            .contains("block argument %two to ^j(%b): the value is u32, the parameter is bool"),
        "{}",
        e.to_json()
    );
    // The same edge with a `bool` lowers to a valid module.
    lowers(
        "bool_block_argument",
        &kernel(
            OUT,
            &format!(
                "    %t = const bool true\n    br ^j(%t)\n^j(%b: bool):\n    %n = not %b\n{tail}"
            ),
        ),
    );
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

/// The guard of the generated-kernel runs (`tests/smith.rs`, its reducer): a kernel that spins
/// in an empty block spends its step budget (the interpreter charges a cycle of blocks
/// without instructions, ADR-0042), or reaches its wall-clock limit when the budget is out of
/// reach: an error, not a hang, and the run has ended. Any number of such runs leaves the
/// guard working (it used to refuse every run after four it had given up). A kernel that
/// leaves a `bool` in an integer buffer (the reducer made one before it kept types) is an
/// error too, not a panic.
#[test]
fn a_kernel_that_never_ends_or_is_ill_typed_is_an_error_of_the_guarded_run() {
    let case = |body: &str| common::corpus::Case {
        name: "guard".into(),
        src: kernel(OUT, body),
        kernel: "k",
        args: vec![
            common::corpus::A::Buf(vec![0; 4]),
            common::corpus::A::Scalar(1),
        ],
        groups: [1, 1],
        size: [1, 1],
    };
    let spin = case("    br ^l\n^l:\n    br ^l\n");
    let long = std::time::Duration::from_secs(60);
    for _ in 0..8 {
        let e = common::interp_guarded(&spin, 1000, long).unwrap_err();
        assert!(e.contains("timed out: step budget"), "{e}");
    }
    // With a budget out of reach, the wall-clock limit ends it.
    let wall = std::time::Duration::from_millis(500);
    let start = std::time::Instant::now();
    let e = common::interp_guarded(&spin, u64::MAX, wall).unwrap_err();
    assert!(e.contains("timed out: wall-clock deadline"), "{e}");
    assert!(start.elapsed() >= wall, "{:?}", start.elapsed());
    assert!(start.elapsed() < 60 * wall, "{:?}", start.elapsed());
    // A loop with an instruction in it is ended by the step budget, long before the limit.
    let e = common::interp_guarded(
        &case("    br ^l\n^l:\n    %z = const u32 0\n    br ^l\n"),
        1000,
        std::time::Duration::from_secs(60),
    )
    .unwrap_err();
    assert!(e.contains("step budget"), "{e}");
    // An ill-typed store: refused by the verifier or the interpreter, or the buffer's word
    // is refused when it is read back. Never a panic, never a result.
    let r = common::interp_guarded(
        &case(
            "    %z = const u32 0\n    %t = const bool false\n    %p = elem.addr %out, %z\n    store %p, %t\n    ret\n",
        ),
        1000,
        std::time::Duration::from_secs(60),
    );
    assert!(r.is_err(), "{r:?}");
    // The well-formed neighbour runs.
    let ok = common::interp_guarded(
        &case("    %z = const u32 0\n    %p = elem.addr %out, %z\n    store %p, %v\n    ret\n"),
        1000,
        std::time::Duration::from_secs(60),
    );
    assert_eq!(ok.unwrap()[0], [1, 0, 0, 0]);
}
