//! The GPU oracle corpus: hand-written IR kernels with their inputs, run on the interpreter
//! and on Vulkan devices and compared (ADR-0025 criterion 5b). Hand-written because the
//! frontend's kernels are not lowerable before RFC-A: they get `private` buffer pointers (G2)
//! and use `add.trap`, `mul.trap` and `bounds.check` (device traps).

#![allow(dead_code)]

/// A kernel argument, in the kernel's parameter order: a buffer of 32-bit words (`i32`, `u32`
/// or `f32` bits, as the parameter's type says), or a scalar.
#[derive(Clone, Debug)]
pub enum A {
    Buf(Vec<u32>),
    Scalar(u32),
}

#[derive(Clone, Debug)]
pub struct Case {
    pub name: String,
    pub src: String,
    pub kernel: &'static str,
    pub args: Vec<A>,
    pub groups: [u32; 2],
    pub size: [u32; 2],
}

/// A deterministic generator (xorshift32).
pub struct Rng(pub u32);
impl Rng {
    pub fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// Words that hit the integer edge cases often: 0, ±1, MIN, MAX, small and random.
    pub fn edgy(&mut self, n: usize) -> Vec<u32> {
        const EDGES: [u32; 10] = [
            0,
            1,
            0xFFFF_FFFF,
            0x8000_0000,
            0x7FFF_FFFF,
            0x8000_0001,
            7,
            0xFFFF_FFF9,
            3,
            0xFFFF_FFFD,
        ];
        (0..n)
            .map(|i| match self.next() % 3 {
                0 => EDGES[(i + self.next() as usize) % EDGES.len()],
                1 => self.next() % 64,
                _ => self.next(),
            })
            .collect()
    }
}

const SENTINEL: u32 = 0xDEAD_BEEF;

fn header(name: &str, params: &str) -> String {
    format!("onuri.ir 0\ncap(gpu)\nhandler(kernel)\nfn @{name}({params}) -> unit {{\n^entry:\n")
}

/// `%gid` = workgroup_id(0) * size + local_id(0), and `%l`, `%g`.
fn gid(size: u32) -> String {
    format!(
        "    %l = gpu.local_id 0\n    %g = gpu.workgroup_id 0\n    %wsz = const u32 {size}\n    %gs = mul.wrap %g, %wsz\n    %gid = add.wrap %gs, %l\n"
    )
}

/// Every integer instruction cg-spirv lowers, on 32-bit values of type `t`.
fn int_ops(t: &str) -> (String, usize) {
    let s = t == "i32";
    let (m1, m3) = if s {
        ("-1", "-3")
    } else {
        ("4294967295", "4294967293")
    };
    let ops: Vec<String> = vec![
        "add.wrap %x, %y".into(),
        "sub.wrap %x, %y".into(),
        "mul.wrap %x, %y".into(),
        "and %x, %y".into(),
        "or %x, %y".into(),
        "xor %x, %y".into(),
        "not %x".into(),
        "shl %x, %c5".into(),
        "shl %x, %c31".into(),
        "shl %x, %c0".into(),
        "shr %x, %c3".into(),
        "shr %x, %c31".into(),
        "div.wrap %x, %c7".into(),
        "div.wrap %x, %cm3".into(),
        "div.wrap %x, %cm1".into(),
        "div.trap %x, %c7".into(),
        "rem.wrap %x, %c7".into(),
        "rem.wrap %x, %cm3".into(),
        "rem.wrap %x, %cm1".into(),
        "rem.trap %x, %cm1".into(),
        "div.wrap %x, %c1".into(),
        "add.wrap %x, %c7".into(),
        "mul.wrap %x, %cm3".into(),
    ];
    let cmps = ["eq", "ne", "lt", "le", "gt", "ge"];
    let k = ops.len() + cmps.len();
    let mut b = header(
        &format!("int_ops_{t}"),
        &format!("%out: ptr<{t}, global>, %a: ptr<{t}, global>, %b: ptr<{t}, global>"),
    );
    b += &gid(8);
    b += &format!(
        "    %pa = elem.addr %a, %gid\n    %x = load %pa\n    %pb = elem.addr %b, %gid\n    %y = load %pb\n    %k = const u32 {k}\n    %base = mul.wrap %gid, %k\n    %o0 = elem.addr %out, %base\n"
    );
    for (n, v) in [
        ("c0", "0"),
        ("c1", "1"),
        ("c3", "3"),
        ("c5", "5"),
        ("c7", "7"),
        ("c31", "31"),
        ("cm1", m1),
        ("cm3", m3),
    ] {
        b += &format!("    %{n} = const {t} {v}\n");
    }
    let mut j = 0;
    let mut out = |b: &mut String, v: &str| {
        *b += &format!(
            "    %j{j} = const u32 {j}\n    %o{j}p = elem.addr %o0, %j{j}\n    store %o{j}p, {v}\n"
        );
        j += 1;
    };
    for (i, o) in ops.iter().enumerate() {
        b += &format!("    %r{i} = {o}\n");
        out(&mut b, &format!("%r{i}"));
    }
    for (i, c) in cmps.iter().enumerate() {
        b += &format!("    %q{i} = {c} %x, %y\n    %z{i} = zext.{t} %q{i}\n");
        out(&mut b, &format!("%z{i}"));
    }
    b += "    ret\n}\n";
    (b, k)
}

