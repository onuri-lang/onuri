//! The verifier's type rules (spec/ir-v0.md section 8, ADR-0038): every value has a type and
//! every use of it is of that type. One accept/reject pair per rule. Before these rules the
//! interpreter (whose values carry their types) and the backends (whose values do not) gave
//! different results for the rejected programs, and nobody reported an error; the programs
//! are also in the adversarial corpus (`tests/adversarial/ir/ty_*.oir`).

use onuri_interp::check::{check, verify};
use onuri_interp::host::TaskHost;
use onuri_interp::interp::Machine;
use onuri_interp::ir::{Block, Func, Inst, Module, Op, Term, Ty};
use onuri_interp::parse::parse;

const HEAD: &str = "onuri.ir 0\nextern fn @output(u32) -> unit\nglobal @g: u32 = 0\n";

/// A module whose `@main` has this body (which ends with its own terminator).
fn main_fn(body: &str) -> String {
    format!("{HEAD}entry\nfn @main() -> unit {{\n^entry:\n{body}\n}}\n")
}

/// The verifier, `check` and `Machine::new` all reject `src` with a message containing `what`.
fn rejects(src: &str, what: &str) {
    let m = parse(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let errs = verify(&m).expect_err(what);
    assert!(
        errs.iter()
            .any(|d| d.kind == "verify" && d.msg.contains(what)),
        "{errs:?} does not mention `{what}`"
    );
    assert!(check(&m).is_err());
    assert!(Machine::new(&m, TaskHost::new(vec![])).is_err());
}

fn accepts(src: &str) {
    let m = parse(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    verify(&m).unwrap_or_else(|e| panic!("{e:?}\n{src}"));
}

/// The review's program: a `u32` 2 reaches a `bool` block parameter. The interpreter printed
/// [2, 0xfffffffd], x64, a64-sim and thumb [2, 3], wasm [2, 0].
#[test]
fn block_arguments_have_the_parameter_types() {
    let j = "^j(%b: bool):\n    %z = zext.u32 %b\n    call_extern @output(%z)\n    ret";
    rejects(
        &main_fn(&format!("    %two = const u32 2\n    br ^j(%two)\n{j}")),
        "block argument %two to ^j(%b): the value is u32, the parameter is bool",
    );
    accepts(&main_fn(&format!(
        "    %t = const bool true\n    br ^j(%t)\n{j}"
    )));
    // Every edge of `cond_br` and `switch`, each with its own arguments.
    rejects(
        &main_fn(&format!(
            "    %t = const bool true\n    %two = const u32 2\n    cond_br %t, ^j(%t), ^j(%two)\n{j}"
        )),
        "block argument %two to ^j(%b)",
    );
    rejects(
        &main_fn(&format!(
            "    %t = const bool true\n    %two = const u32 2\n    switch %two, ^j(%t), 1: ^j(%t), 2: ^j(%two)\n{j}"
        )),
        "block argument %two to ^j(%b)",
    );
    accepts(&main_fn(&format!(
        "    %t = const bool true\n    %two = const u32 2\n    switch %two, ^j(%t), 1: ^j(%t), 2: ^j(%t)\n{j}"
    )));
    // Width and signedness are part of the type.
    let k = "^k(%b: u8):\n    ret";
    rejects(
        &main_fn(&format!("    %x = const u64 4660\n    br ^k(%x)\n{k}")),
        "the value is u64, the parameter is u8",
    );
    rejects(
        &main_fn(&format!("    %x = const i8 -1\n    br ^k(%x)\n{k}")),
        "the value is i8, the parameter is u8",
    );
    // A pointer is not an integer, and the pointee is part of the type.
    let p = "^p(%q: ptr<u32, private>):\n    ret";
    rejects(
        &main_fn(&format!("    %x = const u64 4096\n    br ^p(%x)\n{p}")),
        "the value is u64, the parameter is ptr<u32, private>",
    );
    rejects(
        &main_fn(&format!("    %x = stack.alloc u8\n    br ^p(%x)\n{p}")),
        "the value is ptr<u8, private>, the parameter is ptr<u32, private>",
    );
    // Address spaces aside (CPU memory is flat; `cap(gpu)` checks spaces): as for calls.
    accepts(&main_fn(&format!(
        "    %x = global.addr @g\n    br ^p(%x)\n{p}"
    )));
    // Also on an edge no run takes.
    rejects(
        &main_fn(&format!(
            "    ret\n^dead:\n    %two = const u32 2\n    br ^j(%two)\n{j}"
        )),
        "block argument %two to ^j(%b)",
    );
}

#[test]
fn branches_name_a_block_and_pass_its_argument_count() {
    let j = "^j(%a: u32, %b: u32):\n    ret";
    rejects(
        &main_fn(&format!("    %x = const u32 1\n    br ^j(%x)\n{j}")),
        "branch to `^j`: the block takes 2 argument(s), got 1",
    );
    rejects(
        &main_fn(&format!("    %x = const u32 1\n    br ^j(%x, %x, %x)\n{j}")),
        "the block takes 2 argument(s), got 3",
    );
    accepts(&main_fn(&format!(
        "    %x = const u32 1\n    br ^j(%x, %x)\n{j}"
    )));
    rejects(
        &main_fn("    br ^nowhere"),
        "branch to `^nowhere`: no such block",
    );
}

#[test]
fn ret_gives_the_function_result_type() {
    let caller = "entry\nfn @main() -> unit {\n^entry:\n    %b = call @f()\n    ret\n}\n";
    let f =
        |ret: &str, body: &str| format!("{HEAD}fn @f() -> {ret} {{\n^entry:\n{body}\n}}\n{caller}");
    rejects(
        &f("bool", "    %two = const u32 2\n    ret %two"),
        "ret %two: the value is u32, the function returns bool",
    );
    accepts(&f("bool", "    %t = const bool true\n    ret %t"));
    rejects(
        &f("u32", "    ret"),
        "ret: the function returns u32, so `ret` needs a value",
    );
    rejects(
        &f("unit", "    %x = const u32 1\n    ret %x"),
        "ret %x: the value is u32, the function returns unit",
    );
    accepts(&f("unit", "    ret"));
    // The unit result of a call is a value of type `unit`.
    accepts(&format!(
        "{HEAD}fn @u() -> unit {{\n^entry:\n    ret\n}}\n{}",
        f("unit", "    %r = call @u()\n    ret %r")
            .strip_prefix(HEAD)
            .unwrap()
    ));
}

#[test]
fn cond_br_needs_a_bool() {
    rejects(
        &main_fn("    %two = const u32 2\n    cond_br %two, ^a, ^a\n^a:\n    ret"),
        "cond_br: needs a `bool`, got u32",
    );
    accepts(&main_fn(
        "    %t = const bool true\n    cond_br %t, ^a, ^a\n^a:\n    ret",
    ));
}

#[test]
fn store_writes_a_value_of_the_pointee_type() {
    let pre = "    %a = stack.alloc [u8; 4]\n    %i = const u32 0\n    %p = elem.addr %a, %i\n";
    rejects(
        &main_fn(&format!(
            "{pre}    %v = const u32 4660\n    store %p, %v\n    ret"
        )),
        "store: the value %v is u32, the pointer %p points at u8",
    );
    accepts(&main_fn(&format!(
        "{pre}    %v = const u8 7\n    store %p, %v\n    ret"
    )));
    rejects(
        &main_fn("    %b = stack.alloc bool\n    %two = const u32 2\n    store %b, %two\n    ret"),
        "store: the value %two is u32, the pointer %b points at bool",
    );
    // A pointer stored where a pointer to another type is kept.
    rejects(
        &main_fn(
            "    %s = stack.alloc ptr<u32, private>\n    %x = stack.alloc u8\n    store %s, %x\n    ret",
        ),
        "store: the value %x is ptr<u8, private>, the pointer %s points at ptr<u32, private>",
    );
    accepts(&main_fn(
        "    %s = stack.alloc ptr<u32, private>\n    %x = global.addr @g\n    store %s, %x\n    ret",
    ));
    // Not through an integer, and not a whole array at once.
    rejects(
        &main_fn("    %a = const u64 4096\n    %v = const u32 1\n    store %a, %v\n    ret"),
        "store: needs a pointer to one scalar",
    );
    rejects(
        &main_fn("    %a = stack.alloc [u32; 2]\n    %v = const u32 1\n    store %a, %v\n    ret"),
        "store: needs a pointer to one scalar",
    );
    // The atomic forms follow the same rule.
    rejects(
        &main_fn(
            "    %a = stack.alloc u32\n    %v = const u64 1\n    atomic.store %a, %v, seq_cst, system\n    ret",
        ),
        "atomic.store: the value %v is u64, the pointer %a points at u32",
    );
    rejects(
        &main_fn(
            "    %a = stack.alloc u32\n    %v = const u64 1\n    %o = atomic.rmw add %a, %v, seq_cst, system\n    ret",
        ),
        "atomic.rmw add: the value %v is u64, the pointer %a points at u32",
    );
    rejects(
        &main_fn(
            "    %a = stack.alloc bool\n    %v = const bool true\n    %o = atomic.rmw add %a, %v, seq_cst, system\n    ret",
        ),
        "atomic.rmw add: needs a pointer to an integer or a float",
    );
    accepts(&main_fn(
        "    %a = stack.alloc u32\n    %v = const u32 1\n    atomic.store %a, %v, seq_cst, system\n    %o = atomic.rmw add %a, %v, seq_cst, system\n    %l = atomic.load %a, seq_cst, system\n    call_extern @output(%l)\n    ret",
    ));
}

#[test]
fn load_reads_one_scalar_through_a_pointer() {
    rejects(
        &main_fn("    %a = const u64 4096\n    %x = load %a\n    ret"),
        "load: needs a pointer to one scalar",
    );
    rejects(
        &main_fn("    %a = stack.alloc [u32; 2]\n    %x = load %a\n    ret"),
        "load: needs a pointer to one scalar",
    );
    rejects(
        &main_fn("    %a = const u64 4096\n    %x = atomic.load %a, seq_cst, system\n    ret"),
        "atomic.load: needs a pointer to one scalar",
    );
    accepts(&main_fn(
        "    %a = stack.alloc u32\n    %v = const u32 1\n    store %a, %v\n    %x = load %a\n    call_extern @output(%x)\n    ret",
    ));
}

/// A whole struct is not one value: `load` read its first slot on the interpreter and a
/// backend would read its bytes. Struct types have no text form, so the module is built here.
#[test]
fn load_and_store_of_a_whole_struct() {
    let u32t = Ty::Int {
        signed: false,
        bits: 32,
    };
    let s = Ty::Struct("S".into(), vec![u32t.clone(), u32t.clone()]);
    let inst = |dest: Option<&str>, op| Inst {
        dest: dest.map(str::to_string),
        op,
        line: 1,
    };
    let module = |body: Vec<Inst>| Module {
        fns: vec![Func {
            name: "@main".into(),
            params: vec![],
            ret: Ty::Unit,
            attrs: Default::default(),
            blocks: vec![Block {
                label: "entry".into(),
                params: vec![],
                insts: body,
                term: Term::Ret(None),
                term_line: 2,
            }],
            line: 1,
        }],
        ..Default::default()
    };
    let bad = module(vec![
        inst(Some("%a"), Op::StackAlloc(s.clone())),
        inst(Some("%b"), Op::StackAlloc(s.clone())),
        inst(Some("%v"), Op::Load("%a".into())),
        inst(None, Op::Store("%b".into(), "%v".into())),
    ]);
    let errs = verify(&bad).unwrap_err();
    assert!(
        errs.iter()
            .any(|d| d.msg.contains("load: needs a pointer to one scalar")),
        "{errs:?}"
    );
    let good = module(vec![
        inst(Some("%a"), Op::StackAlloc(s.clone())),
        inst(Some("%f"), Op::FieldAddr("%a".into(), 1)),
        inst(Some("%k"), Op::Const(u32t, onuri_interp::ir::Lit::Int(1))),
        inst(None, Op::Store("%f".into(), "%k".into())),
        inst(Some("%v"), Op::Load("%f".into())),
    ]);
    verify(&good).unwrap();
}

#[test]
fn volatile_pointers_only_through_volatile_instructions() {
    let pre = "    %a = const u64 1073807360\n    %p = inttoptr %a, ptr<volatile u32, private>\n    %one = const u32 1\n";
    rejects(
        &main_fn(&format!("{pre}    store %p, %one\n    ret")),
        "store: ptr<volatile u32, private> is volatile",
    );
    rejects(
        &main_fn(&format!("{pre}    %x = load %p\n    ret")),
        "load: ptr<volatile u32, private> is volatile",
    );
    rejects(
        &main_fn(&format!(
            "{pre}    %b = const u8 1\n    volatile.store %p, %b\n    ret"
        )),
        "volatile.store: the value %b is u8, the pointer %p points at u32",
    );
    rejects(
        &main_fn("    %s = stack.alloc u32\n    %x = volatile.load %s\n    ret"),
        "volatile.load: needs a pointer to a volatile integer, got ptr<u32, private>",
    );
    rejects(
        &main_fn(
            "    %s = stack.alloc u32\n    %one = const u32 1\n    volatile.store %s, %one\n    ret",
        ),
        "volatile.store: needs a pointer to a volatile integer",
    );
    accepts(&main_fn(&format!(
        "{pre}    volatile.store %p, %one\n    %x = volatile.load %p\n    call_extern @output(%x)\n    ret"
    )));
}

#[test]
fn integer_operations_take_two_operands_of_one_type() {
    let two = |a: &str, b: &str, op: &str| {
        main_fn(&format!(
            "    %a = const {a}\n    %b = const {b}\n    %c = {op} %a, %b\n    ret"
        ))
    };
    rejects(
        &two("u32 1", "u64 1", "add.wrap"),
        "add: needs two operands of one integer type, got u32 and u64",
    );
    rejects(
        &two("i32 1", "u32 1", "sub.trap"),
        "sub: needs two operands of one integer type, got i32 and u32",
    );
    rejects(
        &two("u64 1", "u32 1", "shl"),
        "shl: needs two operands of one integer type, got u64 and u32",
    );
    rejects(
        &two("bool true", "bool true", "add.wrap"),
        "add: needs two operands of one integer type, got bool and bool",
    );
    rejects(
        &two("f32 1.0", "f32 1.0", "mul.wrap"),
        "mul: needs two operands of one integer type, got f32 and f32",
    );
    rejects(
        &two("bool true", "u32 1", "and"),
        "and: needs two operands of one integer type or two `bool`s, got bool and u32",
    );
    rejects(
        &main_fn(
            "    %p = stack.alloc u32\n    %k = const u64 0\n    %q = add.wrap %p, %k\n    ret",
        ),
        "add: needs two operands of one integer type, got ptr<u32, private> and u64",
    );
    for op in [
        "add.wrap", "sub.trap", "mul.wrap", "div.trap", "rem.wrap", "and", "or", "xor",
    ] {
        accepts(&two("i16 3", "i16 2", op));
    }
    accepts(&two("u64 1", "u64 1", "shl"));
    accepts(&two("i8 1", "i8 1", "shr"));
    for op in ["and", "or", "xor"] {
        accepts(&two("bool true", "bool false", op));
    }
    rejects(
        &main_fn("    %a = const f64 1.5\n    %c = not %a\n    ret"),
        "not: needs an integer or a `bool`, got f64",
    );
    accepts(&main_fn(
        "    %a = const bool true\n    %c = not %a\n    %b = const u8 1\n    %d = not %b\n    ret",
    ));
}

#[test]
fn comparisons_take_two_operands_of_one_type() {
    let two = |a: &str, b: &str, op: &str| {
        main_fn(&format!(
            "    %a = const {a}\n    %b = const {b}\n    %c = {op} %a, %b\n    ret"
        ))
    };
    rejects(
        &two("i32 -1", "u32 1", "lt"),
        "lt: needs two integers or two floats of one type (`eq`/`ne` also two `bool`s), got i32 and u32",
    );
    rejects(&two("u8 1", "u32 1", "eq"), "got u8 and u32");
    rejects(&two("f32 1.0", "f64 1.0", "le"), "got f32 and f64");
    rejects(&two("bool false", "bool true", "lt"), "got bool and bool");
    rejects(
        &main_fn("    %p = stack.alloc u32\n    %c = eq %p, %p\n    ret"),
        "got ptr<u32, private> and ptr<u32, private>",
    );
    for op in ["eq", "ne", "lt", "le", "gt", "ge"] {
        accepts(&two("i32 -1", "i32 1", op));
        accepts(&two("f64 0.5", "f64 1.0", op));
    }
    accepts(&two("bool false", "bool true", "eq"));
    accepts(&two("bool false", "bool true", "ne"));
}

#[test]
fn float_operations_take_floats_of_one_width() {
    let two = |a: &str, b: &str, op: &str| {
        main_fn(&format!(
            "    %a = const {a}\n    %b = const {b}\n    %c = {op} %a, %b\n    ret"
        ))
    };
    rejects(
        &two("f32 1.5", "f64 2.25", "fadd"),
        "fadd: needs two floats of one type, got f32 and f64",
    );
    rejects(
        &two("u32 1", "u32 1", "fmul"),
        "fmul: needs two floats of one type, got u32 and u32",
    );
    for op in ["fadd", "fsub", "fmul", "fdiv"] {
        accepts(&two("f32 1.5", "f32 2.25", op));
    }
    rejects(
        &main_fn("    %a = const u32 1\n    %c = fneg %a\n    ret"),
        "fneg: needs a float, got u32",
    );
    accepts(&main_fn(
        "    %a = const f64 1.0\n    %c = fneg %a\n    ret",
    ));
}

#[test]
fn conversions_take_the_kinds_they_convert() {
    let one =
        |a: &str, op: &str| main_fn(&format!("    %a = const {a}\n    %c = {op} %a\n    ret"));
    rejects(
        &one("f32 1.0", "zext.u32"),
        "zext.u32: converts an integer or a `bool` to an integer type, got f32",
    );
    rejects(
        &main_fn("    %a = stack.alloc u32\n    %c = trunc.u32 %a\n    ret"),
        "trunc.u32: converts an integer or a `bool` to an integer type, got ptr<u32, private>",
    );
    rejects(
        &one("u8 1", "zext.f32"),
        "zext.f32: converts an integer or a `bool` to an integer type",
    );
    accepts(&one("bool true", "zext.u32"));
    accepts(&one("u64 1", "trunc.u8"));
    rejects(
        &one("u64 4294967298", "fcvt.u32"),
        "fcvt.u32: converts between a float and an integer or between floats, got u64",
    );
    rejects(&one("bool true", "fcvt.f32"), "fcvt.f32: converts");
    accepts(&one("u64 1", "fcvt.f32"));
    accepts(&one("f64 1.0", "fcvt.f32"));
    accepts(&one("f32 1.0", "fcvt.i16"));
    rejects(
        &main_fn(
            "    %a = const bool true\n    %p = inttoptr %a, ptr<volatile u32, private>\n    ret",
        ),
        "inttoptr: makes a pointer type from an integer, got bool",
    );
    rejects(
        &main_fn("    %a = const u64 1\n    %p = inttoptr %a, u32\n    ret"),
        "inttoptr: makes a pointer type from an integer, got u64 to u32",
    );
    accepts(&main_fn(
        "    %a = const u64 1073807360\n    %p = inttoptr %a, ptr<volatile u32, private>\n    ret",
    ));
}

#[test]
fn constants_are_literals_of_their_type() {
    let c = |t: &str| main_fn(&format!("    %a = const {t}\n    ret"));
    rejects(
        &c("u8 300"),
        "const u8: `300` is not a literal of that type",
    );
    rejects(&c("u8 -1"), "const u8: `-1` is not a literal of that type");
    rejects(
        &c("i8 128"),
        "const i8: `128` is not a literal of that type",
    );
    rejects(
        &c("bool 2"),
        "const bool: `2` is not a literal of that type",
    );
    rejects(
        &c("u32 true"),
        "const u32: `true` is not a literal of that type",
    );
    rejects(
        &c("u32 1.5"),
        "const u32: `1.5` is not a literal of that type",
    );
    rejects(
        &c("unit 0"),
        "const unit: `0` is not a literal of that type",
    );
    for ok in [
        "u8 255",
        "i8 -128",
        "bool false",
        "f32 1.5",
        "f64 3",
        "u64 18446744073709551615",
    ] {
        accepts(&c(ok));
    }
}

#[test]
fn global_initializers_are_literals_of_their_type() {
    let g = |decl: &str| {
        format!("onuri.ir 0\n{decl}\nentry\nfn @main() -> unit {{\n^entry:\n    ret\n}}\n")
    };
    rejects(
        &g("global @b: bool = 2"),
        "global @b: `2` is not a literal of bool",
    );
    rejects(
        &g("global @c: u8 = 300"),
        "global @c: `300` is not a literal of u8",
    );
    rejects(
        &g("global @a: [i8; 4] = 200"),
        "global @a: `200` is not a literal of i8",
    );
    accepts(&g("global @b: bool = true"));
    accepts(&g("global @a: [i8; 4] = -3"));
    accepts(&g("global @f: f32 = 0"));
}

#[test]
fn address_instructions_take_pointers() {
    rejects(
        &main_fn(
            "    %a = const u64 4096\n    %i = const u32 1\n    %p = elem.addr %a, %i\n    ret",
        ),
        "elem.addr: needs a pointer, got u64",
    );
    rejects(
        &main_fn("    %a = const u64 4096\n    heap.free %a\n    ret"),
        "heap.free: needs a pointer that is not volatile, got u64",
    );
    accepts(&main_fn(
        "    %a = heap.alloc u32\n    heap.free %a\n    ret",
    ));
    let pre = "    %a = stack.alloc [u32; 2]\n    %b = stack.alloc [u8; 8]\n    %c = stack.alloc [u32; 2]\n    %i = const u32 0\n    %a0 = elem.addr %a, %i\n    %b0 = elem.addr %b, %i\n    %c0 = elem.addr %c, %i\n";
    rejects(
        &main_fn(&format!(
            "{pre}    %n = const u32 2\n    copy.bytes %b0, %a0, %n\n    ret"
        )),
        "copy.bytes: both pointers need the same pointee type, got ptr<u8, private> and ptr<u32, private>",
    );
    rejects(
        &main_fn(&format!(
            "{pre}    %n = const bool true\n    copy.bytes %c0, %a0, %n\n    ret"
        )),
        "copy.bytes: the count must be an integer, got bool",
    );
    rejects(
        &main_fn(&format!(
            "{pre}    %n = const u32 2\n    copy.bytes %c0, %n, %n\n    ret"
        )),
        "copy.bytes: needs two pointers that are not volatile",
    );
    accepts(&main_fn(&format!(
        "{pre}    %n = const u32 2\n    copy.bytes %c0, %a0, %n\n    ret"
    )));
}

#[test]
fn every_value_has_a_type() {
    // An instruction that gives no value defines none.
    rejects(
        &main_fn(
            "    %a = stack.alloc u32\n    %one = const u32 1\n    %u = store %a, %one\n    ret",
        ),
        "`%u` has no type",
    );
    rejects(
        &main_fn("    %x = call @nowhere()\n    ret"),
        "call `@nowhere`: no such function",
    );
    rejects(
        &main_fn("    %p = global.addr @nowhere\n    ret"),
        "global.addr `@nowhere`: no such global",
    );
    accepts(&main_fn(
        "    %a = stack.alloc u32\n    %one = const u32 1\n    store %a, %one\n    %p = global.addr @g\n    ret",
    ));
}

/// The verifier types a `call_extern` by the module's declaration; a host that gives a value
/// of another type would bring a mistyped value in (`@input` as `-> bool` with input 2: `not`
/// gave 0xfffffffd on the interpreter and 0 on Wasm). The interpreter stops instead.
#[test]
fn a_host_result_is_of_the_declared_type() {
    let prog = |ret: &str, body: &str| {
        format!(
            "onuri.ir 0\nextern fn @input(u32) -> {ret}\nextern fn @output(u32) -> unit\nentry\nfn @main() -> unit {{\n^entry:\n    %z = const u32 0\n    %b = call_extern @input(%z)\n{body}\n    ret\n}}\n"
        )
    };
    let run = |src: &str| {
        let m = parse(src).unwrap();
        let mut vm = Machine::new(&m, TaskHost::new(vec![2])).unwrap();
        vm.run_entry().map(|_| vm.host.output.clone())
    };
    let e = run(&prog(
        "bool",
        "    %n = not %b\n    %nz = zext.u32 %n\n    call_extern @output(%nz)",
    ))
    .unwrap_err();
    assert_eq!(e.kind, "runtime", "{e:?}");
    assert!(
        e.msg
            .contains("extern `@input`, which is declared to return"),
        "{e:?}"
    );
    assert_eq!(
        run(&prog("u32", "    call_extern @output(%b)")).unwrap(),
        vec![2]
    );
}

// ---- Review round 1 of ADR-0038: names, roots, struct definitions (decision 8) ----

/// One definition per name: the interpreter's tables kept the last `global`, function or
/// extern of a name and the verifier and the backends looked up the first. Two globals `@g`
/// (`bool = true`, then `u32 = 2`) printed [4294967293] on the interpreter, x64 and a64, [3]
/// on Thumb and [0] on Wasm.
#[test]
fn a_name_is_defined_once() {
    let main = "entry\nfn @main() -> unit {\n^entry:\n    ret\n}\n";
    let m = |decls: &str| format!("onuri.ir 0\nextern fn @output(u32) -> unit\n{decls}{main}");
    rejects(
        &m("global @g: bool = true\nglobal @g: u32 = 2\n"),
        "global `@g` is defined more than once",
    );
    rejects(
        &m("global @g: [u8; 4] = 1\nrodata @g: [u8; 4] = b\"abcd\"\n"),
        "global `@g` is defined more than once",
    );
    rejects(
        &m("extern fn @input(u32) -> u32\nextern fn @input(u32) -> bool\n"),
        "extern `@input` is declared more than once",
    );
    let f = |ret: &str, v: &str| {
        format!("fn @f() -> {ret} {{\n^entry:\n    %v = const {ret} {v}\n    ret %v\n}}\n")
    };
    rejects(
        &m(&format!("{}{}", f("u32", "1"), f("bool", "true"))),
        "function `@f` is defined more than once",
    );
    // Across kinds: a global shares its name with nothing.
    rejects(
        &m(&format!("global @f: u32 = 0\n{}", f("u32", "1"))),
        "`@f` is both a global and a function",
    );
    rejects(
        &m("global @output: u32 = 0\n"),
        "`@output` is both a global and an extern",
    );
    // A function and an extern are separate tables (section 4, #168): `call` names the
    // one, `call_extern` the other.
    accepts(&m(
        "fn @output(%x: u32) -> u32 {\n^entry:\n    call_extern @output(%x)\n    ret %x\n}\n",
    ));
    accepts(&m(&format!("global @g: u32 = 0\n{}", f("u32", "1"))));
}

/// Nothing passes the `entry` function or an interrupt handler an argument:
/// `entry fn @main(%x: u32) -> u32` was a runtime error on the interpreter, printed [0] on
/// Wasm and was refused by the native backends. The `entry` function may return a value
/// (the frontend's `#[entry] fn main() -> u32`; the interpreter's caller reads it).
#[test]
fn a_root_the_host_starts_has_no_signature() {
    let head = "onuri.ir 0\nextern fn @output(u32) -> unit\n";
    rejects(
        &format!("{head}entry\nfn @main(%x: u32) -> u32 {{\n^entry:\n    ret %x\n}}\n"),
        "the entry function takes no parameters",
    );
    accepts(&format!(
        "{head}entry\nfn @main() -> bool {{\n^entry:\n    %t = const bool true\n    ret %t\n}}\n"
    ));
    rejects(
        &format!(
            "{head}{}handler(interrupt(3))\nfn @h() -> u32 {{\n^entry:\n    %t = const u32 1\n    ret %t\n}}\n",
            "entry\nfn @main() -> unit {\n^entry:\n    ret\n}\n"
        ),
        "an interrupt handler takes no parameters and returns unit",
    );
    let unit =
        |attr: &str, name: &str| format!("{attr}\nfn {name}() -> unit {{\n^entry:\n    ret\n}}\n");
    rejects(
        &format!("{head}{}{}", unit("entry", "@a"), unit("entry", "@main")),
        "a module has one `entry` function",
    );
    rejects(
        &format!(
            "{head}{}handler(interrupt(3))\nfn @h(%x: u32) -> unit {{\n^entry:\n    ret\n}}\n",
            unit("entry", "@main")
        ),
        "an interrupt handler takes no parameters and returns unit",
    );
    rejects(
        &format!(
            "{head}{}{}{}",
            unit("entry", "@main"),
            unit("handler(interrupt(3))", "@h"),
            unit("handler(interrupt(3))", "@k")
        ),
        "a second handler for interrupt(3)",
    );
    accepts(&format!(
        "{head}{}{}{}",
        unit("entry", "@main"),
        unit("handler(interrupt(3))", "@h"),
        unit("handler(interrupt(4))", "@k")
    ));
}

fn u(bits: u8) -> Ty {
    Ty::Int {
        signed: false,
        bits,
    }
}

fn st(name: &str, fs: Vec<Ty>) -> Ty {
    Ty::Struct(name.into(), fs)
}

/// Struct types have no text form: a module is parsed from text in which `[u8; N]` stands
/// for the struct `defs` gives `N`, at any depth of the types that text can write.
fn with_structs(src: &str, defs: &[(u64, Ty)]) -> Module {
    fn map(t: &mut Ty, defs: &[(u64, Ty)]) {
        match t {
            Ty::Array(e, n) => {
                if let Some((_, d)) = defs.iter().find(|(k, _)| k == n && **e == u(8)) {
                    *t = d.clone();
                } else {
                    map(e, defs)
                }
            }
            Ty::Ptr { pointee, .. } => map(pointee, defs),
            _ => {}
        }
    }
    let mut m = parse(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    for f in &mut m.fns {
        f.params.iter_mut().for_each(|(_, t)| map(t, defs));
        for b in &mut f.blocks {
            b.params.iter_mut().for_each(|(_, t)| map(t, defs));
            for i in &mut b.insts {
                if let Op::StackAlloc(t) | Op::HeapAlloc(t) | Op::IntToPtr(_, t) = &mut i.op {
                    map(t, defs)
                }
            }
        }
    }
    m
}

/// 101 = `A {u32, u32}`, 102 = `A` written without fields, 103 = `A {u64}`, 104 = `A {u32}`,
/// 105 = `B` without fields (no module here gives `B` any), 106 = `N {u32, ptr<N>}` (a class
/// that holds itself), 107 = `N` without fields.
fn defs() -> Vec<(u64, Ty)> {
    let n_ptr = Ty::Ptr {
        volatile: false,
        pointee: Box::new(st("N", vec![])),
        space: onuri_interp::ir::Space::Private,
    };
    vec![
        (101, st("A", vec![u(32), u(32)])),
        (102, st("A", vec![])),
        (103, st("A", vec![u(64)])),
        (104, st("A", vec![u(32)])),
        (105, st("B", vec![])),
        (106, st("N", vec![u(32), n_ptr])),
        (107, st("N", vec![])),
    ]
}

fn struct_module(body: &str) -> Module {
    with_structs(
        &format!("onuri.ir 0\nextern fn @output(u32) -> unit\n{body}"),
        &defs(),
    )
}

fn verify_err(m: &Module, what: &str) {
    let errs = verify(m).expect_err(what);
    assert!(
        errs.iter()
            .any(|d| d.kind == "verify" && d.msg.contains(what)),
        "{errs:?} does not mention `{what}`"
    );
    assert!(Machine::new(m, TaskHost::new(vec![])).is_err());
}

fn runs(m: &Module) -> Vec<u32> {
    verify(m).unwrap_or_else(|e| panic!("{e:?}"));
    let mut vm = Machine::new(m, TaskHost::new(vec![])).unwrap();
    vm.run_entry().unwrap_or_else(|d| panic!("{}", d.to_json()));
    vm.host.output.clone()
}

/// ADR-0038 decision 8: a struct name has one field list in a module. Before, `A {u32}`
/// equalled the name-only `A`, which equalled `A {u64}`: a cast between layouts through any
/// slot of the name-only type. The review's module (`transitive_call_write`): a `u64` store
/// through the `A {u64}` view of a 4-byte `A {u32}` on the stack printed [4, 3] on Thumb
/// (the neighbouring `u32` 7 overwritten) and [4, 7] elsewhere.
#[test]
fn a_struct_name_has_one_field_list() {
    let what = "struct A is written with two different field lists";
    let call = struct_module(
        "fn @wr(%q: ptr<[u8; 103], private>) -> unit {\n^entry:\n    %g = field.addr %q, 0\n    %v = const u64 12884901892\n    store %g, %v\n    ret\n}\nentry\nfn @main() -> unit {\n^entry:\n    %o = stack.alloc [u8; 104]\n    %n = stack.alloc u32\n    %s = stack.alloc ptr<[u8; 102], private>\n    %f0 = field.addr %o, 0\n    %one = const u32 1\n    store %f0, %one\n    %seven = const u32 7\n    store %n, %seven\n    store %s, %o\n    %p = load %s\n    call @wr(%p)\n    %a = load %f0\n    call_extern @output(%a)\n    %b = load %n\n    call_extern @output(%b)\n    ret\n}\n",
    );
    verify_err(&call, what);
    // The same cast through two block parameters, with no call and no memory.
    for alloc in ["heap.alloc", "stack.alloc"] {
        let hop = struct_module(&format!(
            "entry\nfn @main() -> unit {{\n^entry:\n    %o = {alloc} [u8; 101]\n    br ^j(%o)\n^j(%p: ptr<[u8; 102], private>):\n    br ^k(%p)\n^k(%q: ptr<[u8; 103], private>):\n    %g = field.addr %q, 0\n    %v = load %g\n    ret\n}}\n"
        ));
        verify_err(&hop, what);
    }
    // The message writes the fields: both types are `ptr<struct A, private>` by name.
    let direct = struct_module(
        "entry\nfn @main() -> unit {\n^entry:\n    %o = stack.alloc [u8; 101]\n    br ^k(%o)\n^k(%q: ptr<[u8; 103], private>):\n    ret\n}\n",
    );
    verify_err(
        &direct,
        "struct A is written with two different field lists, {u32, u32} and {u64}",
    );
    verify_err(
        &direct,
        "the value is ptr<struct A {u32, u32}, private>, the parameter is ptr<struct A {u64}, private>",
    );
    // One definition, any number of name-only spellings of it: accepted.
    let ok = struct_module(
        "entry\nfn @main() -> unit {\n^entry:\n    %o = stack.alloc [u8; 101]\n    br ^j(%o)\n^j(%p: ptr<[u8; 102], private>):\n    br ^k(%p)\n^k(%q: ptr<[u8; 101], private>):\n    ret\n}\n",
    );
    assert_eq!(runs(&ok), Vec::<u32>::new());
}

/// `field.addr` through a struct written without fields is typed by the module's definition
/// of the name (#190 item 2). Before, its result had no type and nothing computed from it
/// was checked: the review's `untyped_to_bool` passed a loaded `u32` 2 to a `bool` block
/// parameter, and cg-wasm computed every field's offset over the empty list (offset 0), so
/// `nameonly_field1` printed [1, 9] on the interpreter and [9, 2] on Wasm.
#[test]
fn field_addr_through_a_name_only_struct_is_typed() {
    let untyped = struct_module(
        "entry\nfn @main() -> unit {\n^entry:\n    %o = heap.alloc [u8; 104]\n    %f0 = field.addr %o, 0\n    %two = const u32 2\n    store %f0, %two\n    br ^j(%o)\n^j(%p: ptr<[u8; 102], private>):\n    %g = field.addr %p, 0\n    %v = load %g\n    br ^k(%v)\n^k(%b: bool):\n    %n = not %b\n    %nz = zext.u32 %n\n    call_extern @output(%nz)\n    ret\n}\n",
    );
    verify_err(
        &untyped,
        "block argument %v to ^k(%b): the value is u32, the parameter is bool",
    );
    let field1 = |tail: &str| {
        struct_module(&format!(
            "entry\nfn @main() -> unit {{\n^entry:\n    %o = heap.alloc [u8; 101]\n    %f0 = field.addr %o, 0\n    %f1 = field.addr %o, 1\n    %one = const u32 1\n    %two = const u32 2\n    store %f0, %one\n    store %f1, %two\n    br ^j(%o)\n^j(%p: ptr<[u8; 102], private>):\n{tail}    %a = load %f0\n    call_extern @output(%a)\n    %b = load %f1\n    call_extern @output(%b)\n    ret\n}}\n"
        ))
    };
    // The review's two modules: field 1 is the second `u32`, on every implementation.
    let store = field1("    %g = field.addr %p, 1\n    %nine = const u32 9\n    store %g, %nine\n");
    assert_eq!(runs(&store), vec![1, 9]);
    let param = field1(
        "    %g = field.addr %p, 1\n    br ^k(%g)\n^k(%r: ptr<u32, private>):\n    %nine = const u32 9\n    store %r, %nine\n",
    );
    assert_eq!(runs(&param), vec![1, 9]);
    // The value stored is checked against the field's type, and the index against the
    // definition's field count.
    verify_err(
        &field1("    %g = field.addr %p, 1\n    %nine = const u64 9\n    store %g, %nine\n"),
        "store: the value %nine is u64, the pointer %g points at u32",
    );
    verify_err(
        &field1("    %g = field.addr %p, 2\n"),
        "field.addr 2: struct A has 2 field(s)",
    );
    // A struct the module gives no fields has none: no `field.addr` reaches into it (an
    // offset over the empty list would be 0 for every index).
    let none = struct_module(
        "entry\nfn @main() -> unit {\n^entry:\n    %a = const u64 4096\n    %p = inttoptr %a, ptr<[u8; 105], private>\n    %g = field.addr %p, 0\n    ret\n}\n",
    );
    verify_err(&none, "field.addr 0: struct B has 0 field(s)");
}

/// The name-only spelling has the definition's fields but no size of its own: it is written
/// only as a pointee, and nothing steps or copies through it by size.
#[test]
fn a_name_only_struct_is_written_only_as_a_pointee() {
    let what = "struct A is written without its fields where its size is needed";
    let pre = "    %o = stack.alloc [u8; 101]\n";
    let m = |body: &str, tail: &str| {
        struct_module(&format!(
            "entry\nfn @main() -> unit {{\n^entry:\n{pre}{body}    br ^j(%o)\n^j(%p: ptr<[u8; 102], private>):\n{tail}    ret\n}}\n"
        ))
    };
    verify_err(&m("    %x = stack.alloc [u8; 102]\n", ""), what);
    verify_err(&m("    %x = heap.alloc [u8; 102]\n", ""), what);
    verify_err(
        &m("", "    %i = const u32 0\n    %e = elem.addr %p, %i\n"),
        "elem.addr: ptr<struct A, private> names its struct without fields",
    );
    verify_err(
        &m("", "    %n = const u32 1\n    copy.bytes %p, %p, %n\n"),
        "copy.bytes: ptr<struct A, private> and ptr<struct A, private>: a struct named without fields has no size",
    );
    verify(&m("", "")).unwrap();
    // A struct that has no fields anywhere is an empty struct, a value like any other.
    let empty = struct_module(
        "entry\nfn @main() -> unit {\n^entry:\n    %x = stack.alloc [u8; 105]\n    ret\n}\n",
    );
    verify(&empty).unwrap();
}

/// The class shape the frontend emits (candidate C): an object that holds a pointer to its
/// own class, which only the name-only spelling can write.
#[test]
fn a_struct_may_point_at_itself_by_name() {
    let list = |tail: &str| {
        struct_module(&format!(
            "fn @val(%n: ptr<[u8; 107], private>) -> u32 {{\n^entry:\n    %f = field.addr %n, 0\n    %v = load %f\n    ret %v\n}}\nentry\nfn @main() -> unit {{\n^entry:\n    %a = heap.alloc [u8; 106]\n    %b = heap.alloc [u8; 106]\n    %a0 = field.addr %a, 0\n    %a1 = field.addr %a, 1\n    %b0 = field.addr %b, 0\n    %b1 = field.addr %b, 1\n    %five = const u32 5\n    %nine = const u32 9\n    store %a0, %five\n    store %b0, %nine\n    store %a1, %b\n    store %b1, %a\n    %n = load %a1\n    %nn1 = field.addr %n, 1\n    %back = load %nn1\n    %x = call @val(%n)\n    call_extern @output(%x)\n    %y = call @val(%back)\n    call_extern @output(%y)\n{tail}    ret\n}}\n"
        ))
    };
    assert_eq!(runs(&list("")), vec![9, 5]);
    // The loaded link is a pointer to `N`, not to anything else and not an integer.
    verify_err(
        &list("    store %a0, %n\n"),
        "store: the value %n is ptr<struct N, private>, the pointer %a0 points at u32",
    );
    verify_err(
        &list("    %z = stack.alloc ptr<[u8; 102], private>\n    store %z, %n\n"),
        "store: the value %n is ptr<struct N, private>, the pointer %z points at ptr<struct A, private>",
    );
}

/// The frontend's classes (candidate C) verify and run: a class value is a pointer to the
/// name-only spelling of the class, which resolves to the fields its allocation writes.
#[test]
fn frontend_classes_are_typed_by_their_definition() {
    use onuri_interp::front::{Candidate, compile_with};
    let src = "
extern fn output(v: u32);
mod m {
    #![memory(rc)]
    class Leaf { v: u32, w: u32 }
    class Pair { a: Leaf, n: u64, b: Leaf }
    fn sum(p: Pair) -> u32 { return p.a.v + p.b.w + (p.n as u32); }
    #[entry] fn main() {
        let x = Leaf { v: 5u32, w: 9u32 };
        x.v = 7u32;
        let p = Pair { a: x, n: 100u64, b: Leaf { v: 1u32, w: 2u32 } };
        output(sum(p));
    }
}";
    let m = compile_with(src, Candidate::C).unwrap_or_else(|d| panic!("{}", d.to_json()));
    assert_eq!(runs(&m), vec![109]);
    let structs = m.structs();
    // `sum` takes the name-only spelling, and it resolves to `Pair`'s object: the frontend's
    // reference count and the three fields.
    let sum = m.fns.iter().find(|f| f.name.ends_with("sum")).unwrap();
    let (_, p) = &sum.params[0];
    assert!(
        matches!(p, Ty::Ptr { pointee, .. } if matches!(&**pointee, Ty::Struct(_, fs) if fs.is_empty())),
        "{p:?}"
    );
    assert_eq!(structs.pointee_fields(p).map(<[Ty]>::len), Some(4));
    assert!(
        sum.blocks
            .iter()
            .flat_map(|b| &b.insts)
            .any(|i| matches!(i.op, Op::FieldAddr(..)))
    );
}

/// `elem.addr` and `field.addr` step through a volatile pointer and keep it volatile
/// (decision 4): a plain access through the result was accepted (a runtime error on the
/// interpreter, a crash on Thumb) and a `volatile.store` through it was rejected.
#[test]
fn a_step_through_a_volatile_pointer_stays_volatile() {
    let pre = "    %a = const u64 1073807360\n    %z = const u32 1\n    %one = const u32 1\n";
    let one = "    %p = inttoptr %a, ptr<volatile u32, private>\n    %q = elem.addr %p, %z\n";
    rejects(
        &main_fn(&format!("{pre}{one}    store %q, %one\n    ret")),
        "store: ptr<volatile u32, private> is volatile",
    );
    rejects(
        &main_fn(&format!("{pre}{one}    %x = load %q\n    ret")),
        "load: ptr<volatile u32, private> is volatile",
    );
    let arr = "    %p = inttoptr %a, ptr<volatile [u32; 4], private>\n    %q = elem.addr %p, %z\n";
    accepts(&main_fn(&format!(
        "{pre}{arr}    volatile.store %q, %one\n    %x = volatile.load %q\n    call_extern @output(%x)\n    ret"
    )));
    rejects(
        &main_fn(&format!("{pre}{arr}    store %q, %one\n    ret")),
        "store: ptr<volatile u32, private> is volatile",
    );
    // A register block as a nested array: every step stays volatile.
    let grid = "    %p = inttoptr %a, ptr<volatile [[u32; 2]; 3], private>\n    %r = elem.addr %p, %z\n    %q = elem.addr %r, %z\n";
    accepts(&main_fn(&format!(
        "{pre}{grid}    volatile.store %q, %one\n    ret"
    )));
    rejects(
        &main_fn(&format!("{pre}{grid}    store %q, %one\n    ret")),
        "store: ptr<volatile u32, private> is volatile",
    );
    // A register block written as a struct is not in v0 (decision 10, the next test).
}

/// `heap.try_alloc_n` stores the new pointer through its destination: a plain pointer to a
/// plain `ptr<T>`. A volatile destination (or a slot for a volatile pointer) was accepted.
#[test]
fn try_alloc_n_stores_through_a_plain_pointer() {
    let pre = "    %a = const u64 1073807360\n    %n = const u32 1\n";
    for d in [
        "ptr<volatile ptr<u32, private>, private>",
        "ptr<ptr<volatile u32, private>, private>",
        "ptr<ptr<u8, private>, private>",
    ] {
        rejects(
            &main_fn(&format!(
                "{pre}    %d = inttoptr %a, {d}\n    %ok = heap.try_alloc_n u32, %n, %d\n    ret"
            )),
            "heap.try_alloc_n u32: the destination must be a pointer to ptr<u32>, neither volatile",
        );
    }
    accepts(&main_fn(&format!(
        "{pre}    %d = stack.alloc ptr<u32, private>\n    %ok = heap.try_alloc_n u32, %n, %d\n    ret"
    )));
}

/// A host that answers an extern by running handlers (`wfi`) or by re-entering the program
/// gives the call no value: an extern declared to return one got `unit` as that value.
#[test]
fn a_host_that_runs_handlers_gives_unit() {
    use onuri_interp::interp::{Ext, Host, Memory, Val};
    struct Wfi;
    impl Host for Wfi {
        fn call(&mut self, name: &str, _: &[Val], _: &mut Memory) -> Result<Ext, String> {
            match name {
                "wfi" => Ok(Ext::Interrupts(vec![])),
                "again" => Ok(Ext::Reenter("@nop".into())),
                _ => Ok(Ext::Ret(Val::Unit)),
            }
        }
        fn mmio_read(&mut self, _: u64, _: u8) -> u64 {
            0
        }
        fn mmio_write(&mut self, _: u64, _: u64) {}
    }
    let prog = |ext: &str, ret: &str| {
        format!(
            "onuri.ir 0\nextern fn @{ext}() -> {ret}\nfn @nop() -> unit {{\n^entry:\n    ret\n}}\nentry\nfn @main() -> unit {{\n^entry:\n    %f = func.addr @nop\n    %v = call_extern @{ext}()\n    ret\n}}\n"
        )
    };
    for ext in ["wfi", "again"] {
        let m = parse(&prog(ext, "u32")).unwrap();
        let e = Machine::new(&m, Wfi).unwrap().run_entry().unwrap_err();
        assert!(
            e.kind == "runtime"
                && e.msg
                    .contains(&format!("the host gave Unit for extern `@{ext}`")),
            "{e:?}"
        );
        let m = parse(&prog(ext, "unit")).unwrap();
        Machine::new(&m, Wfi).unwrap().run_entry().unwrap();
    }
}

/// A module may use a struct it never allocates (a function that takes a class value, in a
/// program that constructs none): no type writes the fields, so the module's own definition
/// (`Module::struct_defs`) gives them. One definition per name, and every spelling agrees.
#[test]
fn a_module_defines_its_structs() {
    let src = "fn @val(%n: ptr<[u8; 102], private>) -> u32 {\n^entry:\n    %f = field.addr %n, 1\n    %v = load %f\n    ret %v\n}\nentry\nfn @main() -> unit {\n^entry:\n    ret\n}\n";
    let undefined = struct_module(src);
    verify_err(&undefined, "field.addr 1: struct A has 0 field(s)");
    let mut defined = struct_module(src);
    defined.struct_defs.push(("A".into(), vec![u(32), u(32)]));
    assert_eq!(runs(&defined), Vec::<u32>::new());
    // The definition types the access: the loaded field is a `u32`.
    let mut wide = struct_module(src);
    wide.struct_defs.push(("A".into(), vec![u(32), u(64)]));
    verify_err(&wide, "ret %v: the value is u64, the function returns u32");
    // `ir::prune` keeps the definitions, so a backend sees them too.
    let pruned = onuri_interp::ir::prune(&defined, &[]).unwrap();
    assert_eq!(pruned.struct_defs, defined.struct_defs);
    let mut twice = struct_module(src);
    twice.struct_defs.push(("A".into(), vec![u(32), u(32)]));
    twice.struct_defs.push(("A".into(), vec![u(32), u(32)]));
    verify_err(&twice, "struct A is defined more than once");
    // A type that writes other fields than the definition.
    let mut clash = struct_module(
        "entry\nfn @main() -> unit {\n^entry:\n    %o = stack.alloc [u8; 103]\n    ret\n}\n",
    );
    clash.struct_defs.push(("A".into(), vec![u(32), u(32)]));
    verify_err(
        &clash,
        "struct A is written with two different field lists, {u32, u32} and {u64}",
    );
}

/// 201 = `R {u32, u8, u16, [u32; 2]}` (packed, its fields are at 0, 4, 5, 7; aligned, at 0,
/// 4, 6, 8), 202 = `Q {u32, u32}`, 203 = `Q` written without fields.
fn device_defs() -> Vec<(u64, Ty)> {
    vec![
        (
            201,
            st("R", vec![u(32), u(8), u(16), Ty::Array(Box::new(u(32)), 2)]),
        ),
        (202, st("Q", vec![u(32), u(32)])),
        (203, st("Q", vec![])),
    ]
}

fn device_module(body: &str) -> Module {
    with_structs(
        &format!(
            "onuri.ir 0\nextern fn @output(u32) -> unit\nglobal @dev: u64 = 1073872896\n{body}"
        ),
        &device_defs(),
    )
}

fn vol(t: Ty) -> Ty {
    Ty::Ptr {
        volatile: true,
        pointee: Box::new(t),
        space: onuri_interp::ir::Space::Private,
    }
}

/// ADR-0038 decision 10: a volatile pointer points at an integer or an array of integers,
/// never at a struct. IR v0 defines no layout for device registers written as a struct, and
/// the implementations disagreed (review round 2 of #194, modules built in Rust; the frontend
/// writes only `Volatile<integer>`): through `ptr<volatile R>` the interpreter stepped by
/// packed offsets and cg-thumb by aligned ones (`volatile.store` through `field.addr %p, 2`:
/// 0x40020005 against 0x40020006; `elem.addr (field.addr %p, 3), 1`: 0x4002000b against
/// 0x4002000c; the stride of `[R; 2]` too), and a name-only `ptr<volatile Q>` retyped by a
/// block parameter stepped by the size of the name-only spelling, 0, on the interpreter
/// (base+4 against Thumb's base+0xc). Every one of them is a `verify` error now, wherever the
/// type is written.
#[test]
fn a_volatile_pointer_points_at_no_struct() {
    let what = "a volatile pointer points at an integer or an array of integers, not at a struct";
    let main = |body: &str| {
        device_module(&format!(
            "entry\nfn @main() -> unit {{\n^entry:\n    %a = const u64 1073872896\n    %one = const u32 1\n    %v = const u32 7\n{body}    ret\n}}\n"
        ))
    };
    // The review's first module: fields of `R`, and an element of a field.
    verify_err(
        &main(
            "    %p = inttoptr %a, ptr<volatile [u8; 201], private>\n    %f = field.addr %p, 2\n    %h = const u16 5\n    volatile.store %f, %h\n",
        ),
        what,
    );
    verify_err(
        &main(
            "    %p = inttoptr %a, ptr<volatile [u8; 201], private>\n    %f = field.addr %p, 3\n    %e = elem.addr %f, %one\n    volatile.store %e, %v\n",
        ),
        what,
    );
    // A struct inside an array, at any depth: the stride of `[R; 2]`.
    for arr in ["[[u8; 201]; 2]", "[[[u8; 202]; 2]; 3]"] {
        verify_err(
            &main(&format!(
                "    %p = inttoptr %a, ptr<volatile {arr}, private>\n    %e = elem.addr %p, %one\n"
            )),
            what,
        );
    }
    // By name only, with the definition in `struct_defs`.
    let mut named = main(
        "    %p = inttoptr %a, ptr<volatile [u8; 203], private>\n    %f = field.addr %p, 1\n    volatile.store %f, %v\n",
    );
    named.struct_defs.push(("Q".into(), vec![u(32), u(32)]));
    verify_err(&named, what);
    // The review's second module: the name-only pointer retyped by a block parameter.
    let hop = main(
        "    %p = inttoptr %a, ptr<volatile [u8; 203], private>\n    br ^j(%p)\n^j(%q: ptr<volatile [u8; 202], private>):\n    %e = elem.addr %q, %one\n    %f = field.addr %e, 1\n    volatile.store %f, %v\n",
    );
    verify_err(&hop, what);
    // The type is rejected wherever it is written, not only at `inttoptr`: a parameter, a
    // block parameter, a slot that holds such a pointer, a global, an extern, a function
    // pointer's signature, a struct definition.
    let param = device_module(
        "fn @wr(%q: ptr<volatile [u8; 202], private>) -> unit {\n^entry:\n    ret\n}\nentry\nfn @main() -> unit {\n^entry:\n    ret\n}\n",
    );
    verify_err(&param, what);
    // The address in a global, loaded, then made a device pointer.
    let global = main(
        "    %g = global.addr @dev\n    %x = load %g\n    %p = inttoptr %x, ptr<volatile [u8; 202], private>\n    %f = field.addr %p, 0\n    volatile.store %f, %v\n",
    );
    verify_err(&global, what);
    let slot = main("    %s = stack.alloc ptr<volatile [u8; 202], private>\n");
    verify_err(&slot, what);
    let mut in_global = main("");
    in_global.globals[0].ty = Ty::Ptr {
        volatile: false,
        pointee: Box::new(vol(st("Q", vec![u(32), u(32)]))),
        space: onuri_interp::ir::Space::Private,
    };
    verify_err(&in_global, what);
    let mut in_extern = main("");
    in_extern.externs[0].params[0] = vol(st("Q", vec![]));
    verify_err(&in_extern, what);
    let mut in_def = main("");
    in_def
        .struct_defs
        .push(("Dev".into(), vec![u(32), vol(st("Q", vec![u(32), u(32)]))]));
    verify_err(&in_def, what);
    let mut in_sig = main("    %s = stack.alloc ptr<volatile [u8; 202], private>\n");
    if let Op::StackAlloc(t) = &mut in_sig.fns[0].blocks[0].insts[3].op {
        *t = Ty::FnPtr(Box::new(onuri_interp::ir::FnSig {
            params: vec![vol(st("Q", vec![]))],
            ret: Ty::Unit,
            no_heap: false,
            ui_thread: false,
            src: Default::default(),
        }));
    } else {
        panic!("the stack.alloc");
    }
    verify_err(&in_sig, what);
    // Accepted: integers and arrays of integers (where the interpreter and Thumb agree:
    // tests/adversarial/run.rs, `volatile_register_programs_agree_on_mmio_traces`), and a
    // non-volatile pointer to a struct at a foreign address (the `#[layout(c)]` form of
    // spec section 4, which this rule does not touch).
    verify(&main(
        "    %p = inttoptr %a, ptr<volatile [[u16; 2]; 2], private>\n    %r = elem.addr %p, %one\n    %e = elem.addr %r, %one\n    %h = const u16 5\n    volatile.store %e, %h\n",
    ))
    .unwrap();
    verify(&main(
        "    %p = inttoptr %a, ptr<[u8; 202], private>\n    %f = field.addr %p, 1\n",
    ))
    .unwrap();
}

/// The interpreter never steps by the size of a struct written by name only (#194 review
/// round 2, defence in depth for the non-volatile foreign pointer): a pointer made by
/// `inttoptr` to the name-only `Q` and retyped by a block parameter to `Q {u32, u32}` kept
/// the name-only pointee in the interpreter's value, and `elem.addr` stepped by its size, 0.
/// Element 1, field 1 is base + 12, as every backend computes from the static type.
#[test]
fn elem_addr_steps_by_the_definition_of_a_name_only_struct() {
    use onuri_interp::interp::{Ext, Host, Memory, Val};
    /// Maps every foreign address: a `u32` load there reads the address's low word.
    struct Echo(Vec<u64>);
    impl Host for Echo {
        fn call(&mut self, _: &str, a: &[Val], _: &mut Memory) -> Result<Ext, String> {
            if let [Val::Int { v, .. }] = a {
                self.0.push(*v);
            }
            Ok(Ext::Ret(Val::Unit))
        }
        fn mmio_read(&mut self, _: u64, _: u8) -> u64 {
            0
        }
        fn mmio_write(&mut self, _: u64, _: u64) {}
        fn foreign_load(&mut self, addr: u64, _: &Ty) -> Option<Result<Val, String>> {
            Some(Ok(Val::Int {
                v: addr & 0xffff_ffff,
                signed: false,
                bits: 32,
            }))
        }
    }
    let m = device_module(
        "entry\nfn @main() -> unit {\n^entry:\n    %a = const u64 1073872896\n    %p = inttoptr %a, ptr<[u8; 203], private>\n    br ^j(%p)\n^j(%q: ptr<[u8; 202], private>):\n    %one = const u32 1\n    %e = elem.addr %q, %one\n    %f = field.addr %e, 1\n    %x = load %f\n    call_extern @output(%x)\n    ret\n}\n",
    );
    verify(&m).unwrap();
    let mut vm = Machine::new(&m, Echo(vec![])).unwrap();
    vm.run_entry().unwrap_or_else(|d| panic!("{}", d.to_json()));
    assert_eq!(vm.host.0, vec![0x4002_000c]);
}

/// The function-pointer checks look through a struct written by name only into its
/// definition (#194 review round 2; #190 item 10). Before, two modules built in Rust were
/// accepted: an `export cap(no_heap)` function taking `ptr<H>` where `H`'s definition holds
/// a `cap(no_heap)` function pointer (a pointer foreign code wrote, typed `no_heap`), and a
/// `cap(gpu)` kernel taking `ptr<F>` where `F`'s definition holds a function pointer.
#[test]
fn function_pointer_checks_look_through_a_name_only_struct() {
    let sig = |no_heap| {
        Ty::FnPtr(Box::new(onuri_interp::ir::FnSig {
            params: vec![],
            ret: Ty::Unit,
            no_heap,
            ui_thread: false,
            src: Default::default(),
        }))
    };
    let build = |head: &str, def: Vec<Ty>| {
        let mut m = with_structs(
            &format!(
                "onuri.ir 0\n{head}fn @e(%p: ptr<[u8; 105], private>) -> unit {{\n^entry:\n    ret\n}}\n"
            ),
            &defs(),
        );
        m.struct_defs.push(("B".into(), def));
        m
    };
    let export = build("export(\"e\")\ncap(no_heap)\n", vec![sig(true)]);
    let e = check(&export).expect_err("export");
    assert!(
        e.iter().any(|d| d
            .msg
            .contains("has a `cap(no_heap)` function pointer in its signature")),
        "{e:?}"
    );
    check(&build("export(\"e\")\ncap(no_heap)\n", vec![u(32)])).unwrap();
    let kernel = build("handler(kernel)\ncap(gpu)\n", vec![sig(false), u(32)]);
    let e = check(&kernel).expect_err("kernel");
    assert!(
        e.iter().any(|d| d.msg.contains("which `cap(gpu)` forbids")),
        "{e:?}"
    );
    check(&build("handler(kernel)\ncap(gpu)\n", vec![u(32)])).unwrap();
    // The backends without function pointers see it too (`Module::fnptr_use`).
    assert_eq!(
        build("", vec![sig(false)]).fnptr_use().map(|u| u.2),
        Some("fnptr")
    );
    assert_eq!(build("", vec![u(32)]).fnptr_use(), None);
    // A global may not hold a function pointer, also behind a name-only spelling.
    let mut global = build("", vec![sig(false)]);
    global.globals.push(onuri_interp::ir::Global {
        name: "@g".into(),
        ty: global.fns[0].params[0].1.clone(),
        init: onuri_interp::ir::Lit::Int(0),
        bytes: None,
        elems: None,
    });
    verify_err(&global, "a global may not hold a function pointer");
}

/// `pointer_steps` looks through a struct written by name only into its definition (#207).
/// Before, `Fn {fnptr<() -> unit, cap(no_heap)>}` named without fields inside
/// `O {[ptr<Fn>; 1], ptr<Fh>}` hid the function pointer from the rule: a `cap(no_heap)`
/// function stepped `elem.addr` to index 1 of the array, loaded the `ptr<Fh>` of the next
/// field as a `ptr<Fn>` and called a heap-capable function through a `cap(no_heap)` type.
/// `verify` and `check` accepted it; the interpreter and cg-a64 trapped `fnptr_class` at run
/// time. The fielded spelling was already rejected. Each variant below is the same relabel
/// by another route (nested struct, pointer to pointer, a chain of name-only structs, a
/// definition given by a spelling only, a step from an element pointer, `copy.bytes`).
#[test]
fn pointer_steps_look_through_a_name_only_struct() {
    let sig = |no_heap| {
        Ty::FnPtr(Box::new(onuri_interp::ir::FnSig {
            params: vec![],
            ret: Ty::Unit,
            no_heap,
            ui_thread: false,
            src: Default::default(),
        }))
    };
    let p = |t: Ty| Ty::Ptr {
        volatile: false,
        pointee: Box::new(t),
        space: onuri_interp::ir::Space::Private,
    };
    let arr = |t: Ty, n| Ty::Array(Box::new(t), n);
    let (fname, fheap) = (st("Fn", vec![]), st("Fh", vec![]));
    // 301 = `O` (fields per case), 302 = `Fh {plain fnptr}`, 303 = `P` (fields per case).
    let build = |o: Vec<Ty>, extra: Vec<(u64, Ty)>, defs: bool, run: &str, main: &str| {
        let mut ds = vec![(301, st("O", o)), (302, st("Fh", vec![sig(false)]))];
        ds.extend(extra);
        let src = format!(
            "onuri.ir 0
fn @allocs() -> unit {{
^entry:
    %x = heap.alloc u32
    ret
}}
cap(no_heap)
fn @run(%s: ptr<[u8; 301], private>) -> unit {{
^entry:
{run}
    %fp = load %f
    call_indirect %fp()
    ret
}}
entry
fn @main() -> unit {{
^entry:
    %o = stack.alloc [u8; 301]
    %h = stack.alloc [u8; 302]
    %hf = field.addr %h, 0
    %p = func.addr @allocs
    store %hf, %p
{main}
    call @run(%o)
    ret
}}
"
        );
        let mut m = with_structs(&src, &ds);
        if defs {
            m.struct_defs.push(("Fn".into(), vec![sig(true)]));
        }
        m.struct_defs.push(("Fh".into(), vec![sig(false)]));
        m
    };
    let store_h = "    %o1 = field.addr %o, 1\n    store %o1, %h";
    let step = "    %a = field.addr %s, 0\n    %one = const u32 1\n    %e = elem.addr %a, %one";
    let call = "    %q = load %e\n    %f = field.addr %q, 0";
    let index = "constant index below 1 or a dominating bounds.check";
    let cases: Vec<(&str, Module, &str)> = vec![
        // The issue's module.
        (
            "issue",
            build(
                vec![arr(p(fname.clone()), 1), p(fheap.clone())],
                vec![],
                true,
                &format!("{step}\n{call}"),
                store_h,
            ),
            index,
        ),
        // The array one struct deeper: `O {W {[ptr<Fn>; 1]}, ptr<Fh>}`.
        (
            "nested",
            build(
                vec![st("W", vec![arr(p(fname.clone()), 1)]), p(fheap.clone())],
                vec![],
                true,
                &format!(
                    "    %w = field.addr %s, 0\n{}\n{call}",
                    step.replace("field.addr %s, 0", "field.addr %w, 0")
                ),
                store_h,
            ),
            index,
        ),
        // An array of fielded structs that hold the name-only pointer: `O {[W {ptr<Fn>}; 1], ptr<Fh>}`.
        (
            "array of structs",
            build(
                vec![arr(st("W", vec![p(fname.clone())]), 1), p(fheap.clone())],
                vec![],
                true,
                &format!(
                    "{step}\n    %e0 = field.addr %e, 0\n{}",
                    call.replace("load %e", "load %e0")
                ),
                store_h,
            ),
            index,
        ),
        // Pointer to pointer: `O {[ptr<ptr<Fn>>; 1], ptr<ptr<Fh>>}`.
        (
            "pointer to pointer",
            build(
                vec![arr(p(p(fname.clone())), 1), p(p(fheap.clone()))],
                vec![],
                true,
                &format!(
                    "{step}\n    %e2 = load %e\n{}",
                    call.replace("load %e", "load %e2")
                ),
                "    %hh = stack.alloc ptr<[u8; 302], private>\n    store %hh, %h\n    %o1 = field.addr %o, 1\n    store %o1, %hh",
            ),
            index,
        ),
        // A chain of names: `Fn2 {ptr<Fn>}`, `Fh2 {ptr<Fh>}`, `O {[ptr<Fn2>; 1], ptr<Fh2>}`.
        (
            "name chain",
            {
                let mut m = build(
                    vec![arr(p(st("Fn2", vec![])), 1), p(st("Fh2", vec![]))],
                    vec![(304, st("Fh2", vec![p(fheap.clone())]))],
                    true,
                    &format!(
                        "{step}\n    %q2 = load %e\n    %f2 = field.addr %q2, 0\n    %q = load %f2\n    %f = field.addr %q, 0"
                    ),
                    "    %h2 = stack.alloc [u8; 304]\n    %h2f = field.addr %h2, 0\n    store %h2f, %h\n    %o1 = field.addr %o, 1\n    store %o1, %h2",
                );
                m.struct_defs.push(("Fn2".into(), vec![p(fname.clone())]));
                m
            },
            index,
        ),
        // `Fn`'s definition given by a spelling with fields only (no `struct_defs` entry).
        (
            "definition by spelling",
            build(
                vec![arr(p(fname.clone()), 1), p(fheap.clone())],
                vec![(305, st("Fn", vec![sig(true)]))],
                false,
                &format!("{step}\n{call}"),
                &format!("    %unused = stack.alloc [u8; 305]\n{store_h}"),
            ),
            index,
        ),
        // A step from an element pointer instead of from the array.
        (
            "element step",
            build(
                vec![arr(p(fname.clone()), 1), p(fheap.clone())],
                vec![],
                true,
                &format!(
                    "    %a = field.addr %s, 0\n    %zero = const u32 0\n    %e0 = elem.addr %a, %zero\n    %one = const u32 1\n    %e = elem.addr %e0, %one\n{call}"
                ),
                store_h,
            ),
            "would reach the next field",
        ),
        // `copy.bytes` of two slots from `O`'s array into `P {[ptr<Fn>; 1], ptr<Fn>}`.
        (
            "copy.bytes",
            build(
                vec![arr(p(fname.clone()), 1), p(fheap.clone())],
                vec![(
                    303,
                    st("P", vec![arr(p(fname.clone()), 1), p(fname.clone())]),
                )],
                true,
                "    %d = stack.alloc [u8; 303]\n    %d0 = field.addr %d, 0\n    %s0 = field.addr %s, 0\n    %two = const u32 2\n    copy.bytes %d0, %s0, %two\n    %e = field.addr %d, 1\n    %q = load %e\n    %f = field.addr %q, 0",
                store_h,
            ),
            "copy.bytes %d0, %s0, %two",
        ),
    ];
    let mut missed = Vec::new();
    for (name, m, what) in &cases {
        match verify(m) {
            Err(errs)
                if errs
                    .iter()
                    .any(|d| d.kind == "verify" && d.msg.contains(what)) =>
            {
                assert!(check(m).is_err(), "{name}");
                assert!(Machine::new(m, TaskHost::new(vec![])).is_err(), "{name}");
            }
            Err(errs) => missed.push(format!("{name}: {errs:?} does not mention `{what}`")),
            Ok(()) => {
                // Accepted: what the run does (the relabelled call traps `fnptr_class`).
                let run = Machine::new(m, TaskHost::new(vec![]))
                    .map_err(|d| d.msg)
                    .and_then(|mut vm| vm.run_entry().map(|_| ()).map_err(|d| d.msg));
                missed.push(format!(
                    "{name}: accepted by verify (check: {}), run: {run:?}",
                    if check(m).is_ok() {
                        "accepted"
                    } else {
                        "rejected"
                    }
                ));
            }
        }
    }
    assert!(missed.is_empty(), "{}", missed.join("\n"));
    // In bounds, the same module is accepted: the rule does not refuse the name-only spelling.
    let ok = build(
        vec![arr(p(fname.clone()), 1), p(fheap.clone())],
        vec![],
        true,
        &format!("{step}\n{call}").replace("const u32 1", "const u32 0"),
        store_h,
    );
    verify(&ok).unwrap_or_else(|e| panic!("{e:?}"));
}

/// An array that holds no function pointer, inside a struct that holds one, is not indexed
/// out of bounds by a constant (#221, the direction #207 left open). Before, with fielded
/// structs only,
/// `Q {[u64; 1], fnptr<() -> unit>}` and `O {[u64; 1], fnptr<() -> unit, cap(no_heap)>}`, a
/// `cap(no_heap)` function read Q's plain function pointer as a `u64` at index 1 of Q's array,
/// wrote it at index 1 of O's array over O's `cap(no_heap)` field, and called through it:
/// `verify` and `check` accepted, the interpreter and cg-a64 trapped `fnptr_class`. Each
/// variant below is that relabel by another route (ADR-0052 self-attack). The constant routes
/// are verify errors; a dynamic index and a step stay allowed (they are how the frontend
/// iterates an array field, ADR-0038 decision 12) and trap `fnptr_class` at the call.
#[test]
fn arrays_inside_a_struct_with_a_function_pointer_stay_in_bounds() {
    // Accepted by `verify` and `check`; the run traps `fnptr_class` at the call.
    const TRAP: &str = "traps fnptr_class";
    let sig = |no_heap| {
        Ty::FnPtr(Box::new(onuri_interp::ir::FnSig {
            params: vec![],
            ret: Ty::Unit,
            no_heap,
            ui_thread: false,
            src: Default::default(),
        }))
    };
    let p = |t: Ty| Ty::Ptr {
        volatile: false,
        pointee: Box::new(t),
        space: onuri_interp::ir::Space::Private,
    };
    let arr = |t: Ty, n| Ty::Array(Box::new(t), n);
    let (plain, nh, u64t) = (sig(false), sig(true), u(64));
    // 401 = `Q`, 402 = `O` as `@run` sees it, 403 = `O` as `@main` allocates it; `F` is the
    // index of the function-pointer field in both.
    let build = |q: Vec<Ty>, o: Vec<Ty>, o_by_name: bool, f: usize, run: &str| {
        let src = format!(
            "onuri.ir 0
fn @allocs() -> unit {{
^entry:
    %x = heap.alloc u32
    ret
}}
cap(no_heap)
fn @run(%q: ptr<[u8; 401], private>, %o: ptr<[u8; 402], private>, %i: u32) -> unit {{
^entry:
{run}
    %of = field.addr %o, {f}
    %fp = load %of
    call_indirect %fp()
    ret
}}
entry
fn @main() -> unit {{
^entry:
    %q = stack.alloc [u8; 401]
    %o = stack.alloc [u8; 403]
    %qf = field.addr %q, {f}
    %p = func.addr @allocs
    store %qf, %p
    %one = const u32 1
    call @run(%q, %o, %one)
    ret
}}
"
        );
        let o_param = if o_by_name {
            st("O", vec![])
        } else {
            st("O", o.clone())
        };
        let mut m = with_structs(
            &src,
            &[(401, st("Q", q)), (402, o_param), (403, st("O", o.clone()))],
        );
        m.struct_defs.push(("O".into(), o));
        m
    };
    let read_write = |q: &str, o: &str, step: &str| {
        format!(
            "{q}\n{}\n    %bits = load %qe\n{o}\n{}\n    store %oe, %bits",
            step.replace("{A}", "%qa").replace("{E}", "%qe"),
            step.replace("{A}", "%oa").replace("{E}", "%oe")
        )
    };
    let one = "    %one = const u32 1";
    let index = "    {E} = elem.addr {A}, %one";
    let fields = "    %qa = field.addr %q, 0";
    let ofields = "    %oa = field.addr %o, 0";
    let arr_u64 = || arr(u64t.clone(), 1);
    let in_bounds =
        "a constant index outside 0..1 of an array inside a struct that holds a function pointer";
    let cases: Vec<(&str, Module, &str)> = vec![
        // The issue's module: `[u64; 1]` next to the function-pointer field.
        (
            "u64 array",
            build(
                vec![arr_u64(), plain.clone()],
                vec![arr_u64(), nh.clone()],
                false,
                1,
                &format!("{one}\n{}", read_write(fields, ofields, index)),
            ),
            in_bounds,
        ),
        // One struct deeper: `Q {W {[u64; 1]}, fnptr}`; the array's own struct holds none.
        (
            "nested struct",
            build(
                vec![st("W", vec![arr_u64()]), plain.clone()],
                vec![st("W", vec![arr_u64()]), nh.clone()],
                false,
                1,
                &format!(
                    "{one}\n{}",
                    read_write(
                        "    %qw = field.addr %q, 0\n    %qa = field.addr %qw, 0",
                        "    %ow = field.addr %o, 0\n    %oa = field.addr %ow, 0",
                        index
                    )
                ),
            ),
            in_bounds,
        ),
        // An array of structs that hold a `u64`: `Q {[V {u64}; 1], fnptr}`.
        (
            "array of structs",
            build(
                vec![arr(st("V", vec![u64t.clone()]), 1), plain.clone()],
                vec![arr(st("V", vec![u64t.clone()]), 1), nh.clone()],
                false,
                1,
                &format!(
                    "{one}\n{}",
                    read_write(
                        fields,
                        ofields,
                        "    {E}v = elem.addr {A}, %one\n    {E} = field.addr {E}v, 0"
                    )
                ),
            ),
            in_bounds,
        ),
        // A step from an element pointer instead of an index into the array.
        (
            "element step",
            build(
                vec![arr_u64(), plain.clone()],
                vec![arr_u64(), nh.clone()],
                false,
                1,
                &format!(
                    "{one}\n    %zero = const u32 0\n{}",
                    read_write(
                        fields,
                        ofields,
                        "    {E}0 = elem.addr {A}, %zero\n    {E} = elem.addr {E}0, %one"
                    )
                ),
            ),
            TRAP,
        ),
        // `copy.bytes` of two slots across a `u64` field (no array at all).
        (
            "copy.bytes",
            build(
                vec![u64t.clone(), plain.clone()],
                vec![u64t.clone(), nh.clone()],
                false,
                1,
                "    %t = stack.alloc [u64; 2]\n    %z = const u32 0\n    %tb = elem.addr %t, %z\n    %qa = field.addr %q, 0\n    %two = const u32 2\n    copy.bytes %tb, %qa, %two\n    %oa = field.addr %o, 0\n    copy.bytes %oa, %tb, %two",
            ),
            "a constant count above the 1 slot(s) of memory inside a struct that holds a function pointer",
        ),
        // The array after the function-pointer field, indexed backwards by a signed index.
        (
            "negative index",
            build(
                vec![plain.clone(), arr_u64()],
                vec![nh.clone(), arr_u64()],
                false,
                0,
                &format!(
                    "    %one = const i32 -1\n{}",
                    read_write(
                        "    %qa = field.addr %q, 1",
                        "    %oa = field.addr %o, 1",
                        index
                    )
                ),
            ),
            in_bounds,
        ),
        // The field pointers pass through block parameters first.
        (
            "block argument",
            build(
                vec![arr_u64(), plain.clone()],
                vec![arr_u64(), nh.clone()],
                false,
                1,
                &format!(
                    "{one}\n{fields}\n{ofields}\n    br ^b(%qa, %oa)\n^b(%qb: ptr<[u64; 1], private>, %ob: ptr<[u64; 1], private>):\n    %qe = elem.addr %qb, %one\n    %bits = load %qe\n    %oe = elem.addr %ob, %one\n    store %oe, %bits"
                ),
            ),
            in_bounds,
        ),
        // `O` written by name only in `@run`: its definition's function pointer counts.
        (
            "name-only struct",
            build(
                vec![arr_u64(), plain.clone()],
                vec![arr_u64(), nh.clone()],
                true,
                1,
                &format!("{one}\n{}", read_write(fields, ofields, index)),
            ),
            in_bounds,
        ),
        // An index from a parameter, not checked.
        (
            "unchecked index",
            build(
                vec![arr_u64(), plain.clone()],
                vec![arr_u64(), nh.clone()],
                false,
                1,
                &read_write(fields, ofields, "    {E} = elem.addr {A}, %i"),
            ),
            TRAP,
        ),
    ];
    // The reviewer's pointer-array module: `G {[ptr<u64>; 1], ptr<Hs>}` read, and
    // `O {[ptr<u64>; 1], ptr<N>}` written, with `Hs {plain fnptr}` and `N {no_heap fnptr}`.
    let pointer_array = {
        let src = "onuri.ir 0
fn @allocs() -> unit {
^entry:
    %x = heap.alloc u32
    ret
}
cap(no_heap)
fn @run(%g: ptr<[u8; 411], private>, %o: ptr<[u8; 412], private>) -> unit {
^entry:
    %one = const u32 1
    %ga = field.addr %g, 0
    %ge = elem.addr %ga, %one
    %hp = load %ge
    %oa = field.addr %o, 0
    %oe = elem.addr %oa, %one
    store %oe, %hp
    %on = field.addr %o, 1
    %n = load %on
    %nf = field.addr %n, 0
    %fp = load %nf
    call_indirect %fp()
    ret
}
entry
fn @main() -> unit {
^entry:
    %h = stack.alloc [u8; 413]
    %hf = field.addr %h, 0
    %p = func.addr @allocs
    store %hf, %p
    %g = stack.alloc [u8; 411]
    %g1 = field.addr %g, 1
    store %g1, %h
    %o = stack.alloc [u8; 412]
    call @run(%g, %o)
    ret
}
";
        let hs = st("Hs", vec![plain.clone()]);
        let n = st("N", vec![nh.clone()]);
        with_structs(
            src,
            &[
                (411, st("G", vec![arr(p(u64t.clone()), 1), p(hs.clone())])),
                (412, st("O", vec![arr(p(u64t.clone()), 1), p(n)])),
                (413, hs),
            ],
        )
    };
    let mut cases = cases;
    cases.push((
        "pointer array",
        pointer_array,
        "elem.addr %ga, %one: a constant index outside 0..1",
    ));
    let mut missed = Vec::new();
    for (name, m, what) in &cases {
        if *what == TRAP {
            let run = Machine::new(m, TaskHost::new(vec![]))
                .map_err(|d| d.msg)
                .and_then(|mut vm| vm.run_entry().map(|_| ()).map_err(|d| d.msg));
            let ok = verify(m).is_ok()
                && check(m).is_ok()
                && matches!(&run, Err(e) if e.starts_with("fnptr_class"));
            if !ok {
                missed.push(format!(
                    "{name}: verify {:?}, run {run:?}; expected accepted, then fnptr_class",
                    verify(m).map_err(|e| e.len())
                ));
            }
            continue;
        }
        match verify(m) {
            Err(errs)
                if errs
                    .iter()
                    .any(|d| d.kind == "verify" && d.msg.contains(what)) =>
            {
                assert!(check(m).is_err(), "{name}");
                assert!(Machine::new(m, TaskHost::new(vec![])).is_err(), "{name}");
            }
            Err(errs) => missed.push(format!("{name}: {errs:?} does not mention `{what}`")),
            Ok(()) => {
                // Accepted: what the run does (the relabelled call traps `fnptr_class`).
                let run = Machine::new(m, TaskHost::new(vec![]))
                    .map_err(|d| d.msg)
                    .and_then(|mut vm| vm.run_entry().map(|_| ()).map_err(|d| d.msg));
                missed.push(format!(
                    "{name}: accepted by verify (check: {}), run: {run:?}",
                    if check(m).is_ok() {
                        "accepted"
                    } else {
                        "rejected"
                    }
                ));
            }
        }
    }
    assert!(missed.is_empty(), "{}", missed.join("\n"));
    // Accepted: a constant index in bounds, an index under a dominating `bounds.check`, and
    // the same index past the array in a struct that holds no function pointer.
    let ok = |name: &str, m: Module| {
        verify(&m).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    };
    ok(
        "constant 0",
        build(
            vec![arr_u64(), plain.clone()],
            vec![arr_u64(), nh.clone()],
            false,
            1,
            &format!(
                "    %one = const u32 0\n{}",
                read_write(fields, ofields, index)
            ),
        ),
    );
    ok(
        "bounds.check",
        build(
            vec![arr_u64(), plain.clone()],
            vec![arr_u64(), nh.clone()],
            false,
            1,
            &format!(
                "    %n = const u32 1\n    bounds.check %i, %n\n{}",
                read_write(fields, ofields, "    {E} = elem.addr {A}, %i")
            ),
        ),
    );
    // A constant past the end under a dominating `bounds.check`, as the frontend writes
    // `s.arr[7]` (review round 2 of #225, B2): the check traps before the step runs.
    let checked_constant = build(
        vec![arr_u64(), plain.clone()],
        vec![arr_u64(), nh.clone()],
        false,
        1,
        &format!(
            "{one}\n    %n = const u32 1\n    bounds.check %one, %n\n{}",
            read_write(fields, ofields, index)
        ),
    );
    verify(&checked_constant).unwrap_or_else(|e| panic!("checked constant: {e:?}"));
    let run = Machine::new(&checked_constant, TaskHost::new(vec![]))
        .unwrap()
        .run_entry()
        .map(|_| ())
        .map_err(|d| d.kind);
    assert_eq!(run, Err("trap"), "the bounds.check traps first");
    let no_fnptr = with_structs(
        "onuri.ir 0
fn @run(%o: ptr<[u8; 404], private>) -> unit {
^entry:
    %oa = field.addr %o, 0
    %one = const u32 1
    %oe = elem.addr %oa, %one
    %v = load %oe
    ret
}
entry
fn @main() -> unit {
^entry:
    ret
}
",
        &[(404, st("U", vec![arr_u64(), u64t.clone()]))],
    );
    ok("no function pointer", no_fnptr);
}

/// A chain of `K` structs written by name only, `C0 {ptr<C1>}` … `C(K-1) {last}`, under an
/// array `O {[ptr<C0>; 1], u32}` that `M` instructions index (#220).
fn name_chain(k: usize, m_insts: usize, fnptr_at_end: bool) -> Module {
    let mut body = String::from("    %a = field.addr %s, 0\n    %z = const u32 0\n");
    for j in 0..m_insts {
        body.push_str(&format!("    %e{j} = elem.addr %a, %z\n"));
    }
    let src = format!(
        "onuri.ir 0\nfn @run(%s: ptr<[u8; 601], private>) -> unit {{\n^entry:\n{body}    ret\n}}\nentry\nfn @main() -> unit {{\n^entry:\n    ret\n}}\n"
    );
    let ptr = |n: String| Ty::Ptr {
        volatile: false,
        pointee: Box::new(st(&n, vec![])),
        space: onuri_interp::ir::Space::Private,
    };
    let o = st("O", vec![Ty::Array(Box::new(ptr("C0".into())), 1), u(32)]);
    let mut m = with_structs(&src, &[(601, o)]);
    for i in 0..k {
        let last = if i + 1 < k {
            ptr(format!("C{}", i + 1))
        } else if fnptr_at_end {
            Ty::FnPtr(Box::new(onuri_interp::ir::FnSig {
                params: vec![],
                ret: Ty::Unit,
                no_heap: false,
                ui_thread: false,
                src: Default::default(),
            }))
        } else {
            u(32)
        };
        m.struct_defs.push((format!("C{i}"), vec![last]));
    }
    m
}

/// `verify` on a long chain of names stays fast: the names that hold a function pointer are
/// computed once per module, not per instruction (#220: 462 s in a debug build at K = M =
/// 4000 before).
#[test]
fn a_long_chain_of_struct_names_verifies_fast() {
    for fnptr in [false, true] {
        let m = name_chain(4000, 4000, fnptr);
        let t = std::time::Instant::now();
        let r = verify(&m);
        let took = t.elapsed();
        assert!(r.is_ok(), "{r:?}");
        assert!(
            took < std::time::Duration::from_secs(20),
            "K = M = 4000 (fnptr at the end: {fnptr}) took {took:?}"
        );
    }
}

/// A chain of 20000 names does not overflow a 2 MiB thread stack (#220: it did, with one
/// `elem.addr`, while the walk recursed once per name). The fnptr at the chain's end makes a
/// non-constant index a verify error, so the whole chain is walked.
#[test]
fn a_deep_chain_of_struct_names_does_not_overflow_the_stack() {
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(|| {
            let mut m = name_chain(20_000, 1, true);
            // A non-constant index: the rule must look through all 20000 names.
            for f in &mut m.fns {
                for i in f.blocks.iter_mut().flat_map(|b| &mut b.insts) {
                    if let Op::ElemAddr(_, x) = &mut i.op {
                        *x = "%i".into();
                    }
                }
                if f.name == "@run" {
                    f.params.push(("%i".into(), u(32)));
                }
            }
            let errs = verify(&m).expect_err("a non-constant index into fnptr memory");
            assert!(
                errs.iter()
                    .any(|d| d.msg.contains("an array of function pointers")),
                "{errs:?}"
            );
            let accepted = name_chain(20_000, 1, false);
            verify(&accepted).unwrap_or_else(|e| panic!("{e:?}"));
        })
        .unwrap()
        .join()
        .unwrap();
}
