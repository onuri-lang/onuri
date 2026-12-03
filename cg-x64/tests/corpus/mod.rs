//! The oracle corpus shared by the backends' oracle tests (`cg-x64/tests/oracle.rs`,
//! `cg-a64/tests/oracle.rs`): the pilot reference programs and every file in
//! `cg-x64/tests/oracle/`, with their input cases, and the interpreter run each backend is
//! compared with. One corpus, not a copy per backend.
#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::TaskHost;
use onuri_interp::interp::Machine;
use onuri_interp::ir::{BinOp, CmpOp, Module, Op, Overflow, Term, Ty};

/// Pilot reference programs that only use `input_len`/`input`/`output`.
pub const PILOT: &[&str] = &[
    "automaton.a",
    "bitrev.a",
    "budget.a",
    "budget.b",
    "checksum.b",
    "cursor.a",
    "cursor.b",
    "ema.a",
    "fields.a",
    "fields.b",
    "fractions.a",
    "lowerbound.a",
    "maxinc.b",
    "merge.b",
    "ring.b",
    "rotate.a",
    "split.a",
    "split.b",
    "stable.a",
    "strip.a",
    "varint.a",
];

/// The repository root.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

pub struct Prog {
    pub name: String,
    pub module: Module,
    pub cases: Vec<Vec<u32>>,
}

/// `; cases: 1 2 | 3 | ` lists the inputs, one case per `|` group.
pub fn cases_of(src: &str) -> Vec<Vec<u32>> {
    src.lines()
        .find_map(|l| l.strip_prefix("; cases:").or(l.strip_prefix("// cases:")))
        .map(|c| {
            c.split('|')
                .map(|g| g.split_whitespace().map(|n| n.parse().unwrap()).collect())
                .collect()
        })
        .unwrap_or_else(|| vec![vec![]])
}

/// `; random: N b0 b1 ...` adds N seeded cases; input `i` is below `bi`, or
/// any u32 (biased towards edge values) when `bi` is 0.
pub fn random_cases(name: &str, src: &str) -> Vec<Vec<u32>> {
    let directive = |l| str::strip_prefix(l, "; random:").or(l.strip_prefix("// random:"));
    let Some(spec) = src.lines().find_map(directive) else {
        return vec![];
    };
    let nums: Vec<u32> = spec
        .split_whitespace()
        .map(|n| n.parse().unwrap())
        .collect();
    // xorshift64*, seeded from the file name (FNV-1a) so every run is the same.
    let mut x = name.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    });
    let mut next = move || {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as u32
    };
    const EDGE: [u32; 8] = [0, 1, 2, 0x7f, 0x80, 0x7fff_ffff, 0x8000_0000, u32::MAX];
    (0..nums[0])
        .map(|_| {
            nums[1..]
                .iter()
                .map(|&b| match (b, next() % 4) {
                    (0, 0) => EDGE[next() as usize % EDGE.len()],
                    (0, 1) => next() % 300,
                    (0, 2) => u32::MAX - next() % 300,
                    (0, _) => next(),
                    (b, _) => next() % b,
                })
                .collect()
        })
        .collect()
}

/// `; struct [i8; 9999] = u8, u64, i16` replaces that placeholder type with a
/// struct of those fields: the IR text format has no struct types, and the
/// frontend has no arrays of structs, so this is how such programs are written.
pub fn substitute_struct(src: &str, m: &mut Module) {
    let Some(spec) = src.lines().find_map(|l| l.strip_prefix("; struct ")) else {
        return;
    };
    let (from, fields) = spec.split_once(" = ").unwrap();
    let from = onuri_interp::parse::ty(from, 0).unwrap();
    let to = Ty::Struct(
        "S".into(),
        fields
            .split(", ")
            .map(|f| onuri_interp::parse::ty(f, 0).unwrap())
            .collect(),
    );
    fn sub(t: &mut Ty, from: &Ty, to: &Ty) {
        if t == from {
            *t = to.clone();
        }
        match t {
            Ty::Array(e, _) => sub(e, from, to),
            Ty::Ptr { pointee, .. } => sub(pointee, from, to),
            Ty::Struct(_, fs) => fs.iter_mut().for_each(|f| sub(f, from, to)),
            _ => {}
        }
    }
    for f in &mut m.fns {
        sub(&mut f.ret, &from, &to);
        let params = f.params.iter_mut().map(|(_, t)| t);
        let bparams = f
            .blocks
            .iter_mut()
            .flat_map(|b| b.params.iter_mut().map(|(_, t)| t));
        params.chain(bparams).for_each(|t| sub(t, &from, &to));
        for b in &mut f.blocks {
            for i in &mut b.insts {
                if let Op::StackAlloc(t) = &mut i.op {
                    sub(t, &from, &to);
                }
            }
        }
    }
}