/// The integer L1 variant (ADR-0025 5c): the VALUES L1 tiled multiply in `i32`, 4x4 tiles in
/// shared memory, two barriers per tile step. Combined conditions use `and` (both
/// comparisons are always safe), so every join is structured.
pub const MATMUL_I32: &str = "onuri.ir 0
cap(gpu)
handler(kernel)
fn @matmul_i32(%a: ptr<i32, global>, %b: ptr<i32, global>, %c: ptr<i32, global>, %m: u32, %n: u32, %k: u32) -> unit {
^entry:
    %ta = gpu.shared_alloc [i32; 16]
    %tb = gpu.shared_alloc [i32; 16]
    %tx = gpu.local_id 0
    %ty = gpu.local_id 1
    %gx = gpu.workgroup_id 0
    %gy = gpu.workgroup_id 1
    %c4 = const u32 4
    %c3 = const u32 3
    %z = const u32 0
    %zi = const i32 0
    %one = const u32 1
    %gxs = mul.wrap %gx, %c4
    %col = add.wrap %gxs, %tx
    %gys = mul.wrap %gy, %c4
    %row = add.wrap %gys, %ty
    %k3 = add.wrap %k, %c3
    %tiles = div.wrap %k3, %c4
    %ty4 = mul.wrap %ty, %c4
    %slot = add.wrap %ty4, %tx
    %pta = elem.addr %ta, %slot
    %ptb = elem.addr %tb, %slot
    br ^t_head(%z, %zi)
^t_head(%t: u32, %acc: i32):
    %more = lt %t, %tiles
    cond_br %more, ^load_a, ^finish(%acc)
^load_a:
    %t4 = mul.wrap %t, %c4
    %ac = add.wrap %t4, %tx
    %br = add.wrap %t4, %ty
    %rin = lt %row, %m
    %acin = lt %ac, %k
    %ain = and %rin, %acin
    cond_br %ain, ^a_load, ^a_zero
^a_load:
    %rk = mul.wrap %row, %k
    %ai = add.wrap %rk, %ac
    %pa = elem.addr %a, %ai
    %av = load %pa
    br ^b_sel(%av)
^a_zero:
    br ^b_sel(%zi)
^b_sel(%av2: i32):
    store %pta, %av2
    %brin = lt %br, %k
    %cin = lt %col, %n
    %bin = and %brin, %cin
    cond_br %bin, ^b_load, ^b_zero
^b_load:
    %bn = mul.wrap %br, %n
    %bi = add.wrap %bn, %col
    %pb = elem.addr %b, %bi
    %bv = load %pb
    br ^tile(%bv)
^b_zero:
    br ^tile(%zi)
^tile(%bv2: i32):
    store %ptb, %bv2
    gpu.barrier
    br ^i_head(%z, %acc)
^i_head(%i: u32, %acc2: i32):
    %imore = lt %i, %c4
    cond_br %imore, ^i_body, ^i_done
^i_body:
    %tyi = add.wrap %ty4, %i
    %pai = elem.addr %ta, %tyi
    %x = load %pai
    %i4 = mul.wrap %i, %c4
    %itx = add.wrap %i4, %tx
    %pbi = elem.addr %tb, %itx
    %y = load %pbi
    %p = mul.wrap %x, %y
    %acc3 = add.wrap %acc2, %p
    %i1 = add.wrap %i, %one
    br ^i_head(%i1, %acc3)
^i_done:
    gpu.barrier
    %t1 = add.wrap %t, %one
    br ^t_head(%t1, %acc2)
^finish(%r: i32):
    %rin2 = lt %row, %m
    %cin2 = lt %col, %n
    %ok = and %rin2, %cin2
    cond_br %ok, ^store, ^end
^store:
    %rn = mul.wrap %row, %n
    %ci = add.wrap %rn, %col
    %pc = elem.addr %c, %ci
    store %pc, %r
    br ^end
^end:
    ret
}
";

/// Entries in [-8, 8] (no overflow at k <= 1024), as `i32` bits.
pub fn small_matrix(rows: u32, cols: u32, seed: u32) -> Vec<u32> {
    let mut r = Rng(seed.wrapping_mul(2_654_435_761) | 1);
    (0..rows * cols)
        .map(|_| ((r.next() % 17) as i32 - 8) as u32)
        .collect()
}

pub fn matmul_case(m: u32, n: u32, k: u32) -> Case {
    Case {
        name: format!("matmul_i32_{m}x{n}x{k}"),
        src: MATMUL_I32.into(),
        kernel: "matmul_i32",
        args: vec![
            A::Buf(small_matrix(m, k, 1)),
            A::Buf(small_matrix(k, n, 2)),
            A::Buf(vec![SENTINEL; (m * n) as usize]),
            A::Scalar(m),
            A::Scalar(n),
            A::Scalar(k),
        ],
        groups: [n.div_ceil(4), m.div_ceil(4)],
        size: [4, 4],
    }
}

/// A test-side `i32` reference that adds in the kernel's order (for sizes the interpreter is
/// too slow for).
pub fn matmul_ref(a: &[u32], b: &[u32], m: u32, n: u32, k: u32) -> Vec<u32> {
    let mut c = vec![0u32; (m * n) as usize];
    for r in 0..m {
        for col in 0..n {
            let mut acc = 0i32;
            for i in 0..k {
                acc = acc.wrapping_add(
                    (a[(r * k + i) as usize] as i32).wrapping_mul(b[(i * n + col) as usize] as i32),
                );
            }
            c[(r * n + col) as usize] = acc as u32;
        }
    }
    c
}

/// Values in ±[2^-4, 2] and 0 (no denormal, no NaN), not all exactly representable in fewer
/// bits, as `f32` bits; some pairs equal, some zeros negative.
fn floats(r: &mut Rng, n: usize) -> Vec<u32> {
    (0..n)
        .map(|_| {
            let v = match r.next() % 8 {
                0 => 0.0f32,
                1 => -0.0,
                2 => 1.0,
                _ => {
                    let mag = 0.0625 + (r.next() % 1_000_000) as f32 * (1.9375 / 1_000_000.0);
                    if r.next().is_multiple_of(2) {
                        mag
                    } else {
                        -mag
                    }
                }
            };
            v.to_bits()
        })
        .collect()
}

pub fn corpus() -> Vec<Case> {
    let mut r = Rng(0x1234_5678);
    let mut cases = Vec::new();

    // Guarded element-wise add; 37 elements on 5 workgroups of 8: the invocation count is
    // not a multiple of the element count, and the out-of-range tail stays untouched.
    let mut src = header(
        "add_guard",
        "%out: ptr<i32, global>, %a: ptr<i32, global>, %b: ptr<i32, global>, %n: u32",
    );
    src += &gid(8);
    src += "    %in = lt %gid, %n
    cond_br %in, ^body, ^done
^body:
    %pa = elem.addr %a, %gid
    %x = load %pa
    %pb = elem.addr %b, %gid
    %y = load %pb
    %s = add.wrap %x, %y
    %po = elem.addr %out, %gid
    store %po, %s
    br ^done
^done:
    ret
}
";
    cases.push(Case {
        name: "add_guard".into(),
        src,
        kernel: "add_guard",
        args: vec![
            A::Buf(vec![SENTINEL; 40]),
            A::Buf(r.edgy(37)),
            A::Buf(r.edgy(37)),
            A::Scalar(37),
        ],
        groups: [5, 1],
        size: [8, 1],
    });

    for t in ["i32", "u32"] {
        let (src, k) = int_ops(t);
        let n = 64;
        cases.push(Case {
            name: format!("int_ops_{t}"),
            src,
            kernel: if t == "i32" {
                "int_ops_i32"
            } else {
                "int_ops_u32"
            },
            args: vec![
                A::Buf(vec![SENTINEL; n * k]),
                A::Buf(r.edgy(n)),
                A::Buf(r.edgy(n)),
            ],
            groups: [(n / 8) as u32, 1],
            size: [8, 1],
        });
    }

    // Branches: nested selections, a join with block arguments, two edges to one block with
    // different arguments (`OpSelect`), and an early, divergent `ret`.
    let mut src = header(
        "branches",
        "%out: ptr<i32, global>, %out2: ptr<i32, global>, %a: ptr<i32, global>",
    );
    src += &gid(8);
    src += "    %pa = elem.addr %a, %gid
    %x = load %pa
    %po = elem.addr %out, %gid
    %po2 = elem.addr %out2, %gid
    %z = const i32 0
    %neg = lt %x, %z
    cond_br %neg, ^negb, ^posb
