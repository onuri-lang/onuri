//! Runtime helpers the lowering places as Wasm functions, each only when
//! code uses it (W8): the heap allocator (`heap.*`, ADR-0021 decision 1)
//! and the two `externref` handle tables of RFC-0011 §4.6 (ADR-0021
//! decision 2). Every helper is generated Wasm; the shim holds no handle
//! or allocator logic (RFC-0011 H2, W3).
//!
//! **Heap.** A block `p` (8-aligned) has an 8-byte header: its size at
//! `p - 8` and its tag at `p - 4`, `p ^ LIVE` while it is allocated and 0
//! when it is free. A free block holds the next free block at `p`. `alloc`
//! takes the first free block that is big enough, else bumps the top,
//! growing memory with `memory.grow`; it gives 0 when memory cannot grow,
//! and the call site traps (`out of memory`) or, for `heap.try_alloc_n`,
//! gives `false`. `free` checks that `p` is a live block (aligned, inside
//! the heap, tag `p ^ LIVE`) and traps (`heap.free`) otherwise, so a double
//! free or a stack pointer never reaches the free list. As on `cg-a64`:
//! first fit, no splitting or coalescing.
//!
//! **Scoped table** (RFC-0011 §4.6). Slot 0 is `ref.null` forever. The live
//! top is a global; `spush` puts a value at the top (`null` gives slot 0,
//! `None`), growing the table by doubling (`js_table_full` when it cannot
//! grow). `sget` checks `0 < slot < top` (slot 0 only where `None` is
//! allowed) and traps `js_bad_handle` otherwise. Each export wrapper saves
//! the top on entry and on exit nulls its slots (`table.fill`) and resets
//! the top, so a nested entry stays LIFO and nothing it held survives.
//!
//! **Owned table.** A handle is `(generation << 16) | slot`, with a slot in
//! `1..=cap` and a 15-bit generation that is odd while the slot is live. A
//! slot whose generation would wrap is retired instead of freed. Handles
//! are checked, not secret: a program can guess the number of a live
//! handle (unguessable handles come with the frontend's typed handles,
//! where a handle is never an integer the program computes).
//! Per slot, `meta` in linear memory holds the generation (`meta + 8 s`)
//! and the next free slot (`meta + 8 s + 4`). `opush` takes a free slot (or
//! the next unused one), bumps its generation and gives the handle;
//! `oget` checks the slot range, the generation and that it is odd, so a
//! forged number, a released handle and an old handle to a reused slot all
//! trap `js_bad_handle`; `ofree` checks the same, nulls the slot, bumps the
//! generation and pushes the slot on the free list.

use crate::{
    BlockType, Error, FuncBuilder, FuncIdx, GlobalIdx, Instr, LoadOp, MemArg, NumOp, RefType,
    StoreOp, TableIdx,
};

/// The liveness key of a heap block's tag.
pub(crate) const LIVE: i32 = 0x4f4e_5552;

/// What the heap helpers need.
#[derive(Clone, Copy)]
pub(crate) struct Heap {
    pub top: GlobalIdx,
    pub free: GlobalIdx,
    /// The lowest block header address.
    pub base: u32,
}

/// What the owned-table helpers need.
#[derive(Clone, Copy)]
pub(crate) struct Owned {
    pub table: TableIdx,
    pub free: GlobalIdx,
    pub next: GlobalIdx,
    pub meta: u32,
    pub cap: u32,
}

/// What the scoped-table helpers need.
#[derive(Clone, Copy)]
pub(crate) struct Scoped {
    pub table: TableIdx,
    pub top: GlobalIdx,
}

fn m(off: u32) -> MemArg {
    MemArg::new(2, off)
}

/// `if <cond on the stack> { call trap }`.
fn trap_if(f: &mut FuncBuilder<'_>, trap: FuncIdx) -> Result<(), Error> {
    f.if_(BlockType::Empty)?;
    f.op(Instr::Call(trap.0))?;
    f.end()
}

