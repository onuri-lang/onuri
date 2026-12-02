//! Instructions and their binary encoding (core spec 5.4).
//!
//! [`Instr`] covers the Wasm 1.0 (MVP) instruction set and the
//! instructions of the post-MVP features in the W10 list ([`crate::Feature`]):
//! sign extension, non-trapping float-to-int, bulk memory and reference
//! types. Nothing else can be expressed, so the writer cannot emit an
//! instruction outside the list.

use crate::Feature;
use crate::leb128;
use crate::types::{BlockType, RefType, ValType};

macro_rules! num_ops {
    ($( $name:ident = $code:literal, $text:literal, $feat:ident, [$($in:ident),*] -> $out:ident; )*) => {
        /// A numeric instruction without immediates: its opcode and its type
        /// `[in*] -> [out]` come from one table (core spec 5.4.7).
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum NumOp { $($name),* }

        impl NumOp {
            /// Every numeric instruction, in opcode order.
            pub const ALL: &'static [NumOp] = &[$(NumOp::$name),*];

            /// The opcode. Values of 0xFC00 and above are `0xFC` followed by
            /// the LEB128 of the low part.
            fn code(self) -> u32 {
                match self { $(NumOp::$name => $code),* }
            }

            /// The text-format name, such as `i32.add`.
            pub fn name(self) -> &'static str {
                match self { $(NumOp::$name => $text),* }
            }

            pub fn feature(self) -> Feature {
                match self { $(NumOp::$name => Feature::$feat),* }
            }

            /// Operand types, popped right to left.
            pub fn params(self) -> &'static [ValType] {
                match self { $(NumOp::$name => &[$(ValType::$in),*]),* }
            }

            pub fn result(self) -> ValType {
                match self { $(NumOp::$name => ValType::$out),* }
            }
        }
    };
}