^negb:
    %t = sub.wrap %z, %x
    %c100 = const i32 100
    %big = gt %t, %c100
    cond_br %big, ^j(%c100), ^j(%t)
^posb:
    %c3 = const i32 3
    %rm = rem.wrap %x, %c3
    %isz = eq %rm, %z
    cond_br %isz, ^three, ^j(%x)
^three:
    %m3 = mul.wrap %x, %c3
    br ^j(%m3)
^j(%v: i32):
    store %po, %v
    %c1 = const i32 1
    %odd = and %v, %c1
    %isodd = ne %odd, %z
    cond_br %isodd, ^early, ^more
^early:
    ret
^more:
    %v2 = add.wrap %v, %c1
    store %po2, %v2
    ret
}
";
    let mut xs = r.edgy(64);
    xs.extend((0..64i32).map(|i| (i - 32) as u32));
    cases.push(Case {
        name: "branches".into(),
        src,
        kernel: "branches",
        args: vec![
            A::Buf(vec![SENTINEL; 128]),
            A::Buf(vec![SENTINEL; 128]),
            A::Buf(xs),
        ],
        groups: [16, 1],
        size: [8, 1],
    });

    // A loop with `continue` and `break`, both carrying block arguments.
    let mut src = header("loops", "%out: ptr<u32, global>, %a: ptr<u32, global>");
    src += &gid(8);
    src += "    %pa = elem.addr %a, %gid
    %x0 = load %pa
    %c15 = const u32 15
    %x = and %x0, %c15
    %z = const u32 0
    br ^h(%z, %z)
^h(%i: u32, %s: u32):
    %c = lt %i, %x
    cond_br %c, ^b1, ^exit(%s)
^b1:
    %c5 = const u32 5
    %is5 = eq %i, %c5
    %one = const u32 1
    %i1 = add.wrap %i, %one
    cond_br %is5, ^h(%i1, %s), ^b2
^b2:
    %c11 = const u32 11
    %is11 = eq %i, %c11
    cond_br %is11, ^exit(%s), ^b3
^b3:
    %sq = mul.wrap %i, %i
    %s1 = add.wrap %s, %sq
    br ^h(%i1, %s1)
^exit(%res: u32):
    %po = elem.addr %out, %gid
    store %po, %res
    ret
}
";
    cases.push(Case {
        name: "loops".into(),
        src,
        kernel: "loops",
        args: vec![A::Buf(vec![SENTINEL; 64]), A::Buf((0..64).collect())],
        groups: [8, 1],
        size: [8, 1],
    });

    // Nested loops; a `ret` inside the inner loop (a tail the loop absorbs).
    let mut src = header("nested", "%out: ptr<u32, global>, %a: ptr<u32, global>");
    src += &gid(8);
    src += "    %pa = elem.addr %a, %gid
    %x0 = load %pa
    %c7 = const u32 7
    %n = and %x0, %c7
    %z = const u32 0
    %po = elem.addr %out, %gid
    br ^oh(%z, %z)
^oh(%i: u32, %acc: u32):
    %oc = lt %i, %n
    cond_br %oc, ^ob, ^oexit(%acc)
^ob:
    br ^ih(%z, %acc)
^ih(%j: u32, %a2: u32):
    %ic = lt %j, %i
    cond_br %ic, ^ib, ^olatch(%a2)
^ib:
    %ij = mul.wrap %i, %j
    %c12 = const u32 12
    %hit = eq %ij, %c12
    cond_br %hit, ^ret_tail, ^ib2
^ret_tail:
    %c999 = const u32 999
    %sum = add.wrap %a2, %c999
    store %po, %sum
    ret
^ib2:
    %xr = xor %i, %j
    %a3 = add.wrap %a2, %xr
    %one = const u32 1
    %j1 = add.wrap %j, %one
    br ^ih(%j1, %a3)
^olatch(%a4: u32):
    %one2 = const u32 1
    %i1 = add.wrap %i, %one2
    br ^oh(%i1, %a4)
^oexit(%res: u32):
    store %po, %res
    ret
}
";
    cases.push(Case {
        name: "nested_loops_return".into(),
        src,
        kernel: "nested",
        args: vec![A::Buf(vec![SENTINEL; 64]), A::Buf((0..64).collect())],
        groups: [8, 1],
        size: [8, 1],
    });

    // A loop entered from one arm of a selection, whose exit is that selection's merge.
    let mut src = header("loop_in_if", "%out: ptr<u32, global>, %a: ptr<u32, global>");
    src += &gid(8);
    src += "    %pa = elem.addr %a, %gid
    %x0 = load %pa
    %c7 = const u32 7
    %x = and %x0, %c7
    %z = const u32 0
    %two = const u32 2
    %one = const u32 1
    %c = gt %x, %two
    cond_br %c, ^lh(%z, %z), ^m(%x)
^lh(%i: u32, %s: u32):
    %ic = lt %i, %x
    cond_br %ic, ^lb, ^m(%s)
^lb:
    %i2 = mul.wrap %i, %two
    %s1 = add.wrap %s, %i2
    %i1 = add.wrap %i, %one
    br ^lh(%i1, %s1)
^m(%res: u32):
    %po = elem.addr %out, %gid
    store %po, %res
    ret
}
";
    cases.push(Case {
        name: "loop_exit_is_if_merge".into(),
        src,
        kernel: "loop_in_if",
        args: vec![A::Buf(vec![SENTINEL; 32]), A::Buf((0..32).collect())],
        groups: [4, 1],
        size: [8, 1],
    });

    // Inside a loop: a selection whose arms both `continue`, then one whose arms both `break`.
    let mut src = header("arms_meet", "%out: ptr<u32, global>, %a: ptr<u32, global>");
    src += &gid(8);
    src += "    %pa = elem.addr %a, %gid
    %x = load %pa
    %z = const u32 0
    %one = const u32 1
    %c40 = const u32 40
    br ^h(%z, %z)
