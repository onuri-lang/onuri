//! Encoding checks that hold without `spirv-val`: the header and id bound, the storage buffer
//! decorations of the interim ABI, the float rules of ADR-0025 decision 5 and the exact scope
//! mapping of G7.

mod common;

use std::collections::{HashMap, HashSet};

use cg_spirv::spirv::{Decoded, MAGIC, VERSION_1_5, decode, en, op, string};
use common::corpus::corpus;
use common::{lower_case, module, spirv_val};

/// Where an instruction's result id is: `Some(0)` for types and labels, `Some(1)` after a
/// result type, `None` for no result.
fn result_at(opcode: u16) -> Option<usize> {
    match opcode {
        op::TYPE_VOID..=op::TYPE_FUNCTION | op::LABEL => Some(0),
        op::NAME
        | op::MEMORY_MODEL
        | op::ENTRY_POINT
        | op::EXECUTION_MODE
        | op::CAPABILITY
        | op::DECORATE
        | op::MEMBER_DECORATE
        | op::STORE
        | op::FUNCTION_END
        | op::CONTROL_BARRIER
        | op::ATOMIC_STORE
        | op::LOOP_MERGE
        | op::SELECTION_MERGE
        | op::BRANCH
        | op::BRANCH_CONDITIONAL
        | op::RETURN
        | op::UNREACHABLE => None,
        _ => Some(1),
    }
}

fn lower(src: &str) -> Vec<u32> {
    let w = cg_spirv::lower(&module(src), &cg_spirv::Options::default())
        .unwrap_or_else(|e| panic!("{}", e.to_json()));
    if let Some(r) = spirv_val("encoding", &w) {
        r.unwrap();
    }
    w
}

#[test]
fn header_and_ids_are_within_the_bound_and_defined_once() {
    for c in corpus() {
        let w = lower_case(&c);
        let (h, insts) = decode(&w).unwrap();
        assert_eq!(h[0], MAGIC);
        assert_eq!(h[1], VERSION_1_5);
        assert_eq!(h[4], 0, "schema");
        let mut seen = HashSet::new();
        for i in &insts {
            if let Some(k) = result_at(i.opcode) {
                let id = i.operands[k];
                assert!(
                    id > 0 && id < h[3],
                    "{}: id {id} outside the bound {}",
                    c.name,
                    h[3]
                );
                assert!(seen.insert(id), "{}: id {id} defined twice", c.name);
            }
        }
        // The bound is tight: one past the largest id.
        assert_eq!(seen.iter().max().copied().unwrap() + 1, h[3], "{}", c.name);
        // Every label is the target of at most one merge declaration.
        let mut merges = HashSet::new();
        for i in &insts {
            if i.opcode == op::SELECTION_MERGE || i.opcode == op::LOOP_MERGE {
                assert!(
                    merges.insert(i.operands[0]),
                    "{}: a block is the merge of two constructs",
                    c.name
                );
            }
        }
    }
}

#[test]
fn literal_strings_are_nul_terminated_words() {
    assert_eq!(string(""), vec![0]);
    assert_eq!(string("abc"), vec![u32::from_le_bytes(*b"abc\0")]);
    assert_eq!(string("abcd"), vec![u32::from_le_bytes(*b"abcd"), 0]);
    assert!(decode(&[MAGIC, VERSION_1_5, 0, 1, 0, 0x0002_0000]).is_err());
}

fn decorations(insts: &[Decoded]) -> HashMap<u32, Vec<Vec<u32>>> {
    let mut d: HashMap<u32, Vec<Vec<u32>>> = HashMap::new();
    for i in insts {
        if i.opcode == op::DECORATE {
            d.entry(i.operands[0])
                .or_default()
                .push(i.operands[1..].to_vec());
        }
    }
    d
}

