//! Oracle tests: IR and Onuri programs lowered to Thumb-2 must give the
//! interpreter's result on QEMU `mps2-an385`.
//!
//! The output of a run is the UART0 text: one `W <addr> <value>` line per
//! volatile store, then `ret <value>`, `halt` or `trap`. The interpreter's
//! result is rendered the same way.
//!
//! Locally every program runs on the `thumb-sim` simulator, with faults
//! vectored to the image's HardFault handler as on QEMU. The QEMU
//! comparison, the ground truth, runs when `ONURI_QEMU=1` (the `qemu-thumb`
//! CI job) and needs `qemu-system-arm`.
//!
//! The oracle (ADR-0004, embedded criterion 1) is the programs of common/oracle.rs
//! plus the shared corpus: the pilot reference programs and cg-x64's oracle
//! files (cg-x64/tests/oracle), run on the task host with one image per
//! input. Shared programs cg-thumb rejects (floats, heap, a frame over the
//! stack) are listed with the reason, and the list is checked. Inputs that
//! recurse deeper than the stack must instead end in `stack overflow` (the
//! MPU stack guard), on the simulator and on QEMU. Gates: at least 100
//! programs, and every instruction cg-thumb lowers (by operation, overflow
//! mode, operand type and extern; the types an access takes come from the
//! lowering itself) exercised, with every trap kind ending at least three
//! programs.
//!
//! The L1 and L2 litmus tests at the end check the embedded graduation items
//! and the stage 1+ criteria of domains/embedded/VALUES.md:
//! - L1: flash (loadable bytes) at most 4 KiB, RAM (static RAM plus the
//!   stack high-water mark on the simulator) at most 1 KiB, and a main loop
//!   with no runtime steps. VALUES.md names Cortex-M0+ / RV32; stage 1
//!   targets Cortex-M3 (`mps2-an385`), so these are M3 figures.
//! - L2 (UART receive interrupts into a ring buffer), 10,000 bytes at varied
//!   pacing on the simulator and QEMU with input fed to UART0: echoed bytes
//!   and the final `dropped` match the interpreter (not the whole trace: the
//!   number of main-loop passes depends on interrupt timing). The overflow
//!   run holds main until a burst is in, so it drops bytes on every run.
//! - L2's worst-case handler time comes from the simulator, in steps
//!   (instructions plus exception entries, not cycles) on the traced image:
//!   QEMU's M3 has no working DWT cycle counter (CYCCNT reads 0).
//! - The L1/L2 modules go through the capability checker (E8) first.

use std::collections::{HashMap, HashSet};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use cg_thumb::lower::{Image, Options, lower};
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::{EmbeddedHost, TaskHost};
use onuri_interp::interp::{Machine, Outcome, Val};
use onuri_interp::ir::{Func, Module, Op, Space, Term, Ty};
use onuri_interp::parse::parse;

mod common;

use common::oracle::*;

/// The interpreter's run, rendered as the image prints it: (UART text, exit status).
fn expected(m: &Module, input: Option<&[u32]>) -> (String, i32) {
    // The interpreter recurses once per IR call: give deep programs room, up to its
    // call-depth limit.
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(onuri_interp::interp::STACK_BYTES)
            .spawn_scoped(s, || expected_on_this_thread(m, input))
            .unwrap()
            .join()
            .unwrap()
    })
}