^h(%i: u32, %s: u32):
    %c = lt %i, %c40
    cond_br %c, ^b, ^exit(%s)
^b:
    %hit = eq %i, %x
    cond_br %hit, ^stop, ^b1
^stop:
    %c3 = const u32 3
    %big = gt %x, %c3
    cond_br %big, ^p1, ^p2
^p1:
    br ^exit(%i)
^p2:
    %s9 = add.wrap %s, %c40
    br ^exit(%s9)
^b1:
    %odd = and %i, %one
    %i1 = add.wrap %i, %one
    %isodd = ne %odd, %z
    cond_br %isodd, ^q1, ^q2
^q1:
    %s1 = add.wrap %s, %i
    br ^h(%i1, %s1)
^q2:
    %s2 = xor %s, %i
    br ^h(%i1, %s2)
^exit(%res: u32):
    %po = elem.addr %out, %gid
    store %po, %res
    ret
}
";
    cases.push(Case {
        name: "arms_meet_at_continue_and_break".into(),
        src,
        kernel: "arms_meet",
        args: vec![
            A::Buf(vec![SENTINEL; 64]),
            A::Buf((0..64).map(|i| i % 50).collect()),
        ],
        groups: [8, 1],
        size: [8, 1],
    });

    // Workgroup tree reduction: shared memory and a barrier inside a uniform loop.
    let src = "onuri.ir 0
cap(gpu)
handler(kernel)
fn @reduce(%out: ptr<i32, global>, %a: ptr<i32, global>) -> unit {
^entry:
    %sh = gpu.shared_alloc [i32; 16]
    %l = gpu.local_id 0
    %g = gpu.workgroup_id 0
    %c16 = const u32 16
    %gs = mul.wrap %g, %c16
    %gid = add.wrap %gs, %l
    %pa = elem.addr %a, %gid
    %x = load %pa
    %ps = elem.addr %sh, %l
    store %ps, %x
    gpu.barrier
    %c8 = const u32 8
    br ^h(%c8)
^h(%s: u32):
    %z = const u32 0
    %more = gt %s, %z
    cond_br %more, ^body, ^done
^body:
    %act = lt %l, %s
    cond_br %act, ^add, ^sync
^add:
    %o = add.wrap %l, %s
    %po = elem.addr %sh, %o
    %y = load %po
    %me = load %ps
    %t = add.wrap %me, %y
    store %ps, %t
    br ^sync
^sync:
    gpu.barrier
    %one = const u32 1
    %s2 = shr %s, %one
    br ^h(%s2)
^done:
    %z2 = const u32 0
    %first = eq %l, %z2
    cond_br %first, ^w, ^end
^w:
    %r = load %ps
    %pout = elem.addr %out, %g
    store %pout, %r
    br ^end
^end:
    ret
}
";
    cases.push(Case {
        name: "shared_reduce".into(),
        src: src.into(),
        kernel: "reduce",
        args: vec![A::Buf(vec![SENTINEL; 8]), A::Buf(r.edgy(128))],
        groups: [8, 1],
        size: [16, 1],
    });

    // Atomics: device scope on a buffer (relaxed, seq_cst), workgroup scope on shared memory.
    let mut src = header(
        "hist",
        "%bins: ptr<u32, global>, %a: ptr<u32, global>, %wg: ptr<u32, global>",
    );
    src += "    %cnt = gpu.shared_alloc u32\n";
    src += &gid(8);
    src += "    %z = const u32 0
    %first = eq %l, %z
    cond_br %first, ^init, ^go
^init:
    store %cnt, %z
    br ^go
^go:
    gpu.barrier
    %pa = elem.addr %a, %gid
    %x = load %pa
    %c7 = const u32 7
    %bn = and %x, %c7
    %pb = elem.addr %bins, %bn
    %one = const u32 1
    %old = atomic.rmw add %pb, %one, relaxed, device
    %old2 = atomic.rmw add %cnt, %x, acq_rel, workgroup
    %c8 = const u32 8
    %pt = elem.addr %bins, %c8
    %old3 = atomic.rmw add %pt, %one, seq_cst, device
    gpu.barrier
    cond_br %first, ^w, ^end
^w:
    %t = load %cnt
    %pw = elem.addr %wg, %g
    store %pw, %t
    br ^end
^end:
    ret
}
";
    cases.push(Case {
        name: "atomics".into(),
        src,
        kernel: "hist",
        args: vec![
            A::Buf(vec![0; 9]),
            A::Buf(r.edgy(96)),
            A::Buf(vec![SENTINEL; 12]),
        ],
        groups: [12, 1],
        size: [8, 1],
    });

    // Floats: the operations ADR-0025 decision 5 allows, each compared bit for bit.
    let mut src = header(
        "fops",
        "%out: ptr<f32, global>, %res: ptr<u32, global>, %a: ptr<f32, global>, %b: ptr<f32, global>, %ia: ptr<i32, global>",
    );
    src += &gid(8);
    src += "    %pa = elem.addr %a, %gid
    %x = load %pa
    %pb = elem.addr %b, %gid
    %y = load %pb
    %pi = elem.addr %ia, %gid
    %iv = load %pi
    %uv = zext.u32 %iv
    %c7 = const u32 7
    %base = mul.wrap %gid, %c7
    %o0 = elem.addr %out, %base
    %r0 = fadd %x, %y
    store %o0, %r0
    %k1 = const u32 1
    %o1 = elem.addr %o0, %k1
    %r1 = fsub %x, %y
    store %o1, %r1
    %k2 = const u32 2
    %o2 = elem.addr %o0, %k2
    %r2 = fmul %x, %y
    store %o2, %r2
    %k3 = const u32 3
    %o3 = elem.addr %o0, %k3
    %r3 = fneg %x
    store %o3, %r3
    %k4 = const u32 4
    %o4 = elem.addr %o0, %k4
    %r4 = fcvt.f32 %iv
    store %o4, %r4
    %k5 = const u32 5
    %o5 = elem.addr %o0, %k5
    %r5 = fcvt.f32 %uv
    store %o5, %r5
    %k6 = const u32 6
    %o6 = elem.addr %o0, %k6
    %h = const f32 0.1
    %m = fmul %x, %h
    %r6 = fadd %m, %y
    store %o6, %r6
    %c6 = const u32 6
    %qb = mul.wrap %gid, %c6
    %q0 = elem.addr %res, %qb
    %e0 = eq %x, %y
    %z0 = zext.u32 %e0
    store %q0, %z0
    %q1 = elem.addr %q0, %k1
    %e1 = ne %x, %y
    %z1 = zext.u32 %e1
    store %q1, %z1
    %q2 = elem.addr %q0, %k2
    %e2 = lt %x, %y
    %z2 = zext.u32 %e2
    store %q2, %z2
    %q3 = elem.addr %q0, %k3
    %e3 = le %x, %y
    %z3 = zext.u32 %e3
    store %q3, %z3
    %q4 = elem.addr %q0, %k4
    %e4 = gt %x, %y
    %z4 = zext.u32 %e4
    store %q4, %z4
    %q5 = elem.addr %q0, %k5
    %e5 = ge %x, %y
    %z5 = zext.u32 %e5
    store %q5, %z5
    ret
}
";
    let n = 128;
    let xs = floats(&mut r, n);
    let mut ys = floats(&mut r, n);
    for i in (0..n).step_by(5) {
        ys[i] = xs[i];
    }
    cases.push(Case {
        name: "float_ops".into(),
        src,
        kernel: "fops",
        args: vec![
            A::Buf(vec![SENTINEL; n * 7]),
            A::Buf(vec![SENTINEL; n * 6]),
            A::Buf(xs),
            A::Buf(ys),
            A::Buf(r.edgy(n)),
        ],
        groups: [(n / 8) as u32, 1],
        size: [8, 1],
    });

    // Stack slots (`Function` variables): a scalar and an array with dynamic indices.
    let mut src = header("slots", "%out: ptr<u32, global>, %a: ptr<u32, global>");
    src += "    %arr = stack.alloc [u32; 8]\n    %acc = stack.alloc u32\n";
    src += &gid(8);
    src += "    %pa = elem.addr %a, %gid
    %x = load %pa
    %z = const u32 0
    %one = const u32 1
    %c8 = const u32 8
    %c3 = const u32 3
    %c5 = const u32 5
    %c7 = const u32 7
    store %acc, %z
    br ^fill(%z)