#[test]
fn storage_buffers_and_push_constants_are_decorated() {
    let w = lower(
        "onuri.ir 0\ncap(gpu)\nhandler(kernel)\nfn @k(%a: ptr<i32, global>, %n: u32, %b: ptr<f32, global>, %m: i32, %c: ptr<i32, global>, %x: f32) -> unit {\n^entry:\n    ret\n}\n",
    );
    let (_, insts) = decode(&w).unwrap();
    let dec = decorations(&insts);
    let types: HashMap<u32, &Decoded> = insts
        .iter()
        .filter(|i| result_at(i.opcode) == Some(0))
        .map(|i| (i.operands[0], i))
        .collect();
    let vars: Vec<&Decoded> = insts.iter().filter(|i| i.opcode == op::VARIABLE).collect();
    let sb: Vec<&&Decoded> = vars
        .iter()
        .filter(|v| v.operands[2] == en::SC_STORAGE_BUFFER)
        .collect();
    assert_eq!(sb.len(), 3);
    for (k, v) in sb.iter().enumerate() {
        let d = &dec[&v.operands[1]];
        assert!(d.contains(&vec![en::DEC_DESCRIPTOR_SET, 0]), "{d:?}");
        assert!(
            d.contains(&vec![en::DEC_BINDING, k as u32]),
            "binding {k}: {d:?}"
        );
        // pointer -> Block struct whose member 0 is a runtime array with stride 4
        let ptr = types[&v.operands[0]];
        let st = ptr.operands[2];
        assert!(dec[&st].contains(&vec![en::DEC_BLOCK]));
        let st_ty = types[&st];
        assert_eq!(st_ty.opcode, op::TYPE_STRUCT);
        let arr = types[&st_ty.operands[1]];
        assert_eq!(arr.opcode, op::TYPE_RUNTIME_ARRAY);
        assert!(dec[&arr.operands[0]].contains(&vec![en::DEC_ARRAY_STRIDE, 4]));
        assert!(
            insts.iter().any(
                |i| i.opcode == op::MEMBER_DECORATE && i.operands == [st, 0, en::DEC_OFFSET, 0]
            )
        );
    }
    // Scalars: one push-constant Block, members at 0, 4, 8 in parameter order.
    let pc: Vec<&&Decoded> = vars
        .iter()
        .filter(|v| v.operands[2] == en::SC_PUSH_CONSTANT)
        .collect();
    assert_eq!(pc.len(), 1);
    let st = types[&pc[0].operands[0]].operands[2];
    assert_eq!(types[&st].operands.len(), 4, "three members");
    for k in 0..3u32 {
        assert!(insts.iter().any(
            |i| i.opcode == op::MEMBER_DECORATE && i.operands == [st, k, en::DEC_OFFSET, 4 * k]
        ));
    }
}

#[test]
fn every_float_operation_is_no_contraction_and_modes_are_declared() {
    let float = corpus()
        .into_iter()
        .find(|c| c.name == "float_ops")
        .unwrap();
    let (_, insts) = decode(&lower_case(&float)).unwrap();
    let dec = decorations(&insts);
    let mut n = 0;
    for i in &insts {
        if matches!(i.opcode, op::F_ADD | op::F_SUB | op::F_MUL | op::F_NEGATE) {
            assert!(dec[&i.operands[1]].contains(&vec![en::DEC_NO_CONTRACTION]));
            n += 1;
        }
        assert_ne!(i.opcode, 136, "OpFDiv");
    }
    assert!(n >= 5);
    let modes: Vec<&Vec<u32>> = insts
        .iter()
        .filter(|i| i.opcode == op::EXECUTION_MODE)
        .map(|i| &i.operands)
        .collect();
    assert!(
        modes
            .iter()
            .any(|m| m[1..] == [en::MODE_SIGNED_ZERO_INF_NAN_PRESERVE, 32])
    );
    assert!(
        modes
            .iter()
            .any(|m| m[1..] == [en::MODE_ROUNDING_MODE_RTE, 32])
    );
    assert!(!modes.iter().any(|m| m[1] == en::MODE_DENORM_PRESERVE));
    // An integer kernel declares neither, so a device without float controls still runs it.
    let int = corpus()
        .into_iter()
        .find(|c| c.name == "add_guard")
        .unwrap();
    let (_, insts) = decode(&lower_case(&int)).unwrap();
    assert!(
        !insts
            .iter()
            .any(|i| i.opcode == op::EXECUTION_MODE && i.operands[1] != en::MODE_LOCAL_SIZE)
    );
    assert!(
        !insts
            .iter()
            .any(|i| i.opcode == op::CAPABILITY && i.operands[0] != en::CAP_SHADER)
    );
    // DenormPreserve only when the device reports it (an option).
    let m = module(&float.src);
    let w = cg_spirv::lower(
        &m,
        &cg_spirv::Options {
            local_size: float.size,
            denorm_preserve: true,
            ..Default::default()
        },
    )
    .unwrap();
    if let Some(r) = spirv_val("denorm_preserve", &w) {
        r.unwrap();
    }
    let (_, insts) = decode(&w).unwrap();
    assert!(insts.iter().any(
        |i| i.opcode == op::EXECUTION_MODE && i.operands[1..] == [en::MODE_DENORM_PRESERVE, 32]
    ));
}