fn expected_on_this_thread(m: &Module, input: Option<&[u32]>) -> (String, i32) {
    let (r, mut out): (_, String) = match input {
        Some(input) => {
            let mut vm = Machine::new(m, TaskHost::new(input.to_vec())).unwrap();
            let r = vm.run_entry();
            let out = vm
                .host
                .output
                .iter()
                .map(|v| format!("O {v:08x}\n"))
                .collect();
            (r, out)
        }
        None => {
            let mut vm = Machine::new(m, EmbeddedHost::new(TICKS)).unwrap();
            let r = vm.run_entry();
            let out = vm
                .host
                .mmio_log
                .iter()
                .filter(|e| e.write)
                .map(|e| format!("W {:08x} {:08x}\n", e.addr, e.value))
                .collect();
            (r, out)
        }
    };
    let status = match r {
        Ok(Outcome::Returned(Val::Unit)) => {
            out += "ret\n";
            0
        }
        Ok(Outcome::Returned(Val::Int { v, bits: 64, .. })) => {
            out += &format!("ret {v:016x}\n");
            0
        }
        Ok(Outcome::Returned(Val::Int { v, .. })) => {
            out += &format!("ret {v:08x}\n");
            0
        }
        Ok(Outcome::Returned(Val::Bool(b))) => {
            out += &format!("ret {:08x}\n", b as u32);
            0
        }
        Ok(Outcome::Halted) => {
            out += "halt\n";
            0
        }
        // The interpreter's call-depth limit: the fault handler's report for the stack guard.
        Err(d) if d.kind == "trap" && d.msg == "stack overflow" => {
            out += "stack overflow\n";
            1
        }
        Err(d) if d.kind == "trap" => {
            out += "trap\n";
            1
        }
        other => panic!("unexpected interpreter result {other:?}"),
    };
    (out, status)
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

/// The vector table: the image's single segment starts at file offset 84 and address 0.
fn vector(img: &Image, e: usize) -> u32 {
    u32_at(&img.elf, 84 + 4 * e)
}

// ------------------------------------------------------------- coverage gate

/// Each IR value's type, enough to name what an instruction works on.
fn value_types(m: &Module, f: &Func) -> HashMap<String, Ty> {
    let mut ty: HashMap<String, Ty> = f.params.iter().cloned().collect();
    let pointee = |t: Option<&Ty>| match t {
        Some(Ty::Ptr { pointee, .. }) => Some((**pointee).clone()),
        _ => None,
    };
    let ptr = |t: Ty| Ty::Ptr {
        volatile: false,
        pointee: Box::new(t),
        space: Space::Private,
    };
    // Values may be used before the block that defines them: two passes.
    for _ in 0..2 {
        for b in &f.blocks {
            ty.extend(b.params.iter().cloned());
            for i in &b.insts {
                let t = match &i.op {
                    Op::Const(t, _) | Op::Zext(t, _) | Op::Sext(t, _) | Op::Trunc(t, _) => {
                        Some(t.clone())
                    }
                    Op::IntToPtr(_, t) => Some(t.clone()),
                    Op::Bin(_, _, a, _) | Op::Not(a) => ty.get(a).cloned(),
                    Op::AtomicAdd { val, .. } => ty.get(val).cloned(),
                    Op::Cmp(..) => Some(Ty::Bool),
                    Op::Load(p) | Op::AtomicLoad(p) | Op::VolatileLoad(p) => pointee(ty.get(p)),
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
        Some(Ty::FnPtr(_)) => "fnptr".into(),
        Some(Ty::Struct(..)) => "struct".into(),
        Some(Ty::Array(..)) => "array".into(),
        Some(Ty::Unit) => "unit".into(),
        None => "?".into(),
    }
}

/// The coverage keys of an instruction: its variant, then the variant with
/// what the lowering tells apart (operation, overflow mode, operand types,
/// extern). `None` when cg-thumb rejects it. Exhaustive on purpose: a new
/// `Op` must be classified here.
fn op_keys(op: &Op, ty: &HashMap<String, Ty>) -> Option<Vec<String>> {
    let t = |v: &String| ty_name(ty.get(v));
    let pt = |v: &String| match ty.get(v) {
        Some(Ty::Ptr { pointee, .. }) => ty_name(Some(pointee)),
        _ => "?".into(),
    };
    let name = |s: &str| s.to_string();
    Some(match op {
        Op::Const(c, _) => vec![name("Const"), format!("Const.{}", ty_name(Some(c)))],
        Op::Bin(o, m, a, _) => {
            let m = m.map(|m| format!(".{m:?}")).unwrap_or_default();
            vec![name("Bin"), format!("Bin.{o:?}{m}.{}", t(a))]
        }
        Op::Not(a) => vec![name("Not"), format!("Not.{}", t(a))],
        Op::Cmp(c, a, _) => vec![name("Cmp"), format!("Cmp.{c:?}.{}", t(a))],
        Op::Zext(to, a) | Op::Sext(to, a) | Op::Trunc(to, a) => {
            let v = match op {
                Op::Zext(..) => "Zext",
                Op::Sext(..) => "Sext",
                _ => "Trunc",
            };
            vec![
                name(v),
                format!("{v}.{}", t(a)),
                format!("{v}.to.{}", ty_name(Some(to))),
            ]
        }
        Op::IntToPtr(..) => vec![name("IntToPtr")],
        Op::ElemAddr(..) => vec![name("ElemAddr")],
        Op::FieldAddr(..) => vec![name("FieldAddr")],
        Op::CopyBytes(d, ..) => {
            // The lowering's own rule: mixed when the scalars differ in size.
            let mixed = match ty.get(d) {
                Some(Ty::Ptr { pointee, .. }) => cg_thumb::lower::leaf_size(pointee).is_none(),
                _ => false,
            };
            let kind = if mixed { "mixed" } else { "uniform" };
            vec![name("CopyBytes"), format!("CopyBytes.{kind}")]
        }
        Op::GlobalAddr(..) => vec![name("GlobalAddr")],
        Op::StackAlloc(..) => vec![name("StackAlloc")],
        Op::Load(p) => vec![name("Load"), format!("Load.{}", pt(p))],
        Op::Store(p, _) => vec![name("Store"), format!("Store.{}", pt(p))],
        Op::VolatileLoad(p) => vec![name("VolatileLoad"), format!("VolatileLoad.{}", pt(p))],
        Op::VolatileStore(p, _) => vec![name("VolatileStore"), format!("VolatileStore.{}", pt(p))],
        Op::AtomicLoad(p) => vec![name("AtomicLoad"), format!("AtomicLoad.{}", pt(p))],
        Op::AtomicStore(p, _) => vec![name("AtomicStore"), format!("AtomicStore.{}", pt(p))],
        Op::AtomicAdd { ptr, .. } => vec![name("AtomicAdd"), format!("AtomicAdd.{}", pt(ptr))],
        Op::CriticalEnter => vec![name("CriticalEnter")],
        Op::CriticalExit => vec![name("CriticalExit")],
        Op::Call(..) => vec![name("Call")],
        Op::CallExtern(e, _) => vec![
            name("CallExtern"),
            format!("CallExtern.{}", e.trim_start_matches('@')),
        ],
        Op::BoundsCheck(i, _) => vec![name("BoundsCheck"), format!("BoundsCheck.{}", t(i))],
        Op::HeapAlloc(..)
        | Op::HeapAllocN(..)
        | Op::HeapTryAllocN(..)
        | Op::HeapFree(..)
        | Op::FBin(..)
        | Op::FNeg(..)
        | Op::FCvt(..)
        | Op::GpuLocalId(..)
        | Op::GpuWorkgroupId(..)
        | Op::GpuBarrier
        | Op::GpuSharedAlloc(..)
        | Op::FuncAddr(..)
        | Op::CallIndirect(..)
        | Op::FnPtrNull(_)
        | Op::FnPtrIsNull(_) => return None,
    })
}

fn term_keys(t: &Term, ty: &HashMap<String, Ty>) -> Vec<String> {
    match t {
        Term::Br(..) => vec!["Br".into()],
        Term::CondBr(..) => vec!["CondBr".into()],
        Term::Ret(None) => vec!["Ret".into()],
        Term::Ret(Some(v)) => vec!["Ret".into(), format!("Ret.{}", ty_name(ty.get(v)))],
        Term::Trap(None) => vec!["Trap".into()],
        Term::Trap(Some(_)) => vec!["Trap".into(), "Trap.code".into()],
        Term::Switch(v, ..) => vec!["Switch".into(), format!("Switch.{}", ty_name(ty.get(v)))],
    }
}

/// Every scalar IR type, to ask the lowering which ones an access takes.
fn scalar_types() -> Vec<Ty> {
    let more = ["bool", "f32", "f64", "ptr<u32, private>"];
    INTS.iter()
        .chain(&more)
        .map(|t| onuri_interp::parse::ty(t, 0).unwrap())
        .collect()
}

/// Every key cg-thumb supports, which some program must exercise.
fn supported_keys() -> Vec<String> {
    let mut want: Vec<String> = [
        "Const",
        "Bin",
        "Not",
        "Cmp",
        "Zext",
        "Sext",
        "Trunc",
        "IntToPtr",
        "ElemAddr",
        "FieldAddr",
        "CopyBytes",
        "CopyBytes.uniform",
        "CopyBytes.mixed",
        "GlobalAddr",
        "StackAlloc",
        "Load",
        "Store",
        "VolatileLoad",
        "VolatileStore",
        "AtomicLoad",
        "AtomicStore",
        "AtomicAdd",
        "CriticalEnter",
        "CriticalExit",
        "Call",
        "CallExtern",
        "CallExtern.input_len",
        "CallExtern.input",
        "CallExtern.output",
        "CallExtern.timer_start",
        "CallExtern.wfi",
        "CallExtern.uart_start",
        "BoundsCheck",
        "Br",
        "CondBr",
        "Ret",
        "Ret.bool",
        "Ret.ptr",
        "Trap",
        "Trap.code",
        "Switch",
        "Const.bool",
        "Not.bool",
        "Cmp.Eq.bool",
        "Cmp.Ne.bool",
        "Bin.And.bool",
        "Bin.Or.bool",
        "Bin.Xor.bool",
        "Load.bool",
        "Store.bool",
        "Load.ptr",
        "Store.ptr",
        "Handler.interrupt",
    ]
    .map(String::from)
    .to_vec();
    // Memory-access keys per type, from what the lowering accepts.
    use cg_thumb::lower::{atomic_rmw_supported, atomic_supported, volatile_supported};
    type Accepts = fn(&Ty) -> bool;
    let accepts: [(&[&str], Accepts); 3] = [
        (&["VolatileLoad", "VolatileStore"], volatile_supported),
        (&["AtomicLoad", "AtomicStore"], atomic_supported),
        (&["AtomicAdd"], atomic_rmw_supported),
    ];
    for t in scalar_types() {
        for (ops, ok) in accepts {
            if ok(&t) {
                want.extend(ops.iter().map(|o| format!("{o}.{}", ty_name(Some(&t)))));
            }
        }
    }
    for t in INTS {
        // `bounds.check` takes any integer width: narrow ones are widened
        // to 64 bits, 64-bit ones compared as register pairs.
        want.push(format!("BoundsCheck.{t}"));
        for o in ["Add", "Sub", "Mul", "Div", "Rem"] {
            for m in ["Wrap", "Trap"] {
                want.push(format!("Bin.{o}.{m}.{t}"));
            }
        }
        for o in ["And", "Or", "Xor", "Shl", "Shr"] {
            want.push(format!("Bin.{o}.{t}"));
        }
        for c in ["Eq", "Ne", "Lt", "Le", "Gt", "Ge"] {
            want.push(format!("Cmp.{c}.{t}"));
        }
        for k in [
            "Const", "Not", "Load", "Store", "Ret", "Switch", "Zext", "Zext.to", "Sext.to",
        ] {
            want.push(format!("{k}.{t}"));
        }
        // `sext` must widen and `trunc` must narrow (a bool source is 1 bit).
        if !t.ends_with("64") {
            want.push(format!("Sext.{t}"));
            want.push(format!("Trunc.to.{t}"));
        }
        if !t.ends_with('8') {
            want.push(format!("Trunc.{t}"));
        }
    }
    want.extend(["Zext.bool", "Sext.bool"].map(String::from));
    want
}

/// What an interpreter trap message says went wrong.
fn trap_kind(msg: &str) -> &'static str {
    match msg {
        "trap" => "trap",
        "integer overflow" => "overflow",
        "division by zero" => "divide by zero",
        m if m.starts_with("shift by") => "shift amount",
        m if m.contains("out of bounds") => "bounds",
        m if m.starts_with("trap ") => "trap",
        "stack overflow" => "stack overflow",
        m => panic!("unknown trap `{m}`"),
    }
}

/// The interpreter's trap message for a run that traps.
fn trap_msg(m: &Module, input: Option<&[u32]>) -> Option<String> {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(onuri_interp::interp::STACK_BYTES)
            .spawn_scoped(s, || {
                let r = match input {
                    Some(i) => Machine::new(m, TaskHost::new(i.to_vec()))
                        .unwrap()
                        .run_entry(),
                    None => Machine::new(m, EmbeddedHost::new(TICKS))
                        .unwrap()
                        .run_entry(),
                };
                match r {
                    Err(d) if d.kind == "trap" => Some(d.msg),
                    _ => None,
                }
            })
            .unwrap()
            .join()
            .unwrap()
    })
}

/// Criterion 1 (ADR-0004): at least 100 programs. Images of one program
/// with different inputs count once.
#[test]
fn oracle_has_at_least_100_programs() {
    let ps = programs();
    let progs: HashSet<&str> = ps.iter().map(|(n, _)| program_of(n)).collect();
    eprintln!("{} programs, {} images", progs.len(), ps.len());
    assert!(progs.len() >= 100, "only {} oracle programs", progs.len());
}

/// Every instruction and terminator cg-thumb lowers (by operation, overflow
/// mode, operand type and extern) appears in some oracle program, and
/// every trap kind ends at least three programs.
#[test]
fn oracle_covers_every_supported_instruction() {
    let ps = programs();
    let mut seen = HashSet::new();
    let mut kinds: HashMap<&str, HashSet<&str>> = HashMap::new();
    for (name, src) in &ps {
        let m = module(src);
        for f in &m.fns {
            if f.attrs.interrupt.is_some() {
                seen.insert("Handler.interrupt".to_string());
            }
            let ty = value_types(&m, f);
            for b in &f.blocks {
                for i in &b.insts {
                    let keys = op_keys(&i.op, &ty)
                        .unwrap_or_else(|| panic!("{name}: unsupported {:?}", i.op));
                    seen.extend(keys);
                }
                seen.extend(term_keys(&b.term, &ty));
            }
        }
        if let Some(msg) = trap_msg(&m, input(src)) {
            kinds
                .entry(trap_kind(&msg))
                .or_default()
                .insert(program_of(name));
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
        "trap",
    ] {
        let n = kinds.get(k).map_or(0, HashSet::len);
        assert!(n >= 3, "only {n} programs trap by {k}: {:?}", kinds.get(k));
    }
}

#[test]
fn coverage_keys_name_operation_mode_and_type() {
    let m = parse(&main_ir(
        "unit",
        "  %a = const i8 1\n  %b = le %a, %a\n  %c = const i64 1\n  %d = mul.trap %c, %c\n  %e = sext.u64 %a\n  %p = stack.alloc u16\n  %f = load %p\n  ret",
    ))
    .unwrap();
    let ty = value_types(&m, &m.fns[0]);
    let keys: Vec<_> = m.fns[0].blocks[0]
        .insts
        .iter()
        .flat_map(|i| op_keys(&i.op, &ty).unwrap())
        .collect();
    for k in [
        "Cmp.Le.i8",
        "Bin.Mul.Trap.i64",
        "Sext.i8",
        "Sext.to.u64",
        "Load.u16",
    ] {
        assert!(keys.iter().any(|x| x == k), "{k} not in {keys:?}");
    }
    // Instructions cg-thumb rejects have no key; a typo in a key is not covered.
    assert_eq!(op_keys(&Op::GpuBarrier, &ty), None);
    assert!(!supported_keys().contains(&"Cmp.Le.f32".to_string()));
    // Access keys follow what the lowering takes.
    let keys = supported_keys();
    for k in [
        "AtomicLoad.ptr",
        "AtomicStore.i8",
        "VolatileLoad.i16",
        "BoundsCheck.u8",
    ] {
        assert!(keys.iter().any(|x| x == k), "{k}");
    }
    for k in [
        "VolatileLoad.bool",
        "VolatileStore.u64",
        "AtomicLoad.i64",
        "AtomicAdd.u8",
    ] {
        assert!(!keys.iter().any(|x| x == k), "{k}");
    }
    // A copy is mixed when its scalars differ in size, as the lowering decides.
    let copy = |fs: &[&str]| {
        let fs = fs.iter().map(|f| onuri_interp::parse::ty(f, 0).unwrap());
        let s = Ty::Struct("S".into(), fs.collect());
        let p = Ty::Ptr {
            volatile: false,
            pointee: Box::new(s),
            space: Space::Private,
        };
        let ty = HashMap::from([("%d".to_string(), p)]);
        let op = Op::CopyBytes("%d".into(), "%d".into(), "%n".into());
        op_keys(&op, &ty).unwrap()[1].clone()
    };
    assert_eq!(copy(&["u32", "i32"]), "CopyBytes.uniform");
    assert_eq!(copy(&["u8", "u32"]), "CopyBytes.mixed");
    // An unknown trap message is a test bug, not a silent new kind.
    assert!(std::panic::catch_unwind(|| trap_kind("bogus")).is_err());
}

#[test]
fn programs_cover_the_suite_and_build() {
    let ps = programs();
    assert!(ps.len() >= 40, "{} programs", ps.len());
    let mut traps = 0;
    for (name, src) in &ps {
        let m = module(src);
        let (_, status) = expected(&m, input(src));
        traps += status;
        let img =
            lower(&m, &opts_for(input(src))).unwrap_or_else(|d| panic!("{name}: {}", d.to_json()));
        assert_eq!(&img.elf[..4], b"\x7fELF", "{name}");
        assert_eq!(vector(&img, 0), 0x2000_7000, "{name}: initial SP");
        assert_eq!(vector(&img, 1), img.symbol("reset").unwrap() | 1, "{name}");
        assert_eq!(vector(&img, 3), img.symbol("fault").unwrap() | 1, "{name}");
        assert_eq!(
            vector(&img, 15),
            img.symbol("systick").unwrap() | 1,
            "{name}"
        );
        for f in m
            .fns
            .iter()
            .filter_map(|f| f.attrs.interrupt.map(|n| (n, &f.name)))
        {
            let at = img.symbol(f.1).unwrap();
            assert_eq!(vector(&img, 16 + f.0 as usize), at | 1, "{name}: {}", f.1);
        }
    }
    assert!(traps >= 10, "the suite must exercise traps ({traps})");
}

#[test]
fn text_literals_stay_in_flash() {
    // RFC-0006 4.2 (embedded condition): literals are read-only data in flash, never copied to
    // RAM, and identical literals are stored once.
    let prog = |lit: &str| {
        format!(
            r#"fn n(s: &str) -> u32 {{ return s.byte_len(); }}
#[entry] fn main() -> u32 {{ return n("{lit}") + n("{lit}") + n("ok"); }}"#
        )
    };
    let long = "한글".repeat(40);
    let img = |src: &str| lower(&module_of(src), &opts()).unwrap();
    let (short, big) = (img(&prog("x")), img(&prog(&long)));
    assert_eq!(
        short.ram_bytes, big.ram_bytes,
        "a longer literal needs no more RAM"
    );
    let at = big.symbol("@str.0").unwrap();
    assert!(
        at < cg_thumb::lower::RAM_BASE,
        "literal at {at:#x} is not in flash"
    );
    assert!(
        big.symbol("@str.2").is_none(),
        "identical literals are merged"
    );
    let bytes = long.as_bytes();
    assert_eq!(
        big.elf.windows(bytes.len()).filter(|w| *w == bytes).count(),
        1,
        "the literal is in the image once"
    );
    // Reading the literals from flash gives the interpreter's result.
    let m = module_of(&prog(&long));
    assert_eq!(sim(&big.elf, false).unwrap(), expected(&m, None));
}

/// RFC-0011's function-pointer IR, one use each (RFC-0011 section 8, core step 7).
const FNPTR_USES: [(&str, &str); 5] = [
    ("func.addr", "    %p = func.addr @g\n    ret"),
    (
        "call_indirect",
        "    %s = stack.alloc fnptr<() -> unit>\n    %q = load %s\n    call_indirect %q()\n    ret",
    ),
    (
        "fnptr.null",
        "    %p = fnptr.null fnptr<() -> unit>\n    ret",
    ),
    ("fnptr", "    %p = stack.alloc fnptr<() -> unit>\n    ret"),
    ("fnptr", "    ret"),
];

/// RFC-0011 sections 4.6 and 4.10: Thumb has no foreign calls, so an `import("lib", "sym")`
/// extern is `unsupported_target`, also when no code calls it.
#[test]
fn imports_are_unsupported_target() {
    for body in ["    call_extern @wfi()\n    ret", "    ret"] {
        let src = format!(
            "onuri.ir 0\nimport(\"libc.so\", \"wfi\")\nextern fn @wfi() -> unit\nentry\nfn @main() -> unit {{\n^entry:\n{body}\n}}\n"
        );
        let m = parse(&src).unwrap_or_else(|d| panic!("{}", d.to_json()));
        let Err(e) = lower(&m, &opts()) else {
            panic!("lowered, but must fail:\n{src}");
        };
        assert_eq!(e.kind, "unsupported_target", "{}", e.to_json());
        assert!(
            e.extra.contains(&("inst", "import".to_string())),
            "{}",
            e.to_json()
        );
    }
}

/// RFC-0011 section 4.2: embedded is in maintenance, so cg-thumb rejects every function
/// pointer form with a structured `unsupported_target` error naming it, and never
/// miscompiles one. The last case has a `fnptr` only in a signature.
#[test]
fn function_pointers_are_unsupported_target() {
    for (inst, body) in FNPTR_USES {
        let g = if body == "    ret" {
            "fn @g(%f: fnptr<() -> unit>) -> unit {\n^entry:\n    ret\n}\n"
        } else {
            "fn @g() -> unit {\n^entry:\n    ret\n}\n"
        };
        let src = format!("onuri.ir 0\n{g}entry\nfn @main() -> unit {{\n^entry:\n{body}\n}}\n");
        let m = parse(&src).unwrap_or_else(|d| panic!("{}", d.to_json()));
        let Err(e) = lower(&m, &opts()) else {
            panic!("lowered, but must fail:\n{src}");
        };
        assert_eq!(e.kind, "unsupported_target", "{}", e.to_json());
        assert!(
            e.extra.contains(&("inst", inst.to_string())),
            "{inst}: {}",
            e.to_json()
        );
    }
}

/// #207 item 2: an integer address is a device address, which only `volatile.*` reaches.
/// The verifier accepts `inttoptr` to a plain pointer (a C library needs it, spec section 3)
/// and the interpreter stops at the first plain access with E7, but this backend used to
/// lower the access as an ordinary LDR/STR/LDREX into RAM or a device (`ret 00000055` for
/// every case below). It refuses the conversion now: the flows of the pointer (steps, calls,
/// memory) are not tracked, so refusing only the accesses would miss some.
#[test]
fn inttoptr_to_a_plain_pointer_is_refused() {
    let u32t = Ty::Int {
        signed: false,
        bits: 32,
    };
    let u8t = Ty::Int {
        signed: false,
        bits: 8,
    };
    let at = "  %a = const u64 0x20007100\n";
    let store_load =
        |p: &str| format!("  %v = const u32 0x55\n  store {p}, %v\n  %r = load {p}\n  ret %r");
    let mut cases: Vec<(&str, Module)> = [
        (
            "load and store",
            format!("{at}  %p = inttoptr %a, ptr<u32, private>\n{}", store_load("%p")),
        ),
        (
            "atomic",
            format!(
                "{at}  %p = inttoptr %a, ptr<u32, private>\n  %o = const u32 1\n  %r = atomic.rmw add %p, %o, relaxed, system\n  ret %r"
            ),
        ),
        (
            "array element",
            format!(
                "{at}  %p = inttoptr %a, ptr<[u32; 4], private>\n  %k = const u32 2\n  %q = elem.addr %p, %k\n{}",
                store_load("%q")
            ),
        ),
        (
            "a register pointer read from device memory",
            format!(
                "{at}  %p = inttoptr %a, ptr<ptr<volatile u32, private>, private>\n  %q = load %p\n  %r = volatile.load %q\n  ret %r"
            ),
        ),
    ]
    .into_iter()
    .map(|(n, body)| (n, parse(&main_ir("u32", &body)).unwrap()))
    .collect();
    // Passed on: the access is in another function.
    cases.push((
        "call argument",
        parse(&format!(
            "onuri.ir 0\nfn @get(%q: ptr<u32, private>) -> u32 {{\n^entry:\n  %r = load %q\n  ret %r\n}}\nentry\nfn @main() -> u32 {{\n^entry:\n{at}  %p = inttoptr %a, ptr<u32, private>\n  %r = call @get(%p)\n  ret %r\n}}\n"
        ))
        .unwrap(),
    ));
    // Struct types have no text form: retype `%p` and step to field 1 (aligned offset 4).
    let field = |pointee: Ty, defs: Vec<(String, Vec<Ty>)>| {
        let mut m = parse(&main_ir(
            "u32",
            &format!(
                "{at}  %p = inttoptr %a, ptr<u32, private>\n  %f = elem.addr %p, %a\n{}",
                store_load("%f")
            ),
        ))
        .unwrap();
        m.struct_defs = defs;
        for i in &mut m.fns[0].blocks[0].insts {
            match &mut i.op {
                Op::IntToPtr(_, t) => {
                    *t = Ty::Ptr {
                        volatile: false,
                        pointee: Box::new(pointee.clone()),
                        space: Space::Private,
                    }
                }
                op @ Op::ElemAddr(..) => *op = Op::FieldAddr("%p".into(), 1),
                _ => {}
            }
        }
        m
    };
    cases.push((
        "struct field",
        field(
            Ty::Struct("S".into(), vec![u8t.clone(), u32t.clone()]),
            vec![],
        ),
    ));
    cases.push((
        "struct field, struct written by name only",
        field(
            Ty::Struct("N".into(), vec![]),
            vec![("N".into(), vec![u8t, u32t])],
        ),
    ));
    for (name, m) in &cases {
        onuri_interp::check::verify(m).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let mut vm = Machine::new(m, EmbeddedHost::new(TICKS)).unwrap();
        let r = vm.run_entry();
        assert!(
            matches!(&r, Err(d) if d.msg.contains("(E7)")),
            "{name}: the interpreter gave {r:?}"
        );
        let e = match lower(m, &opts()) {
            Ok(_) => panic!("{name}: lowered, but must be refused"),
            Err(e) => e,
        };
        assert_eq!(e.kind, "codegen", "{name}: {}", e.to_json());
        assert!(
            e.msg.contains("inttoptr to ") && e.msg.contains("only a volatile pointer"),
            "{name}: {}",
            e.msg
        );
    }
    // Refused without any access too; a volatile register pointer still lowers, also as an
    // array of registers stepped by `elem.addr` (the oracle runs those).
    assert!(
        lower_err(&main_ir(
            "unit",
            &format!("{at}  %p = inttoptr %a, ptr<u8, private>\n  ret")
        ))
        .contains("inttoptr to ptr<u8, private>")
    );
    lower(
        &parse(&main_ir(
            "u32",
            "  %a = const u64 0x40020000\n  %p = inttoptr %a, ptr<volatile [u32; 4], private>\n  %k = const u32 2\n  %q = elem.addr %p, %k\n  %v = const u32 0x55\n  volatile.store %q, %v\n  %r = volatile.load %q\n  ret %r",
        ))
        .unwrap(),
        &opts(),
    )
    .unwrap();
}

#[test]
fn types_past_2_31_bytes_are_rejected_not_wrapped() {
    // Review of #114: `size` arithmetic in u32 used to wrap, so a huge local got a frame of
    // 0 bytes. Every type the module names must fit in 2^31 bytes, or lowering fails.
    for (decl, body) in [
        ("", "  %a = stack.alloc [u64; 1073741824]\n  ret"),
        ("", "  %a = stack.alloc [[u8; 65536]; 65537]\n  ret"),
        (
            "global @g: [u32; 1073741824] = 0\n",
            "  %p = global.addr @g\n  ret",
        ),
    ] {
        let src = format!("onuri.ir 0\n{decl}entry\nfn @main() -> unit {{\n^entry:\n{body}\n}}\n");
        let m = parse(&src).unwrap_or_else(|d| panic!("{}", d.to_json()));
        let Err(e) = lower(&m, &opts()) else {
            panic!("lowered, but must fail:\n{src}");
        };
        assert!(e.msg.contains("2^31"), "{src}: {}", e.to_json());
    }
}

#[test]
fn const_tables_are_naturally_aligned_in_flash() {
    // RFC-0012 section 5 (E10): a `const` table is typed rodata with its element type's natural
    // alignment, also right after an odd-length text literal, and stays in flash.
    let src = r#"const W: [u32; 2] = [0x11223344, 7];
const D: [u64; 2] = [0x0102030405060708, 9];
const H: [u16; 3] = [1, 2, 3];
fn n(s: &str) -> u32 { return s.byte_len(); }
#[entry] fn main() -> u32 { let i = 1u32; return n("odd") + W[i] + D[i] as u32 + H[i] as u32 + W[0] + (D[0] >> 32) as u32; }"#;
    let m = module_of(src);
    let img = lower(&m, &opts()).unwrap();
    assert!(img.symbol("@str.0").is_some());
    for (g, align) in [("@W", 4), ("@D", 8), ("@H", 2)] {
        let at = img
            .symbol(g)
            .unwrap_or_else(|| panic!("{g} is in the image"));
        assert_eq!(at % align, 0, "{g} at {at:#x} is not {align}-aligned");
        assert!(
            at < cg_thumb::lower::RAM_BASE,
            "{g} at {at:#x} is not in flash"
        );
    }
    assert_eq!(sim(&img.elf, false).unwrap(), expected(&m, None));
}

fn module_of(src: &str) -> Module {
    compile_with(src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()))
}

#[test]
fn elem_neg_index_outputs() {
    let m = parse(include_str!("../../cg-x64/tests/oracle/elem_neg_index.oir")).unwrap();
    for (k, want) in [
        (0, [30, 0, 20, 40, 10, 7, 10]),
        (1, [31, 1, 21, 31, 11, 7, 11]),
    ] {
        let lines: String = want.iter().map(|v| format!("O {v:08x}\n")).collect();
        assert_eq!(expected(&m, Some(&[k])), (lines + "ret\n", 0));
        let img = lower(&m, &opts_for(Some(&[k]))).unwrap();
        assert_eq!(sim(&img.elf, false), Ok(expected(&m, Some(&[k]))));
    }
}

#[test]
fn l1_handler_is_irq_1() {
    let m = parse(include_str!("../../litmus/embedded/l1-blink.oir")).unwrap();
    let img = lower(&m, &Options::default()).unwrap();
    assert_eq!(vector(&img, 17), img.symbol("@on_tick").unwrap() | 1);
    // Unused IRQs and faults go to the trap reporter; IRQ 0 forwards UART0 RX.
    assert_eq!(vector(&img, 18), img.symbol("fault").unwrap() | 1);
    assert_eq!(vector(&img, 16), img.symbol("uart_rx").unwrap() | 1);
    assert_eq!(vector(&img, 7), 0);
    // Startup code ends in semihosting: the image contains `bkpt 0xab`.
    assert!(img.elf.windows(2).any(|w| w == [0xab, 0xbe]));
}

fn lower_err(src: &str) -> String {
    let m = parse(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    match lower(&m, &opts()) {
        Ok(_) => panic!("lowering should fail:\n{src}"),
        Err(d) => {
            assert!(matches!(d.kind, "codegen" | "verify"), "{d:?}");
            d.msg
        }
    }
}

#[test]
fn rejects_unsupported_programs() {
    assert!(lower_err(&bin("f32", "fadd", "1.0", "2.0")).contains("no FPU"));
    assert!(
        lower_err(&main_ir(
            "u32",
            "  %p = heap.alloc u32\n  %v = load %p\n  ret %v"
        ))
        .contains("no_heap")
    );
    // RFC-0007: every heap.* form, and a source program using `Vec`/`Map` (embedded targets
    // are `no_heap`; under `#![cap(no_heap)]` the frontend already rejects the type name, R2).
    for body in [
        "  %n = const u32 4\n  %p = heap.alloc_n u32, %n\n  %v = load %p\n  ret %v",
        "  %d = stack.alloc ptr<u32, private>\n  %n = const u32 4\n  %ok = heap.try_alloc_n u32, %n, %d\n  %v = zext.u32 %ok\n  ret %v",
    ] {
        assert!(
            lower_err(&main_ir("u32", body)).contains("no_heap"),
            "{body}"
        );
    }
    for coll in [
        "Vec<u32> = Vec::new()",
        "Map<u32, u32> = Map::new_unseeded()",
    ] {
        let src = format!("#[entry] fn main() -> u32 {{ var v: {coll}; return v.len(); }}");
        let m = compile_with(&src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
        let d = lower(&m, &opts())
            .err()
            .expect("a heap program does not lower");
        assert!(d.msg.contains("no_heap"), "{coll}: {}", d.msg);
        let d = compile_with(&format!("#![cap(no_heap)]\n{src}"), Candidate::A).unwrap_err();
        assert_eq!(d.kind, "capability", "{coll}");
    }
    assert!(
        lower_err(
            "onuri.ir 0\nextern fn @net_accept() -> i32\nentry\nfn @main() -> i32 {\n^entry:\n  %c = call_extern @net_accept()\n  ret %c\n}\n"
        )
        .contains("no implementation on mps2-an385")
    );
    // Extern declarations are checked on the module as written, before `ir::prune`: an
    // unsupported or mistyped extern is an error even when nothing calls it (spec/ir-v0.md
    // section 8.1). A valid one nothing calls is not emitted (`unreached_items_are_not_in_the_image`).
    let unused = |decl: &str| {
        format!("onuri.ir 0\nextern fn {decl}\nentry\nfn @main() -> unit {{\n^entry:\n  ret\n}}\n")
    };
    assert!(lower_err(&unused("@net_accept() -> i32")).contains("no implementation on mps2-an385"));
    for decl in [
        "@output(u64) -> unit",
        "@input(u32) -> u64",
        "@timer_start(u32) -> unit",
        "@wfi() -> u32",
    ] {
        assert!(
            lower_err(&unused(decl)).contains("wrong signature"),
            "{decl}"
        );
    }
    let handler = |n: u32, params: &str| {
        format!(
            "onuri.ir 0\nhandler(interrupt({n}))\nfn @h({params}) -> unit {{\n^entry:\n  ret\n}}\nentry\nfn @main() -> unit {{\n^entry:\n  ret\n}}\n"
        )
    };
    assert!(lower_err(&handler(32, "")).contains("IRQs 0 to 31"));
    assert!(lower_err(&handler(3, "%x: u32")).contains("no parameters"));
    assert!(
        lower_err(&main_ir(
            "u8",
            "  %a = stack.alloc u8\n  %o = const u8 1\n  %r = atomic.rmw add %a, %o, relaxed, system\n  ret %r"
        ))
        .contains("32-bit integers only")
    );
    assert!(
        lower_err(&main_ir(
            "u64",
            "  %a = const u64 16\n  %p = inttoptr %a, ptr<volatile u64, private>\n  %r = volatile.load %p\n  ret %r"
        ))
        .contains("volatile access")
    );
    // No volatile bool (the interpreter has none either): the verifier refuses it first.
    assert!(
        lower_err(&main_ir(
            "unit",
            "  %a = const u64 0x40020000\n  %p = inttoptr %a, ptr<volatile bool, private>\n  %t = const bool true\n  volatile.store %p, %t\n  ret"
        ))
        .contains("volatile.store: needs a pointer to a volatile integer")
    );
    // The IR verifier runs first.
    assert!(
        lower_err(&main_ir(
            "unit",
            "  %v = const u32 0xffffffff\n  switch %v, ^d, -1: ^d\n^d:\n  ret"
        ))
        .contains("does not fit u32")
    );
    assert!(
        lower_err("onuri.ir 0\nfn @main() -> unit {\n^entry:\n  ret\n}\n").contains("no `entry`")
    );
    // A frame must fit the stack (28 KiB).
    assert!(
        lower_err(&main_ir("unit", "  %a = stack.alloc [u8; 28673]\n  ret"))
            .contains("does not fit the stack")
    );
    lower(
        &parse(&main_ir("unit", "  %a = stack.alloc [u8; 28000]\n  ret")).unwrap(),
        &opts(),
    )
    .unwrap();
    // The whole frame counts: the value slot of %a (8 bytes) and the pushed
    // r4/LR (8 bytes) on top of the object, exactly 28 KiB here...
    lower(
        &parse(&main_ir("unit", "  %a = stack.alloc [u8; 28656]\n  ret")).unwrap(),
        &opts(),
    )
    .unwrap();
    // ...and 8 bytes over here.
    assert!(
        lower_err(&main_ir("unit", "  %a = stack.alloc [u8; 28664]\n  ret"))
            .contains("does not fit the stack")
    );
    // A function without `stack.alloc` is checked too: 3600 value slots.
    let body: String = (0..3600)
        .map(|k| format!("  %v{k} = const u32 {k}\n"))
        .collect();
    assert!(lower_err(&main_ir("unit", &(body + "  ret"))).contains("does not fit the stack"));
    // Copying mixed-size scalars needs a constant count.
    let src = "; struct [i8; 9999] = u8, u32\n".to_string()
        + &main_ir(
            "unit",
            "  %a = stack.alloc [i8; 9999]\n  %b = stack.alloc [i8; 9999]\n  %z = const u32 0\n  %n = add.wrap %z, %z\n  copy.bytes %a, %b, %n\n  ret",
        )[11..];
    let mut m = parse(&format!("onuri.ir 0\n{src}")).unwrap();
    substitute_struct(&src, &mut m);
    let Err(e) = lower(&m, &opts()) else {
        panic!("a mixed copy with a computed count lowered")
    };
    assert!(e.msg.contains("needs a constant count"), "{}", e.msg);
    // Globals must fit RAM beside the stack (`@main` uses `@g`, or ir::prune removes it).
    assert!(
        lower_err(&format!(
            "onuri.ir 0\nglobal @g: [u32; 10000] = 0\n{}",
            &main_ir("unit", "  %p = global.addr @g\n  ret")[11..]
        ))
        .contains("at most")
    );
}

/// Runs an image on the simulator: (UART text, exit status) like QEMU.
/// Faults and `UDF` enter the image's HardFault handler, as on QEMU, so
/// its `trap`, `crash` and `stack overflow` reports are the image's own.
fn sim(elf: &[u8], div0_trap: bool) -> Result<(String, i32), String> {
    sim_machine(elf, div0_trap).map(|(out, _)| out)
}

/// [`sim`], also returning the machine as it stopped.
fn sim_machine(
    elf: &[u8],
    div0_trap: bool,
) -> Result<((String, i32), thumb_sim::Machine<thumb_sim::CmsdkUart>), String> {
    use thumb_sim::{Config, Machine, Stop};
    let cfg = Config {
        div0_trap,
        vector_faults: true,
        ..Config::default()
    };
    let mut m = Machine::with_mmio(cfg, thumb_sim::CmsdkUart::uart0());
    m.load_elf(elf).map_err(|e| format!("{e:?}"))?;
    let stop = m.run(50_000_000);
    let out = String::from_utf8_lossy(&m.mmio.out).into_owned();
    match stop {
        Stop::Breakpoint { imm: 0xAB, .. } if m.r[0] == 0x18 => {
            let status = if m.r[1] == 0x2_0026 { 0 } else { 1 };
            Ok(((out, status), m))
        }
        other => Err(format!("{other:?} after {out:?}")),
    }
}

/// Two valid programs this backend used to reject (found by IR-Csmith, PR #132), lowered and
/// run like the interpreter:
/// - a struct global initialized with `0` whose `bool` leaves sit in an array field and in a
///   nested struct: `0` makes every one of them false (spec/ir-v0.md section 2);
/// - a balanced `critical.enter` / `critical.exit` in an unreachable block (it used to get
///   depth 0 for every instruction, so the exit underflowed).
#[test]
fn bool_fields_from_zero_and_unreachable_critical_sections() {
    let src = "onuri.ir 0\nextern fn @output(u32) -> unit\nglobal @g: [i8; 9999] = 0\nentry\nfn @main() -> unit {\n^entry:\n    %p = global.addr @g\n    %a = field.addr %p, 1\n    %i = const u32 1\n    %f = elem.addr %a, %i\n    %b = load %f\n    %w = zext.u32 %b\n    call_extern @output(%w)\n    %n = field.addr %p, 2\n    %nb = field.addr %n, 0\n    %c = load %nb\n    %x = zext.u32 %c\n    call_extern @output(%x)\n    %u = field.addr %p, 0\n    %v = load %u\n    call_extern @output(%v)\n    ret\n^dead:\n    critical.enter\n    %k = const u32 7\n    call_extern @output(%k)\n    critical.exit\n    ret\n}\n";
    let mut m = parse(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let inner = Ty::Struct(
        "T".into(),
        vec![
            Ty::Bool,
            Ty::Int {
                signed: false,
                bits: 8,
            },
        ],
    );
    m.globals[0].ty = Ty::Struct(
        "S".into(),
        vec![
            Ty::Int {
                signed: false,
                bits: 32,
            },
            Ty::Array(Box::new(Ty::Bool), 2),
            inner,
        ],
    );
    let want = expected(&m, Some(&[]));
    assert_eq!(
        want,
        ("O 00000000\nO 00000000\nO 00000000\nret\n".into(), 0)
    );
    let img = lower(&m, &opts_for(Some(&[]))).unwrap_or_else(|e| panic!("{}", e.msg));
    assert_eq!(sim(&img.elf, false), Ok(want));
    // An unreachable block may also begin inside a section it never entered: it lowers.
    let dead_exit = "onuri.ir 0\nentry\nfn @main() -> unit {\n^entry:\n    ret\n^dead:\n    critical.exit\n    critical.enter\n    critical.exit\n    ret\n}\n";
    lower(&parse(dead_exit).unwrap(), &opts()).unwrap_or_else(|e| panic!("{}", e.msg));
}

/// Critical-section depths of unreachable blocks (review of #138): a dead block that enters
/// a section and branches into a live loop, a dead self-loop that enters one, and a dead block
/// that starts four exits deep. Each lowers, and the live code runs like the interpreter (the
/// dead code's depths must not leak into the live blocks' saved-PRIMASK slots).
#[test]
fn critical_depths_of_unreachable_blocks() {
    for (name, src, want) in [
        (
            "dead block into a live loop",
            "onuri.ir 0\nextern fn @output(u32) -> unit\nentry\nfn @main() -> unit {\n^entry:\n    %z = const u32 0\n    critical.enter\n    call_extern @output(%z)\n    critical.exit\n    br ^loop(%z)\n^loop(%i: u32):\n    %one = const u32 1\n    %j = add.wrap %i, %one\n    call_extern @output(%j)\n    %n = const u32 3\n    %c = lt %j, %n\n    cond_br %c, ^loop(%j), ^out\n^out:\n    ret\n^dead:\n    critical.enter\n    %k = const u32 9\n    br ^loop(%k)\n}\n",
            "O 00000000\nO 00000001\nO 00000002\nO 00000003\nret\n",
        ),
        (
            "dead self-loop",
            "onuri.ir 0\nextern fn @output(u32) -> unit\nentry\nfn @main() -> unit {\n^entry:\n    %z = const u32 5\n    critical.enter\n    call_extern @output(%z)\n    critical.exit\n    ret\n^dead:\n    critical.enter\n    br ^dead\n}\n",
            "O 00000005\nret\n",
        ),
        (
            "deep leading exits",
            "onuri.ir 0\nextern fn @output(u32) -> unit\nentry\nfn @main() -> unit {\n^entry:\n    %z = const u32 6\n    critical.enter\n    critical.enter\n    call_extern @output(%z)\n    critical.exit\n    critical.exit\n    ret\n^dead:\n    critical.exit\n    critical.exit\n    critical.exit\n    critical.exit\n    critical.enter\n    ret\n}\n",
            "O 00000006\nret\n",
        ),
    ] {
        let m = parse(src).unwrap_or_else(|d| panic!("{name}: {}", d.to_json()));
        let exp = expected(&m, Some(&[]));
        assert_eq!(exp, (want.to_string(), 0), "{name}");
        let img = lower(&m, &opts_for(Some(&[]))).unwrap_or_else(|e| panic!("{name}: {}", e.msg));
        assert_eq!(sim(&img.elf, false), Ok(exp), "{name}");
    }
}

/// RFC-0008: a package of several modules (interp/tests/modules/calc, with a `no_heap`
/// module) runs on the simulator like the interpreter, one image per input, and its
/// exported function keeps its symbol in the ELF symbol table.
#[test]
fn package_runs_on_the_simulator() {
    let dir = repo_root().join("interp/tests/modules/calc");
    let p = onuri_interp::front::modules::compile_dir(&dir, Candidate::A)
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
    let cases = cases_of(&std::fs::read_to_string(dir.join("main.onu")).unwrap());
    assert!(cases.len() >= 4);
    for c in &cases {
        let want = expected(&p.module, Some(c));
        assert_eq!(want.1, 0);
        let img = lower(&p.module, &opts_for(Some(c))).unwrap();
        assert_eq!(sim(&img.elf, false), Ok(want), "{c:?}");
        let syms = cg_thumb::elf::symbols(&img.elf);
        let at = img.symbol("@onuri_mix").unwrap();
        assert_eq!(syms, vec![("onuri_mix".to_string(), at | 1)]);
    }
}

#[test]
fn simulator_matches_the_interpreter() {
    let ps = programs();
    let mut failed = Vec::new();
    for (name, src) in &ps {
        let m = module(src);
        let want = expected(&m, input(src));
        let img = lower(&m, &opts_for(input(src))).unwrap();
        // IR div/rem trap on zero with or without CCR.DIV_0_TRP: the code checks.
        for div0 in [false, true] {
            let got = sim(&img.elf, div0);
            if got.as_ref() != Ok(&want) {
                eprintln!("FAIL {name} (div0_trap {div0}): want {want:?}, got {got:?}");
                failed.push(name.clone());
            }
        }
    }
    failed.dedup();
    eprintln!(
        "{}/{} programs pass on thumb-sim",
        ps.len() - failed.len(),
        ps.len()
    );
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// Runs `qemu-system-arm` on `elf` and returns (stdout, exit status), or None on timeout.
fn qemu(elf: &std::path::Path) -> Option<(String, i32)> {
    qemu_rx(elf, &[], Pace::fixed(0))
}

/// How the host paces UART input: it sends the next byte only when fewer
/// than `window` are unechoed (trace lines [`ECHO`]). With a nonzero `seed`,
/// each byte gets a random window in 1..=`window` and first waits a random
/// 0..`delay` (simulator steps, or microseconds on QEMU), so receive
/// interrupts land at varied points of the main loop. With `at`, the
/// simulator sends a byte only while thread mode is about to run that
/// address.
#[derive(Clone, Copy)]
struct Pace {
    window: usize,
    seed: u64,
    delay: u64,
    at: Option<u32>,
}

impl Pace {
    fn fixed(window: usize) -> Pace {
        Pace {
            window,
            seed: 0,
            delay: 1,
            at: None,
        }
    }
    fn random(window: usize, seed: u64, delay: u64) -> Pace {
        Pace {
            window,
            seed,
            delay,
            at: None,
        }
    }
    /// (window, delay) for the next byte.
    fn next(&mut self) -> (usize, u64) {
        if self.seed == 0 {
            return (self.window, 0);
        }
        // xorshift64
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        let w = 1 + (self.seed % self.window as u64) as usize;
        (w, (self.seed >> 32) % self.delay)
    }
}

/// Runs an image on QEMU with `rx` fed to UART0 through stdin, paced by
/// `pace`. QEMU's UART holds one byte and the chardev waits for it to be
/// read, so no byte is lost on the way in.
fn qemu_rx(elf: &std::path::Path, rx: &[u8], mut pace: Pace) -> Option<(String, i32)> {
    use std::io::{BufRead, BufReader, Write};
    let mut child = Command::new("qemu-system-arm")
        .args(["-M", "mps2-an385", "-display", "none", "-monitor", "none"])
        .args(["-serial", "stdio", "-semihosting", "-kernel"])
        .arg(elf)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("qemu-system-arm must be installed when ONURI_QEMU is set");
    let mut stdin = child.stdin.take().unwrap();
    let stdout = BufReader::new(child.stdout.take().unwrap());
    let (tx, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in stdout.split(b'\n') {
            if tx.send(l.unwrap()).is_err() {
                break;
            }
        }
    });
    let (mut sent, mut echoed) = (0, 0);
    let (mut window, mut delay) = pace.next();
    let mut feed = |echoed: usize, stdin: &mut std::process::ChildStdin| {
        while sent < rx.len() && sent - echoed < window {
            if delay > 0 {
                stdin.flush().unwrap();
                std::thread::sleep(Duration::from_micros(delay));
            }
            stdin.write_all(&rx[sent..=sent]).unwrap();
            sent += 1;
            (window, delay) = pace.next();
        }
        stdin.flush().unwrap();
    };
    feed(0, &mut stdin);
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut out = String::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match lines.recv_timeout(left) {
            Ok(l) => {
                let l = String::from_utf8_lossy(&l).replace('\r', "");
                if l.starts_with(ECHO) {
                    echoed += 1;
                    feed(echoed, &mut stdin);
                }
                out += &l;
                out.push('\n');
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                eprintln!("qemu timed out after {out:?}");
                return None;
            }
        }
    }
    drop(stdin);
    let st = child.wait().unwrap();
    Some((out, st.code().unwrap_or(-1)))
}

#[test]
fn functions_over_16_kib() {
    let m = parse(&big_ir()).unwrap();
    let img = lower(&m, &opts()).unwrap();
    let main = img.symbol("@main").unwrap();
    assert!(img.elf.len() as u32 - main > 16 * 1024, "{}", img.elf.len());
    assert_eq!(sim(&img.elf, false), Ok(expected(&m, None)));
}

/// A fault that is not a trap: a device read inside the MPU stack guard (MemManage), with
/// SP still in RAM. Without trace mode, so the read goes to the address as written. (It was
/// an LDREX at an odd address through `inttoptr` to a plain pointer, which this backend now
/// refuses, #207; the verifier proves every other atomic aligned.)
fn crash_image() -> Image {
    let m = parse(&main_ir(
        "u32",
        "  %a = const u64 0x10000000\n  %p = inttoptr %a, ptr<volatile u32, private>\n  %r = volatile.load %p\n  ret %r",
    ))
    .unwrap();
    let o = Options {
        trace: false,
        ..opts()
    };
    lower(&m, &o).unwrap()
}

#[test]
fn a_crash_is_not_a_trap_on_the_simulator() {
    assert_eq!(
        sim(&crash_image().elf, false),
        Ok(("crash\n".to_string(), 1))
    );
}

#[test]
fn qemu_matches_the_interpreter() {
    if std::env::var_os("ONURI_QEMU").is_none() {
        eprintln!("skipped: set ONURI_QEMU=1 to run the QEMU oracle (needs qemu-system-arm)");
        return;
    }
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("qemu-thumb");
    std::fs::create_dir_all(&dir).unwrap();
    let ps = programs();
    let write = |name: &str, img: Image| {
        let path = dir.join(format!("{name}.elf"));
        std::fs::write(&path, &img.elf).unwrap();
        path
    };
    let mut jobs: Vec<_> = ps
        .iter()
        .map(|(name, src)| {
            let m = module(src);
            let want = expected(&m, input(src));
            let img = lower(&m, &opts_for(input(src))).unwrap();
            (name.clone(), write(name, img), want)
        })
        .collect();
    // Stack overflows must hit the MPU guard and report, on QEMU too.
    for (name, m, input) in deep_programs() {
        let img = lower(&m, &opts_for(Some(&input))).unwrap();
        jobs.push((name.clone(), write(&name, img), stack_overflow()));
    }
    let img = lower(&down_program(), &opts()).unwrap();
    jobs.push(("down".into(), write("down", img), stack_overflow()));
    // One QEMU per core: the suite has over a thousand images.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failed = std::sync::Mutex::new(Vec::new());
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..cores {
            s.spawn(|| {
                while let Some((name, path, want)) =
                    jobs.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    match qemu(path) {
                        Some(got) if &got == want => {}
                        got => {
                            eprintln!("FAIL {name}: want {want:?}, got {got:?}");
                            failed.lock().unwrap().push(name.clone());
                        }
                    }
                }
            });
        }
    });
    let mut failed = failed.into_inner().unwrap();
    // The fault handler tells a crash from a trap.
    let path = dir.join("crash.elf");
    std::fs::write(&path, crash_image().elf).unwrap();
    let got = qemu(&path);
    if got != Some(("crash\n".to_string(), 1)) {
        eprintln!("FAIL crash: got {got:?}");
        failed.push("crash".into());
    }
    eprintln!(
        "{}/{} programs pass on QEMU",
        jobs.len() + 1 - failed.len(),
        jobs.len() + 1
    );
    assert!(failed.is_empty(), "failed: {failed:?}");
}