^fill(%i: u32):
    %fc = lt %i, %c8
    cond_br %fc, ^fb, ^sum(%z)
^fb:
    %i3 = mul.wrap %i, %c3
    %v = add.wrap %x, %i3
    %p = elem.addr %arr, %i
    store %p, %v
    %i1 = add.wrap %i, %one
    br ^fill(%i1)
^sum(%j: u32):
    %sc = lt %j, %c8
    cond_br %sc, ^sb, ^done
^sb:
    %j5 = mul.wrap %j, %c5
    %ix = and %j5, %c7
    %q = elem.addr %arr, %ix
    %w = load %q
    %old = load %acc
    %wj = mul.wrap %w, %j
    %nw = add.wrap %old, %wj
    store %acc, %nw
    %j1 = add.wrap %j, %one
    br ^sum(%j1)
^done:
    %res = load %acc
    %po = elem.addr %out, %gid
    store %po, %res
    ret
}
";
    cases.push(Case {
        name: "stack_slots".into(),
        src,
        kernel: "slots",
        args: vec![A::Buf(vec![SENTINEL; 32]), A::Buf(r.edgy(32))],
        groups: [4, 1],
        size: [8, 1],
    });

    // A 2-D grid: every id in both dimensions.
    let src = "onuri.ir 0
cap(gpu)
handler(kernel)
fn @grid2d(%out: ptr<u32, global>) -> unit {
^entry:
    %lx = gpu.local_id 0
    %ly = gpu.local_id 1
    %gx = gpu.workgroup_id 0
    %gy = gpu.workgroup_id 1
    %c2 = const u32 2
    %c4 = const u32 4
    %c12 = const u32 12
    %c10 = const u32 10
    %c100 = const u32 100
    %c1000 = const u32 1000
    %gy2 = mul.wrap %gy, %c2
    %row = add.wrap %gy2, %ly
    %gx4 = mul.wrap %gx, %c4
    %col = add.wrap %gx4, %lx
    %r12 = mul.wrap %row, %c12
    %ix = add.wrap %r12, %col
    %a = mul.wrap %ly, %c10
    %b = mul.wrap %gx, %c100
    %c = mul.wrap %gy, %c1000
    %s1 = add.wrap %lx, %a
    %s2 = add.wrap %s1, %b
    %s3 = add.wrap %s2, %c
    %po = elem.addr %out, %ix
    store %po, %s3
    ret
}
";
    cases.push(Case {
        name: "grid_2d".into(),
        src: src.into(),
        kernel: "grid2d",
        args: vec![A::Buf(vec![SENTINEL; 48])],
        groups: [3, 2],
        size: [4, 2],
    });

    // `bool` logic and comparisons, and `cond_br` to one block with two argument lists.
    let mut src = header(
        "logic",
        "%out: ptr<u32, global>, %a: ptr<u32, global>, %b: ptr<u32, global>",
    );
    src += &gid(8);
    src += "    %pa = elem.addr %a, %gid
    %x = load %pa
    %pb = elem.addr %b, %gid
    %y = load %pb
    %c3 = const u32 3
    %p = lt %x, %y
    %q = eq %x, %c3
    %r0 = and %p, %q
    %r1 = or %p, %q
    %r2 = xor %p, %q
    %r3 = not %p
    %r4 = eq %p, %q
    %r5 = ne %p, %q
    %t = const bool true
    %r6 = and %r3, %t
    cond_br %p, ^j(%r1, %x), ^j(%r2, %y)
