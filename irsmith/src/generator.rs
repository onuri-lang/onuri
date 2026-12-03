//! The program generator: random, verifier-valid IR v0 modules whose every run is defined.
//!
//! IR v0 defines every result, overflow and trap (spec/ir-v0.md section 4, E6), so the only
//! behaviour a generated program must stay clear of is what the interpreter reports as a
//! runtime error and native code leaves undefined: reading an uninitialized slot, an access
//! outside its object, a store into `rodata`, an `input` index past the input, and running out
//! of stack or of the step budget. The generator keeps these invariants:
//!
//! - **Memory is initialized before it is read.** Globals start from their literal. Every
//!   `stack.alloc` object is filled in the entry block chain (leaf by leaf, by a counted loop,
//!   or by `copy.bytes` from a global of the same type) before any other code runs, so later
//!   loads may read any element. A large ("sparse") array is filled only at a few indices, and
//!   only those indices are read, through constants or an index table in `rodata`.
//! - **Every access is in bounds.** An index is a constant, a masked (`and`) or reduced
//!   (`rem.wrap`) value, or a value that a `bounds.check` against the length guards (the check
//!   may trap, which is a defined end).
//! - **Every run terminates.** One global `@fuel` counter is decremented at the head of every
//!   loop-forming block of every function; at zero each function leaves through its exit block.
//!   Recursion therefore stops too, at most `fuel` frames deep. Inner counted loops and the
//!   initialization loops have constant or masked trip counts.
//! - **Frames stay small where recursion can happen.** Functions are ordered; a call to an
//!   earlier function (or itself) is allowed only between "small" functions, and only "large"
//!   functions (which may hold big frames) follow them, calling only forward. So a cycle never
//!   holds a big frame, and big frames are at most a few deep.
//!
//! The [`Profile::Small`] programs also fit `cg-thumb` (no floats, a few hundred bytes of
//! objects, shallow recursion); [`Profile::Full`] programs use every feature.
//!
//! Extension points: a new instruction is one more arm in [`G::action`]; a new backend
//! needs nothing here. `call_indirect` (PR #128) would add a `fnptr` scalar kind and an
//! action that loads one from a table of `func.addr`s.

use std::collections::BTreeSet;

use onuri_interp::ir::{
    Attrs, BinOp, Block, CmpOp, Extern, FOp, Func, Global, Inst, Lit, Module, Op, Overflow, Space,
    Term, Ty,
};

/// xorshift64*: small, fast and the same everywhere.
#[derive(Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03 | 1);
        for _ in 0..4 {
            r.word();
        }
        r
    }
    pub fn word(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Uniform in `0..n` (0 when `n` is 0).
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.word() % n }
    }
    /// Uniform in `lo..=hi`.
    pub fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.below(hi - lo + 1)
    }
    pub fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
    pub fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len() as u64) as usize]
    }
}

/// Which backends a program is shaped for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// Fits every backend, `cg-thumb` included: integers and `bool` only, small objects and
    /// frames, shallow recursion.
    Small,
    /// Everything: floats, many arguments, big frames, deep (fuel-bounded) recursion.
    Full,
}

/// A generated program and its inputs.
pub struct Program {
    pub seed: u64,
    pub profile: Profile,
    pub module: Module,
    /// Input words, one vector per run; every vector has the length the program reads.
    pub cases: Vec<Vec<u32>>,
}

pub fn int(signed: bool, bits: u8) -> Ty {
    Ty::Int { signed, bits }
}
fn u32t() -> Ty {
    int(false, 32)
}
fn u64t() -> Ty {
    int(false, 64)
}
fn f64t() -> Ty {
    Ty::Float { bits: 64 }
}
pub fn ptr(t: Ty) -> Ty {
    Ty::Ptr {
        volatile: false,
        pointee: Box::new(t),
        space: Space::Private,
    }
}
fn is_int(t: &Ty) -> bool {
    matches!(t, Ty::Int { .. })
}
fn is_float(t: &Ty) -> bool {
    matches!(t, Ty::Float { .. })
}
fn is_scalar(t: &Ty) -> bool {
    matches!(t, Ty::Int { .. } | Ty::Bool | Ty::Float { .. })
}
fn bits(t: &Ty) -> u32 {
    match t {
        Ty::Int { bits, .. } | Ty::Float { bits } => *bits as u32,
        Ty::Bool => 1,
        _ => 64,
    }
}
/// The range of an integer type.
fn range_of(t: &Ty) -> (i128, i128) {
    match *t {
        Ty::Int { signed: true, bits } => (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1),
        Ty::Int { bits, .. } => (0, (1i128 << bits) - 1),
        _ => (0, 1),
    }
}
fn fits(t: &Ty, v: i128) -> bool {
    let (lo, hi) = range_of(t);
    lo <= v && v <= hi
}

const INTS: [(bool, u8); 8] = [
    (false, 8),
    (false, 16),
    (false, 32),
    (false, 64),
    (true, 8),
    (true, 16),
    (true, 32),
    (true, 64),
];

/// Float literals that matter: signed zeros, rounding boundaries, the edges of every integer
/// conversion, subnormals, infinities and NaN.
const FLOATS: [f64; 40] = [
    0.0,
    -0.0,
    1.0,
    -1.0,
    0.5,
    1.5,
    -2.5,
    3.0,
    0.1,
    1e-3,
    100.0,
    1e10,
    -1e10,
    65536.0,
    2147483647.0,
    2147483648.0,
    -2147483648.0,
    -2147483649.0,
    4294967295.0,
    4294967296.0,
    9.223372036854776e18,
    -9.223372036854776e18,
    1.8446744073709552e19,
    9007199254740993.0,
    16777217.0,
    1e300,
    3.4028234663852886e38,
    1e-310,
    1e-40,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::NAN,
    127.5,
    255.9,
    -128.5,
    32767.5,
    0.99999,
    -0.99999,
    12345.678,
    -7.25,
];

/// A memory object a function can reach: the value holding its address, its type, whether it
/// is `rodata`, and for a sparse array the indices that were initialized.
#[derive(Clone)]
struct Obj {
    p: String,
    ty: Ty,
    ro: bool,
    /// A stack object of this function (never aliased by anything else it can reach).
    local: bool,
    sparse: Option<Sparse>,
}

#[derive(Clone)]
struct Sparse {
    idx: Vec<u64>,
    /// A `rodata` table of `idx` (padded to a power of two) for dynamic indexing.
    tbl: String,
    tbl_len: u64,
}

#[derive(Clone)]
struct Sig {
    name: String,
    params: Vec<Ty>,
    ret: Ty,
    /// May hold big frames; only calls forward.
    large: bool,
}

/// The function being built.
#[derive(Default)]
struct Fb {
    blocks: Vec<Block>,
    label: String,
    params: Vec<(String, Ty)>,
    insts: Vec<Inst>,
    n: usize,
    labels: usize,
    /// Values that dominate every block after the start: entry-chain definitions.
    gpool: Vec<(String, Ty)>,
    /// Values defined since the current loop block began (dominating the current point).
    lpool: Vec<(String, Ty)>,
    objs: Vec<Obj>,
    /// Stack cells holding a pointer: (cell pointer, pointee of the stored pointer).
    cells: Vec<(String, Ty)>,
    /// `heap.alloc` objects, freed before every `ret`.
    heap: Vec<String>,
    state: Vec<(String, Ty)>,
    fuelp: String,
    idx: usize,
    nb: usize,
    /// Nesting depth of diamonds and inner loops.
    depth: u32,
    /// Inside an inner counted loop: no calls (keeps the work bounded by the fuel).
    in_loop: bool,
}

/// Global state of the generator.
struct G {
    r: Rng,
    prof: Profile,
    structs: Vec<Ty>,
    globals: Vec<Global>,
    /// Writable globals: (name, type), usable as objects and as pointer arguments.
    gobjs: Vec<(String, Ty)>,
    /// rodata objects (name, type).
    robjs: Vec<(String, Ty)>,
    sigs: Vec<Sig>,
    nin: usize,
    f: Fb,
}

/// Generates the program of `seed`.
pub fn generate(seed: u64) -> Program {
    let mut r = Rng::new(seed);
    let prof = if r.chance(40) {
        Profile::Small
    } else {
        Profile::Full
    };
    generate_with(seed, prof)
}

/// Generates the program of `seed` with a given profile.
pub fn generate_with(seed: u64, prof: Profile) -> Program {
    let mut r = Rng::new(seed ^ 0x5EED);
    let nin = r.range(1, 4) as usize;
    let mut g = G {
        r,
        prof,
        structs: Vec::new(),
        globals: Vec::new(),
        gobjs: Vec::new(),
        robjs: Vec::new(),
        sigs: Vec::new(),
        nin,
        f: Fb::default(),
    };
    let module = g.module();
    let mut cases = vec![vec![0u32; nin], {
        let edge = [u32::MAX, 0x8000_0000, 1, 7];
        edge[..nin].to_vec()
    }];
    let mut cr = Rng::new(seed ^ 0xCA5E);
    for _ in 0..3 {
        cases.push(
            (0..nin)
                .map(|_| match cr.below(5) {
                    0 => cr.below(10) as u32,
                    1 => 0x8000_0000u32
                        .wrapping_add(cr.below(3) as u32)
                        .wrapping_sub(1),
                    2 => u32::MAX - cr.below(3) as u32,
                    3 => cr.below(300) as u32,
                    _ => cr.word() as u32,
                })
                .collect(),
        );
    }
    Program {
        seed,
        profile: prof,
        module,
        cases,
    }
}