num_ops! {
    I32Eqz = 0x45, "i32.eqz", Mvp, [I32] -> I32;
    I32Eq = 0x46, "i32.eq", Mvp, [I32, I32] -> I32;
    I32Ne = 0x47, "i32.ne", Mvp, [I32, I32] -> I32;
    I32LtS = 0x48, "i32.lt_s", Mvp, [I32, I32] -> I32;
    I32LtU = 0x49, "i32.lt_u", Mvp, [I32, I32] -> I32;
    I32GtS = 0x4a, "i32.gt_s", Mvp, [I32, I32] -> I32;
    I32GtU = 0x4b, "i32.gt_u", Mvp, [I32, I32] -> I32;
    I32LeS = 0x4c, "i32.le_s", Mvp, [I32, I32] -> I32;
    I32LeU = 0x4d, "i32.le_u", Mvp, [I32, I32] -> I32;
    I32GeS = 0x4e, "i32.ge_s", Mvp, [I32, I32] -> I32;
    I32GeU = 0x4f, "i32.ge_u", Mvp, [I32, I32] -> I32;
    I64Eqz = 0x50, "i64.eqz", Mvp, [I64] -> I32;
    I64Eq = 0x51, "i64.eq", Mvp, [I64, I64] -> I32;
    I64Ne = 0x52, "i64.ne", Mvp, [I64, I64] -> I32;
    I64LtS = 0x53, "i64.lt_s", Mvp, [I64, I64] -> I32;
    I64LtU = 0x54, "i64.lt_u", Mvp, [I64, I64] -> I32;
    I64GtS = 0x55, "i64.gt_s", Mvp, [I64, I64] -> I32;
    I64GtU = 0x56, "i64.gt_u", Mvp, [I64, I64] -> I32;
    I64LeS = 0x57, "i64.le_s", Mvp, [I64, I64] -> I32;
    I64LeU = 0x58, "i64.le_u", Mvp, [I64, I64] -> I32;
    I64GeS = 0x59, "i64.ge_s", Mvp, [I64, I64] -> I32;
    I64GeU = 0x5a, "i64.ge_u", Mvp, [I64, I64] -> I32;
    F32Eq = 0x5b, "f32.eq", Mvp, [F32, F32] -> I32;
    F32Ne = 0x5c, "f32.ne", Mvp, [F32, F32] -> I32;
    F32Lt = 0x5d, "f32.lt", Mvp, [F32, F32] -> I32;
    F32Gt = 0x5e, "f32.gt", Mvp, [F32, F32] -> I32;
    F32Le = 0x5f, "f32.le", Mvp, [F32, F32] -> I32;
    F32Ge = 0x60, "f32.ge", Mvp, [F32, F32] -> I32;
    F64Eq = 0x61, "f64.eq", Mvp, [F64, F64] -> I32;
    F64Ne = 0x62, "f64.ne", Mvp, [F64, F64] -> I32;
    F64Lt = 0x63, "f64.lt", Mvp, [F64, F64] -> I32;
    F64Gt = 0x64, "f64.gt", Mvp, [F64, F64] -> I32;
    F64Le = 0x65, "f64.le", Mvp, [F64, F64] -> I32;
    F64Ge = 0x66, "f64.ge", Mvp, [F64, F64] -> I32;
    I32Clz = 0x67, "i32.clz", Mvp, [I32] -> I32;
    I32Ctz = 0x68, "i32.ctz", Mvp, [I32] -> I32;
    I32Popcnt = 0x69, "i32.popcnt", Mvp, [I32] -> I32;
    I32Add = 0x6a, "i32.add", Mvp, [I32, I32] -> I32;
    I32Sub = 0x6b, "i32.sub", Mvp, [I32, I32] -> I32;
    I32Mul = 0x6c, "i32.mul", Mvp, [I32, I32] -> I32;
    I32DivS = 0x6d, "i32.div_s", Mvp, [I32, I32] -> I32;
    I32DivU = 0x6e, "i32.div_u", Mvp, [I32, I32] -> I32;
    I32RemS = 0x6f, "i32.rem_s", Mvp, [I32, I32] -> I32;
    I32RemU = 0x70, "i32.rem_u", Mvp, [I32, I32] -> I32;
    I32And = 0x71, "i32.and", Mvp, [I32, I32] -> I32;
    I32Or = 0x72, "i32.or", Mvp, [I32, I32] -> I32;
    I32Xor = 0x73, "i32.xor", Mvp, [I32, I32] -> I32;
    I32Shl = 0x74, "i32.shl", Mvp, [I32, I32] -> I32;
    I32ShrS = 0x75, "i32.shr_s", Mvp, [I32, I32] -> I32;
    I32ShrU = 0x76, "i32.shr_u", Mvp, [I32, I32] -> I32;
    I32Rotl = 0x77, "i32.rotl", Mvp, [I32, I32] -> I32;
    I32Rotr = 0x78, "i32.rotr", Mvp, [I32, I32] -> I32;
    I64Clz = 0x79, "i64.clz", Mvp, [I64] -> I64;
    I64Ctz = 0x7a, "i64.ctz", Mvp, [I64] -> I64;
    I64Popcnt = 0x7b, "i64.popcnt", Mvp, [I64] -> I64;
    I64Add = 0x7c, "i64.add", Mvp, [I64, I64] -> I64;
    I64Sub = 0x7d, "i64.sub", Mvp, [I64, I64] -> I64;
    I64Mul = 0x7e, "i64.mul", Mvp, [I64, I64] -> I64;
    I64DivS = 0x7f, "i64.div_s", Mvp, [I64, I64] -> I64;
    I64DivU = 0x80, "i64.div_u", Mvp, [I64, I64] -> I64;
    I64RemS = 0x81, "i64.rem_s", Mvp, [I64, I64] -> I64;
    I64RemU = 0x82, "i64.rem_u", Mvp, [I64, I64] -> I64;
    I64And = 0x83, "i64.and", Mvp, [I64, I64] -> I64;
    I64Or = 0x84, "i64.or", Mvp, [I64, I64] -> I64;
    I64Xor = 0x85, "i64.xor", Mvp, [I64, I64] -> I64;
    I64Shl = 0x86, "i64.shl", Mvp, [I64, I64] -> I64;
    I64ShrS = 0x87, "i64.shr_s", Mvp, [I64, I64] -> I64;
    I64ShrU = 0x88, "i64.shr_u", Mvp, [I64, I64] -> I64;
    I64Rotl = 0x89, "i64.rotl", Mvp, [I64, I64] -> I64;
    I64Rotr = 0x8a, "i64.rotr", Mvp, [I64, I64] -> I64;
    F32Abs = 0x8b, "f32.abs", Mvp, [F32] -> F32;
    F32Neg = 0x8c, "f32.neg", Mvp, [F32] -> F32;
    F32Ceil = 0x8d, "f32.ceil", Mvp, [F32] -> F32;
    F32Floor = 0x8e, "f32.floor", Mvp, [F32] -> F32;
    F32Trunc = 0x8f, "f32.trunc", Mvp, [F32] -> F32;
    F32Nearest = 0x90, "f32.nearest", Mvp, [F32] -> F32;
    F32Sqrt = 0x91, "f32.sqrt", Mvp, [F32] -> F32;
    F32Add = 0x92, "f32.add", Mvp, [F32, F32] -> F32;
    F32Sub = 0x93, "f32.sub", Mvp, [F32, F32] -> F32;
    F32Mul = 0x94, "f32.mul", Mvp, [F32, F32] -> F32;
    F32Div = 0x95, "f32.div", Mvp, [F32, F32] -> F32;
    F32Min = 0x96, "f32.min", Mvp, [F32, F32] -> F32;
    F32Max = 0x97, "f32.max", Mvp, [F32, F32] -> F32;
    F32Copysign = 0x98, "f32.copysign", Mvp, [F32, F32] -> F32;
    F64Abs = 0x99, "f64.abs", Mvp, [F64] -> F64;
    F64Neg = 0x9a, "f64.neg", Mvp, [F64] -> F64;
    F64Ceil = 0x9b, "f64.ceil", Mvp, [F64] -> F64;
    F64Floor = 0x9c, "f64.floor", Mvp, [F64] -> F64;
    F64Trunc = 0x9d, "f64.trunc", Mvp, [F64] -> F64;
    F64Nearest = 0x9e, "f64.nearest", Mvp, [F64] -> F64;
    F64Sqrt = 0x9f, "f64.sqrt", Mvp, [F64] -> F64;
    F64Add = 0xa0, "f64.add", Mvp, [F64, F64] -> F64;
    F64Sub = 0xa1, "f64.sub", Mvp, [F64, F64] -> F64;
    F64Mul = 0xa2, "f64.mul", Mvp, [F64, F64] -> F64;
    F64Div = 0xa3, "f64.div", Mvp, [F64, F64] -> F64;
    F64Min = 0xa4, "f64.min", Mvp, [F64, F64] -> F64;
    F64Max = 0xa5, "f64.max", Mvp, [F64, F64] -> F64;
    F64Copysign = 0xa6, "f64.copysign", Mvp, [F64, F64] -> F64;
    I32WrapI64 = 0xa7, "i32.wrap_i64", Mvp, [I64] -> I32;
    I32TruncF32S = 0xa8, "i32.trunc_f32_s", Mvp, [F32] -> I32;
    I32TruncF32U = 0xa9, "i32.trunc_f32_u", Mvp, [F32] -> I32;
    I32TruncF64S = 0xaa, "i32.trunc_f64_s", Mvp, [F64] -> I32;
    I32TruncF64U = 0xab, "i32.trunc_f64_u", Mvp, [F64] -> I32;
    I64ExtendI32S = 0xac, "i64.extend_i32_s", Mvp, [I32] -> I64;
    I64ExtendI32U = 0xad, "i64.extend_i32_u", Mvp, [I32] -> I64;
    I64TruncF32S = 0xae, "i64.trunc_f32_s", Mvp, [F32] -> I64;
    I64TruncF32U = 0xaf, "i64.trunc_f32_u", Mvp, [F32] -> I64;
    I64TruncF64S = 0xb0, "i64.trunc_f64_s", Mvp, [F64] -> I64;
    I64TruncF64U = 0xb1, "i64.trunc_f64_u", Mvp, [F64] -> I64;
    F32ConvertI32S = 0xb2, "f32.convert_i32_s", Mvp, [I32] -> F32;
    F32ConvertI32U = 0xb3, "f32.convert_i32_u", Mvp, [I32] -> F32;
    F32ConvertI64S = 0xb4, "f32.convert_i64_s", Mvp, [I64] -> F32;
    F32ConvertI64U = 0xb5, "f32.convert_i64_u", Mvp, [I64] -> F32;
    F32DemoteF64 = 0xb6, "f32.demote_f64", Mvp, [F64] -> F32;
    F64ConvertI32S = 0xb7, "f64.convert_i32_s", Mvp, [I32] -> F64;
    F64ConvertI32U = 0xb8, "f64.convert_i32_u", Mvp, [I32] -> F64;
    F64ConvertI64S = 0xb9, "f64.convert_i64_s", Mvp, [I64] -> F64;
    F64ConvertI64U = 0xba, "f64.convert_i64_u", Mvp, [I64] -> F64;
    F64PromoteF32 = 0xbb, "f64.promote_f32", Mvp, [F32] -> F64;
    I32ReinterpretF32 = 0xbc, "i32.reinterpret_f32", Mvp, [F32] -> I32;
    I64ReinterpretF64 = 0xbd, "i64.reinterpret_f64", Mvp, [F64] -> I64;
    F32ReinterpretI32 = 0xbe, "f32.reinterpret_i32", Mvp, [I32] -> F32;
    F64ReinterpretI64 = 0xbf, "f64.reinterpret_i64", Mvp, [I64] -> F64;
    I32Extend8S = 0xc0, "i32.extend8_s", SignExt, [I32] -> I32;
    I32Extend16S = 0xc1, "i32.extend16_s", SignExt, [I32] -> I32;
    I64Extend8S = 0xc2, "i64.extend8_s", SignExt, [I64] -> I64;
    I64Extend16S = 0xc3, "i64.extend16_s", SignExt, [I64] -> I64;
    I64Extend32S = 0xc4, "i64.extend32_s", SignExt, [I64] -> I64;
    I32TruncSatF32S = 0xfc00, "i32.trunc_sat_f32_s", SatFloatToInt, [F32] -> I32;
    I32TruncSatF32U = 0xfc01, "i32.trunc_sat_f32_u", SatFloatToInt, [F32] -> I32;
    I32TruncSatF64S = 0xfc02, "i32.trunc_sat_f64_s", SatFloatToInt, [F64] -> I32;
    I32TruncSatF64U = 0xfc03, "i32.trunc_sat_f64_u", SatFloatToInt, [F64] -> I32;
    I64TruncSatF32S = 0xfc04, "i64.trunc_sat_f32_s", SatFloatToInt, [F32] -> I64;
    I64TruncSatF32U = 0xfc05, "i64.trunc_sat_f32_u", SatFloatToInt, [F32] -> I64;
    I64TruncSatF64S = 0xfc06, "i64.trunc_sat_f64_s", SatFloatToInt, [F64] -> I64;
    I64TruncSatF64U = 0xfc07, "i64.trunc_sat_f64_u", SatFloatToInt, [F64] -> I64;
}

