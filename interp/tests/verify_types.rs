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