// ------------------------------------------------------------ L1 and L2 litmus

const L2: &str = include_str!("../../litmus/embedded/l2-ring.a.onu");
/// Trace line prefixes: L2 echoes a byte to the UART data register and reports `dropped`.
const ECHO: &str = "W 40011004 ";
const STAT: &str = "W 40020000 ";

/// What the spec fixes for an L2 run, whatever the interrupt timing: the
/// echoed bytes in order and the last `dropped` reported. The run must halt.
fn l2_result(trace: &str) -> (Vec<u8>, u32) {
    let hex = |l: &str, p: &str| u32::from_str_radix(&l[p.len()..], 16).unwrap();
    assert!(trace.ends_with("halt\n"), "{trace}");
    let echoed = trace
        .lines()
        .filter(|l| l.starts_with(ECHO))
        .map(|l| hex(l, ECHO) as u8)
        .collect();
    let dropped = trace
        .lines()
        .rev()
        .find(|l| l.starts_with(STAT))
        .map_or(0, |l| hex(l, STAT));
    (echoed, dropped)
}

fn l2_bytes(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 + i / 256) as u8).collect()
}

/// The interpreter's L2 run (see `EmbeddedHost::uart`), as an MMIO trace.
fn l2_interp(src: &str, rx: &[u8], every: u64, burst: usize, seed: u64) -> (Vec<u8>, u32) {
    let m = checked(compile_with(src, Candidate::A).unwrap());
    let mut vm = Machine::new(&m, EmbeddedHost::uart(rx.to_vec(), every, burst, seed)).unwrap();
    assert_eq!(vm.run_entry().unwrap(), Outcome::Halted);
    let mut trace: String = vm
        .host
        .mmio_log
        .iter()
        .filter(|e| e.write)
        .map(|e| format!("W {:08x} {:08x}\n", e.addr, e.value))
        .collect();
    trace += "halt\n";
    l2_result(&trace)
}

