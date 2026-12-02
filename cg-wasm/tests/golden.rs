//! Golden bytes, derived by hand from the core spec (chapter 5, "Binary
//! Format"). No external assembler is used (CONSTITUTION 2.5): each expected
//! byte string is written out field by field in the comments.

use cg_wasm::leb128;
use cg_wasm::*;

fn u32_leb(v: u32) -> Vec<u8> {
    let mut o = vec![];
    leb128::write_u32(&mut o, v);
    o
}

fn i64_leb(v: i64) -> Vec<u8> {
    let mut o = vec![];
    leb128::write_i64(&mut o, v);
    o
}

fn enc(i: Instr) -> Vec<u8> {
    let mut o = vec![];
    i.encode(&mut o);
    o
}

const HEADER: [u8; 8] = [0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];

#[test]
fn leb128_unsigned() {
    assert_eq!(u32_leb(0), [0x00]);
    assert_eq!(u32_leb(127), [0x7f]);
    assert_eq!(u32_leb(128), [0x80, 0x01]);
    // the classic example: 624485 = 0b100110_0001110_1100101
    assert_eq!(u32_leb(624_485), [0xe5, 0x8e, 0x26]);
    assert_eq!(u32_leb(u32::MAX), [0xff, 0xff, 0xff, 0xff, 0x0f]);
}

#[test]
fn leb128_signed() {
    assert_eq!(i64_leb(0), [0x00]);
    assert_eq!(i64_leb(63), [0x3f]);
    // 64 needs a second byte: bit 6 of the first would read as the sign
    assert_eq!(i64_leb(64), [0xc0, 0x00]);
    assert_eq!(i64_leb(-1), [0x7f]);
    assert_eq!(i64_leb(-64), [0x40]);
    assert_eq!(i64_leb(-65), [0xbf, 0x7f]);
    assert_eq!(i64_leb(-123_456), [0xc0, 0xbb, 0x78]);
    let mut o = vec![];
    leb128::write_i32(&mut o, i32::MIN);
    assert_eq!(o, [0x80, 0x80, 0x80, 0x80, 0x78]);
    // 63 one bits: nine full groups, then 0x00 because bit 6 of the ninth
    // group is set and the value is positive
    let mut max = vec![0xff; 9];
    max.push(0x00);
    assert_eq!(i64_leb(i64::MAX), max);
    let mut min = vec![0x80; 9];
    min.push(0x7f);
    assert_eq!(i64_leb(i64::MIN), min);
}

#[test]
fn leb128_round_trips() {
    for v in [0u32, 1, 127, 128, 16_383, 16_384, 1 << 28, u32::MAX] {
        let b = u32_leb(v);
        assert_eq!(leb128::read_u32(&b), Some((v, b.len())));
    }
    for v in [
        0i64,
        1,
        -1,
        63,
        64,
        -64,
        -65,
        i64::from(i32::MIN),
        i64::MIN,
        i64::MAX,
    ] {
        let b = i64_leb(v);
        assert_eq!(leb128::read_i64(&b), Some((v, b.len())), "{v}");
    }
    assert_eq!(
        leb128::read_u32(&[0x80, 0x80, 0x80, 0x80, 0x10]),
        None,
        "out of u32 range"
    );
    assert_eq!(leb128::read_u32(&[0x80]), None, "truncated");
}

#[test]
fn empty_module_is_the_header() {
    assert_eq!(Module::new().encode().unwrap(), HEADER);
}

