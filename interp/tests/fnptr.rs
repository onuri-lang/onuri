//! Function pointers in IR (RFC-0011 sections 4.2, 7): `fnptr` types, `func.addr`,
//! `call_indirect`, `fnptr.null` and `fnptr.is_null` in the parser, the verifier, the
//! capability checker and the interpreter. Hand-written IR: the frontend has no `fn` types
//! yet (RFC-0011 section 8, core step 1). The AArch64 lowering is tested in
//! `cg-a64/tests/fnptr.rs` against this interpreter.

use onuri_interp::check::{check, verify};
use onuri_interp::host::TaskHost;
use onuri_interp::interp::Machine;
use onuri_interp::ir::{FnSig, Ty};
use onuri_interp::parse::parse;

const U32: Ty = Ty::Int {
    signed: false,
    bits: 32,
};

/// Runs `src` and returns its output, or the error's JSON.
fn run(src: &str) -> Result<Vec<u32>, String> {
    let m = parse(src).unwrap_or_else(|d| panic!("{}\n{src}", d.to_json()));
    check(&m).map_err(|e| e[0].to_json())?;
    let mut vm = Machine::new(&m, TaskHost::new(vec![])).map_err(|d| d.to_json())?;
    vm.run_entry().map_err(|d| d.to_json())?;
    Ok(vm.host.output.clone())
}

/// The errors of `check` (verifier and capabilities) for `src`, as JSON.
fn errors(src: &str) -> String {
    let m = parse(src).unwrap_or_else(|d| panic!("{}\n{src}", d.to_json()));
    match check(&m) {
        Ok(_) => String::new(),
        Err(e) => e.iter().map(|d| d.to_json()).collect::<Vec<_>>().join("\n"),
    }
}

const PROGRAM: &str = "onuri.ir 0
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

; A function that takes a pointer and calls it twice.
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
    ; A table of pointers in memory.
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
    ; The null pointer of the `Option<fn>` layout.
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

#[test]
fn call_through_pointers() {
    assert_eq!(run(PROGRAM).unwrap(), [6, 81, 6, 1, 0]);
}