impl G {
    fn small(&self) -> bool {
        self.prof == Profile::Small
    }

    // ------------------------------------------------------------------ types and literals

    fn int_ty(&mut self) -> Ty {
        let (s, b) = *self.r.pick(&INTS);
        int(s, b)
    }

    /// A random scalar type (floats only in the full profile).
    fn scalar_ty(&mut self) -> Ty {
        match self.r.below(if self.small() { 10 } else { 13 }) {
            0..=8 => self.int_ty(),
            9 => Ty::Bool,
            10 => Ty::Float { bits: 32 },
            _ => f64t(),
        }
    }

    fn int_lit(&mut self, t: &Ty) -> i128 {
        let (lo, hi) = range_of(t);
        let signed = lo < 0;
        let b = bits(t);
        match self.r.below(10) {
            0 => lo,
            1 => hi,
            2 => 0,
            3 => 1,
            4 => {
                if signed {
                    -1
                } else {
                    hi
                }
            }
            5 => self.r.below(b as u64 + 2) as i128,
            6 => {
                if signed {
                    lo + 1
                } else {
                    hi - 1
                }
            }
            7 => self.r.below(16) as i128,
            _ => {
                let span = (hi - lo + 1) as u128;
                lo + ((self.r.word() as u128 | ((self.r.word() as u128) << 64)) % span) as i128
            }
        }
    }

    fn float_lit(&mut self, t: &Ty) -> Lit {
        let d = if self.r.chance(80) {
            *self.r.pick(&FLOATS)
        } else {
            (self.r.below(2001) as f64 - 1000.0) / (1 << self.r.below(8)) as f64
        };
        if bits(t) == 32 {
            Lit::Float(d as f32 as f64, d as f32)
        } else {
            Lit::Float(d, d as f32)
        }
    }

    fn lit(&mut self, t: &Ty) -> Lit {
        match t {
            Ty::Bool => Lit::Bool(self.r.chance(50)),
            Ty::Float { .. } => self.float_lit(t),
            _ => Lit::Int(self.int_lit(t)),
        }
    }

    /// A struct of 1-6 fields (scalars, small arrays, an earlier struct).
    fn new_struct(&mut self) -> Ty {
        let n = self.r.range(1, 6);
        let mut fs = Vec::new();
        for _ in 0..n {
            let f = match self.r.below(10) {
                // cg-thumb rejects a struct global whose bool field the `0` literal sets
                // (spec/ir-v0.md allows it): no bools in structs of thumb programs.
                0..=5 | 8 | 9 if self.small() && self.structs.is_empty() => self.int_ty(),
                0..=5 if self.small() => self.int_ty(),
                0..=5 => self.scalar_ty(),
                6 | 7 => {
                    let e = if self.small() {
                        self.int_ty()
                    } else {
                        self.scalar_ty()
                    };
                    Ty::Array(Box::new(e), self.r.range(1, 5))
                }
                _ => match self.structs.len() {
                    0 => self.scalar_ty(),
                    k => self.structs[self.r.below(k as u64) as usize].clone(),
                },
            };
            fs.push(f);
        }
        Ty::Struct(format!("S{}", self.structs.len() + 1), fs)
    }

    /// A memory object type of at most about `budget` bytes.
    fn mem_ty(&mut self, budget: u64) -> Ty {
        for _ in 0..8 {
            let t = match self.r.below(10) {
                0 | 1 => self.scalar_ty(),
                2..=4 => {
                    let e = self.scalar_ty();
                    let n = if self.r.chance(30) {
                        1 << self.r.range(0, 6)
                    } else {
                        self.r.range(1, 24)
                    };
                    Ty::Array(Box::new(e), n)
                }
                5..=7 if !self.structs.is_empty() => {
                    let k = self.r.below(self.structs.len() as u64) as usize;
                    self.structs[k].clone()
                }
                _ if !self.structs.is_empty() => {
                    let k = self.r.below(self.structs.len() as u64) as usize;
                    Ty::Array(Box::new(self.structs[k].clone()), self.r.range(1, 8))
                }
                _ => continue,
            };
            if t.size().unwrap_or(u64::MAX) <= budget {
                return t;
            }
        }
        Ty::Array(Box::new(int(false, 32)), 4)
    }

    // ------------------------------------------------------------------ module

    fn module(&mut self) -> Module {
        let u = u32t();
        let mut m = Module {
            externs: vec![
                Extern {
                    name: "@input".into(),
                    params: vec![u.clone()],
                    ret: u.clone(),
                    attrs: Attrs::default(),
                },
                Extern {
                    name: "@output".into(),
                    params: vec![u.clone()],
                    ret: Ty::Unit,
                    attrs: Attrs::default(),
                },
            ],
            ..Module::default()
        };
        let fuel = if self.small() {
            self.r.range(4, 40)
        } else if self.r.chance(20) {
            self.r.range(100, 400)
        } else {
            self.r.range(5, 120)
        };
        self.globals.push(Global {
            name: "@fuel".into(),
            ty: u.clone(),
            init: Lit::Int(fuel as i128),
            bytes: None,
            elems: None,
        });
        for _ in 0..self.r.range(0, 3) {
            let s = self.new_struct();
            self.structs.push(s);
        }
        // Writable globals: one per struct type, and a few scalar or struct arrays.
        let ng = self.r.range(1, 4);
        let mut types: Vec<Ty> = self.structs.clone();
        for _ in 0..ng {
            let budget = if self.small() { 64 } else { 512 };
            let t = self.mem_ty(budget);
            types.push(t);
        }
        for (k, t) in types.into_iter().enumerate() {
            let name = format!("@g{k}");
            let init = self.global_init(&t);
            self.globals.push(Global {
                name: name.clone(),
                ty: t.clone(),
                init,
                bytes: None,
                elems: None,
            });
            self.gobjs.push((name, t));
        }
        // rodata: typed tables and byte strings.
        for k in 0..self.r.range(0, 3) {
            let name = format!("@r{k}");
            if self.r.chance(25) {
                let n = self.r.range(1, 24);
                let bs: Vec<u8> = (0..n).map(|_| self.r.word() as u8).collect();
                let ty = Ty::Array(Box::new(int(false, 8)), n);
                self.globals.push(Global {
                    name: name.clone(),
                    ty: ty.clone(),
                    init: Lit::Int(0),
                    bytes: Some(bs),
                    elems: None,
                });
                self.robjs.push((name, ty));
            } else {
                let e = self.scalar_ty();
                let n = self.r.range(1, 16);
                let (ty, count) = if self.r.chance(25) {
                    let inner = self.r.range(1, 4);
                    (
                        Ty::Array(Box::new(Ty::Array(Box::new(e.clone()), inner)), n),
                        n * inner,
                    )
                } else {
                    (Ty::Array(Box::new(e.clone()), n), n)
                };
                let elems = (0..count).map(|_| self.lit(&e)).collect();
                self.globals.push(Global {
                    name: name.clone(),
                    ty: ty.clone(),
                    init: Lit::Int(0),
                    bytes: None,
                    elems: Some(elems),
                });
                self.robjs.push((name, ty));
            }
        }
        // Signatures: @main, then small functions, then large ones.
        let nf = if self.small() {
            self.r.range(0, 3)
        } else {
            self.r.range(0, 6)
        } as usize;
        let nlarge = if self.small() || nf == 0 {
            0
        } else {
            self.r.below(3.min(nf as u64 + 1)) as usize
        };
        self.sigs.push(Sig {
            name: "@main".into(),
            params: vec![],
            ret: Ty::Unit,
            large: true,
        });
        for k in 1..=nf {
            let np = if self.small() {
                self.r.range(0, 8)
            } else if self.r.chance(30) {
                self.r.range(9, 16)
            } else {
                self.r.range(0, 8)
            };
            // Some signatures are mostly floats, past the 8 FP argument registers.
            let floaty = !self.small() && np > 8 && self.r.chance(40);
            let params = (0..np)
                .map(|_| {
                    if floaty && self.r.chance(75) {
                        Ty::Float {
                            bits: if self.r.chance(50) { 32 } else { 64 },
                        }
                    } else {
                        self.param_ty()
                    }
                })
                .collect();
            let ret = if self.r.chance(20) {
                Ty::Unit
            } else {
                self.scalar_ty()
            };
            self.sigs.push(Sig {
                name: format!("@f{k}"),
                params,
                ret,
                large: k > nf - nlarge,
            });
        }
        // Bodies: the entry function last in the module, as the oracle programs have it.
        let mut fns = Vec::new();
        for k in (1..self.sigs.len()).chain([0]) {
            fns.push(self.function(k));
        }
        if self.small() {
            // cg-thumb rejects a balanced critical section in an unreachable block (it gives
            // unreachable code depth 0): thumb programs keep only reachable blocks.
            fns.iter_mut().for_each(crate::reduce::drop_unreachable);
        }
        m.globals = std::mem::take(&mut self.globals);
        m.fns = fns;
        m
    }

