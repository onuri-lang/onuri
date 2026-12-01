//! AI/GPU L2 litmus (domains/ai-gpu/VALUES.md), stage 0: two-level parallel reduction under
//! candidate A — a workgroup tree reduction in shared memory, then one device-scope atomic add
//! per workgroup.

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{Machine, Val};
use onuri_interp::ir::{Module, Op, Ty};

const A: &str = include_str!("../../litmus/ai-gpu/l2-reduce.a.onu");
const WG: u32 = 64;

fn f32v(v: f32) -> Val {
    Val::Float {
        v: v as f64,
        bits: 32,
    }
}

fn u32v(v: u32) -> Val {
    Val::Int {
        v: v as u64,
        signed: false,
        bits: 32,
    }
}

/// Values that are not exactly representable, so rounding shows up.
fn data(n: u32) -> Vec<f32> {
    (0..n)
        .map(|i| ((i as u64 * 7919) % 1000) as f32 * 0.0013 - 0.6)
        .collect()
}

/// Launch the kernel over `xs` and return (out[0], machine heap ops).
fn launch(module: &Module, xs: &[f32]) -> Result<(f32, u64), String> {
    let n = xs.len() as u32;
    let mut vm = Machine::new(module, EmbeddedHost::new(0)).unwrap();
    let f = Ty::Float { bits: 32 };
    let px = vm
        .mem
        .alloc_array(f.clone(), xs.iter().map(|&x| f32v(x)).collect());
    let out = vm.mem.alloc_array(f, vec![f32v(0.0)]);
    // View parameters lower to (pointer, length).
    let args = vec![px, u32v(n), out.clone(), u32v(1), u32v(n)];
    vm.launch("@reduce", args, [n.div_ceil(WG), 1], [WG, 1])
        .map_err(|d| d.msg)?;
    match vm.mem.read(&out, 0).unwrap() {
        Val::Float { v, .. } => Ok((v as f32, vm.stats.heap_ops)),
        o => panic!("{o:?}"),
    }
}

/// Float tolerance (stage 0): each value passes through at most log2(WG) tree additions and
/// then at most one atomic addition per workgroup, so the result is within
/// (log2(WG) + groups) * eps * sum|x| of the exact sum (first-order rounding bound).
fn assert_sum(xs: &[f32], got: f32) {
    let exact: f64 = xs.iter().map(|&x| x as f64).sum();
    let abs: f64 = xs.iter().map(|&x| (x as f64).abs()).sum();
    let depth = WG.ilog2() + (xs.len() as u32).div_ceil(WG);
    let tol = depth as f64 * f32::EPSILON as f64 * abs;
    assert!(
        (got as f64 - exact).abs() <= tol,
        "n={}: got {got}, exact {exact}, tol {tol}",
        xs.len()
    );
}

fn compiled(src: &str) -> Module {
    compile_with(src, Candidate::A).unwrap()
}

#[test]
fn sums_match_for_several_sizes() {
    let m = compiled(A);
    check(&m).unwrap();
    // 1000 and 4097 are not multiples of the workgroup size.
    for n in [1, 64, 1000, 4097] {
        let xs = data(n);
        let (got, heap) = launch(&m, &xs).unwrap();
        assert_sum(&xs, got);
        assert_eq!(heap, 0);
    }
}

// ponytail: about a minute in the interpreter, so opt-in:
// `cargo test --release --test gpu_l2 -- --ignored`. Speed up the scheduler to make it default.
#[test]
#[ignore]
fn sums_one_million_values() {
    // The size VALUES.md L2 names.
    let m = compiled(A);
    let xs = data(1_000_000);
    let (got, heap) = launch(&m, &xs).unwrap();
    assert_sum(&xs, got);
    assert_eq!(heap, 0);
}