/// A load: its opcode, natural alignment (log2 of the access width) and
/// result type. `I32_8S` is `i32.load8_s`, and so on.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LoadOp {
    I32,
    I64,
    F32,
    F64,
    I32_8S,
    I32_8U,
    I32_16S,
    I32_16U,
    I64_8S,
    I64_8U,
    I64_16S,
    I64_16U,
    I64_32S,
    I64_32U,
}

impl LoadOp {
    fn code(self) -> u8 {
        0x28 + self as u8
    }

    /// log2 of the access width in bytes; `memarg.align` may not exceed it.
    pub fn natural_align(self) -> u32 {
        use LoadOp::*;
        match self {
            I32_8S | I32_8U | I64_8S | I64_8U => 0,
            I32_16S | I32_16U | I64_16S | I64_16U => 1,
            I32 | F32 | I64_32S | I64_32U => 2,
            I64 | F64 => 3,
        }
    }

    pub fn result(self) -> ValType {
        use LoadOp::*;
        match self {
            I32 | I32_8S | I32_8U | I32_16S | I32_16U => ValType::I32,
            F32 => ValType::F32,
            F64 => ValType::F64,
            _ => ValType::I64,
        }
    }
}

/// A store: its opcode, natural alignment and operand type. `I32_8` is
/// `i32.store8`, and so on.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StoreOp {
    I32,
    I64,
    F32,
    F64,
    I32_8,
    I32_16,
    I64_8,
    I64_16,
    I64_32,
}

