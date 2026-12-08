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
        ui_thread: false,
        src: Default::default(),
    }));
    assert_eq!(
        f.params[0].1,
        Ty::FnPtr(Box::new(FnSig {
            params: vec![U32, inner.clone()],
            ret: U32,
            no_heap: true,
            ui_thread: false,
            src: Default::default(),
        }))
    );
    assert_eq!(
        f.params[1].1,
        Ty::FnPtr(Box::new(FnSig {
            params: vec![],
            ret: Ty::Unit,
            no_heap: false,
            ui_thread: false,
            src: Default::default(),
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
        errors(&export).contains("an export or address-taken function has a `cap(no_heap)`"),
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

// ---------------------------------------------------------------- fix attempt 1 of #128

/// The functions the review's programs share: `@nh` is `no_heap`, `@plain` allocates, `@two`
/// takes two arguments, `@blocks` calls a blocking extern.
const DEFS: &str = "onuri.ir 0
extern fn @output(u32) -> unit
extern fn @net_wait() -> unit
cap(no_heap)
fn @nh(%x: u32) -> u32 {
^entry:
    ret %x
}
fn @plain(%x: u32) -> u32 {
^entry:
    %p = heap.alloc u32
    heap.free %p
    ret %x
}
fn @two(%x: u32, %y: u32) -> u32 {
^entry:
    ret %x
}
fn @blocks() -> unit {
^entry:
    call_extern @net_wait()
    ret
}
";

fn with_defs(rest: &str) -> String {
    format!("{DEFS}{rest}")
}

/// B1: a plain pointer laundered into a `no_heap` type through `ret`.
#[test]
fn b1_ret_keeps_the_pointer_type() {
    let src = with_defs(
        "fn @launder(%p: fnptr<(u32) -> u32>) -> fnptr<(u32) -> u32, cap(no_heap)> {
^entry:
    ret %p
}
cap(no_heap)
fn @use(%p: fnptr<(u32) -> u32, cap(no_heap)>) -> u32 {
^entry:
    %one = const u32 1
    %r = call_indirect %p(%one)
    ret %r
}
entry
fn @main() -> unit {
^entry:
    %p = func.addr @plain
    %q = call @launder(%p)
    %r = call @use(%q)
    ret
}
",
    );
    let e = errors(&src);
    assert!(
        e.contains("ret %p: fnptr<(u32) -> u32> where fnptr<(u32) -> u32, cap(no_heap)>"),
        "{e}"
    );
    // Dropping the promise through `ret` is the allowed direction.
    let ok = with_defs(
        "fn @drop(%p: fnptr<(u32) -> u32, cap(no_heap)>) -> fnptr<(u32) -> u32> {
^entry:
    ret %p
}
entry
fn @main() -> unit {
^entry:
    %p = func.addr @nh
    %q = call @drop(%p)
    ret
}
",
    );
    assert_eq!(errors(&ok), "");
}

/// B2: the same laundering through a block argument (`br`, `cond_br`, `switch`).
#[test]
fn b2_block_arguments_keep_the_pointer_type() {
    let src = with_defs(
        "cap(no_heap)
fn @use(%p: fnptr<(u32) -> u32>) -> u32 {
^entry:
    br ^b(%p)
^b(%q: fnptr<(u32) -> u32, cap(no_heap)>):
    %one = const u32 1
    %r = call_indirect %q(%one)
    ret %r
}
entry
fn @main() -> unit {
^entry:
    ret
}
",
    );
    let e = errors(&src);
    assert!(e.contains("block argument %p to ^b(%q)"), "{e}");
    for term in [
        "%c = const bool true\n    cond_br %c, ^b(%p), ^b(%p)",
        "%k = const u32 0\n    switch %k, ^b(%p), 1: ^b(%p)",
    ] {
        let e = errors(&src.replace("br ^b(%p)", term));
        assert!(e.contains("block argument %p to ^b(%q)"), "{term}: {e}");
    }
}

/// B3: a pointer stored as another signature and loaded back, so `call_indirect` would call
/// `@two` through a one-argument type that `indirect_targets` never matches with it (the E3
/// bound misses it, a recursion through it goes unseen).
#[test]
fn b3_store_keeps_the_pointer_type() {
    let src = with_defs(
        "entry
fn @main() -> unit {
^entry:
    %s = stack.alloc fnptr<(u32) -> u32>
    %p = func.addr @two
    store %s, %p
    %q = load %s
    %one = const u32 1
    %r = call_indirect %q(%one)
    ret
}
",
    );
    let e = errors(&src);
    assert!(
        e.contains("store to %s: fnptr<(u32, u32) -> u32> where fnptr<(u32) -> u32>"),
        "{e}"
    );
    // Through an array element and an integer slot as well.
    let field = with_defs(
        "entry
fn @main() -> unit {
^entry:
    %s = stack.alloc [fnptr<(u32) -> u32>; 2]
    %i = const u32 1
    %f = elem.addr %s, %i
    %p = func.addr @two
    store %f, %p
    ret
}
",
    );
    assert!(errors(&field).contains("store to %f"), "{}", errors(&field));
    let int = with_defs(
        "entry
fn @main() -> unit {
^entry:
    %s = stack.alloc u64
    %p = func.addr @two
    store %s, %p
    ret
}
",
    );
    assert!(errors(&int).contains("store to %s"), "{}", errors(&int));
    // `copy.bytes` between memory of different pointer types.
    let copy = with_defs(
        "entry
fn @main() -> unit {
^entry:
    %a = stack.alloc fnptr<(u32) -> u32>
    %b = stack.alloc fnptr<(u32, u32) -> u32>
    %n = const u32 1
    copy.bytes %a, %b, %n
    ret
}
",
    );
    assert!(
        errors(&copy).contains("copy.bytes %b to %a"),
        "{}",
        errors(&copy)
    );
}

/// B4: a pointer whose arity changes on the way (the interpreter and a64 would disagree).
#[test]
fn b4_arity_never_changes() {
    let src = with_defs(
        "entry
fn @main() -> unit {
^entry:
    %p = func.addr @nh
    br ^b(%p)
^b(%q: fnptr<(u32, u32) -> u32>):
    %one = const u32 1
    %r = call_indirect %q(%one, %one)
    ret
}
",
    );
    let e = errors(&src);
    assert!(e.contains("block argument %p to ^b(%q)"), "{e}");
}

/// The `nonblocking` hole: a pointer to a blocking function stored in a slot of another type
/// and called from async code, which the reachability rule would not follow.
#[test]
fn nonblocking_hole_through_memory_is_closed() {
    let src = with_defs(
        "cap(nonblocking)
fn @poll(%s: ptr<fnptr<(u32) -> unit>, private>) -> unit {
^entry:
    %q = load %s
    %z = const u32 0
    call_indirect %q(%z)
    ret
}
entry
fn @main() -> unit {
^entry:
    %s = stack.alloc fnptr<(u32) -> unit>
    %p = func.addr @blocks
    store %s, %p
    call @poll(%s)
    ret
}
",
    );
    let e = errors(&src);
    assert!(e.contains("store to %s"), "{e}");
    // With the pointer's own type, the reachability rule follows it.
    let typed = src
        .replace(
            "ptr<fnptr<(u32) -> unit>, private>",
            "ptr<fnptr<() -> unit>, private>",
        )
        .replace(
            "stack.alloc fnptr<(u32) -> unit>",
            "stack.alloc fnptr<() -> unit>",
        )
        .replace(
            "    %z = const u32 0\n    call_indirect %q(%z)",
            "    call_indirect %q()",
        );
    let e = errors(&typed);
    assert!(e.contains("blocking extern `@net_wait`"), "{e}");
}

#[test]
fn globals_hold_no_function_pointer() {
    for t in [
        "fnptr<() -> unit>",
        "[fnptr<() -> unit>; 2]",
        "[[fnptr<(u32) -> u32, cap(no_heap)>; 2]; 2]",
    ] {
        let src = format!(
            "onuri.ir 0\nglobal @g: {t} = 0\nentry\nfn @main() -> unit {{\n^entry:\n    ret\n}}\n"
        );
        let e = errors(&src);
        assert!(e.contains("may not hold a function pointer"), "{t}: {e}");
    }
}

/// An address-taken function is a foreign entry: its signature may not hold a `no_heap`
/// pointer type either.
#[test]
fn address_taken_signatures_hold_no_no_heap_pointer() {
    let src = "onuri.ir 0
fn @cb(%f: fnptr<(u32) -> u32, cap(no_heap)>) -> unit {
^entry:
    ret
}
entry
fn @main() -> unit {
^entry:
    %p = func.addr @cb
    ret
}
";
    assert!(
        errors(src).contains("an export or address-taken function has a `cap(no_heap)`"),
        "{}",
        errors(src)
    );
}

/// A7 through pointers: a `ui_thread` function's address has a `cap(ui_thread)` type and never
/// converts to a plain one, so it cannot be handed to code that runs it on another thread
/// (the review's `spawn(cb)` program).
#[test]
fn ui_thread_functions_have_only_ui_thread_pointers() {
    let spawn = "onuri.ir 0
global @counter: u32 = 0
extern fn @spawn(fnptr<() -> unit>) -> unit
cap(ui_thread)
fn @cb() -> unit {
^entry:
    %g = global.addr @counter
    %v = load %g
    %one = const u32 1
    %w = add.wrap %v, %one
    store %g, %w
    ret
}
entry
fn @main() -> unit {
^entry:
    %p = func.addr @cb
    call_extern @spawn(%p)
    ret
}
";
    let e = errors(spawn);
    assert!(
        e.contains(
            "argument 0 (%p) is fnptr<() -> unit, cap(ui_thread)>, the parameter is fnptr<() -> unit>"
        ),
        "{e}"
    );
    let m = parse(spawn).unwrap();
    assert!(m.func("@cb").unwrap().sig().ui_thread);
    // A plain function may stand behind a ui_thread pointer (the demand is only added).
    let widen = "onuri.ir 0
fn @any() -> unit {
^entry:
    ret
}
cap(ui_thread)
fn @run(%p: fnptr<() -> unit, cap(ui_thread)>) -> unit {
^entry:
    call_indirect %p()
    ret
}
cap(ui_thread)
fn @main_ui() -> unit {
^entry:
    %p = func.addr @any
    call @run(%p)
    ret
}
";
    assert_eq!(errors(widen), "");
    // Only ui_thread code calls a ui_thread pointer.
    let e = errors(&widen.replace("cap(ui_thread)\nfn @run", "fn @run"));
    assert!(
        e.contains("a `cap(ui_thread)` pointer, from code that is not `cap(ui_thread)`"),
        "{e}"
    );
    // Both capabilities parse, in this order only.
    let both = "onuri.ir 0\nfn @f(%p: fnptr<() -> unit, cap(no_heap), cap(ui_thread)>) -> unit {\n^entry:\n    ret\n}\n";
    let m = parse(both).unwrap();
    assert!(matches!(&m.fns[0].params[0].1, Ty::FnPtr(s) if s.no_heap && s.ui_thread));
    assert!(
        parse(&both.replace(
            "cap(no_heap), cap(ui_thread)",
            "cap(ui_thread), cap(no_heap)"
        ))
        .is_err()
    );
}

/// An address-taken function that is not `ui_thread` may run on any thread when foreign code
/// can get its pointer (here through an extern's parameter), so it is a root of the thread
/// rule; a `ui_thread` one is not, and neither is one whose pointer never leaves the program
/// (review of #128, H2).
#[test]
fn address_taken_functions_are_any_thread_roots() {
    let src = |ui: bool, route: bool| {
        let cap = if ui { ", cap(ui_thread)" } else { "" };
        format!(
            "onuri.ir 0
global @counter: u32 = 0
{}{}fn @cb() -> unit {{
^entry:
    %g = global.addr @counter
    %v = load %g
    %one = const u32 1
    %w = add.wrap %v, %one
    store %g, %w
    ret
}}
entry
fn @main() -> unit {{
^entry:
    %p = func.addr @cb
{}    %g = global.addr @counter
    %v = load %g
    ret
}}
",
            if route {
                format!("extern fn @register(fnptr<() -> unit{cap}>) -> unit\n")
            } else {
                String::new()
            },
            if ui { "cap(ui_thread)\n" } else { "" },
            if route {
                "    call_extern @register(%p)\n"
            } else {
                ""
            },
        )
    };
    let m = parse(&src(false, true)).unwrap();
    check(&m).unwrap_or_else(|e| panic!("{e:?}"));
    let e = onuri_interp::check::threads(&m, false).unwrap_err();
    assert!(
        e.iter().any(|d| d
            .extra
            .contains(&("rule", "thread_shared_global".into()))
            && d.msg
                .contains("reached from `@cb`, whose address reaches foreign code through extern `@register`")),
        "{e:?}"
    );
    // One thread (Wasm, the interpreter): no rule.
    assert!(onuri_interp::check::threads(&m, true).is_ok());
    // A pointer that never leaves the program: the callback runs on the caller's thread.
    let m = parse(&src(false, false)).unwrap();
    check(&m).unwrap_or_else(|e| panic!("{e:?}"));
    onuri_interp::check::threads(&m, false).unwrap_or_else(|e| panic!("{e:?}"));
    // A ui_thread callback is main context even when C holds it.
    let m = parse(&src(true, true)).unwrap();
    check(&m).unwrap_or_else(|e| panic!("{e:?}"));
    onuri_interp::check::threads(&m, false).unwrap_or_else(|e| panic!("{e:?}"));
    // In a C library every address-taken function counts.
    let mut m = parse(&src(false, false)).unwrap();
    m.c_library = true;
    let e = onuri_interp::check::threads(&m, false).unwrap_err();
    assert!(
        e.iter().any(|d| d.msg.contains("is in a C library")),
        "{e:?}"
    );
}

/// H1 of the review of #128: a capability relabel through struct memory. `elem.addr` on a
/// pointer to one field steps into the next field, so a plain function pointer stored there
/// is loaded as `cap(no_heap)` and called from `no_heap` code. IR text has no struct types, so
/// the struct is put in with the Rust API.
#[test]
fn h1_no_step_out_of_a_field() {
    let plain = Ty::FnPtr(Box::new(FnSig {
        params: vec![],
        ret: Ty::Unit,
        no_heap: false,
        ui_thread: false,
        src: Default::default(),
    }));
    let nh = Ty::FnPtr(Box::new(FnSig {
        params: vec![],
        ret: Ty::Unit,
        no_heap: true,
        ui_thread: false,
        src: Default::default(),
    }));
    let u64t = Ty::Int {
        signed: false,
        bits: 64,
    };
    // `[u8; 7]` stands for the struct in the text; `@run` is the reviewer's program.
    let run = "onuri.ir 0
fn @allocs() -> unit {
^entry:
    %p = heap.alloc u32
    heap.free %p
    ret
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
    %f0 = field.addr %s, 0
    %one = const u32 1
    %next = elem.addr %f0, %one
    %p = func.addr @allocs
    store %next, %p
    call @run(%s)
    ret
}
";
    let with_struct = |src: &str, fields: Vec<Ty>| {
        let mut m = parse(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
        let st = Ty::Struct("Cb".into(), fields);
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
                if let onuri_interp::ir::Op::StackAlloc(t) = &mut i.op {
                    fix(t);
                }
            }
        }
        m
    };
    let errs = |m: &onuri_interp::ir::Module| match check(m) {
        Ok(_) => String::new(),
        Err(e) => e.iter().map(|d| d.to_json()).collect::<Vec<_>>().join("\n"),
    };
    // { plain fn, no_heap fn }: the plain pointer is stored one element past field 0.
    let m = with_struct(run, vec![plain.clone(), nh.clone()]);
    let e = errs(&m);
    assert!(
        e.contains("elem.addr %f0, %one: `%f0` points at one object or field"),
        "{e}"
    );
    // { u64, no_heap fn }: an integer written over the pointer the same way.
    let int_src = run.replace("    %p = func.addr @allocs\n", "    %p = const u64 4096\n");
    let m = with_struct(&int_src, vec![u64t.clone(), nh.clone()]);
    let e = errs(&m);
    assert!(
        e.contains("elem.addr %f0, %one: `%f0` points at one object or field"),
        "{e}"
    );
    // { [plain fn; 1], no_heap fn }: an index past the array field reaches the next field.
    let arr = Ty::Array(Box::new(plain.clone()), 1);
    let m = with_struct(run, vec![arr.clone(), nh.clone()]);
    let e = errs(&m);
    assert!(
        e.contains("needs a constant index below 1 or a dominating bounds.check"),
        "{e}"
    );
    // The same index after a bounds.check against the length: accepted (it traps at run time).
    let checked = run.replace(
        "    %next = elem.addr %f0, %one\n",
        "    %len = const u32 1\n    bounds.check %one, %len\n    %next = elem.addr %f0, %one\n",
    );
    let m = with_struct(&checked, vec![arr, nh.clone()]);
    let e = errs(&m);
    assert!(!e.contains("elem.addr"), "{e}");
    // copy.bytes past a field.
    let copy = run.replace(
        "    %next = elem.addr %f0, %one\n    %p = func.addr @allocs\n    store %next, %p\n",
        "    %t = stack.alloc [u8; 7]\n    %t0 = field.addr %t, 0\n    %two = const u32 2\n    copy.bytes %f0, %t0, %two\n",
    );
    let m = with_struct(&copy, vec![plain, nh]);
    let e = errs(&m);
    assert!(e.contains("copy.bytes %f0, %t0, %two"), "{e}");
}

/// Issue #228: `for g in &s.cbs` over an array of function pointers that is a struct field
/// next to a function-pointer field `f`. The frontend gives `%q = elem.addr %cbs, 0` and, in
/// the loop, `bounds.check %i, %len` (`%len` the constant 2) before `elem.addr %q, %i`; the
/// verifier reads that step as the index `0 + i` into `[fnptr; 2]`. Each mutation below breaks
/// one part of that evidence and must still be refused.
const FIELD_FOR: &str = "
struct S { cbs: [fn(u32) -> u32; 2], f: fn(u32) -> u32, n: u32 }
fn dbl(x: u32) -> u32 { return x * 2; }
fn inc(x: u32) -> u32 { return x + 1; }
#[entry]
fn main() -> u32 {
    let s = S { cbs: [dbl, inc], f: dbl, n: 3 };
    var t: u32 = s.n;
    for g in &s.cbs { t = g(t); }
    return t;
}
";

/// Where #228's loop lies in `@main`: (block, position) of `bounds.check`; the step follows it.
fn field_for_parts(m: &onuri_interp::ir::Module) -> (usize, usize) {
    use onuri_interp::ir::Op;
    let f = m.fns.iter().find(|f| f.name == "@main").unwrap();
    for (b, bl) in f.blocks.iter().enumerate() {
        for (k, i) in bl.insts.iter().enumerate() {
            if matches!(i.op, Op::BoundsCheck(..)) {
                assert!(matches!(bl.insts[k + 1].op, Op::ElemAddr(..)), "{bl:?}");
                return (b, k);
            }
        }
    }
    panic!("no bounds.check in @main");
}

#[test]
fn a_step_over_a_function_pointer_array_field_needs_its_bound() {
    use onuri_interp::front::{Candidate, compile_with};
    use onuri_interp::ir::{Inst, Lit, Module, Op};
    let base = compile_with(FIELD_FOR, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let errs = |m: &Module| match check(m) {
        Ok(_) => String::new(),
        Err(e) => e.iter().map(|d| d.to_json()).collect::<Vec<_>>().join("\n"),
    };
    let ret = |m: &Module| {
        let mut vm = Machine::new(m, TaskHost::new(vec![])).map_err(|d| d.to_json())?;
        vm.run_entry()
            .map(|o| format!("{o:?}"))
            .map_err(|d| d.to_json())
    };
    // The issue's program: accepted, and 3 * 2 + 1.
    assert_eq!(errs(&base), "");
    assert!(ret(&base).unwrap().contains("v: 7"), "{:?}", ret(&base));
    let (lb, lk) = field_for_parts(&base);
    let main = base.fns.iter().position(|f| f.name == "@main").unwrap();
    // `%name = const u32 v`, put at the top of the entry block.
    let konst = |m: &mut Module, name: &str, v: i128| {
        m.fns[main].blocks[0].insts.insert(
            0,
            Inst {
                dest: Some(name.into()),
                op: Op::Const(U32, Lit::Int(v)),
                line: 0,
            },
        );
    };
    let step = |m: &Module| match &m.fns[main].blocks[lb].insts[lk + 1].op {
        Op::ElemAddr(q, x) => (q.clone(), x.clone()),
        o => panic!("{o:?}"),
    };
    // The definition of `v` in `@main`.
    let def = |m: &mut Module, v: &str| -> (usize, usize) {
        for (b, bl) in m.fns[main].blocks.iter().enumerate() {
            if let Some(k) = bl.insts.iter().position(|i| i.dest.as_deref() == Some(v)) {
                return (b, k);
            }
        }
        panic!("{v} undefined");
    };
    let refused = "would reach the next field";
    let mutate = |what: &str, f: &dyn Fn(&mut Module), want: &str| {
        let mut m = base.clone();
        f(&mut m);
        let e = errs(&m);
        if want.is_empty() {
            assert_eq!(e, "", "{what}");
        } else {
            assert!(e.contains(want), "{what}: {e}");
        }
        m
    };
    // 1. No bounds.check: the step has no bound.
    mutate(
        "no bounds.check",
        &|m| {
            m.fns[main].blocks[lb].insts.remove(lk);
        },
        refused,
    );
    // 2. A bound one past the array's length.
    mutate(
        "bounds.check against 3",
        &|m| {
            if let Op::BoundsCheck(_, n) = &mut m.fns[main].blocks[lb].insts[lk].op {
                *n = "%three".into();
            }
            konst(m, "%three", 3);
        },
        refused,
    );
    // 3. The bounds.check guards another value (`i + 1`), not the step's index.
    mutate(
        "bounds.check of another value",
        &|m| {
            let (_, x) = step(m);
            let other = m.fns[main].blocks[lb].insts[..lk]
                .iter()
                .rev()
                .find_map(|i| match &i.op {
                    Op::Bin(_, _, a, _) if *a == x => i.dest.clone(),
                    _ => None,
                })
                .expect("i + 1");
            if let Op::BoundsCheck(i, _) = &mut m.fns[main].blocks[lb].insts[lk].op {
                *i = other;
            }
        },
        refused,
    );
    // 4. The bounds.check comes after the step, so it does not guard it.
    mutate(
        "bounds.check after the step",
        &|m| {
            let insts = &mut m.fns[main].blocks[lb].insts;
            insts.swap(lk, lk + 1);
        },
        refused,
    );
    // 5. The element pointer starts at index 1: `1 + i` reaches index 2, the field `f`.
    let start = |m: &mut Module, op: Op| {
        let (q, _) = step(m);
        let (b, k) = def(m, &q);
        let Op::ElemAddr(_, c) = m.fns[main].blocks[b].insts[k].op.clone() else {
            panic!()
        };
        let (b, k) = def(m, &c);
        m.fns[main].blocks[b].insts[k].op = op;
    };
    mutate(
        "start at index 1",
        &|m| start(m, Op::Const(U32, Lit::Int(1))),
        refused,
    );
    // ... unless the bound shrinks with it: then `1 + i < 2`, accepted, and the second
    // iteration traps at the bounds.check instead of reaching `f`.
    let shrunk = mutate(
        "start at index 1, bound 1",
        &|m| {
            start(m, Op::Const(U32, Lit::Int(1)));
            if let Op::BoundsCheck(_, n) = &mut m.fns[main].blocks[lb].insts[lk].op {
                *n = "%one_".into();
            }
            konst(m, "%one_", 1);
        },
        "",
    );
    let e = ret(&shrunk).unwrap_err();
    assert!(e.contains("out of bounds"), "{e}");
    // 6. A start index that is not a constant.
    mutate(
        "dynamic start index",
        &|m| {
            let n = m.fns[main]
                .blocks
                .iter()
                .flat_map(|b| &b.insts)
                .find_map(|i| match &i.op {
                    Op::Load(p) => Some((i.dest.clone().unwrap(), p.clone())),
                    _ => None,
                })
                .unwrap();
            start(m, Op::Load(n.1));
        },
        refused,
    );
    // 7. Not an array: the element-0 pointer of the single function-pointer field `f`, stepped
    //    as if it were the array (`for g in &s.f` with the types kept consistent).
    mutate(
        "step over a field that is not an array",
        &|m| {
            let (q, _) = step(m);
            let (b, k) = def(m, &q);
            let Op::ElemAddr(fa, _) = m.fns[main].blocks[b].insts[k].op.clone() else {
                panic!()
            };
            let (b, k) = def(m, &fa);
            let Op::FieldAddr(s, _) = m.fns[main].blocks[b].insts[k].op.clone() else {
                panic!()
            };
            m.fns[main].blocks[b].insts[k].op = Op::FieldAddr(s, 1);
        },
        refused,
    );
}

/// Issue #228 from source: what stays refused next to `for g in &s.cbs`.
#[test]
fn function_pointer_views_that_stay_refused() {
    use onuri_interp::front::{Candidate, compile_with};
    let head = "
struct S { cbs: [fn(u32) -> u32; 2], f: fn(u32) -> u32, n: u32 }
fn dbl(x: u32) -> u32 { return x * 2; }
fn inc(x: u32) -> u32 { return x + 1; }
";
    let outcome = |body: &str| {
        let src = format!("{head}{body}");
        match compile_with(&src, Candidate::A) {
            Err(d) => d.to_json(),
            Ok(m) => match check(&m) {
                Ok(_) => String::new(),
                Err(e) => e.iter().map(|d| d.to_json()).collect::<Vec<_>>().join("\n"),
            },
        }
    };
    let main = |stmt: &str| {
        format!(
            "#[entry]\nfn main() -> u32 {{\n    let s = S {{ cbs: [dbl, inc], f: dbl, n: 3 }};\n    var t: u32 = s.n;\n    {stmt}\n    return t;\n}}\n"
        )
    };
    // The issue's loop: accepted.
    assert_eq!(outcome(&main("for g in &s.cbs { t = g(t); }")), "");
    let cases: Vec<(&str, String, &str)> = vec![
        // Not an array: a single function-pointer field.
        (
            "non-array field",
            main("for g in &s.f { t = g(t); }"),
            "expected an array or a view",
        ),
        (
            "by value",
            main("for g in s.cbs { t = g(t); }"),
            "not_iterable",
        ),
        // A call through the element with the wrong signature.
        (
            "wrong argument",
            main("for g in &s.cbs { t = g(true); }"),
            "expected Int",
        ),
        (
            "wrong arity",
            main("for g in &s.cbs { t = g(t, t); }"),
            "takes 1 argument(s), got 2",
        ),
        // A `cap(no_heap)` function may not call through the plain pointers of the array.
        (
            "plain pointer in no_heap",
            format!(
                "#[cap(no_heap)] fn run(s: &S, t0: u32) -> u32 {{\n    var t: u32 = t0;\n    for g in &s.cbs {{ t = g(t); }}\n    return t;\n}}\n{}",
                main("t = run(&s, t);")
            ),
            "which is not `#[cap(no_heap)]`",
        ),
        // A slice parameter has no array this function can see: the step rule still refuses it.
        (
            "slice parameter",
            format!(
                "fn run(cbs: &[fn(u32) -> u32], t0: u32) -> u32 {{\n    var t: u32 = t0;\n    for g in cbs {{ t = g(t); }}\n    return t;\n}}\n{}",
                main("t = run(&s.cbs, t);")
            ),
            "would reach the next field",
        ),
    ];
    for (what, body, want) in cases {
        let e = outcome(&body);
        assert!(e.contains(want), "{what}: {e}");
    }
}

/// The `bounds.check` that bounds an index into an array of function pointers must dominate
/// the index's use across blocks, not only precede it in one block (review of #254). Each
/// shape is checked for the step of #228 (`elem.addr %q, %x` from `%q = elem.addr %a, 0`) and
/// for the direct index (`elem.addr %a, %x`). `%a` is a parameter, so it may lie inside a
/// struct, next to the field after it. Reviewer's IR (`r254/sibling.oir`, `otherbr.oir`,
/// `latch.oir`).
#[test]
fn a_bounds_check_guards_an_array_index_only_where_it_dominates() {
    let module = |body: &str, direct: bool| {
        let step = if direct {
            "elem.addr %a, %x"
        } else {
            "elem.addr %q, %x"
        };
        format!(
            "onuri.ir 0
fn @g(%a: ptr<[fnptr<(u32) -> u32>; 2], private>, %x: u32, %k: bool) -> u32 {{
^entry:
    %c = const u32 0
    %n = const u32 2
    %q = elem.addr %a, %c
{}
}}
",
            body.replace("STEP", step)
        )
    };
    let call = "    %p = STEP\n    %f = load %p\n    %r = call_indirect %f(%x)";
    let cases: Vec<(&str, String, bool)> = vec![
        // Controls: a check before the step in its block, and one in a dominating block.
        (
            "same block",
            format!("    bounds.check %x, %n\n{call}\n    ret %r"),
            true,
        ),
        (
            "dominating block",
            format!("    bounds.check %x, %n\n    br ^s\n^s:\n{call}\n    ret %r"),
            true,
        ),
        // The check in one arm of a diamond, the step at the join.
        (
            "diamond",
            format!(
                "    cond_br %k, ^l, ^r\n^l:\n    bounds.check %x, %n\n    br ^j\n^r:\n    br ^j\n^j:\n{call}\n    ret %r"
            ),
            false,
        ),
        // The check in one branch, the step in the other.
        (
            "other branch",
            format!(
                "    cond_br %k, ^l, ^r\n^l:\n    bounds.check %x, %n\n    ret %x\n^r:\n{call}\n    ret %r"
            ),
            false,
        ),
        // The step in the loop header, the check in the latch: the first iteration is unchecked.
        (
            "latch",
            format!(
                "    br ^h\n^h:\n{call}\n    br ^l\n^l:\n    bounds.check %x, %n\n    cond_br %k, ^h, ^e\n^e:\n    ret %r"
            ),
            false,
        ),
    ];
    for direct in [false, true] {
        let refused = if direct {
            "needs a constant index below 2 or a dominating bounds.check"
        } else {
            "would reach the next field"
        };
        for (what, body, ok) in &cases {
            let e = errors(&module(body, direct));
            if *ok {
                assert_eq!(e, "", "{what} (direct {direct})");
            } else {
                assert!(e.contains(refused), "{what} (direct {direct}): {e}");
            }
        }
    }
}

/// The general rule: only a pointer to an array element steps.
#[test]
fn only_element_pointers_step() {
    let src = |alloc: &str| {
        format!(
            "onuri.ir 0
entry
fn @main() -> unit {{
^entry:
    %s = {alloc}
    %one = const u32 1
    %q = elem.addr %s, %one
    ret
}}
"
        )
    };
    for bad in ["stack.alloc u64", "heap.alloc u32"] {
        let e = errors(&src(bad));
        assert!(e.contains("points at one object or field"), "{bad}: {e}");
    }
    for ok in ["stack.alloc [u64; 4]", "heap.alloc_n u64, %n"] {
        let s = src(ok).replace("^entry:\n", "^entry:\n    %n = const u64 4\n");
        assert_eq!(errors(&s), "", "{ok}");
    }
}

/// The `u64` escape of the round-3 review: a pointer stored to memory can be read back as an
/// integer and handed to foreign code with no `fnptr` type in sight, so in an executable a
/// function whose pointer type is stored to memory is an any-thread root (ADR-0022).
#[test]
fn a_pointer_stored_to_memory_makes_an_any_thread_root() {
    let src = "onuri.ir 0
global @counter: u32 = 0
fn @cb() -> unit {
^entry:
    %g = global.addr @counter
    %v = load %g
    %one = const u32 1
    %w = add.wrap %v, %one
    store %g, %w
    ret
}
entry
fn @main() -> unit {
^entry:
    %s = stack.alloc fnptr<() -> unit>
    %p = func.addr @cb
    store %s, %p
    %g = global.addr @counter
    %v = load %g
    ret
}
";
    let m = parse(src).unwrap();
    check(&m).unwrap_or_else(|e| panic!("{e:?}"));
    let e = onuri_interp::check::threads(&m, false).unwrap_err();
    assert!(
        e.iter().any(|d| d
            .msg
            .contains("whose address is stored to memory in `@main`")),
        "{e:?}"
    );
}

/// The interpreter's class check (ADR-0022): a `no_heap`-typed call whose pointer holds
/// null traps `fnptr_class`, as natively.
#[test]
fn a_null_class_checked_call_traps() {
    let src = "onuri.ir 0
cap(no_heap)
entry
fn @main() -> unit {
^entry:
    %n = fnptr.null fnptr<() -> unit, cap(no_heap)>
    call_indirect %n()
    ret
}
";
    let e = run(src).unwrap_err();
    assert!(
        e.contains("\"error\": \"trap\"") && e.contains("fnptr_class"),
        "{e}"
    );
}