#[test]
fn passes_check_and_declares_device_scope() {
    let m = compiled(A);
    let k = m.func("@reduce").unwrap();
    assert!(k.attrs.gpu && k.attrs.kernel);
    assert!(check(&m).is_ok());
    let scopes: Vec<&str> = k
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter_map(|i| match &i.op {
            Op::AtomicAdd { order, scope, .. } => {
                assert_eq!(order, "relaxed");
                Some(scope.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(scopes, ["device"]);
}

#[test]
fn barrier_divergence_is_caught() {
    // Only the lower half reaches the barrier inside the tree loop (G3).
    let src = A.replace(
        "        gpu::barrier();\n        stride",
        "        if lid < stride { gpu::barrier(); }\n        stride",
    );
    assert_ne!(src, A);
    let e = launch(&compiled(&src), &data(64)).unwrap_err();
    assert!(e.contains("G3"), "{e}");
}

#[test]
fn workgroup_scope_across_workgroups_is_caught() {
    // out[0] is updated by every workgroup, so `workgroup` scope is wrong (G7).
    let src = A.replace("relaxed, device", "relaxed, workgroup");
    assert_ne!(src, A);
    let m = compiled(&src);
    // One workgroup: the scope covers every updater.
    assert_sum(&data(10), launch(&m, &data(10)).unwrap().0);
    let e = launch(&m, &data(65)).unwrap_err();
    assert!(e.contains("G7"), "{e}");
}

#[test]
fn recursion_in_the_kernel_is_rejected() {
    // G1: a recursive helper called from the kernel.
    let src = A.replace(
        "    shared var s",
        "    let d = depth(3u32);\n    shared var s",
    ) + "\n#[cap(gpu)] #[bound(4)] fn depth(x: u32) -> u32 { if x == 0 { return 0u32; } return depth(x - 1); }\n";
    let errs = check(&compiled(&src)).unwrap_err();
    assert!(
        errs.iter()
            .any(|d| d.msg.contains("recursion is not allowed under `cap(gpu)`")),
        "{errs:?}"
    );
}

#[test]
fn heap_use_in_the_kernel_is_rejected() {
    // G1. The v0 frontend has no `Box`, so the source cannot allocate; check the IR rule.
    assert!(
        compile_with(
            &A.replace("let lid", "let b = Box<u32>::new(1u32);\n    let lid"),
            Candidate::A
        )
        .is_err()
    );
    let ir = "onuri.ir 0\ncap(gpu)\nhandler(kernel)\nfn @k() -> unit {\n^entry:\n    %h = heap.alloc u32\n    ret\n}\n";
    let errs = check(&onuri_interp::parse::parse(ir).unwrap()).unwrap_err();
    assert!(
        errs.iter().any(|d| d.msg.contains("heap allocation")),
        "{errs:?}"
    );
}

#[test]
fn atomic_add_misuse_is_rejected() {
    let e = |s: &str| {
        compile_with(&A.replace("out[0], s[0], relaxed, device", s), Candidate::A)
            .unwrap_err()
            .msg
    };
    // Order and scope must be written and known.
    assert!(e("out[0], s[0], relaxed").contains("unknown GPU intrinsic"));
    assert!(e("out[0], s[0], relaxed, cluster").contains("expected a scope"));
    assert!(e("out[0], s[0], fast, device").contains("expected a memory order"));
    // The target must be mutable: `xs` is `&[f32]`.
    assert!(e("xs[0], s[0], relaxed, device").contains("mutable place"));
    // The value must have the element type.
    assert!(e("out[0], 1u32, relaxed, device").contains("expected"));
    // Outside `cap(gpu)`.
    assert!(
        compile_with("fn f(o: &mut [u32]) { gpu::atomic_add(o[0], 1u32, relaxed, device); } #[entry] fn main() {}", Candidate::A)
            .unwrap_err()
            .msg
            .contains("only allowed in `cap(gpu)`")
    );
}

#[test]
fn ir_atomic_rmw_add() {
    let p = onuri_interp::parse::parse;
    let ir = |op: &str| {
        format!(
            "onuri.ir 0\nentry\nfn @main() -> u8 {{\n^entry:\n    %p = stack.alloc u8\n    %a = const u8 250\n    store %p, %a\n    %b = const u8 10\n    %old = atomic.rmw {op}\n    %v = load %p\n    ret %v\n}}\n"
        )
    };
    let m = p(&ir("add %p, %b, seq_cst, system")).unwrap();
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    // Integers wrap.
    assert!(matches!(
        vm.run_entry().unwrap(),
        onuri_interp::interp::Outcome::Returned(Val::Int { v: 4, .. })
    ));
    assert!(p(&ir("add %p, %b, relaxed, cluster")).is_err());
    assert!(p(&ir("add %p, %b, fast, device")).is_err());
    assert!(p(&ir("sub %p, %b, relaxed, device")).is_err());
}