impl StoreOp {
    fn code(self) -> u8 {
        0x36 + self as u8
    }

    pub fn natural_align(self) -> u32 {
        use StoreOp::*;
        match self {
            I32_8 | I64_8 => 0,
            I32_16 | I64_16 => 1,
            I32 | F32 | I64_32 => 2,
            I64 | F64 => 3,
        }
    }

    pub fn operand(self) -> ValType {
        use StoreOp::*;
        match self {
            I32 | I32_8 | I32_16 => ValType::I32,
            F32 => ValType::F32,
            F64 => ValType::F64,
            _ => ValType::I64,
        }
    }
}

/// The immediate of a load or store: log2 alignment hint and byte offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MemArg {
    pub align: u32,
    pub offset: u32,
}

impl MemArg {
    pub fn new(align: u32, offset: u32) -> MemArg {
        MemArg { align, offset }
    }
}

/// One instruction with its immediates. Indices are into the module's index
/// spaces (types, functions, tables, globals, element and data segments) or
/// the function's locals; branch depths are relative (0 = innermost).
#[derive(Clone, Debug, PartialEq)]
pub enum Instr {
    // Control (5.4.1)
    Unreachable,
    Nop,
    Block(BlockType),
    Loop(BlockType),
    If(BlockType),
    Else,
    End,
    Br(u32),
    BrIf(u32),
    BrTable(Vec<u32>, u32),
    Return,
    Call(u32),
    /// `call_indirect type table`.
    CallIndirect {
        ty: u32,
        table: u32,
    },
    // Reference (5.4.2)
    RefNull(RefType),
    RefIsNull,
    RefFunc(u32),
    // Parametric (5.4.3)
    Drop,
    /// `select` (numeric operands only) or `select t` (any type,
    /// reference types required for a reference operand).
    Select(Option<ValType>),
    // Variable (5.4.4)
    LocalGet(u32),
    LocalSet(u32),
    LocalTee(u32),
    GlobalGet(u32),
    GlobalSet(u32),
    // Table (5.4.5)
    TableGet(u32),
    TableSet(u32),
    TableInit {
        elem: u32,
        table: u32,
    },
    ElemDrop(u32),
    TableCopy {
        dst: u32,
        src: u32,
    },
    TableGrow(u32),
    TableSize(u32),
    TableFill(u32),
    // Memory (5.4.6)
    Load(LoadOp, MemArg),
    Store(StoreOp, MemArg),
    MemorySize,
    MemoryGrow,
    MemoryInit(u32),
    DataDrop(u32),
    MemoryCopy,
    MemoryFill,
    // Numeric (5.4.7)
    I32Const(i32),
    I64Const(i64),
    F32Const(f32),
    F64Const(f64),
    Num(NumOp),
}

