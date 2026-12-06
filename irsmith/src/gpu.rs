//! The `gpu` profile (ADR-0025 criterion 5b, "Differential fuzzing"): random kernels of
//! verifier-valid IR under `cap(gpu)`, integer types only, with their buffers and grid.
//!
//! The host backends' generator ([`crate::generator`]) needs no undefined-behaviour filter,
//! because IR v0 defines every result. A kernel on a device is different: a trap, an access
//! outside a buffer, a read of memory never written, a data race and a barrier in non-uniform
//! control flow have no defined device result (ADR-0027 decisions 1, 5 and 8). A kernel made
//! here therefore has one meaning **by construction** (ADR-0033 decision 2):
//!
//! - **No trap.** Arithmetic is `.wrap`; `div`/`rem` only by a constant that cannot trap;
//!   shifts by a constant below 32.
//! - **No access outside an object.** Every index is the invocation's own slot, a constant in
//!   range, or a value reduced into range (`rem.wrap` by the length, or `and` with a mask).
//! - **No read of unwritten memory.** Every stack slot is filled in the entry block; shared
//!   memory is written by every invocation (or by the first one, for the counter) before the
//!   first barrier; the host fills every buffer.
//! - **No data race.**
//!   - The output buffer is written and read only at the invocation's own slots, the
//!     per-workgroup buffer only by the workgroup's first invocation.
//!   - The input buffers are only read.
//!   - The accumulator buffer is only updated with `atomic.rmw add`, and the old value it
//!     returns there (the one result that depends on the schedule) is never used.
//!   - Shared memory alternates between barrier-separated phases: a *read* phase, where any
//!     invocation loads any element and nothing writes, and a *write* phase, where an
//!     invocation touches only its own element and adds atomically to the shared counter.
//! - **Barriers only in uniform control flow.** A barrier is at the kernel's top level or
//!   directly in the body of a loop whose bound, `break`, `continue` and `return` conditions
//!   are all workgroup-uniform; a kernel with barriers returns only under uniform conditions.
//!   The generator's notion of uniform (constants, scalar parameters, `gpu.workgroup_id`, pure
//!   operations on those, and the counter of a uniform loop) is inside what
//!   `cg-spirv/src/uniform.rs` proves, so no generated barrier is refused.
//!
//! Inside those limits the shapes are random: nested selections with block arguments, two
//! edges to one block, counted loops with `break` and `continue`, early returns, stack slots
//! with dynamic indices, both signednesses, 1-D and 2-D grids of one or several workgroups.
//!
//! Two structured shapes are left out because `cg-spirv` refuses them today (issue #173): a
//! `return` inside a selection arm, and a loop with both a `break` and a `return`. So that a
//! wrong instruction is seen, block arguments and the first output slot are often a digest
//! (`acc * 31 + v`, wrapping) of the values in scope.
//!
//! The kernels are IR text (the corpus's form), so a failing seed prints as its own repro.
//! The comparison on a Vulkan device is `cg-spirv/tests/smith.rs`; `irsmith` itself does not
//! depend on `cg-spirv` or on Vulkan.

use crate::generator::Rng;

/// The kernel's name in every generated module.
pub const KERNEL: &str = "k";

/// What the host puts in a buffer before the launch where the kernel writes results.
pub const SENTINEL: u32 = 0xDEAD_BEEF;

/// A kernel argument, in parameter order: a buffer of 32-bit words or a scalar.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    Buf(Vec<u32>),
    Scalar(u32),
}

/// One generated kernel with its launch.
#[derive(Clone, Debug)]
pub struct Kernel {
    pub seed: u64,
    /// The module as IR text.
    pub src: String,
    pub args: Vec<Arg>,
    /// Workgroups in x and y.
    pub groups: [u32; 2],
    /// The workgroup size in x and y (`LocalSize`, and the interpreter's launch size).
    pub size: [u32; 2],
    /// What the kernel uses, for the test's shape statistics.
    pub shape: Shape,
}

/// Which constructs a kernel has (so the smoke test can check the profile's spread).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shape {
    pub barriers: u32,
    pub loops: u32,
    pub sync_loops: u32,
    pub ifs: u32,
    pub returns: u32,
    pub atomics: u32,
    pub slots: bool,
    pub two_d: bool,
}

impl Kernel {
    /// The kernel as a repro: its IR text under comments with the seed, the launch and
    /// `notes`. The text parses as it is.
    pub fn repro(&self, notes: &[String]) -> String {
        let mut s = format!(
            "; irsmith gpu profile, seed {}\n; launch @{KERNEL}: groups {:?}, workgroup size {:?}\n",
            self.seed, self.groups, self.size
        );
        for n in notes {
            s += &format!("; {}\n", n.replace('\n', " "));
        }
        for (i, a) in self.args.iter().enumerate() {
            match a {
                Arg::Buf(w) => {
                    let ws: Vec<String> = w.iter().map(|x| format!("{x:#x}")).collect();
                    s += &format!(
                        "; argument {i}: buffer of {} words: {}\n",
                        w.len(),
                        ws.join(" ")
                    );
                }
                Arg::Scalar(v) => s += &format!("; argument {i}: scalar {v:#x}\n"),
            }
        }
        s + &self.src
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum T {
    I32,
    U32,
    Bool,
}

impl T {
    fn name(self) -> &'static str {
        match self {
            T::I32 => "i32",
            T::U32 => "u32",
            T::Bool => "bool",
        }
    }
}

#[derive(Clone, Debug)]
struct Val {
    name: String,
    ty: T,
    /// Workgroup-uniform, in the sense of `cg-spirv/src/uniform.rs` (or stricter).
    uni: bool,
}

/// Shared-memory phase (see the module comment).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Read,
    Write,
}