/// `alloc(n: i32) -> i32`: `n` is a multiple of 8, at least 8 and below
/// 2^31; gives a block address, or 0 when memory cannot grow.
pub(crate) fn alloc(f: &mut FuncBuilder<'_>, h: Heap) -> Result<(), Error> {
    use NumOp::*;
    let n = 0;
    let prev = f.local(crate::ValType::I32).0;
    let p = f.local(crate::ValType::I32).0;
    let end = f.local(crate::ValType::I64).0;
    f.ops([Instr::GlobalGet(h.free.0), Instr::LocalSet(p)])?;
    let bump = f.block(BlockType::Empty)?;
    let scan = f.loop_(BlockType::Empty)?;
    f.ops([Instr::LocalGet(p), Instr::Num(I32Eqz)])?;
    f.br_if(bump)?;
    f.ops([
        Instr::LocalGet(p),
        Instr::I32Const(8),
        Instr::Num(I32Sub),
        Instr::Load(LoadOp::I32, m(0)),
        Instr::LocalGet(n),
        Instr::Num(I32GeU),
    ])?;
    f.if_(BlockType::Empty)?;
    // unlink p: *(prev or the list head) = *p
    f.ops([Instr::LocalGet(prev), Instr::Num(I32Eqz)])?;
    f.if_(BlockType::Empty)?;
    f.ops([
        Instr::LocalGet(p),
        Instr::Load(LoadOp::I32, m(0)),
        Instr::GlobalSet(h.free.0),
    ])?;
    f.else_()?;
    f.ops([
        Instr::LocalGet(prev),
        Instr::LocalGet(p),
        Instr::Load(LoadOp::I32, m(0)),
        Instr::Store(StoreOp::I32, m(0)),
    ])?;
    f.end()?;
    tag_live(f, p)?;
    f.ops([Instr::LocalGet(p), Instr::Return])?;
    f.end()?;
    f.ops([
        Instr::LocalGet(p),
        Instr::LocalSet(prev),
        Instr::LocalGet(p),
        Instr::Load(LoadOp::I32, m(0)),
        Instr::LocalSet(p),
    ])?;
    f.br(scan)?;
    f.end()?;
    f.end()?;
    // bump: end = top + 8 + n (64-bit: no wrap); grow memory to cover it
    let mem_bytes = [
        Instr::MemorySize,
        Instr::Num(I64ExtendI32U),
        Instr::I64Const(16),
        Instr::Num(I64Shl),
    ];
    f.ops([
        Instr::GlobalGet(h.top.0),
        Instr::Num(I64ExtendI32U),
        Instr::I64Const(8),
        Instr::Num(I64Add),
        Instr::LocalGet(n),
        Instr::Num(I64ExtendI32U),
        Instr::Num(I64Add),
        Instr::LocalTee(end),
        // the new top must be a 32-bit address: a block ending at 4 GiB
        // would wrap the top to 0 (review of #137, F1)
        Instr::I64Const(0xffff_ffff),
        Instr::Num(I64GtU),
    ])?;
    f.if_(BlockType::Empty)?;
    f.ops([Instr::I32Const(0), Instr::Return])?;
    f.end()?;
    f.op(Instr::LocalGet(end))?;
    f.ops(mem_bytes.clone())?;
    f.op(Instr::Num(I64GtU))?;
    f.if_(BlockType::Empty)?;
    f.op(Instr::LocalGet(end))?;
    f.ops(mem_bytes)?;
    f.ops([
        Instr::Num(I64Sub),
        Instr::I64Const(65535),
        Instr::Num(I64Add),
        Instr::I64Const(16),
        Instr::Num(I64ShrU),
        Instr::Num(I32WrapI64),
        Instr::MemoryGrow,
        Instr::I32Const(-1),
        Instr::Num(I32Eq),
    ])?;
    f.if_(BlockType::Empty)?;
    f.ops([Instr::I32Const(0), Instr::Return])?;
    f.end()?;
    f.end()?;
    f.ops([
        Instr::GlobalGet(h.top.0),
        Instr::I32Const(8),
        Instr::Num(I32Add),
        Instr::LocalTee(p),
        Instr::I32Const(8),
        Instr::Num(I32Sub),
        Instr::LocalGet(n),
        Instr::Store(StoreOp::I32, m(0)),
    ])?;
    tag_live(f, p)?;
    f.ops([
        Instr::LocalGet(p),
        Instr::LocalGet(n),
        Instr::Num(I32Add),
        Instr::GlobalSet(h.top.0),
        Instr::LocalGet(p),
    ])
}