fn fc(out: &mut Vec<u8>, sub: u32) {
    out.push(0xfc);
    leb128::write_u32(out, sub);
}

impl BlockType {
    pub(crate) fn encode(self, out: &mut Vec<u8>) {
        match self {
            BlockType::Empty => out.push(0x40),
            BlockType::Value(t) => out.push(t.byte()),
        }
    }
}

impl Instr {
    /// The feature this instruction needs ([`Feature::Mvp`] for Wasm 1.0).
    pub fn feature(&self) -> Feature {
        use Instr::*;
        match self {
            Num(op) => op.feature(),
            RefNull(_) | RefIsNull | RefFunc(_) | TableGet(_) | TableSet(_) | TableGrow(_)
            | TableSize(_) | TableFill(_) => Feature::ReferenceTypes,
            Select(Some(_)) => Feature::ReferenceTypes,
            // a table index other than 0 needs several tables
            TableInit { table, .. } if *table != 0 => Feature::ReferenceTypes,
            TableCopy { dst, src } if *dst != 0 || *src != 0 => Feature::ReferenceTypes,
            TableInit { .. }
            | ElemDrop(_)
            | TableCopy { .. }
            | MemoryInit(_)
            | DataDrop(_)
            | MemoryCopy
            | MemoryFill => Feature::BulkMemory,
            CallIndirect { table, .. } if *table != 0 => Feature::ReferenceTypes,
            _ => Feature::Mvp,
        }
    }

