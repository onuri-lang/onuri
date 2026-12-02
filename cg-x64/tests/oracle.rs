//! Oracle tests for the IR -> x86-64 lowering: every program runs on the
//! reference interpreter (with the pilot `TaskHost`) and, on Linux x86-64, as
//! a native ELF; outputs and trap behaviour must agree. Elsewhere the
//! programs are only checked to lower to a well-formed ELF.

/// Writes executables and starts processes under one lock. A child forked by another test
/// thread while an executable is still open for writing would inherit that descriptor, and
/// `exec` of the executable would then fail with ETXTBSY ("Text file busy").
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
static EXEC_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn write_exe(path: &std::path::Path, bytes: &[u8]) {
    use std::os::unix::fs::PermissionsExt;
    let _g = EXEC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::write(path, bytes).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn spawn(cmd: &mut std::process::Command) -> std::process::Child {
    let _g = EXEC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    cmd.spawn().unwrap()
}

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use cg_x64::lower::lower;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::TaskHost;
use onuri_interp::interp::Machine;
use onuri_interp::ir::{BinOp, CmpOp, Module, Op, Overflow, Term, Ty};

/// Pilot reference programs that only use `input_len`/`input`/`output`.
const PILOT: &[&str] = &[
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

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

struct Prog {
    name: String,
    module: Module,
    cases: Vec<Vec<u32>>,
}

/// `; cases: 1 2 | 3 | ` lists the inputs, one case per `|` group.
fn cases_of(src: &str) -> Vec<Vec<u32>> {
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
fn random_cases(name: &str, src: &str) -> Vec<Vec<u32>> {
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
fn substitute_struct(src: &str, m: &mut Module) {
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

fn programs() -> Vec<Prog> {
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
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/oracle");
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
enum End {
    Ok,
    Trap,
    /// A runtime error in the interpreter; exit status 2 natively.
    Error,
}

/// Output, end and, for a trap, its kind (see `trap_kind`).
fn interp(m: &Module, input: &[u32]) -> (Vec<u32>, End, &'static str) {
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
fn trap_kind(msg: &str) -> &'static str {
    match msg {
        "trap" => "trap",
        "integer overflow" => "overflow",
        "division by zero" => "divide by zero",
        m if m.starts_with("shift by") => "shift amount",
        m if m.contains("out of bounds") => "bounds",
        m if m.contains("does not fit") => "fcvt",
        "stack overflow" => "stack overflow",
        m => panic!("unknown trap `{m}`"),
    }
}

/// Each IR value's type, enough to name what an instruction works on.
fn value_types(m: &Module, f: &onuri_interp::ir::Func) -> HashMap<String, Ty> {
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

fn ty_name(t: Option<&Ty>) -> String {
    match t {
        Some(Ty::Int { signed, bits }) => format!("{}{bits}", if *signed { 'i' } else { 'u' }),
        Some(Ty::Float { bits }) => format!("f{bits}"),
        Some(Ty::Bool) => "bool".into(),
        Some(Ty::Ptr { .. }) => "ptr".into(),
        Some(Ty::Struct(..)) => "struct".into(),
        Some(Ty::Array(..)) => "array".into(),
        Some(Ty::Unit) => "unit".into(),
        None => "?".into(),
    }
}

/// The coverage keys of an instruction: its variant, then the variant with
/// its operation, overflow mode and operand type. `None` when the lowering
/// rejects it. Exhaustive on purpose: a new `Op` must be classified here.
fn op_keys(op: &Op, ty: &HashMap<String, Ty>) -> Option<Vec<String>> {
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
        Op::VolatileLoad(..)
        | Op::VolatileStore(..)
        | Op::IntToPtr(..)
        | Op::GpuLocalId(..)
        | Op::GpuWorkgroupId(..)
        | Op::GpuBarrier
        | Op::GpuSharedAlloc(..) => return None,
    })
}

fn term_key(t: &Term) -> &'static str {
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
fn supported_keys() -> Vec<String> {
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

#[test]
fn oracle_has_at_least_100_programs() {
    let n = programs().len();
    assert!(n >= 100, "only {n} oracle programs");
}

/// Every supported instruction and terminator (by operation, overflow mode
/// and operand type) appears in some program, and every trap kind ends at
/// least three programs.
#[test]
fn oracle_programs_cover_every_supported_instruction() {
    let progs = programs();
    let mut seen = HashSet::new();
    let mut kinds: HashMap<&str, HashSet<&str>> = HashMap::new();
    for p in &progs {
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

#[test]
fn coverage_keys_name_operation_mode_and_type() {
    let m = onuri_interp::parse::parse(
        "onuri.ir 0\nentry\nfn @main() -> unit {\n^entry:\n    %a = const f32 1.0\n    %b = le %a, %a\n    %c = const i64 1\n    %d = mul.trap %c, %c\n    %e = fcvt.u64 %a\n    ret\n}\n",
    )
    .unwrap();
    let ty = value_types(&m, &m.fns[0]);
    let keys: Vec<_> = m.fns[0].blocks[0]
        .insts
        .iter()
        .flat_map(|i| op_keys(&i.op, &ty).unwrap())
        .collect();
    for k in ["Cmp.Le.f32", "Bin.Mul.Trap.i64", "FCvt.f32.u64"] {
        assert!(keys.iter().any(|x| x == k), "{k} not in {keys:?}");
    }
    // Instructions the lowering rejects have no key; a typo in a key is not covered.
    assert_eq!(op_keys(&Op::GpuBarrier, &ty), None);
    assert!(!supported_keys().contains(&"Cmp.Le.f16".to_string()));
    // An unknown trap message is a test bug, not a silent new kind.
    assert!(std::panic::catch_unwind(|| trap_kind("bogus")).is_err());
}

fn rejects(src: &str, what: &str) {
    let m = onuri_interp::parse::parse(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let e = lower(&m).expect_err(what);
    assert!(e.contains(what), "`{e}` does not mention `{what}`");
}

#[test]
fn rejects_unsupported_programs() {
    let wrap = |body: &str| {
        format!("onuri.ir 0\nentry\nfn @main() -> unit {{\n^entry:\n{body}\n    ret\n}}\n")
    };
    rejects(
        &wrap("    %x = const u32 1\n    heap.free %x"),
        "expected a pointer",
    );
    // Sizes that overflow u64 are verify errors; a huge representable one
    // lowers (and traps at run time as a failed allocation).
    rejects(
        &wrap("    %p = heap.alloc [u64; 2305843009213693952]"),
        "overflows",
    );
    rejects(
        &wrap("    %p = stack.alloc [[u8; 4294967296]; 4294967296]"),
        "overflows",
    );
    let huge =
        onuri_interp::parse::parse(&wrap("    %p = heap.alloc [u8; 1152921504606846976]")).unwrap();
    lower(&huge).unwrap();
    rejects(
        &wrap(
            "    %a = const u32 4\n    %p = inttoptr %a, ptr<volatile u32, private>\n    %v = volatile.load %p",
        ),
        "volatile",
    );
    rejects(&wrap("    %i = gpu.local_id 0"), "gpu");
    rejects(&wrap("    gpu.barrier"), "gpu");
    rejects(&wrap("    %s = gpu.shared_alloc u32"), "gpu");
    rejects(
        "onuri.ir 0\nhandler(interrupt(3))\nfn @h() -> unit {\n^entry:\n    ret\n}\nentry\nfn @main() -> unit {\n^entry:\n    ret\n}\n",
        "handler",
    );
    rejects(
        "onuri.ir 0\nhandler(kernel)\nfn @k() -> unit {\n^entry:\n    ret\n}\nentry\nfn @main() -> unit {\n^entry:\n    ret\n}\n",
        "handler",
    );
    // Each extern is called: one no kept code calls is removed by ir::prune (RFC-0012 §4.9)
    // before lowering, so it is not checked.
    let ext = |decl: &str, body: &str| {
        format!(
            "onuri.ir 0\nextern fn {decl}\nentry\nfn @main() -> unit {{\n^entry:\n{body}\n    ret\n}}\n"
        )
    };
    rejects(
        &ext(
            "@ui_next_event() -> u32",
            "    %r = call_extern @ui_next_event()",
        ),
        "not supported by the native runtime",
    );
    lower(&onuri_interp::parse::parse(&ext("@ui_next_event() -> u32", "")).unwrap()).unwrap();
    for (sig, body) in [
        (
            "@output(u64) -> unit",
            "    %a = const u64 1\n    call_extern @output(%a)",
        ),
        ("@net_accept() -> u32", "    %r = call_extern @net_accept()"),
        (
            "@net_recv(i32, ptr<u32, private>, u32) -> u32",
            "    %c = const i32 0\n    %b = stack.alloc u32\n    %n = const u32 1\n    %r = call_extern @net_recv(%c, %b, %n)",
        ),
        (
            "@net_emit(i32, u32) -> unit",
            "    %c = const i32 0\n    %k = const u32 1\n    call_extern @net_emit(%c, %k)",
        ),
        (
            "@net_close(u32) -> unit",
            "    %c = const u32 0\n    call_extern @net_close(%c)",
        ),
    ] {
        rejects(&ext(sig, body), "wrong signature");
    }
    rejects(
        "onuri.ir 0\nfn @main() -> unit {\n^entry:\n    ret\n}\n",
        "no `entry`",
    );
    rejects(
        "onuri.ir 0\nentry\nfn @main(%a: u32) -> unit {\n^entry:\n    ret\n}\n",
        "no parameters",
    );
    rejects(&wrap("    %x = const u8 256"), "does not fit");
    let switch = |v: &str, cases: &str| {
        format!(
            "onuri.ir 0\nentry\nfn @main() -> unit {{\n^entry:\n    %v = const {v}\n    switch %v, ^d{cases}\n^a:\n    ret\n^d:\n    ret\n}}\n"
        )
    };
    rejects(&switch("i8 1", ", 128: ^a"), "does not fit");
    rejects(&switch("u8 1", ", -1: ^a"), "does not fit");
    rejects(&switch("u32 1", ", 1: ^a, 1: ^a"), "appears twice");
    rejects(&switch("bool true", ", 1: ^a"), "switch");
    rejects(&wrap("    %x = add.wrap %nope, %nope"), "undefined value");
    rejects(
        &wrap("    %a = const u32 1\n    %b = const u64 1\n    %x = add.wrap %a, %b"),
        "do not match",
    );
    rejects(
        &wrap("    %p = stack.alloc [u32; 4]\n    %v = load %p"),
        "cannot load",
    );
    rejects(&wrap("    %x = call @nope()"), "unknown function");
    // An IR function called through `call_extern` is an error, not a panic.
    rejects(
        "onuri.ir 0\nfn @f() -> unit {\n^entry:\n    ret\n}\nentry\nfn @main() -> unit {\n^entry:\n    call_extern @f()\n    ret\n}\n",
        "not an extern",
    );
    // The pilot programs that open files or connections.
    for p in ["quota.a", "relay.a"] {
        let src = std::fs::read_to_string(root().join(format!("pilot/reference/{p}.onu"))).unwrap();
        let m = compile_with(&src, Candidate::A).unwrap();
        let e = lower(&m).unwrap_err();
        assert!(
            e.contains("not supported by the native runtime"),
            "{p}: {e}"
        );
    }
}

/// Runs every case natively and compares it with the interpreter.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_oracle() {
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;

    let mut failures = Vec::new();
    let mut runs = 0;
    for p in programs() {
        let path =
            std::env::temp_dir().join(format!("cg-x64-oracle-{}-{}", std::process::id(), p.name));
        write_exe(&path, &lower(&p.module).unwrap());
        for c in &p.cases {
            let (want_out, want_end, _) = interp(&p.module, c);
            let want = (want_out, want_end);
            let out = spawn(
                Command::new(&path)
                    .args(c.iter().map(u32::to_string))
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped()),
            )
            .wait_with_output()
            .unwrap();
            let end = match (out.status.code(), out.status.signal()) {
                (Some(0), _) => End::Ok,
                (Some(2), _) => End::Error,
                (_, Some(4)) => End::Trap, // SIGILL from ud2
                (code, sig) => panic!("{} {c:?}: exit {code:?}, signal {sig:?}", p.name),
            };
            let got: Vec<u32> = String::from_utf8(out.stdout)
                .unwrap()
                .lines()
                .map(|l| l.parse().unwrap())
                .collect();
            runs += 1;
            if (got.clone(), end) != want {
                failures.push(format!(
                    "{} {c:?}: native {got:?}, interpreter {want:?}",
                    p.name
                ));
            }
        }
        std::fs::remove_file(&path).unwrap();
    }
    assert!(
        failures.is_empty(),
        "{} of {runs} runs differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
    eprintln!("{runs} native runs agree with the interpreter");
}

/// Lowers IR text `body` (the entry block of `@main`, which may print with
/// `@output`), runs it natively, optionally under a 64 MiB address-space
/// limit, and returns (exit code, signal, stdout lines, stderr).
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn run_native(name: &str, body: &str, limit: bool) -> (Option<i32>, Option<i32>, Vec<u32>, String) {
    use std::os::unix::process::ExitStatusExt;
    let src = format!(
        "onuri.ir 0\nextern fn @output(u32) -> unit\nentry\nfn @main() -> unit {{\n^entry:\n{body}\n}}\n"
    );
    let m = onuri_interp::parse::parse(&src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let path = std::env::temp_dir().join(format!("cg-x64-heap-{}-{name}", std::process::id()));
    write_exe(&path, &lower(&m).unwrap());
    let script = if limit {
        "ulimit -v 65536 && exec \"$0\""
    } else {
        "exec \"$0\""
    };
    let out = spawn(
        std::process::Command::new("sh")
            .args(["-c", script])
            .arg(&path)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped()),
    )
    .wait_with_output()
    .unwrap();
    std::fs::remove_file(&path).unwrap();
    let lines = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| l.parse().unwrap())
        .collect();
    (
        out.status.code(),
        out.status.signal(),
        lines,
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// 200 rounds of a 1 MiB block, with or without `heap.free`.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn rounds(free: &str) -> String {
    format!(
        "    %z = const u32 0\n    %n = const u32 200\n    %one = const u32 1\n    br ^l(%z)\n^l(%i: u32):\n    %m = lt %i, %n\n    cond_br %m, ^b(%i), ^e\n^b(%j: u32):\n    %p = heap.alloc [u8; 1048576]\n{free}    %j1 = add.wrap %j, %one\n    br ^l(%j1)\n^e:\n    ret"
    )
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const OOM: &str = "trap: heap allocation failed";
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const BAD_FREE: &str = "trap: heap.free of a pointer not live";

/// Under a 64 MiB address-space limit, 200 freed 1 MiB blocks fit (they are
/// reused) and 200 live ones fail with the allocation-failure trap
/// (RFC-0007 F3), as does one block too big for any address space.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_heap_reuse_and_failure() {
    let ok = run_native("free", &rounds("    heap.free %p\n"), true);
    assert_eq!((ok.0, ok.1), (Some(0), None), "with free: {ok:?}");
    for (name, body, limit) in [
        ("leak", rounds(""), true),
        (
            "huge",
            "    %p = heap.alloc [u8; 1152921504606846976]\n    ret".to_string(),
            false,
        ),
    ] {
        let (code, sig, _, err) = run_native(name, &body, limit);
        assert_eq!((code, sig), (None, Some(4)), "{name}: {err}");
        assert!(err.contains(OOM), "{name}: stderr {err:?}");
    }
}

/// `heap.try_alloc_n` (RFC-0007 F3 `try_*`): under the 64 MiB limit, 1 MiB blocks are taken
/// until `mmap` fails, which gives `false` instead of the trap; a size past any address space
/// gives `false` too, and a plain allocation still works afterwards (a freed block is reused).
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_heap_try_alloc_reports_failure() {
    let body = "    %d = stack.alloc ptr<u8, private>
    %z = const u32 0
    %one = const u32 1
    %mib = const u32 1048576
    %cap = const u32 1000
    br ^l(%z)
^l(%i: u32):
    %ok = heap.try_alloc_n u8, %mib, %d
    cond_br %ok, ^more(%i), ^done(%i)
^more(%j: u32):
    %j1 = add.wrap %j, %one
    %m = lt %j1, %cap
    cond_br %m, ^l(%j1), ^done(%j1)
^done(%n: u32):
    call_extern @output(%n)
    %huge = const u64 1152921504606846976
    %ok2 = heap.try_alloc_n u8, %huge, %d
    %r = zext.u32 %ok2
    call_extern @output(%r)
    %p = load %d
    heap.free %p
    %q = heap.alloc [u8; 1048576]
    call_extern @output(%one)
    ret";
    let (code, sig, out, err) = run_native("try", body, true);
    assert_eq!((code, sig), (Some(0), None), "{err}");
    assert_eq!(out.len(), 3, "{out:?} {err}");
    assert!((10..64).contains(&out[0]), "{out:?}");
    assert_eq!(&out[1..], &[0, 1]);
}

/// First fit skips a free block that is too small and takes a later one:
/// the blocks come back with the values written before they were freed
/// (native only: the interpreter rejects reading freed memory).
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_heap_first_fit_reuses_blocks() {
    // Index 2: a free block keeps its free-list link in its first 8 bytes.
    let body = "    %z = const u32 2
    %small = heap.alloc [u32; 4]
    %big = heap.alloc [u32; 64]
    %s0 = elem.addr %small, %z
    %b0 = elem.addr %big, %z
    %v1 = const u32 111
    %v2 = const u32 222
    store %s0, %v1
    store %b0, %v2
    heap.free %big
    heap.free %small
    %c = heap.alloc [u32; 64]
    %c0 = elem.addr %c, %z
    %w1 = load %c0
    call_extern @output(%w1)
    %d = heap.alloc [u32; 4]
    %d0 = elem.addr %d, %z
    %w2 = load %d0
    call_extern @output(%w2)
    ret";
    let (code, _, out, err) = run_native("firstfit", body, false);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(out, vec![222, 111]);
}

/// `heap.free` traps on a double free, an interior pointer and a stack pointer.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_heap_bad_free_traps() {
    for (name, body) in [
        (
            "double",
            "    %p = heap.alloc u64\n    heap.free %p\n    heap.free %p\n    ret",
        ),
        (
            "interior",
            "    %p = heap.alloc [u64; 4]\n    %i = const u32 1\n    %q = elem.addr %p, %i\n    heap.free %q\n    ret",
        ),
        (
            "stack",
            "    %p = stack.alloc [u64; 4]\n    heap.free %p\n    ret",
        ),
    ] {
        let (code, sig, _, err) = run_native(name, body, false);
        assert_eq!((code, sig), (None, Some(4)), "{name}: {err}");
        assert!(err.contains(BAD_FREE), "{name}: stderr {err:?}");
    }
    // A valid free in between still works.
    let (code, _, _, err) = run_native(
        "valid",
        "    %p = heap.alloc u64\n    %q = heap.alloc u64\n    heap.free %p\n    heap.free %q\n    ret",
        false,
    );
    assert_eq!(code, Some(0), "{err}");
}

/// `large_frame.oir` with 9 nested 1 MiB frames needs more than the usual
/// soft 8 MiB stack limit: the program raises the soft limit to the hard one
/// at start. Under a hard 8 MiB limit it runs out of stack and dies by
/// SIGSEGV on the guard (big frames are probed page by page).
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_stack_limit_is_raised_and_enforced() {
    use std::os::unix::process::ExitStatusExt;
    let src = std::fs::read_to_string(root().join("cg-x64/tests/oracle/large_frame.oir")).unwrap();
    let m = onuri_interp::parse::parse(&src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let path = std::env::temp_dir().join(format!("cg-x64-stack-{}", std::process::id()));
    write_exe(&path, &lower(&m).unwrap());
    let run = |script: &str| {
        spawn(
            std::process::Command::new("sh")
                .args(["-c", script])
                .arg(&path)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped()),
        )
        .wait_with_output()
        .unwrap()
    };
    // Soft 8 MiB; skipped (exit 99) when the hard limit is below 16 MiB.
    let soft = run(
        "h=$(ulimit -H -s); [ \"$h\" = unlimited ] || [ \"$h\" -ge 16384 ] || exit 99; \
         ulimit -S -s 8192 && exec \"$0\" 8",
    );
    if soft.status.code() != Some(99) {
        assert_eq!(soft.status.code(), Some(0), "soft limit: {soft:?}");
        assert_eq!(String::from_utf8_lossy(&soft.stdout), "36036\n131070\n");
    }
    let hard = run("ulimit -s 8192 && exec \"$0\" 8");
    assert_eq!(hard.status.signal(), Some(11), "hard limit: {hard:?}");
    std::fs::remove_file(&path).unwrap();
}

/// RFC-0008: a package of several modules (interp/tests/modules/calc) lowers to one image;
/// its exported function keeps its symbol in the ELF symbol table.
#[test]
fn package_keeps_exported_symbols() {
    let dir = root().join("interp/tests/modules/calc");
    let p = onuri_interp::front::modules::compile_dir(&dir, Candidate::A)
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
    let elf = lower(&p.module).unwrap();
    let syms = cg_x64::elf::symbols(&elf);
    assert_eq!(syms.len(), 1, "{syms:?}");
    assert_eq!(syms[0].0, "onuri_mix");
}

/// `ir::prune` (RFC-0012 §4.9) runs before lowering: an item no root reaches is not in the
/// image, so the image is byte-identical to the one built without it. An extern no kept code
/// calls links no runtime: here the unused `@net_accept` would otherwise bring the host.net
/// listener (and its port argument) and the unused `heap.alloc` the allocator.
#[test]
fn unreached_items_are_not_in_the_image() {
    let used = "onuri.ir 0\nextern fn @output(u32) -> unit\nglobal @g: u32 = 5\n\
        entry\nfn @main() -> unit {\n^entry:\n  %p = global.addr @g\n  %v = load %p\n\
          call_extern @output(%v)\n  ret\n}\n";
    let unused = "extern fn @net_accept() -> i32\nglobal @big: [u32; 300] = 7\n\
        rodata @s: [u8; 3] = b\"abc\"\n\
        fn @dead() -> i32 {\n^entry:\n  %p = global.addr @big\n  %q = global.addr @s\n\
          %h = heap.alloc u32\n  %c = call_extern @net_accept()\n  ret %c\n}\n";
    let with = onuri_interp::parse::parse(&format!("{used}{unused}")).unwrap();
    let without = onuri_interp::parse::parse(used).unwrap();
    onuri_interp::check::check(&with).unwrap();
    let (a, b) = (lower(&with).unwrap(), lower(&without).unwrap());
    assert_eq!(a, b);
    // Without pruning the same module would link the net runtime and the allocator.
    let all_used = format!(
        "onuri.ir 0\nextern fn @output(u32) -> unit\n{unused}entry\nfn @main() -> unit {{\n^entry:\n  %c = call @dead()\n  ret\n}}\n"
    );
    let big = lower(&onuri_interp::parse::parse(&all_used).unwrap()).unwrap();
    assert!(big.len() > a.len() + 1024, "{} vs {}", big.len(), a.len());
}

/// The same package run natively matches the interpreter on every case of its root file.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn package_matches_the_interpreter_natively() {
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;

    let dir = root().join("interp/tests/modules/calc");
    let p = onuri_interp::front::modules::compile_dir(&dir, Candidate::A)
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
    let path = std::env::temp_dir().join(format!("cg-x64-package-{}", std::process::id()));
    write_exe(&path, &lower(&p.module).unwrap());
    let cases = cases_of(&std::fs::read_to_string(dir.join("main.onu")).unwrap());
    assert!(cases.len() >= 4);
    for c in &cases {
        let (want_out, want_end, _) = interp(&p.module, c);
        assert_eq!(want_end, End::Ok);
        let out = spawn(
            Command::new(&path)
                .args(c.iter().map(u32::to_string))
                .stdout(std::process::Stdio::piped()),
        )
        .wait_with_output()
        .unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{c:?}: {:?}",
            out.status.signal()
        );
        let got: Vec<u32> = String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(|l| l.parse().unwrap())
            .collect();
        assert_eq!(got, want_out, "{c:?}");
    }
    std::fs::remove_file(&path).unwrap();
}