/// G7: each atomic's scope maps exactly to the SPIR-V `Scope` operand, and each order to its
/// memory semantics with the storage class of the memory.
#[test]
fn atomic_scopes_and_orders_map_exactly() {
    for (scope, want_scope) in [
        ("workgroup", en::SCOPE_WORKGROUP),
        ("device", en::SCOPE_DEVICE),
    ] {
        for (order, sem) in [
            ("relaxed", 0),
            ("acquire", en::SEM_ACQUIRE),
            ("release", en::SEM_RELEASE),
            ("acq_rel", en::SEM_ACQUIRE_RELEASE),
            ("seq_cst", en::SEM_SEQ_CST),
        ] {
            for (space, class_bit) in [
                ("global", en::SEM_UNIFORM_MEMORY),
                ("shared", en::SEM_WORKGROUP_MEMORY),
            ] {
                let target = if space == "global" {
                    "    %z = const u32 0\n    %p = elem.addr %out, %z\n"
                } else {
                    "    %p = gpu.shared_alloc u32\n"
                };
                let w = lower(&format!(
                    "onuri.ir 0\ncap(gpu)\nhandler(kernel)\nfn @k(%out: ptr<u32, global>) -> unit {{\n^entry:\n{target}    %one = const u32 1\n    %o = atomic.rmw add %p, %one, {order}, {scope}\n    ret\n}}\n"
                ));
                let (_, insts) = decode(&w).unwrap();
                let consts: HashMap<u32, u32> = insts
                    .iter()
                    .filter(|i| i.opcode == op::CONSTANT)
                    .map(|i| (i.operands[1], i.operands[2]))
                    .collect();
                let a = insts.iter().find(|i| i.opcode == op::ATOMIC_I_ADD).unwrap();
                assert_eq!(
                    consts[&a.operands[3]], want_scope,
                    "{order} {scope} {space}"
                );
                let want_sem = if sem == 0 { 0 } else { sem | class_bit };
                assert_eq!(consts[&a.operands[4]], want_sem, "{order} {scope} {space}");
            }
        }
    }
}

/// Signed values keep `OpTypeInt 32 1`, unsigned `OpTypeInt 32 0`; division and remainder
/// pick their opcodes by the IR type's signedness.
#[test]
fn signedness_picks_the_opcodes() {
    let k = |t: &str, o: &str, c: &str| {
        lower(&format!(
            "onuri.ir 0\ncap(gpu)\nhandler(kernel)\nfn @k(%out: ptr<{t}, global>, %v: {t}) -> unit {{\n^entry:\n    %c = const {t} {c}\n    %r = {o} %v, %c\n    %z = const u32 0\n    %p = elem.addr %out, %z\n    store %p, %r\n    ret\n}}\n"
        ))
    };
    let has = |w: &[u32], o: u16| decode(w).unwrap().1.iter().any(|i| i.opcode == o);
    assert!(has(&k("i32", "div.wrap", "7"), op::S_DIV));
    assert!(has(&k("u32", "div.wrap", "7"), op::U_DIV));
    assert!(has(&k("u32", "rem.wrap", "7"), op::U_MOD));
    // Signed remainder as x - (x / y) * y, never OpSRem (NVIDIA 580.178.04; ADR-0027).
    let w = k("i32", "rem.wrap", "-3");
    assert!(has(&w, op::S_DIV) && !has(&w, op::S_REM));
    assert!(has(&k("i32", "shr", "3"), op::SHIFT_RIGHT_ARITHMETIC));
    assert!(has(&k("u32", "shr", "3"), op::SHIFT_RIGHT_LOGICAL));
    assert!(has(&k("i32", "div.wrap", "-1"), op::S_NEGATE));
}