struct Loop {
    head: String,
    exit: String,
    /// The counter's next value, made at the start of the body.
    next: String,
    acc_ty: T,
    /// Every exit of the loop is taken under a uniform condition in uniform control flow.
    uniform: bool,
    /// The phase the loop is entered and left in, for a loop with barriers.
    sync: bool,
    /// A `break` of this loop is behind the current point.
    broke: bool,
    /// A `return` inside this loop is behind the current point.
    returned: bool,
}

/// Where a statement list is: what it may do besides plain statements.
#[derive(Clone, Copy)]
struct Level {
    /// Directly in the body of the innermost loop: `break` and `continue` are possible.
    loop_top: bool,
    /// A barrier is possible here (kernel top level, or directly in a sync loop's body).
    barrier: bool,
}

struct G {
    r: Rng,
    out: String,
    n: usize,
    vals: Vec<Val>,
    loops: Vec<Loop>,
    shape: Shape,
    /// The kernel has barriers and shared memory.
    barriers: bool,
    /// Shared memory has its first contents (the entry block's barrier is behind).
    shared_ready: bool,
    phase: Phase,
    /// No enclosing selection or loop of the current point branches on a non-uniform value.
    ctx_uni: bool,
    depth: u32,
    /// Selections the current point is inside an arm of.
    arms: u32,
    budget: i32,
    // Parameters and entry-block values.
    out_ty: T,
    in_ty: [T; 2],
    in_len: [u32; 2],
    bins_ty: T,
    bins_len: u32,
    slots_per: u32,
    arr: Option<(T, u32)>,
    cell: Option<T>,
    sh_ty: T,
    locals: u32,
}

const EDGES: [u32; 12] = [
    0,
    1,
    2,
    0xFFFF_FFFF,
    0x8000_0000,
    0x7FFF_FFFF,
    0x8000_0001,
    7,
    0xFFFF_FFF9,
    3,
    0xFFFF_FFFD,
    31,
];

fn word(r: &mut Rng) -> u32 {
    match r.below(4) {
        0 => *r.pick(&EDGES),
        1 => r.below(64) as u32,
        2 => (r.below(64) as u32).wrapping_neg(),
        _ => r.word() as u32,
    }
}

fn lit(t: T, w: u32) -> String {
    match t {
        T::I32 => (w as i32).to_string(),
        T::U32 => w.to_string(),
        T::Bool => (w & 1 == 1).to_string(),
    }
}

/// Generates the kernel of `seed`. The same seed gives the same kernel everywhere.
pub fn generate(seed: u64) -> Kernel {
    let mut r = Rng::new(seed ^ 0x6770_755f_6b65_726e);
    let int = |r: &mut Rng| if r.chance(50) { T::I32 } else { T::U32 };
    // The grid: 1x1 up to a few workgroups of up to 32 invocations, sometimes 2-D.
    let two_d = r.chance(30);
    let size = if two_d {
        [*r.pick(&[1u32, 2, 3, 4, 8]), *r.pick(&[1u32, 2, 3, 4])]
    } else {
        [*r.pick(&[1u32, 1, 2, 3, 4, 7, 8, 16, 32]), 1]
    };
    let groups = if two_d {
        [r.range(1, 3) as u32, r.range(1, 3) as u32]
    } else {
        [*r.pick(&[1u32, 1, 2, 3, 5]), 1]
    };
    let locals = size[0] * size[1];
    let total = locals * groups[0] * groups[1];
    let barriers = r.chance(45);
    let mut g = G {
        out: String::new(),
        n: 0,
        vals: Vec::new(),
        loops: Vec::new(),
        shape: Shape {
            two_d,
            ..Shape::default()
        },
        barriers,
        shared_ready: false,
        phase: Phase::Write,
        ctx_uni: true,
        depth: 0,
        arms: 0,
        budget: r.range(6, 40) as i32,
        out_ty: int(&mut r),
        in_ty: [int(&mut r), int(&mut r)],
        in_len: [
            // Sometimes one element per invocation, sometimes any length.
            if r.chance(50) {
                total
            } else {
                r.range(1, 70) as u32
            },
            r.range(1, 33) as u32,
        ],
        bins_ty: int(&mut r),
        bins_len: r.range(1, 9) as u32,
        slots_per: r.range(1, 6) as u32,
        arr: r.chance(50).then(|| (int(&mut r), r.range(1, 8) as u32)),
        cell: r.chance(40).then(|| int(&mut r)),
        sh_ty: int(&mut r),
        locals,
        r,
    };
    let scalars: Vec<T> = (0..g.r.below(4)).map(|_| int(&mut g.r)).collect();
    g.shape.slots = g.arr.is_some() || g.cell.is_some();

    let mut params = format!(
        "%out: ptr<{}, global>, %a: ptr<{}, global>, %b: ptr<{}, global>, %bins: ptr<{}, global>, %wg: ptr<{}, global>",
        g.out_ty.name(),
        g.in_ty[0].name(),
        g.in_ty[1].name(),
        g.bins_ty.name(),
        g.sh_ty.name(),
    );
    for (k, t) in scalars.iter().enumerate() {
        params += &format!(", %s{k}: {}", t.name());
        g.vals.push(Val {
            name: format!("%s{k}"),
            ty: *t,
            uni: true,
        });
    }
    g.out = format!(
        "onuri.ir 0\ncap(gpu)\nhandler(kernel)\nfn @{KERNEL}({params}) -> unit {{\n^entry:\n"
    );
    g.entry(size, groups);
    g.stmts(
        i32::MAX,
        Level {
            loop_top: false,
            barrier: g.barriers,
        },
    );
    g.finish();

    let mut args = vec![
        Arg::Buf(vec![SENTINEL; (total * g.slots_per) as usize]),
        Arg::Buf((0..g.in_len[0]).map(|_| word(&mut g.r)).collect()),
        Arg::Buf((0..g.in_len[1]).map(|_| word(&mut g.r)).collect()),
        Arg::Buf((0..g.bins_len).map(|_| word(&mut g.r)).collect()),
        Arg::Buf(vec![SENTINEL; (groups[0] * groups[1]) as usize]),
    ];
    for _ in &scalars {
        args.push(Arg::Scalar(word(&mut g.r)));
    }
    Kernel {
        seed,
        src: g.out,
        args,
        groups,
        size,
        shape: g.shape,
    }
}