    /// A literal that initializes every leaf of `t` (struct fields take the one literal).
    fn global_init(&mut self, t: &Ty) -> Lit {
        let mut leaves = Vec::new();
        leaf_types(t, &mut leaves);
        let first = leaves[0].clone();
        if leaves.iter().all(|l| *l == first) {
            return self.lit(&first);
        }
        if leaves.contains(&Ty::Bool) {
            return Lit::Int(0);
        }
        // A small value every integer and float leaf can hold.
        Lit::Int(self.r.below(100) as i128)
    }

    fn param_ty(&mut self) -> Ty {
        if self.r.chance(20) && !self.gobjs.is_empty() {
            // A pointer to a type some global has, so every caller can pass one.
            let k = self.r.below(self.gobjs.len() as u64) as usize;
            let mut t = self.gobjs[k].1.clone();
            if self.r.chance(50) {
                let mut l = Vec::new();
                leaf_types(&t, &mut l);
                t = self.r.pick(&l).clone();
            }
            return ptr(t);
        }
        self.scalar_ty()
    }

    // ------------------------------------------------------------------ emission

    fn fresh(&mut self) -> String {
        self.f.n += 1;
        format!("%v{}", self.f.n)
    }

    fn label(&mut self, p: &str) -> String {
        self.f.labels += 1;
        format!("{p}{}", self.f.labels)
    }

    fn val(&mut self, op: Op) -> String {
        let d = self.fresh();
        self.f.insts.push(Inst {
            dest: Some(d.clone()),
            op,
            line: 0,
        });
        d
    }

    fn eff(&mut self, op: Op) {
        self.f.insts.push(Inst {
            dest: None,
            op,
            line: 0,
        });
    }

    /// A value of `t` in the local pool.
    fn def(&mut self, op: Op, t: &Ty) -> String {
        let v = self.val(op);
        self.f.lpool.push((v.clone(), t.clone()));
        v
    }

    fn konst(&mut self, t: &Ty, l: Lit) -> String {
        self.val(Op::Const(t.clone(), l))
    }

    fn konst_int(&mut self, t: &Ty, v: i128) -> String {
        self.konst(t, Lit::Int(v))
    }

    fn close(&mut self, term: Term) {
        let b = Block {
            label: std::mem::take(&mut self.f.label),
            params: std::mem::take(&mut self.f.params),
            insts: std::mem::take(&mut self.f.insts),
            term,
            term_line: 0,
        };
        self.f.blocks.push(b);
    }

    fn open(&mut self, label: String, params: Vec<(String, Ty)>) {
        self.f.label = label;
        self.f.params = params;
    }

    // ------------------------------------------------------------------ values

    /// A value of type `t` available here, if any.
    fn find(&mut self, t: &Ty) -> Option<String> {
        let c: Vec<&String> = self
            .f
            .lpool
            .iter()
            .chain(&self.f.gpool)
            .filter(|(_, u)| u == t)
            .map(|(v, _)| v)
            .collect();
        if c.is_empty() {
            None
        } else {
            let k = self.r.below(c.len() as u64) as usize;
            Some(c[k].clone())
        }
    }

    /// Any scalar value available here (local values preferred).
    fn any_scalar(&mut self) -> Option<(String, Ty)> {
        let pool = if !self.f.lpool.is_empty() && self.r.chance(70) {
            &self.f.lpool
        } else {
            &self.f.gpool
        };
        let c: Vec<(String, Ty)> = pool.iter().filter(|(_, t)| is_scalar(t)).cloned().collect();
        if c.is_empty() {
            None
        } else {
            Some(self.r.pick(&c).clone())
        }
    }

    /// A value of type `t`: an available one, one converted from another, or a constant.
    fn get(&mut self, t: &Ty) -> String {
        match self.r.below(10) {
            0..=5 => {
                if let Some(v) = self.find(t) {
                    return v;
                }
            }
            6..=8 => {
                if let Some((v, u)) = self.any_scalar() {
                    return self.coerce(v, &u, t, false);
                }
            }
            _ => {}
        }
        let l = self.lit(t);
        self.konst(t, l)
    }

    /// Converts `v: from` to `to` with the IR's conversions. A float becomes an integer by
    /// `fcvt` only when `may_trap` (a NaN or out-of-range value traps), else through a compare.
    fn coerce(&mut self, v: String, from: &Ty, to: &Ty, may_trap: bool) -> String {
        if from == to {
            return v;
        }
        match (from, to) {
            (Ty::Int { .. } | Ty::Bool, Ty::Int { .. }) => {
                let (fb, tb) = (bits(from), bits(to));
                let op = if fb < tb {
                    if self.r.chance(50) {
                        Op::Zext(to.clone(), v)
                    } else {
                        Op::Sext(to.clone(), v)
                    }
                } else if fb > tb {
                    Op::Trunc(to.clone(), v)
                } else {
                    Op::Zext(to.clone(), v)
                };
                self.val(op)
            }
            (Ty::Int { .. }, Ty::Bool) => {
                let z = self.konst_int(from, 0);
                let c = *self.r.pick(&[CmpOp::Ne, CmpOp::Eq]);
                self.val(Op::Cmp(c, v, z))
            }
            (Ty::Int { .. } | Ty::Float { .. }, Ty::Float { .. }) => {
                self.val(Op::FCvt(to.clone(), v))
            }
            (Ty::Bool, Ty::Float { .. }) => {
                let i = self.val(Op::Zext(int(false, 8), v));
                self.val(Op::FCvt(to.clone(), i))
            }
            (Ty::Float { .. }, Ty::Int { .. }) if may_trap => self.val(Op::FCvt(to.clone(), v)),
            (Ty::Float { .. }, _) => {
                let l = self.float_lit(from);
                let k = self.konst(from, l);
                let c = *self.r.pick(&[
                    CmpOp::Eq,
                    CmpOp::Ne,
                    CmpOp::Lt,
                    CmpOp::Le,
                    CmpOp::Gt,
                    CmpOp::Ge,
                ]);
                let b = self.val(Op::Cmp(c, v, k));
                self.coerce(b, &Ty::Bool, to, may_trap)
            }
            _ => {
                let l = self.lit(to);
                self.konst(to, l)
            }
        }
    }

    /// Puts `v` into a random state slot of its type, sometimes.
    fn maybe_state(&mut self, v: &str, t: &Ty) {
        if self.r.chance(60) {
            let slots: Vec<usize> = (0..self.f.state.len())
                .filter(|&k| self.f.state[k].1 == *t)
                .collect();
            if !slots.is_empty() {
                let k = *self.r.pick(&slots);
                self.f.state[k].0 = v.to_string();
            }
        }
    }

    // ------------------------------------------------------------------ memory

    /// An in-bounds index into an array of `n` elements.
    fn index(&mut self, n: u64) -> String {
        let k = self.r.below(n);
        match self.r.below(20) {
            0..=7 => {
                let fit: Vec<Ty> = INTS
                    .iter()
                    .map(|&(s, b)| int(s, b))
                    .filter(|t| fits(t, n as i128))
                    .collect();
                let t = self.r.pick(&fit).clone();
                self.konst_int(&t, k as i128)
            }
            8..=12 if n.is_power_of_two() => {
                let fit: Vec<Ty> = INTS
                    .iter()
                    .map(|&(s, b)| int(s, b))
                    .filter(|t| fits(t, n as i128 - 1))
                    .collect();
                let t = self.r.pick(&fit).clone();
                let x = self.get(&t);
                let m = self.konst_int(&t, n as i128 - 1);
                self.val(Op::Bin(BinOp::And, None, x, m))
            }
            13..=16 => {
                let fit: Vec<Ty> = INTS
                    .iter()
                    .filter(|(s, _)| !s)
                    .map(|&(s, b)| int(s, b))
                    .filter(|t| fits(t, n as i128))
                    .collect();
                let t = self.r.pick(&fit).clone();
                let x = self.get(&t);
                let m = self.konst_int(&t, n as i128);
                self.val(Op::Bin(BinOp::Rem, Some(Overflow::Wrap), x, m))
            }
            17 => {
                // Guarded by bounds.check: masked to the next power of two so it passes often.
                let fit: Vec<Ty> = INTS
                    .iter()
                    .map(|&(s, b)| int(s, b))
                    .filter(|t| fits(t, n.next_power_of_two() as i128))
                    .collect();
                let t = self.r.pick(&fit).clone();
                let x = self.get(&t);
                let x = if self.r.chance(80) {
                    let m = self.konst_int(&t, n.next_power_of_two() as i128 - 1);
                    self.val(Op::Bin(BinOp::And, None, x, m))
                } else {
                    x
                };
                let len = self.konst_int(&t, n as i128);
                self.eff(Op::BoundsCheck(x.clone(), len));
                x
            }
            _ => {
                let t = self.int_ty();
                if fits(&t, n as i128) {
                    self.konst_int(&t, k as i128)
                } else {
                    self.konst_int(&u32t(), k as i128)
                }
            }
        }
    }