/// `m` after the capability checker (E1-E3, E8: shared state between a
/// handler and main is atomic or in `critical`), which `compile_with` and
/// `lower` do not run.
fn checked(m: Module) -> Module {
    onuri_interp::check::check(&m).unwrap_or_else(|d| panic!("{d:?}"));
    m
}

#[test]
fn l2_without_critical_fails_the_capability_check() {
    // Negative (E8): the handler writes a ring slot outside `critical`.
    let racy = L2.replace("critical { buf[h % 8] = b; }", "buf[h % 8] = b;");
    assert_ne!(racy, L2);
    let m = compile_with(&racy, Candidate::A).unwrap();
    let err = onuri_interp::check::check(&m).unwrap_err();
    assert!(format!("{err:?}").contains("critical"), "{err:?}");
}

/// L2 with main held in a busy loop after `uart_start`, interrupts on,
/// until the handler has taken `n` bytes (in the ring or dropped): a burst
/// of more than 8 overflows the ring whatever the I/O timing.
fn l2_held(n: usize) -> String {
    let start = "    uart_start(2);\n";
    assert!(L2.contains(start));
    L2.replace(
        start,
        &format!(
            "{start}    while (head.load() -% tail.load()) +% dropped.load() < {n}u32 {{ }}\n"
        ),
    )
}

