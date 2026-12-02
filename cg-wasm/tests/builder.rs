//! The function builder rejects every invalid sequence at the call that adds
//! it and leaves the body unchanged, so an invalid module cannot be built
//! silently. Valid modules built here are also run on Node.js (`node.rs`).

use Instr::*;
use NumOp::*;
use cg_wasm::*;

fn v() -> FuncType {
    FuncType::new(&[], &[])
}

fn module_with_memory() -> Module {
    let mut m = Module::new();
    m.add_memory(MemoryType {
        limits: Limits::new(1, None),
    })
    .unwrap();
    m
}

/// Builds `[] -> results` with `prefix`, then checks that `bad` is rejected
/// with a message containing `msg`, and that the builder still accepts
/// `rest` and finishes.
fn rejects(m: &Module, f: FuncIdx, prefix: &[Instr], bad: Instr, msg: &str, rest: &[Instr]) {
    let mut b = m.func(f).unwrap();
    b.ops(prefix.iter().cloned()).unwrap();
    let before = b.stack().to_vec();
    let e = b.op(bad.clone()).expect_err(&format!("{bad:?} accepted"));
    assert!(e.msg.contains(msg), "{bad:?}: {e}");
    assert_eq!(
        b.stack(),
        before,
        "the stack changed after a rejected {bad:?}"
    );
    b.ops(rest.iter().cloned()).unwrap();
    b.finish().unwrap();
}

#[test]
fn operand_types_are_checked() {
    let mut m = Module::new();
    let f = m.declare_func(FuncType::new(&[], &[ValType::I32])).unwrap();
    rejects(
        &m,
        f,
        &[I64Const(1)],
        Num(I32Add),
        "expected i32, found i64",
        &[Drop, I32Const(0)],
    );
    rejects(&m, f, &[I32Const(1)], Num(I32Add), "empty", &[]);
    rejects(&m, f, &[], Num(I32Eqz), "empty", &[I32Const(0)]);
    rejects(
        &m,
        f,
        &[F32Const(1.0)],
        LocalGet(0),
        "no local 0",
        &[Num(I32TruncSatF32S)],
    );
}

#[test]
fn results_and_block_ends_are_checked() {
    let mut m = Module::new();
    let f = m.declare_func(FuncType::new(&[], &[ValType::I32])).unwrap();
    // nothing on the stack at the end
    assert!(
        m.func(f)
            .unwrap()
            .finish()
            .unwrap_err()
            .msg
            .contains("empty")
    );
    // too much on the stack at the end
    let mut b = m.func(f).unwrap();
    b.ops([I32Const(1), I32Const(2)]).unwrap();
    assert!(b.finish().unwrap_err().msg.contains("left on the stack"));
    // a block left open
    let mut b = m.func(f).unwrap();
    b.block(BlockType::Empty).unwrap();
    assert!(b.finish().unwrap_err().msg.contains("not ended"));
    // a block whose result is missing at its end
    rejects(
        &m,
        f,
        &[Block(BlockType::Value(ValType::I32))],
        End,
        "empty",
        &[I32Const(1), End],
    );
    // a block with a value left over
    rejects(
        &m,
        f,
        &[Block(BlockType::Empty), I32Const(1)],
        End,
        "left on the stack",
        &[Drop, End, I32Const(0)],
    );
    // `end` of the function body goes through `finish`
    rejects(&m, f, &[I32Const(0)], End, "finish", &[]);
    // `else` without `if`
    rejects(
        &m,
        f,
        &[Block(BlockType::Empty)],
        Else,
        "without an open `if`",
        &[End, I32Const(0)],
    );
    // `if` with a result needs `else`
    rejects(
        &m,
        f,
        &[I32Const(1), If(BlockType::Value(ValType::I32)), I32Const(2)],
        End,
        "needs an `else`",
        &[Else, I32Const(3), End],
    );
    // the condition of `if` is i32
    rejects(
        &m,
        f,
        &[I64Const(1)],
        If(BlockType::Empty),
        "expected i32",
        &[Drop, I32Const(0)],
    );
}

