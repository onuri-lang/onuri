//! AAPCS64 conformance of lowered functions, seen from a foreign caller: an
//! exported IR function is entered directly on `a64-sim` with its arguments
//! where AAPCS64 (IHI 0055) puts them, junk in the bits above each narrow
//! argument, and sentinels in every callee-saved register. It must return
//! the right value in X0 or D0 to the address in X30, with SP, X19..X29 and
//! D8..D15 unchanged.
#![allow(clippy::needless_range_loop)]

use a64_sim::mem::{PROT_EXEC, PROT_READ};
use a64_sim::{Config, Machine, Stop};
use cg_a64::lower::lower;

/// Where the test puts its return trap (`BRK #0x77`).
const RET_AT: u64 = 0x7000_0000;

struct Arg {
    ty: &'static str,
    /// The register or stack-slot contents, with junk above the type's width.
    raw: u64,
    /// The value as an i64 (floats truncated).
    value: i64,
}

fn int(ty: &'static str, raw: u64, value: i64) -> Arg {
    Arg { ty, raw, value }
}
fn f32a(x: f32, junk: u32) -> Arg {
    Arg {
        ty: "f32",
        raw: (junk as u64) << 32 | x.to_bits() as u64,
        value: x as i64,
    }
}
fn f64a(x: f64) -> Arg {
    Arg {
        ty: "f64",
        raw: x.to_bits(),
        value: x as i64,
    }
}

/// Nine integer-class and nine float arguments, interleaved, so the ninth
/// of each goes on the stack.
fn args() -> Vec<Arg> {
    vec![
        int("u8", 0xDEAD_BEEF_0000_FF05, 5),
        f32a(1.5, 0xFFFF_FFFF),
        int("i16", 0x1234_5678_9ABC_FFF9, -7),
        f64a(-2.75),
        int("i32", 0xAAAA_AAAA_FFFF_FF9C, -100),
        f32a(1000.25, 0x5555_5555),
        int("u64", 0xFFFF_FFFF_FFFF_FFF0, -16),
        f64a(65536.5),
        int("bool", 0xFFFF_FFFF_FFFF_FF01, 1),
        f32a(-9.0, 0x1),
        int("i8", 0x0000_0000_0000_0080, -128),
        f64a(3.999),
        int("u16", 0xFFFF_FFFF_FFFF_FFFF, 0xFFFF),
        f32a(77.0, 0),
        int("i64", 0x8000_0000_0000_0001, i64::MIN + 1),
        f64a(-12345.0),
        // The ninth integer and the ninth float: on the stack, in order.
        int("u32", 0x7777_7777_8000_0000, 0x8000_0000),
        f64a(42.9),
        // Then one more of each, also on the stack.
        int("ptr", 0x1000_2000_3000_4000, 0),
        f32a(-0.5, 0xABCD),
    ]
}

