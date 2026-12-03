//! The function-pointer oracle programs of `cg-a64` (RFC-0011 section 8, Android step 1),
//! shared by `fnptr.rs` (interpreter vs `a64-sim`, expected values) and `oracle.rs`, whose
//! `qemu_oracle` and `native_oracle` run them too (the CI `a64-native` job). They are not in
//! the shared corpus of `cg-x64/tests/corpus`, because `cg-x64` and `cg-thumb` reject function
//! pointers (`unsupported_target`).

/// The oracle programs: (name, IR text). Each prints with `@output`.
pub fn programs() -> Vec<(&'static str, String)> {
    let mut out = vec![
        ("basic", BASIC.to_string()),
        ("recursion", RECURSION.to_string()),
        ("select", SELECT.to_string()),
        ("trap_in_callee", TRAP_IN_CALLEE.to_string()),
        ("floats", FLOATS.to_string()),
    ];
    out.push(("many_args", many_args()));
    out
}

const BASIC: &str = "onuri.ir 0
extern fn @output(u32) -> unit
fn @double(%x: u32) -> u32 {
^entry:
    %y = add.trap %x, %x
    ret %y
}
fn @square(%x: u32) -> u32 {
^entry:
    %y = mul.trap %x, %x
    ret %y
}
fn @twice(%f: fnptr<(u32) -> u32>, %x: u32) -> u32 {
^entry:
    %a = call_indirect %f(%x)
    %b = call_indirect %f(%a)
    ret %b
}
entry
fn @main() -> unit {
^entry:
    %d = func.addr @double
    %s = func.addr @square
    %three = const u32 3
    %r1 = call_indirect %d(%three)
    call_extern @output(%r1)
    %r2 = call @twice(%s, %three)
    call_extern @output(%r2)
    %t = stack.alloc [fnptr<(u32) -> u32>; 2]
    %i0 = const u32 0
    %i1 = const u32 1
    %e0 = elem.addr %t, %i0
    %e1 = elem.addr %t, %i1
    store %e0, %s
    store %e1, %d
    %g = load %e1
    %r3 = call_indirect %g(%three)
    call_extern @output(%r3)
    %h = load %e0
    %r4 = call @twice(%h, %r3)
    call_extern @output(%r4)
    %n = fnptr.null fnptr<(u32) -> u32>
    %z = fnptr.is_null %n
    %nz = fnptr.is_null %g
    %z32 = zext.u32 %z
    %nz32 = zext.u32 %nz
    call_extern @output(%z32)
    call_extern @output(%nz32)
    ret
}
";

/// Recursion through a pointer, and narrow results (`i8`, `u16`, `bool`) through one.
const RECURSION: &str = "onuri.ir 0
extern fn @output(u32) -> unit
fn @fact(%n: u32) -> u32 {
^entry:
    %zero = const u32 0
    %done = eq %n, %zero
    cond_br %done, ^base, ^step
^base:
    %one = const u32 1
    ret %one
^step:
    %one2 = const u32 1
    %m = sub.trap %n, %one2
    %self = func.addr @fact
    %r = call_indirect %self(%m)
    %p = mul.trap %n, %r
    ret %p
}
fn @neg(%x: i8) -> i8 {
^entry:
    %z = const i8 0
    %y = sub.trap %z, %x
    ret %y
}
fn @big(%x: u16) -> u16 {
^entry:
    %y = add.wrap %x, %x
    ret %y
}
fn @odd(%x: u32) -> bool {
^entry:
    %one = const u32 1
    %b = and %x, %one
    %r = eq %b, %one
    ret %r
}
entry
fn @main() -> unit {
^entry:
    %f = func.addr @fact
    %ten = const u32 10
    %r = call_indirect %f(%ten)
    call_extern @output(%r)
    %n = func.addr @neg
    %five = const i8 5
    %m = call_indirect %n(%five)
    %m32 = sext.i32 %m
    %c = const i32 1000
    %s = add.trap %m32, %c
    %s32 = zext.u32 %s
    call_extern @output(%s32)
    %b = func.addr @big
    %x = const u16 40000
    %y = call_indirect %b(%x)
    %y32 = zext.u32 %y
    call_extern @output(%y32)
    %o = func.addr @odd
    %seven = const u32 7
    %q = call_indirect %o(%seven)
    %q32 = zext.u32 %q
    call_extern @output(%q32)
    ret
}
";