pub fn programs() -> Vec<Prog> {
    let mut out = Vec::new();
    for p in PILOT {
        let (task, cand) = p.split_once('.').unwrap();
        let cand = match cand {
            "a" => Candidate::A,
            "b" => Candidate::B,
            _ => Candidate::C,
        };
        let path = root().join(format!("pilot/reference/{p}.onu"));
        let src = std::fs::read_to_string(&path).unwrap();
        let module = compile_with(&src, cand).unwrap_or_else(|d| panic!("{p}: {}", d.to_json()));
        out.push(Prog {
            name: p.to_string(),
            module,
            cases: onuri_interp::pilot::cases(task, true),
        });
    }
    let dir = root().join("cg-x64/tests/oracle");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    for f in files {
        let src = std::fs::read_to_string(&f).unwrap();
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        let mut module = match f.extension().and_then(|e| e.to_str()) {
            Some("oir") => onuri_interp::parse::parse(&src),
            _ => compile_with(&src, Candidate::A),
        }
        .unwrap_or_else(|d| panic!("{name}: {}", d.to_json()));
        substitute_struct(&src, &mut module);
        let mut cases = cases_of(&src);
        cases.extend(random_cases(&name, &src));
        out.push(Prog {
            name,
            module,
            cases,
        });
    }
    out
}

#[derive(Debug, PartialEq)]
pub enum End {
    Ok,
    Trap,
    /// A runtime error in the interpreter; exit status 2 natively.
    Error,
}

/// Output, end and, for a trap, its kind (see `trap_kind`).
pub fn interp(m: &Module, input: &[u32]) -> (Vec<u32>, End, &'static str) {
    // The interpreter recurses once per IR call: give deep programs room, up to its
    // call-depth limit.
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(onuri_interp::interp::STACK_BYTES)
            .spawn_scoped(s, || {
                let mut vm = Machine::new(m, TaskHost::new(input.to_vec())).unwrap();
                let (end, kind) = match vm.run_entry() {
                    Ok(_) => (End::Ok, ""),
                    Err(d) if d.kind == "trap" => (End::Trap, trap_kind(&d.msg)),
                    Err(_) => (End::Error, ""),
                };
                (vm.host.output.clone(), end, kind)
            })
            .unwrap()
            .join()
            .unwrap()
    })
}

/// The kind of trap from the interpreter's message.
pub fn trap_kind(msg: &str) -> &'static str {
    match msg {
        "trap" => "trap",
        "integer overflow" => "overflow",
        "division by zero" => "divide by zero",
        m if m.starts_with("shift by") => "shift amount",
        m if m.contains("out of bounds") => "bounds",
        m if m.contains("does not fit") => "fcvt",
        "stack overflow" => "stack overflow",
        // RFC-0011 / ADR-0022: a `call_indirect` outside its type's class (cg-a64 only).
        m if m.starts_with("fnptr_class") => "fnptr_class",
        m => panic!("unknown trap `{m}`"),
    }
}

/// Each IR value's type, enough to name what an instruction works on.
pub fn value_types(m: &Module, f: &onuri_interp::ir::Func) -> HashMap<String, Ty> {
    let mut ty: HashMap<String, Ty> = f.params.iter().cloned().collect();
    let pointee = |t: Option<&Ty>| match t {
        Some(Ty::Ptr { pointee, .. }) => Some((**pointee).clone()),
        _ => None,
    };
    let ptr = |t: Ty| Ty::Ptr {
        volatile: false,
        pointee: Box::new(t),
        space: onuri_interp::ir::Space::Private,
    };
    // Values may be used before the block that defines them: two passes.
    for _ in 0..2 {
        for b in &f.blocks {
            ty.extend(b.params.iter().cloned());
            for i in &b.insts {
                let t = match &i.op {
                    Op::Const(t, _)
                    | Op::Zext(t, _)
                    | Op::Sext(t, _)
                    | Op::Trunc(t, _)
                    | Op::FCvt(t, _) => Some(t.clone()),
                    Op::Bin(_, _, a, _) | Op::FBin(_, a, _) | Op::FNeg(a) | Op::Not(a) => {
                        ty.get(a).cloned()
                    }
                    Op::AtomicAdd { val, .. } => ty.get(val).cloned(),
                    Op::Cmp(..) => Some(Ty::Bool),
                    Op::Load(p) | Op::AtomicLoad(p) => pointee(ty.get(p)),
                    Op::StackAlloc(t) => Some(ptr(t.clone())),
                    Op::GlobalAddr(g) => m
                        .globals
                        .iter()
                        .find(|x| &x.name == g)
                        .map(|x| ptr(x.ty.clone())),
                    Op::ElemAddr(p, _) => match pointee(ty.get(p)) {
                        Some(Ty::Array(e, _)) => Some(ptr(*e)),
                        _ => ty.get(p).cloned(),
                    },
                    Op::FieldAddr(p, k) => match pointee(ty.get(p)) {
                        Some(Ty::Struct(_, fs)) => Some(ptr(fs[*k as usize].clone())),
                        _ => None,
                    },
                    Op::Call(g, _) => m.func(g).map(|g| g.ret.clone()),
                    Op::CallExtern(g, _) => m.ext(g).map(|g| g.ret.clone()),
                    _ => None,
                };
                if let (Some(d), Some(t)) = (&i.dest, t) {
                    ty.insert(d.clone(), t);
                }
            }
        }
    }
    ty
}