impl G {
    fn fresh(&mut self, p: &str) -> String {
        self.n += 1;
        format!("%{p}{}", self.n)
    }
    fn label(&mut self, p: &str) -> String {
        self.n += 1;
        format!("^{p}{}", self.n)
    }
    fn line(&mut self, s: &str) {
        self.out += "    ";
        self.out += s;
        self.out.push('\n');
    }
    fn open(&mut self, label: &str, params: &[(&str, T)]) {
        self.out += label;
        if !params.is_empty() {
            let ps: Vec<String> = params
                .iter()
                .map(|(n, t)| format!("{n}: {}", t.name()))
                .collect();
            self.out += &format!("({})", ps.join(", "));
        }
        self.out += ":\n";
    }
    /// Emits `dest = rhs` and gives the value (not yet in the pool).
    fn def(&mut self, p: &str, ty: T, uni: bool, rhs: &str) -> Val {
        let name = self.fresh(p);
        self.line(&format!("{name} = {rhs}"));
        Val { name, ty, uni }
    }
    fn push(&mut self, v: Val) -> Val {
        self.vals.push(v.clone());
        v
    }
    fn konst(&mut self, ty: T, w: u32) -> Val {
        let l = lit(ty, w);
        self.def("c", ty, true, &format!("const {} {l}", ty.name()))
    }
    fn int_ty(&mut self) -> T {
        if self.r.chance(50) { T::I32 } else { T::U32 }
    }

    /// A value of type `ty`: one of the pool (recent ones more often), or a new constant.
    fn pick(&mut self, ty: T) -> Val {
        let have: Vec<usize> = (0..self.vals.len())
            .filter(|&i| self.vals[i].ty == ty)
            .collect();
        if have.is_empty() || self.r.chance(15) {
            let w = word(&mut self.r);
            return self.konst(ty, w);
        }
        let k = if self.r.chance(50) {
            have.len() - 1 - self.r.below(have.len().min(4) as u64) as usize
        } else {
            self.r.below(have.len() as u64) as usize
        };
        self.vals[have[k]].clone()
    }
    /// A uniform value of type `ty`.
    fn pick_uni(&mut self, ty: T) -> Val {
        let have: Vec<usize> = (0..self.vals.len())
            .filter(|&i| self.vals[i].ty == ty && self.vals[i].uni)
            .collect();
        if have.is_empty() || self.r.chance(20) {
            let w = word(&mut self.r);
            return self.konst(ty, w);
        }
        self.vals[*self.r.pick(&have)].clone()
    }
    fn pick_int(&mut self) -> Val {
        let t = self.int_ty();
        self.pick(t)
    }

    /// `v` as a value of the integer type `to`: `zext` from `bool` (or `sext`), the
    /// same-width reinterpreting `zext` between signednesses.
    fn conv(&mut self, v: &Val, to: T) -> Val {
        if v.ty == to {
            return v.clone();
        }
        let op = if v.ty == T::Bool && self.r.chance(30) {
            "sext"
        } else {
            "zext"
        };
        self.def("v", to, v.uni, &format!("{op}.{} {}", to.name(), v.name))
    }

