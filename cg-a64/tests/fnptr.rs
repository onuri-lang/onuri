//! Function pointers on AArch64 (RFC-0011 section 8, Android step 1): `func.addr` (`ADR`),
//! `call_indirect` (`BLR` with AAPCS64), `fnptr.null`/`fnptr.is_null`, and the boundary
//! checks of every entry foreign code may call and of every result a foreign pointer or C
//! function returns (sections 4.1, 4.11 N2b).
//!
//! - **Oracle.** Each program runs on the reference interpreter and as a static executable on
//!   `a64-sim`; output and end (and the trap kind) must agree. `oracle.rs` runs the same
//!   programs under `qemu-aarch64` (`ONURI_QEMU_AARCH64=1`, the CI `a64-native` job) and
//!   natively on an arm64 host (`fnptr_corpus`).
//! - **Foreign side.** An export or an address-taken function is entered directly on
//!   `a64-sim`, as C would enter it, with junk in its argument registers; and a pointer the
//!   program calls points at a hand-written stub that returns junk, as foreign code may.
#![allow(clippy::needless_range_loop)]

#[path = "../../cg-x64/tests/corpus/mod.rs"]
mod corpus;

use a64_sim::mem::{PROT_EXEC, PROT_READ};
use a64_sim::{Config, Machine, Signal, Stop};
use cg_a64::lower::{lower, trap_kind};
use corpus::{End, interp};
use fnptr_corpus::programs;
use onuri_interp::ir::{FnSig, Module, Op, Ty};

mod fnptr_corpus;

fn parse(src: &str) -> Module {
    onuri_interp::parse::parse(src).unwrap_or_else(|d| panic!("{}\n{src}", d.to_json()))
}

/// How a run ended: output, end and, for a trap, its kind when known.
type Run = (Vec<u32>, End, Option<&'static str>);

fn trap_at(m: &Machine, pc: u64) -> &'static str {
    let mut w = [0u8; 4];
    m.mem.read(pc, &mut w, PROT_EXEC).unwrap();
    trap_kind(u32::from_le_bytes(w))
        .unwrap_or_else(|| panic!("SIGILL at {pc:#x} is not a trap stub"))
}

fn lines(out: &[u8]) -> Vec<u32> {
    String::from_utf8_lossy(out)
        .lines()
        .map(|l| l.parse().unwrap())
        .collect()
}

fn sim(elf: &[u8]) -> Run {
    let mut m = Machine::spawn(Config::default(), elf, &[b"prog"], &[]).unwrap();
    let stop = m.run(1_000_000_000);
    let (end, kind) = match stop {
        Stop::Exit(0) => (End::Ok, None),
        Stop::Exit(2) => (End::Error, None),
        Stop::Signal {
            sig: Signal::Ill,
            pc,
            ..
        } => (End::Trap, Some(trap_at(&m, pc))),
        s => panic!("{s}"),
    };
    (lines(&m.stdout), end, kind)
}

fn interp_run(m: &Module) -> Run {
    let (out, end, kind) = interp(m, &[]);
    let trapped = end == End::Trap;
    (out, end, trapped.then_some(kind))
}

/// Every program agrees with the interpreter on `a64-sim`.
#[test]
fn sim_agrees_with_the_interpreter() {
    for (name, src) in programs() {
        let m = parse(&src);
        let want = interp_run(&m);
        let elf = lower(&m).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(sim(&elf), want, "{name}");
    }
}

/// The expected outputs, so the oracle is not only self-consistent.
#[test]
fn programs_compute_the_right_values() {
    let want: &[(&str, &[u32], End)] = &[
        ("basic", &[6, 81, 6, 1296, 1, 0], End::Ok),
        ("recursion", &[3628800, 995, 14464, 1], End::Ok),
        ("select", &[3, 6, 36, 37, 74, 5476], End::Ok),
        ("trap_in_callee", &[49], End::Trap),
        ("floats", &[46], End::Ok),
    ];
    let progs = programs();
    for (name, out, end) in want {
        let src = &progs.iter().find(|p| p.0 == *name).unwrap().1;
        let (o, e, _) = interp(&parse(src), &[]);
        assert_eq!((&o[..], &e), (*out, end), "{name}");
    }
    let (_, e, kind) = interp(&parse(&programs().last().unwrap().1), &[]);
    assert_eq!((e, kind), (End::Ok, ""));
}