^j(%bb: bool, %v: u32):
    %c8 = const u32 8
    %base = mul.wrap %gid, %c8
    %o0 = elem.addr %out, %base
    %z0 = zext.u32 %r0
    store %o0, %z0
    %k1 = const u32 1
    %o1 = elem.addr %o0, %k1
    %z1 = zext.u32 %r4
    store %o1, %z1
    %k2 = const u32 2
    %o2 = elem.addr %o0, %k2
    %z2 = zext.u32 %r5
    store %o2, %z2
    %k3 = const u32 3
    %o3 = elem.addr %o0, %k3
    %z3 = zext.u32 %r6
    store %o3, %z3
    %k4 = const u32 4
    %o4 = elem.addr %o0, %k4
    %z4 = zext.u32 %bb
    store %o4, %z4
    %k5 = const u32 5
    %o5 = elem.addr %o0, %k5
    store %o5, %v
    %k6 = const u32 6
    %o6 = elem.addr %o0, %k6
    %z6 = sext.u32 %r1
    store %o6, %z6
    %k7 = const u32 7
    %o7 = elem.addr %o0, %k7
    %z7 = zext.u32 %r2
    store %o7, %z7
    ret
}
";
    let xs: Vec<u32> = (0..64).map(|i| i % 7).collect();
    let ys: Vec<u32> = (0..64).map(|i| (i * 3) % 5).collect();
    cases.push(Case {
        name: "bool_logic".into(),
        src,
        kernel: "logic",
        args: vec![A::Buf(vec![SENTINEL; 64 * 8]), A::Buf(xs), A::Buf(ys)],
        groups: [8, 1],
        size: [8, 1],
    });

    // 1x1 grid of one invocation.
    let mut src = header("one", "%out: ptr<i32, global>, %v: i32");
    src += "    %z = const u32 0
    %p = elem.addr %out, %z
    %c = const i32 -2147483648
    %s = add.wrap %v, %c
    store %p, %s
    ret
}
";
    cases.push(Case {
        name: "grid_1x1".into(),
        src,
        kernel: "one",
        args: vec![A::Buf(vec![SENTINEL]), A::Scalar(0x8000_0000)],
        groups: [1, 1],
        size: [1, 1],
    });

    // Every literal form of each type (review of #158, B1): integer literals of `f32` round
    // once to nearest-even, as in the interpreter; integer extremes; `bool`.
    let flits = [
        "3",
        "16777217",
        "-16777217",
        "16777219",
        "2147483647",
        "-2147483648",
        "4294967295",
        "0",
        "-0.0",
        "0.5",
        "0.1",
        "-3.75",
    ];
    let ilits = ["-2147483648", "2147483647", "-1", "0", "7"];
    let ulits = ["4294967295", "2147483648", "0", "1"];
    let mut src = header(
        "lits",
        "%of: ptr<f32, global>, %oi: ptr<i32, global>, %ou: ptr<u32, global>",
    );
    src += "    %h = const f32 0.5\n";
    for (k, l) in flits.iter().enumerate() {
        src += &format!(
            "    %f{k} = const f32 {l}\n    %g{k} = fadd %f{k}, %h\n    %x{k} = const u32 {k}\n    %pf{k} = elem.addr %of, %x{k}\n    store %pf{k}, %g{k}\n"
        );
    }
    for (k, l) in ilits.iter().enumerate() {
        src += &format!(
            "    %i{k} = const i32 {l}\n    %y{k} = const u32 {k}\n    %pi{k} = elem.addr %oi, %y{k}\n    store %pi{k}, %i{k}\n"
        );
    }
    for (k, l) in ulits.iter().enumerate() {
        src += &format!(
            "    %u{k} = const u32 {l}\n    %pu{k} = elem.addr %ou, %y{k}\n    store %pu{k}, %u{k}\n"
        );
    }
    let nb = ulits.len();
    src += &format!(
        "    %bt = const bool true\n    %bf = const bool false\n    %bx = xor %bt, %bf\n    %bz = zext.u32 %bx\n    %yb = const u32 {nb}\n    %pb = elem.addr %ou, %yb\n    store %pb, %bz\n    ret\n}}\n"
    );
    cases.push(Case {
        name: "literals".into(),
        src,
        kernel: "lits",
        args: vec![
            A::Buf(vec![SENTINEL; flits.len()]),
            A::Buf(vec![SENTINEL; ilits.len()]),
            A::Buf(vec![SENTINEL; ulits.len() + 1]),
        ],
        groups: [1, 1],
        size: [1, 1],
    });

    cases.push(matmul_case(33, 17, 9));
    cases.push(matmul_case(64, 64, 64));
    cases.push(matmul_case(257, 129, 65));
    cases.push(device_table_case());
    cases.extend(driver_cases());
    cases.extend(issue_173_cases());
    // ADR-0039 decision 2: with `DontUnroll` on its loops this module crashes llvmpipe
    // (Mesa 25.1.5). It is here so that a change of the loop control meets it.
    cases.push(from_repro(
        "lavapipe_dont_unroll_seed_967",
        include_str!("lavapipe_dont_unroll_seed_967.oir"),
    ));
    cases
}

/// The two structured shapes of issue #173, which `cfg` refused at first (ADR-0033 decision
/// 3): a `return` inside one arm of a selection whose other paths join, and a loop with both
/// a `break` and a `return`, in either order. 8 invocations, each with its own input word, so
/// every path is taken by some invocation.
pub fn issue_173_cases() -> Vec<Case> {
    let params = "%out: ptr<u32, global>, %a: ptr<u32, global>";
    let pre = "    %l = gpu.local_id 0\n    %po = elem.addr %out, %l\n    %pa = elem.addr %a, %l\n    %x = load %pa\n    %z = const u32 0\n    %one = const u32 1\n    %two = const u32 2\n    %three = const u32 3\n    %c77 = const u32 77\n    %c100 = const u32 100\n";
    let case = |name: &str, body: &str| Case {
        name: name.into(),
        src: format!("{}{pre}{body}}}\n", header("k", params)),
        kernel: "k",
        args: vec![
            A::Buf(vec![SENTINEL; 8]),
            A::Buf(vec![0, 1, 2, 3, 7, 200, 0xFFFF_FFFF, 100]),
        ],
        groups: [1, 1],
        size: [8, 1],
    };
    // if x == 0 { m = 1 } else { if x > 100 { out = 77; return } m = x * 2 }; out = m + 3
    let ret_in_arm = "    %q = eq %x, %z
    cond_br %q, ^t, ^e
^t:
    br ^j(%one)
^e:
    %q2 = gt %x, %c100
    cond_br %q2, ^r, ^k
^r:
    store %po, %c77
    ret
^k:
    %d = mul.wrap %x, %two
    br ^j(%d)
^j(%m: u32):
    %y = add.wrap %m, %three
    store %po, %y
    ret
";
    // The same inside a loop, where the join is followed by the back edge.
    let ret_in_arm_in_loop = "    br ^h(%z, %z)
^h(%i: u32, %acc: u32):
    %c = lt %i, %three
    cond_br %c, ^b, ^x(%acc)
^b:
    %i1 = add.wrap %i, %one
    %q = eq %x, %i
    cond_br %q, ^t, ^e
^t:
    br ^j(%one)
^e:
    %q2 = gt %x, %c100
    cond_br %q2, ^r, ^k
^r:
    store %po, %c77
    ret
^k:
    br ^j(%two)
^j(%m: u32):
    %acc1 = add.wrap %acc, %m
    br ^h(%i1, %acc1)
^x(%res: u32):
    store %po, %res
    ret
";
    // for i in 0..3 { acc += i + 1; if FIRST; if SECOND }: a `break` when x == i, a `return`
    // (after a store) when x > 100, in the two orders.
    let loop_with = |first: &str, second: &str| {
        format!(
            "    br ^h(%z, %z)
^h(%i: u32, %acc: u32):
    %c = lt %i, %three
    cond_br %c, ^b, ^x(%acc)
^b:
    %i1 = add.wrap %i, %one
    %acc1 = add.wrap %acc, %i1
    %q = eq %x, %i
    %q2 = gt %x, %c100
    cond_br {first}, ^k
^k:
    cond_br {second}, ^k2
^r:
    store %po, %c77
    ret
^k2:
    br ^h(%i1, %acc1)
^x(%res: u32):
    store %po, %res
    ret
"
        )
    };
    vec![
        case("return_in_selection_arm", ret_in_arm),
        case("return_in_selection_arm_in_loop", ret_in_arm_in_loop),
        case(
            "loop_break_then_return",
            &loop_with("%q, ^x(%acc1)", "%q2, ^r"),
        ),
        case(
            "loop_return_then_break",
            &loop_with("%q2, ^r", "%q, ^x(%acc1)"),
        ),
    ]
}