fn l2_image(src: &str, rx_len: usize) -> Image {
    let m = checked(compile_with(src, Candidate::A).unwrap());
    let o = Options {
        uart_rx: rx_len as u32,
        ..opts()
    };
    lower(&m, &o).unwrap()
}

/// `thumb-sim` with UART0 and the interpreter's GPIO-like window (writes logged).
struct Board {
    uart: thumb_sim::CmsdkUart,
    gpio: Vec<(u32, u32)>,
}

impl thumb_sim::Mmio for Board {
    fn read(&mut self, addr: u32, size: u32) -> Option<u32> {
        if (0x4002_0000..0x4002_1000).contains(&addr) {
            return Some(0);
        }
        self.uart.read(addr, size)
    }
    fn write(&mut self, addr: u32, size: u32, value: u32) -> bool {
        if (0x4002_0000..0x4002_1000).contains(&addr) {
            self.gpio.push((addr, value));
            return true;
        }
        self.uart.write(addr, size, value)
    }
}

fn board(elf: &[u8]) -> thumb_sim::Machine<Board> {
    let uart = thumb_sim::CmsdkUart::uart0();
    let b = Board {
        uart,
        gpio: Vec::new(),
    };
    let mut m = thumb_sim::Machine::with_mmio(thumb_sim::Config::default(), b);
    m.load_elf(elf).unwrap();
    m
}