/// `[p - 4] = p ^ LIVE`.
fn tag_live(f: &mut FuncBuilder<'_>, p: u32) -> Result<(), Error> {
    f.ops([
        Instr::LocalGet(p),
        Instr::I32Const(4),
        Instr::Num(NumOp::I32Sub),
        Instr::LocalGet(p),
        Instr::I32Const(LIVE),
        Instr::Num(NumOp::I32Xor),
        Instr::Store(StoreOp::I32, m(0)),
    ])
}

/// `free(p: i32)`: traps (`heap.free`) unless `p` is a live block.
pub(crate) fn free(f: &mut FuncBuilder<'_>, h: Heap, trap: FuncIdx) -> Result<(), Error> {
    use NumOp::*;
    let p = 0;
    // aligned, at or above the first block, below the top
    f.ops([
        Instr::LocalGet(p),
        Instr::I32Const(7),
        Instr::Num(I32And),
        Instr::LocalGet(p),
        Instr::I32Const((h.base + 8) as i32),
        Instr::Num(I32LtU),
        Instr::Num(I32Or),
        Instr::LocalGet(p),
        Instr::GlobalGet(h.top.0),
        Instr::Num(I32GeU),
        Instr::Num(I32Or),
    ])?;
    trap_if(f, trap)?;
    f.ops([
        Instr::LocalGet(p),
        Instr::I32Const(4),
        Instr::Num(I32Sub),
        Instr::Load(LoadOp::I32, m(0)),
        Instr::LocalGet(p),
        Instr::I32Const(LIVE),
        Instr::Num(I32Xor),
        Instr::Num(I32Ne),
    ])?;
    trap_if(f, trap)?;
    f.ops([
        Instr::LocalGet(p),
        Instr::I32Const(4),
        Instr::Num(I32Sub),
        Instr::I32Const(0),
        Instr::Store(StoreOp::I32, m(0)),
        Instr::LocalGet(p),
        Instr::GlobalGet(h.free.0),
        Instr::Store(StoreOp::I32, m(0)),
        Instr::LocalGet(p),
        Instr::GlobalSet(h.free.0),
    ])
}

/// `ref.null extern; table.size t; table.grow t; -1 ==; if trap`: doubles
/// the table.
fn grow(f: &mut FuncBuilder<'_>, t: TableIdx, trap: FuncIdx) -> Result<(), Error> {
    f.ops([
        Instr::RefNull(RefType::ExternRef),
        Instr::TableSize(t.0),
        Instr::TableGrow(t.0),
        Instr::I32Const(-1),
        Instr::Num(NumOp::I32Eq),
    ])?;
    trap_if(f, trap)
}

/// `spush(v: externref) -> i32`: the scoped slot of `v`; 0 for `null`.
pub(crate) fn spush(f: &mut FuncBuilder<'_>, s: Scoped, full: FuncIdx) -> Result<(), Error> {
    use NumOp::*;
    let v = 0;
    let t = f.local(crate::ValType::I32).0;
    f.ops([Instr::LocalGet(v), Instr::RefIsNull])?;
    f.if_(BlockType::Empty)?;
    f.ops([Instr::I32Const(0), Instr::Return])?;
    f.end()?;
    f.ops([
        Instr::GlobalGet(s.top.0),
        Instr::LocalTee(t),
        Instr::TableSize(s.table.0),
        Instr::Num(I32GeU),
    ])?;
    f.if_(BlockType::Empty)?;
    grow(f, s.table, full)?;
    f.end()?;
    f.ops([
        Instr::LocalGet(t),
        Instr::LocalGet(v),
        Instr::TableSet(s.table.0),
        Instr::LocalGet(t),
        Instr::I32Const(1),
        Instr::Num(I32Add),
        Instr::GlobalSet(s.top.0),
        Instr::LocalGet(t),
    ])
}