#[test]
fn add_module() {
    let mut m = Module::new();
    let ty = FuncType::new(&[ValType::I32, ValType::I32], &[ValType::I32]);
    let add = m
        .define(ty, |f| {
            f.ops([
                Instr::LocalGet(0),
                Instr::LocalGet(1),
                Instr::Num(NumOp::I32Add),
            ])
        })
        .unwrap();
    m.export("add", ExportKind::Func(add)).unwrap();
    let mut want = HEADER.to_vec();
    #[rustfmt::skip]
    want.extend([
        // type section (1), 7 bytes: 1 type; func 0x60, 2 params i32 i32, 1 result i32
        0x01, 0x07, 0x01, 0x60, 0x02, 0x7f, 0x7f, 0x01, 0x7f,
        // function section (3), 2 bytes: 1 function of type 0
        0x03, 0x02, 0x01, 0x00,
        // export section (7), 7 bytes: 1 export "add", kind func, index 0
        0x07, 0x07, 0x01, 0x03, b'a', b'd', b'd', 0x00, 0x00,
        // code section (10), 9 bytes: 1 body of 7 bytes: 0 local runs,
        // local.get 0, local.get 1, i32.add, end
        0x0a, 0x09, 0x01, 0x07, 0x00, 0x20, 0x00, 0x20, 0x01, 0x6a, 0x0b,
    ]);
    assert_eq!(m.encode().unwrap(), want);
    assert!(!m.has_start());
    assert!(m.features().is_empty(), "MVP only: {:?}", m.features());
}

#[test]
fn locals_are_grouped_in_runs() {
    let mut m = Module::new();
    m.define(FuncType::new(&[], &[]), |f| {
        f.local(ValType::I32);
        f.local(ValType::I32);
        f.local(ValType::I64);
        f.local(ValType::I32);
        Ok(())
    })
    .unwrap();
    let b = m.encode().unwrap();
    #[rustfmt::skip]
    let code = [
        // code section, 1 body of 8 bytes: 3 runs (2 x i32, 1 x i64,
        // 1 x i32), then end
        0x0a, 0x0a, 0x01, 0x08, 0x03, 0x02, 0x7f, 0x01, 0x7e, 0x01, 0x7f, 0x0b,
    ];
    assert!(b.ends_with(&code), "{b:02x?}");
}

#[test]
fn imports_memory_globals_tables_data_elements() {
    let mut m = Module::new();
    // import "js" "f": func of type 0 ([] -> [])
    let f = m.import_func("js", "f", FuncType::new(&[], &[])).unwrap();
    m.add_table(TableType {
        elem: RefType::FuncRef,
        limits: Limits::new(1, None),
    })
    .unwrap();
    m.add_table(TableType {
        elem: RefType::ExternRef,
        limits: Limits::new(1, Some(2)),
    })
    .unwrap();
    m.add_memory(MemoryType {
        limits: Limits::new(1, None),
    })
    .unwrap();
    m.add_global(
        GlobalType {
            val: ValType::I64,
            mutable: true,
        },
        ConstExpr::I64(-1),
    )
    .unwrap();
    m.add_elem(ElemSegment {
        mode: ElemMode::Active {
            table: TableIdx(0),
            offset: ConstExpr::I32(0),
        },
        funcs: vec![f],
    })
    .unwrap();
    m.add_data(DataSegment {
        mode: DataMode::Active {
            offset: ConstExpr::I32(8),
        },
        bytes: b"hi".to_vec(),
    })
    .unwrap();
    let mut want = HEADER.to_vec();
    #[rustfmt::skip]
    want.extend([
        // type: 1 type, [] -> []
        0x01, 0x04, 0x01, 0x60, 0x00, 0x00,
        // import: 1 import, "js" "f", func, type 0
        0x02, 0x08, 0x01, 0x02, b'j', b's', 0x01, b'f', 0x00, 0x00,
        // table: 2 tables; funcref min 1; externref min 1 max 2
        0x04, 0x08, 0x02, 0x70, 0x00, 0x01, 0x6f, 0x01, 0x01, 0x02,
        // memory: 1 memory, min 1 page, no max
        0x05, 0x03, 0x01, 0x00, 0x01,
        // global: 1 global, i64 mutable, init i64.const -1; end
        0x06, 0x06, 0x01, 0x7e, 0x01, 0x42, 0x7f, 0x0b,
        // element: 1 segment, flags 0 (active, table 0, funcref),
        // offset i32.const 0; end, 1 function: 0
        0x09, 0x07, 0x01, 0x00, 0x41, 0x00, 0x0b, 0x01, 0x00,
        // data: 1 segment, flags 0 (active, memory 0), offset i32.const 8;
        // end, 2 bytes "hi"
        0x0b, 0x08, 0x01, 0x00, 0x41, 0x08, 0x0b, 0x02, b'h', b'i',
    ]);
    assert_eq!(m.encode().unwrap(), want);
}