    /// Appends the binary encoding of this instruction.
    pub fn encode(&self, out: &mut Vec<u8>) {
        use Instr::*;
        let u = leb128::write_u32;
        match self {
            Unreachable => out.push(0x00),
            Nop => out.push(0x01),
            Block(bt) => {
                out.push(0x02);
                bt.encode(out);
            }
            Loop(bt) => {
                out.push(0x03);
                bt.encode(out);
            }
            If(bt) => {
                out.push(0x04);
                bt.encode(out);
            }
            Else => out.push(0x05),
            End => out.push(0x0b),
            Br(l) => {
                out.push(0x0c);
                u(out, *l);
            }
            BrIf(l) => {
                out.push(0x0d);
                u(out, *l);
            }
            BrTable(ls, d) => {
                out.push(0x0e);
                u(out, ls.len() as u32);
                for l in ls {
                    u(out, *l);
                }
                u(out, *d);
            }
            Return => out.push(0x0f),
            Call(f) => {
                out.push(0x10);
                u(out, *f);
            }
            CallIndirect { ty, table } => {
                out.push(0x11);
                u(out, *ty);
                u(out, *table);
            }
            RefNull(t) => {
                out.push(0xd0);
                out.push(t.byte());
            }
            RefIsNull => out.push(0xd1),
            RefFunc(f) => {
                out.push(0xd2);
                u(out, *f);
            }
            Drop => out.push(0x1a),
            Select(None) => out.push(0x1b),
            Select(Some(t)) => {
                out.push(0x1c);
                u(out, 1);
                out.push(t.byte());
            }
            LocalGet(x) => {
                out.push(0x20);
                u(out, *x);
            }
            LocalSet(x) => {
                out.push(0x21);
                u(out, *x);
            }
            LocalTee(x) => {
                out.push(0x22);
                u(out, *x);
            }
            GlobalGet(x) => {
                out.push(0x23);
                u(out, *x);
            }
            GlobalSet(x) => {
                out.push(0x24);
                u(out, *x);
            }
            TableGet(x) => {
                out.push(0x25);
                u(out, *x);
            }
            TableSet(x) => {
                out.push(0x26);
                u(out, *x);
            }
            TableInit { elem, table } => {
                fc(out, 12);
                u(out, *elem);
                u(out, *table);
            }
            ElemDrop(x) => {
                fc(out, 13);
                u(out, *x);
            }
            TableCopy { dst, src } => {
                fc(out, 14);
                u(out, *dst);
                u(out, *src);
            }
            TableGrow(x) => {
                fc(out, 15);
                u(out, *x);
            }
            TableSize(x) => {
                fc(out, 16);
                u(out, *x);
            }
            TableFill(x) => {
                fc(out, 17);
                u(out, *x);
            }
            Load(op, m) => {
                out.push(op.code());
                u(out, m.align);
                u(out, m.offset);
            }
            Store(op, m) => {
                out.push(op.code());
                u(out, m.align);
                u(out, m.offset);
            }
            MemorySize => out.extend_from_slice(&[0x3f, 0x00]),
            MemoryGrow => out.extend_from_slice(&[0x40, 0x00]),
            MemoryInit(x) => {
                fc(out, 8);
                u(out, *x);
                out.push(0x00);
            }
            DataDrop(x) => {
                fc(out, 9);
                u(out, *x);
            }
            MemoryCopy => {
                fc(out, 10);
                out.extend_from_slice(&[0x00, 0x00]);
            }
            MemoryFill => {
                fc(out, 11);
                out.push(0x00);
            }
            I32Const(v) => {
                out.push(0x41);
                leb128::write_i32(out, *v);
            }
            I64Const(v) => {
                out.push(0x42);
                leb128::write_i64(out, *v);
            }
            F32Const(v) => {
                out.push(0x43);
                out.extend_from_slice(&v.to_bits().to_le_bytes());
            }
            F64Const(v) => {
                out.push(0x44);
                out.extend_from_slice(&v.to_bits().to_le_bytes());
            }
            Num(op) => {
                let c = op.code();
                if c >= 0xfc00 {
                    fc(out, c - 0xfc00);
                } else {
                    out.push(c as u8);
                }
            }
        }
    }
}