/// A pointer as a block argument, chosen by a switch in a loop.
const SELECT: &str = "onuri.ir 0
extern fn @output(u32) -> unit
fn @inc(%x: u32) -> u32 {
^entry:
    %one = const u32 1
    %y = add.trap %x, %one
    ret %y
}
fn @dbl(%x: u32) -> u32 {
^entry:
    %y = add.trap %x, %x
    ret %y
}
fn @sq(%x: u32) -> u32 {
^entry:
    %y = mul.trap %x, %x
    ret %y
}
entry
fn @main() -> unit {
^entry:
    %zero = const u32 0
    %two = const u32 2
    br ^loop(%zero, %two)
^loop(%i: u32, %acc: u32):
    %n = const u32 6
    %more = lt %i, %n
    cond_br %more, ^pick, ^done
^pick:
    %three = const u32 3
    %k = rem.trap %i, %three
    %a = func.addr @inc
    %b = func.addr @dbl
    %c = func.addr @sq
    switch %k, ^use(%c), 0: ^use(%a), 1: ^use(%b)
^use(%f: fnptr<(u32) -> u32>):
    %v = call_indirect %f(%acc)
    call_extern @output(%v)
    %one = const u32 1
    %j = add.trap %i, %one
    br ^loop(%j, %v)
^done:
    ret
}
";

/// A trap inside a function called through a pointer is the same trap.
const TRAP_IN_CALLEE: &str = "onuri.ir 0
extern fn @output(u32) -> unit
fn @boom(%x: u32) -> u32 {
^entry:
    %y = mul.trap %x, %x
    ret %y
}
entry
fn @main() -> unit {
^entry:
    %f = func.addr @boom
    %small = const u32 7
    %a = call_indirect %f(%small)
    call_extern @output(%a)
    %huge = const u32 100000
    %b = call_indirect %f(%huge)
    call_extern @output(%b)
    ret
}
";

/// Floats in V registers through a pointer.
const FLOATS: &str = "onuri.ir 0
extern fn @output(u32) -> unit
fn @mix(%a: f32, %b: u32, %c: f64) -> f64 {
^entry:
    %a64 = fcvt.f64 %a
    %b64 = fcvt.f64 %b
    %s = fadd %a64, %b64
    %r = fmul %s, %c
    ret %r
}
entry
fn @main() -> unit {
^entry:
    %f = func.addr @mix
    %a = const f32 1.5
    %b = const u32 10
    %c = const f64 4.0
    %r = call_indirect %f(%a, %b, %c)
    %u = fcvt.u32 %r
    call_extern @output(%u)
    ret
}
";

/// Ten integer-class and ten float arguments through a pointer, so some go on the stack,
/// with narrow types among them.
fn many_args() -> String {
    let ints = [
        "u8", "i16", "u32", "i64", "bool", "u64", "i8", "u16", "i32", "u64",
    ];
    let mut params = Vec::new();
    let mut body = String::from("    %s0 = const i64 0\n");
    let mut call_args = Vec::new();
    let mut consts = String::new();
    let mut k = 0;
    let lit = |t: &str, k: usize| match t {
        "bool" => "true".to_string(),
        "i8" | "i16" | "i32" | "i64" => format!("-{}", k + 3),
        _ => format!("{}", 200 + k),
    };
    for (n, t) in ints.iter().enumerate() {
        let f = format!("f{n}");
        params.push(format!("%a{k}: {t}"));
        params.push(format!("%{f}: f64"));
        consts += &format!("    %c{k} = const {t} {}\n", lit(t, k));
        consts += &format!("    %c{f} = const f64 {}.5\n", n + 1);
        call_args.push(format!("%c{k}"));
        call_args.push(format!("%c{f}"));
        let conv = match *t {
            "i64" => format!("add.wrap %a{k}, %s0"),
            "u64" => format!("zext.i64 %a{k}"),
            "u8" | "u16" | "u32" | "bool" => format!("zext.i64 %a{k}"),
            _ => format!("sext.i64 %a{k}"),
        };
        body += &format!("    %x{k} = {conv}\n");
        body += &format!("    %w{k} = const i64 {}\n", k + 1);
        body += &format!("    %m{k} = mul.wrap %x{k}, %w{k}\n");
        body += &format!("    %y{k} = fcvt.i64 %{f}\n");
        body += &format!("    %t{k} = add.wrap %m{k}, %y{k}\n");
        body += &format!("    %s{} = add.wrap %s{k}, %t{k}\n", k + 1);
        k += 1;
    }
    // Ten of each class: X0..X7 and V0..V7, then four stack slots in order.
    let ps = params.join(", ");
    format!(
        "onuri.ir 0
extern fn @output(u32) -> unit
fn @many({ps}) -> i64 {{
^entry:
{body}    ret %s{k}
}}
entry
fn @main() -> unit {{
^entry:
{consts}    %f = func.addr @many
    %r = call_indirect %f({})
    %lo = trunc.u32 %r
    call_extern @output(%lo)
    %sh = const i64 32
    %hi = shr %r, %sh
    %hi32 = trunc.u32 %hi
    call_extern @output(%hi32)
    ret
}}
",
        call_args.join(", ")
    )
}