#[test]
fn segment_forms_of_bulk_memory_and_reference_types() {
    let mut m = Module::new();
    m.add_table(TableType {
        elem: RefType::ExternRef,
        limits: Limits::new(0, None),
    })
    .unwrap();
    m.add_table(TableType {
        elem: RefType::FuncRef,
        limits: Limits::new(1, None),
    })
    .unwrap();
    m.add_memory(MemoryType {
        limits: Limits::new(0, Some(1)),
    })
    .unwrap();
    let f = m.define(FuncType::new(&[], &[]), |_| Ok(())).unwrap();
    // active into table 1: flags 2 with a table index and an elemkind
    m.add_elem(ElemSegment {
        mode: ElemMode::Active {
            table: TableIdx(1),
            offset: ConstExpr::I32(0),
        },
        funcs: vec![f],
    })
    .unwrap();
    m.add_elem(ElemSegment {
        mode: ElemMode::Passive,
        funcs: vec![f],
    })
    .unwrap();
    m.add_elem(ElemSegment {
        mode: ElemMode::Declarative,
        funcs: vec![f],
    })
    .unwrap();
    m.add_data(DataSegment {
        mode: DataMode::Passive,
        bytes: vec![7],
    })
    .unwrap();
    let b = m.encode().unwrap();
    #[rustfmt::skip]
    let elem = [
        // element: 3 segments
        0x09, 0x11, 0x03,
        // flags 2: table 1, offset i32.const 0; end, elemkind 0x00, 1 func: 0
        0x02, 0x01, 0x41, 0x00, 0x0b, 0x00, 0x01, 0x00,
        // flags 1: passive, elemkind 0x00, 1 func: 0
        0x01, 0x00, 0x01, 0x00,
        // flags 3: declarative, elemkind 0x00, 1 func: 0
        0x03, 0x00, 0x01, 0x00,
    ];
    assert!(b.windows(elem.len()).any(|w| w == elem), "{b:02x?}");
    // memory with a maximum: flag 1, min 0, max 1
    assert!(
        b.windows(6)
            .any(|w| w == [0x05, 0x04, 0x01, 0x01, 0x00, 0x01]),
        "{b:02x?}"
    );
    // data: 1 segment, flags 1 (passive), 1 byte
    assert!(
        b.ends_with(&[0x0b, 0x04, 0x01, 0x01, 0x01, 0x07]),
        "{b:02x?}"
    );
    // no body uses memory.init or data.drop, so no data count section (12)
    assert!(!b.windows(3).any(|w| w == [0x0c, 0x01, 0x01]));
    let fs = m.features();
    assert!(fs.contains(&Feature::BulkMemory) && fs.contains(&Feature::ReferenceTypes));
}

#[test]
fn data_count_section_comes_before_code() {
    let mut m = Module::new();
    m.add_memory(MemoryType {
        limits: Limits::new(1, None),
    })
    .unwrap();
    m.add_data(DataSegment {
        mode: DataMode::Passive,
        bytes: vec![1, 2],
    })
    .unwrap();
    m.define(FuncType::new(&[], &[]), |f| f.ops([Instr::DataDrop(0)]))
        .unwrap();
    let b = m.encode().unwrap();
    #[rustfmt::skip]
    let tail = [
        // data count (12): 1 segment
        0x0c, 0x01, 0x01,
        // code: 1 body of 5 bytes: no locals, data.drop 0 (0xfc 9 0), end
        0x0a, 0x07, 0x01, 0x05, 0x00, 0xfc, 0x09, 0x00, 0x0b,
        // data: passive, 2 bytes
        0x0b, 0x05, 0x01, 0x01, 0x02, 0x01, 0x02,
    ];
    assert!(b.ends_with(&tail), "{b:02x?}");
}