/// `sget(slot: i32, opt: i32) -> externref`: slot 0 is `null` where
/// `opt` is 1 and traps otherwise; a slot at or above the top traps.
pub(crate) fn sget(f: &mut FuncBuilder<'_>, s: Scoped, bad: FuncIdx) -> Result<(), Error> {
    use NumOp::*;
    let (slot, opt) = (0, 1);
    f.ops([Instr::LocalGet(slot), Instr::Num(I32Eqz)])?;
    f.if_(BlockType::Empty)?;
    f.ops([Instr::LocalGet(opt), Instr::Num(I32Eqz)])?;
    trap_if(f, bad)?;
    f.ops([Instr::RefNull(RefType::ExternRef), Instr::Return])?;
    f.end()?;
    f.ops([
        Instr::LocalGet(slot),
        Instr::GlobalGet(s.top.0),
        Instr::Num(I32GeU),
    ])?;
    trap_if(f, bad)?;
    f.ops([Instr::LocalGet(slot), Instr::TableGet(s.table.0)])
}

/// `opush(v: externref) -> i32`: a new owned handle for `v`; 0 for
/// `null`.
pub(crate) fn opush(f: &mut FuncBuilder<'_>, o: Owned, full: FuncIdx) -> Result<(), Error> {
    use NumOp::*;
    let v = 0;
    let s = f.local(crate::ValType::I32).0;
    let g = f.local(crate::ValType::I32).0;
    f.ops([Instr::LocalGet(v), Instr::RefIsNull])?;
    f.if_(BlockType::Empty)?;
    f.ops([Instr::I32Const(0), Instr::Return])?;
    f.end()?;
    f.ops([Instr::GlobalGet(o.free.0), Instr::LocalTee(s)])?;
    f.if_(BlockType::Empty)?;
    f.ops([
        Instr::LocalGet(s),
        Instr::I32Const(3),
        Instr::Num(I32Shl),
        Instr::Load(LoadOp::I32, m(o.meta + 4)),
        Instr::GlobalSet(o.free.0),
        // the second word is the listener mark while live
        Instr::LocalGet(s),
        Instr::I32Const(3),
        Instr::Num(I32Shl),
        Instr::I32Const(0),
        Instr::Store(StoreOp::I32, m(o.meta + 4)),
    ])?;
    f.else_()?;
    f.ops([
        Instr::GlobalGet(o.next.0),
        Instr::LocalTee(s),
        Instr::I32Const(o.cap as i32),
        Instr::Num(I32GtU),
    ])?;
    trap_if(f, full)?;
    f.ops([
        Instr::LocalGet(s),
        Instr::TableSize(o.table.0),
        Instr::Num(I32GeU),
    ])?;
    f.if_(BlockType::Empty)?;
    grow(f, o.table, full)?;
    f.end()?;
    f.ops([
        Instr::LocalGet(s),
        Instr::I32Const(1),
        Instr::Num(I32Add),
        Instr::GlobalSet(o.next.0),
    ])?;
    f.end()?;
    f.ops([
        Instr::LocalGet(s),
        Instr::LocalGet(v),
        Instr::TableSet(o.table.0),
        // meta[s].gen += 1 (odd: live)
        Instr::LocalGet(s),
        Instr::I32Const(3),
        Instr::Num(I32Shl),
        Instr::LocalGet(s),
        Instr::I32Const(3),
        Instr::Num(I32Shl),
        Instr::Load(LoadOp::I32, m(o.meta)),
        Instr::I32Const(1),
        Instr::Num(I32Add),
        Instr::I32Const(0x7fff),
        Instr::Num(I32And),
        Instr::LocalTee(g),
        Instr::Store(StoreOp::I32, m(o.meta)),
        Instr::LocalGet(g),
        Instr::I32Const(16),
        Instr::Num(I32Shl),
        Instr::LocalGet(s),
        Instr::Num(I32Or),
    ])
}