// ---------------------------------------------------------------- the foreign side

/// Where the test puts its return trap (`BRK #0x77`) and its stubs.
const RET_AT: u64 = 0x7000_0000;
const STUB_AT: u64 = 0x7100_0000;

/// `movz`/`movk` words that set X`rd` to `v`.
fn mov64(rd: u32, v: u64) -> Vec<u32> {
    (0..4)
        .map(|hw| {
            let imm = ((v >> (16 * hw)) & 0xFFFF) as u32;
            let base = if hw == 0 { 0xD280_0000 } else { 0xF280_0000 };
            base | (hw << 21) | (imm << 5) | rd
        })
        .collect()
}

/// A stub that returns `x0` and leaves junk in X1..X17, as foreign code may.
fn stub(x0: u64) -> Vec<u32> {
    let mut w = Vec::new();
    for r in 1..=17 {
        w.extend(mov64(r, 0xBAD0_0000_0000_0000 | r as u64));
    }
    w.extend(mov64(0, x0));
    w.push(0xD65F_03C0); // ret
    w
}

const MODULE: &str = "onuri.ir 0
export(\"call_bool\")
fn @call_bool(%f: fnptr<() -> bool>) -> u32 {
^entry:
    %b = call_indirect %f()
    %r = zext.u32 %b
    ret %r
}
export(\"call_u8\")
fn @call_u8(%f: fnptr<() -> u8>) -> u64 {
^entry:
    %b = call_indirect %f()
    %r = zext.u64 %b
    ret %r
}
export(\"call_i16\")
fn @call_i16(%f: fnptr<() -> i16>) -> i64 {
^entry:
    %b = call_indirect %f()
    %r = sext.i64 %b
    ret %r
}
export(\"call_ptr\")
fn @call_ptr(%f: fnptr<() -> ptr<u8, private>>) -> u32 {
^entry:
    %p = call_indirect %f()
    %one = const u32 1
    ret %one
}
export(\"take_bool\")
fn @take_bool(%b: bool) -> u32 {
^entry:
    %r = zext.u32 %b
    ret %r
}
export(\"take_ptr\")
fn @take_ptr(%p: ptr<u8, private>) -> u32 {
^entry:
    %one = const u32 1
    ret %one
}
fn @inner(%b: bool, %x: u8) -> u32 {
^entry:
    %r = zext.u32 %b
    %y = zext.u32 %x
    %s = add.trap %r, %y
    ret %s
}
export(\"get_inner\")
fn @get_inner() -> fnptr<(bool, u8) -> u32> {
^entry:
    %p = func.addr @inner
    ret %p
}
entry
fn @main() -> unit {
^entry:
    ret
}
";

/// A machine with `MODULE` loaded, the return trap and a stub returning `x0` mapped.
fn machine(x0: u64) -> (Machine, Vec<u8>) {
    let elf = lower(&parse(MODULE)).unwrap();
    let mut m = Machine::spawn(Config::default(), &elf, &[b"prog"], &[]).unwrap();
    assert!(m.mem.map(RET_AT, 4096, PROT_READ | PROT_EXEC));
    m.mem
        .write(RET_AT, &0xD420_0EE0u32.to_le_bytes(), true) // BRK #0x77
        .unwrap();
    assert!(m.mem.map(STUB_AT, 4096, PROT_READ | PROT_EXEC));
    let code: Vec<u8> = stub(x0).iter().flat_map(|w| w.to_le_bytes()).collect();
    m.mem.write(STUB_AT, &code, true).unwrap();
    for r in 19..=29 {
        m.x[r] = 0x5EED_0000_0000_0000 | r as u64;
    }
    m.sp -= 64;
    (m, elf)
}

/// How a foreign call ended: the value in X0, or the trap kind.
fn enter(
    m: &mut Machine,
    elf: &[u8],
    at: Option<u64>,
    sym: &str,
    args: &[u64],
) -> Result<u64, &'static str> {
    let at = at.unwrap_or_else(|| {
        cg_a64::elf::symbols(elf)
            .into_iter()
            .find(|(n, _)| n == sym)
            .unwrap_or_else(|| panic!("no symbol {sym}"))
            .1
    });
    m.pc = at;
    m.x[30] = RET_AT;
    for (k, a) in args.iter().enumerate() {
        m.x[k] = *a;
    }
    let sp = m.sp;
    match m.run(1_000_000) {
        Stop::Breakpoint {
            pc: RET_AT,
            imm: 0x77,
        } => {
            for r in 19..=29 {
                assert_eq!(m.x[r], 0x5EED_0000_0000_0000 | r as u64, "x{r}");
            }
            assert_eq!(m.sp, sp, "sp");
            Ok(m.x[0])
        }
        Stop::Signal {
            sig: Signal::Ill,
            pc,
            ..
        } => Err(trap_at(m, pc)),
        s => panic!("{sym}: {s}"),
    }
}

/// N2b: a foreign pointer's `bool` result must be 0 or 1 (only its low byte is defined), and
/// the caller-saved registers it clobbers hold nothing the caller needs.
#[test]
fn bool_result_of_a_foreign_pointer() {
    for (x0, want) in [
        (1, Ok(1)),
        (0, Ok(0)),
        (0xFFFF_FF00, Ok(0)),
        (0xDEAD_0001, Ok(1)),
        (2, Err("boundary_bool")),
        (0xFF, Err("boundary_bool")),
    ] {
        let (mut m, elf) = machine(x0);
        assert_eq!(
            enter(&mut m, &elf, None, "call_bool", &[STUB_AT]),
            want,
            "x0 = {x0:#x}"
        );
    }
}

/// N2b: a narrow integer result from foreign code is extended by its type, whatever the bits
/// above its width.
#[test]
fn narrow_results_of_a_foreign_pointer_are_extended() {
    let (mut m, elf) = machine(0xDEAD_BEEF_1234_56F0);
    assert_eq!(enter(&mut m, &elf, None, "call_u8", &[STUB_AT]), Ok(0xF0));
    let (mut m, elf) = machine(0x7777_7777_7777_8001);
    assert_eq!(
        enter(&mut m, &elf, None, "call_i16", &[STUB_AT]),
        Ok(-32767i64 as u64)
    );
}

/// minor 2 of pass 6: a null `ptr` result traps `boundary_null`.
#[test]
fn null_pointer_result_of_a_foreign_pointer() {
    let (mut m, elf) = machine(0);
    assert_eq!(
        enter(&mut m, &elf, None, "call_ptr", &[STUB_AT]),
        Err("boundary_null")
    );
    let (mut m, elf) = machine(0x1234_5678);
    assert_eq!(enter(&mut m, &elf, None, "call_ptr", &[STUB_AT]), Ok(1));
}

/// Section 4.1: entry arguments from foreign code are checked like results.
#[test]
fn export_arguments_are_checked() {
    let (mut m, elf) = machine(0);
    assert_eq!(enter(&mut m, &elf, None, "take_bool", &[1]), Ok(1));
    assert_eq!(
        enter(&mut m, &elf, None, "take_bool", &[0xABCD_EF00]),
        Ok(0)
    );
    assert_eq!(
        enter(&mut m, &elf, None, "take_bool", &[2]),
        Err("boundary_bool")
    );
    let (mut m, elf) = machine(0);
    assert_eq!(enter(&mut m, &elf, None, "take_ptr", &[0x1000]), Ok(1));
    assert_eq!(
        enter(&mut m, &elf, None, "take_ptr", &[0]),
        Err("boundary_null")
    );
}

/// An address-taken function is a foreign entry too (section 4.11, partial items): C calls
/// the pointer the program handed it with AAPCS64 and junk in its argument registers.
#[test]
fn an_address_taken_function_is_entered_by_foreign_code() {
    let (mut m, elf) = machine(0);
    let p = enter(&mut m, &elf, None, "get_inner", &[]).unwrap();
    assert_ne!(p, 0);
    assert_eq!(
        enter(&mut m, &elf, Some(p), "inner", &[0xFFFF_FF01, 0x1234_5602]),
        Ok(3)
    );
    assert_eq!(
        enter(&mut m, &elf, Some(p), "inner", &[3, 0]),
        Err("boundary_bool")
    );
}

/// Calls between IR functions pay nothing: a function no foreign code can enter has no
/// boundary check, and neither has a direct `call`.
#[test]
fn internal_functions_have_no_boundary_check() {
    let src = "onuri.ir 0
fn @g(%b: bool, %p: ptr<u8, private>) -> bool {
^entry:
    ret %b
}
entry
fn @main() -> unit {
^entry:
    %p = stack.alloc u8
    %t = const bool true
    %r = call @g(%t, %p)
    ret
}
";
    let internal = lower(&parse(src)).unwrap();
    let exported = lower(&parse(&src.replace("fn @g(", "export(\"g\")\nfn @g("))).unwrap();
    let udf = |elf: &[u8], k: u16| {
        elf.chunks(4)
            .filter(|w| w.len() == 4 && u32::from_le_bytes([w[0], w[1], w[2], w[3]]) == k as u32)
            .count()
    };
    use cg_a64::lower::trap::{BOUNDARY_BOOL, BOUNDARY_NULL};
    assert_eq!(
        udf(&internal, BOUNDARY_BOOL) + udf(&internal, BOUNDARY_NULL),
        0
    );
    assert!(udf(&exported, BOUNDARY_BOOL) > 0 && udf(&exported, BOUNDARY_NULL) > 0);
}

/// H2 of the review of #128: in an executable, a callback whose pointer never reaches foreign
/// code runs on the caller's thread, so it may use the heap; the thread rule does not count it
/// as an any-thread entry.
#[test]
fn a_heap_using_callback_in_an_executable_compiles_and_runs() {
    let src = "onuri.ir 0
extern fn @output(u32) -> unit
fn @cb(%x: u32) -> u32 {
^entry:
    %p = heap.alloc u32
    store %p, %x
    %y = load %p
    heap.free %p
    %r = add.trap %y, %y
    ret %r
}
entry
fn @main() -> unit {
^entry:
    %f = func.addr @cb
    %x = const u32 21
    %r = call_indirect %f(%x)
    call_extern @output(%r)
    ret
}
";
    let m = parse(src);
    let elf = lower(&m).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(sim(&elf), (vec![42], End::Ok, None));
}

// ---------------------------------------------------------------- class checks (ADR-0022)

/// `[u8; 7]` in the text stands for the struct `fields` (IR text has no struct types).
fn with_struct(src: &str, fields: Vec<Ty>) -> Module {
    let mut m = parse(src);
    let st = Ty::Struct("S".into(), fields);
    let placeholder = Ty::Array(
        Box::new(Ty::Int {
            signed: false,
            bits: 8,
        }),
        7,
    );
    let fix = |t: &mut Ty| {
        if *t == placeholder {
            *t = st.clone();
        }
        if let Ty::Ptr { pointee, .. } = t
            && **pointee == placeholder
        {
            **pointee = st.clone();
        }
    };
    for f in &mut m.fns {
        for (_, t) in &mut f.params {
            fix(t);
        }
        for i in f.blocks.iter_mut().flat_map(|b| &mut b.insts) {
            if let Op::StackAlloc(t) = &mut i.op {
                fix(t);
            }
        }
    }
    m
}

fn fnptr(no_heap: bool, ui_thread: bool) -> Ty {
    Ty::FnPtr(Box::new(FnSig {
        params: vec![],
        ret: Ty::Unit,
        no_heap,
        ui_thread,
        src: Default::default(),
    }))
}

const U64: Ty = Ty::Int {
    signed: false,
    bits: 64,
};

/// How a run ends on the interpreter and on `a64-sim`: `Ok(output)` or the trap kind.
fn both(m: &Module) -> (Result<Vec<u32>, String>, Result<Vec<u32>, String>) {
    onuri_interp::check::check(m).unwrap_or_else(|e| panic!("{e:?}"));
    let i = std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(onuri_interp::interp::STACK_BYTES)
            .spawn_scoped(s, || {
                let mut vm = onuri_interp::interp::Machine::new(
                    m,
                    onuri_interp::host::TaskHost::new(vec![]),
                )
                .unwrap();
                match vm.run_entry() {
                    Ok(_) => Ok(vm.host.output.clone()),
                    Err(d) if d.kind == "trap" => Err(d.msg.split(':').next().unwrap().to_string()),
                    Err(d) => Err(format!("error: {}", d.to_json())),
                }
            })
            .unwrap()
            .join()
            .unwrap()
    });
    let elf = lower(m).unwrap_or_else(|e| panic!("{e}"));
    let n = match sim(&elf) {
        (out, End::Ok, _) => Ok(out),
        (_, End::Trap, Some(k)) => Err(k.to_string()),
        r => Err(format!("{r:?}")),
    };
    (i, n)
}

/// The struct-memory programs of the round-3 review: each writes integer bits over a
/// `cap(no_heap)` field and `no_heap` code calls through it. `{VALUE}` is the `u64` written.
const RELABEL: &str = "onuri.ir 0
cap(no_heap)
extern fn @output(u32) -> unit
export(\"exp\")
fn @exp() -> unit {
^entry:
    ret
}
; Not `no_heap` (no attribute), so outside the `no_heap` class; it uses no heap, since its
; pointer is stored to memory and that makes it an any-thread root (ADR-0022).
fn @plain() -> unit {
^entry:
    ret
}
cap(no_heap)
fn @nh() -> unit {
^entry:
    %one = const u32 1
    call_extern @output(%one)
    ret
}
fn @poke(%p: ptr<u64, private>, %x: u64) -> unit {
^entry:
    %one = const u32 1
    %q = elem.addr %p, %one
    store %q, %x
    ret
}
fn @copy2(%d: ptr<u64, private>, %s: ptr<u64, private>) -> unit {
^entry:
    %two = const u32 2
    copy.bytes %d, %s, %two
    ret
}
fn @peek(%p: ptr<u64, private>) -> u64 {
^entry:
    %one = const u32 1
    %q = elem.addr %p, %one
    %x = load %q
    ret %x
}
cap(no_heap)
fn @run(%s: ptr<[u8; 7], private>) -> unit {
^entry:
    %f = field.addr %s, 1
    %q = load %f
    call_indirect %q()
    ret
}
entry
fn @main() -> unit {
^entry:
    %s = stack.alloc [u8; 7]
{VALUE}
{WRITE}
    call @run(%s)
    ret
}
";

fn relabel(value: &str, write: &str, fields: Vec<Ty>) -> Module {
    with_struct(
        &RELABEL.replace("{VALUE}", value).replace("{WRITE}", write),
        fields,
    )
}

/// Integer bits written over a `cap(no_heap)` field: an export's address, null, a forged
/// address. Routes the function holding the struct cannot see, or that `verify` leaves to
/// the class check, trap `fnptr_class` at every call, on the interpreter and natively:
/// P3 (a step inside a callee on a `ptr<u64>` parameter), P4 inside a callee (`copy.bytes` of
/// 2 slots on two `ptr<u64>` parameters), a step from an element pointer of a `[u64; 1]`
/// field, and a dynamic index past it (ADR-0022 decision 4; ADR-0038 decision 12). P2 (a
/// constant index past a `[u64; 1]` field) and P4 (`copy.bytes` of 2 slots over a `u64`
/// field) in the function that holds the struct are provably out of bounds: `verify` refuses
/// them since #221.
#[test]
fn relabelled_memory_traps_fnptr_class() {
    let nh = fnptr(true, false);
    let arr = Ty::Array(Box::new(U64), 1);
    let p2 = "    %f0 = field.addr %s, 0\n    %one = const u32 1\n    %e = elem.addr %f0, %one\n    store %e, %x";
    let p3 = "    %f0 = field.addr %s, 0\n    call @poke(%f0, %x)";
    let src2 = "    %src = stack.alloc [u64; 2]\n    %z = const u32 1\n    %src1 = elem.addr %src, %z\n    store %src1, %x\n    %i0 = const u32 0\n    %b = elem.addr %src, %i0";
    let p4 = format!(
        "    %f0 = field.addr %s, 0\n{src2}\n    %two = const u32 2\n    copy.bytes %f0, %b, %two"
    );
    let p4_callee = format!("    %f0 = field.addr %s, 0\n{src2}\n    call @copy2(%f0, %b)");
    let step = "    %f0 = field.addr %s, 0\n    %zero = const u32 0\n    %e0 = elem.addr %f0, %zero\n    %one = const u32 1\n    %e = elem.addr %e0, %one\n    store %e, %x";
    let dynamic = "    %f0 = field.addr %s, 0\n    %slot = stack.alloc u32\n    %one = const u32 1\n    store %slot, %one\n    %i = load %slot\n    %e = elem.addr %f0, %i\n    store %e, %x";
    let values = [
        ("export address", "    %x = func.addr @exp"),
        ("null", "    %x = const u64 0"),
        ("forged", "    %x = const u64 4198400"),
    ];
    for (what, value) in values {
        for (name, write, fields) in [
            ("P3", p3, vec![U64, nh.clone()]),
            ("P4 in a callee", p4_callee.as_str(), vec![U64, nh.clone()]),
            ("element step", step, vec![arr.clone(), nh.clone()]),
            ("dynamic index", dynamic, vec![arr.clone(), nh.clone()]),
        ] {
            let m = relabel(value, write, fields);
            let (i, n) = both(&m);
            assert_eq!(
                i,
                Err("fnptr_class".into()),
                "{name} {what} on the interpreter"
            );
            assert_eq!(n, Err("fnptr_class".into()), "{name} {what} on a64-sim");
        }
        for (name, write, fields, msg) in [
            (
                "P2",
                p2,
                vec![arr.clone(), nh.clone()],
                "elem.addr %f0, %one: a constant index outside 0..1",
            ),
            (
                "P4",
                p4.as_str(),
                vec![U64, nh.clone()],
                "copy.bytes %f0, %b, %two: a constant count above the 1 slot(s)",
            ),
        ] {
            let m = relabel(value, write, fields);
            let errs = onuri_interp::check::verify(&m).expect_err(name);
            assert!(
                errs.iter().any(|d| d.msg.contains(msg)),
                "{name} {what}: {errs:?}"
            );
            assert!(lower(&m).is_err(), "{name} {what}: lowered");
        }
    }
}

/// A class entry's real address plus 1, 2 or 3 bytes lies inside the class's range but not at
/// an entry: it traps `fnptr_class` natively too, as on the interpreter (#225 N1; before, the
/// range check passed it and `BLR` faulted on the misaligned PC). Plus 0 calls `@nh`.
#[test]
fn misaligned_class_addresses_trap_fnptr_class() {
    let nh = fnptr(true, false);
    let m = |delta: u64| {
        let mut m = parse(
            &RELABEL
                .replace(
                    "{VALUE}",
                    &format!(
                        "    %t = stack.alloc [u8; 6]\n    %tf = field.addr %t, 1\n    %g = func.addr @nh\n    store %tf, %g\n    %t0 = field.addr %t, 0\n    %raw = call @peek(%t0)\n    %d = const u64 {delta}\n    %x = add.wrap %raw, %d"
                    ),
                )
                .replace("{WRITE}", "    %f0 = field.addr %s, 0\n    call @poke(%f0, %x)"),
        );
        let ph = |n| {
            Ty::Array(
                Box::new(Ty::Int {
                    signed: false,
                    bits: 8,
                }),
                n,
            )
        };
        let s = Ty::Struct("S".into(), vec![U64, nh.clone()]);
        let t = Ty::Struct("T".into(), vec![U64, nh.clone()]);
        for f in &mut m.fns {
            for (_, ty) in &mut f.params {
                if let Ty::Ptr { pointee, .. } = ty
                    && **pointee == ph(7)
                {
                    **pointee = s.clone();
                }
            }
            for i in f.blocks.iter_mut().flat_map(|b| &mut b.insts) {
                if let Op::StackAlloc(ty) = &mut i.op {
                    if *ty == ph(7) {
                        *ty = s.clone();
                    } else if *ty == ph(6) {
                        *ty = t.clone();
                    }
                }
            }
        }
        m
    };
    assert_eq!(both(&m(0)), (Ok(vec![1]), Ok(vec![1])), "plus 0");
    for delta in [1, 2, 3] {
        let (i, n) = both(&m(delta));
        assert_eq!(i, Err("fnptr_class".into()), "plus {delta}, interpreter");
        assert_eq!(n, Err("fnptr_class".into()), "plus {delta}, a64-sim");
    }
}

/// Cross-class: the real class-table address of a plain function, read out of
/// memory as a `u64` and written over a `cap(no_heap)` field, traps; the address of a
/// `no_heap` function, moved the same way, is in the class and runs.
#[test]
fn cross_class_calls_trap_and_same_class_calls_run() {
    let plain = fnptr(false, false);
    let nh = fnptr(true, false);
    let src = |target: &str| {
        RELABEL
            .replace(
                "{VALUE}",
                &format!(
                    "    %t = stack.alloc [u8; 7]\n    %tf = field.addr %t, 1\n    %g = func.addr @{target}\n    store %tf, %g\n    %t0 = field.addr %t, 0\n    %x = call @peek(%t0)"
                ),
            )
            .replace("{WRITE}", "    %f0 = field.addr %s, 0\n    call @poke(%f0, %x)")
    };
    let two = |target: &str, src_field: Ty| {
        let mut m = parse(&src(target).replace(
            "    %t = stack.alloc [u8; 7]",
            "    %t = stack.alloc [u8; 6]",
        ));
        let s = Ty::Struct("S".into(), vec![U64, nh.clone()]);
        let t = Ty::Struct("T".into(), vec![U64, src_field]);
        let ph = |n| {
            Ty::Array(
                Box::new(Ty::Int {
                    signed: false,
                    bits: 8,
                }),
                n,
            )
        };
        for f in &mut m.fns {
            for (_, ty) in &mut f.params {
                if let Ty::Ptr { pointee, .. } = ty
                    && **pointee == ph(7)
                {
                    **pointee = s.clone();
                }
            }
            for i in f.blocks.iter_mut().flat_map(|b| &mut b.insts) {
                if let Op::StackAlloc(ty) = &mut i.op {
                    if *ty == ph(7) {
                        *ty = s.clone();
                    } else if *ty == ph(6) {
                        *ty = t.clone();
                    }
                }
            }
        }
        m
    };
    let (i, n) = both(&two("plain", plain));
    assert_eq!(
        i,
        Err("fnptr_class".into()),
        "plain into no_heap, interpreter"
    );
    assert_eq!(n, Err("fnptr_class".into()), "plain into no_heap, a64-sim");
    let (i, n) = both(&two("nh", nh.clone()));
    assert_eq!(i, Ok(vec![1]), "no_heap into no_heap, interpreter");
    assert_eq!(n, Ok(vec![1]), "no_heap into no_heap, a64-sim");
}

/// A plain pointer type may hold a foreign function (an Android callback from C), which is in
/// no table: its calls are not class-checked. A `cap(ui_thread)` type is: a foreign function
/// behind one traps (a stated limit of ADR-0022).
#[test]
fn plain_foreign_callbacks_run_and_capability_types_are_checked() {
    let (mut m, elf) = machine(1);
    assert_eq!(enter(&mut m, &elf, None, "call_bool", &[STUB_AT]), Ok(1));
    let src = "onuri.ir 0
cap(ui_thread)
export(\"call_ui\")
fn @call_ui(%f: fnptr<() -> u32, cap(ui_thread)>) -> u32 {
^entry:
    %r = call_indirect %f()
    ret %r
}
entry
fn @main() -> unit {
^entry:
    ret
}
";
    let elf = lower(&parse(src)).unwrap();
    let mut m = Machine::spawn(Config::default(), &elf, &[b"prog"], &[]).unwrap();
    assert!(m.mem.map(RET_AT, 4096, PROT_READ | PROT_EXEC));
    m.mem
        .write(RET_AT, &0xD420_0EE0u32.to_le_bytes(), true)
        .unwrap();
    assert!(m.mem.map(STUB_AT, 4096, PROT_READ | PROT_EXEC));
    let code: Vec<u8> = stub(7).iter().flat_map(|w| w.to_le_bytes()).collect();
    m.mem.write(STUB_AT, &code, true).unwrap();
    for r in 19..=29 {
        m.x[r] = 0x5EED_0000_0000_0000 | r as u64;
    }
    assert_eq!(
        enter(&mut m, &elf, None, "call_ui", &[STUB_AT]),
        Err("fnptr_class")
    );
}

/// The code-size cost of the class table and checks on the L1 `.so` (ADR-0010 2e: 16 KiB).
#[test]
fn class_checks_cost_little_code() {
    let src = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../litmus/android/l1-activity.onu"
    ))
    .unwrap();
    let m = onuri_interp::front::compile_library(&src, onuri_interp::front::Candidate::A)
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
    let so = cg_a64::lower::lower_so(
        &m,
        &cg_a64::lower::SoOptions {
            soname: "libonuri_l1.so".into(),
            needed: vec!["libandroid.so".into(), "liblog.so".into()],
        },
    )
    .unwrap();
    eprintln!("L1 .so: {} bytes", so.file.len());
    assert!(so.file.len() <= 16 * 1024, "{} bytes", so.file.len());
}

/// The review of e7e94d4: a function's bits relabelled through memory into a **plain** pointer
/// slot. (1) A `ui_thread` function reached from code that is not `ui_thread` (A7), (2) a
/// function the `nonblocking` check never saw, (3) `(u32) -> u32` called as `() -> u32`, which
/// printed a garbage value natively. The target lies in the class table, so it must be of the
/// plain type's class: each traps `fnptr_class`, on the interpreter and natively.
#[test]
fn plain_slot_relabels_trap_fnptr_class() {
    for (name, m) in fnptr_corpus::relabel_programs(false) {
        let (i, n) = both(&m);
        assert_eq!(i, Err("fnptr_class".into()), "{name} on the interpreter");
        assert_eq!(n, Err("fnptr_class".into()), "{name} on a64-sim");
    }
    // The `nonblocking` program as the review wrote it (the target calls `@net_wait`): the
    // checker accepts it, since the target's type is outside the static set, and the
    // interpreter traps before the call.
    let (_, m) = fnptr_corpus::relabel_programs(true)
        .into_iter()
        .find(|(n, _)| *n == "plain_relabel_nonblocking")
        .unwrap();
    onuri_interp::check::check(&m).unwrap_or_else(|e| panic!("{e:?}"));
    let mut vm =
        onuri_interp::interp::Machine::new(&m, onuri_interp::host::TaskHost::new(vec![])).unwrap();
    let e = vm.run_entry().unwrap_err();
    assert!(
        e.kind == "trap" && e.msg.starts_with("fnptr_class"),
        "{}",
        e.to_json()
    );
    // And in a C library (the review's A7 case), `lower_so` accepts it and emits the check.
    let (_, mut m) = fnptr_corpus::relabel_programs(false).swap_remove(0);
    m.c_library = true;
    m.fns.retain(|f| !f.attrs.entry);
    for f in &mut m.fns {
        if f.name == "@run" {
            f.attrs.export = Some("run".into());
            f.name = "@run".into();
        }
    }
    let so = cg_a64::lower::lower_so(
        &m,
        &cg_a64::lower::SoOptions {
            soname: "libt.so".into(),
            needed: vec![],
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let udf11 = so
        .file
        .chunks(4)
        .filter(|w| w.len() == 4 && u32::from_le_bytes([w[0], w[1], w[2], w[3]]) == 11)
        .count();
    assert!(udf11 > 0, "no fnptr_class stub in the .so");
}
