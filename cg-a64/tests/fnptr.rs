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
use onuri_interp::ir::Module;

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