#[test]
fn branches_are_checked() {
    let mut m = Module::new();
    let f = m.declare_func(FuncType::new(&[], &[ValType::I32])).unwrap();
    // a branch past the function's labels
    rejects(&m, f, &[], Br(1), "only 1 labels", &[I32Const(0)]);
    // a branch to a block with a result needs that value
    rejects(
        &m,
        f,
        &[Block(BlockType::Value(ValType::I32))],
        Br(0),
        "empty",
        &[I32Const(1), End],
    );
    // br_table targets must agree in arity
    rejects(
        &m,
        f,
        &[
            Block(BlockType::Value(ValType::I32)),
            Block(BlockType::Empty),
            I32Const(7),
            I32Const(0),
        ],
        BrTable(vec![0], 1),
        "carries",
        &[Drop, Drop, End, I32Const(1), End],
    );
    // after `br`, the rest of the block is unreachable and typed as unknown
    let mut b = m.func(f).unwrap();
    b.ops([
        Block(BlockType::Value(ValType::I32)),
        I32Const(1),
        Br(0),
        Num(I32Add),
        End,
    ])
    .unwrap();
    b.finish().unwrap();
    // after `return`, anything type-checks up to the end
    let mut b = m.func(f).unwrap();
    b.ops([I32Const(1), Return, Num(I64Add), Drop]).unwrap();
    b.finish().unwrap();
}

#[test]
fn labels_cannot_outlive_their_construct() {
    let mut m = Module::new();
    let f = m.declare_func(v()).unwrap();
    let mut b = m.func(f).unwrap();
    let outer = b.block(BlockType::Empty).unwrap();
    let inner = b.loop_(BlockType::Empty).unwrap();
    b.op(I32Const(0)).unwrap();
    b.br_if(inner).unwrap();
    b.end().unwrap();
    // `inner` has ended; a new block now sits at its depth
    let other = b.block(BlockType::Empty).unwrap();
    let e = b.br(inner).unwrap_err();
    assert!(e.msg.contains("has ended"), "{e}");
    b.br(other).unwrap();
    b.end().unwrap();
    b.br(outer).unwrap();
    b.end().unwrap();
    b.finish().unwrap();
}

#[test]
fn branch_depths_are_computed_from_labels() {
    let mut m = Module::new();
    let f = m
        .declare_func(FuncType::new(&[ValType::I32], &[ValType::I32]))
        .unwrap();
    let mut b = m.func(f).unwrap();
    let a = b.block(BlockType::Empty).unwrap();
    let c = b.block(BlockType::Empty).unwrap();
    let d = b.block(BlockType::Empty).unwrap();
    b.local_get(LocalIdx(0)).unwrap();
    b.br_table(&[d, c], a).unwrap();
    b.end().unwrap();
    b.end().unwrap();
    b.end().unwrap();
    b.op(I32Const(0)).unwrap();
    let body = b.finish().unwrap();
    // block block block local.get 0 br_table [0 1] 2 end end end i32.const 0 end
    #[rustfmt::skip]
    let want = [
        0x02, 0x40, 0x02, 0x40, 0x02, 0x40, 0x20, 0x00,
        0x0e, 0x02, 0x00, 0x01, 0x02, 0x0b, 0x0b, 0x0b, 0x41, 0x00, 0x0b,
    ];
    assert_eq!(body.code(), want);
}

#[test]
fn index_spaces_are_checked() {
    let mut m = module_with_memory();
    let g = m
        .add_global(
            GlobalType {
                val: ValType::I32,
                mutable: false,
            },
            ConstExpr::I32(1),
        )
        .unwrap();
    let f = m.declare_func(v()).unwrap();
    rejects(&m, f, &[], Call(9), "no function 9", &[]);
    rejects(&m, f, &[], GlobalGet(9), "no global 9", &[]);
    rejects(&m, f, &[I32Const(1)], GlobalSet(g.0), "immutable", &[Drop]);
    rejects(&m, f, &[I32Const(0)], TableGet(0), "no table 0", &[Drop]);
    rejects(&m, f, &[], DataDrop(0), "no data segment 0", &[]);
    rejects(&m, f, &[], ElemDrop(0), "no element segment 0", &[]);
    rejects(
        &m,
        f,
        &[I32Const(0)],
        CallIndirect { ty: 0, table: 0 },
        "no table 0",
        &[Drop],
    );
    // a type index beyond the type section
    m.add_table(TableType {
        elem: RefType::FuncRef,
        limits: Limits::new(1, None),
    })
    .unwrap();
    rejects(
        &m,
        f,
        &[I32Const(0)],
        CallIndirect { ty: 5, table: 0 },
        "no type 5",
        &[Drop],
    );
}