/// A case from the text `irsmith`'s `Kernel::repro` writes (and `tests/smith.rs` saves for a
/// failing seed): the kernel `@k`, with its launch and arguments in the comment lines
/// `; launch @k: groups [x, y], workgroup size [x, y]`, `; argument N: buffer of L words: ...`
/// and `; argument N: scalar V`.
pub fn from_repro(name: &str, text: &str) -> Case {
    let nums = |s: &str| -> Vec<u32> {
        s.split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(|w| match w.strip_prefix("0x") {
                Some(h) => u32::from_str_radix(h, 16),
                None => w.parse(),
            })
            .map(|r| r.unwrap_or_else(|e| panic!("{name}: {e} in `{s}`")))
            .collect()
    };
    let (mut groups, mut size, mut args) = ([1, 1], [1, 1], Vec::new());
    for l in text.lines() {
        if let Some(r) = l.strip_prefix("; launch @k: groups ") {
            let n = nums(&r.replace("workgroup size", ""));
            (groups, size) = ([n[0], n[1]], [n[2], n[3]]);
        } else if let Some(r) = l.strip_prefix("; argument ") {
            let r = r.split_once(": ").expect("argument").1;
            match r.strip_prefix("scalar ") {
                Some(v) => args.push(A::Scalar(nums(v)[0])),
                None => args.push(A::Buf(nums(r.split_once(": ").expect("words").1))),
            }
        }
    }
    Case {
        name: name.into(),
        src: text.into(),
        kernel: "k",
        args,
        groups,
        size,
    }
}

/// Issue #115's positive counterpart (ADR-0033 decision 4): a const table kept in device
/// memory, a stack slot filled from constants, and read through a data-dependent index.
/// `tests/errors.rs` checks that the same table as host `rodata` is refused and means the
/// same on the interpreter; here the device form runs on a device too.
pub fn device_table_case() -> Case {
    let mut src = header("k", "%out: ptr<i32, global>, %a: ptr<u32, global>");
    src += "    %t = stack.alloc [i32; 4]\n";
    for (k, v) in DEVICE_TABLE.iter().enumerate() {
        src += &format!(
            "    %k{k} = const u32 {k}\n    %e{k} = const i32 {v}\n    %q{k} = elem.addr %t, %k{k}\n    store %q{k}, %e{k}\n"
        );
    }
    src += DEVICE_TABLE_READ;
    src += "}\n";
    Case {
        name: "table_in_device_memory".into(),
        src,
        kernel: "k",
        args: vec![
            A::Buf(vec![SENTINEL; 8]),
            A::Buf(vec![0, 1, 2, 3, 7, 6, 5, 4]),
        ],
        groups: [1, 1],
        size: [8, 1],
    }
}

/// The table of [`device_table_case`].
pub const DEVICE_TABLE: [i32; 4] = [10, -20, 30, -40];
/// The read of [`device_table_case`]: `out[l] = t[a[l] & 3]` for the table pointer `%t`.
pub const DEVICE_TABLE_READ: &str = "    %l = gpu.local_id 0\n    %pa = elem.addr %a, %l\n    %x = load %pa\n    %c3 = const u32 3\n    %i = and %x, %c3\n    %p = elem.addr %t, %i\n    %v = load %p\n    %po = elem.addr %out, %l\n    store %po, %v\n    ret\n";

/// The name prefix of the kernels pinned for ADR-0039 decision 1 (a `stack.alloc` array, a
/// push-constant value stored into it, an access through a non-constant index).
pub const NV_ARRAY: &str = "nv_local_array_";
/// The name prefix of the kernels pinned for ADR-0039 decision 2 (a loop that runs once).
pub const NV_LOOP: &str = "nv_loop_once_";