    /// A `u32` or `i32` value in `0..len`, from any pool value.
    fn index(&mut self, len: u32) -> Val {
        let v = self.pick_int();
        self.index_of(&v, len)
    }
    fn index_of(&mut self, v: &Val, len: u32) -> Val {
        if len.is_power_of_two() && self.r.chance(60) {
            // A mask keeps either signedness in range.
            let m = self.konst(v.ty, len - 1);
            return self.def("x", v.ty, v.uni, &format!("and {}, {}", v.name, m.name));
        }
        let u = self.conv(v, T::U32);
        let n = self.konst(T::U32, len);
        self.def(
            "x",
            T::U32,
            u.uni,
            &format!("rem.wrap {}, {}", u.name, n.name),
        )
    }

    /// A value of the integer or `bool` type `ty` that depends on the last `k` values of the
    /// pool that are in scope from `from` on (so that what a block computes reaches a result),
    /// or any value when there are none.
    fn digest(&mut self, ty: T, from: usize, k: usize) -> Val {
        let from = from.max(self.vals.len().saturating_sub(k));
        let parts: Vec<Val> = self.vals[from..].to_vec();
        if parts.is_empty() {
            return self.pick(ty);
        }
        let it = if ty == T::Bool { T::U32 } else { ty };
        let m = self.konst(it, 31);
        let mut acc = self.pick(it);
        for p in &parts {
            let p = self.conv(p, it);
            let t = self.def(
                "d",
                it,
                acc.uni,
                &format!("mul.wrap {}, {}", acc.name, m.name),
            );
            acc = self.def(
                "d",
                it,
                t.uni && p.uni,
                &format!("add.wrap {}, {}", t.name, p.name),
            );
        }
        if ty == T::Bool {
            let one = self.konst(it, 1);
            let low = self.def("d", it, acc.uni, &format!("and {}, {}", acc.name, one.name));
            return self.def(
                "q",
                T::Bool,
                acc.uni,
                &format!("eq {}, {}", low.name, one.name),
            );
        }
        acc
    }
    /// A value for a block argument: a digest of the block's own values, or any value.
    fn result(&mut self, ty: T, from: usize) -> Val {
        if self.r.chance(60) {
            self.digest(ty, from, 6)
        } else {
            self.pick(ty)
        }
    }

    /// The entry block: ids, the invocation's linear index, memory and its first contents.
    fn entry(&mut self, size: [u32; 2], groups: [u32; 2]) {
        let two_d = self.shape.two_d;
        self.line("%lx = gpu.local_id 0");
        self.line("%wx = gpu.workgroup_id 0");
        self.line(&format!("%sx = const u32 {}", size[0]));
        // The column across the grid, the local linear index and the workgroup's.
        self.line("%wxs = mul.wrap %wx, %sx");
        self.line("%col = add.wrap %wxs, %lx");
        if two_d {
            self.line("%ly = gpu.local_id 1");
            self.line("%wy = gpu.workgroup_id 1");
            self.line(&format!("%sy = const u32 {}", size[1]));
            self.line(&format!("%gx = const u32 {}", groups[0]));
            self.line(&format!("%width = const u32 {}", groups[0] * size[0]));
            self.line("%wys = mul.wrap %wy, %sy");
            self.line("%row = add.wrap %wys, %ly");
            self.line("%roww = mul.wrap %row, %width");
            self.line("%gid = add.wrap %roww, %col");
            self.line("%lys = mul.wrap %ly, %sx");
            self.line("%lin = add.wrap %lys, %lx");
            self.line("%wyg = mul.wrap %wy, %gx");
            self.line("%wlin = add.wrap %wyg, %wx");
        } else {
            self.line("%gid = add.wrap %wxs, %lx");
            self.line("%zero0 = const u32 0");
            self.line("%lin = add.wrap %lx, %zero0");
            self.line("%wlin = add.wrap %wx, %zero0");
        }
        for (n, uni) in [
            ("%gid", false),
            ("%lin", false),
            ("%wlin", true),
            ("%lx", false),
        ] {
            self.vals.push(Val {
                name: n.into(),
                ty: T::U32,
                uni,
            });
        }
        self.line(&format!("%per = const u32 {}", self.slots_per));
        self.line("%obase = mul.wrap %gid, %per");
        self.line("%own = elem.addr %out, %obase");
        // Stack slots, each element stored before anything reads it.
        if let Some((t, n)) = self.arr {
            self.line(&format!("%arr = stack.alloc [{}; {n}]", t.name()));
            for k in 0..n {
                let v = self.pick(t);
                let c = self.konst(T::U32, k);
                let p = self.fresh("p");
                self.line(&format!("{p} = elem.addr %arr, {}", c.name));
                self.line(&format!("store {p}, {}", v.name));
            }
        }
        if let Some(t) = self.cell {
            self.line(&format!("%cell = stack.alloc {}", t.name()));
            let v = self.pick(t);
            self.line(&format!("store %cell, {}", v.name));
        }
        if self.barriers {
            // Shared memory: every invocation writes its own element, the first one the
            // counter, and a barrier ends the phase.
            let t = self.sh_ty;
            self.line(&format!(
                "%sh = gpu.shared_alloc [{}; {}]",
                t.name(),
                self.locals
            ));
            self.line(&format!("%cnt = gpu.shared_alloc {}", t.name()));
            self.line("%mine = elem.addr %sh, %lin");
            self.stmts(
                3,
                Level {
                    loop_top: false,
                    barrier: false,
                },
            );
            let v = self.pick(t);
            self.line(&format!("store %mine, {}", v.name));
            let z = self.konst(T::U32, 0);
            let first = self.def("first", T::Bool, false, &format!("eq %lin, {}", z.name));
            let c0 = self.pick_uni(t);
            let (init, go) = (self.label("init"), self.label("go"));
            self.line(&format!("cond_br {}, {init}, {go}", first.name));
            self.open(&init, &[]);
            self.line(&format!("store %cnt, {}", c0.name));
            self.line(&format!("br {go}"));
            self.open(&go, &[]);
            self.vals.push(first);
            self.barrier();
            self.shared_ready = true;
        }
    }