#[test]
fn memory_access_is_checked() {
    let mut m = Module::new();
    let f = m.declare_func(v()).unwrap();
    rejects(
        &m,
        f,
        &[I32Const(0)],
        Load(LoadOp::I32, MemArg::new(2, 0)),
        "no memory",
        &[Drop],
    );
    rejects(&m, f, &[], MemorySize, "no memory", &[]);
    let mut m = module_with_memory();
    let f = m.declare_func(v()).unwrap();
    // alignment above the natural one
    rejects(
        &m,
        f,
        &[I32Const(0)],
        Load(LoadOp::I32_16U, MemArg::new(2, 0)),
        "exceeds the natural",
        &[Drop],
    );
    rejects(
        &m,
        f,
        &[I32Const(0), I64Const(0)],
        Store(StoreOp::I64_32, MemArg::new(3, 0)),
        "exceeds",
        &[Drop, Drop],
    );
    // the stored value's type
    rejects(
        &m,
        f,
        &[I32Const(0), I32Const(0)],
        Store(StoreOp::F32, MemArg::new(2, 0)),
        "expected f32",
        &[Drop, Drop],
    );
}

#[test]
fn reference_types_are_checked() {
    let mut m = Module::new();
    let fr = m
        .add_table(TableType {
            elem: RefType::FuncRef,
            limits: Limits::new(1, None),
        })
        .unwrap();
    let xr = m
        .add_table(TableType {
            elem: RefType::ExternRef,
            limits: Limits::new(1, None),
        })
        .unwrap();
    let f = m
        .declare_func(FuncType::new(&[ValType::EXTERNREF], &[]))
        .unwrap();
    // an externref into a funcref table
    rejects(
        &m,
        f,
        &[I32Const(0), LocalGet(0)],
        TableSet(fr.0),
        "expected funcref, found externref",
        &[Drop, Drop],
    );
    let mut b = m.func(f).unwrap();
    b.ops([I32Const(0), LocalGet(0), TableSet(xr.0)]).unwrap();
    b.finish().unwrap();
    // untyped select on references
    rejects(
        &m,
        f,
        &[LocalGet(0), RefNull(RefType::ExternRef), I32Const(1)],
        Select(None),
        "untyped `select`",
        &[Select(Some(ValType::EXTERNREF)), Drop],
    );
    // ref.is_null takes a reference
    rejects(
        &m,
        f,
        &[I32Const(0)],
        RefIsNull,
        "expected a reference",
        &[Drop],
    );
    // call_indirect only through funcref tables
    rejects(
        &m,
        f,
        &[I32Const(0)],
        CallIndirect { ty: 0, table: xr.0 },
        "not funcref",
        &[Drop],
    );
    // table.copy between tables of different element types
    rejects(
        &m,
        f,
        &[I32Const(0), I32Const(0), I32Const(0)],
        TableCopy {
            dst: fr.0,
            src: xr.0,
        },
        "table.copy",
        &[Drop, Drop, Drop],
    );
}

#[test]
fn ref_func_needs_a_declaration() {
    let mut m = Module::new();
    let g = m.declare_func(v()).unwrap();
    m.set_body(m.func(g).unwrap().finish().unwrap()).unwrap();
    m.define(FuncType::new(&[], &[ValType::FUNCREF]), |b| {
        b.op(RefFunc(g.0))
    })
    .unwrap();
    let e = m.encode().unwrap_err();
    assert!(
        e.msg
            .contains("which no element segment, export or global declares"),
        "{e}"
    );
    m.add_elem(ElemSegment {
        mode: ElemMode::Declarative,
        funcs: vec![g],
    })
    .unwrap();
    m.encode().unwrap();
}