#[test]
fn start_section() {
    // W2 says programs have none; the writer still encodes the format.
    let mut m = Module::new();
    let f = m.define(FuncType::new(&[], &[]), |_| Ok(())).unwrap();
    m.set_start(f).unwrap();
    assert!(m.has_start());
    let b = m.encode().unwrap();
    // start (8): function 0, between function (3) and code (10)
    assert!(
        b.windows(6)
            .any(|w| w == [0x03, 0x02, 0x01, 0x00, 0x08, 0x01]),
        "{b:02x?}"
    );
    let g = m
        .define(FuncType::new(&[ValType::I32], &[]), |_| Ok(()))
        .unwrap();
    assert!(m.set_start(g).is_err(), "start must be [] -> []");
}

#[test]
fn name_and_custom_sections() {
    let mut m = Module::new();
    let f = m
        .define(FuncType::new(&[ValType::I32], &[]), |_| Ok(()))
        .unwrap();
    m.set_module_name("m");
    m.name_func(f, "f");
    m.name_local(f, LocalIdx(0), "x");
    m.add_custom("hi", vec![1, 2]).unwrap();
    assert!(m.add_custom("name", vec![]).is_err());
    let b = m.encode().unwrap();
    #[rustfmt::skip]
    let tail = [
        // custom "hi": payload 1 2
        0x00, 0x05, 0x02, b'h', b'i', 0x01, 0x02,
        // custom "name", 23 bytes
        0x00, 0x17, 0x04, b'n', b'a', b'm', b'e',
        // module name (0), 2 bytes: "m"
        0x00, 0x02, 0x01, b'm',
        // function names (1), 4 bytes: 1 entry, function 0 "f"
        0x01, 0x04, 0x01, 0x00, 0x01, b'f',
        // local names (2), 6 bytes: 1 function: 0, 1 local: 0 "x"
        0x02, 0x06, 0x01, 0x00, 0x01, 0x00, 0x01, b'x',
    ];
    assert!(b.ends_with(&tail), "{b:02x?}");
}

#[test]
fn instruction_encodings() {
    use Instr::*;
    let cases: Vec<(Instr, Vec<u8>)> = vec![
        (Unreachable, vec![0x00]),
        (Nop, vec![0x01]),
        (Block(BlockType::Empty), vec![0x02, 0x40]),
        (Loop(BlockType::Value(ValType::I32)), vec![0x03, 0x7f]),
        (If(BlockType::Value(ValType::I64)), vec![0x04, 0x7e]),
        (If(BlockType::Value(ValType::EXTERNREF)), vec![0x04, 0x6f]),
        (Else, vec![0x05]),
        (End, vec![0x0b]),
        (Br(1), vec![0x0c, 0x01]),
        (BrIf(200), vec![0x0d, 0xc8, 0x01]),
        (BrTable(vec![0, 1], 2), vec![0x0e, 0x02, 0x00, 0x01, 0x02]),
        (Return, vec![0x0f]),
        (Call(300), vec![0x10, 0xac, 0x02]),
        (CallIndirect { ty: 1, table: 0 }, vec![0x11, 0x01, 0x00]),
        (CallIndirect { ty: 1, table: 2 }, vec![0x11, 0x01, 0x02]),
        (RefNull(RefType::ExternRef), vec![0xd0, 0x6f]),
        (RefNull(RefType::FuncRef), vec![0xd0, 0x70]),
        (RefIsNull, vec![0xd1]),
        (RefFunc(5), vec![0xd2, 0x05]),
        (Drop, vec![0x1a]),
        (Select(None), vec![0x1b]),
        (Select(Some(ValType::EXTERNREF)), vec![0x1c, 0x01, 0x6f]),
        (LocalGet(0), vec![0x20, 0x00]),
        (LocalSet(1), vec![0x21, 0x01]),
        (LocalTee(2), vec![0x22, 0x02]),
        (GlobalGet(3), vec![0x23, 0x03]),
        (GlobalSet(4), vec![0x24, 0x04]),
        (TableGet(0), vec![0x25, 0x00]),
        (TableSet(1), vec![0x26, 0x01]),
        (
            TableInit { elem: 1, table: 2 },
            vec![0xfc, 0x0c, 0x01, 0x02],
        ),
        (ElemDrop(1), vec![0xfc, 0x0d, 0x01]),
        (TableCopy { dst: 1, src: 2 }, vec![0xfc, 0x0e, 0x01, 0x02]),
        (TableGrow(0), vec![0xfc, 0x0f, 0x00]),
        (TableSize(0), vec![0xfc, 0x10, 0x00]),
        (TableFill(1), vec![0xfc, 0x11, 0x01]),
        (Load(LoadOp::I32, MemArg::new(2, 0)), vec![0x28, 0x02, 0x00]),
        (
            Load(LoadOp::I64_32U, MemArg::new(2, 16)),
            vec![0x35, 0x02, 0x10],
        ),
        (
            Load(LoadOp::F64, MemArg::new(3, 128)),
            vec![0x2b, 0x03, 0x80, 0x01],
        ),
        (
            Store(StoreOp::I32_8, MemArg::new(0, 0)),
            vec![0x3a, 0x00, 0x00],
        ),
        (
            Store(StoreOp::I64_32, MemArg::new(2, 4)),
            vec![0x3e, 0x02, 0x04],
        ),
        (MemorySize, vec![0x3f, 0x00]),
        (MemoryGrow, vec![0x40, 0x00]),
        (MemoryInit(3), vec![0xfc, 0x08, 0x03, 0x00]),
        (DataDrop(3), vec![0xfc, 0x09, 0x03]),
        (MemoryCopy, vec![0xfc, 0x0a, 0x00, 0x00]),
        (MemoryFill, vec![0xfc, 0x0b, 0x00]),
        (I32Const(-1), vec![0x41, 0x7f]),
        (I32Const(64), vec![0x41, 0xc0, 0x00]),
        (I64Const(-123_456), vec![0x42, 0xc0, 0xbb, 0x78]),
        // 1.0f32 = 0x3f800000, little-endian
        (F32Const(1.0), vec![0x43, 0x00, 0x00, 0x80, 0x3f]),
        // 1.0f64 = 0x3ff0000000000000, little-endian
        (F64Const(1.0), vec![0x44, 0, 0, 0, 0, 0, 0, 0xf0, 0x3f]),
        (Num(NumOp::I32Eqz), vec![0x45]),
        (Num(NumOp::I64Add), vec![0x7c]),
        (Num(NumOp::F64Copysign), vec![0xa6]),
        (Num(NumOp::I64Extend32S), vec![0xc4]),
        (Num(NumOp::I32TruncSatF32S), vec![0xfc, 0x00]),
        (Num(NumOp::I64TruncSatF64U), vec![0xfc, 0x07]),
    ];
    for (i, want) in cases {
        assert_eq!(enc(i.clone()), want, "{i:?}");
    }
}