pub fn ty_name(t: Option<&Ty>) -> String {
    match t {
        Some(Ty::Int { signed, bits }) => format!("{}{bits}", if *signed { 'i' } else { 'u' }),
        Some(Ty::Float { bits }) => format!("f{bits}"),
        Some(Ty::Bool) => "bool".into(),
        Some(Ty::Ptr { .. }) => "ptr".into(),
        Some(Ty::FnPtr(_)) => "fnptr".into(),
        Some(Ty::Struct(..)) => "struct".into(),
        Some(Ty::Array(..)) => "array".into(),
        Some(Ty::Unit) => "unit".into(),
        None => "?".into(),
    }
}

/// The coverage keys of an instruction: its variant, then the variant with
/// its operation, overflow mode and operand type. `None` when the lowering
/// rejects it. Exhaustive on purpose: a new `Op` must be classified here.
pub fn op_keys(op: &Op, ty: &HashMap<String, Ty>) -> Option<Vec<String>> {
    let t = |v: &String| ty_name(ty.get(v));
    let name = |s: &str| s.to_string();
    Some(match op {
        Op::Const(..) => vec![name("Const")],
        Op::Bin(o, m, a, _) => {
            let m = m.map(|m| format!(".{m:?}")).unwrap_or_default();
            vec![name("Bin"), format!("Bin.{o:?}{m}.{}", t(a))]
        }
        Op::Not(a) => vec![name("Not"), format!("Not.{}", t(a))],
        Op::Cmp(c, a, _) => vec![name("Cmp"), format!("Cmp.{c:?}.{}", t(a))],
        Op::Zext(..) => vec![name("Zext")],
        Op::Sext(..) => vec![name("Sext")],
        Op::Trunc(..) => vec![name("Trunc")],
        Op::ElemAddr(..) => vec![name("ElemAddr")],
        Op::FieldAddr(..) => vec![name("FieldAddr")],
        Op::CopyBytes(..) => vec![name("CopyBytes")],
        Op::GlobalAddr(..) => vec![name("GlobalAddr")],
        Op::StackAlloc(..) => vec![name("StackAlloc")],
        Op::Load(..) => vec![name("Load")],
        Op::Store(..) => vec![name("Store")],
        Op::AtomicLoad(..) => vec![name("AtomicLoad")],
        Op::AtomicStore(..) => vec![name("AtomicStore")],
        Op::AtomicAdd { .. } => vec![name("AtomicAdd")],
        Op::CriticalEnter => vec![name("CriticalEnter")],
        Op::CriticalExit => vec![name("CriticalExit")],
        Op::Call(..) => vec![name("Call")],
        Op::CallExtern(..) => vec![name("CallExtern")],
        Op::BoundsCheck(..) => vec![name("BoundsCheck")],
        Op::FBin(o, a, _) => vec![name("FBin"), format!("FBin.{o:?}.{}", t(a))],
        Op::FNeg(a) => vec![name("FNeg"), format!("FNeg.{}", t(a))],
        Op::FCvt(to, a) => vec![name("FCvt"), format!("FCvt.{}.{}", t(a), ty_name(Some(to)))],
        Op::HeapAlloc(..) => vec![name("HeapAlloc")],
        Op::HeapAllocN(..) => vec![name("HeapAllocN")],
        Op::HeapTryAllocN(..) => vec![name("HeapTryAllocN")],
        Op::HeapFree(..) => vec![name("HeapFree")],
        // cg-x64 rejects these. cg-a64 lowers the first three only for the
        // foreign C memory of a shared library, which its `android_so` test
        // covers, and the function pointers in its `fnptr` test, not in this
        // shared executable oracle (RFC-0011 section 4.2).
        Op::VolatileLoad(..)
        | Op::VolatileStore(..)
        | Op::IntToPtr(..)
        | Op::FuncAddr(..)
        | Op::CallIndirect(..)
        | Op::FnPtrNull(_)
        | Op::FnPtrIsNull(_)
        | Op::GpuLocalId(..)
        | Op::GpuWorkgroupId(..)
        | Op::GpuBarrier
        | Op::GpuSharedAlloc(..) => return None,
    })
}