/// `oget(h: i32) -> externref`: traps unless `h` is a live owned handle.
pub(crate) fn oget(f: &mut FuncBuilder<'_>, o: Owned, bad: FuncIdx) -> Result<(), Error> {
    use NumOp::*;
    let h = 0;
    let s = f.local(crate::ValType::I32).0;
    // 0 < slot < next (so meta[slot] is inside the meta area)
    f.ops([
        Instr::LocalGet(h),
        Instr::I32Const(0xffff),
        Instr::Num(I32And),
        Instr::LocalTee(s),
        Instr::Num(I32Eqz),
        Instr::LocalGet(s),
        Instr::GlobalGet(o.next.0),
        Instr::Num(I32GeU),
        Instr::Num(I32Or),
    ])?;
    trap_if(f, bad)?;
    // the generation matches and is odd (bit 16 of the handle)
    f.ops([
        Instr::LocalGet(s),
        Instr::I32Const(3),
        Instr::Num(I32Shl),
        Instr::Load(LoadOp::I32, m(o.meta)),
        Instr::LocalGet(h),
        Instr::I32Const(16),
        Instr::Num(I32ShrU),
        Instr::Num(I32Ne),
        Instr::LocalGet(h),
        Instr::I32Const(0x10000),
        Instr::Num(I32And),
        Instr::Num(I32Eqz),
        Instr::Num(I32Or),
    ])?;
    trap_if(f, bad)?;
    f.ops([Instr::LocalGet(s), Instr::TableGet(o.table.0)])
}

/// `ofree(h: i32)`: checks `h` with `oget`, then frees its slot. A slot
/// with a listener mark traps `js_listening`: a listener keeps its node's
/// handle until a `Listener` resource can remove it (review of #137, F3).
/// A slot whose generation would wrap is retired, not freed, so no old
/// handle can ever match it again (review of #137, F2).
pub(crate) fn ofree(
    f: &mut FuncBuilder<'_>,
    o: Owned,
    oget: FuncIdx,
    listening: FuncIdx,
) -> Result<(), Error> {
    use NumOp::*;
    let h = 0;
    let s = f.local(crate::ValType::I32).0;
    f.ops([
        Instr::LocalGet(h),
        Instr::Call(oget.0),
        Instr::Drop,
        Instr::LocalGet(h),
        Instr::I32Const(0xffff),
        Instr::Num(I32And),
        Instr::LocalTee(s),
        Instr::I32Const(3),
        Instr::Num(I32Shl),
        Instr::Load(LoadOp::I32, m(o.meta + 4)),
    ])?;
    trap_if(f, listening)?;
    f.ops([
        Instr::LocalGet(s),
        Instr::RefNull(RefType::ExternRef),
        Instr::TableSet(o.table.0),
        // meta[s] = { gen + 1 (even: free), next free }
        Instr::LocalGet(s),
        Instr::I32Const(3),
        Instr::Num(I32Shl),
        Instr::LocalGet(h),
        Instr::I32Const(16),
        Instr::Num(I32ShrU),
        Instr::I32Const(1),
        Instr::Num(I32Add),
        Instr::I32Const(0x7fff),
        Instr::Num(I32And),
        Instr::Store(StoreOp::I32, m(o.meta)),
        // generation 0x7fff was the last odd one: retire the slot
        Instr::LocalGet(h),
        Instr::I32Const(16),
        Instr::Num(I32ShrU),
        Instr::I32Const(0x7fff),
        Instr::Num(I32Eq),
    ])?;
    f.if_(BlockType::Empty)?;
    f.op(Instr::Return)?;
    f.end()?;
    f.ops([
        Instr::LocalGet(s),
        Instr::I32Const(3),
        Instr::Num(I32Shl),
        Instr::GlobalGet(o.free.0),
        Instr::Store(StoreOp::I32, m(o.meta + 4)),
        Instr::LocalGet(s),
        Instr::GlobalSet(o.free.0),
    ])
}

/// The exit of an export wrapper: null the slots from `mark` to the top
/// and reset the top.
pub(crate) fn scope_exit(f: &mut FuncBuilder<'_>, s: Scoped, mark: u32) -> Result<(), Error> {
    f.ops([
        Instr::LocalGet(mark),
        Instr::RefNull(RefType::ExternRef),
        Instr::GlobalGet(s.top.0),
        Instr::LocalGet(mark),
        Instr::Num(NumOp::I32Sub),
        Instr::TableFill(s.table.0),
        Instr::LocalGet(mark),
        Instr::GlobalSet(s.top.0),
    ])
}