    /// Walks from `p: ptr<ty>` to a scalar leaf; constant indices only when `const_only`.
    fn walk(&mut self, mut p: String, mut ty: Ty, const_only: bool) -> (String, Ty) {
        loop {
            match ty {
                Ty::Array(e, n) => {
                    if !const_only && n > 1 && self.r.chance(10) {
                        // A pointer into the middle, then a signed (maybe negative) step.
                        let k = self.r.below(n);
                        let kc = self.konst_int(&u32t(), k as i128);
                        let p0 = self.val(Op::ElemAddr(p, kc));
                        let d = self.r.below(n) as i128 - k as i128;
                        let st = self
                            .r
                            .pick(&[int(true, 32), int(true, 64), int(true, 16)])
                            .clone();
                        let dc = self.konst_int(&st, d);
                        p = self.val(Op::ElemAddr(p0, dc));
                    } else {
                        let i = if const_only {
                            let k = self.r.below(n);
                            self.konst_int(&u64t(), k as i128)
                        } else {
                            self.index(n)
                        };
                        p = self.val(Op::ElemAddr(p, i));
                    }
                    ty = *e;
                }
                Ty::Struct(_, fs) => {
                    let k = self.r.below(fs.len() as u64) as usize;
                    p = self.val(Op::FieldAddr(p, k as u32));
                    ty = fs[k].clone();
                }
                t => return (p, t),
            }
        }
    }

    /// A pointer to a scalar leaf of object `o`.
    fn leaf(&mut self, o: &Obj, const_only: bool) -> (String, Ty) {
        if let Some(sp) = &o.sparse {
            let Ty::Array(e, _) = &o.ty else {
                unreachable!()
            };
            let i = if const_only || self.r.chance(40) {
                let k = *self.r.pick(&sp.idx);
                self.konst_int(&u64t(), k as i128)
            } else {
                let t = self.int_ty();
                let x = self.get(&t);
                let x = self.coerce(x, &t, &u32t(), false);
                let m = self.konst_int(&u32t(), sp.tbl_len as i128 - 1);
                let j = self.val(Op::Bin(BinOp::And, None, x, m));
                let tp = self.val(Op::GlobalAddr(sp.tbl.clone()));
                let ep = self.val(Op::ElemAddr(tp, j));
                self.val(Op::Load(ep))
            };
            let p = self.val(Op::ElemAddr(o.p.clone(), i));
            return (p, (**e).clone());
        }
        self.walk(o.p.clone(), o.ty.clone(), const_only)
    }

    fn pick_obj(&mut self, writable: bool) -> Option<Obj> {
        let c: Vec<Obj> = self
            .f
            .objs
            .iter()
            .filter(|o| !writable || !o.ro)
            .cloned()
            .collect();
        if c.is_empty() {
            None
        } else {
            Some(self.r.pick(&c).clone())
        }
    }

    /// A pointer to something of type `t` that a callee may read and write in full.
    fn ptr_to(&mut self, t: &Ty) -> Option<String> {
        let whole: Vec<String> = self
            .f
            .objs
            .iter()
            .filter(|o| !o.ro && o.sparse.is_none() && o.ty == *t)
            .map(|o| o.p.clone())
            .collect();
        if !whole.is_empty() && self.r.chance(70) {
            return Some(self.r.pick(&whole).clone());
        }
        let objs: Vec<Obj> = self
            .f
            .objs
            .iter()
            .filter(|o| !o.ro && o.sparse.is_none())
            .cloned()
            .collect();
        for _ in 0..8 {
            if objs.is_empty() {
                break;
            }
            let o = self.r.pick(&objs).clone();
            // Walk only as far as `t`, so an aggregate pointee is reached too.
            let (mut p, mut ty) = (o.p.clone(), o.ty.clone());
            loop {
                if ty == *t {
                    return Some(p);
                }
                match ty {
                    Ty::Array(e, n) => {
                        let k = self.r.below(n);
                        let i = self.konst_int(&u32t(), k as i128);
                        p = self.val(Op::ElemAddr(p, i));
                        ty = *e;
                    }
                    Ty::Struct(_, fs) => {
                        let k = self.r.below(fs.len() as u64) as usize;
                        p = self.val(Op::FieldAddr(p, k as u32));
                        ty = fs[k].clone();
                    }
                    _ => break,
                }
            }
        }
        whole.first().cloned()
    }

    /// Initializes a stack object, possibly with loops (opening new blocks).
    fn init_obj(&mut self, o: &Obj, from_global: Option<String>) {
        if let Some(sp) = &o.sparse {
            let Ty::Array(e, _) = &o.ty else {
                unreachable!()
            };
            for &k in &sp.idx {
                let i = self.konst_int(&u64t(), k as i128);
                let p = self.val(Op::ElemAddr(o.p.clone(), i));
                let v = self.get(e);
                self.eff(Op::Store(p, v));
            }
            return;
        }
        if let Some(g) = from_global {
            let gp = self.val(Op::GlobalAddr(g));
            // `copy.bytes` counts scalar slots (every implementation does; the spec's
            // "elements" are the slots of the flattened type).
            let n = slots(&o.ty) as i128;
            let ct = if fits(&int(false, 16), n) {
                self.r.pick(&[u32t(), u64t(), int(false, 16)]).clone()
            } else {
                u64t()
            };
            let all = self.konst_int(&ct, n);
            self.eff(Op::CopyBytes(o.p.clone(), gp, all));
            return;
        }
        let mut leaves = Vec::new();
        leaf_types(&o.ty, &mut leaves);
        match &o.ty {
            Ty::Array(e, n) if leaves.len() > 12 && *n > 1 => {
                // for i in 0..n: init element i
                let it = self
                    .r
                    .pick(&[u32t(), u64t(), int(true, 32), int(true, 64)])
                    .clone();
                let zero = self.konst_int(&it, 0);
                let one = self.konst_int(&it, 1);
                let nn = self.konst_int(&it, *n as i128);
                let (h, b, x) = (self.label("L"), self.label("L"), self.label("L"));
                self.close(Term::Br(h.clone(), vec![zero]));
                let i = self.fresh();
                self.open(h.clone(), vec![(i.clone(), it.clone())]);
                let done = self.val(Op::Cmp(CmpOp::Ge, i.clone(), nn));
                self.close(Term::CondBr(done, (x.clone(), vec![]), (b.clone(), vec![])));
                self.open(b, vec![]);
                let p = self.val(Op::ElemAddr(o.p.clone(), i.clone()));
                let mut paths = Vec::new();
                leaf_paths((**e).clone(), vec![], &mut paths);
                for (path, lt) in paths {
                    let lp = self.follow(p.clone(), &(**e).clone(), &path);
                    let v = if self.r.chance(50) {
                        self.coerce(i.clone(), &it, &lt, false)
                    } else {
                        let l = self.lit(&lt);
                        self.konst(&lt, l)
                    };
                    self.eff(Op::Store(lp, v));
                }
                let i2 = self.val(Op::Bin(BinOp::Add, Some(Overflow::Wrap), i, one));
                self.close(Term::Br(h, vec![i2]));
                self.open(x, vec![]);
            }
            _ => {
                let mut paths = Vec::new();
                leaf_paths(o.ty.clone(), vec![], &mut paths);
                for (path, lt) in paths {
                    let lp = self.follow(o.p.clone(), &o.ty, &path);
                    let v = self.get(&lt);
                    self.eff(Op::Store(lp, v));
                }
            }
        }
    }

    /// Follows a path of constant indices from `p: ptr<ty>`.
    fn follow(&mut self, mut p: String, ty: &Ty, path: &[u64]) -> String {
        let mut ty = ty.clone();
        for &k in path {
            match ty {
                Ty::Array(e, _) => {
                    let t = if k < 128 && self.r.chance(30) {
                        int(true, 8)
                    } else {
                        u32t()
                    };
                    let i = self.konst_int(&t, k as i128);
                    p = self.val(Op::ElemAddr(p, i));
                    ty = *e;
                }
                Ty::Struct(_, fs) => {
                    p = self.val(Op::FieldAddr(p, k as u32));
                    ty = fs[k as usize].clone();
                }
                _ => unreachable!(),
            }
        }
        p
    }

    // ------------------------------------------------------------------ functions

    fn callees(&self) -> Vec<usize> {
        let me = self.f.idx;
        let large = self.sigs[me].large && me != 0;
        (1..self.sigs.len())
            .filter(|&j| {
                if j > me {
                    true
                } else {
                    !large && !self.sigs[j].large
                }
            })
            .collect()
    }