/// `@abi` returns `sum(value_k * (k + 1))` (wrapping) through a call to
/// `@twice`, which doubles it; `@half` returns its f64 argument halved.
fn module() -> String {
    let args = args();
    let params: Vec<String> = args
        .iter()
        .enumerate()
        .map(|(k, a)| {
            let t = if a.ty == "ptr" {
                "ptr<u8, private>"
            } else {
                a.ty
            };
            format!("%a{k}: {t}")
        })
        .collect();
    let mut body = String::from("    %s0 = const i64 0\n");
    for (k, a) in args.iter().enumerate() {
        let conv = match a.ty {
            "f32" | "f64" => format!("fcvt.i64 %a{k}"),
            // A pointer is passed through untouched; it adds 0.
            "ptr" => {
                body += &format!("    %s{} = add.wrap %s{k}, %s0\n", k + 1);
                continue;
            }
            "i64" => format!("add.wrap %a{k}, %s0"),
            // Same width: reinterprets the bits.
            "u64" => format!("zext.i64 %a{k}"),
            "u8" | "u16" | "u32" | "bool" => format!("zext.i64 %a{k}"),
            _ => format!("sext.i64 %a{k}"),
        };
        body += &format!("    %c{k} = {conv}\n");
        body += &format!("    %w{k} = const i64 {}\n", k + 1);
        body += &format!("    %m{k} = mul.wrap %c{k}, %w{k}\n");
        body += &format!("    %s{} = add.wrap %s{k}, %m{k}\n", k + 1);
    }
    format!(
        "onuri.ir 0
fn @twice(%x: i64) -> i64 {{
^entry:
    %y = add.wrap %x, %x
    ret %y
}}

export(\"abi\")
fn @abi({}) -> i64 {{
^entry:
{body}    %r = call @twice(%s{})
    ret %r
}}

export(\"half\")
fn @half(%x: f64) -> f64 {{
^entry:
    %two = const f64 2.0
    %y = fdiv %x, %two
    ret %y
}}

entry
fn @main() -> unit {{
^entry:
    ret
}}
",
        params.join(", "),
        args.len()
    )
}

fn want() -> i64 {
    let s = args().iter().enumerate().fold(0i64, |s, (k, a)| {
        s.wrapping_add(a.value.wrapping_mul(k as i64 + 1))
    });
    s.wrapping_add(s)
}

/// A machine ready to call `sym` from a foreign caller, with the sentinels.
fn setup(elf: &[u8], sym: &str) -> Machine {
    let mut m = Machine::spawn(Config::default(), elf, &[b"prog"], &[]).unwrap();
    let (_, at) = cg_a64::elf::symbols(elf)
        .into_iter()
        .find(|(n, _)| n == sym)
        .unwrap();
    assert!(m.mem.map(RET_AT, 4096, PROT_READ | PROT_EXEC));
    m.mem
        .write(RET_AT, &0xD420_0EE0u32.to_le_bytes(), true) // BRK #0x77
        .unwrap();
    m.pc = at;
    m.x[30] = RET_AT;
    for r in 19..=29 {
        m.x[r] = 0x5EED_0000_0000_0000 | r as u64;
    }
    for r in 8..16 {
        m.vreg[r] = 0xD00D_0000_0000_0000 | r as u64;
    }
    m.sp -= 64;
    m
}

/// Runs to the return; checks the callee-saved registers and SP.
fn finish(m: &mut Machine, sp: u64) {
    let stop = m.run(1_000_000);
    assert_eq!(
        stop,
        Stop::Breakpoint {
            pc: RET_AT,
            imm: 0x77
        }
    );
    for r in 19..=29 {
        assert_eq!(m.x[r], 0x5EED_0000_0000_0000 | r as u64, "x{r}");
    }
    for r in 8..16 {
        assert_eq!(m.vreg[r], 0xD00D_0000_0000_0000 | r as u64, "d{r}");
    }
    assert_eq!(m.sp, sp, "sp");
}

#[test]
fn foreign_call_with_register_and_stack_arguments() {
    let src = module();
    let m = onuri_interp::parse::parse(&src).unwrap_or_else(|d| panic!("{}\n{src}", d.to_json()));
    let elf = lower(&m).unwrap();
    let mut sim = setup(&elf, "abi");
    let sp = sim.sp;
    let (mut ngrn, mut nsrn, mut stack) = (0, 0, 0u64);
    for a in args() {
        let float = a.ty.starts_with('f');
        let n = if float { &mut nsrn } else { &mut ngrn };
        if *n < 8 {
            if float {
                sim.vreg[*n] = a.raw;
            } else {
                sim.x[*n] = a.raw;
            }
            *n += 1;
        } else {
            sim.mem
                .write(sp + 8 * stack, &a.raw.to_le_bytes(), false)
                .unwrap();
            stack += 1;
        }
    }
    assert_eq!(stack, 4);
    finish(&mut sim, sp);
    assert_eq!(sim.x[0] as i64, want());
}

#[test]
fn foreign_call_returns_a_float_in_d0() {
    let src = module();
    let m = onuri_interp::parse::parse(&src).unwrap();
    let elf = lower(&m).unwrap();
    let mut sim = setup(&elf, "half");
    let sp = sim.sp;
    sim.vreg[0] = 9.0f64.to_bits();
    finish(&mut sim, sp);
    assert_eq!(f64::from_bits(sim.vreg[0]), 4.5);
}