/// Every instruction and terminator cg-spirv lowers appears in the oracle corpus, so each is
/// compared with the interpreter on a device (as `oracle_covers_every_supported_instruction`
/// in `cg-a64`).
#[test]
fn oracle_covers_every_supported_instruction() {
    let supported = [
        "const",
        "add.wrap",
        "sub.wrap",
        "mul.wrap",
        "div.wrap",
        "div.trap",
        "rem.wrap",
        "rem.trap",
        "and",
        "or",
        "xor",
        "not",
        "shl",
        "shr",
        "eq",
        "ne",
        "lt",
        "le",
        "gt",
        "ge",
        "zext.i32",
        "zext.u32",
        "sext.u32",
        "elem.addr",
        "load",
        "store",
        "atomic.rmw add",
        "gpu.local_id",
        "gpu.workgroup_id",
        "gpu.barrier",
        "gpu.shared_alloc",
        "stack.alloc",
        "fadd",
        "fsub",
        "fmul",
        "fneg",
        "fcvt.f32",
    ];
    let mut seen: HashSet<String> = HashSet::new();
    let mut terms: HashSet<&str> = HashSet::new();
    for c in corpus() {
        let m = module(&c.src);
        for f in &m.fns {
            for b in &f.blocks {
                for i in &b.insts {
                    seen.insert(cg_spirv::lower::mnemonic(&i.op));
                }
                terms.insert(match &b.term {
                    onuri_interp::ir::Term::Br(..) => "br",
                    onuri_interp::ir::Term::CondBr(..) => "cond_br",
                    onuri_interp::ir::Term::Ret(_) => "ret",
                    _ => "other",
                });
            }
        }
    }
    for s in supported {
        assert!(seen.contains(s), "no oracle program uses `{s}`");
    }
    assert_eq!(terms, HashSet::from(["br", "cond_br", "ret"]));
    // Every literal form of each type (review of #158, B1).
    use onuri_interp::ir::{Lit, Op, Ty};
    let mut forms: HashSet<&str> = HashSet::new();
    for c in corpus() {
        for f in &module(&c.src).fns {
            for i in f.blocks.iter().flat_map(|b| &b.insts) {
                if let Op::Const(t, l) = &i.op {
                    forms.insert(match (t, l) {
                        (Ty::Float { .. }, Lit::Int(v)) if *v < 0 => "f32 negative integer",
                        (Ty::Float { .. }, Lit::Int(v)) if *v > 1 << 24 => "f32 inexact integer",
                        (Ty::Float { .. }, Lit::Int(_)) => "f32 integer",
                        (Ty::Float { .. }, _) => "f32 float",
                        (Ty::Int { signed: true, .. }, Lit::Int(v)) if *v < 0 => "i32 negative",
                        (Ty::Int { signed: true, .. }, _) => "i32",
                        (Ty::Int { signed: false, .. }, Lit::Int(v)) if *v > i32::MAX as i128 => {
                            "u32 high"
                        }
                        (Ty::Int { signed: false, .. }, _) => "u32",
                        (Ty::Bool, _) => "bool",
                        _ => "other",
                    });
                }
            }
        }
    }
    for f in [
        "f32 negative integer",
        "f32 inexact integer",
        "f32 integer",
        "f32 float",
        "i32 negative",
        "i32",
        "u32 high",
        "u32",
        "bool",
    ] {
        assert!(forms.contains(f), "no oracle program has a `{f}` literal");
    }
}

/// The frontend's kernels (L1 and L2) are not lowerable before RFC-A (G2, traps), but their
/// control flow already structures, and their barriers pass the uniformity check: the
/// interim rules of ADR-0027 decisions 4 and 5 do not refuse what the frontend writes.
#[test]
fn frontend_kernels_structure_and_their_barriers_are_uniform() {
    use onuri_interp::front::{Candidate, compile_with};
    for (src, cand) in [
        (
            include_str!("../../litmus/ai-gpu/l1-matmul.a.onu"),
            Candidate::A,
        ),
        (
            include_str!("../../litmus/ai-gpu/l1-matmul.b.onu"),
            Candidate::B,
        ),
        (
            include_str!("../../litmus/ai-gpu/l2-reduce.a.onu"),
            Candidate::A,
        ),
    ] {
        let m = compile_with(src, cand).unwrap();
        let mut kernels = 0;
        for f in m.fns.iter().filter(|f| f.attrs.kernel) {
            let s = cg_spirv::cfg::structure(f)
                .unwrap_or_else(|(b, why)| panic!("{}: ^{}: {why}", f.name, f.blocks[b].label));
            cg_spirv::uniform::check_barriers(f, &s)
                .unwrap_or_else(|(l, why)| panic!("{}: line {l}: {why}", f.name));
            kernels += 1;
        }
        assert!(kernels > 0);
    }
}