#[test]
fn fnptr_types_parse_with_arrows_and_capabilities() {
    let src = "onuri.ir 0
cap(no_heap)
fn @apply(%f: fnptr<(u32, fnptr<(u32) -> u32>) -> u32, cap(no_heap)>, %g: fnptr<() -> unit>) -> fnptr<(u32) -> u32> {
^entry:
    %n = fnptr.null fnptr<(u32) -> u32>
    ret %n
}
";
    let m = parse(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let f = &m.fns[0];
    let inner = Ty::FnPtr(Box::new(FnSig {
        params: vec![U32],
        ret: U32,
        no_heap: false,
    }));
    assert_eq!(
        f.params[0].1,
        Ty::FnPtr(Box::new(FnSig {
            params: vec![U32, inner.clone()],
            ret: U32,
            no_heap: true,
        }))
    );
    assert_eq!(
        f.params[1].1,
        Ty::FnPtr(Box::new(FnSig {
            params: vec![],
            ret: Ty::Unit,
            no_heap: false,
        }))
    );
    assert_eq!(f.ret, inner);
    verify(&m).unwrap();
    for bad in [
        "fnptr<u32>",
        "fnptr<(u32) -> u32, cap(gpu)>",
        "fnptr<(u32)>",
    ] {
        let src = format!("onuri.ir 0\nfn @f(%p: {bad}) -> unit {{\n^entry:\n    ret\n}}\n");
        assert!(parse(&src).is_err(), "{bad} parses");
    }
}

/// The interim form of RFC-0014 stays until the frontend replaces `export_addr`: the address
/// of an export is a `u64`, never a `fnptr`, so `call_indirect` cannot use it.
#[test]
fn an_export_address_is_still_the_interim_u64() {
    let src = "onuri.ir 0
export(\"cb\")
fn @cb(%x: u32) -> u32 {
^entry:
    ret %x
}
entry
fn @main() -> unit {
^entry:
    %f = func.addr @cb
    %x = const u32 1
    %r = call_indirect %f(%x)
    ret
}
";
    assert!(
        errors(src).contains("needs a function pointer, got u64"),
        "{}",
        errors(src)
    );
}

#[test]
fn verifier_checks_pointer_calls() {
    let with = |body: &str| {
        format!(
            "onuri.ir 0
fn @g(%x: u32) -> u32 {{
^entry:
    ret %x
}}
entry
fn @main() -> unit {{
^entry:
    %p = func.addr @g
    %one = const u32 1
    %big = const u64 1
{body}
    ret
}}
"
        )
    };
    for (body, what) in [
        (
            "    %r = call_indirect %p(%big)",
            "argument 0 (%big) is u64",
        ),
        ("    %r = call_indirect %p()", "takes 1 argument(s), got 0"),
        (
            "    %r = call_indirect %one(%one)",
            "needs a function pointer, got u32",
        ),
        (
            "    %r = fnptr.is_null %one",
            "fnptr.is_null needs a function pointer",
        ),
        (
            "    %r = fnptr.null u32",
            "fnptr.null needs a function pointer type",
        ),
        ("    %r = func.addr @nothing", "no such function"),
        ("    %r = func.addr @main", "has no function pointer"),
    ] {
        let e = errors(&with(body));
        assert!(e.contains(what), "{body}: {e}");
    }
    // The pointer's result type is the function's.
    assert_eq!(errors(&with("    %r = call_indirect %p(%one)")), "");
}

#[test]
fn handlers_kernels_and_gpu_functions_have_no_pointer() {
    for attr in [
        "handler(interrupt(3))",
        "handler(kernel)\ncap(gpu)",
        "cap(gpu)",
    ] {
        let src = format!(
            "onuri.ir 0
{attr}
fn @h() -> unit {{
^entry:
    ret
}}
entry
fn @main() -> unit {{
^entry:
    %p = func.addr @h
    ret
}}
"
        );
        assert!(errors(&src).contains("has no function pointer"), "{attr}");
    }
}

/// G1: no function pointer under `cap(gpu)`: not taken, not called, not held.
#[test]
fn gpu_rejects_function_pointers() {
    let src = |body: &str, param: &str| {
        format!(
            "onuri.ir 0
fn @g(%x: u32) -> u32 {{
^entry:
    ret %x
}}
cap(gpu)
fn @k({param}) -> unit {{
^entry:
{body}
    ret
}}
"
        )
    };
    for (body, param, inst) in [
        ("    %p = func.addr @g", "", "func.addr"),
        (
            "    %one = const u32 1\n    %r = call_indirect %p(%one)",
            "%p: fnptr<(u32) -> u32>",
            "call_indirect",
        ),
        ("", "%p: fnptr<(u32) -> u32>", "fnptr"),
        ("", "%p: ptr<fnptr<(u32) -> u32>, global>", "fnptr"),
        ("    %n = fnptr.null fnptr<() -> unit>", "", "fnptr.null"),
    ] {
        let e = errors(&src(body, param));
        assert!(
            e.contains("\"cap\": \"gpu\"") && e.contains(&format!("\"inst\": \"{inst}\"")),
            "{inst}: {e}"
        );
    }
}

/// E1/E2: `no_heap` code calls only through a `cap(no_heap)` pointer type, and only a
/// `no_heap` function gives one; such a pointer may stand for a plain one, not the reverse.
#[test]
fn no_heap_is_part_of_the_pointer_type() {
    let src = |ty: &str, target_no_heap: bool| {
        format!(
            "onuri.ir 0
{}fn @g(%x: u32) -> u32 {{
^entry:
    ret %x
}}
cap(no_heap)
fn @call(%p: {ty}) -> u32 {{
^entry:
    %one = const u32 1
    %r = call_indirect %p(%one)
    ret %r
}}
fn @plain(%p: fnptr<(u32) -> u32>) -> unit {{
^entry:
    ret
}}
entry
fn @main() -> unit {{
^entry:
    %p = func.addr @g
    %r = call @call(%p)
    call @plain(%p)
    ret
}}
",
            if target_no_heap { "cap(no_heap)\n" } else { "" }
        )
    };
    let nh = "fnptr<(u32) -> u32, cap(no_heap)>";
    // A no_heap pointer to a no_heap function: fine, and it coerces to the plain type.
    assert_eq!(errors(&src(nh, true)), "");
    // Calling a plain pointer from no_heap code.
    let e = errors(&src("fnptr<(u32) -> u32>", true));
    assert!(
        e.contains("which is not `cap(no_heap)`") && e.contains("\"cap\": \"no_heap\""),
        "{e}"
    );
    // A heap-using function's address is not a no_heap pointer.
    let e = errors(&src(nh, false));
    assert!(e.contains("argument 0 (%p) is fnptr<(u32) -> u32>"), "{e}");
}

/// A pointer from foreign data never has a `no_heap` type (RFC-0011 section 4.2).
#[test]
fn no_heap_pointer_types_never_cross_a_boundary() {
    let nh = "fnptr<(u32) -> u32, cap(no_heap)>";
    let ext = format!(
        "onuri.ir 0\nextern fn @take(ptr<{nh}, private>) -> unit\nentry\nfn @main() -> unit {{\n^entry:\n    ret\n}}\n"
    );
    assert!(errors(&ext).contains("extern `@take`"), "{}", errors(&ext));
    let export = format!(
        "onuri.ir 0\nexport(\"cb\")\nfn @cb(%f: fnptr<({nh}) -> unit>) -> unit {{\n^entry:\n    ret\n}}\n"
    );
    assert!(
        errors(&export).contains("an export has a `cap(no_heap)` function pointer"),
        "{}",
        errors(&export)
    );
    // A plain pointer type is fine there.
    let plain = "onuri.ir 0\nexport(\"cb\")\nfn @cb(%f: fnptr<(u32) -> u32>) -> unit {\n^entry:\n    ret\n}\n";
    assert_eq!(errors(plain), "");
}

/// E3: the bound of a `no_heap` call through a pointer is the largest bound among the
/// address-taken `no_heap` functions of its type, and a cycle through a pointer is a cycle.
#[test]
fn stack_bound_through_pointers() {
    let src = |small_calls_back: bool| {
        format!(
            "onuri.ir 0
cap(no_heap)
fn @small(%x: u32) -> u32 {{
^entry:
    %a = stack.alloc [u8; 16]
    {}
}}
cap(no_heap)
fn @big(%x: u32) -> u32 {{
^entry:
    %a = stack.alloc [u8; 4096]
    ret %x
}}
; Same parameters, other result: never a target of the call below.
cap(no_heap)
fn @other(%x: u32) -> u64 {{
^entry:
    %a = stack.alloc [u8; 65536]
    %y = zext.u64 %x
    ret %y
}}
cap(no_heap)
fn @via(%p: fnptr<(u32) -> u32, cap(no_heap)>) -> u32 {{
^entry:
    %a = stack.alloc [u8; 8]
    %one = const u32 1
    %r = call_indirect %p(%one)
    ret %r
}}
cap(no_heap)
entry
fn @main() -> unit {{
^entry:
    %s = func.addr @small
    %b = func.addr @big
    %o = func.addr @other
    %r = call @via(%s)
    ret
}}
",
            if small_calls_back {
                "%p = func.addr @small\n    %r = call @via(%p)\n    ret %r"
            } else {
                "ret %x"
            }
        )
    };
    let m = parse(&src(false)).unwrap();
    let report = check(&m).unwrap_or_else(|e| panic!("{e:?}"));
    let bound = |f: &str| report.stack_bounds.iter().find(|(n, _)| n == f).unwrap().1;
    assert_eq!(bound("@via"), 8 + 4096);
    assert_eq!(bound("@main"), 8 + 4096);
    let e = errors(&src(true));
    assert!(e.contains("unbounded recursion"), "{e}");
}

/// RFC-0003 decision 13 through a pointer: `nonblocking` code cannot reach a blocking extern
/// by calling an address-taken function.
#[test]
fn nonblocking_follows_pointers() {
    let src = "onuri.ir 0
extern fn @net_wait() -> unit
fn @blocks() -> unit {
^entry:
    call_extern @net_wait()
    ret
}
cap(nonblocking)
fn @poll(%p: fnptr<() -> unit>) -> unit {
^entry:
    call_indirect %p()
    ret
}
entry
fn @main() -> unit {
^entry:
    %p = func.addr @blocks
    call @poll(%p)
    ret
}
";
    let e = errors(src);
    assert!(e.contains("blocking extern `@net_wait`"), "{e}");
}

/// A pointer is followed for interrupt reachability too (E8): a global that an interrupt
/// handler touches through a pointer is shared with main.
#[test]
fn interrupt_reachability_follows_pointers() {
    let src = "onuri.ir 0
global @g: u32 = 0
fn @touch() -> unit {
^entry:
    %p = global.addr @g
    %one = const u32 1
    store %p, %one
    ret
}
handler(interrupt(1))
fn @irq() -> unit {
^entry:
    %f = func.addr @touch
    call_indirect %f()
    ret
}
entry
fn @main() -> unit {
^entry:
    call @touch()
    ret
}
";
    let e = errors(src);
    assert!(e.contains("shared between interrupt and main code"), "{e}");
}

#[test]
fn a_null_pointer_reaches_no_function() {
    let src = "onuri.ir 0
entry
fn @main() -> unit {
^entry:
    %n = fnptr.null fnptr<() -> unit>
    call_indirect %n()
    ret
}
";
    let e = run(src).unwrap_err();
    assert!(e.contains("points at no function"), "{e}");
}