/// The numeric table covers each opcode of 0x45..=0xc4 and 0xfc 0..=7
/// exactly once, and its types follow the spec's naming: `t.op` has
/// operands of type `t`, conversions `t1.op_t2` take `t2`.
#[test]
fn numeric_table_is_complete() {
    let mut seen = std::collections::BTreeSet::new();
    for &op in NumOp::ALL {
        let b = enc(Instr::Num(op));
        assert!(seen.insert(b.clone()), "{op:?} duplicates {b:02x?}");
        let name = op.name();
        let (t, op_name) = name.split_once('.').unwrap();
        let base = op_name.split('_').next().unwrap();
        let ps: Vec<String> = op.params().iter().map(|p| p.to_string()).collect();
        let from = op_name
            .split('_')
            .find(|s| ["i32", "i64", "f32", "f64"].contains(s));
        if ["eqz", "eq", "ne", "lt", "gt", "le", "ge"].contains(&base) {
            assert_eq!(op.result(), ValType::I32, "{name}");
            assert!(ps.iter().all(|p| p == t), "{name}");
            assert_eq!(ps.len(), if base == "eqz" { 1 } else { 2 }, "{name}");
        } else if let Some(from) = from {
            assert_eq!(op.result().to_string(), t, "{name}");
            assert_eq!(ps, [from], "{name}");
        } else {
            assert_eq!(op.result().to_string(), t, "{name}");
            assert!(ps.iter().all(|p| p == t), "{name}");
        }
    }
    let mut want: std::collections::BTreeSet<Vec<u8>> = (0x45..=0xc4u8).map(|b| vec![b]).collect();
    want.extend((0..=7u8).map(|s| vec![0xfc, s]));
    assert_eq!(seen, want);
}