#[test]
fn two_kernels_make_two_entry_points() {
    let k = |n: &str| {
        format!(
            "cap(gpu)\nhandler(kernel)\nfn @{n}(%out: ptr<u32, global>, %v: u32) -> unit {{\n^entry:\n    %z = const u32 0\n    %p = elem.addr %out, %z\n    store %p, %v\n    ret\n}}\n"
        )
    };
    let w = lower(&format!("onuri.ir 0\n{}{}", k("first"), k("second")));
    let (_, insts) = decode(&w).unwrap();
    assert_eq!(
        insts.iter().filter(|i| i.opcode == op::ENTRY_POINT).count(),
        2
    );
}

/// ADR-0039: every `stack.alloc` array is a `Function` variable with an `OpConstantNull`
/// initializer of its type, and `gpu.local_id` is read from the built-in only in a dimension
/// of size more than 1 (it is the constant 0 elsewhere). Both work around defects of the
/// NVIDIA driver 580.178.04 (issue #183); `tests/vulkan.rs` probes the driver without them.
/// Every loop has the loop control `None`: llvmpipe fails on both others.
#[test]
fn local_arrays_are_initialized_and_a_local_id_of_size_1_is_constant() {
    let (mut arrays, mut loops, mut reads) = (0, 0, 0);
    for c in common::corpus::corpus() {
        let words = common::lower_case(&c);
        let (_, insts) = decode(&words).unwrap();
        // Result id -> (opcode, operands) of the types and constants.
        let def = |id: u32| {
            insts
                .iter()
                .find(|i| match i.opcode {
                    op::TYPE_ARRAY | op::TYPE_POINTER => i.operands[0] == id,
                    op::CONSTANT_NULL => i.operands[1] == id,
                    _ => false,
                })
                .unwrap_or_else(|| panic!("{}: no definition of %{id}", c.name))
        };
        for i in &insts {
            if i.opcode == op::LOOP_MERGE {
                assert_eq!(i.operands[2], 0, "{}", c.name);
                loops += 1;
            }
            if i.opcode == op::VARIABLE && i.operands[2] == en::SC_FUNCTION {
                let pointee = def(i.operands[0]).operands[2];
                let is_array = insts
                    .iter()
                    .any(|t| t.opcode == op::TYPE_ARRAY && t.operands[0] == pointee);
                if is_array {
                    assert_eq!(i.operands.len(), 4, "{}: no initializer", c.name);
                    let init = def(i.operands[3]);
                    assert_eq!(
                        (init.opcode, init.operands[0]),
                        (op::CONSTANT_NULL, pointee),
                        "{}",
                        c.name
                    );
                    arrays += 1;
                } else {
                    assert_eq!(i.operands.len(), 3, "{}: a scalar has none", c.name);
                }
            }
        }
        // No component of the built-in is read where the workgroup has size 1.
        let lid = insts.iter().find_map(|i| {
            (i.opcode == op::DECORATE
                && i.operands[1..] == [en::DEC_BUILTIN, en::BUILTIN_LOCAL_INVOCATION_ID])
            .then(|| i.operands[0])
        });
        let loads: Vec<u32> = insts
            .iter()
            .filter(|i| i.opcode == op::LOAD && Some(i.operands[2]) == lid)
            .map(|i| i.operands[1])
            .collect();
        assert_eq!(lid.is_some(), !loads.is_empty(), "{}", c.name);
        for i in &insts {
            if i.opcode == op::COMPOSITE_EXTRACT && loads.contains(&i.operands[2]) {
                let d = i.operands[3] as usize;
                assert!(d < 2 && c.size[d] > 1, "{}: local id {d}", c.name);
                reads += 1;
            }
        }
        // The probe form has no initializer, and reads the built-in wherever the kernel does.
        let (_, raw) = decode(&common::lower_without_adr_0039(&c)).unwrap();
        assert!(
            raw.iter()
                .all(|i| i.opcode != op::VARIABLE || i.operands.len() == 3),
            "{}",
            c.name
        );
        let uses = common::module(&c.src)
            .fns
            .iter()
            .flat_map(|f| &f.blocks)
            .flat_map(|b| &b.insts)
            .any(|i| matches!(i.op, onuri_interp::ir::Op::GpuLocalId(_)));
        assert_eq!(
            raw.iter().any(|i| i.opcode == op::DECORATE
                && i.operands[1..] == [en::DEC_BUILTIN, en::BUILTIN_LOCAL_INVOCATION_ID]),
            uses,
            "{}",
            c.name
        );
    }
    assert!(
        arrays >= 10 && loops >= 10 && reads >= 10,
        "{arrays} arrays, {loops} loops, {reads} reads of the local id"
    );
}