    fn barrier(&mut self) {
        self.line("gpu.barrier");
        self.shape.barriers += 1;
        self.phase = match self.phase {
            Phase::Read => Phase::Write,
            Phase::Write => Phase::Read,
        };
    }

    /// The last block: results into the invocation's slots, the workgroup's word, `ret`.
    fn finish(&mut self) {
        for j in 0..self.slots_per {
            let v = if j == 0 {
                // Everything still in scope reaches the first slot.
                self.digest(T::U32, 0, 48)
            } else if self.r.chance(70) {
                self.pick_int()
            } else {
                self.pick(T::Bool)
            };
            self.store_out(&v, Some(j));
        }
        if self.barriers {
            if self.phase == Phase::Write {
                self.barrier();
            }
            // Read phase: the first invocation of each workgroup reports the shared state.
            let x = self.index(self.locals);
            let p = self.fresh("p");
            self.line(&format!("{p} = elem.addr %sh, {}", x.name));
            let e = self.def("e", self.sh_ty, false, &format!("load {p}"));
            let c = self.def("e", self.sh_ty, false, "load %cnt");
            let s = self.def(
                "e",
                self.sh_ty,
                false,
                &format!("add.wrap {}, {}", e.name, c.name),
            );
            let z = self.konst(T::U32, 0);
            let first = self.def("first", T::Bool, false, &format!("eq %lin, {}", z.name));
            let (w, end) = (self.label("w"), self.label("end"));
            self.line(&format!("cond_br {}, {w}, {end}", first.name));
            self.open(&w, &[]);
            self.line("%pwg = elem.addr %wg, %wlin");
            self.line(&format!("store %pwg, {}", s.name));
            self.line(&format!("br {end}"));
            self.open(&end, &[]);
        }
        self.line("ret");
        self.out += "}\n";
    }

    /// `store` of `v` into one of the invocation's own output slots.
    fn store_out(&mut self, v: &Val, slot: Option<u32>) {
        let v = self.conv(v, self.out_ty);
        let p = self.own_slot(slot);
        self.line(&format!("store {p}, {}", v.name));
    }
    /// A pointer to one of the invocation's own output slots: a second `elem.addr` step from
    /// the first slot, or one step from the buffer.
    fn own_slot(&mut self, slot: Option<u32>) -> String {
        let j = slot.unwrap_or_else(|| self.r.below(self.slots_per as u64) as u32);
        let c = self.konst(T::U32, j);
        let p = self.fresh("p");
        if self.r.chance(50) {
            self.line(&format!("{p} = elem.addr %own, {}", c.name));
        } else {
            let x = self.fresh("x");
            self.line(&format!("{x} = add.wrap %obase, {}", c.name));
            self.line(&format!("{p} = elem.addr %out, {x}"));
        }
        p
    }

    /// One pure instruction; its result joins the pool.
    fn expr(&mut self) {
        let v = match self.r.below(20) {
            0..=6 => {
                let t = self.int_ty();
                let (a, b) = (self.pick(t), self.pick(t));
                let op = *self.r.pick(&[
                    "add.wrap", "sub.wrap", "mul.wrap", "and", "or", "xor", "add.wrap", "sub.wrap",
                ]);
                self.def(
                    "v",
                    t,
                    a.uni && b.uni,
                    &format!("{op} {}, {}", a.name, b.name),
                )
            }
            7 => {
                let t = *self.r.pick(&[T::I32, T::U32, T::Bool]);
                let a = self.pick(t);
                self.def("v", t, a.uni, &format!("not {}", a.name))
            }
            8 | 9 => {
                let t = self.int_ty();
                let a = self.pick(t);
                let by = *self.r.pick(&[0u32, 1, 3, 5, 8, 16, 30, 31]);
                let c = self.konst(t, by);
                let op = *self.r.pick(&["shl", "shr"]);
                self.def("v", t, a.uni, &format!("{op} {}, {}", a.name, c.name))
            }
            10..=12 => {
                // A divisor that cannot trap: never 0; -1 only where the result is defined
                // (`div.wrap`, and `rem` in both forms).
                let t = self.int_ty();
                let a = self.pick(t);
                let op = *self
                    .r
                    .pick(&["div.wrap", "rem.wrap", "div.trap", "rem.trap"]);
                let mut d = if self.r.chance(50) {
                    *self.r.pick(&[
                        1u32,
                        2,
                        3,
                        7,
                        10,
                        0xFFFF_FFFF,
                        0xFFFF_FFFD,
                        0x8000_0000,
                        0x7FFF_FFFF,
                        0xFFFF_FFF9,
                        16,
                    ])
                } else {
                    word(&mut self.r)
                };
                if d == 0 || (op == "div.trap" && t == T::I32 && d == 0xFFFF_FFFF) {
                    d = 7;
                }
                let c = self.konst(t, d);
                self.def("v", t, a.uni, &format!("{op} {}, {}", a.name, c.name))
            }
            13..=15 => {
                let t = *self.r.pick(&[T::I32, T::U32, T::I32, T::U32, T::Bool]);
                let (a, b) = (self.pick(t), self.pick(t));
                let op = if t == T::Bool {
                    *self.r.pick(&["eq", "ne"])
                } else {
                    *self.r.pick(&["eq", "ne", "lt", "le", "gt", "ge"])
                };
                self.def(
                    "q",
                    T::Bool,
                    a.uni && b.uni,
                    &format!("{op} {}, {}", a.name, b.name),
                )
            }
            16 => {
                let (a, b) = (self.pick(T::Bool), self.pick(T::Bool));
                let op = *self.r.pick(&["and", "or", "xor"]);
                self.def(
                    "q",
                    T::Bool,
                    a.uni && b.uni,
                    &format!("{op} {}, {}", a.name, b.name),
                )
            }
            _ => {
                // A conversion: from `bool`, or between the signednesses.
                let to = self.int_ty();
                let from = *self.r.pick(&[T::Bool, T::I32, T::U32]);
                if from == to {
                    return;
                }
                let a = self.pick(from);
                self.conv(&a, to)
            }
        };
        self.push(v);
    }