#[test]
fn module_level_checks() {
    let mut m = Module::new();
    // multi-value is not in the W10 list
    assert!(
        m.add_type(FuncType::new(&[], &[ValType::I32, ValType::I32]))
            .is_err()
    );
    // imports come before definitions
    m.define(v(), |_| Ok(())).unwrap();
    assert!(m.import_func("js", "f", v()).is_err());
    // one memory
    m.add_memory(MemoryType {
        limits: Limits::new(1, None),
    })
    .unwrap();
    assert!(
        m.add_memory(MemoryType {
            limits: Limits::new(1, None)
        })
        .is_err()
    );
    // limits
    let mut m2 = Module::new();
    assert!(
        m2.add_memory(MemoryType {
            limits: Limits::new(2, Some(1))
        })
        .is_err()
    );
    assert!(
        m2.add_memory(MemoryType {
            limits: Limits::new(65_537, None)
        })
        .is_err()
    );
    // export names are unique and name existing items
    m.export("f", ExportKind::Func(FuncIdx(0))).unwrap();
    assert!(m.export("f", ExportKind::Memory).is_err());
    assert!(m.export("g", ExportKind::Func(FuncIdx(5))).is_err());
    assert!(m.export("t", ExportKind::Table(TableIdx(0))).is_err());
    // global initializers: type and constness
    assert!(
        m.add_global(
            GlobalType {
                val: ValType::I64,
                mutable: false
            },
            ConstExpr::I32(0)
        )
        .is_err()
    );
    assert!(
        m.add_global(
            GlobalType {
                val: ValType::EXTERNREF,
                mutable: true
            },
            ConstExpr::RefNull(RefType::ExternRef)
        )
        .is_ok()
    );
    // global.get in a constant: only imported, immutable globals
    let mut m3 = Module::new();
    let imp = m3
        .import_global(
            "js",
            "g",
            GlobalType {
                val: ValType::I32,
                mutable: true,
            },
        )
        .unwrap();
    assert!(
        m3.add_global(
            GlobalType {
                val: ValType::I32,
                mutable: false
            },
            ConstExpr::GlobalGet(imp)
        )
        .is_err()
    );
    let imp2 = m3
        .import_global(
            "js",
            "h",
            GlobalType {
                val: ValType::I32,
                mutable: false,
            },
        )
        .unwrap();
    let own = m3
        .add_global(
            GlobalType {
                val: ValType::I32,
                mutable: false,
            },
            ConstExpr::GlobalGet(imp2),
        )
        .unwrap();
    assert!(
        m3.add_global(
            GlobalType {
                val: ValType::I32,
                mutable: false
            },
            ConstExpr::GlobalGet(own)
        )
        .is_err()
    );
    // a function without a body
    let mut m4 = Module::new();
    m4.declare_func(v()).unwrap();
    assert!(m4.encode().unwrap_err().msg.contains("no body"));
    // a body checked against another module
    let mut m5 = Module::new();
    let f5 = m5.declare_func(v()).unwrap();
    let mut m6 = Module::new();
    m6.declare_func(v()).unwrap();
    let body = m6.func(f5).unwrap().finish().unwrap();
    assert!(m5.set_body(body).is_err());
    // active segments
    assert!(
        m4.add_data(DataSegment {
            mode: DataMode::Active {
                offset: ConstExpr::I32(0)
            },
            bytes: vec![]
        })
        .is_err()
    );
    let xr = m4
        .add_table(TableType {
            elem: RefType::ExternRef,
            limits: Limits::new(1, None),
        })
        .unwrap();
    assert!(
        m4.add_elem(ElemSegment {
            mode: ElemMode::Active {
                table: xr,
                offset: ConstExpr::I32(0)
            },
            funcs: vec![]
        })
        .is_err()
    );
}

#[test]
fn a_clone_is_another_module() {
    let mut m = Module::new();
    let f = m.declare_func(v()).unwrap();
    let mut c = m.clone();
    // a body checked against the original does not go into the clone, and
    // the other way round; neither panics
    let body = m.func(f).unwrap().finish().unwrap();
    let e = c.set_body(body).unwrap_err();
    assert!(e.msg.contains("another module"), "{e}");
    let body = c.func(f).unwrap().finish().unwrap();
    assert!(m.set_body(body).is_err());
    // each still takes its own
    let body = c.func(f).unwrap().finish().unwrap();
    c.set_body(body).unwrap();
    c.encode().unwrap();
}