pub fn term_key(t: &Term) -> &'static str {
    match t {
        Term::Br(..) => "Br",
        Term::CondBr(..) => "CondBr",
        Term::Ret(None) => "Ret",
        Term::Ret(Some(_)) => "Ret.value",
        Term::Trap(_) => "Trap",
        Term::Switch(..) => "Switch",
    }
}

/// Every key the lowering supports, which some program must exercise.
pub fn supported_keys() -> Vec<String> {
    let mut want: Vec<String> = [
        "Const",
        "Bin",
        "Not",
        "Cmp",
        "Zext",
        "Sext",
        "Trunc",
        "ElemAddr",
        "FieldAddr",
        "CopyBytes",
        "GlobalAddr",
        "StackAlloc",
        "HeapAlloc",
        "HeapAllocN",
        "HeapTryAllocN",
        "HeapFree",
        "Load",
        "Store",
        "AtomicLoad",
        "AtomicStore",
        "AtomicAdd",
        "CriticalEnter",
        "CriticalExit",
        "Call",
        "CallExtern",
        "BoundsCheck",
        "FBin",
        "FNeg",
        "FCvt",
        "Br",
        "CondBr",
        "Ret",
        "Ret.value",
        "Trap",
        "Switch",
        "Not.bool",
        "Cmp.Eq.bool",
        "Cmp.Ne.bool",
    ]
    .map(String::from)
    .to_vec();
    let ints = ["i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64"];
    let cmps = [
        CmpOp::Eq,
        CmpOp::Ne,
        CmpOp::Lt,
        CmpOp::Le,
        CmpOp::Gt,
        CmpOp::Ge,
    ];
    for t in ints {
        for o in [BinOp::Add, BinOp::Sub, BinOp::Mul, BinOp::Div, BinOp::Rem] {
            for m in [Overflow::Wrap, Overflow::Trap] {
                want.push(format!("Bin.{o:?}.{m:?}.{t}"));
            }
        }
        for o in [BinOp::And, BinOp::Or, BinOp::Xor, BinOp::Shl, BinOp::Shr] {
            want.push(format!("Bin.{o:?}.{t}"));
        }
        want.push(format!("Not.{t}"));
        for f in ["f32", "f64"] {
            want.push(format!("FCvt.{t}.{f}"));
            want.push(format!("FCvt.{f}.{t}"));
        }
    }
    for t in ints.iter().chain(&["f32", "f64"]) {
        for c in cmps {
            want.push(format!("Cmp.{c:?}.{t}"));
        }
    }
    for f in ["f32", "f64"] {
        for o in ["Add", "Sub", "Mul", "Div"] {
            want.push(format!("FBin.{o}.{f}"));
        }
        want.push(format!("FNeg.{f}"));
    }
    want.extend(["FCvt.f32.f64", "FCvt.f64.f32"].map(String::from));
    want
}

/// Panics unless every supported instruction and terminator (by operation,
/// overflow mode and operand type) appears in some program of `progs`, and
/// every trap kind ends at least three programs.
pub fn check_coverage(progs: &[Prog]) {
    let mut seen = HashSet::new();
    let mut kinds: HashMap<&str, HashSet<&str>> = HashMap::new();
    for p in progs {
        for f in &p.module.fns {
            let ty = value_types(&p.module, f);
            for b in &f.blocks {
                for i in &b.insts {
                    let keys = op_keys(&i.op, &ty)
                        .unwrap_or_else(|| panic!("{}: unsupported {:?}", p.name, i.op));
                    seen.extend(keys);
                }
                seen.insert(term_key(&b.term).to_string());
            }
        }
        for c in &p.cases {
            let (_, end, kind) = interp(&p.module, c);
            if end == End::Trap {
                kinds.entry(kind).or_default().insert(&p.name);
            }
        }
    }
    let missing: Vec<String> = supported_keys()
        .into_iter()
        .filter(|k| !seen.contains(k))
        .collect();
    assert!(missing.is_empty(), "not covered: {missing:?}");
    for k in [
        "overflow",
        "divide by zero",
        "shift amount",
        "bounds",
        "fcvt",
        "trap",
    ] {
        let n = kinds.get(k).map_or(0, HashSet::len);
        assert!(n >= 3, "only {n} programs trap by {k}: {:?}", kinds.get(k));
    }
}