    fn function(&mut self, idx: usize) -> Func {
        let sig = self.sigs[idx].clone();
        self.f = Fb {
            idx,
            ..Fb::default()
        };
        let params: Vec<(String, Ty)> = sig
            .params
            .iter()
            .enumerate()
            .map(|(k, t)| (format!("%p{k}"), t.clone()))
            .collect();
        self.open("entry".into(), vec![]);
        for (n, t) in &params {
            match t {
                Ty::Ptr { pointee, .. } => self.f.objs.push(Obj {
                    p: n.clone(),
                    ty: (**pointee).clone(),
                    ro: false,
                    local: false,
                    sparse: None,
                }),
                _ => self.f.gpool.push((n.clone(), t.clone())),
            }
        }
        // Stack objects first: stack.alloc only in the entry block.
        let small_fn = !sig.large || self.small();
        let nobj = self.r.range(0, if self.small() { 3 } else { 5 });
        let mut pending = Vec::new();
        for _ in 0..nobj {
            let budget = if self.small() {
                160
            } else if idx == 0 {
                2048
            } else {
                1024
            };
            let (ty, sparse) = if !small_fn && self.r.chance(25) {
                // A big frame, filled sparsely.
                let e = if self.prof == Profile::Full && self.r.chance(20) {
                    f64t()
                } else {
                    self.int_ty()
                };
                // Past 4 KiB (page probes, 12-bit offsets), 32 and 64 KiB (16-bit offsets),
                // 1 MiB (24-bit). The interpreter allocates one host value per slot on every
                // call, so the biggest frames go only to @main, which runs once.
                let bytes = if idx == 0 {
                    *self.r.pick(&[5000u64, 40_000, 70_000, 300_000, 1_100_000])
                } else {
                    *self.r.pick(&[5000u64, 40_000, 70_000])
                };
                let e = if bytes > 100_000 && e.size() != Some(8) {
                    u64t()
                } else {
                    e
                };
                let n = (bytes / e.size().unwrap()).max(2);
                let mut idx: BTreeSet<u64> = [0, n - 1].into();
                for _ in 0..self.r.range(1, 6) {
                    idx.insert(self.r.below(n));
                }
                (
                    Ty::Array(Box::new(e), n),
                    Some(idx.into_iter().collect::<Vec<_>>()),
                )
            } else {
                (self.mem_ty(budget), None)
            };
            let p = self.val(Op::StackAlloc(ty.clone()));
            let sparse = sparse.map(|idx| self.sparse_table(idx));
            let o = Obj {
                p: p.clone(),
                ty,
                ro: false,
                local: true,
                sparse,
            };
            pending.push(o);
        }
        // Heap objects (not on cg-thumb, which has no heap): initialized like stack objects,
        // freed before every `ret`.
        if !self.small() && self.r.chance(20) {
            for _ in 0..self.r.range(1, 2) {
                let ty = self.mem_ty(512);
                let p = self.val(Op::HeapAlloc(ty.clone()));
                self.f.heap.push(p.clone());
                pending.push(Obj {
                    p,
                    ty,
                    ro: false,
                    local: true,
                    sparse: None,
                });
            }
        }
        // Pointer cells: stack.alloc ptr<T>.
        let ncell = if self.r.chance(30) { 1 } else { 0 };
        let mut cell_tys = Vec::new();
        for _ in 0..ncell {
            let t = self.scalar_ty();
            let c = self.val(Op::StackAlloc(ptr(t.clone())));
            cell_tys.push((c, t));
        }
        self.f.fuelp = self.val(Op::GlobalAddr("@fuel".into()));
        for (g, t) in self.gobjs.clone() {
            if self.r.chance(80) {
                let p = self.val(Op::GlobalAddr(g));
                self.f.objs.push(Obj {
                    p,
                    ty: t,
                    ro: false,
                    local: false,
                    sparse: None,
                });
            }
        }
        for (g, t) in self.robjs.clone() {
            if self.r.chance(70) {
                let p = self.val(Op::GlobalAddr(g));
                self.f.objs.push(Obj {
                    p,
                    ty: t,
                    ro: true,
                    local: false,
                    sparse: None,
                });
            }
        }
        if idx == 0 {
            for i in 0..self.nin {
                let c = self.konst_int(&u32t(), i as i128);
                let x = self.val(Op::CallExtern("@input".into(), vec![c]));
                self.f.gpool.push((x, u32t()));
            }
        }
        for _ in 0..self.r.range(1, 4) {
            let t = self.scalar_ty();
            let l = self.lit(&t);
            let c = self.konst(&t, l);
            self.f.gpool.push((c, t));
        }
        // Fill the stack objects (the loops open blocks: the chain still dominates the rest).
        for o in &pending {
            let same = self
                .gobjs
                .iter()
                .filter(|(_, t)| *t == o.ty)
                .map(|(g, _)| g.clone())
                .next();
            let from = same.filter(|_| o.sparse.is_none() && self.r.chance(50));
            self.init_obj(o, from);
        }
        self.f.objs.extend(pending);
        for (c, t) in cell_tys {
            let objs: Vec<Obj> = self.f.objs.clone();
            if objs.is_empty() {
                continue;
            }
            let mut stored = false;
            for _ in 0..6 {
                let o = self.r.pick(&objs).clone();
                if o.ro {
                    continue;
                }
                let (p, lt) = self.leaf(&o, true);
                if lt == t {
                    self.eff(Op::Store(c.clone(), p));
                    stored = true;
                    break;
                }
            }
            if stored {
                self.f.cells.push((c, t));
            }
        }
        // Inputs and constants feed the initial state.
        let ns = if self.small() {
            self.r.range(1, 6)
        } else {
            self.r.range(1, 12)
        };
        let state_tys: Vec<Ty> = (0..ns).map(|_| self.scalar_ty()).collect();
        let mut init = Vec::new();
        for t in &state_tys {
            let v = self.get(t);
            init.push(v);
        }
        self.f.gpool.append(&mut self.f.lpool);
        self.f.nb = self.r.range(1, if self.small() { 5 } else { 9 }) as usize;
        let first = self.r.below(self.f.nb as u64);
        self.close(Term::Br(format!("B{first}"), init));
        for k in 0..self.f.nb {
            self.loop_block(k, &state_tys);
        }
        // The exit block: what fuel ran out with.
        let ps: Vec<(String, Ty)> = state_tys
            .iter()
            .map(|t| (self.fresh(), t.clone()))
            .collect();
        self.open("exit".into(), ps.clone());
        self.f.lpool = ps.clone();
        self.f.state = ps;
        self.ret_term();
        let blocks = std::mem::take(&mut self.f.blocks);
        Func {
            name: sig.name,
            params,
            ret: sig.ret,
            attrs: Attrs {
                entry: idx == 0,
                ..Attrs::default()
            },
            blocks,
            line: 0,
        }
    }

    /// A `rodata` table of the initialized indices of a sparse array.
    fn sparse_table(&mut self, idx: Vec<u64>) -> Sparse {
        let len = (idx.len() as u64).next_power_of_two();
        let t = if self.r.chance(50) { u32t() } else { u64t() };
        let elems = (0..len)
            .map(|k| Lit::Int(idx[k as usize % idx.len()] as i128))
            .collect();
        let name = format!("@ix{}", self.globals.len());
        self.globals.push(Global {
            name: name.clone(),
            ty: Ty::Array(Box::new(t.clone()), len),
            init: Lit::Int(0),
            bytes: None,
            elems: Some(elems),
        });
        Sparse {
            idx,
            tbl: name,
            tbl_len: len,
        }
    }

    /// `^Bk(state)`: the fuel check, then `^Ck` with the body and a terminator.
    fn loop_block(&mut self, k: usize, state_tys: &[Ty]) {
        let ps: Vec<(String, Ty)> = state_tys
            .iter()
            .map(|t| (self.fresh(), t.clone()))
            .collect();
        self.open(format!("B{k}"), ps.clone());
        self.f.lpool.clear();
        self.f.state = ps.clone();
        let fp = self.f.fuelp.clone();
        let fl = self.val(Op::Load(fp.clone()));
        let z = self.konst_int(&u32t(), 0);
        let fz = self.val(Op::Cmp(CmpOp::Eq, fl.clone(), z));
        let args: Vec<String> = ps.iter().map(|(v, _)| v.clone()).collect();
        self.close(Term::CondBr(
            fz,
            ("exit".into(), args),
            (format!("C{k}"), vec![]),
        ));
        self.open(format!("C{k}"), vec![]);
        let one = self.konst_int(&u32t(), 1);
        let fd = self.val(Op::Bin(BinOp::Sub, Some(Overflow::Wrap), fl, one));
        self.eff(Op::Store(fp, fd));
        self.f.lpool = ps;
        let n = if self.small() {
            self.r.range(1, 8)
        } else {
            self.r.range(1, 14)
        };
        for _ in 0..n {
            self.action();
        }
        self.terminator();
    }

    // ------------------------------------------------------------------ actions

    fn action(&mut self) {
        let floats = self.prof == Profile::Full;
        match self.r.below(100) {
            0..=21 => self.int_op(),
            22..=25 => self.not_op(),
            26..=31 => self.cmp_op(),
            32..=36 => self.conv_op(),
            37..=44 if floats => self.float_op(),
            37..=44 => self.int_op(),
            45..=52 => self.load_op(),
            53..=59 => self.store_op(),
            60..=62 => self.copy_op(),
            63..=69 => self.call_op(),
            70..=77 => self.output_op(),
            78 => self.bounds_op(),
            79..=81 => self.pressure(),
            82..=84 => self.cell_op(),
            85..=88 => self.diamond(),
            89 => {
                if self.r.chance(50) {
                    self.atomic_op()
                } else {
                    self.critical()
                }
            }
            90..=92 => self.inner_loop(),
            93..=95 if floats => self.float_conv(),
            _ => self.int_op(),
        }
    }

