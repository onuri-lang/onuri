//! AI/GPU L1 litmus (domains/ai-gpu/VALUES.md), stage 0: tiled matrix multiply on the
//! interpreter's workgroup scheduler, for candidates A, B and C, against a naive multiply.

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{Machine, Val};
use onuri_interp::ir::Ty;

const B: &str = include_str!("../../litmus/ai-gpu/l1-matmul.b.onu");
const A: &str = include_str!("../../litmus/ai-gpu/l1-matmul.a.onu");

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

/// Values that are not exactly representable, so a different addition order would show up;
/// the kernel and the reference add the k products in the same order, so they must match exactly.
fn matrix(rows: u32, cols: u32, seed: u32) -> Vec<f32> {
    (0..rows * cols)
        .map(|i| ((i * 7 + seed * 13) % 17) as f32 * 0.25 - 2.0)
        .collect()
}

fn naive(a: &[f32], b: &[f32], m: u32, n: u32, k: u32) -> Vec<f32> {
    let mut c = vec![0.0f32; (m * n) as usize];
    for r in 0..m {
        for col in 0..n {
            let mut acc = 0.0f32;
            for i in 0..k {
                acc += a[(r * k + i) as usize] * b[(i * n + col) as usize];
            }
            c[(r * n + col) as usize] = acc;
        }
    }
    c
}

fn run(src: &str, cand: Candidate, m: u32, n: u32, k: u32) {
    let module = compile_with(src, cand).unwrap();
    check(&module).unwrap();
    let (a, b) = (matrix(m, k, 1), matrix(k, n, 2));
    let mut vm = Machine::new(&module, EmbeddedHost::new(0)).unwrap();
    let f32t = Ty::Float { bits: 32 };
    let pa = vm
        .mem
        .alloc_array(f32t.clone(), a.iter().map(|&x| f32v(x)).collect());
    let pb = vm
        .mem
        .alloc_array(f32t.clone(), b.iter().map(|&x| f32v(x)).collect());
    let pc = vm
        .mem
        .alloc_array(f32t, vec![f32v(f32::NAN); (m * n) as usize]);
    // View parameters lower to (pointer, length).
    let args = vec![
        pa,
        u32v(m * k),
        pb,
        u32v(k * n),
        pc.clone(),
        u32v(m * n),
        u32v(m),
        u32v(n),
        u32v(k),
    ];
    vm.launch("@matmul", args, [n.div_ceil(4), m.div_ceil(4)], [4, 4])
        .unwrap();
    let got: Vec<f32> = (0..m * n)
        .map(|i| match vm.mem.read(&pc, i as u64).unwrap() {
            Val::Float { v, .. } => v as f32,
            o => panic!("{o:?}"),
        })
        .collect();
    assert_eq!(got, naive(&a, &b, m, n, k));
    assert_eq!(vm.stats.heap_ops, 0);
}

#[test]
fn matmul_64x64_candidate_b() {
    run(B, Candidate::B, 64, 64, 64);
}

#[test]
fn matmul_257x129_not_a_multiple_of_the_tile() {
    run(B, Candidate::B, 257, 129, 6);
}

#[test]
fn matmul_candidate_a() {
    run(A, Candidate::A, 33, 17, 9);
}

#[test]
fn matmul_candidate_c_runs_the_b_program() {
    run(B, Candidate::C, 17, 33, 5);
}

#[test]
fn barrier_divergence_is_caught() {
    // Only column 0 reaches the second barrier; the others go on to the next tile's first
    // barrier, so the workgroup is split across two barriers (G3).
    let src = B.replace(
        "        gpu::barrier();\n        t = t + 1;",
        "        if tx == 0 { gpu::barrier(); }\n        t = t + 1;",
    );
    assert_ne!(src, B);
    let module = compile_with(&src, Candidate::B).unwrap();
    let mut vm = Machine::new(&module, EmbeddedHost::new(0)).unwrap();
    let f = Ty::Float { bits: 32 };
    let a = vm.mem.alloc_array(f.clone(), vec![f32v(1.0); 32]);
    let b = vm.mem.alloc_array(f.clone(), vec![f32v(1.0); 32]);
    let c = vm.mem.alloc_array(f, vec![f32v(0.0); 16]);
    let args = vec![
        a,
        u32v(32),
        b,
        u32v(32),
        c,
        u32v(16),
        u32v(4),
        u32v(4),
        u32v(8),
    ];
    let e = vm.launch("@matmul", args, [1, 1], [4, 4]).unwrap_err();
    assert!(e.msg.contains("G3"), "{e:?}");
}

#[test]
fn gpu_rules_are_enforced() {
    let e = |s: &str| compile_with(s, Candidate::B).unwrap_err().msg;
    assert!(
        e("fn f() -> u32 { return gpu::local_id(0); } #[entry] fn main() {}")
            .contains("only allowed in `cap(gpu)`")
    );
    assert!(
        e("#[cap(gpu)] fn f() { shared var t: [f32; 4]; } #[entry] fn main() {}")
            .contains("`#[handler(kernel)]`")
    );
    assert!(
        e("#[cap(gpu)] fn f() -> u32 { return gpu::local_id(2); } #[entry] fn main() {}")
            .contains("unknown GPU intrinsic")
    );
    // Recursion and heap use are rejected by the capability checker (G1).
    let m = compile_with("#[cap(gpu)] #[bound(4)] fn f(x: u32) -> u32 { if x == 0 { return 0; } return f(x - 1); } #[entry] fn main() {}", Candidate::B).unwrap();
    assert!(check(&m).is_err());
}

#[test]
fn launch_misuse_and_state_reset() {
    let module = compile_with(B, Candidate::B).unwrap();
    let mut vm = Machine::new(&module, EmbeddedHost::new(0)).unwrap();
    assert!(
        vm.launch("@matmul", vec![u32v(1)], [1, 1], [4, 4])
            .unwrap_err()
            .msg
            .contains("argument(s)")
    );
    let z = vm
        .mem
        .alloc_array(Ty::Float { bits: 32 }, vec![f32v(0.0); 16]);
    let args = vec![
        z.clone(),
        u32v(16),
        z.clone(),
        u32v(16),
        z,
        u32v(16),
        u32v(4),
        u32v(4),
        u32v(4),
    ];
    assert!(
        vm.launch("@matmul", args, [0, 1], [4, 4])
            .unwrap_err()
            .msg
            .contains("must not be empty")
    );
    // After a failing launch, GPU ids are gone again.
    let src = "#[cap(gpu)] #[handler(kernel)] fn k() { let z = 0u32; let x = 1u32 / z; } #[cap(gpu)] fn id() -> u32 { return gpu::local_id(0); } #[entry] fn main() -> u32 { return id(); }";
    let m2 = compile_with(src, Candidate::B).unwrap();
    let mut vm2 = Machine::new(&m2, EmbeddedHost::new(0)).unwrap();
    assert!(vm2.launch("@k", vec![], [1, 1], [2, 1]).is_err());
    assert!(
        vm2.run_entry()
            .unwrap_err()
            .msg
            .contains("only inside a kernel launch")
    );
}