/// What a simulator L2 run gives besides its UART0 text.
struct SimRun {
    out: String,
    /// Receive interrupts: entries of the UART RX exception (IRQ 0).
    irqs: u64,
    /// Most steps from the UART RX exception's entry to the return of the
    /// program's handler (IRQ 2) it pends: instructions plus the two
    /// exception entries.
    handler_max: u64,
    /// Measurement windows that closed (one per receive interrupt if the
    /// handler's exception number is right).
    windows: u64,
    /// Thread-mode addresses where receive interrupts were taken.
    irq_pcs: std::collections::HashSet<u32>,
}

/// The run's worst-case handler time, if every receive interrupt was timed.
fn handler_time(run: &SimRun) -> Result<u64, String> {
    if run.windows != run.irqs || run.handler_max == 0 {
        return Err(format!(
            "{} of {} interrupts timed, max {}",
            run.windows, run.irqs, run.handler_max
        ));
    }
    Ok(run.handler_max)
}

/// Exception numbers of the UART RX runtime handler (IRQ 0) and of L2's
/// `on_rx` (`handler(interrupt(2))`).
const EXC_UART: u32 = 16;
const EXC_ON_RX: u32 = 18;

/// [`qemu_rx`] on the simulator: the host feeds `rx` paced by `pace`, and
/// pends IRQ 0 while the UART's receive line is high (level-sensitive, so
/// not while its handler runs). Returns the run if it halted.
fn sim_rx(m: thumb_sim::Machine<Board>, rx: &[u8], pace: Pace) -> Result<SimRun, String> {
    sim_rx_exc(m, rx, pace, EXC_ON_RX)
}

/// [`sim_rx`], timing handlers up to the return of exception `on_rx`.
fn sim_rx_exc(
    mut m: thumb_sim::Machine<Board>,
    rx: &[u8],
    mut pace: Pace,
    on_rx: u32,
) -> Result<SimRun, String> {
    use thumb_sim::Stop;
    let (mut sent, mut echoed, mut seen) = (0, 0, 0);
    let (mut window, delay) = pace.next();
    let mut ready_at = m.steps + delay;
    let mut run = SimRun {
        out: String::new(),
        irqs: 0,
        handler_max: 0,
        windows: 0,
        irq_pcs: Default::default(),
    };
    let mut span: Option<u64> = None;
    for _ in 0..200_000_000 {
        let out = &m.mmio.uart.out;
        if out.len() > seen {
            seen = out.len();
            if out[seen - 1] == b'\n' {
                let start = out[..seen - 1]
                    .iter()
                    .rposition(|&c| c == b'\n')
                    .map_or(0, |i| i + 1);
                echoed += out[start..].starts_with(ECHO.as_bytes()) as usize;
            }
        }
        let (pc, before) = (m.r[15], m.ipsr);
        if sent < rx.len()
            && sent - echoed < window
            && m.steps >= ready_at
            && pace.at.is_none_or(|a| a == pc && before == 0)
            && m.mmio.uart.receive(rx[sent])
        {
            sent += 1;
            let (w, delay) = pace.next();
            (window, ready_at) = (w, m.steps + delay);
        }
        if m.mmio.uart.rx_irq() && m.ipsr != EXC_UART {
            m.pend_irq(0);
        }
        let step = m.step();
        if before != EXC_UART && m.ipsr == EXC_UART {
            run.irqs += 1;
            if before == 0 {
                run.irq_pcs.insert(pc);
            }
            span = Some(0);
        }
        if let Some(n) = span.as_mut() {
            *n += 1;
            if before == on_rx && m.ipsr != on_rx {
                run.handler_max = run.handler_max.max(*n);
                run.windows += 1;
                span = None;
            }
        }
        match step {
            Ok(()) => {}
            Err(Stop::Breakpoint { imm: 0xAB, .. }) if m.r[0] == 0x18 => {
                run.out = String::from_utf8_lossy(&m.mmio.uart.out).into_owned();
                return Ok(run);
            }
            Err(stop) => return Err(format!("{stop:?} after {sent} bytes sent")),
        }
    }
    Err("step limit".into())
}

#[test]
fn l2_interpreter_reports_what_the_spec_fixes() {
    // No loss below capacity, whatever the interrupt timing.
    let rx = l2_bytes(300);
    for seed in [1, 4] {
        assert_eq!(l2_interp(L2, &rx, 40, 1, seed), (rx.clone(), 0));
    }
    // A burst of 20 into the ring of 8 with main stopped: the newest 12 are dropped.
    let rx = l2_bytes(20);
    let burst = (rx[..8].to_vec(), 12);
    assert_eq!(l2_interp(L2, &rx, 0, 20, 1), burst);
    // So does main held until all 20 came (an interrupt before each of its steps).
    assert_eq!(l2_interp(&l2_held(20), &rx, 1, 1, 1), burst);
}

/// The overflow policy, for runs whose interrupt timing is not fixed: what
/// main echoes is the input with some bytes left out, never reordered or
/// duplicated; the first 8 (a ring's worth) always get in; every byte is
/// either echoed or counted as dropped.
fn obeys_overflow_policy(rx: &[u8], (echoed, dropped): &(Vec<u8>, u32)) -> bool {
    let mut rest = rx.iter();
    echoed.iter().all(|b| rest.any(|x| x == b))
        && echoed.starts_with(&rx[..8])
        && echoed.len() + *dropped as usize == rx.len()
}

#[test]
fn overflow_policy_check_rejects_bad_runs() {
    let rx = l2_bytes(20);
    let good = (rx[..8].to_vec(), 12);
    assert!(obeys_overflow_policy(&rx, &good));
    let mut swapped = good.0.clone();
    swapped.swap(2, 3);
    assert!(!obeys_overflow_policy(&rx, &(swapped, 12)), "reordered");
    assert!(!obeys_overflow_policy(&rx, &(good.0.clone(), 11)), "lost");
    let dup = [&rx[..8], &rx[7..8]].concat();
    assert!(!obeys_overflow_policy(&rx, &(dup, 11)), "duplicated");
}

/// L2's input size for the stage 1+ criterion (domains/embedded/VALUES.md).
const L2_BYTES: usize = 10_000;
/// Bound on [`SimRun::handler_max`]: steps from the UART RX exception's
/// entry to the return of `on_rx`, on the traced image the tests run (its
/// volatile accesses go through the trace remap). Both handlers are
/// straight-line code apart from `on_rx`'s two paths, which the runs below
/// both take: every store takes 148 steps and every drop 116. The bound is
/// deliberately 2 above the measured 148, a regression guard rather than
/// headroom. The traced image's handler does more work than an untraced
/// one would, so the figure is conservative.
const HANDLER_BOUND: u64 = 150;