    fn int_op(&mut self) {
        let t = match self.any_scalar() {
            Some((_, t)) if is_int(&t) && self.r.chance(70) => t,
            _ => self.int_ty(),
        };
        let a = self.get(&t);
        let ops = [
            BinOp::Add,
            BinOp::Sub,
            BinOp::Mul,
            BinOp::Div,
            BinOp::Rem,
            BinOp::And,
            BinOp::Or,
            BinOp::Xor,
            BinOp::Shl,
            BinOp::Shr,
        ];
        let o = *self.r.pick(&ops);
        let mut b = if self.r.chance(40) {
            let l = self.int_lit(&t);
            self.konst_int(&t, l)
        } else {
            self.get(&t)
        };
        match o {
            BinOp::Shl | BinOp::Shr => {
                if self.r.chance(60) {
                    let k = self.r.below(bits(&t) as u64);
                    b = self.konst_int(&t, k as i128);
                } else if self.r.chance(80) {
                    let m = self.konst_int(&t, bits(&t) as i128 - 1);
                    b = self.val(Op::Bin(BinOp::And, None, b, m));
                }
            }
            BinOp::Div | BinOp::Rem if self.r.chance(75) => {
                let one = self.konst_int(&t, 1);
                b = self.val(Op::Bin(BinOp::Or, None, b, one));
            }
            _ => {}
        }
        let m = match o {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                Some(if self.r.chance(12) {
                    Overflow::Trap
                } else {
                    Overflow::Wrap
                })
            }
            _ => None,
        };
        let (a, b) = if self.r.chance(15) { (b, a) } else { (a, b) };
        let v = self.def(Op::Bin(o, m, a, b), &t);
        self.maybe_state(&v, &t);
    }

    fn not_op(&mut self) {
        let t = if self.r.chance(30) {
            Ty::Bool
        } else {
            self.int_ty()
        };
        let a = self.get(&t);
        let v = self.def(Op::Not(a), &t);
        self.maybe_state(&v, &t);
        if t == Ty::Bool {
            let b = self.get(&Ty::Bool);
            let o = *self.r.pick(&[BinOp::And, BinOp::Or, BinOp::Xor]);
            let w = self.def(Op::Bin(o, None, v, b), &Ty::Bool);
            self.maybe_state(&w, &Ty::Bool);
        }
    }

    fn cmp_op(&mut self) {
        let t = self.scalar_ty();
        let a = self.get(&t);
        let b = if self.r.chance(30) {
            a.clone()
        } else {
            self.get(&t)
        };
        let cs = if t == Ty::Bool {
            &[CmpOp::Eq, CmpOp::Ne][..]
        } else {
            &[
                CmpOp::Eq,
                CmpOp::Ne,
                CmpOp::Lt,
                CmpOp::Le,
                CmpOp::Gt,
                CmpOp::Ge,
            ][..]
        };
        let c = *self.r.pick(cs);
        let v = self.def(Op::Cmp(c, a, b), &Ty::Bool);
        self.maybe_state(&v, &Ty::Bool);
    }

    fn conv_op(&mut self) {
        let Some((v, from)) = self.any_scalar() else {
            return;
        };
        if is_float(&from) {
            return self.float_conv();
        }
        let to = self.int_ty();
        let w = self.coerce(v, &from, &to, false);
        self.f.lpool.push((w.clone(), to.clone()));
        self.maybe_state(&w, &to);
    }

    fn float_op(&mut self) {
        let t = Ty::Float {
            bits: if self.r.chance(50) { 32 } else { 64 },
        };
        let a = self.get(&t);
        let v = if self.r.chance(12) {
            self.def(Op::FNeg(a), &t)
        } else {
            let b = self.get(&t);
            let o = *self.r.pick(&[FOp::Add, FOp::Sub, FOp::Mul, FOp::Div]);
            self.def(Op::FBin(o, a, b), &t)
        };
        self.maybe_state(&v, &t);
    }

    fn float_conv(&mut self) {
        let f = Ty::Float {
            bits: if self.r.chance(50) { 32 } else { 64 },
        };
        match self.r.below(3) {
            0 => {
                let t = self.int_ty();
                let a = self.get(&t);
                let v = self.def(Op::FCvt(f.clone(), a), &f);
                self.maybe_state(&v, &f);
            }
            1 => {
                let g = Ty::Float {
                    bits: 96 - bits(&f) as u8,
                };
                let a = self.get(&g);
                let v = self.def(Op::FCvt(f.clone(), a), &f);
                self.maybe_state(&v, &f);
            }
            _ => {
                // float -> int traps on NaN and out of range: a defined end.
                let t = self.int_ty();
                let a = self.get(&f);
                let v = self.def(Op::FCvt(t.clone(), a), &t);
                self.maybe_state(&v, &t);
            }
        }
    }

    fn load_op(&mut self) {
        let Some(o) = self.pick_obj(false) else {
            return self.int_op();
        };
        let (p, t) = self.leaf(&o, false);
        let v = self.def(Op::Load(p), &t);
        self.maybe_state(&v, &t);
    }

    fn store_op(&mut self) {
        let Some(o) = self.pick_obj(true) else {
            return self.int_op();
        };
        let (p, t) = self.leaf(&o, false);
        let v = self.get(&t);
        self.eff(Op::Store(p, v));
    }

    fn cell_op(&mut self) {
        if self.f.cells.is_empty() {
            return self.load_op();
        }
        let (c, t) = self.r.pick(&self.f.cells.clone()).clone();
        let p = self.val(Op::Load(c.clone()));
        if self.r.chance(50) {
            let v = self.def(Op::Load(p), &t);
            self.maybe_state(&v, &t);
        } else {
            let v = self.get(&t);
            self.eff(Op::Store(p.clone(), v));
            // Store the pointer back (or another leaf of the same type).
            self.eff(Op::Store(c, p));
        }
    }

    fn copy_op(&mut self) {
        let objs = self.f.objs.clone();
        let n = objs.len();
        if n < 2 {
            return self.store_op();
        }
        for _ in 0..6 {
            let d = &objs[self.r.below(n as u64) as usize];
            let s = &objs[self.r.below(n as u64) as usize];
            if d.ro || d.p == s.p || !(d.local || s.local) || d.sparse.is_some() {
                continue;
            }
            if s.sparse.is_some() {
                continue;
            }
            let ct = self
                .r
                .pick(&[u32t(), u64t(), int(false, 16), int(false, 8)])
                .clone();
            if d.ty == s.ty && self.r.chance(50) {
                let n = slots(&d.ty) as i128;
                let all = if fits(&ct, n) {
                    self.konst_int(&ct, n)
                } else {
                    self.konst_int(&u64t(), n)
                };
                self.eff(Op::CopyBytes(d.p.clone(), s.p.clone(), all));
                return;
            }
            if let (Ty::Array(de, dn), Ty::Array(se, sn)) = (&d.ty, &s.ty)
                && de == se
            {
                let (dn, sn) = (*dn, *sn);
                let a = self.r.below(dn);
                let b = self.r.below(sn);
                let max = (dn - a).min(sn - b);
                // In slots: elements times the slots of one element.
                let cnt = self.r.below(max + 1) * slots(de);
                let ai = self.konst_int(&u64t(), a as i128);
                let bi = self.konst_int(&u64t(), b as i128);
                let dp = self.val(Op::ElemAddr(d.p.clone(), ai));
                let sp = self.val(Op::ElemAddr(s.p.clone(), bi));
                let count = if is_scalar(de) && self.r.chance(40) && fits(&ct, max as i128 + 1) {
                    let x = self.get(&ct);
                    let m = self.konst_int(&ct, max as i128 + 1);
                    self.val(Op::Bin(BinOp::Rem, Some(Overflow::Wrap), x, m))
                } else if fits(&ct, cnt as i128) {
                    self.konst_int(&ct, cnt as i128)
                } else {
                    self.konst_int(&u64t(), cnt as i128)
                };
                self.eff(Op::CopyBytes(dp, sp, count));
                return;
            }
        }
        self.store_op();
    }

    fn call_op(&mut self) {
        if self.f.in_loop {
            return self.int_op();
        }
        let cs = self.callees();
        if cs.is_empty() {
            return self.int_op();
        }
        let j = *self.r.pick(&cs);
        let sig = self.sigs[j].clone();
        let mut args = Vec::new();
        for t in &sig.params {
            match t {
                Ty::Ptr { pointee, .. } => match self.ptr_to(pointee) {
                    Some(p) => args.push(p),
                    None => return self.int_op(),
                },
                _ => {
                    let v = self.get(t);
                    args.push(v);
                }
            }
        }
        if sig.ret == Ty::Unit {
            self.eff(Op::Call(sig.name, args));
        } else {
            let v = self.def(Op::Call(sig.name, args), &sig.ret);
            self.maybe_state(&v, &sig.ret);
        }
    }

    /// `@output` of a value converted to `u32`; a float goes through a guarded `fcvt`.
    fn output_op(&mut self) {
        let Some((v, t)) = self.any_scalar() else {
            return;
        };
        let w = if is_float(&t) {
            if self.r.chance(70) {
                return self.float_output(v, t);
            }
            let i = self.val(Op::FCvt(int(true, 64), v));
            self.coerce(i, &int(true, 64), &u32t(), false)
        } else {
            self.coerce(v, &t, &u32t(), false)
        };
        self.eff(Op::CallExtern("@output".into(), vec![w]));
    }

    /// if -1e9 < v < 1e9 { output(fcvt.i64(v * 1024)) } else { output(0xdead) }
    fn float_output(&mut self, v: String, t: Ty) {
        let lo = self.konst(&t, Lit::Float(-1e9, -1e9));
        let hi = self.konst(&t, Lit::Float(1e9, 1e9));
        let a = self.val(Op::Cmp(CmpOp::Gt, v.clone(), lo));
        let b = self.val(Op::Cmp(CmpOp::Lt, v.clone(), hi));
        let ok = self.val(Op::Bin(BinOp::And, None, a, b));
        let (yes, no, join) = (self.label("X"), self.label("X"), self.label("X"));
        self.close(Term::CondBr(
            ok,
            (yes.clone(), vec![]),
            (no.clone(), vec![]),
        ));
        self.open(yes, vec![]);
        let s = self.konst(&t, Lit::Float(1024.0, 1024.0));
        let m = self.val(Op::FBin(FOp::Mul, v, s));
        let i = self.val(Op::FCvt(int(true, 64), m));
        let w = self.val(Op::Trunc(u32t(), i));
        self.eff(Op::CallExtern("@output".into(), vec![w]));
        self.close(Term::Br(join.clone(), vec![]));
        self.open(no, vec![]);
        let d = self.konst_int(&u32t(), 0xdead);
        self.eff(Op::CallExtern("@output".into(), vec![d]));
        self.close(Term::Br(join.clone(), vec![]));
        self.open(join, vec![]);
    }

    fn bounds_op(&mut self) {
        let t = self.int_ty();
        let a = self.get(&t);
        let m = self.konst_int(&t, 7);
        let a = self.val(Op::Bin(BinOp::And, None, a, m));
        let l = if self.r.chance(50) {
            self.get(&t)
        } else {
            let k = self.r.range(1, 9);
            self.konst_int(&t, k as i128)
        };
        self.eff(Op::BoundsCheck(a, l));
    }

    /// Many values live at once (across a call when there is one), then folded.
    fn pressure(&mut self) {
        let k = if self.small() {
            self.r.range(6, 16)
        } else {
            self.r.range(16, 48)
        };
        let mut vals = Vec::new();
        for _ in 0..k {
            let t = if self.prof == Profile::Full && self.r.chance(25) {
                Ty::Float {
                    bits: if self.r.chance(50) { 32 } else { 64 },
                }
            } else {
                self.int_ty()
            };
            let a = self.get(&t);
            let l = self.lit(&t);
            let c = self.konst(&t, l);
            let v = if is_float(&t) {
                self.val(Op::FBin(FOp::Add, a, c))
            } else {
                let o = *self
                    .r
                    .pick(&[BinOp::Add, BinOp::Xor, BinOp::Sub, BinOp::Or]);
                let m = matches!(o, BinOp::Add | BinOp::Sub).then_some(Overflow::Wrap);
                self.val(Op::Bin(o, m, a, c))
            };
            vals.push((v, t));
            if vals.len() == k as usize / 2 && self.r.chance(60) {
                self.call_op();
            }
        }
        let acc_t = u64t();
        let mut acc = self.konst_int(&acc_t, 0);
        let mut facc: Option<String> = None;
        if self.r.chance(50) {
            vals.reverse();
        }
        for (v, t) in vals {
            if is_float(&t) {
                let d = self.coerce(v, &t, &f64t(), false);
                facc = Some(match facc {
                    None => d,
                    Some(f) => self.val(Op::FBin(FOp::Add, f, d)),
                });
            } else {
                let w = self.coerce(v, &t, &acc_t, false);
                let c = self.konst_int(&acc_t, 31);
                let m = self.val(Op::Bin(BinOp::Mul, Some(Overflow::Wrap), acc, c));
                acc = self.val(Op::Bin(BinOp::Xor, None, m, w));
            }
        }
        self.f.lpool.push((acc.clone(), acc_t.clone()));
        self.maybe_state(&acc, &acc_t);
        let o = self.val(Op::Trunc(u32t(), acc));
        self.eff(Op::CallExtern("@output".into(), vec![o]));
        if let Some(f) = facc {
            self.f.lpool.push((f, f64t()));
        }
    }

    /// `cond_br` to two arms that each compute a value, joined by a block parameter.
    fn diamond(&mut self) {
        if self.f.depth >= 2 {
            return self.int_op();
        }
        let t = self.scalar_ty();
        let c = self.get(&Ty::Bool);
        let (ya, na, join) = (self.label("D"), self.label("D"), self.label("D"));
        self.close(Term::CondBr(c, (ya.clone(), vec![]), (na.clone(), vec![])));
        let (lp, st) = (self.f.lpool.len(), self.f.state.clone());
        self.f.depth += 1;
        let arm = |g: &mut G, l: String| {
            g.open(l, vec![]);
            for _ in 0..g.r.range(0, 3) {
                g.action();
            }
            let v = g.get(&t);
            g.close(Term::Br(join.clone(), vec![v]));
            g.f.lpool.truncate(lp);
            g.f.state = st.clone();
        };
        arm(self, ya);
        arm(self, na);
        self.f.depth -= 1;
        let p = self.fresh();
        self.open(join, vec![(p.clone(), t.clone())]);
        self.f.lpool.push((p.clone(), t.clone()));
        self.maybe_state(&p, &t);
    }

    /// A counted loop carrying an accumulator.
    fn inner_loop(&mut self) {
        if self.f.depth >= 2 {
            return self.int_op();
        }
        let it = self
            .r
            .pick(&[u32t(), u64t(), int(true, 16), int(false, 8)])
            .clone();
        let at = if self.prof == Profile::Full && self.r.chance(20) {
            f64t()
        } else {
            self.int_ty()
        };
        let n = if self.r.chance(50) {
            let k = self.r.below(12);
            self.konst_int(&it, k as i128)
        } else {
            let x = self.get(&it);
            let m = self.konst_int(&it, 15);
            self.val(Op::Bin(BinOp::And, None, x, m))
        };
        let zero = self.konst_int(&it, 0);
        let one = self.konst_int(&it, 1);
        let acc0 = self.get(&at);
        let (h, b, x) = (self.label("I"), self.label("I"), self.label("I"));
        self.close(Term::Br(h.clone(), vec![zero, acc0]));
        let (i, acc) = (self.fresh(), self.fresh());
        self.open(
            h.clone(),
            vec![(i.clone(), it.clone()), (acc.clone(), at.clone())],
        );
        let go = self.val(Op::Cmp(CmpOp::Lt, i.clone(), n));
        let xa = self.fresh();
        self.close(Term::CondBr(
            go,
            (b.clone(), vec![]),
            (x.clone(), vec![acc.clone()]),
        ));
        let (lp, st) = (self.f.lpool.len(), self.f.state.clone());
        let in_loop = self.f.in_loop;
        self.f.depth += 1;
        self.f.in_loop = true;
        self.open(b, vec![]);
        self.f.lpool.push((i.clone(), it.clone()));
        self.f.lpool.push((acc.clone(), at.clone()));
        for _ in 0..self.r.range(0, 3) {
            self.action();
        }
        let d = self.get(&at);
        let acc2 = if is_float(&at) {
            self.val(Op::FBin(FOp::Add, acc, d))
        } else {
            let o = *self.r.pick(&[BinOp::Add, BinOp::Xor, BinOp::Mul]);
            let m = matches!(o, BinOp::Add | BinOp::Mul).then_some(Overflow::Wrap);
            self.val(Op::Bin(o, m, acc, d))
        };
        let i2 = self.val(Op::Bin(BinOp::Add, Some(Overflow::Wrap), i, one));
        self.close(Term::Br(h, vec![i2, acc2]));
        self.f.depth -= 1;
        self.f.in_loop = in_loop;
        self.f.lpool.truncate(lp);
        self.f.state = st;
        self.open(x, vec![(xa.clone(), at.clone())]);
        self.f.lpool.push((xa.clone(), at.clone()));
        self.maybe_state(&xa, &at);
    }

    /// A pointer to an integer leaf whose offset in its object is a multiple of its size,
    /// in an object the verifier knows is 8-aligned (a global or a stack or heap object).
    fn aligned_leaf(&mut self) -> Option<(String, Ty)> {
        let objs: Vec<Obj> = self
            .f
            .objs
            .iter()
            .filter(|o| !o.ro && o.sparse.is_none() && !o.p.starts_with("%p"))
            .cloned()
            .collect();
        for _ in 0..6 {
            if objs.is_empty() {
                return None;
            }
            let o = self.r.pick(&objs).clone();
            let mut paths = Vec::new();
            leaf_paths_capped(o.ty.clone(), vec![], 0, &mut paths);
            if paths.is_empty() {
                continue;
            }
            let (path, off, t) = self.r.pick(&paths).clone();
            let size = t.size().unwrap_or(0);
            let ok = match t {
                // cg-thumb: 32-bit atomics only.
                Ty::Int { bits: 32, .. } => true,
                Ty::Int { .. } => !self.small(),
                _ => false,
            };
            if ok && size > 0 && off % size == 0 {
                let p = self.follow(o.p.clone(), &o.ty, &path);
                return Some((p, t));
            }
        }
        None
    }

    fn atomic_op(&mut self) {
        let Some((p, t)) = self.aligned_leaf() else {
            return self.load_op();
        };
        let order = |g: &mut G| {
            g.r.pick(&["relaxed", "acquire", "release", "acq_rel", "seq_cst"])
                .to_string()
        };
        let scope = |g: &mut G| g.r.pick(&["workgroup", "device", "system"]).to_string();
        match self.r.below(3) {
            0 => {
                let v = self.def(Op::AtomicLoad(p), &t);
                self.maybe_state(&v, &t);
            }
            1 => {
                let v = self.get(&t);
                self.eff(Op::AtomicStore(p, v));
            }
            _ => {
                let v = self.get(&t);
                let (o, s) = (order(self), scope(self));
                let old = self.def(
                    Op::AtomicAdd {
                        ptr: p,
                        val: v,
                        order: o,
                        scope: s,
                    },
                    &t,
                );
                self.maybe_state(&old, &t);
            }
        }
    }

    /// `critical.enter`, straight-line work, `critical.exit` (one block: balanced on every
    /// path).
    fn critical(&mut self) {
        self.eff(Op::CriticalEnter);
        for _ in 0..self.r.range(0, 3) {
            match self.r.below(3) {
                0 => self.int_op(),
                1 => self.load_op(),
                _ => self.store_op(),
            }
        }
        self.eff(Op::CriticalExit);
    }

    // ------------------------------------------------------------------ terminators

    /// The state to pass along an edge: sometimes permuted among slots of one type (a
    /// parallel move with cycles) or with a slot replaced by another value.
    fn edge_args(&mut self) -> Vec<String> {
        let mut s: Vec<(String, Ty)> = self.f.state.clone();
        if self.r.chance(30) {
            for _ in 0..3 {
                let a = self.r.below(s.len() as u64) as usize;
                let b = self.r.below(s.len() as u64) as usize;
                if s[a].1 == s[b].1 {
                    let x = s[a].0.clone();
                    s[a].0 = s[b].0.clone();
                    s[b].0 = x;
                }
            }
        }
        s.into_iter().map(|(v, _)| v).collect()
    }

    fn target(&mut self) -> (String, Vec<String>) {
        let j = self.r.below(self.f.nb as u64);
        (format!("B{j}"), self.edge_args())
    }

    fn ret_term(&mut self) {
        for p in self.f.heap.clone() {
            self.eff(Op::HeapFree(p));
        }
        if self.f.idx == 0 {
            // The end state: some global leaves.
            let objs: Vec<Obj> = self.f.objs.iter().filter(|o| !o.local).cloned().collect();
            for o in objs.iter().take(4) {
                let (p, t) = self.leaf(o, true);
                let v = self.val(Op::Load(p));
                let w = if is_float(&t) {
                    let k = self.konst(&t, Lit::Float(0.0, 0.0));
                    let c = self.val(Op::Cmp(CmpOp::Lt, v, k));
                    self.coerce(c, &Ty::Bool, &u32t(), false)
                } else {
                    self.coerce(v, &t, &u32t(), false)
                };
                self.eff(Op::CallExtern("@output".into(), vec![w]));
            }
            return self.close(Term::Ret(None));
        }
        let rt = self.sigs[self.f.idx].ret.clone();
        if rt == Ty::Unit {
            return self.close(Term::Ret(None));
        }
        let s: Vec<(String, Ty)> = self.f.state.clone();
        let (v, t) = self.r.pick(&s).clone();
        let trap = self.r.chance(10);
        let v = self.coerce(v, &t, &rt, trap);
        self.close(Term::Ret(Some(v)));
    }

    fn terminator(&mut self) {
        match self.r.below(100) {
            0..=29 => {
                let (l, a) = self.target();
                self.close(Term::Br(l, a));
            }
            30..=59 => {
                let c = self.get(&Ty::Bool);
                let a = self.target();
                let b = self.target();
                self.close(Term::CondBr(c, a, b));
            }
            60..=89 => self.switch(),
            90..=97 => self.ret_term(),
            _ => {
                let code = if self.r.chance(50) {
                    None
                } else {
                    Some(self.r.range(1, 1000) as u32)
                };
                self.close(Term::Trap(code));
            }
        }
    }

    fn switch(&mut self) {
        let t = self.int_ty();
        let x = self.get(&t);
        let (sel, keys): (String, Vec<i128>) = match self.r.below(4) {
            0 => {
                // Dense from 0: a jump table.
                let m = (1i128 << self.r.range(1, 6)) - 1;
                let m = m.min(range_of(&t).1);
                let mk = self.konst_int(&t, m);
                let s = self.val(Op::Bin(BinOp::And, None, x, mk));
                let keys = (0..=m).filter(|_| self.r.chance(85)).collect();
                (s, keys)
            }
            1 => {
                // Dense around an offset (negative for signed types).
                let (lo, hi) = range_of(&t);
                let base = if lo < 0 && self.r.chance(50) {
                    -(self.r.below(40) as i128) - 1
                } else {
                    (self.r.below(1000) as i128).min(hi - 16)
                };
                let mk = self.konst_int(&t, 15);
                let s = self.val(Op::Bin(BinOp::And, None, x, mk));
                let bk = self.konst_int(&t, base);
                let s = self.val(Op::Bin(BinOp::Add, Some(Overflow::Wrap), s, bk));
                let keys = (base..base + 16).filter(|_| self.r.chance(80)).collect();
                (s, keys)
            }
            _ => {
                // Sparse: edge values and small ones.
                let mut ks = BTreeSet::new();
                let many = self.r.chance(20);
                let n = 1 + self.r.below(if many { 40 } else { 6 });
                for _ in 0..n {
                    let k = if self.r.chance(50) {
                        self.r.below(8) as i128
                    } else {
                        self.int_lit(&t)
                    };
                    ks.insert(k);
                }
                (x, ks.into_iter().collect())
            }
        };
        let d = self.target();
        let mut cases = Vec::new();
        for k in keys {
            if fits(&t, k) {
                let tg = self.target();
                cases.push((k, tg));
            }
        }
        self.close(Term::Switch(sel, d, cases));
    }
}