    /// A comparison or `bool` for a branch.
    fn cond(&mut self, uniform: bool) -> Val {
        if uniform {
            let t = self.int_ty();
            let (a, b) = (self.pick_uni(t), self.pick_uni(t));
            let op = *self.r.pick(&["eq", "ne", "lt", "le", "gt", "ge"]);
            return self.def("q", T::Bool, true, &format!("{op} {}, {}", a.name, b.name));
        }
        if self.r.chance(30) {
            return self.pick(T::Bool);
        }
        let t = self.int_ty();
        let (a, b) = (self.pick(t), self.pick(t));
        let op = *self
            .r
            .pick(&["eq", "ne", "lt", "le", "gt", "ge", "lt", "gt"]);
        self.def(
            "q",
            T::Bool,
            a.uni && b.uni,
            &format!("{op} {}, {}", a.name, b.name),
        )
    }

    /// Whether a branch here must be on a uniform value: in a kernel with barriers, a
    /// `return` always, and an exit of a uniform loop.
    fn exit_cond(&mut self, uniform: bool) -> Option<Val> {
        if uniform && !self.ctx_uni {
            return None;
        }
        Some(self.cond(uniform))
    }

    /// Statements until the count or the kernel's budget runs out.
    fn stmts(&mut self, count: i32, lvl: Level) {
        let mut left = count;
        while left > 0 && self.budget > 0 {
            left -= 1;
            self.budget -= 1;
            self.stmt(lvl);
        }
    }

    fn stmt(&mut self, lvl: Level) {
        let deep = self.depth >= 3;
        match self.r.below(100) {
            0..=29 => self.expr(),
            30..=37 => self.load_input(),
            38..=45 => {
                let v = if self.r.chance(80) {
                    self.pick_int()
                } else {
                    self.pick(T::Bool)
                };
                self.store_out(&v, None);
            }
            46..=49 => {
                // The invocation's own output slot back: a plain load, or an atomic add whose
                // old value is the invocation's alone.
                let p = self.own_slot(None);
                let v = if self.r.chance(50) {
                    self.def("v", self.out_ty, false, &format!("load {p}"))
                } else {
                    let d = self.pick(self.out_ty);
                    let order = self.order();
                    self.shape.atomics += 1;
                    self.def(
                        "v",
                        self.out_ty,
                        false,
                        &format!("atomic.rmw add {p}, {}, {order}, device", d.name),
                    )
                };
                self.push(v);
            }
            50..=54 => self.slot_op(),
            55..=59 => {
                let x = self.index(self.bins_len);
                let p = self.fresh("p");
                self.line(&format!("{p} = elem.addr %bins, {}", x.name));
                let d = self.pick(self.bins_ty);
                let order = self.order();
                // The old value depends on the schedule: never used.
                let old = self.fresh("old");
                self.line(&format!(
                    "{old} = atomic.rmw add {p}, {}, {order}, device",
                    d.name
                ));
                self.shape.atomics += 1;
            }
            60..=67 if self.shared_ready => self.shared_op(),
            68..=73 if lvl.barrier => self.barrier(),
            74..=83 if !deep => self.selection(),
            84..=91 if !deep => self.counted_loop(lvl),
            92..=94 => self.early_return(),
            95..=99 if lvl.loop_top => self.loop_exit(),
            _ => self.expr(),
        }
    }