#[test]
fn l2_on_the_simulator_matches_the_interpreter() {
    // Fed one byte at a time, and up to 7 ahead: nothing is lost. (A byte is
    // echoed before main frees its slot, so 7 unechoed bytes can mean 8 in
    // the ring; a window of 8 can overflow it, as a later test shows.)
    for (n, window) in [(64, 1), (300, 7)] {
        let rx = l2_bytes(n);
        let img = l2_image(L2, n);
        let got = l2_result(
            &sim_rx(board(&img.elf), &rx, Pace::fixed(window))
                .unwrap()
                .out,
        );
        assert_eq!(got, l2_interp(L2, &rx, 40, 1, 9), "window {window}");
        assert_eq!(got, (rx, 0));
    }
    // All 20 at once: each byte arrives as soon as the previous one is read,
    // so the handler starves main like the interpreter's 20-interrupt burst.
    let rx = l2_bytes(20);
    let got = l2_result(
        &sim_rx(board(&l2_image(L2, 20).elf), &rx, Pace::fixed(20))
            .unwrap()
            .out,
    );
    assert_eq!(got, l2_interp(L2, &rx, 0, 20, 1));
    assert!(obeys_overflow_policy(&rx, &got));
}

#[test]
fn l2_10000_interrupts_on_the_simulator() {
    // Stage 1+: no lost or duplicated byte across 10,000 receive interrupts
    // at varied points, with the worst-case handler time measured.
    let rx = l2_bytes(L2_BYTES);
    let pace = Pace::random(7, 0x9E37_79B9, 300);
    let run = sim_rx(board(&l2_image(L2, L2_BYTES).elf), &rx, pace).unwrap();
    let got = l2_result(&run.out);
    assert_eq!(got, (rx.clone(), 0));
    assert_eq!(got, l2_interp(L2, &rx, 40, 1, 9));
    assert_eq!(run.irqs, L2_BYTES as u64);
    // The interrupts hit main all over its loop, not just in wfi.
    assert!(run.irq_pcs.len() >= 20, "{:?}", run.irq_pcs);
    // The drop path, deterministically: main held while a burst comes in.
    let rx = l2_bytes(20);
    let held = sim_rx(board(&l2_image(&l2_held(20), 20).elf), &rx, Pace::fixed(20)).unwrap();
    let got = l2_result(&held.out);
    assert_eq!(got, (rx[..8].to_vec(), 12));
    assert!(obeys_overflow_policy(&rx, &got));
    let max = handler_time(&run)
        .unwrap()
        .max(handler_time(&held).unwrap());
    eprintln!(
        "L2 on thumb-sim: {L2_BYTES} bytes, {} interrupts at {} distinct points; worst-case handler {max} steps (bound {HANDLER_BOUND}); overflow run {} echoed, {} dropped",
        run.irqs,
        run.irq_pcs.len(),
        got.0.len(),
        got.1
    );
    assert!(max <= HANDLER_BOUND, "{max}");
}

#[test]
fn handler_time_rejects_a_wrong_exception_number() {
    // Negative: timing up to the return of an exception that never runs
    // (IRQ 1 instead of on_rx's IRQ 2) closes no window, so no time.
    let rx = l2_bytes(16);
    let img = l2_image(L2, rx.len());
    let ok = sim_rx(board(&img.elf), &rx, Pace::fixed(1)).unwrap();
    assert!(handler_time(&ok).is_ok());
    let bad = sim_rx_exc(board(&img.elf), &rx, Pace::fixed(1), EXC_ON_RX - 1).unwrap();
    assert!(handler_time(&bad).is_err());
}

#[test]
fn l2_window_of_8_can_overflow_the_ring() {
    // Negative: the host may run 8 ahead only if main frees a slot before it
    // echoes. It does not, so byte 8 finds the ring full and is dropped.
    let rx = l2_bytes(300);
    let got = l2_result(
        &sim_rx(board(&l2_image(L2, 300).elf), &rx, Pace::fixed(8))
            .unwrap()
            .out,
    );
    assert_ne!(got, (rx.clone(), 0));
    assert!(obeys_overflow_policy(&rx, &got), "{got:?}");
}

#[test]
fn l2_waits_for_bytes_the_host_never_sends() {
    // The image expects 5 bytes and gets 4: it sleeps with nothing to wake it.
    let rx = l2_bytes(4);
    let err = sim_rx(board(&l2_image(L2, 5).elf), &rx, Pace::fixed(1))
        .err()
        .unwrap();
    assert!(err.starts_with("Asleep"), "{err}");
    // And with no bytes expected, the first wfi halts with nothing echoed.
    let out = sim_rx(board(&l2_image(L2, 0).elf), &[], Pace::fixed(1))
        .unwrap()
        .out;
    assert_eq!(l2_result(&out), (vec![], 0));
}

/// Address of the first halfword `hw` at or after `from` (the image's code is
/// small: a scan of 4 KiB is enough).
fn find_hw(m: &mut thumb_sim::Machine<Board>, from: u32, hw: u16) -> u32 {
    (from..from + 4096)
        .step_by(2)
        .find(|&a| (m.read_u32(a & !3).unwrap() >> (8 * (a & 2))) as u16 == hw)
        .unwrap()
}

#[test]
fn l2_wfi_masks_the_check_before_sleeping() {
    // Each byte arrives just as main reaches the WFI instruction in `@wfi`,
    // after its "byte since the last wfi?" check. CPSID holds the interrupt
    // off; WFI wakes on it and the byte is handled.
    const CPSID: u16 = 0xB672;
    const WFI: u16 = 0xBF30;
    const NOP: u16 = 0xBF00;
    let rx = l2_bytes(16);
    let img = l2_image(L2, rx.len());
    let run = |nop_cpsid: bool| {
        let mut m = board(&img.elf);
        let routine = img.symbol("wfi").unwrap();
        let cpsid = find_hw(&mut m, routine, CPSID);
        let wfi = find_hw(&mut m, cpsid, WFI);
        if nop_cpsid {
            m.write_bytes(cpsid, &NOP.to_le_bytes()).unwrap();
        }
        let pace = Pace {
            at: Some(wfi),
            ..Pace::fixed(1)
        };
        sim_rx(m, &rx, pace)
    };
    let got = l2_result(&run(false).unwrap().out);
    assert_eq!(got, (rx.clone(), 0));
    // Negative: without CPSID the handler runs between the check and WFI,
    // and WFI then sleeps on a byte main never sees (a lost wakeup).
    let err = run(true).err().unwrap();
    assert!(err.starts_with("Asleep"), "{err}");
}

#[test]
fn l2_on_qemu_matches_the_interpreter() {
    if std::env::var_os("ONURI_QEMU").is_none() {
        eprintln!("skipped: set ONURI_QEMU=1 to run L2 on QEMU (needs qemu-system-arm)");
        return;
    }
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("qemu-thumb");
    std::fs::create_dir_all(&dir).unwrap();
    let run = |src: &str, name: &str, n: usize, pace: Pace| {
        let rx = l2_bytes(n);
        let path = dir.join(format!("l2-{name}-{n}.elf"));
        std::fs::write(&path, l2_image(src, n).elf).unwrap();
        let t = Instant::now();
        let (out, status) = qemu_rx(&path, &rx, pace).expect("QEMU run");
        assert_eq!(status, 0, "{out}");
        eprintln!("L2 {name} on QEMU: {n} bytes in {:.1?}", t.elapsed());
        (rx, l2_result(&out))
    };
    let (rx, got) = run(L2, "lockstep", 64, Pace::fixed(1));
    assert_eq!(got, (rx, 0));
    // 10,000 bytes, each up to 7 ahead of the echoes after a random 0-200 us
    // wait, so the interrupts land at varied points of main's loop.
    let (rx, got) = run(L2, "random", L2_BYTES, Pace::random(7, 0x9E37_79B9, 200));
    assert_eq!(got, l2_interp(L2, &rx, 40, 1, 9));
    assert_eq!(got, (rx, 0));
    // Overflow: main held until the handler has taken all 20 bytes, so the
    // ring overflows whatever QEMU's I/O timing.
    let (rx, got) = run(&l2_held(20), "held", 20, Pace::fixed(20));
    assert_eq!(got, (rx[..8].to_vec(), 12));
    assert!(got.1 > 0 && obeys_overflow_policy(&rx, &got), "{got:?}");
    eprintln!(
        "L2 passes on QEMU ({L2_BYTES} bytes; overflow run: {} echoed, {} dropped)",
        got.0.len(),
        got.1
    );
}
/// Bytes the ELF loads (PT_LOAD file sizes): the image's flash footprint.
fn loadable_bytes(elf: &[u8]) -> u32 {
    let (phoff, phnum) = (
        u32_at(elf, 28) as usize,
        u16::from_le_bytes([elf[44], elf[45]]),
    );
    (0..phnum as usize)
        .map(|i| phoff + 32 * i)
        .filter(|&p| u32_at(elf, p) == 1)
        .map(|p| u32_at(elf, p + 16))
        .sum()
}