/// The scalar slots of `t` (the interpreter's flattened layout).
fn slots(t: &Ty) -> u64 {
    match t {
        Ty::Array(e, n) => slots(e) * n,
        Ty::Struct(_, fs) => fs.iter().map(slots).sum(),
        _ => 1,
    }
}

/// The scalar leaf types of `t`, in order.
pub fn leaf_types(t: &Ty, out: &mut Vec<Ty>) {
    match t {
        Ty::Array(e, n) => {
            let mut one = Vec::new();
            leaf_types(e, &mut one);
            for _ in 0..*n.min(&4096) {
                out.extend(one.iter().cloned());
            }
        }
        Ty::Struct(_, fs) => fs.iter().for_each(|f| leaf_types(f, out)),
        t => out.push(t.clone()),
    }
}

/// Scalar leaves of `t` (at most 64) with their path and packed byte offset.
fn leaf_paths_capped(t: Ty, at: Vec<u64>, off: u64, out: &mut Vec<(Vec<u64>, u64, Ty)>) {
    if out.len() >= 64 {
        return;
    }
    match t {
        Ty::Array(e, n) => {
            let es = e.size().unwrap_or(0);
            for k in 0..n.min(8) {
                let mut p = at.clone();
                p.push(k);
                leaf_paths_capped((*e).clone(), p, off + k * es, out);
            }
        }
        Ty::Struct(_, fs) => {
            let mut o = off;
            for (k, f) in fs.into_iter().enumerate() {
                let mut p = at.clone();
                p.push(k as u64);
                let fsz = f.size().unwrap_or(0);
                leaf_paths_capped(f, p, o, out);
                o += fsz;
            }
        }
        t => out.push((at, off, t)),
    }
}

/// Every scalar leaf of `t` with its path of constant indices.
fn leaf_paths(t: Ty, at: Vec<u64>, out: &mut Vec<(Vec<u64>, Ty)>) {
    match t {
        Ty::Array(e, n) => {
            for k in 0..n {
                let mut p = at.clone();
                p.push(k);
                leaf_paths((*e).clone(), p, out);
            }
        }
        Ty::Struct(_, fs) => {
            for (k, f) in fs.into_iter().enumerate() {
                let mut p = at.clone();
                p.push(k as u64);
                leaf_paths(f, p, out);
            }
        }
        t => out.push((at, t)),
    }
}