#[test]
fn a_rejected_op_leaves_features_unchanged() {
    let mut m = Module::new();
    let f = m.declare_func(v()).unwrap();
    let mut b = m.func(f).unwrap();
    // `if (result externref)` with no condition: rejected after the block
    // type was looked at
    assert!(b.op(If(BlockType::Value(ValType::EXTERNREF))).is_err());
    // so is a ref.func of a missing function
    assert!(b.op(RefFunc(7)).is_err());
    let body = b.finish().unwrap();
    m.set_body(body).unwrap();
    assert!(m.features().is_empty(), "{:?}", m.features());
    m.encode().unwrap();
}

#[test]
fn labels_belong_to_their_builder() {
    let mut m = Module::new();
    let f = m.declare_func(v()).unwrap();
    let g = m.declare_func(v()).unwrap();
    let mut a = m.func(f).unwrap();
    let mut b = m.func(g).unwrap();
    let la = a.block(BlockType::Empty).unwrap();
    let _lb = b.block(BlockType::Empty).unwrap();
    // same index and frame id in `b`, but not its label
    let e = b.br(la).unwrap_err();
    assert!(e.msg.contains("another function builder"), "{e}");
    a.br(la).unwrap();
}

#[test]
fn v8_limits_are_enforced() {
    use cg_wasm::module::limits;
    let mut m = Module::new();
    let big = |min| TableType {
        elem: RefType::ExternRef,
        limits: Limits::new(min, None),
    };
    assert!(m.add_table(big(limits::TABLE_SIZE)).is_ok());
    let e = m.add_table(big(limits::TABLE_SIZE + 1)).unwrap_err();
    assert!(e.msg.contains("exceed"), "{e}");
    assert!(
        m.add_table(TableType {
            elem: RefType::FuncRef,
            limits: Limits::new(0, Some(limits::TABLE_SIZE + 1)),
        })
        .is_err()
    );
    // memory pages
    assert!(
        Module::new()
            .add_memory(MemoryType {
                limits: Limits::new(0, Some(limits::MEMORY_PAGES + 1)),
            })
            .is_err()
    );
    // parameters of a function type
    let params = vec![ValType::I32; limits::PARAMS + 1];
    let e = m.add_type(FuncType::new(&params, &[])).unwrap_err();
    assert!(e.msg.contains("V8"), "{e}");
    // locals of a function
    let f = m.declare_func(v()).unwrap();
    let mut b = m.func(f).unwrap();
    for _ in 0..=limits::LOCALS {
        b.local(ValType::I32);
    }
    let e = b.finish().unwrap_err();
    assert!(e.msg.contains("locals"), "{e}");
    let mut b = m.func(f).unwrap();
    for _ in 0..limits::LOCALS {
        b.local(ValType::I32);
    }
    let body = b.finish().unwrap();
    m.set_body(body).unwrap();
    // br_table targets
    let g = m.declare_func(v()).unwrap();
    let mut b = m.func(g).unwrap();
    b.op(I32Const(0)).unwrap();
    let e = b
        .op(BrTable(vec![0; limits::BR_TABLE_TARGETS + 1], 0))
        .unwrap_err();
    assert!(e.msg.contains("br_table"), "{e}");
    // long names
    let long = "x".repeat(limits::STRING_BYTES + 1);
    assert!(m.export(&long, ExportKind::Func(f)).is_err());
}

#[test]
fn instruction_features() {
    assert_eq!(
        TableInit { elem: 0, table: 0 }.feature(),
        Feature::BulkMemory
    );
    assert_eq!(TableCopy { dst: 0, src: 0 }.feature(), Feature::BulkMemory);
    assert_eq!(
        TableInit { elem: 0, table: 1 }.feature(),
        Feature::ReferenceTypes
    );
    assert_eq!(
        TableCopy { dst: 0, src: 1 }.feature(),
        Feature::ReferenceTypes
    );
    assert_eq!(
        CallIndirect { ty: 0, table: 1 }.feature(),
        Feature::ReferenceTypes
    );
    // a body with table.copy on table 1 reports both
    let mut m = Module::new();
    for _ in 0..2 {
        m.add_table(TableType {
            elem: RefType::FuncRef,
            limits: Limits::new(1, None),
        })
        .unwrap();
    }
    m.define(v(), |b| {
        b.ops([
            I32Const(0),
            I32Const(0),
            I32Const(0),
            TableCopy { dst: 1, src: 1 },
        ])
    })
    .unwrap();
    let fs = m.features();
    assert!(fs.contains(&Feature::BulkMemory) && fs.contains(&Feature::ReferenceTypes));
}