fn l1_modules() -> [(&'static str, Module); 2] {
    [
        ("l1-blink.oir", checked(module(&Src::Ir(L1.into())))),
        (
            "l1-blink.onu",
            checked(module(&Src::Onu(include_str!(
                "../../litmus/embedded/l1-blink.onu"
            )))),
        ),
    ]
}

const L1: &str = include_str!("../../litmus/embedded/l1-blink.oir");

/// L1 options for the simulator: 4 ticks, a fast clock, no trace.
fn l1_opts() -> Options {
    Options {
        max_ticks: 4,
        cycles_per_ms: 1,
        ..Options::default()
    }
}

#[test]
fn l1_image_is_at_most_4_kib() {
    // VALUES.md asks for Cortex-M0+ or RV32; stage 1's target is Cortex-M3
    // (mps2-an385, docs/adr/0004), so this is the M3 image.
    for (name, m) in l1_modules() {
        let n = loadable_bytes(&lower(&m, &Options::default()).unwrap().elf);
        eprintln!("{name}: {n} loadable bytes");
        assert!(n <= 4096, "{name}: {n} bytes");
    }
    // The measure sees a big image.
    let big = lower(&parse(&big_ir()).unwrap(), &opts()).unwrap();
    assert!(loadable_bytes(&big.elf) > 16 * 1024);
}

/// RAM an image uses in a simulator run to halt: its static RAM plus the
/// stack's high-water mark (lowest SP, exception frames included).
fn ram_use(img: &Image) -> (u32, u32) {
    let mut m = board(&img.elf);
    let mut low = m.r[13];
    for _ in 0..1_000_000 {
        match m.step() {
            Ok(()) => low = low.min(m.r[13]),
            Err(thumb_sim::Stop::Breakpoint { imm: 0xAB, .. }) => {
                return (img.ram_bytes, cg_thumb::elf::INITIAL_SP - low);
            }
            Err(e) => panic!("{e:?}"),
        }
    }
    panic!("step limit")
}

#[test]
fn l1_ram_is_at_most_1_kib() {
    for (name, m) in l1_modules() {
        let (stat, stack) = ram_use(&lower(&m, &l1_opts()).unwrap());
        eprintln!(
            "{name}: {} bytes RAM ({stat} static, {stack} stack)",
            stat + stack
        );
        assert!(stat + stack <= 1024, "{name}");
    }
    // Negative: the measure sees globals and the stack.
    let tail = &main_ir("unit", "  %p = global.addr @g\n  ret")[11..];
    let globals = format!("onuri.ir 0\nglobal @g: [u32; 300] = 0\n{tail}");
    let (stat, _) = ram_use(&lower(&parse(&globals).unwrap(), &opts()).unwrap());
    assert!(stat > 1024, "{stat}");
    let stack = main_ir("unit", "  %p = stack.alloc [u32; 300]\n  ret");
    let (_, stack) = ram_use(&lower(&parse(&stack).unwrap(), &opts()).unwrap());
    assert!(stack > 1024, "{stack}");
}

/// Runs an L1-like IR program on the simulator and counts, for each
/// main-loop iteration, the thread-mode instructions between `@wfi`
/// returning and the next call to it, and the LED values written. Fails if
/// one of those instructions lies outside `@main` (a runtime routine or
/// another function).
fn l1_loop_steps(src: &str, o: &Options) -> Result<(Vec<u64>, Vec<u32>), String> {
    let m = checked(parse(src).unwrap());
    let img = lower(&m, o).unwrap();
    let main = img.symbol("@main").unwrap();
    let wfi = img.symbol("wfi").unwrap();
    let end = img.ends.iter().find(|e| e.0 == "@main").unwrap().1;
    assert!(main < end && end <= loadable_bytes(&img.elf));
    let mut sim = board(&img.elf);
    let (mut iters, mut in_wfi) = (Vec::new(), false);
    for _ in 0..1_000_000 {
        let pc = sim.r[15];
        if sim.ipsr == 0 {
            if pc == wfi {
                in_wfi = true;
                iters.push(0);
            } else if (main..end).contains(&pc) {
                in_wfi = false;
            } else if !in_wfi && !iters.is_empty() {
                return Err(format!("main loop runs {pc:#x}, outside @main"));
            }
            if !in_wfi && let Some(n) = iters.last_mut() {
                *n += 1;
            }
        }
        if let Err(stop) = sim.step() {
            assert!(matches!(
                stop,
                thumb_sim::Stop::Breakpoint { imm: 0xAB, .. }
            ));
            // The first entry counts startup; the last ends in halt.
            let leds = sim.mmio.gpio.iter().map(|w| w.1).collect();
            return Ok((iters[1..iters.len() - 1].to_vec(), leds));
        }
    }
    Err("step limit".into())
}

#[test]
fn l1_main_loop_has_no_runtime_steps() {
    // E5/A6: the loop is the IR's wfi call, flag load, zero-extend and LED
    // store, and its branch back: nothing the runtime adds. The naive
    // code generator spends at most 4 instructions per IR instruction (6 in
    // the loop, counting the call and the branch).
    let o = l1_opts();
    let (iters, leds) = l1_loop_steps(L1, &o).unwrap();
    eprintln!("L1 main loop: {iters:?} instructions per iteration");
    assert_eq!(iters.len(), 3);
    assert!(iters.iter().all(|&n| n == iters[0] && n <= 24), "{iters:?}");
    assert_eq!(leds, [1, 0, 1, 0]);
    // Trace mode adds a runtime routine to every store: the check sees it.
    let traced = Options {
        trace: true,
        ..o.clone()
    };
    let err = l1_loop_steps(L1, &traced).unwrap_err();
    assert!(err.contains("outside @main"), "{err}");
    // So does a call to a function placed after @main.
    let call = "    call_extern @wfi()\n";
    let after = L1.replace(call, &format!("{call}    call @pad()\n"))
        + "\ncap(no_heap)\nfn @pad() -> unit {\n^entry:\n    ret\n}\n";
    let err = l1_loop_steps(&after, &o).unwrap_err();
    assert!(err.contains("outside @main"), "{err}");
}

/// A task pool is a global array of structs initialized from `0`; a `bool` field in it starts
/// false on every backend (RFC-0003 task state).
#[test]
fn struct_global_with_a_bool_field_lowers() {
    let src = "
fn never(w: Waker) -> Option<u32> { return None; }
#[tasks(2)] async fn t(k: u32) {
    var seen = false;
    let x = await never();
    seen = true;
}
#[entry] fn main() {
    t::start(0, 1);
    let p = t::poll(0, Waker { slot: 0, gen: 1 });
    t::cancel(0);
}";
    let m = compile_with(src, Candidate::A).unwrap();
    let g = m.globals.iter().find(|g| g.name == "@t.tasks").unwrap();
    assert!(format!("{:?}", g.ty).contains("Bool"), "{:?}", g.ty);
    lower(&m, &opts()).unwrap();
    let mut vm = Machine::new(&m, EmbeddedHost::new(1)).unwrap();
    vm.run_entry().unwrap();
}

/// RAM above the stack (runtime state, globals, input words, GPIO shadow) as words.
fn data_ram<M: thumb_sim::Mmio>(m: &mut thumb_sim::Machine<M>) -> Vec<u32> {
    use cg_thumb::lower::{DATA_BASE, RAM_BASE};
    (DATA_BASE..RAM_BASE + 0x1_0000)
        .step_by(4)
        .map(|a| m.read_u32(a).unwrap())
        .collect()
}

/// Runs `img` on the simulator expecting a stack overflow: the run ends in
/// the fault handler's report, SP is below RAM (the guard faulted), and RAM
/// above the stack is as it was when `@main` started.
fn assert_overflows(name: &str, img: &Image) {
    let mut start =
        thumb_sim::Machine::with_mmio(thumb_sim::Config::default(), thumb_sim::CmsdkUart::uart0());
    start.load_elf(&img.elf).unwrap();
    let main = img.symbol("@main").unwrap();
    while start.r[15] != main {
        start.step().unwrap();
    }
    let before = data_ram(&mut start);
    // It is the MPU guard that stops the stack, not the simulator's bus
    // fault (on QEMU, mps2-an385's "RESERVED" range below RAM ignores writes).
    let guard = start.run(50_000_000);
    let below = cg_thumb::lower::RAM_BASE - cg_thumb::lower::STACK_BYTES;
    assert!(
        matches!(guard, thumb_sim::Stop::Fault { fault: thumb_sim::Fault::MemManage { addr }, .. }
            if (below..cg_thumb::lower::RAM_BASE).contains(&addr)),
        "{name}: {guard:?}"
    );
    for div0 in [false, true] {
        let (got, mut m) = sim_machine(&img.elf, div0).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(got, stack_overflow(), "{name}");
        assert_eq!(m.ipsr, 3, "{name}: ends in HardFault");
        assert!(
            m.r[13] < cg_thumb::lower::RAM_BASE,
            "{name}: SP {:#x}",
            m.r[13]
        );
        assert!(
            data_ram(&mut m) == before,
            "{name}: RAM above the stack changed"
        );
    }
}

/// The inputs in [`DEEP_INPUTS`] overflow the stack: a deterministic report,
/// nothing above the stack overwritten.
#[test]
fn deep_inputs_overflow_the_stack() {
    for (name, m, input) in deep_programs() {
        assert_overflows(&name, &lower(&m, &opts_for(Some(&input))).unwrap());
    }
}

/// Unbounded recursion next to globals (not `no_heap`, so the capability
/// checker's stack bound does not apply): the guard catches it before the
/// globals change, with and without trace mode. (Overflow while stacking
/// an exception frame is covered by thumb-sim's own tests.)
#[test]
fn recursion_cannot_reach_the_globals() {
    let m = down_program();
    assert_overflows("down", &lower(&m, &opts()).unwrap());
    assert_overflows("down (no trace)", &lower(&m, &Options::default()).unwrap());
}

/// The shared files left out are exactly the ones cg-thumb rejects, for the
/// reason given: a file that starts to lower must join the oracle.
#[test]
fn shared_skips_are_rejected() {
    let files = shared_files();
    for (name, _) in SHARED_SKIP {
        assert!(
            files.iter().any(|(n, ..)| n == name),
            "{name} is not a shared program"
        );
    }
    for (name, m, _) in &files {
        let skip = SHARED_SKIP.iter().find(|(n, _)| n == name);
        match (lower(m, &opts()), skip) {
            (Ok(_), None) => {}
            (Err(d), Some((_, why))) => assert!(d.msg.contains(why), "{name}: {}", d.msg),
            (Ok(_), Some(_)) => panic!("{name} lowers now: remove it from SHARED_SKIP"),
            (Err(d), None) => panic!("{name}: {}", d.msg),
        }
    }
}

/// `ir::prune` (RFC-0012 §4.9) runs before lowering: a function, global, `rodata` or extern
/// no root reaches is not in the image, and the image is byte-identical to the one built
/// without it.
#[test]
fn unreached_items_are_not_in_the_image() {
    let used = "onuri.ir 0\nglobal @g: u32 = 5\n\
        entry\nfn @main() -> u32 {\n^entry:\n  %p = global.addr @g\n  %v = load %p\n  ret %v\n}\n";
    let unused = "extern fn @input(u32) -> u32\nglobal @big: [u32; 300] = 7\n\
        rodata @s: [u8; 3] = b\"abc\"\n\
        fn @dead() -> u32 {\n^entry:\n  %p = global.addr @big\n  %q = global.addr @s\n\
          %i = const u32 0\n  %v = call_extern @input(%i)\n  ret %v\n}\n";
    let with = checked(parse(&format!("{used}{unused}")).unwrap());
    let without = checked(parse(used).unwrap());
    let (a, b) = (
        lower(&with, &opts()).unwrap(),
        lower(&without, &opts()).unwrap(),
    );
    assert_eq!(a.elf, b.elf);
    assert_eq!(a.ram_bytes, b.ram_bytes);
    assert!(a.symbol("@dead").is_none());
    assert!(a.symbol("@s").is_none());
    assert!(a.symbol("@main").is_some());
    // The interpreter gives the same result on both (the oracle).
    assert_eq!(expected(&with, None), expected(&without, None));
}

#[path = "../../cg-a64/tests/fnptr_src_corpus/mod.rs"]
mod fnptr_src_corpus;

/// RFC-0011 section 8 core step 7: the source programs that use function pointers and
/// `#[layout(c)]` structs (core steps 1-2) are `unsupported_target` here, never miscompiled.
#[test]
fn function_pointer_programs_from_source_are_unsupported_target() {
    for (name, src, _, _) in fnptr_src_corpus::programs() {
        let m = onuri_interp::front::compile_with(src, onuri_interp::front::Candidate::A)
            .unwrap_or_else(|d| panic!("{name}: {}", d.to_json()));
        let Err(e) = lower(&m, &opts()) else {
            panic!("{name}: lowered, but must fail");
        };
        assert_eq!(e.kind, "unsupported_target", "{name}: {}", e.to_json());
    }
}

/// #168: a function and an extern of the same name. The Thumb backend has no `Map` seed
/// (`@rand_seed` is unsupported here), so the clash is made with `@output`: `call` takes the
/// function's type (`u64`, stored to a `u64` slot) and `call_extern` the extern's, as on the
/// interpreter.
#[test]
fn a_function_and_an_extern_may_share_a_name() {
    let src = "onuri.ir 0
extern fn @output(u32) -> unit
fn @output(%x: u32) -> u64 {
^entry:
    %w = zext.u64 %x
    %one = const u64 1
    %r = add.wrap %w, %one
    ret %r
}
entry
fn @main() -> unit {
^entry:
    %p = stack.alloc u64
    %six = const u32 6
    %l = call @output(%six)
    store %p, %l
    %t = load %p
    %v = trunc.u32 %t
    call_extern @output(%v)
    ret
}
";
    let m = parse(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let want = expected(&m, Some(&[]));
    assert_eq!(want, ("O 00000007\nret\n".into(), 0));
    let img = lower(&m, &opts_for(Some(&[]))).unwrap_or_else(|e| panic!("{}", e.msg));
    assert_eq!(sim(&img.elf, false), Ok(want));
}