/// The kernels of issue #183 (ADR-0039): valid modules that the NVIDIA driver 580.178.04
/// miscompiled before cg-spirv's two workarounds, and their neighbours. Each must agree with
/// the interpreter on every device. `tests/vulkan.rs` also runs each without the workaround
/// and reports, without gating, what the driver does then.
pub fn driver_cases() -> Vec<Case> {
    let mut cases = Vec::new();

    // Decision 1. 21 invocations; each writes its own slot of `out`.
    // (name, element type, array length, elements written, index, access through the
    // dynamic pointer `%p`). Element 0 gets the push constant, the others constants.
    let load = "    %v = load %p\n";
    let arrays: [(&str, &str, u32, u32, &str, &str); 10] = [
        // The reduced kernel of issue #183 (seed 501 and nine others), as the review of
        // #184 isolated it: 16 instructions.
        (
            "seed_501",
            "i32",
            1,
            1,
            "    %zi = const i32 0\n    %x = and %s0, %zi\n",
            load,
        ),
        (
            "rem_local_id",
            "i32",
            1,
            1,
            "    %one = const u32 1\n    %x = rem.wrap %l, %one\n",
            load,
        ),
        (
            "and_local_id",
            "i32",
            1,
            1,
            "    %zu = const u32 0\n    %x = and %l, %zu\n",
            load,
        ),
        (
            "two_elements",
            "i32",
            2,
            2,
            "    %zi = const i32 0\n    %x = and %s0, %zi\n",
            load,
        ),
        // Only element 0 is written, and only element 0 is read.
        (
            "two_elements_one_written",
            "i32",
            2,
            1,
            "    %zi = const i32 0\n    %x = and %s0, %zi\n",
            load,
        ),
        (
            "four_elements_one_written",
            "i32",
            4,
            1,
            "    %zi = const i32 0\n    %x = and %s0, %zi\n",
            load,
        ),
        (
            "four_elements",
            "i32",
            4,
            4,
            "    %zi = const i32 0\n    %x = and %s0, %zi\n",
            load,
        ),
        // Every element is read: the index is the invocation's id modulo the length.
        (
            "four_elements_any_index",
            "i32",
            4,
            4,
            "    %four = const u32 4\n    %x = rem.wrap %gid, %four\n",
            load,
        ),
        (
            "u32_array",
            "u32",
            1,
            1,
            "    %zu = const u32 0\n    %x = and %s0, %zu\n",
            load,
        ),
        // The store goes through the dynamic pointer as well.
        (
            "dynamic_store",
            "i32",
            1,
            1,
            "    %zi = const i32 0\n    %x = and %s0, %zi\n",
            "    store %p, %s0\n    %v = load %p\n",
        ),
    ];
    for (name, t, n, written, index, access) in arrays {
        let mut src = header(
            "k",
            &format!("%out: ptr<{t}, global>, %bins: ptr<i32, global>, %s0: {t}"),
        );
        src += &gid(7);
        src += &format!("    %own = elem.addr %out, %gid\n    %arr = stack.alloc [{t}; {n}]\n");
        for k in 0..written {
            src += &format!("    %c{k} = const u32 {k}\n    %p{k} = elem.addr %arr, %c{k}\n");
            if k == 0 {
                src += "    store %p0, %s0\n";
            } else {
                src += &format!(
                    "    %e{k} = const {t} {}\n    store %p{k}, %e{k}\n",
                    100 + k
                );
            }
        }
        src += index;
        src += "    %p = elem.addr %arr, %x\n";
        src += access;
        src += "    store %own, %v\n    ret\n}\n";
        cases.push(Case {
            name: format!("{NV_ARRAY}{name}"),
            src,
            kernel: "k",
            args: vec![
                A::Buf(vec![SENTINEL; 21]),
                A::Buf(vec![1, 2, 3, 4]),
                A::Scalar(0xFFFF_FFD3),
            ],
            groups: [3, 1],
            size: [7, 1],
        });
    }

    // Decision 2. One invocation (`LocalSize 1 1 1`); a loop that runs once compares its
    // counter, 0, with a value that is all ones: the complement of the local id, 0.
    // (name, the value, the comparison)
    let m = "    %m = const u32 4294967295\n";
    let loops: [(&str, String, &str); 6] = [
        ("eq_not", "    %v = not %l\n".into(), "eq %i, %v"),
        ("ne_not", "    %v = not %l\n".into(), "ne %i, %v"),
        ("ge_not", "    %v = not %l\n".into(), "ge %i, %v"),
        ("lt_not", "    %v = not %l\n".into(), "lt %i, %v"),
        ("eq_xor", format!("{m}    %v = xor %l, %m\n"), "eq %i, %v"),
        (
            "le_sub",
            format!("{m}    %v = sub.wrap %m, %l\n"),
            "le %v, %i",
        ),
    ];
    for (name, value, cmp) in loops {
        let mut src = header("k", "%out: ptr<i32, global>");
        src += "    %l = gpu.local_id 0\n    %po = elem.addr %out, %l\n";
        src += &value;
        src += &format!(
            "    %z = const u32 0\n    %one = const u32 1\n    br ^h(%z)\n^h(%i: u32):\n    %c = lt %i, %one\n    cond_br %c, ^b, ^x\n^b:\n    %i1 = add.wrap %i, %one\n    %q = {cmp}\n    %r = zext.i32 %q\n    store %po, %r\n    br ^h(%i1)\n^x:\n    ret\n}}\n"
        );
        cases.push(Case {
            name: format!("{NV_LOOP}{name}"),
            src,
            kernel: "k",
            args: vec![A::Buf(vec![SENTINEL; 4])],
            groups: [1, 1],
            size: [1, 1],
        });
    }
    // The same with the local id in y, of a workgroup of 4 by 1, and with the product of the
    // local id and the workgroup id: what matters is a dimension of size 1.
    for (name, defs, size) in [
        (
            "local_id_y",
            "    %lx = gpu.local_id 0\n    %l = gpu.local_id 1\n    %po = elem.addr %out, %lx\n    %v = not %l\n",
            [4, 1],
        ),
        (
            "mul_workgroup_id",
            "    %l = gpu.local_id 0\n    %po = elem.addr %out, %l\n    %w = gpu.workgroup_id 0\n    %d = mul.wrap %w, %l\n    %v = not %d\n",
            [1, 1],
        ),
    ] {
        let mut src = header("k", "%out: ptr<i32, global>");
        src += defs;
        src += "    %z = const u32 0\n    %one = const u32 1\n    br ^h(%z)\n^h(%i: u32):\n    %c = lt %i, %one\n    cond_br %c, ^b, ^x\n^b:\n    %i1 = add.wrap %i, %one\n    %q = eq %i, %v\n    %r = zext.i32 %q\n    store %po, %r\n    br ^h(%i1)\n^x:\n    ret\n}\n";
        cases.push(Case {
            name: format!("{NV_LOOP}{name}"),
            src,
            kernel: "k",
            args: vec![A::Buf(vec![SENTINEL; 4])],
            groups: [1, 1],
            size,
        });
    }
    // The reduced kernel of seed 1188: the loop that runs once is nested in a loop that runs
    // three times, and the result is carried out through block parameters.
    let mut src = header("k", "%out: ptr<i32, global>, %s0: i32");
    src += "    %l = gpu.local_id 0
    %v = not %l
    %three = const u32 3
    %z = const u32 0
    %one = const u32 1
    br ^h(%z, %s0)
^h(%i: u32, %acc: i32):
    %c = lt %i, %three
    cond_br %c, ^b, ^x(%acc)
^b:
    %i1 = add.wrap %i, %one
    br ^h2(%z, %acc)
^h2(%j: u32, %acc2: i32):
    %c2 = lt %j, %one
    cond_br %c2, ^b2, ^x2(%acc2)
^b2:
    %j1 = add.wrap %j, %one
    %q = ge %j, %v
    %r = zext.i32 %q
    br ^h2(%j1, %r)
^x2(%r2: i32):
    br ^h(%i1, %r2)
^x(%res: i32):
    %po = elem.addr %out, %z
    store %po, %res
    ret
}
";
    cases.push(Case {
        name: format!("{NV_LOOP}seed_1188"),
        src,
        kernel: "k",
        args: vec![A::Buf(vec![SENTINEL; 4]), A::Scalar(0x13)],
        groups: [1, 1],
        size: [1, 1],
    });
    cases
}