    fn order(&mut self) -> &'static str {
        self.r
            .pick(&["relaxed", "acquire", "release", "acq_rel", "seq_cst"])
    }

    fn load_input(&mut self) {
        let k = self.r.below(2) as usize;
        let (len, ty) = (self.in_len[k], self.in_ty[k]);
        let buf = ["%a", "%b"][k];
        let x = self.index(len);
        let p = self.fresh("p");
        self.line(&format!("{p} = elem.addr {buf}, {}", x.name));
        let v = self.def("v", ty, false, &format!("load {p}"));
        self.push(v);
    }

    /// A load or store of a stack slot (a value read from a slot counts as non-uniform).
    fn slot_op(&mut self) {
        let use_arr = match (self.arr, self.cell) {
            (Some(_), Some(_)) => self.r.chance(60),
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => return self.expr(),
        };
        let (p, t) = if use_arr {
            let (t, n) = self.arr.unwrap();
            let p = self.fresh("p");
            if n >= 2 && self.r.chance(25) {
                // Two steps with constant indices that stay inside the array.
                let a = self.r.below(n as u64) as u32;
                let b = self.r.below((n - a) as u64) as u32;
                let (ca, cb) = (self.konst(T::U32, a), self.konst(T::U32, b));
                let q = self.fresh("p");
                self.line(&format!("{q} = elem.addr %arr, {}", ca.name));
                self.line(&format!("{p} = elem.addr {q}, {}", cb.name));
            } else {
                let x = self.index(n);
                self.line(&format!("{p} = elem.addr %arr, {}", x.name));
            }
            (p, t)
        } else {
            ("%cell".to_string(), self.cell.unwrap())
        };
        if self.r.chance(50) {
            let v = self.def("v", t, false, &format!("load {p}"));
            self.push(v);
        } else {
            let v = self.pick(t);
            self.line(&format!("store {p}, {}", v.name));
        }
    }

    /// Shared memory, as the phase allows.
    fn shared_op(&mut self) {
        let t = self.sh_ty;
        match self.phase {
            Phase::Read => {
                let v = if self.r.chance(75) {
                    let x = self.index(self.locals);
                    let p = self.fresh("p");
                    self.line(&format!("{p} = elem.addr %sh, {}", x.name));
                    self.def("v", t, false, &format!("load {p}"))
                } else {
                    self.def("v", t, false, "load %cnt")
                };
                self.push(v);
            }
            Phase::Write => match self.r.below(4) {
                0 => {
                    let v = self.def("v", t, false, "load %mine");
                    self.push(v);
                }
                1 => {
                    let d = self.pick(t);
                    let order = self.order();
                    let old = self.fresh("old");
                    self.line(&format!(
                        "{old} = atomic.rmw add %cnt, {}, {order}, workgroup",
                        d.name
                    ));
                    self.shape.atomics += 1;
                }
                _ => {
                    let v = self.pick(t);
                    self.line(&format!("store %mine, {}", v.name));
                }
            },
        }
    }

    /// `if`/`else` with a join that takes block arguments; sometimes without an `else`, and
    /// sometimes only the two edges (a select).
    fn selection(&mut self) {
        self.shape.ifs += 1;
        let c = if self.r.chance(30) {
            self.cond(true)
        } else {
            self.cond(false)
        };
        let jt = *self.r.pick(&[T::I32, T::U32, T::Bool]);
        let join = self.label("j");
        let jp = self.fresh("m");
        let scope = self.vals.len();
        let outer_uni = self.ctx_uni;
        let inner = Level {
            loop_top: false,
            barrier: false,
        };
        let mut all_uni = c.uni && outer_uni;
        match self.r.below(5) {
            0 => {
                // Two edges to one block with different arguments.
                let (x, y) = (self.pick(jt), self.pick(jt));
                all_uni &= x.uni && y.uni;
                self.line(&format!(
                    "cond_br {}, {join}({}), {join}({})",
                    c.name, x.name, y.name
                ));
            }
            1 => {
                let then = self.label("t");
                let y = self.pick(jt);
                self.line(&format!("cond_br {}, {then}, {join}({})", c.name, y.name));
                self.open(&then, &[]);
                self.ctx_uni = outer_uni && c.uni;
                self.depth += 1;
                self.arms += 1;
                let n = self.r.range(1, 5) as i32;
                self.stmts(n, inner);
                self.arms -= 1;
                self.depth -= 1;
                let x = self.result(jt, scope);
                all_uni &= x.uni && y.uni;
                self.line(&format!("br {join}({})", x.name));
            }
            _ => {
                let (then, els) = (self.label("t"), self.label("e"));
                self.line(&format!("cond_br {}, {then}, {els}", c.name));
                self.ctx_uni = outer_uni && c.uni;
                self.depth += 1;
                self.arms += 1;
                for l in [then, els] {
                    self.open(&l, &[]);
                    let n = self.r.range(0, 5) as i32;
                    self.stmts(n, inner);
                    let x = self.result(jt, scope);
                    all_uni &= x.uni;
                    self.line(&format!("br {join}({})", x.name));
                    self.vals.truncate(scope);
                }
                self.arms -= 1;
                self.depth -= 1;
            }
        }
        self.vals.truncate(scope);
        self.ctx_uni = outer_uni;
        self.open(&join, &[(&jp, jt)]);
        self.vals.push(Val {
            name: jp,
            ty: jt,
            uni: all_uni,
        });
    }

    /// A loop with a counter below a small bound and an accumulator, both block arguments.
    fn counted_loop(&mut self, lvl: Level) {
        // A loop with barriers: entered and left in the read phase.
        let sync = lvl.barrier && self.phase == Phase::Read && self.ctx_uni && self.r.chance(50);
        let uniform = sync || (self.ctx_uni && self.r.chance(30));
        let bound = if uniform {
            if self.r.chance(50) {
                let n = self.r.range(0, 4) as u32;
                self.konst(T::U32, n)
            } else {
                let v = self.pick_uni(T::U32);
                let m = self.konst(T::U32, 3);
                self.def("n", T::U32, true, &format!("and {}, {}", v.name, m.name))
            }
        } else {
            let v = self.pick(T::U32);
            let mask = *self.r.pick(&[1u32, 3, 7]);
            let m = self.konst(T::U32, mask);
            self.def("n", T::U32, v.uni, &format!("and {}, {}", v.name, m.name))
        };
        self.shape.loops += 1;
        if sync {
            self.shape.sync_loops += 1;
        }
        let acc_ty = self.int_ty();
        let (head, body, exit) = (self.label("h"), self.label("b"), self.label("x"));
        let (i, acc, res) = (self.fresh("i"), self.fresh("acc"), self.fresh("r"));
        let z = self.konst(T::U32, 0);
        let one = self.konst(T::U32, 1);
        let init = self.pick(acc_ty);
        self.line(&format!("br {head}({}, {})", z.name, init.name));
        let scope = self.vals.len();
        let outer_uni = self.ctx_uni;
        self.open(&head, &[(&i, T::U32), (&acc, acc_ty)]);
        // The counter of a uniform loop is uniform: every edge into the header is taken
        // uniformly and carries 0 or the counter plus one.
        self.vals.push(Val {
            name: i.clone(),
            ty: T::U32,
            uni: uniform,
        });
        self.vals.push(Val {
            name: acc.clone(),
            ty: acc_ty,
            uni: false,
        });
        let more = self.fresh("q");
        self.line(&format!("{more} = lt {i}, {}", bound.name));
        self.line(&format!("cond_br {more}, {body}, {exit}({acc})"));
        self.open(&body, &[]);
        let next = self.fresh("i");
        self.line(&format!("{next} = add.wrap {i}, {}", one.name));
        self.ctx_uni = outer_uni && uniform;
        self.loops.push(Loop {
            head: head.clone(),
            exit: exit.clone(),
            next: next.clone(),
            acc_ty,
            uniform,
            sync,
            broke: false,
            returned: false,
        });
        self.depth += 1;
        let n = self.r.range(1, 7) as i32;
        self.stmts(
            n,
            Level {
                loop_top: true,
                barrier: sync,
            },
        );
        self.depth -= 1;
        self.loops.pop();
        if sync && self.phase == Phase::Write {
            self.barrier();
        }
        // From the accumulator on, so the sum carries from one iteration to the next.
        let a = self.result(acc_ty, scope + 1);
        self.line(&format!("br {head}({next}, {})", a.name));
        self.vals.truncate(scope);
        self.ctx_uni = outer_uni;
        self.open(&exit, &[(&res, acc_ty)]);
        self.vals.push(Val {
            name: res,
            ty: acc_ty,
            uni: false,
        });
    }

    /// `break` or `continue` of the innermost loop, on a condition, directly in its body.
    fn loop_exit(&mut self) {
        let l = self.loops.last().expect("loop_top");
        let (head, exit, next, acc_ty, uniform, sync) = (
            l.head.clone(),
            l.exit.clone(),
            l.next.clone(),
            l.acc_ty,
            l.uniform,
            l.sync,
        );
        // A loop with barriers is left and restarted only in the phase it was entered in.
        if sync && self.phase != Phase::Read {
            return self.expr();
        }
        let Some(c) = self.exit_cond(uniform) else {
            return self.expr();
        };
        let a = self.pick(acc_ty);
        let rest = self.label("k");
        if !self.loops.last().expect("loop_top").returned && self.r.chance(50) {
            self.loops.last_mut().expect("loop_top").broke = true;
            self.line(&format!("cond_br {}, {exit}({}), {rest}", c.name, a.name));
        } else {
            self.line(&format!(
                "cond_br {}, {head}({next}, {}), {rest}",
                c.name, a.name
            ));
        }
        self.open(&rest, &[]);
    }

    /// A conditional `ret`, sometimes after a last store.
    fn early_return(&mut self) {
        // With barriers, no `return` may be taken in non-uniform control flow. A uniform one
        // ends the whole workgroup, so the phase it is taken in does not matter.
        let uniform = self.barriers;
        if self.arms > 0 || self.loops.iter().any(|l| l.broke) {
            return self.expr();
        }
        let Some(c) = self.exit_cond(uniform) else {
            return self.expr();
        };
        self.shape.returns += 1;
        for l in &mut self.loops {
            l.returned = true;
        }
        let (r, rest) = (self.label("ret"), self.label("k"));
        self.line(&format!("cond_br {}, {r}, {rest}", c.name));
        self.open(&r, &[]);
        if self.r.chance(60) {
            let v = self.pick_int();
            self.store_out(&v, None);
        }
        self.line("ret");
        self.open(&rest, &[]);
    }
}
