//! IR v0 interpreter (spec/ir-v0.md sections 4 and 7).

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use crate::Diag;
use crate::ir::*;

mod dbg;
pub use dbg::{DebugChecks, LoanAct, LoanFunc, LoanFuncs, Protect};

#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Int {
        v: u64,
        signed: bool,
        bits: u8,
    },
    Bool(bool),
    /// Stored as f64; a 32-bit value is always exactly representable as f32.
    Float {
        v: f64,
        bits: u8,
    },
    Unit,
    Ptr {
        loc: Loc,
        volatile: bool,
        /// Shared, never copied per pointer: a pointer step costs the same for a type of any
        /// size (ADR-0042 decision 11). An `Arc`, so that a value can cross threads.
        pointee: Arc<Ty>,
        /// The borrow tag of the debug checks ([`Machine::enable_debug_checks`]) this pointer
        /// was derived from; 0 for none. Only the debug checks set it, so it is always 0 in a
        /// normal run.
        tag: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Loc {
    /// Slot `idx` of memory object `obj`. Arrays are flattened into slots. `epoch` is the
    /// generation of the record `obj` the pointer was made for: the record of a stack object
    /// is reused for a new object after its call returns, and a pointer of an older
    /// generation is `use after return` (#211).
    Obj {
        obj: usize,
        idx: u64,
        epoch: u32,
    },
    Mmio(u64),
}

/// What a host extern asks the interpreter to do next.
pub enum Ext {
    Ret(Val),
    /// Run these interrupt handlers, then return `unit` to the caller.
    Interrupts(Vec<u32>),
    /// End the simulation normally.
    Halt,
    /// Call this function (IR name, no arguments) during the extern call, as foreign code
    /// re-entering the program would (a symbol found with `dlsym`, which the compiler cannot
    /// see), then return `unit` to the caller. Test hosts use it for the entry guard
    /// (RFC-0012 §4.7.3).
    Reenter(String),
    /// Call the function whose code address (`func.addr`, [`code_addr`]) is `addr` with
    /// `args` during the extern call, as a platform function that runs program code before it
    /// returns would (`pthread_join` of a thread that has not run yet: the thread runs to
    /// completion first, `host.native_activity`), give its result to [`Host::reentered`], then
    /// return `ret` to the caller.
    Call {
        addr: u64,
        args: Vec<Val>,
        ret: Val,
    },
}

/// The region of the interpreter's code addresses ([`code_addr`]). No memory object lives
/// there; it is a model-only value that no host maps.
pub const CODE_BASE: u64 = 0x00c0_de00_0000_0000;

/// The code address `func.addr` gives for the `k`-th function of the module (RFC-0014): a
/// scattered token in [`CODE_BASE`]'s 40-bit region, so address arithmetic on one
/// (`export_addr(f) + 16`) lands on no function, as it lands on no function entry natively.
/// [`Machine::export_at`] accepts only these exact values.
pub fn code_addr(k: usize) -> u64 {
    // splitmix64 of the index: distinct for every module-sized `k`, and far apart.
    let mut z = (k as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    CODE_BASE | (z & 0x00ff_ffff_fff0)
}

/// The seed `@rand_seed` gives in the interpreter (fixed, so a run can be replayed).
pub const MAP_SEED: u64 = 0x0123_4567_89ab_cdef;

pub trait Host {
    fn call(&mut self, name: &str, args: &[Val], mem: &mut Memory) -> Result<Ext, String>;
    fn mmio_read(&mut self, addr: u64, bits: u8) -> u64;
    fn mmio_write(&mut self, addr: u64, value: u64);
    /// A `volatile.store` of a `bits`-wide integer. Hosts that model byte-addressed memory
    /// (foreign C memory, `host.native_activity`) need the width; the default ignores it.
    fn mmio_store(&mut self, addr: u64, _bits: u8, value: u64) {
        self.mmio_write(addr, value)
    }
    /// Asked before each main-context instruction outside `critical`: an interrupt to take now.
    fn poll_irq(&mut self) -> Option<u32> {
        None
    }
    /// IR symbols this host calls or reads by name besides `entry`, handlers and exports
    /// (the generated shim's glue, a runtime's routines): roots of `ir::prune`
    /// (RFC-0012 §4.9 root 5). None of today's hosts needs one.
    fn ir_roots(&self) -> &[&str] {
        &[]
    }
    /// The function an [`Ext::Call`] asked for returned `ret`.
    fn reentered(&mut self, _ret: &Val) -> Result<(), String> {
        Ok(())
    }
    /// A plain `load` of a `ty` at the foreign address `addr`: the read behind `(*s.f).g`
    /// (RFC-0011 section 10.7, J1), which lowers to `inttoptr` to a non-volatile pointer,
    /// `field.addr` and `load`. `None`: this host maps nothing there (`host.jni` maps the
    /// `JNIEnv` and `JavaVM` tables, RFC-0011 core step 4).
    fn foreign_load(&mut self, _addr: u64, _ty: &Ty) -> Option<Result<Val, String>> {
        None
    }
    /// A `call_indirect` through the foreign code address `addr` (no function of the module):
    /// the result in a C register, which the interpreter reads at the call's result type as a
    /// backend does after a foreign call (narrow integers cut, a `bool` above 1 a
    /// `boundary_bool` trap; a float as its bits). `None`: no host function is there.
    fn foreign_call(
        &mut self,
        _addr: u64,
        _args: &[Val],
        _mem: &mut Memory,
    ) -> Option<Result<u64, String>> {
        None
    }
}

/// The workgroup an invocation belongs to and its shared memory (one object per `gpu.shared_alloc`).
struct GpuCtx {
    local: [u32; 2],
    group: [u32; 2],
    shared: HashMap<String, Val>,
}

/// An executing function frame: current block and instruction, and its values.
struct Frame<'m> {
    block: usize,
    inst: usize,
    env: HashMap<&'m str, Val>,
    /// Branches this frame took in a row with no instruction between them (counted only in a
    /// metered run), and the machine's `raw` at the last of them: `raw` moves with every
    /// instruction, so an unchanged `raw` means that none ran. See [`Machine::idle_branch`].
    idle: usize,
    idle_raw: u64,
}

impl<'m> Frame<'m> {
    fn new(f: &'m Func, args: Vec<Val>) -> Self {
        Frame {
            block: 0,
            inst: 0,
            env: f.params.iter().map(|(n, _)| n.as_str()).zip(args).collect(),
            idle: 0,
            idle_raw: 0,
        }
    }
}

enum Stop {
    Returned(Val),
    Barrier,
}

/// Counters reported after every run (spec section 7).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stats {
    pub heap_ops: u64,
    pub bounds_checks: u64,
    pub byte_copies: u64,
    pub max_call_depth: u64,
    /// Work the runtime inserted on its own. Must stay 0 (E5, A6).
    pub runtime_steps: u64,
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Returned(Val),
    Halted,
}

enum Fault {
    Halt,
    Err(Diag),
}

impl From<Diag> for Fault {
    fn from(d: Diag) -> Self {
        Fault::Err(d)
    }
}

struct Obj {
    slots: Vec<Option<Val>>,
    freed: bool,
    /// How many objects this record held before the one it holds now ([`Loc::Obj`]'s `epoch`):
    /// a stack object's record is reused once its call returned ([`Memory::release`]).
    epoch: u32,
    /// A `rodata` global: every store into it is an error.
    readonly: bool,
    /// Returned by `heap.alloc*`: the only objects `heap.free` accepts.
    heap: bool,
    /// The type the object was allocated as (its slots are that type's scalar leaves), when
    /// the allocation knows it: what [`Memory::extent`] reads. Shared, never a copy of the
    /// type per object (#179, N-b).
    ty: Option<ObjTy>,
}

/// The block index of every branch target of a function, by block: `[target]` for `br`,
/// `[then, else]` for `cond_br`, `[default, case...]` for `switch`; `usize::MAX` for a label
/// the function does not have.
type Targets = Rc<[Box<[usize]>]>;

/// The allocation type of an [`Obj`]: one value, or `n` values in a row (a heap block, a
/// host's buffer), of a type shared by every object allocated as it.
#[derive(Clone)]
enum ObjTy {
    One(Arc<Ty>),
    Array(Arc<Ty>, u64),
}

/// What a pointer step needs to know of a type, computed once per type (ADR-0042 decision
/// 11): `field.addr` and `elem.addr` read offsets here instead of summing the slots of the
/// fields before, and take the field's or element's type as a shared [`Arc`].
struct Shape {
    slots: u64,
    /// An array's element type.
    elem: Option<Arc<Ty>>,
    /// A struct's fields: the slot offset and type of each.
    fields: Box<[(u64, Arc<Ty>)]>,
    /// A struct's fields at a foreign address: the bytes of the sized fields before each.
    bytes: Box<[u64]>,
    /// [`Ty::size`].
    size: Option<u64>,
}

/// A hasher for addresses (the keys of [`TyCache`]): a multiply, not SipHash, since a pointer
/// step looks a type up.
#[derive(Default)]
struct AddrHasher(u64);

impl std::hash::Hasher for AddrHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(8) ^ b as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
    }
    fn write_usize(&mut self, n: usize) {
        self.0 = (n as u64)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .rotate_left(29);
    }
}

type AddrMap<V> = HashMap<usize, V, std::hash::BuildHasherDefault<AddrHasher>>;

/// The interpreter's types, each shared: by the address of the IR type an instruction names
/// (borrowed from the module for the machine's whole life, `'m`, so an address names one
/// type), and by the address of every [`Arc`] the machine made, which the cache holds so that
/// the address stays that type's. A type is copied once into an `Arc`, and once more for each
/// field or element type a pointer step reaches, never per instruction (ADR-0042 decision 11).
#[derive(Default)]
struct TyCache {
    by_ir: AddrMap<Arc<Ty>>,
    /// Every `Arc` made here, and its shape once a pointer step needed it.
    made: AddrMap<(Arc<Ty>, Option<Rc<Shape>>)>,
    /// A struct written by name only, resolved to the module's definition, by name.
    named: HashMap<String, Arc<Ty>>,
}

impl TyCache {
    fn get<'m>(&mut self, t: &'m Ty, _module: &'m Module) -> Arc<Ty> {
        if let Some(r) = self.by_ir.get(&(t as *const Ty as usize)) {
            return r.clone();
        }
        let r = self.keep(Arc::new(t.clone()));
        self.by_ir.insert(t as *const Ty as usize, r.clone());
        r
    }

    /// Hold `r`, so that its address names its type for the machine's life.
    fn keep(&mut self, r: Arc<Ty>) -> Arc<Ty> {
        self.made
            .entry(Arc::as_ptr(&r) as usize)
            .or_insert_with(|| (r.clone(), None));
        r
    }

    /// The shape of `t`. A type the cache made is measured once and keeps its shape (and the
    /// cache keeps the field and element types it gives); any other (a host's) is measured
    /// each time, which costs its size.
    fn shape(&mut self, t: &Arc<Ty>) -> Rc<Shape> {
        let key = Arc::as_ptr(t) as usize;
        match self.made.get(&key) {
            Some((_, Some(s))) => s.clone(),
            Some((_, None)) => {
                let s = Rc::new(self.measure(t, true));
                self.made.get_mut(&key).expect("made").1 = Some(s.clone());
                s
            }
            None => Rc::new(self.measure(t, false)),
        }
    }

    fn measure(&mut self, t: &Ty, keep: bool) -> Shape {
        let mut rc = |t: &Ty| {
            let r = Arc::new(t.clone());
            if keep { self.keep(r) } else { r }
        };
        let (elem, fields, bytes) = match t {
            Ty::Array(e, _) => (Some(rc(e)), Vec::new(), Vec::new()),
            Ty::Struct(_, fs) => {
                let (mut at, mut by) = (0u64, 0u64);
                let mut fields = Vec::with_capacity(fs.len());
                let mut bytes = Vec::with_capacity(fs.len());
                for f in fs {
                    fields.push((at, rc(f)));
                    bytes.push(by);
                    at = at.saturating_add(slots(f));
                    by = by.wrapping_add(f.size().unwrap_or(0));
                }
                (None, fields, bytes)
            }
            _ => (None, Vec::new(), Vec::new()),
        };
        Shape {
            slots: slots(t),
            elem,
            fields: fields.into(),
            bytes: bytes.into(),
            size: t.size(),
        }
    }
}

/// Program memory: stack, heap and global objects. Hosts read and write it through extern pointer arguments.
#[derive(Default)]
pub struct Memory {
    objs: Vec<Obj>,
    /// The stack objects of the calls that are running, innermost last (#211). A call gives
    /// back those it made when it returns ([`Memory::release`]). Empty under the debug
    /// checks, which free a call's stack objects themselves and keep their records.
    stack: Vec<usize>,
    /// Records of stack objects whose call returned, each with its generation already moved
    /// on: the next object takes one of them instead of a new record, so the records of a
    /// run are at most as many as the objects it holds at once (plus heap tombstones).
    spare: Vec<usize>,
    /// The fuzzer's debug checks ([`Machine::enable_debug_checks`]); `None` in a normal run.
    dbg: Option<Box<dbg::Dbg>>,
    /// Work that is not an instruction, for the pace of the deadline check
    /// ([`Machine::check_limits`], ADR-0042): one per slot allocated or copied, per branch of
    /// a metered frame, and per marker and slot the loan tracker handles.
    work: u64,
    /// Slots of every object whose storage is still held (all of them, but heap objects that
    /// were freed in a run without debug checks), plus one per object for its record, which
    /// stays when the object is freed ([`Machine::mem_limit`], [`OBJ_RECORD_SLOTS`]).
    retained: u64,
}

/// The debug tag of a pointer value (0 for anything else).
fn tag_of(p: &Val) -> u32 {
    match p {
        Val::Ptr { tag, .. } => *tag,
        _ => 0,
    }
}

/// Number of slots a value of this type occupies (arrays are flattened).
/// Saturating: a type of IR text can name more than `u64::MAX` slots, which no limit admits.
pub(crate) fn slots(t: &Ty) -> u64 {
    match t {
        Ty::Array(e, n) => slots(e).saturating_mul(*n),
        Ty::Struct(_, fs) => fs.iter().fold(0u64, |a, f| a.saturating_add(slots(f))),
        _ => 1,
    }
}

/// The scalar types of one value of `t`, in slot order.
fn leaf_tys<'t>(t: &'t Ty, out: &mut Vec<&'t Ty>) {
    match t {
        Ty::Array(e, n) => (0..*n).for_each(|_| leaf_tys(e, out)),
        Ty::Struct(_, fs) => fs.iter().for_each(|f| leaf_tys(f, out)),
        _ => out.push(t),
    }
}

impl Memory {
    fn alloc(&mut self, n: u64, init: Option<Val>) -> usize {
        self.work += n;
        // A record given back by a call that returned holds the new object: its generation
        // has moved on, so the pointers to the object it held before stay dead.
        if let Some(obj) = self.spare.pop() {
            self.retained += n;
            let o = &mut self.objs[obj];
            o.slots = vec![init; n as usize];
            o.freed = false;
            o.readonly = false;
            o.heap = false;
            o.ty = None;
            return obj;
        }
        self.retained += n + OBJ_RECORD_SLOTS;
        self.objs.push(Obj {
            slots: vec![init; n as usize],
            freed: false,
            epoch: 0,
            readonly: false,
            heap: false,
            ty: None,
        });
        self.objs.len() - 1
    }

    /// What a new object's record adds to the memory held: nothing when it reuses a record
    /// a returned call gave back ([`Memory::alloc`]).
    fn record_slots(&self) -> u64 {
        if self.spare.is_empty() {
            OBJ_RECORD_SLOTS
        } else {
            0
        }
    }

    /// A pointer to slot 0 of object `obj` as it is now.
    fn ptr_to(&self, obj: usize, pointee: Arc<Ty>) -> Val {
        Val::Ptr {
            loc: Loc::Obj {
                obj,
                idx: 0,
                epoch: self.objs[obj].epoch,
            },
            volatile: false,
            pointee,
            tag: 0,
        }
    }

    /// The calls that made the stack objects past the first `mark` returned: their storage is
    /// given back and their records are reused (#211). Each record's generation moves on, so a
    /// pointer to an object a returned call made is `use after return` from now on, whichever
    /// object its record holds later. A record whose generation would wrap is retired (kept,
    /// never reused), so no two objects of a record ever share a generation.
    fn release(&mut self, mark: usize) {
        while self.stack.len() > mark {
            let obj = self.stack.pop().unwrap();
            let o = &mut self.objs[obj];
            self.retained -= o.slots.len() as u64;
            o.slots = Vec::new();
            o.ty = None;
            if let Some(g) = o.epoch.checked_add(1) {
                o.epoch = g;
                self.spare.push(obj);
            } else {
                o.freed = true;
            }
        }
    }

    /// [`Memory::alloc`] of one value of type `t`, whose layout the object remembers.
    fn alloc_ty(&mut self, t: Arc<Ty>) -> usize {
        let obj = self.alloc(slots(&t), None);
        self.objs[obj].ty = Some(ObjTy::One(t));
        obj
    }

    /// How many consecutive values of `es` slots each lie between the slot `p` points at and
    /// the end of the innermost array of its memory object that this slot starts an element
    /// of (an array whose elements tile such a value: `es` is a multiple of their slots); 1
    /// when it starts no such element (a struct field, a lone value). `None` when `p` is no
    /// pointer into an object whose allocation type is known.
    /// Hosts bound a foreign copy through a pointer with it (`host.jni`, ADR-0034 decision 3):
    /// the memory object is the whole struct or array a pointer was derived from, so its end
    /// alone would let a copy run from one field into the next.
    pub fn extent(&self, p: &Val, es: u64) -> Option<u64> {
        fn array(e: &Ty, n: u64, at: u64, es: u64) -> Option<u64> {
            let s = slots(e);
            if s == 0 || at >= s * n {
                return None;
            }
            let (k, r) = (at / s, at % s);
            // A struct of one slot shares its slot with its only field: a pointer there is a
            // pointer to that field, a buffer of 1, not to a row of the structs (#179, N-a).
            let row = r == 0 && es.is_multiple_of(s) && !(s == 1 && matches!(e, Ty::Struct(..)));
            walk(e, r, es).or(row.then(|| (n - k) / (es / s)))
        }
        fn walk(t: &Ty, at: u64, es: u64) -> Option<u64> {
            match t {
                Ty::Array(e, n) => array(e, *n, at, es),
                Ty::Struct(_, fs) => {
                    let mut base = 0;
                    for f in fs {
                        let s = slots(f);
                        if at < base + s {
                            return walk(f, at - base, es);
                        }
                        base += s;
                    }
                    None
                }
                _ => None,
            }
        }
        let Val::Ptr {
            loc: Loc::Obj { obj, idx, epoch },
            ..
        } = p
        else {
            return None;
        };
        let o = &self.objs[*obj];
        // A stack object of a call that returned: an access is `use after return`.
        if o.epoch != *epoch {
            return None;
        }
        let t = o.ty.as_ref()?;
        // A freed heap object has given its slots back; its type still says how many it had.
        let len = match t {
            _ if !o.freed => o.slots.len() as u64,
            ObjTy::One(t) => slots(t),
            ObjTy::Array(t, n) => slots(t) * n,
        };
        if *idx >= len {
            return Some(0);
        }
        let k = match t {
            ObjTy::One(t) => walk(t, *idx, es),
            ObjTy::Array(e, n) => array(e, *n, *idx, es),
        };
        Some(k.unwrap_or(1))
    }

    fn resolve(&self, p: &Val, off: u64) -> Result<(usize, usize), String> {
        match p {
            Val::Ptr {
                loc: Loc::Obj { obj, idx, epoch },
                volatile,
                ..
            } => {
                if *volatile {
                    return Err("plain access through a volatile pointer (E7)".into());
                }
                let o = &self.objs[*obj];
                // The record has held another object since (or holds none now): the call that
                // made the object this pointer points into returned (#211).
                if o.epoch != *epoch {
                    return Err(USE_AFTER_RETURN.into());
                }
                if o.freed {
                    if self
                        .dbg
                        .as_ref()
                        .is_some_and(|d| d.scope_freed.contains(obj))
                    {
                        return Err(
                            "debug check: use after scope end (a stack object of a call that returned)"
                                .into(),
                        );
                    }
                    // A retired record ([`Memory::release`]): only a heap object is freed
                    // otherwise.
                    if !o.heap {
                        return Err(USE_AFTER_RETURN.into());
                    }
                    return Err("use after free".into());
                }
                let i = idx.wrapping_add(off);
                if i >= o.slots.len() as u64 {
                    return Err(format!(
                        "out-of-bounds memory access: slot {} of {}",
                        i as i64,
                        o.slots.len()
                    ));
                }
                Ok((*obj, i as usize))
            }
            Val::Ptr {
                loc: Loc::Mmio(_), ..
            } => Err("plain access to a device address; use volatile.load/store (E7)".into()),
            other => Err(format!("expected a pointer, got {other:?}")),
        }
    }

    /// `resolve` for a write: read-only data (`rodata`) cannot be written.
    fn resolve_mut(&self, p: &Val, off: u64) -> Result<(usize, usize), String> {
        let (o, i) = self.resolve(p, off)?;
        if self.objs[o].readonly {
            return Err("write to read-only data (rodata)".into());
        }
        Ok((o, i))
    }

    /// Read the slot `off` places after `p`.
    pub fn read(&self, p: &Val, off: u64) -> Result<Val, String> {
        let (o, i) = self.resolve(p, off)?;
        if let Some(d) = &self.dbg {
            d.check(tag_of(p), o, i, dbg::Access::Read)?;
        }
        self.objs[o].slots[i]
            .clone()
            .ok_or_else(|| "load from uninitialized memory".into())
    }

    /// Allocate an array of `vals` (all of type `elem`) and return a pointer to its first element.
    /// For hosts and tests that hand buffers to a program.
    pub fn alloc_array(&mut self, elem: Ty, vals: Vec<Val>) -> Val {
        let n = vals.len() as u64;
        let obj = self.alloc(n, None);
        let elem = Arc::new(elem);
        self.objs[obj].ty = Some(ObjTy::Array(elem.clone(), n));
        for (k, v) in vals.into_iter().enumerate() {
            self.objs[obj].slots[k] = Some(v);
        }
        self.ptr_to(obj, elem)
    }

    /// Copy the slot `off` places after `src` to the same place after `dst`. An uninitialized
    /// slot stays uninitialized (the inactive payload slots of an enum value, RFC-0004).
    fn copy_slot(&mut self, dst: &Val, src: &Val, off: u64) -> Result<(), String> {
        let (so, si) = self.resolve(src, off)?;
        let (d, di) = self.resolve_mut(dst, off)?;
        if let Some(g) = &mut self.dbg {
            let spare = g
                .copy
                .as_ref()
                .is_none_or(|c| c.1.iter().any(|&(o, a, b)| o == so && (a..b).contains(&si)));
            let how = if spare {
                dbg::Access::Copy
            } else {
                dbg::Access::CopyLive
            };
            g.check(tag_of(src), so, si, how)?;
            g.check(tag_of(dst), d, di, dbg::Access::Write)?;
            g.copied(tag_of(dst), (so, si), (d, di));
            if g.loans
                && let Some(v) = self.objs[so].slots[si].clone()
            {
                self.dbg_adopt(&v, tag_of(dst));
            }
        }
        self.objs[d].slots[di] = self.objs[so].slots[si].clone();
        Ok(())
    }

    /// Debug checks: tag the reference parameters of a call to `f` (their pointers in `args`)
    /// and open the call's frame. Gives the `&mut` tags it made, which end when it returns,
    /// and, under the loan tracker, whether every `&mut` argument's loan was still valid for
    /// all it covers (the call must not run when it was not; the frame is open either way).
    fn dbg_enter(&mut self, f: &Func, args: &mut [Val]) -> (Vec<u32>, Result<(), String>) {
        let Some(d) = self.dbg.as_mut() else {
            return (Vec::new(), Ok(()));
        };
        d.frames.push(Vec::new());
        let mut uniq = Vec::new();
        let mut stamps = Vec::new();
        for p in d.protects(&f.name).unwrap_or_default() {
            let Some(k) = f.params.iter().position(|(n, _)| *n == p.ptr) else {
                continue;
            };
            let n = match &p.len {
                Some(l) => match f.params.iter().position(|(n, _)| n == l).map(|j| &args[j]) {
                    Some(Val::Int { v, .. }) => *v,
                    _ => continue,
                },
                None => 1,
            };
            let (obj, idx, hi, parent, array) = match &args[k] {
                Val::Ptr {
                    loc: Loc::Obj { obj, idx, .. },
                    pointee,
                    tag,
                    ..
                } => (
                    *obj,
                    *idx,
                    idx.saturating_add(n.saturating_mul(slots(pointee))),
                    *tag,
                    p.len.is_none() && matches!(**pointee, Ty::Array(..)),
                ),
                _ => continue,
            };
            if let Some(t) = d.new_tag(parent, p.unique, obj, idx, hi, &f.name) {
                // #251: the parameter keeps the array bound of the address passed (a view of
                // `p.x` may not reach `p.y`), and a reference to an array no more than that
                // array.
                if d.loans {
                    d.bound(t, parent, None, false);
                    if array {
                        d.narrow(t, (obj, idx as usize, hi as usize));
                    }
                }
                if let Val::Ptr { tag, .. } = &mut args[k] {
                    *tag = t;
                }
                if p.unique {
                    uniq.push(t);
                    stamps.push((args[k].clone(), n, t));
                }
            }
        }
        if self.dbg.as_ref().is_some_and(|d| d.loans) {
            // RFC-0013 §5.4: a `&mut` argument is a write of everything under it, through it:
            // the whole extent of a view, not only the slots the callee happens to touch. The
            // parameter's tag is new, so the check is of the loan the caller passed.
            for (p, n, t) in stamps {
                if let Err(e) = self.dbg_deep_write(&p, n, t, dbg::Cause::Call) {
                    return (uniq, Err(e));
                }
            }
        }
        (uniq, Ok(()))
    }

    /// The slots `p` points at: one value of its pointee type, cut to its object.
    fn dbg_pointee(&self, p: &Val) -> Option<(usize, usize, usize)> {
        let Val::Ptr {
            loc: Loc::Obj { obj, idx, .. },
            pointee,
            ..
        } = p
        else {
            return None;
        };
        let n = self.objs[*obj].slots.len() as u64;
        (*idx < n).then(|| {
            (
                *obj,
                *idx as usize,
                idx.saturating_add(slots(pointee)).min(n) as usize,
            )
        })
    }

    /// Everything under `p` taken as `n` values of its pointee type (a view's length; 1 for
    /// a reference): their slots, cut to the object, and the memory those values own through
    /// owning pointers (the buffers of the `Vec`s they hold, a `Map`'s entries and index table,
    /// nested ones included). RFC-0013 §5.4, a deep access.
    fn dbg_under(&self, p: &Val, n: u64) -> Vec<(usize, usize, usize)> {
        let Val::Ptr {
            loc: Loc::Obj { obj, idx, .. },
            pointee,
            ..
        } = p
        else {
            return Vec::new();
        };
        let len = self.objs[*obj].slots.len() as u64;
        if *idx >= len {
            return Vec::new();
        }
        let es = slots(pointee);
        let hi = idx.saturating_add(n.saturating_mul(es)).min(len);
        let mut out = vec![(*obj, *idx as usize, hi as usize)];
        let mut at = *idx;
        while es > 0 && at + es <= hi && out.len() < Self::MAX_RANGES {
            self.dbg_bufs(*obj, at as usize, pointee, &mut out);
            at += es;
        }
        out
    }

    /// More ranges than any generated program has; stops a runaway walk.
    const MAX_RANGES: usize = 4096;

    fn dbg_bufs(&self, obj: usize, at: usize, t: &Ty, out: &mut Vec<(usize, usize, usize)>) {
        fn holds_vec(t: &Ty) -> bool {
            match t {
                Ty::Struct(n, fs) => n.starts_with("Vec<") || fs.iter().any(holds_vec),
                Ty::Array(e, _) => holds_vec(e),
                _ => false,
            }
        }
        if out.len() >= Self::MAX_RANGES || !holds_vec(t) {
            return;
        }
        let int = |i: usize| match self.objs[obj].slots.get(i) {
            Some(Some(Val::Int { v, .. })) => Some(*v as usize),
            _ => None,
        };
        match t {
            Ty::Struct(n, fs) if n.starts_with("Vec<") => {
                let (Some(Ty::Ptr { pointee: e, .. }), Some(len), Some(cap)) =
                    (fs.first(), int(at + 1), int(at + 2))
                else {
                    return;
                };
                let Some(Some(Val::Ptr {
                    loc:
                        Loc::Obj {
                            obj: b, idx: bi, ..
                        },
                    ..
                })) = self.objs[obj].slots.get(at)
                else {
                    return;
                };
                let (b, bi, es) = (*b, *bi as usize, slots(e) as usize);
                if cap == 0 || self.objs[b].freed {
                    return;
                }
                let end = (bi + cap * es).min(self.objs[b].slots.len());
                out.push((b, bi, end));
                for k in 0..len {
                    if bi + (k + 1) * es <= end {
                        self.dbg_bufs(b, bi + k * es, e, out);
                    }
                }
            }
            Ty::Struct(n, fs) => {
                let mut off = at;
                for f in fs {
                    self.dbg_bufs(obj, off, f, out);
                    off += slots(f) as usize;
                }
                // A `Map` owns its index table too (one heap object of `u32`s, the field
                // after the entries). No view of the source language points into it, but a
                // generated method's pointer does, and a deep write covers all the map owns.
                if n.starts_with("Map<")
                    && let Some(store) = fs.first()
                    && let Some(Some(Val::Ptr {
                        loc:
                            Loc::Obj {
                                obj: b, idx: bi, ..
                            },
                        ..
                    })) = self.objs[obj].slots.get(at + slots(store) as usize)
                    && self.objs[*b].heap
                    && !self.objs[*b].freed
                {
                    out.push((*b, *bi as usize, self.objs[*b].slots.len()));
                }
            }
            Ty::Array(e, n) => {
                let es = slots(e) as usize;
                for k in 0..*n as usize {
                    self.dbg_bufs(obj, at + k * es, e, out);
                }
            }
            _ => {}
        }
    }

    /// Loan tracker: the pointer `v` was stored through a pointer with tag `by`. If it is an
    /// owning pointer (the address of a heap object, with no loan), the object now belongs to
    /// the place it was stored in: its slots, and those of the heap objects it owns in turn,
    /// count as written through `by`. So the writes that filled a buffer before its address
    /// was stored (a growth copies into the new buffer first; a `Vec` is built and then moved
    /// into a field) do not invalidate the loans the buffer is reached through afterwards
    /// (RFC-0013 §5.1: an ownership move carries no loan; §5.4, `heap.alloc`).
    fn dbg_adopt(&mut self, v: &Val, by: u32) {
        let base = |m: &Memory, v: &Val| match v {
            Val::Ptr {
                loc: Loc::Obj { obj, idx: 0, .. },
                tag: 0,
                ..
            } if m.objs[*obj].heap && !m.objs[*obj].freed => Some(*obj),
            _ => None,
        };
        let Some(o) = base(self, v) else { return };
        let (mut work, mut seen) = (vec![o], HashSet::new());
        while let Some(o) = work.pop() {
            if !seen.insert(o) {
                continue;
            }
            for i in 0..self.objs[o].slots.len() {
                if let Some(x) = &self.objs[o].slots[i]
                    && let Some(n) = base(self, x)
                {
                    work.push(n);
                }
                if let Some(d) = self.dbg.as_mut() {
                    d.stamp(by, o, i, dbg::Cause::Write);
                }
            }
        }
    }

    /// Loan tracker: everything under `p`, taken as `n` values of its pointee type
    /// ([`dbg_under`](Self::dbg_under)), is used and then counts as written through tag `by`
    /// (a `move`, a `&mut` or by-value argument: RFC-0013 §5.4's deep write). Every slot is
    /// checked against `p`'s loan before it is stamped: a stamp records a write through that
    /// loan, so stamping a slot that was written through another path since the loan was made
    /// would erase the only record of the conflict (review of #182).
    fn dbg_deep_write(
        &mut self,
        p: &Val,
        n: u64,
        by: u32,
        cause: dbg::Cause,
    ) -> Result<(), String> {
        let under = self.dbg_under(p, n);
        self.work += under.iter().map(|&(_, a, b)| (b - a) as u64).sum::<u64>();
        let Some(d) = self.dbg.as_mut() else {
            return Ok(());
        };
        for &(o, a, b) in &under {
            // A freed object is the interpreter's own `use after free` at the access.
            if !self.objs[o].freed {
                for i in a..b {
                    d.check(tag_of(p), o, i, dbg::Access::Use)?;
                }
            }
        }
        for (o, a, b) in under {
            (a..b).for_each(|i| d.stamp(by, o, i, cause));
        }
        Ok(())
    }

    /// Loan tracker: the value `p` points at is gone (its scope ended, or its destructor ran).
    fn dbg_kill(&mut self, p: &Val) {
        if let (Some((o, lo, hi)), Some(d)) = (self.dbg_pointee(p), self.dbg.as_mut()) {
            d.kill(tag_of(p), o, lo, hi);
        }
    }

    /// Debug checks: a call returned. Its `&mut` tags end and its stack objects are freed.
    fn dbg_leave(&mut self, uniq: &[u32]) {
        let Some(d) = self.dbg.as_mut() else { return };
        d.end_unique(uniq);
        for o in d.frames.pop().unwrap_or_default() {
            self.objs[o].freed = true;
            d.scope_freed.insert(o);
        }
    }

    /// Debug checks: a std collection method ran on the collection at `p`. The element slots
    /// past its length are dead until written again.
    fn dbg_coll(&mut self, p: &Val) {
        self.dbg_coll_range(p, None)
    }

    /// The slot that holds the length of the collection at `p`: (object, slot).
    fn dbg_len_slot(&self, p: &Val) -> Option<(usize, usize)> {
        let Val::Ptr {
            loc: Loc::Obj { obj, idx, epoch },
            pointee,
            ..
        } = p
        else {
            return None;
        };
        let Ty::Struct(n, fs) = &**pointee else {
            return None;
        };
        let idx = *idx as usize;
        if n.starts_with("FixedVec<") || n.starts_with("FixedString<") {
            let Some(Ty::Array(e, cap)) = fs.first() else {
                return None;
            };
            Some((*obj, idx + slots(e) as usize * *cap as usize))
        } else if n.starts_with("Vec<") {
            Some((*obj, idx + 1))
        } else if n.starts_with("Map<") || n.starts_with("FixedMap<") {
            self.dbg_len_slot(&Val::Ptr {
                loc: Loc::Obj {
                    obj: *obj,
                    idx: idx as u64,
                    epoch: *epoch,
                },
                volatile: false,
                pointee: Arc::new(fs.first()?.clone()),
                tag: 0,
            })
        } else {
            None
        }
    }

    /// Debug checks for one `copy.bytes` of `n` slots from `s` (module docs of `interp::dbg`):
    /// whether the copied type holds a resource (the copy then carries the values), and the
    /// source slots that are spare capacity of a fixed collection inside the copied type.
    fn dbg_copy_plan(&self, s: &Val, n: u64) -> dbg::CopyPlan {
        fn holds(t: &Ty, res: &std::collections::HashMap<String, String>) -> bool {
            match t {
                Ty::Struct(n, fs) => res.contains_key(n) || fs.iter().any(|f| holds(f, res)),
                Ty::Array(e, _) => holds(e, res),
                _ => false,
            }
        }
        fn fixed(t: &Ty) -> bool {
            match t {
                Ty::Struct(n, fs) => n.starts_with("Fixed") || fs.iter().any(fixed),
                Ty::Array(e, _) => fixed(e),
                _ => false,
            }
        }
        let (
            Some(d),
            Val::Ptr {
                loc: Loc::Obj { obj, idx, .. },
                pointee,
                ..
            },
        ) = (&self.dbg, s)
        else {
            return (false, Vec::new());
        };
        let carries = !d.res_types.is_empty() && holds(pointee, &d.res_types);
        let mut spare = Vec::new();
        let es = slots(pointee);
        if es > 0 && fixed(pointee) {
            let mut at = *idx;
            while at + es <= idx.saturating_add(n) && spare.len() < Self::MAX_RANGES {
                self.dbg_spare(*obj, at as usize, pointee, &mut spare);
                at += es;
            }
        }
        (carries, spare)
    }

    /// Debug checks (issue #201): `copy.bytes` of `n` slots from `s` reads them. A source value
    /// (each run of the slots of `s`'s pointee; all `n` when it has none) in which no slot holds
    /// a value is a stale read: every slot is dead (past a length, its scope ended, its
    /// destructor ran) or was never written (a fresh buffer's slots past the length). The spare
    /// capacity of a fixed collection copied with it (`plan`) is not looked at. A value with one
    /// live slot is a value (an enum whose unused payload was dropped is still its tag).
    fn dbg_copy_reads(&self, s: &Val, n: u64, plan: &dbg::CopyPlan) -> Result<(), String> {
        let (Some(d), Val::Ptr { pointee, .. }) = (&self.dbg, s) else {
            return Ok(());
        };
        let es = match slots(pointee) {
            0 => n,
            k => k,
        };
        let mut k = 0;
        while k < n {
            let end = k.saturating_add(es).min(n);
            let (mut looked, mut held) = (false, false);
            for off in k..end {
                let Ok((o, i)) = self.resolve(s, off) else {
                    // `copy_slot` reports it.
                    return Ok(());
                };
                if plan
                    .1
                    .iter()
                    .any(|&(po, a, b)| po == o && (a..b).contains(&i))
                {
                    continue;
                }
                looked = true;
                if self.objs[o].slots[i].is_some() && !d.is_dead(o, i) {
                    held = true;
                    break;
                }
            }
            if looked && !held {
                return Err(
                    "debug check: stale read: `copy.bytes` from a value that is not there (every slot of it is past its collection's length, was never written, or was dropped or ended its scope)"
                        .into(),
                );
            }
            k = end;
        }
        Ok(())
    }

    /// The spare capacity of the fixed collections inside the value of type `t` at `at`.
    fn dbg_spare(&self, obj: usize, at: usize, t: &Ty, out: &mut Vec<(usize, usize, usize)>) {
        if out.len() >= Self::MAX_RANGES {
            return;
        }
        match t {
            Ty::Struct(n, fs) if n.starts_with("FixedVec<") || n.starts_with("FixedString<") => {
                let Some(Ty::Array(e, cap)) = fs.first() else {
                    return;
                };
                let (es, cap) = (slots(e) as usize, *cap as usize);
                let len = match self.objs[obj].slots.get(at + es * cap) {
                    Some(Some(Val::Int { v, .. })) => (*v as usize).min(cap),
                    // No length to read (the unused payload of an enum): all of it.
                    _ => 0,
                };
                out.push((obj, at + len * es, at + cap * es));
                for k in 0..len {
                    self.dbg_spare(obj, at + k * es, e, out);
                }
            }
            Ty::Struct(_, fs) => {
                let mut off = at;
                for f in fs {
                    self.dbg_spare(obj, off, f, out);
                    off += slots(f) as usize;
                }
            }
            Ty::Array(e, n) => {
                let es = slots(e) as usize;
                for k in 0..*n as usize {
                    self.dbg_spare(obj, at + k * es, e, out);
                }
            }
            _ => {}
        }
    }

    /// Debug checks (issue #201): a collection method or drop glue stored the length `new` over
    /// `old` in its receiver `p`. The slots the length no longer covers are dead now. Only in a
    /// method that moves an element out after lowering the length (`moves_out`: `pop`,
    /// `truncate`) does a store of exactly one less leave the slot at the new length to it.
    fn dbg_shrunk(&mut self, p: &Val, old: usize, new: usize, moves_out: bool) {
        if old - new > 1 || !moves_out {
            self.dbg_coll_range(p, Some((new, old)));
        }
    }

    /// [`dbg_coll`](Self::dbg_coll) for the elements `range` (from, to) instead of all those
    /// past the length.
    fn dbg_coll_range(&mut self, p: &Val, range: Option<(usize, usize)>) {
        let Val::Ptr {
            loc: Loc::Obj { obj, idx, epoch },
            pointee,
            ..
        } = p
        else {
            return;
        };
        let Ty::Struct(n, fs) = &**pointee else {
            return;
        };
        let (obj, idx, by) = (*obj, *idx as usize, tag_of(p));
        let int = |m: &Memory, i: usize| match m.objs[obj].slots.get(i) {
            Some(Some(Val::Int { v, .. })) => Some(*v as usize),
            _ => None,
        };
        if n.starts_with("FixedVec<") || n.starts_with("FixedString<") {
            let Some(Ty::Array(e, cap)) = fs.first() else {
                return;
            };
            let (es, cap) = (slots(e) as usize, *cap as usize);
            if let Some(len) = int(self, idx + es * cap)
                && let Some(d) = self.dbg.as_mut()
            {
                let (lo, hi) = range.unwrap_or((len, cap));
                d.kill_as(
                    by,
                    obj,
                    idx + lo.min(cap) * es,
                    idx + hi.min(cap) * es,
                    dbg::Cause::Spare,
                );
            }
        } else if n.starts_with("Vec<") {
            let Some(Ty::Ptr { pointee: e, .. }) = fs.first() else {
                return;
            };
            let es = slots(e) as usize;
            let (Some(len), Some(cap)) = (int(self, idx + 1), int(self, idx + 2)) else {
                return;
            };
            if let Some(Some(Val::Ptr {
                loc: Loc::Obj {
                    obj: b, idx: bi, ..
                },
                ..
            })) = self.objs[obj].slots.get(idx)
            {
                let (b, bi) = (*b, *bi as usize);
                let end = (bi + cap * es).min(self.objs[b].slots.len());
                if !self.objs[b].freed
                    && let Some(d) = self.dbg.as_mut()
                {
                    let (lo, hi) = range.unwrap_or((len, cap));
                    d.kill_as(
                        by,
                        b,
                        (bi + lo * es).min(end),
                        (bi + hi * es).min(end),
                        dbg::Cause::Spare,
                    );
                }
            }
        } else if (n.starts_with("Map<") || n.starts_with("FixedMap<"))
            && let Some(st) = fs.first()
        {
            self.dbg_coll_range(
                &Val::Ptr {
                    loc: Loc::Obj {
                        obj,
                        idx: idx as u64,
                        epoch: *epoch,
                    },
                    volatile: false,
                    pointee: Arc::new(st.clone()),
                    tag: by,
                },
                range,
            );
        }
    }

    /// Write the slot `off` places after `p`.
    pub fn write(&mut self, p: &Val, off: u64, mut v: Val) -> Result<(), String> {
        let (o, i) = self.resolve_mut(p, off)?;
        // Debug checks (issue #201): a running collection method lowers its receiver's length.
        let shrunk = match (&self.dbg, &v, &self.objs[o].slots[i]) {
            (Some(d), Val::Int { v: new, .. }, Some(Val::Int { v: old, .. })) if new < old => d
                .recv_len
                .iter()
                .rev()
                .flatten()
                .find(|r| (r.1, r.2) == (o, i))
                .map(|r| (r.0.clone(), *old as usize, *new as usize, r.3)),
            _ => None,
        };
        if let Some((recv, old, new, moves_out)) = shrunk {
            self.dbg_shrunk(&recv, old, new, moves_out);
        }
        if let Some(d) = &mut self.dbg {
            d.check(tag_of(p), o, i, dbg::Access::Write)?;
            d.wrote(tag_of(p), o, i);
            if let Val::Ptr { tag, .. } = &mut v
                && d.loans
            {
                *tag = d.stored(*tag);
                self.dbg_adopt(&v, tag_of(p));
            }
        }
        self.objs[o].slots[i] = Some(v);
        Ok(())
    }
}

pub struct Machine<'m, H: Host> {
    module: &'m Module,
    /// The module's struct definitions: a pointer to a struct written without fields is
    /// stepped by `field.addr` as one to the definition (ADR-0038 decision 8).
    structs: crate::ir::Structs<'m>,
    /// The functions `ir::prune` keeps: only these may run (RFC-0012 §4.9, the interpreter
    /// runs the pruned module).
    kept: HashSet<&'m str>,
    /// The static type of each `call_indirect` (by instruction address), for the class
    /// check (ADR-0022).
    indirect: HashMap<usize, crate::ir::FnSig>,
    /// The address-taken functions: the only targets a class check accepts.
    taken: HashSet<&'m str>,
    pub host: H,
    pub stats: Stats,
    pub mem: Memory,
    /// The marked IR the loan tracker runs ([`Machine::enable_loan_tracker`]); `None` in a
    /// normal run.
    loan_fns: Option<&'m LoanFuncs>,
    /// The functions in which the tracker met a marker whose operand had no value
    /// ([`Machine::loan_markers_skipped`]).
    loan_skipped: Vec<String>,
    globals: HashMap<String, usize>,
    depth: u64,
    gpu: Option<GpuCtx>,
    /// Per launch: for each slot updated by an atomic, the first workgroup that did so and
    /// whether any atomic on it used `workgroup` scope (G7).
    atomic_scopes: HashMap<(usize, u32, usize), ([u32; 2], bool)>,
    /// Handlers running (interrupts are not nested) and open critical sections (interrupts masked).
    irq_depth: u64,
    critical: u64,
    /// The most heap slots live at once (`heap.alloc`, `heap.alloc_n`, `heap.try_alloc_n`); past
    /// it an allocation fails, as an allocator out of memory would. `None`: `HEAP_LIVE_SLOTS`.
    /// Tests lower it to reach RFC-0007's failure paths.
    pub heap_limit: Option<u64>,
    heap_live: u64,
    /// The most IR frames active at once; a call past it traps with `stack overflow`.
    /// `None`: `CALL_DEPTH_LIMIT`. Tests lower it to reach the trap on a small host stack.
    pub depth_limit: Option<u64>,
    /// The most steps one `call_export` (or `run_entry`) may take; past it the call fails with
    /// `step budget`. `None`: no budget. The Web tests set it so that an export that spins
    /// (W1) fails instead of hanging; the benchmark's Onuri time limits are step budgets
    /// (ADR-0020). What a step is: see [`std_call_cost`]. Every run of a program's own code
    /// spends it, a loop of blocks without instructions included (ADR-0042).
    pub step_limit: Option<u64>,
    /// The shared allocation types of the memory's objects (`Obj::ty`).
    tys: TyCache,
    steps: u64,
    /// Words moved by copies and not yet charged (one step per [`WORDS_PER_STEP`]).
    moved: u64,
    /// The interpreter's work while metering, to check `deadline` every [`DEADLINE_EVERY`]
    /// units of it: one per instruction run in any frame (std frames too) and per charged
    /// branch ([`Machine::idle_branch`]), and one per slot an allocation makes or a
    /// `copy.bytes` moves, so that instructions that are slow by size reach the check as
    /// soon as the same time spent in small ones would. It only grows during a call, and it
    /// grows with every instruction: a frame reads it to see whether one ran.
    raw: u64,
    /// The work (`raw + mem.work`) at which `deadline` is read next.
    deadline_at: u64,
    /// A wall-clock deadline for the run, checked every [`DEADLINE_EVERY`] units of work
    /// (`raw`): past it the run fails with `deadline`. Std frames are charged a fixed cost,
    /// not their instructions, so the step budget alone does not bound their time; this does.
    pub deadline: Option<std::time::Instant>,
    /// The per-call step cost of each std collection function of the module, by IR name
    /// ([`std_call_cost`]). Empty unless the frontend generated them (`Module::std_colls`): a
    /// function of IR text that only has such a name is metered like any other.
    std_costs: HashMap<&'m str, u64>,
    /// The module's functions by name and by code address ([`code_addr`]), and its globals'
    /// types: a call, a `call_indirect`, a `func.addr` and a `global.addr` do not search the
    /// module.
    fn_ix: HashMap<&'m str, usize>,
    addr_ix: HashMap<u64, usize>,
    global_tys: HashMap<&'m str, &'m Ty>,
    /// The branch targets of each function that ran ([`Machine::targets`]): a branch does not
    /// search the function's blocks. By the function's index in the module, and by address
    /// for a function that is not the module's (the loan tracker's marked copies).
    targets: Vec<Option<Targets>>,
    targets_other: HashMap<usize, Targets>,
    /// The most slots the run's memory objects may hold at once; an allocation past it ends
    /// the run with `memory limit`. `None`: [`MEM_SLOTS`]. A freed heap object's slots are
    /// given back, and so are a call's stack objects when it returns (#211), unless the debug
    /// checks are on, which keep them (ADR-0042 decision 6).
    pub mem_limit: Option<u64>,
    /// The value `@rand_seed` gives (the `Map` hash seed). Tests vary it to show that a
    /// program's output does not depend on it (domains/web/VALUES.md W7).
    pub map_seed: u64,
    /// How many times `@rand_seed` was called: a `Map` reads its seed at its first index
    /// allocation, never at `Map::new()` (RFC-0012 §4.7.1).
    pub seed_reads: u64,
}

/// The most IR frames active at once when the run sets no `depth_limit` (spec/ir-v0.md
/// section 7, "Stack"). A call that would go deeper traps with `stack overflow`, the kind
/// native code reports when it runs out of stack, instead of overflowing the host's stack.
/// The interpreter recurses on the host stack once per IR call (about 1 KiB a frame, 4 KiB
/// unoptimized), so a run that can reach the limit needs [`STACK_BYTES`] of host stack: see
/// [`with_stack`].
pub const CALL_DEPTH_LIMIT: u64 = 1 << 16;

/// Copies cost one step per this many words (slots) moved, in user and std frames alike
/// (ADR-0020): a compiled `memcpy` moves about a cache line per cycle-sized step.
pub const WORDS_PER_STEP: u64 = 8;

/// A metered run checks its `deadline` every this many units of work: instructions (in every
/// frame), charged branches, and slots allocated or copied.
pub const DEADLINE_EVERY: u64 = 1 << 20;

/// An allocation or a free inside a std function: about what a compiled allocator call costs.
pub const STD_HEAP_OP_COST: u64 = 20;

/// The step cost of one call of a std collection function (ADR-0020), or `None` if `name` is
/// not one: `@Vec<T>.m`, `@FixedVec<T, N>.m`, `@FixedString<N>.m`, `@Map<K, V>.m`, and the drop
/// glue `@drop.Vec<T>` / `@drop.Map<K, V>` (and the fixed ones).
///
/// How a metered run counts steps:
/// - In the program's own functions (and in every function that is not one of these: the text
///   library `@text.*`, `FixedMap`, `Ring`, `Option`/`Result` helpers), **each IR instruction is
///   one step**. Copies (`copy.bytes`, how a struct is moved) cost one more step per
///   [`WORDS_PER_STEP`] words.
/// - A std collection function's own instructions are **not** counted. Each call of it, from
///   anywhere (a std function calling another pays for that one too), costs the fixed amount
///   below; inside it, every stored word costs 1/[`WORDS_PER_STEP`] of a step (so the element
///   shift of `insert`/`remove` and the copy of a growing buffer cost by size), and every
///   allocation or free [`STD_HEAP_OP_COST`].
/// - A terminator is not a step, except in a cycle of blocks that runs no instruction
///   (`^l: br ^l`, the source `loop { }`), which would otherwise never spend a budget: a
///   frame's branches in a row without an instruction, past the number of blocks of its
///   function, are one step each (ADR-0042, `Machine::idle_branch`). A run that never
///   repeats a block without running an instruction is not charged for any branch. A kernel
///   invocation that runs no instruction is one step of its launch.
///
/// The costs model what compiled code does in each call, in simple operations (an add, a
/// compare, a load, a store), not what the interpreter does: the interpreter runs these
/// functions' IR instruction by instruction (e.g. about 300 instructions for a `Map::get` of a
/// `u32` key, 7.5 per element shifted by `Vec::insert`), which an optimizing backend folds into
/// a few machine operations. Derivation, per function (nested std calls are charged on their
/// own):
///
/// | Function | Steps | What compiled code does |
/// |---|---|---|
/// | `len`, `capacity`, `is_empty`, `byte_len`, `as_slice`, `as_mut_slice`, `as_str` | 1 | a field load |
/// | `get`, `set`, `get_mut` | 2 | a bounds check and a load or store |
/// | `new` | 2 | three field stores |
/// | `push`, `try_push`, `pop` | 3 | a capacity check, a store, the length update (a `Vec`'s `push` and `try_push` also call `grow`, 4 more, and store two words: 7.25 in all; `pop` and a `FixedVec`'s `push` do not) |
/// | `insert`, `remove`, `swap`, `swap_remove` | 4 | bounds, the move of the element (the shift is charged by size; a `Vec`'s `insert` also calls `grow`, 4 more) |
/// | `truncate`, `clear` | 2 | the length update (destructors are calls of their own) |
/// | `grow`, `reserve`, `try_reserve`, `reserve_total`, `with_capacity`, `try_with_capacity` | 4 | a capacity check (the allocation and the copy are charged apart) |
/// | `push_str` | 4 | a capacity check (the bytes are charged by size) |
/// | drop glue | 4 | the loop set-up (the free and the elements' destructors are charged apart) |
/// | `Map` `hash` | 90 | SipHash-1-3 of one 64-bit word: 5 rounds of 14 ALU operations (the message block, the length block and 3 finalization rounds: 70), plus about 20 for the key set-up, the XORs that mix in the block and the length, and the final XORs |
/// | `Map` `find` | 8 | the mask, one probe: load the slot, compare, load the entry's key, compare |
/// | `Map` `place`, `get`, `contains_key`, `insert`, `try_insert`, `remove`, `rebuild` | 6 | the result's tag and moves (the hash, the probe and the rebuild of the index are calls of their own, charged per entry) |
/// | any other method | 4 | |
///
/// The table is the fixed part. What a call is charged in all is its entry, plus the stores
/// inside it (1/[`WORDS_PER_STEP`] each), plus the nested std calls (each pays its own entry):
/// - `Vec::push`: 3 + `grow` 4 + 2/8 (the element, the length) = **7.25**. A `v.push(x)`
///   statement measured 10.25 steps with the caller's instructions.
/// - `Vec::insert(i, x)` into `len` elements: 4 + `grow` 4 + (`len` - `i`)/4 = **8 + shifted/4**.
///   Each element shifted stores its `w` words and the loop counter that the generated
///   `range` keeps in a stack slot (a std frame charges a `store` 1/8 step whatever it holds):
///   (`w` + 1)/8, so 1/4 for a `Vec<u32>`. 200 inserts at index 0 into 100,000 elements cost 25,045 each. A
///   `FixedVec`'s `insert` has no `grow`: 4 + shifted/4.
/// - `Vec::remove(i)` (no `grow`): 4 + shifted * (`w` + 1)/8 (the same stores per element as `insert`),
///   plus the 1/8-step stores of the element moved out. `swap_remove` and `swap` are 4 plus a
///   few such stores.
/// - `Map::insert` of a new key calls `hash` twice, once in `find` and once in `place`:
///   6 + (8 + 90) + (6 + 90) + `reserve_total` 4 = about 204 without growth, and about 310 to
///   375 amortised (it depends on where the number of inserts falls between growths), because each growth rehashes every entry (`rebuild`, `place` per entry).
///   Compiled code would hash once. Replacing an existing key's value skips `place`: about 105.
/// - `Map::get` of a `u32` key costs 6 + 8 + 90 = 104 steps (the interpreter: about 300
///   instructions). `Map::remove` probes inline, then hashes each key its backward shift
///   looks at and the entry that moves into the hole (#212): on average about 180 to 240 steps
///   with a `u32` key (measured, with the caller's instructions), depending on the table's
///   load (it hashes each key of the cluster after the hole), so it does not grow with the
///   map's size but a single remove can cost more (368 measured, over a long cluster).
pub fn std_call_cost(name: &str) -> Option<u64> {
    let (ty, m) = match name.strip_prefix("@drop.") {
        Some(t) => (t, "drop"),
        None => {
            let r = name.strip_prefix('@')?;
            let gt = r.rfind('>')?;
            (&r[..=gt], r[gt + 1..].strip_prefix('.')?)
        }
    };
    let map = match ty.split('<').next()? {
        "Vec" | "FixedVec" | "FixedString" => false,
        "Map" => true,
        _ => return None,
    };
    Some(match (map, m) {
        (true, "hash") => 90,
        (true, "find") => 8,
        (
            true,
            "place" | "get" | "contains_key" | "insert" | "try_insert" | "remove" | "rebuild",
        ) => 6,
        (
            _,
            "len" | "capacity" | "is_empty" | "byte_len" | "as_slice" | "as_mut_slice" | "as_str",
        ) => 1,
        (false, "get" | "set" | "get_mut") | (_, "new" | "truncate" | "clear") => 2,
        (false, "push" | "try_push" | "pop") => 3,
        _ => 4,
    })
}

/// Host stack, in bytes, that holds [`CALL_DEPTH_LIMIT`] interpreter frames with room to spare.
/// It is address space the thread's pages fill only as the stack grows, as long as the host
/// lets a process reserve memory it has not committed (Linux overcommit modes 0 and 1). Under
/// strict overcommit (mode 2) or a low `RLIMIT_AS`, [`with_stack`] falls back to less.
pub const STACK_BYTES: usize = 512 << 20;

/// The smallest stack [`with_stack`] asks for before it runs `f` on the calling thread.
const MIN_STACK_BYTES: usize = 8 << 20;

/// Runs `f` on a thread with [`STACK_BYTES`] of stack, so a run that recurses up to
/// [`CALL_DEPTH_LIMIT`] ends in the `stack overflow` trap instead of aborting the host. A
/// panic in `f` is passed on.
///
/// When the host refuses a thread that large (strict overcommit, `RLIMIT_AS`), it retries
/// with half the size down to 8 MiB, then runs `f` on the calling thread. The depth limit
/// still applies, but a run that recurses deep enough may then overflow the host stack and
/// abort before it reaches the limit (spec/ir-v0.md section 7, "Stack").
pub fn with_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    let sizes = std::iter::successors(Some(STACK_BYTES), |&n| Some(n / 2))
        .take_while(|&n| n >= MIN_STACK_BYTES);
    with_stack_sizes(sizes, f)
}

/// [`with_stack`] trying each of `sizes` in turn.
fn with_stack_sizes<T: Send>(
    sizes: impl IntoIterator<Item = usize>,
    f: impl FnOnce() -> T + Send,
) -> T {
    // A failed spawn drops its closure: keep `f` outside it so the next try still has it.
    let f = std::sync::Mutex::new(Some(f));
    let take = || f.lock().unwrap().take().expect("`f` runs once");
    for n in sizes {
        let r = std::thread::scope(|s| {
            std::thread::Builder::new()
                .stack_size(n)
                .spawn_scoped(s, || take()())
                .map(|h| h.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
        });
        if let Ok(v) = r {
            return v;
        }
    }
    take()()
}

/// The largest heap object the interpreter makes, in slots (one slot per scalar). A slot is a
/// host value of tens of bytes, so the interpreter's limits sit far below a real allocator's:
/// a large `try_*` request then gives `false` (RFC-0007 F3) instead of exhausting the host's
/// memory, and the plain form traps as an allocator out of memory would.
pub const HEAP_OBJ_SLOTS: u64 = 1 << 22;
/// The most heap slots live at once when the run sets no `heap_limit`.
pub const HEAP_LIVE_SLOTS: u64 = 1 << 24;
/// The most slots a run's memory objects hold at once when it sets no `mem_limit`
/// ([`Machine::mem_limit`]). A slot is 40 bytes of the host's memory (an object's record
/// about 56, counted as [`OBJ_RECORD_SLOTS`]): at most 1.9 GB at the limit.
pub const MEM_SLOTS: u64 = 1 << 25;
/// The runtime error of an access through a pointer to a stack object whose call returned
/// (spec/ir-v0.md section 7): the object's storage was given back when the call returned.
pub const USE_AFTER_RETURN: &str = "use after return (a stack object of a call that returned)";

/// What the record of one memory object counts toward `mem_limit`, in slots, live or freed:
/// a freed heap object gives its slots back but keeps its record (a tombstone, so that a
/// later access is `use after free`), and a loop of `heap.alloc` and `heap.free` would
/// otherwise grow the host's memory by its records without limit (ADR-0042 decision 6).
pub const OBJ_RECORD_SLOTS: u64 = 1;
/// The most invocations of one workgroup of a launch (`size[0] * size[1]`): they are all
/// alive at once, between barriers. Vulkan's `maxComputeWorkGroupInvocations` is far lower.
pub const WORKGROUP_INVOCATIONS: u64 = 1 << 16;

/// An allocation failure traps (RFC-0007 F3).
fn alloc_failed(line: usize, inst: &str) -> Fault {
    Fault::Err(Diag::new(
        "trap",
        line,
        format!("{inst}: allocation failed"),
    ))
}

fn rt(line: usize, msg: impl Into<String>) -> Fault {
    Fault::Err(Diag::new("runtime", line, msg))
}

fn mask(v: u64, bits: u8) -> u64 {
    if bits >= 64 {
        v
    } else {
        v & ((1u64 << bits) - 1)
    }
}

fn to_i128(v: u64, signed: bool, bits: u8) -> i128 {
    if signed && bits < 64 && (v >> (bits - 1)) & 1 == 1 {
        (v as i128) - (1i128 << bits)
    } else if signed && bits == 64 {
        v as i64 as i128
    } else {
        v as i128
    }
}

/// Whether an integral float fits the integer type (checked in f64 against exact bounds).
fn in_range_f(t: f64, signed: bool, bits: u8) -> bool {
    let (lo, hi) = if signed {
        (-(2f64.powi(bits as i32 - 1)), 2f64.powi(bits as i32 - 1))
    } else {
        (0.0, 2f64.powi(bits as i32))
    };
    t >= lo && t < hi
}

fn in_range(r: i128, signed: bool, bits: u8) -> bool {
    if signed {
        r >= -(1i128 << (bits - 1)) && r < (1i128 << (bits - 1))
    } else {
        r >= 0 && r < (1i128 << bits)
    }
}

/// Round to the given float width. Computing in f64 and rounding once is exact IEEE for f32
/// `+ - * /` (f64 has more than 2*24+2 significand bits, so double rounding cannot occur).
fn round_to(v: f64, bits: u8) -> f64 {
    if bits == 32 { v as f32 as f64 } else { v }
}

/// Integer to float with one rounding (going through f64 first would round twice for f32).
fn int_to_float(i: i128, bits: u8) -> f64 {
    match (bits, i < 0) {
        (32, true) => (i as i64) as f32 as f64,
        (32, false) => (i as u64) as f32 as f64,
        (_, true) => (i as i64) as f64,
        (_, false) => (i as u64) as f64,
    }
}

fn lit_val(t: &Ty, l: Lit, line: usize) -> Result<Val, Fault> {
    match (t, l) {
        (Ty::Int { signed, bits }, Lit::Int(i)) => {
            if !in_range(i, *signed, *bits) {
                return Err(rt(line, format!("literal {i} does not fit {t:?}")));
            }
            Ok(Val::Int {
                v: mask(i as u64, *bits),
                signed: *signed,
                bits: *bits,
            })
        }
        (Ty::Bool, Lit::Bool(b)) => Ok(Val::Bool(b)),
        (Ty::Float { bits }, Lit::Float(d, f)) => Ok(Val::Float {
            v: if *bits == 32 { f as f64 } else { d },
            bits: *bits,
        }),
        (Ty::Float { bits }, Lit::Int(i)) => Ok(Val::Float {
            v: int_to_float(i, *bits),
            bits: *bits,
        }),
        _ => Err(rt(line, format!("literal {l:?} does not match type {t:?}"))),
    }
}

impl<'m, H: Host> Machine<'m, H> {
    pub fn new(module: &'m Module, host: H) -> Result<Self, Diag> {
        // One name index for the checks and the pass below (issue #218).
        module.with_index(|| Self::new_indexed(module, host))
    }

    fn new_indexed(module: &'m Module, host: H) -> Result<Self, Diag> {
        crate::check::verify(module).map_err(|mut e| e.remove(0))?;
        // `ir::prune` runs after checking and before every consumer. The interpreter keeps
        // the module it was given and runs only what the pass keeps; unreached globals are
        // never allocated.
        let kept = prune::reach(module, host.ir_roots());
        prune::closed_in(module, &kept)?;
        prune::require_in(&kept, "the interpreter host", host.ir_roots())?;
        let mut m = Machine {
            module,
            structs: module.structs(),
            kept: kept.fns,
            indirect: crate::check::call_indirect_types(module),
            taken: module
                .address_taken()
                .into_iter()
                .map(|f| f.name.as_str())
                .collect(),
            host,
            stats: Stats::default(),
            mem: Memory::default(),
            loan_fns: None,
            loan_skipped: Vec::new(),
            globals: HashMap::new(),
            depth: 0,
            gpu: None,
            atomic_scopes: HashMap::new(),
            irq_depth: 0,
            critical: 0,
            heap_limit: None,
            heap_live: 0,
            depth_limit: None,
            step_limit: None,
            tys: TyCache::default(),
            steps: 0,
            moved: 0,
            raw: 0,
            deadline_at: DEADLINE_EVERY,
            deadline: None,
            std_costs: module
                .fns
                .iter()
                .filter(|_| module.std_colls)
                .filter_map(|f| std_call_cost(&f.name).map(|c| (f.name.as_str(), c)))
                .collect(),
            // The first function or global of a name, as `Module::func` finds it.
            fn_ix: module
                .fns
                .iter()
                .enumerate()
                .rev()
                .map(|(k, f)| (f.name.as_str(), k))
                .collect(),
            addr_ix: (0..module.fns.len())
                .rev()
                .map(|k| (code_addr(k), k))
                .collect(),
            global_tys: module
                .globals
                .iter()
                .rev()
                .map(|g| (g.name.as_str(), &g.ty))
                .collect(),
            targets: vec![None; module.fns.len()],
            targets_other: HashMap::new(),
            mem_limit: None,
            map_seed: MAP_SEED,
            seed_reads: 0,
        };
        for g in module
            .globals
            .iter()
            .filter(|g| kept.globals.contains(g.name.as_str()))
        {
            // Globals are memory objects of the run like any other: under `mem_limit` (the
            // default here; a caller sets its own after `new`), so a huge one is the clean
            // `memory limit` error, not an allocation that aborts the process (ADR-0042).
            let k = match (&g.bytes, &g.elems) {
                (Some(bs), _) => bs.len() as u64,
                (_, Some(es)) => es.len() as u64,
                _ => slots(&g.ty),
            };
            if let Err(f) = m.mem_room(k, 0) {
                return Err(match f {
                    Fault::Err(d) => d,
                    Fault::Halt => unreachable!("mem_room only fails"),
                });
            }
            if let Some(bs) = &g.bytes {
                let idx = m.mem.alloc(bs.len() as u64, None);
                let o = &mut m.mem.objs[idx];
                o.ty = Some(ObjTy::Array(
                    Arc::new(Ty::Int {
                        signed: false,
                        bits: 8,
                    }),
                    bs.len() as u64,
                ));
                for (slot, b) in o.slots.iter_mut().zip(bs) {
                    *slot = Some(Val::Int {
                        v: *b as u64,
                        signed: false,
                        bits: 8,
                    });
                }
                o.readonly = true;
                m.globals.insert(g.name.clone(), idx);
                continue;
            }
            if let Some(es) = &g.elems {
                // A typed `rodata` array (RFC-0012 `const` tables): one slot per scalar leaf.
                let t = g.leaf_ty();
                let mut vals = Vec::new();
                for l in es {
                    vals.push(match lit_val(t, *l, 0) {
                        Ok(v) => v,
                        Err(Fault::Err(d)) => return Err(d),
                        Err(Fault::Halt) => unreachable!(),
                    });
                }
                let idx = m.mem.alloc(vals.len() as u64, None);
                let o = &mut m.mem.objs[idx];
                if slots(&g.ty) == o.slots.len() as u64 {
                    o.ty = Some(ObjTy::One(Arc::new(g.ty.clone())));
                }
                for (slot, v) in o.slots.iter_mut().zip(vals) {
                    *slot = Some(v);
                }
                o.readonly = true;
                m.globals.insert(g.name.clone(), idx);
                continue;
            }
            // An array global starts with every element set to the literal.
            let mut elem = &g.ty;
            while let Ty::Array(e, _) = elem {
                elem = e;
            }
            // A struct element sets every scalar field to the literal; `0` also makes a `bool`
            // field false (the frontend's task pools, RFC-0003).
            let mut leaves = Vec::new();
            leaf_tys(elem, &mut leaves);
            let mut vals = Vec::new();
            for t in leaves {
                // A `()` field (a unit payload in a task's state) holds nothing to initialize.
                if *t == Ty::Unit {
                    vals.push(Some(Val::Unit));
                    continue;
                }
                // A pointer field starts unset (RFC-0012 §5): a `Vec` or `Map` global's buffer
                // pointer is never read while its capacity is 0.
                if matches!(t, Ty::Ptr { .. }) {
                    vals.push(None);
                    continue;
                }
                let lit = match (t, g.init) {
                    (Ty::Bool, Lit::Int(0)) if matches!(elem, Ty::Struct(..)) => Lit::Bool(false),
                    (_, l) => l,
                };
                vals.push(match lit_val(t, lit, 0) {
                    Ok(v) => Some(v),
                    Err(Fault::Err(d)) => return Err(d),
                    Err(Fault::Halt) => unreachable!(),
                });
            }
            let idx = m.mem.alloc_ty(Arc::new(g.ty.clone()));
            for (k, s) in m.mem.objs[idx].slots.iter_mut().enumerate() {
                *s = vals[k % vals.len()].clone();
            }
            m.globals.insert(g.name.clone(), idx);
        }
        // Test use only (module docs of `interp::dbg`): the whole test suite can be run under
        // the loan tracker to show it raises no false fault. Only a build with the
        // `test-loan-tracker` feature, which nothing enables by default, reads the variable:
        // a shipped binary does not look at it.
        #[cfg(feature = "test-loan-tracker")]
        if std::env::var_os("ONURI_TEST_LOAN_TRACKER").is_some() {
            m.enable_debug_checks(DebugChecks::default());
            m.mem.dbg.as_mut().unwrap().loans = true;
        }
        Ok(m)
    }

    /// Run the function marked `entry`.
    pub fn run_entry(&mut self) -> Result<Outcome, Diag> {
        let f = self
            .module
            .fns
            .iter()
            .find(|f| f.attrs.entry)
            .ok_or_else(|| Diag::new("runtime", 0, "no `entry` function"))?;
        match self.call(&f.name, Vec::new(), f.line) {
            Ok(v) => Ok(Outcome::Returned(v)),
            Err(Fault::Halt) => Ok(Outcome::Halted),
            Err(Fault::Err(d)) => Err(d),
        }
    }

    /// Call the function exported as `sym` (`#[export("sym")]`, RFC-0008 9.1), as a platform
    /// calls a module export: the Web test host drives a program only through its exports
    /// (domains/web/VALUES.md). The arguments must have the parameter types exactly. Memory and
    /// globals persist from one call to the next, as a Wasm instance's do.
    pub fn call_export(&mut self, sym: &str, args: Vec<Val>) -> Result<Outcome, Diag> {
        let f = self
            .module
            .fns
            .iter()
            .find(|f| f.attrs.export.as_deref() == Some(sym))
            .ok_or_else(|| Diag::new("runtime", 0, format!("no export `{sym}`")))?;
        if args.len() != f.params.len() {
            return Err(Diag::new(
                "runtime",
                f.line,
                format!(
                    "export `{sym}` takes {} argument(s), got {}",
                    f.params.len(),
                    args.len()
                ),
            ));
        }
        for ((p, t), a) in f.params.iter().zip(&args) {
            // A value outside its type's range is one no Wasm caller can pass (the glue
            // checks it, RFC-0011 section 4.6); `signed` integers are stored masked.
            let ok = match (t, a) {
                (
                    Ty::Int { signed, bits },
                    Val::Int {
                        v,
                        signed: s,
                        bits: b,
                    },
                ) => signed == s && bits == b && mask(*v, *bits) == *v,
                (Ty::Bool, Val::Bool(_)) => true,
                (Ty::Float { bits }, Val::Float { bits: b, .. }) => bits == b,
                _ => false,
            };
            if !ok {
                return Err(Diag::new(
                    "runtime",
                    f.line,
                    format!(
                        "export `{sym}`: parameter `{}` is {t:?}, got {a:?}",
                        p.trim_start_matches("%arg.")
                    ),
                ));
            }
        }
        self.reset_meter();
        match self.call(&f.name, args, f.line) {
            Ok(v) => Ok(Outcome::Returned(v)),
            Err(Fault::Halt) => Ok(Outcome::Halted),
            Err(Fault::Err(d)) => {
                // A trap unwinds every frame: a `critical` section it left open is closed, as
                // the next export call starts from a fresh stack.
                self.critical = 0;
                Err(d)
            }
        }
    }

    /// The function at code address `addr` that foreign code may call: an export, or a
    /// function whose address the program takes (`func.addr`), as a C caller that was handed
    /// a code address (a thread's start routine) reaches it. Only exact [`code_addr`] values.
    pub fn fn_at(&self, addr: u64) -> Option<&'m Func> {
        let module = self.module;
        let f = &module.fns[*self.addr_ix.get(&addr)?];
        (f.attrs.export.is_some() || self.taken.contains(f.name.as_str())).then_some(f)
    }

    /// Calls the function at code address `addr` ([`Machine::fn_at`]) as foreign code would,
    /// with arguments of its parameter types; otherwise as [`Machine::call_export`].
    pub fn call_at(&mut self, addr: u64, args: Vec<Val>) -> Result<Outcome, Diag> {
        let f = self.fn_at(addr).ok_or_else(|| {
            Diag::new(
                "runtime",
                0,
                format!("{addr:#x} is not the address of a function foreign code may call"),
            )
        })?;
        if args.len() != f.params.len() {
            return Err(Diag::new(
                "runtime",
                f.line,
                format!(
                    "`{}` takes {} argument(s), got {}",
                    f.name,
                    f.params.len(),
                    args.len()
                ),
            ));
        }
        self.reset_meter();
        match self.call(&f.name, args, f.line) {
            Ok(v) => Ok(Outcome::Returned(v)),
            Err(Fault::Halt) => Ok(Outcome::Halted),
            Err(Fault::Err(d)) => {
                self.critical = 0;
                Err(d)
            }
        }
    }

    /// Steps taken so far, counted while a `step_limit` or a `deadline` is set (the
    /// benchmark's time limits are calibrated with it, ADR-0020; see [`std_call_cost`]).
    /// A run that ended on its budget has counted the instruction that passed it: `limit + 1`
    /// for an instruction of one step, and up to `limit + 2^19` for one that is charged by
    /// size (a `copy.bytes` of a whole heap object, 2^22 slots at 8 slots a step). The count
    /// is what was charged, not clamped to the limit.
    pub fn steps(&self) -> u64 {
        self.steps
    }

    /// IR instructions run so far in every frame, std collection functions included, counted
    /// while a `step_limit` or a `deadline` is set. Unlike [`Machine::steps`] it shows work
    /// inside a std function (a `Map`'s probe sequence); tests read it (ADR-0045's seed test).
    pub fn instructions(&self) -> u64 {
        self.raw
    }

    /// A new call from outside (`call_export`, `call_at`): its budget starts at zero.
    fn reset_meter(&mut self) {
        (self.steps, self.moved, self.raw) = (0, 0, 0);
        self.deadline_at = self.mem.work + DEADLINE_EVERY;
    }

    /// Slots held by the run's memory objects ([`Machine::mem_limit`]).
    pub fn mem_slots(&self) -> u64 {
        self.mem.retained
    }

    /// Room for an object of `k` slots (and its record), or the `memory limit` error that
    /// ends the run.
    fn mem_room(&self, k: u64, line: usize) -> Result<(), Fault> {
        let limit = self.mem_limit.unwrap_or(MEM_SLOTS);
        if self
            .mem
            .retained
            .saturating_add(k)
            .saturating_add(self.mem.record_slots())
            > limit
        {
            return Err(rt(
                line,
                format!(
                    "memory limit: an object of {k} slot(s) would bring the run's memory past {limit} slots ({} are held)",
                    self.mem.retained
                ),
            ));
        }
        Ok(())
    }

    /// The branch targets of `f`, resolved when `f` first runs.
    fn targets(&mut self, f: &'m Func) -> Targets {
        let build = || -> Targets {
            // The first block of a label, as a search would find it.
            let index: HashMap<&str, usize> = f
                .blocks
                .iter()
                .enumerate()
                .rev()
                .map(|(k, b)| (b.label.as_str(), k))
                .collect();
            let at = |l: &String| index.get(l.as_str()).copied().unwrap_or(usize::MAX);
            f.blocks
                .iter()
                .map(|b| match &b.term {
                    Term::Br(l, _) => [at(l)].into(),
                    Term::CondBr(_, t, e) => [at(&t.0), at(&e.0)].into(),
                    Term::Switch(_, d, cases) => std::iter::once(at(&d.0))
                        .chain(cases.iter().map(|c| at(&c.1.0)))
                        .collect(),
                    Term::Ret(_) | Term::Trap(_) => [].into(),
                })
                .collect()
        };
        // Its index, when `f` is one of the module's functions.
        let fns = self.module.fns.as_ptr_range();
        let p = f as *const Func;
        if fns.contains(&p) {
            let k = (p as usize - fns.start as usize) / std::mem::size_of::<Func>();
            self.targets[k].get_or_insert_with(build).clone()
        } else {
            self.targets_other
                .entry(p as usize)
                .or_insert_with(build)
                .clone()
        }
    }

    /// The module being run.
    pub fn module(&self) -> &'m Module {
        self.module
    }

    /// The export symbol whose `func.addr` is `addr`, as a foreign caller that was handed a
    /// code address (a NativeActivity callback table) finds the function it calls.
    pub fn export_at(&self, addr: u64) -> Option<&'m str> {
        let module = self.module;
        module.fns[*self.addr_ix.get(&addr)?]
            .attrs
            .export
            .as_deref()
    }

    /// Heap slots allocated and not yet freed.
    pub fn heap_live_slots(&self) -> u64 {
        self.heap_live
    }

    /// `heap_held_by_globals` (RFC-0012 §4.7.1): the live heap slots a `global` still reaches,
    /// through the buffers of the `Vec`s and `Map`s it holds (nested ones included). A global
    /// is never dropped, so these are kept on purpose, not leaked: a leak check compares
    /// `heap_live_slots() - heap_held_by_globals()` with zero (W6).
    pub fn heap_held_by_globals(&self) -> u64 {
        let mut seen: HashSet<usize> = HashSet::new();
        let mut work: Vec<usize> = self.globals.values().copied().collect();
        let mut held = 0;
        while let Some(o) = work.pop() {
            for v in self.mem.objs[o].slots.iter().flatten() {
                if let Val::Ptr {
                    loc: Loc::Obj { obj, epoch, .. },
                    ..
                } = v
                {
                    let t = &self.mem.objs[*obj];
                    if t.epoch == *epoch && t.heap && !t.freed && seen.insert(*obj) {
                        held += t.slots.len() as u64;
                        work.push(*obj);
                    }
                }
            }
        }
        held
    }

    // `call`, `exec`, `run_frame` and `call_inst` are on the host stack once per IR call:
    // their error paths live in separate functions to keep these frames small, so that
    // `CALL_DEPTH_LIMIT` frames fit `STACK_BYTES` even unoptimized.
    fn call(&mut self, name: &str, args: Vec<Val>, line: usize) -> Result<Val, Fault> {
        let f = self.callee(name, args.len(), line)?;
        // A call's time grows with its arguments: work for the pace of the deadline check.
        self.mem.work += args.len() as u64;
        self.depth += 1;
        self.stats.max_call_depth = self.stats.max_call_depth.max(self.depth);
        let r = self.exec(f, args);
        self.depth -= 1;
        r
    }

    /// The function a call to `name` with `n` arguments at `line` runs, or why it cannot run;
    /// past the call-depth limit, the `stack overflow` trap.
    fn callee(&self, name: &str, n: usize, line: usize) -> Result<&'m Func, Fault> {
        let module = self.module;
        let f = self
            .fn_ix
            .get(name)
            .map(|&k| &module.fns[k])
            .ok_or_else(|| rt(line, format!("unknown function `{name}`")))?;
        if !self.kept.contains(name) {
            return Err(rt(
                line,
                format!("internal: `{name}` was removed by ir::prune (a root is missing)"),
            ));
        }
        if n != f.params.len() {
            return Err(rt(
                line,
                format!("`{name}` takes {} argument(s), got {n}", f.params.len()),
            ));
        }
        if self.depth >= self.depth_limit.unwrap_or(CALL_DEPTH_LIMIT) {
            return Err(Fault::Err(Diag::new("trap", line, "stack overflow")));
        }
        Ok(f)
    }

    fn exec(&mut self, f: &'m Func, args: Vec<Val>) -> Result<Val, Fault> {
        if self.mem.dbg.is_some() {
            return self.exec_dbg(f, args);
        }
        let mark = self.mem.stack.len();
        let mut fr = Frame::new(f, args);
        let r = self.run_frame(f, &mut fr, false);
        // The call's stack objects are given back, also when it traps (#211).
        self.mem.release(mark);
        match r? {
            Stop::Returned(v) => Ok(v),
            Stop::Barrier => unreachable!("barriers are rejected outside kernel frames"),
        }
    }

    /// [`exec`](Self::exec) with the debug checks on.
    #[inline(never)]
    fn exec_dbg(&mut self, f: &'m Func, args: Vec<Val>) -> Result<Val, Fault> {
        let first = args.first().cloned();
        const COLLS: [&str; 5] = [
            "@Vec<",
            "@FixedVec<",
            "@FixedString<",
            "@Map<",
            "@FixedMap<",
        ];
        let recv = COLLS
            .iter()
            .any(|c| f.name.starts_with(c))
            .then(|| args.first().cloned())
            .flatten();
        let loans = self.mem.dbg.as_ref().is_some_and(|d| d.loans);
        // Issue #201, in both modes: a receiver's length slot is watched for a lower length,
        // and each resource value is dropped once.
        // A collection's drop glue is watched like a method: it has no reason to store a lower
        // length into the value it drops, and the elements it drops after such a store are gone.
        let glue_of = f
            .name
            .strip_prefix("@drop.")
            .is_some_and(|n| COLLS.iter().any(|c| n.starts_with(&c[1..])))
            .then(|| args.first().cloned())
            .flatten();
        let watched = recv.is_some() || glue_of.is_some();
        let len_slot = recv.as_ref().or(glue_of.as_ref()).and_then(|p| {
            let (o, i) = self.mem.dbg_len_slot(p)?;
            Some((p.clone(), o, i, dbg::moves_out(&f.name)))
        });
        if watched && let Some(d) = self.mem.dbg.as_mut() {
            d.recv_len.push(len_slot);
        }
        // Test use only: which generated functions user destructors run under.
        let framed = self.dbg_gen_frame(f, &first);
        let dropping = match self.dbg_drop_enter(f, &args) {
            Ok(k) => k,
            Err(m) => {
                if watched && let Some(d) = self.mem.dbg.as_mut() {
                    d.recv_len.pop();
                }
                return Err(rt(f.line, m));
            }
        };
        let r = self.exec_dbg_body(f, args, recv.clone(), loans);
        if framed && let Some(g) = self.mem.dbg.as_mut().and_then(|d| d.gen_frames.as_mut()) {
            g.pop();
        }
        if watched && let Some(d) = self.mem.dbg.as_mut() {
            d.recv_len.pop();
        }
        if r.is_ok() {
            if let (Some(k), Some(d)) = (dropping, self.mem.dbg.as_mut()) {
                d.drop_done(k);
            }
            self.dbg_lost_drop(f, &first).map_err(|m| rt(f.line, m))?;
        }
        r
    }

    /// Test use only ([`Machine::record_drop_sites`]): note `f` if it is a generated collection
    /// function (a method, or the drop glue of a collection), and count a `#[drop]` function
    /// entered under generated ones. `true` when `f` was pushed.
    fn dbg_gen_frame(&mut self, f: &Func, first: &Option<Val>) -> bool {
        let globals: HashSet<usize> = self.globals.values().copied().collect();
        let Some(d) = self.mem.dbg.as_mut() else {
            return false;
        };
        let is_dtor = d.is_destructor(&f.name);
        let Some(frames) = d.gen_frames.as_mut() else {
            return false;
        };
        if is_dtor && !frames.is_empty() {
            // `[g1]`, `[g2]`: the globals of the stack, numbered in order of appearance, so
            // the same global twice shows.
            let mut seen: Vec<usize> = Vec::new();
            let key = frames
                .iter()
                .map(|(n, g)| match g {
                    Some(o) => {
                        let k = seen.iter().position(|x| x == o).unwrap_or_else(|| {
                            seen.push(*o);
                            seen.len() - 1
                        });
                        format!("{n}[g{}]", k + 1)
                    }
                    None => n.clone(),
                })
                .collect::<Vec<_>>()
                .join(" > ");
            *d.drop_sites.entry(key).or_default() += 1;
            return false;
        }
        const KINDS: [&str; 6] = [
            "Vec<",
            "FixedVec<",
            "FixedString<",
            "Map<",
            "FixedMap<",
            "Ring<",
        ];
        let n = f.name.trim_start_matches('@');
        let (glue, rest) = match n.strip_prefix("drop.") {
            Some(r) => (true, r),
            None => (false, n),
        };
        let Some(kind) = KINDS.iter().find(|k| rest.starts_with(*k)) else {
            return false;
        };
        let kind = kind.trim_end_matches('<');
        let name = if glue {
            format!("drop.{kind}")
        } else {
            format!("{kind}.{}", rest.rsplit('.').next().unwrap_or(""))
        };
        let global = match first {
            Some(Val::Ptr {
                loc: Loc::Obj { obj, .. },
                ..
            }) if globals.contains(obj) => Some(*obj),
            _ => None,
        };
        // A generated function entered on a global that an outer one is running on: the
        // re-entry itself, whether or not a destructor runs under it.
        if let Some(o) = global
            && let Some((outer, _)) = frames.iter().rev().find(|(_, g)| *g == Some(o))
        {
            *d.drop_sites
                .entry(format!("re-entry on the same global: {outer} > {name}"))
                .or_default() += 1;
        }
        frames.push((name, global));
        true
    }

    /// Debug checks (issue #201): `f` is a `#[drop]` function entered on its first argument.
    fn dbg_drop_enter(&mut self, f: &Func, args: &[Val]) -> Result<Option<(u64, u32)>, String> {
        let Some(d) = self.mem.dbg.as_mut() else {
            return Ok(None);
        };
        if !d.is_destructor(&f.name) {
            return Ok(None);
        }
        let Some(Val::Ptr {
            loc: Loc::Obj { obj, idx, .. },
            pointee,
            ..
        }) = args.first()
        else {
            return Ok(None);
        };
        if slots(pointee) == 0 || *idx >= self.mem.objs[*obj].slots.len() as u64 {
            return Ok(None);
        }
        d.drop_enter(&f.name, *obj, *idx as usize).map(Some)
    }

    /// Debug checks (issue #201): the drop glue `f` of a `Vec` or `FixedVec` returned. Every
    /// element below the length must have had its destructor run; one that has not was added
    /// while the glue ran (its length was read once) and is never dropped.
    fn dbg_lost_drop(&mut self, f: &Func, p: &Option<Val>) -> Result<(), String> {
        if !(f.name.starts_with("@drop.Vec<") || f.name.starts_with("@drop.FixedVec<")) {
            return Ok(());
        }
        let Some(Val::Ptr {
            loc: Loc::Obj { obj, idx, .. },
            pointee,
            ..
        }) = p
        else {
            return Ok(());
        };
        let Ty::Struct(n, fs) = &**pointee else {
            return Ok(());
        };
        let (obj, idx) = (*obj, *idx as usize);
        let int = |m: &Memory, i: usize| match m.objs[obj].slots.get(i) {
            Some(Some(Val::Int { v, .. })) => Some(*v as usize),
            _ => None,
        };
        // (element type, buffer object, first slot, length)
        let (e, b, bi, len) = if n.starts_with("FixedVec<") {
            let Some(Ty::Array(e, cap)) = fs.first() else {
                return Ok(());
            };
            let Some(len) = int(&self.mem, idx + slots(e) as usize * *cap as usize) else {
                return Ok(());
            };
            (e.as_ref(), obj, idx, len.min(*cap as usize))
        } else {
            let (Some(Ty::Ptr { pointee: e, .. }), Some(len), Some(cap)) =
                (fs.first(), int(&self.mem, idx + 1), int(&self.mem, idx + 2))
            else {
                return Ok(());
            };
            let Some(Some(Val::Ptr {
                loc: Loc::Obj {
                    obj: b, idx: bi, ..
                },
                ..
            })) = self.mem.objs[obj].slots.get(idx)
            else {
                return Ok(());
            };
            if cap == 0 {
                return Ok(());
            }
            (e.as_ref(), *b, *bi as usize, len.min(cap))
        };
        let (Ty::Struct(en, _), es) = (e, slots(e) as usize) else {
            return Ok(());
        };
        let Some(d) = self.mem.dbg.as_mut() else {
            return Ok(());
        };
        let Some(dtor) = d.res_types.get(en).cloned() else {
            return Ok(());
        };
        if es == 0 {
            return Ok(());
        }
        for k in 0..len {
            if !d.was_dropped(&dtor, b, bi + k * es) {
                return Err(format!(
                    "debug check: lost drop: `{}` returned and element {k} of {len} was never dropped (it was put there while the elements were being dropped)",
                    f.name.trim_start_matches('@')
                ));
            }
        }
        Ok(())
    }

    fn exec_dbg_body(
        &mut self,
        f: &'m Func,
        mut args: Vec<Val>,
        recv: Option<Val>,
        loans: bool,
    ) -> Result<Val, Fault> {
        if !loans {
            let (uniq, _) = self.mem.dbg_enter(f, &mut args);
            let mut fr = Frame::new(f, args);
            let r = self.run_frame(f, &mut fr, false);
            self.mem.dbg_leave(&uniq);
            if let (Ok(_), Some(p)) = (&r, &recv) {
                self.mem.dbg_coll(p);
            }
            return match r? {
                Stop::Returned(v) => Ok(v),
                Stop::Barrier => unreachable!("barriers are rejected outside kernel frames"),
            };
        }
        // The loan tracker (RFC-0013 §11.4).
        let lf = self.loan_fns.and_then(|l| l.funcs.get(f.name.as_str()));
        // A destructor or drop glue: its value is gone when it returns. If a collection method
        // called it, that method has moved the element out: the slots past the length it
        // stored are dead before the destructor's code runs.
        // A destructor that drop glue calls is not the end of the value: the glue drops the
        // fields after it, and the value is gone when the glue returns.
        // A destructor that a type's own drop glue calls on the same value is not the end of
        // the value: the glue drops the fields after it, and the value is gone when the glue
        // returns. Called on anything else (an element of the collection the glue drops, a
        // field), the value is gone when the destructor returns (issue #201).
        let glue = f.name.starts_with("@drop.");
        let here = match args.first() {
            Some(Val::Ptr {
                loc: Loc::Obj { obj, idx, .. },
                pointee,
                ..
            }) => Some((*obj, *idx, pointee.clone())),
            _ => None,
        };
        let in_glue = self
            .mem
            .dbg
            .as_mut()
            .is_some_and(|d| std::mem::replace(&mut d.in_glue, glue));
        let glue_arg = self
            .mem
            .dbg
            .as_mut()
            .and_then(|d| std::mem::replace(&mut d.glue_arg, here.clone().filter(|_| glue)));
        let destroys = self.mem.dbg.as_ref().is_some_and(|d| d.destroys(&f.name));
        let gone = (destroys && (glue || !in_glue || glue_arg != here))
            .then(|| args.first().cloned())
            .flatten();
        if destroys
            && let Some(c) = self
                .mem
                .dbg
                .as_ref()
                .and_then(|d| d.receivers.last().cloned())
        {
            self.mem.dbg_coll(&c);
        }
        // A whole global as the receiver of a generated method: its loan stays valid when a
        // destructor changes the global by name (module docs of `interp::dbg`).
        if let Some(Val::Ptr {
            loc: Loc::Obj { obj, idx: 0, .. },
            pointee,
            tag,
            ..
        }) = &recv
            && self.globals.values().any(|g| g == obj)
            && slots(pointee) == self.mem.objs[*obj].slots.len() as u64
            && let Some(d) = self.mem.dbg.as_mut()
        {
            d.open(*tag);
        }
        if let (Some(p), Some(d)) = (&recv, self.mem.dbg.as_mut()) {
            d.receivers.push(p.clone());
        }
        let (uniq, entered) = self.mem.dbg_enter(f, &mut args);
        let body = lf.map_or(f, |l| &l.func);
        let mut fr = Frame::new(body, args);
        let r = match entered {
            Ok(()) => self.run_frame_loans(body, lf, &mut fr),
            // A `&mut` argument whose loan is no longer valid: the call does not run.
            Err(m) => Err(rt(f.line, m)),
        };
        self.mem.dbg_leave(&uniq);
        if let Some(d) = self.mem.dbg.as_mut() {
            d.in_glue = in_glue;
            d.glue_arg = glue_arg;
        }
        if let (Some(_), Some(d)) = (&recv, self.mem.dbg.as_mut()) {
            d.receivers.pop();
        }
        if let (Ok(_), Some(p)) = (&r, &recv) {
            self.mem.dbg_coll(p);
        }
        if let (Ok(_), Some(p)) = (&r, &gone) {
            self.mem.dbg_kill(p);
        }
        match r? {
            Stop::Returned(v) => Ok(v),
            Stop::Barrier => unreachable!("barriers are rejected outside kernel frames"),
        }
    }

    /// Turn on the fuzzer's debug checks for the rest of this run (module docs of
    /// `interp::dbg`): stale reads through views, uses after a call's scope ended, and alias
    /// stamps on the reference parameters `cfg` names. They are off by default; a run that
    /// never calls this behaves exactly as before.
    pub fn enable_debug_checks(&mut self, cfg: DebugChecks) {
        // Drop accounting (issue #201): the struct each `#[drop]` function takes.
        let res_types = cfg
            .destructors
            .iter()
            .filter_map(|d| match self.module.func(d)?.params.first()? {
                (_, Ty::Ptr { pointee, .. }) => match pointee.as_ref() {
                    Ty::Struct(n, _) => Some((n.clone(), d.clone())),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        let mut d = dbg::Dbg::new(cfg);
        d.res_types = res_types;
        self.mem.dbg = Some(Box::new(d));
    }

    /// Test use only: with the debug checks on, count every entry of a `#[drop]` function that
    /// happens while a generated collection function is running, by the stack of those
    /// functions ([`Machine::drop_sites`]).
    pub fn record_drop_sites(&mut self) {
        if let Some(d) = self.mem.dbg.as_mut() {
            d.gen_frames = Some(Vec::new());
        }
    }

    /// What [`Machine::record_drop_sites`] counted: `Vec.truncate[g1] > drop.Vec` (the
    /// generated functions running, outermost first; `[g1]`, `[g2]` when the one was called on
    /// memory of the first, second global of the stack) and how often a destructor was entered under it.
    pub fn drop_sites(&self) -> std::collections::BTreeMap<String, u64> {
        self.mem
            .dbg
            .as_ref()
            .map(|d| d.drop_sites.clone())
            .unwrap_or_default()
    }

    /// The functions in which the loan tracker skipped a `borrow.*`, `move` or `storage.dead`
    /// marker because its operand had no value in the frame, once per skipped marker. No
    /// program the frontend compiles has one (every marker's operand is defined before it); a
    /// run that reports any did not track that loan, and `oir-fuzz-borrow` counts the function
    /// as untracked.
    pub fn loan_markers_skipped(&self) -> &[String] {
        &self.loan_skipped
    }

    /// Turn on the loan tracker of RFC-0013 §11.4 as well (module docs of `interp::dbg`), for
    /// the rest of this run: every pointer carries its loan, a write invalidates the loans it
    /// does not go through, and a slot is poisoned after a move-out, a scope end and a
    /// destructor. `funcs` is the marked IR of the program's functions
    /// (`front::borrowck::loan_funcs`); with an empty set the tracker still follows address
    /// computations. Call it after [`Machine::enable_debug_checks`], or it turns those on with
    /// no reference parameters named. Test and fuzz use only: off by default, and a run that
    /// never calls this behaves exactly as before.
    pub fn enable_loan_tracker(&mut self, funcs: &'m LoanFuncs) {
        self.mem
            .dbg
            .get_or_insert_with(|| Box::new(dbg::Dbg::new(DebugChecks::default())))
            .loans = true;
        // The class check of a `call_indirect` finds the instruction's static type by its
        // address (ADR-0022). The marked copy of a function holds the same `call_indirect`s
        // in the same order (erasing the markers gives the module's function), so each one
        // gets the type of the module's.
        for (name, lf) in &funcs.funcs {
            let Some(plain) = self.module.func(name) else {
                continue;
            };
            let indirect = |f: &'m Func| {
                f.blocks
                    .iter()
                    .flat_map(|b| &b.insts)
                    .filter(|i| matches!(i.op, Op::CallIndirect(..)))
                    .map(|i| i as *const Inst as usize)
            };
            for (marked, module) in indirect(&lf.func).zip(indirect(plain)) {
                if let Some(sig) = self.indirect.get(&module).cloned() {
                    self.indirect.insert(marked, sig);
                }
            }
        }
        self.loan_fns = Some(funcs);
    }

    /// [`run_frame`](Self::run_frame) under the loan tracker: `f` is the function's marked IR
    /// when `lf` is given. Markers are not instructions of the program: they are not metered
    /// and take no interrupt.
    #[inline(never)]
    fn run_frame_loans(
        &mut self,
        f: &'m Func,
        lf: Option<&'m LoanFunc>,
        fr: &mut Frame<'m>,
    ) -> Result<Stop, Fault> {
        let metered = self.step_limit.is_some() || self.deadline.is_some();
        let std = metered && self.std_costs.contains_key(f.name.as_str());
        let targets = self.targets(f);
        loop {
            let b = &f.blocks[fr.block];
            while fr.inst < b.insts.len() {
                let inst = &b.insts[fr.inst];
                let act = lf.map_or(&LoanAct::Run, |l| &l.acts[fr.block][fr.inst]);
                fr.inst += 1;
                if !matches!(act, LoanAct::Run | LoanAct::Call(_)) {
                    // A marker is not an instruction: no step, and `raw` does not move, so a
                    // cycle of blocks that hold only markers is still one without
                    // instructions (`idle_branch`). It is work for the deadline's pace.
                    self.mem.work += 1;
                    self.loan_marker(f, inst, act, fr)?;
                    continue;
                }
                if metered {
                    self.meter(inst, std)?;
                }
                if self.before(inst, false)? {
                    return Ok(Stop::Barrier);
                }
                if let LoanAct::Call(ws) = act {
                    self.loan_call_args(inst, ws, &fr.env)?;
                }
                let v = match &inst.op {
                    Op::Call(g, a) => {
                        if metered {
                            self.steps += self.std_costs.get(g.as_str()).copied().unwrap_or(0);
                        }
                        self.call_inst(g, a, &fr.env, inst.line)?
                    }
                    Op::CallIndirect(p, a) => self.call_indirect(inst, p, a, &fr.env)?,
                    _ => self.step(inst, &fr.env)?,
                };
                let v = self.loan_result(f, inst, v, &fr.env);
                if let Some(d) = &inst.dest {
                    fr.env.insert(d.as_str(), v);
                }
            }
            if let Some(stop) = self.terminate(f, fr, &targets, metered)? {
                return Ok(stop);
            }
        }
    }

    /// A marker instruction of RFC-0013 §4.3 under the loan tracker.
    fn loan_marker(
        &mut self,
        f: &'m Func,
        inst: &'m Inst,
        act: &LoanAct,
        fr: &mut Frame<'m>,
    ) -> Result<(), Fault> {
        let Op::Call(_, a) = &inst.op else {
            return Ok(());
        };
        let Some(mut v) = a.first().and_then(|n| fr.env.get(n.as_str())).cloned() else {
            // A marker whose operand has no value does nothing, so its loan, move or scope
            // end is not tracked: say so instead of passing silently
            // ([`Machine::loan_markers_skipped`]).
            if !matches!(act, LoanAct::Skip | LoanAct::Run | LoanAct::Call(_)) {
                self.loan_skipped.push(f.name.clone());
            }
            return Ok(());
        };
        match act {
            LoanAct::Borrow { unique, line } => {
                // The new loan is a child of the operand's: it is ended wherever its parent
                // is, slot by slot, so an access through it is checked against the parent
                // too. The marker itself checks no slot. Its operand is the place the view is
                // formed from, before the range is applied, so it cannot know which slots the
                // new view covers: it checked the one slot the operand points at, and for an
                // empty view that slot belongs to something else (review round 3 of #182:
                // `&mut s[0..0]` where `s` is `&mut p.x[2..2]` points at `p.y`, and a write
                // of `p.y` made the reborrow a fault in a sound program).
                if let (Val::Ptr { tag, .. }, Some(d)) = (&mut v, self.mem.dbg.as_mut()) {
                    let parent = *tag;
                    *tag = d.borrowed(parent, *unique, &f.name, *line);
                    d.bound(*tag, parent, None, false);
                }
                if let Some(d) = &inst.dest {
                    fr.env.insert(d.as_str(), v);
                }
            }
            LoanAct::Move => {
                self.mem
                    .dbg_deep_write(&v, 1, tag_of(&v), dbg::Cause::Move)
                    .map_err(|m| rt(inst.line, m))?;
            }
            LoanAct::Dead => self.mem.dbg_kill(&v),
            LoanAct::Run | LoanAct::Skip | LoanAct::Call(_) => {}
        }
        Ok(())
    }

    /// Loan tracker: the `&mut` and by-value resource arguments `ws` of the call `inst` are
    /// writes of everything under them (RFC-0013 §5.4).
    fn loan_call_args(
        &mut self,
        inst: &Inst,
        ws: &[usize],
        env: &HashMap<&str, Val>,
    ) -> Result<(), Fault> {
        let (Op::Call(_, a) | Op::CallExtern(_, a) | Op::CallIndirect(_, a)) = &inst.op else {
            return Ok(());
        };
        // A view is passed as its pointer and its length: lowering names the length's
        // parameter after the pointer's (`%arg.s`, `%arg.s.len`).
        let callee = match &inst.op {
            Op::Call(g, _) => self.fn_ix.get(g.as_str()).map(|&k| &self.module.fns[k]),
            _ => None,
        };
        for &k in ws {
            let Some(v) = a.get(k).and_then(|n| env.get(n.as_str())) else {
                continue;
            };
            let n = callee
                .and_then(|f| {
                    let (p, l) = (f.params.get(k)?, f.params.get(k + 1)?);
                    (l.0.strip_suffix(".len") == Some(p.0.as_str())).then_some(())?;
                    match env.get(a.get(k + 1)?.as_str())? {
                        Val::Int { v, .. } => Some(*v),
                        _ => None,
                    }
                })
                .unwrap_or(1);
            self.mem
                .dbg_deep_write(v, n, tag_of(v), dbg::Cause::Call)
                .map_err(|m| rt(inst.line, m))?;
        }
        Ok(())
    }

    /// Loan tracker: the loan of an instruction's result. An address computed from a pointer
    /// is a loan derived from that pointer's; so is an owning pointer loaded through one (a
    /// pointer stored with a loan keeps it).
    fn loan_result(&mut self, f: &Func, inst: &Inst, mut v: Val, env: &HashMap<&str, Val>) -> Val {
        if self.mem.dbg.is_none() {
            return v;
        }
        // Issue #201: an `elem.addr` from a pointer to an array stays inside that array, also
        // where the object that holds the array goes on (`FixedVec`'s length after its data).
        // `field.addr` of an array field: the field is the bound. `elem.addr` from a pointer
        // to an array: the array, unless the pointer already lies in a bounded array.
        let array_at = |tys: &mut TyCache, p: Option<&Val>| match p {
            Some(Val::Ptr {
                loc: Loc::Obj { obj, idx, .. },
                pointee,
                ..
            }) if matches!(**pointee, Ty::Array(..)) => {
                let n = tys.shape(pointee).slots;
                Some((*obj, *idx as usize, idx.saturating_add(n) as usize))
            }
            _ => None,
        };
        let array = match &inst.op {
            Op::ElemAddr(p, _) => array_at(&mut self.tys, env.get(p.as_str())),
            Op::FieldAddr(..) => array_at(&mut self.tys, Some(&v)),
            _ => None,
        };
        let field = matches!(inst.op, Op::FieldAddr(..));
        // #251: `elem.addr` to an inner array with an index the source checked (`g.m[i]`) is
        // bounded by that inner array too. Lowering's own walks into a nested array start
        // with an unchecked constant index, and stay bounded by the outer array only.
        let inner = match (&inst.op, &v) {
            (Op::ElemAddr(..), Val::Ptr { pointee, .. }) if matches!(**pointee, Ty::Array(..)) => {
                array_at(&mut self.tys, Some(&v))
            }
            _ => None,
        };
        let Some(d) = self.mem.dbg.as_mut() else {
            return v;
        };
        match (&inst.op, &mut v) {
            (Op::ElemAddr(..) | Op::FieldAddr(..), Val::Ptr { tag, .. }) => {
                let parent = *tag;
                *tag = d.derived(parent);
                d.bound(*tag, parent, array, field);
                if let (Some(own), Op::ElemAddr(_, i)) = (inner, &inst.op)
                    && *tag != parent
                    && d.index_checked(f, i)
                {
                    d.narrow(*tag, own);
                }
            }
            (Op::Load(p), Val::Ptr { tag, .. }) if *tag == 0 => {
                *tag = d.derived(env.get(p.as_str()).map_or(0, tag_of));
            }
            _ => {}
        }
        v
    }

    /// Run a frame until it returns, or (for a kernel frame) until it reaches `gpu.barrier`,
    /// leaving the frame positioned just after the barrier so it can be resumed.
    fn run_frame(&mut self, f: &'m Func, fr: &mut Frame<'m>, kernel: bool) -> Result<Stop, Fault> {
        let metered = self.step_limit.is_some() || self.deadline.is_some();
        // A std collection function's own instructions are not counted: every call of it pays
        // its fixed cost (`std_call_cost`), and copies inside it are charged by size.
        let std = metered && self.std_costs.contains_key(f.name.as_str());
        let targets = self.targets(f);
        loop {
            let b = &f.blocks[fr.block];
            while fr.inst < b.insts.len() {
                let inst = &b.insts[fr.inst];
                fr.inst += 1;
                if metered {
                    self.meter(inst, std)?;
                }
                if self.before(inst, kernel)? {
                    return Ok(Stop::Barrier);
                }
                // A call skips `step`: unoptimized, its frame is tens of KiB, and every IR
                // call would put one on the host stack (see `CALL_DEPTH_LIMIT`).
                let v = match &inst.op {
                    Op::Call(g, a) => {
                        if metered {
                            self.steps += self.std_costs.get(g.as_str()).copied().unwrap_or(0);
                        }
                        self.call_inst(g, a, &fr.env, inst.line)?
                    }
                    Op::CallIndirect(p, a) => self.call_indirect(inst, p, a, &fr.env)?,
                    _ => self.step(inst, &fr.env)?,
                };
                if let Some(d) = &inst.dest {
                    fr.env.insert(d.as_str(), v);
                }
            }
            if let Some(stop) = self.terminate(f, fr, &targets, metered)? {
                return Ok(stop);
            }
        }
    }

    /// Charge `inst` (ADR-0020): one step in a user frame; in a std frame nothing, except a
    /// store, which moves a word. Then the budget, and every [`DEADLINE_EVERY`] units of work
    /// the deadline.
    fn meter(&mut self, inst: &Inst, std: bool) -> Result<(), Fault> {
        self.raw += 1;
        if !std {
            self.steps += 1;
        } else {
            match inst.op {
                Op::Store(..) => self.charge_moved(1),
                Op::HeapAlloc(_) | Op::HeapAllocN(..) | Op::HeapTryAllocN(..) | Op::HeapFree(_) => {
                    self.steps += STD_HEAP_OP_COST
                }
                _ => {}
            }
        }
        self.check_limits(inst.line)
    }

    /// The deadline, when [`DEADLINE_EVERY`] units of work were done since it was last read,
    /// and the step budget.
    #[inline]
    fn check_limits(&mut self, line: usize) -> Result<(), Fault> {
        if self.raw + self.mem.work >= self.deadline_at {
            self.read_deadline(line)?;
        }
        if let Some(limit) = self.step_limit
            && self.steps > limit
        {
            return Err(rt(
                line,
                format!("timed out: step budget of {limit} steps exceeded"),
            ));
        }
        Ok(())
    }

    /// The clock, read every [`DEADLINE_EVERY`] units of work.
    #[cold]
    #[inline(never)]
    fn read_deadline(&mut self, line: usize) -> Result<(), Fault> {
        self.deadline_at = self.raw + self.mem.work + DEADLINE_EVERY;
        if self.deadline.is_some_and(|d| std::time::Instant::now() > d) {
            return Err(rt(line, "timed out: wall-clock deadline exceeded"));
        }
        Ok(())
    }

    /// One step for progress that ran no instruction (ADR-0042): a branch of a cycle of
    /// blocks without instructions ([`Machine::idle_branch`]), or a kernel invocation that
    /// ran none ([`Machine::launch_groups`]). Charged in std frames too: a std collection
    /// function has no such cycle. Then the budget and the deadline, as for an instruction.
    #[cold]
    #[inline(never)]
    fn idle_step(&mut self, line: usize) -> Result<(), Fault> {
        self.raw += 1;
        self.steps += 1;
        self.check_limits(line)
    }

    /// A metered frame is about to branch (`br`, `cond_br`, `switch`). A terminator is not a
    /// step (ADR-0020), so a cycle of blocks without instructions (`^l: br ^l`, the
    /// frontend's `loop { }`) would never spend a budget or reach the deadline check
    /// (ADR-0042, issue #191). The frame counts the branches it took in a row with no
    /// instruction between them. Up to the function's number of blocks nothing is charged: a
    /// path that enters no block twice is at most that long, so a run that never repeats a
    /// block without running an instruction keeps the count it always had. Past it, some
    /// block was entered twice with no instruction in between, and every further branch is
    /// one step ([`Machine::idle_step`]) until the frame runs an instruction again. (Such a
    /// cycle is not always endless: block parameters can permute values until a `switch`
    /// leaves it. It is then charged for the turns past the first repeat.)
    #[inline]
    fn idle_branch(
        &mut self,
        f: &Func,
        fr: &mut Frame<'m>,
        size: u64,
        line: usize,
    ) -> Result<(), Fault> {
        if fr.idle_raw != self.raw {
            // An instruction ran since this frame's last branch (in it, or in a frame it
            // called: a call is an instruction).
            fr.idle = 0;
        }
        fr.idle += 1;
        // Every branch is work for the pace of the deadline check, charged or not: a function
        // of many blocks takes many free branches for each instruction it runs. `size`: what
        // its time grows with (block arguments, the cases of a `switch`).
        self.mem.work += 1 + size;
        if fr.idle > f.blocks.len() {
            self.idle_step(line)?;
        } else if self.raw + self.mem.work >= self.deadline_at {
            self.read_deadline(line)?;
        }
        fr.idle_raw = self.raw;
        Ok(())
    }

    /// `words` words moved: one step per [`WORDS_PER_STEP`], the remainder carried.
    fn charge_moved(&mut self, words: u64) {
        self.moved += words;
        self.steps += self.moved / WORDS_PER_STEP;
        self.moved %= WORDS_PER_STEP;
    }

    /// Checks before `inst` runs, and a pending interrupt taken first. `true`: `inst` is a
    /// barrier of a kernel frame, which stops here.
    fn before(&mut self, inst: &Inst, kernel: bool) -> Result<bool, Fault> {
        if matches!(inst.op, Op::GpuSharedAlloc(_)) && !kernel {
            // Shared objects are keyed by result name, which is unique only within the kernel.
            return Err(rt(
                inst.line,
                "gpu.shared_alloc is only allowed directly in a kernel",
            ));
        }
        if matches!(inst.op, Op::GpuBarrier) {
            if !kernel {
                return Err(rt(
                    inst.line,
                    "gpu.barrier is only allowed directly in a kernel",
                ));
            }
            return Ok(true);
        }
        if self.irq_depth == 0
            && self.critical == 0
            && let Some(irq) = self.host.poll_irq()
        {
            self.interrupt(irq, inst.line)?;
        }
        Ok(false)
    }

    /// Run the terminator of `fr`'s block: the frame's result, or `None` after moving `fr` to
    /// the start of the next block. Kept out of `run_frame`, which is on the host stack once
    /// per IR call.
    fn terminate(
        &mut self,
        f: &'m Func,
        fr: &mut Frame<'m>,
        targets: &Targets,
        metered: bool,
    ) -> Result<Option<Stop>, Fault> {
        let b = &f.blocks[fr.block];
        let line = b.term_line;
        if metered {
            let size = match &b.term {
                Term::Br(_, a) => Some(a.len()),
                Term::CondBr(_, t, e) => Some(t.1.len().max(e.1.len())),
                Term::Switch(_, d, cases) => Some(d.1.len() + cases.len()),
                Term::Ret(_) | Term::Trap(_) => None,
            };
            if let Some(size) = size {
                self.idle_branch(f, fr, size as u64, line)?;
            }
        }
        let env = &fr.env;
        let get = |n: &str| {
            env.get(n)
                .cloned()
                .ok_or_else(|| rt(line, format!("undefined value `{n}`")))
        };
        // The target taken: its place in the block's row of `targets`, its label and arguments.
        let (k, label, targs) = match &b.term {
            Term::Ret(None) => return Ok(Some(Stop::Returned(Val::Unit))),
            Term::Ret(Some(n)) => return Ok(Some(Stop::Returned(get(n)?))),
            Term::Trap(code) => {
                let d = Diag::new("trap", line, "trap");
                return Err(Fault::Err(match code {
                    Some(c) if *c != 0 => d.with("code", c.to_string()),
                    _ => d,
                }));
            }
            Term::Br(l, a) => (0, l, a),
            Term::Switch(v, d, cases) => match get(v)? {
                Val::Int { v, signed, bits } => {
                    let x = to_i128(v, signed, bits);
                    match cases.iter().position(|c| c.0 == x) {
                        Some(k) => (k + 1, &cases[k].1.0, &cases[k].1.1),
                        None => (0, &d.0, &d.1),
                    }
                }
                other => {
                    return Err(rt(line, format!("switch needs an integer, got {other:?}")));
                }
            },
            Term::CondBr(c, t, e) => match get(c)? {
                Val::Bool(true) => (0, &t.0, &t.1),
                Val::Bool(false) => (1, &e.0, &e.1),
                other => return Err(rt(line, format!("cond_br needs bool, got {other:?}"))),
            },
        };
        let next = targets[fr.block][k];
        if next == usize::MAX {
            return Err(rt(line, format!("unknown block `^{label}`")));
        }
        let nb = &f.blocks[next];
        if nb.params.len() != targs.len() {
            return Err(rt(
                line,
                format!("`^{label}` takes {} argument(s)", nb.params.len()),
            ));
        }
        let vals = targs
            .iter()
            .map(|a| get(a))
            .collect::<Result<Vec<_>, _>>()?;
        for ((n, _), v) in nb.params.iter().zip(vals) {
            fr.env.insert(n.as_str(), v);
        }
        fr.block = next;
        fr.inst = 0;
        Ok(None)
    }

    /// Launch a `handler(kernel)` function over `groups` workgroups of `size` invocations
    /// (2-D). Invocations of a workgroup run in lockstep phases between barriers; they must
    /// all reach the same barrier, or all return (G3).
    pub fn launch(
        &mut self,
        kernel: &str,
        args: Vec<Val>,
        groups: [u32; 2],
        size: [u32; 2],
    ) -> Result<(), Diag> {
        let module = self.module;
        let f = module
            .func(kernel)
            .filter(|f| f.attrs.kernel)
            .ok_or_else(|| Diag::new("runtime", 0, format!("`{kernel}` is not a kernel")))?;
        if args.len() != f.params.len() {
            return Err(Diag::new(
                "runtime",
                f.line,
                format!(
                    "`{kernel}` takes {} argument(s), got {}",
                    f.params.len(),
                    args.len()
                ),
            ));
        }
        if size[0] as u64 * size[1] as u64 > WORKGROUP_INVOCATIONS {
            return Err(Diag::new(
                "runtime",
                f.line,
                format!(
                    "a workgroup of {} x {} invocations is more than the interpreter runs at once ({WORKGROUP_INVOCATIONS})",
                    size[0], size[1]
                ),
            ));
        }
        if groups.contains(&0) || size.contains(&0) {
            return Err(Diag::new(
                "runtime",
                f.line,
                "the grid and the workgroup size must not be empty",
            ));
        }
        // Always leave GPU state cleared, also when the launch fails; the invocations' stack
        // objects are given back (#211).
        let mark = self.mem.stack.len();
        let r = self.launch_groups(f, &args, groups, size);
        self.mem.release(mark);
        self.gpu = None;
        self.atomic_scopes.clear();
        r
    }

    fn launch_groups(
        &mut self,
        f: &'m Func,
        args: &[Val],
        groups: [u32; 2],
        size: [u32; 2],
    ) -> Result<(), Diag> {
        let to_diag = |e: Fault| match e {
            Fault::Err(d) => d,
            Fault::Halt => Diag::new("runtime", f.line, "halt inside a kernel"),
        };
        let metered = self.step_limit.is_some() || self.deadline.is_some();
        let mark = self.mem.stack.len();
        // ponytail: invocations run in id order within a phase and workgroups in grid order, so a
        // data race (no barrier between conflicting accesses) is not detected; randomize or
        // track per-phase access sets when a litmus needs race detection.
        for gy in 0..groups[1] {
            for gx in 0..groups[0] {
                self.gpu = Some(GpuCtx {
                    local: [0, 0],
                    group: [gx, gy],
                    shared: HashMap::new(),
                });
                let ids: Vec<[u32; 2]> = (0..size[1])
                    .flat_map(|y| (0..size[0]).map(move |x| [x, y]))
                    .collect();
                let mut frames: Vec<Frame<'m>> =
                    ids.iter().map(|_| Frame::new(f, args.to_vec())).collect();
                loop {
                    let mut at_barrier = Vec::new();
                    for (id, fr) in ids.iter().zip(frames.iter_mut()) {
                        self.gpu.as_mut().unwrap().local = *id;
                        let raw = self.raw;
                        match self.run_frame(f, fr, true).map_err(to_diag)? {
                            Stop::Barrier => at_barrier.push((fr.block, fr.inst)),
                            Stop::Returned(_) => {}
                        }
                        // An invocation that ran no instruction (an empty kernel, or the
                        // `ret` after its last barrier) is one step, so that the grid, which
                        // the host chooses, cannot outrun the budget or the deadline.
                        if metered && self.raw == raw {
                            self.idle_step(f.line).map_err(to_diag)?;
                        }
                    }
                    if at_barrier.is_empty() {
                        // Every invocation of the workgroup returned (#211).
                        self.mem.release(mark);
                        break;
                    }
                    if at_barrier.len() != frames.len()
                        || at_barrier.iter().any(|p| *p != at_barrier[0])
                    {
                        let (b, k) = at_barrier[0];
                        let line = f.blocks[b].insts.get(k - 1).map_or(f.line, |i| i.line);
                        return Err(Diag::new(
                            "runtime",
                            line,
                            "barrier divergence: not every invocation of the workgroup reached the same barrier (G3)",
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// Run the handler for `irq` to completion.
    ///
    /// Handlers are not nested: `run_frame` polls only outside handlers, and `wfi` (whose
    /// `Ext::Interrupts` comes back through `step`) is rejected inside one. So at most one
    /// large `step` frame sits under the handlers on the host stack, and their calls go
    /// through `call` and its depth limit like any other. GPU kernels are launched by the
    /// host (`launch`), never from `step`.
    fn interrupt(&mut self, irq: u32, line: usize) -> Result<(), Fault> {
        debug_assert_eq!(self.irq_depth, 0, "interrupt handlers do not nest");
        let h = self
            .module
            .fns
            .iter()
            .find(|f| f.attrs.interrupt == Some(irq))
            .ok_or_else(|| rt(line, format!("no handler for interrupt {irq}")))?;
        self.irq_depth += 1;
        let r = self.call(&h.name, Vec::new(), line);
        self.irq_depth -= 1;
        r.map(|_| ())
    }

    /// A heap object of `n` consecutive `t`s, or `None` when the allocation fails: more than
    /// `HEAP_OBJ_SLOTS` slots, or past `heap_limit` (default `HEAP_LIVE_SLOTS`).
    /// An allocation the program can handle fails that way (`None`); one that would pass the
    /// run's memory limit ([`Machine::mem_limit`]) ends the run.
    fn heap_obj(&mut self, t: &'m Ty, n: u64, line: usize) -> Result<Option<Val>, Fault> {
        let r = self.tys.get(t, self.module);
        let Some(k) = self
            .tys
            .shape(&r)
            .slots
            .checked_mul(n)
            .filter(|&k| k <= HEAP_OBJ_SLOTS)
        else {
            return Ok(None);
        };
        let live = self.heap_live + k;
        if live > self.heap_limit.unwrap_or(HEAP_LIVE_SLOTS) {
            return Ok(None);
        }
        self.mem_room(k, line)?;
        self.heap_live = live;
        let obj = self.mem.alloc(k, None);
        self.mem.objs[obj].heap = true;
        self.mem.objs[obj].ty = Some(ObjTy::Array(r.clone(), n));
        Ok(Some(self.mem.ptr_to(obj, r)))
    }

    fn new_obj(&mut self, t: &'m Ty, line: usize) -> Result<Val, Fault> {
        let r = self.tys.get(t, self.module);
        let n = self.tys.shape(&r).slots;
        self.mem_room(n, line)?;
        let obj = self.mem.alloc(n, None);
        self.mem.objs[obj].ty = Some(ObjTy::One(r.clone()));
        Ok(self.mem.ptr_to(obj, r))
    }

    /// `call @f(args)`.
    fn call_inst(
        &mut self,
        f: &str,
        a: &[String],
        env: &HashMap<&str, Val>,
        line: usize,
    ) -> Result<Val, Fault> {
        let args = call_args(a, env, line)?;
        self.call(f, args, line).map_err(|e| at_call(e, f, line))
    }

    /// `call_indirect %p(args)` (RFC-0011 section 4.2): `%p` is a code address `func.addr`
    /// gave ([`code_addr`]). Through a type with `cap(no_heap)` or `cap(ui_thread)` the target
    /// must be an address-taken function whose type converts to it, or the call traps
    /// `fnptr_class` (ADR-0022), as natively. Through a plain type an address-taken target
    /// must be of the type's class too; any other value, null included, is foreign: it reaches
    /// no function here, which is a runtime error (natively a fault).
    fn call_indirect(
        &mut self,
        inst: &Inst,
        p: &str,
        a: &[String],
        env: &HashMap<&str, Val>,
    ) -> Result<Val, Fault> {
        let line = inst.line;
        let module = self.module;
        let f = match env.get(p) {
            Some(Val::Int { v, .. }) => self.addr_ix.get(v).map(|&k| &module.fns[k]),
            _ => None,
        };
        // In the table: the target is an address-taken function. A capability type demands it;
        // a plain type accepts an address outside the table (foreign code), but one inside it
        // must be of the type's class too (ADR-0022), as natively.
        let in_table = f.filter(|f| self.taken.contains(f.name.as_str()));
        if let Some(sig) = self.indirect.get(&(inst as *const Inst as usize))
            && (crate::check::checks_class(sig) || in_table.is_some())
            && !in_table.is_some_and(|f| crate::check::in_class(f, sig))
        {
            return Err(Fault::Err(
                Diag::new(
                    "trap",
                    line,
                    format!("fnptr_class: `{p}` does not point at a function of its type's class"),
                )
                .with("trap", "fnptr_class"),
            ));
        }
        let Some(f) = f else {
            return self.foreign_call(inst, p, a, env);
        };
        let args = call_args(a, env, line)?;
        if self.step_limit.is_some() || self.deadline.is_some() {
            // As a direct call: a std collection function costs its fixed amount per call.
            self.steps += self.std_costs.get(f.name.as_str()).copied().unwrap_or(0);
        }
        self.call(&f.name, args, line)
            .map_err(|e| at_call(e, &f.name, line))
    }

    /// `call_indirect` through an address that is no function of the module: a host function
    /// ([`Host::foreign_call`]), or nothing (a runtime error; natively a fault).
    #[inline(never)]
    fn foreign_call(
        &mut self,
        inst: &Inst,
        p: &str,
        a: &[String],
        env: &HashMap<&str, Val>,
    ) -> Result<Val, Fault> {
        let line = inst.line;
        let none = || {
            rt(
                line,
                format!("call_indirect through `{p}`, which points at no function"),
            )
        };
        let Some(Val::Int { v: addr, .. }) = env.get(p) else {
            return Err(none());
        };
        let args = call_args(a, env, line)?;
        let r = match self.host.foreign_call(*addr, &args, &mut self.mem) {
            Some(r) => r.map_err(|m| rt(line, m))?,
            None => return Err(none()),
        };
        let ret = self
            .indirect
            .get(&(inst as *const Inst as usize))
            .map(|s| s.ret.clone())
            .ok_or_else(|| rt(line, "call_indirect without a static type"))?;
        Ok(match ret {
            Ty::Unit => Val::Unit,
            Ty::Int { signed, bits } => Val::Int {
                v: mask(r, bits),
                signed,
                bits,
            },
            // RFC-0011 section 10.7 (I3): a foreign `bool` is 0 or 1, checked at the boundary.
            Ty::Bool if r & 0xff > 1 => {
                return Err(Fault::Err(
                    Diag::new(
                        "trap",
                        line,
                        format!(
                            "boundary_bool: foreign code returned {} as a `bool`",
                            r & 0xff
                        ),
                    )
                    .with("trap", "boundary_bool"),
                ));
            }
            Ty::Bool => Val::Bool(r & 0xff == 1),
            Ty::Float { bits: 32 } => Val::Float {
                v: f32::from_bits(r as u32) as f64,
                bits: 32,
            },
            Ty::Float { bits } => Val::Float {
                v: f64::from_bits(r),
                bits,
            },
            t => {
                return Err(rt(
                    line,
                    format!("a foreign call cannot return {t:?} to the interpreter"),
                ));
            }
        })
    }

    /// A struct type written without fields, as the module's definition of that name
    /// (ADR-0038 decision 8; a name the module never gives fields is the empty struct): every
    /// backend steps `field.addr` and sizes an element by that definition, never by the
    /// name-only spelling's empty list.
    fn resolve_struct(&mut self, t: Arc<Ty>) -> Arc<Ty> {
        let Ty::Struct(n, fs) = &*t else {
            return t;
        };
        if !fs.is_empty() {
            return t;
        }
        if let Some(r) = self.tys.named.get(n) {
            return r.clone();
        }
        let r = match self.structs.defined(n) {
            Some(d) => self.tys.keep(Arc::new(Ty::Struct(n.clone(), d.to_vec()))),
            None => t.clone(),
        };
        self.tys.named.insert(n.clone(), r.clone());
        r
    }

    /// The type `elem.addr` steps over through a pointer to `pointee`: an array's element, else
    /// the pointee itself, a struct written by name only resolved ([`Machine::resolve_struct`]).
    fn elem_of(&mut self, pointee: Arc<Ty>) -> Arc<Ty> {
        let elem = match &*pointee {
            Ty::Array(..) => self.tys.shape(&pointee).elem.clone().expect("an array"),
            _ => pointee,
        };
        self.resolve_struct(elem)
    }

    /// A pointer to a struct written without fields, as one to the module's definition of
    /// that name ([`Machine::resolve_struct`]).
    fn named_struct(&mut self, v: Val) -> Val {
        match v {
            Val::Ptr {
                loc,
                volatile,
                pointee,
                tag,
            } => Val::Ptr {
                loc,
                volatile,
                pointee: self.resolve_struct(pointee),
                tag,
            },
            v => v,
        }
    }

    /// A host's result is a value of the extern's declared result type. The verifier types
    /// the result by the declaration (spec section 8, ADR-0038), so a host value of another
    /// type (an integer for `-> bool`) would be a mistyped value that no later check sees.
    fn extern_result(&self, f: &str, v: &Val, line: usize) -> Result<(), Fault> {
        let Some(e) = self.module.ext(f) else {
            return Ok(());
        };
        let ok = match (v, &e.ret) {
            (Val::Unit, Ty::Unit)
            | (Val::Bool(_), Ty::Bool)
            | (Val::Ptr { .. }, Ty::Ptr { .. }) => true,
            (Val::Int { signed, bits, .. }, Ty::Int { signed: s, bits: b }) => {
                signed == s && bits == b
            }
            // A function pointer is its code address.
            (Val::Int { bits: 64, .. }, Ty::FnPtr(_)) => true,
            (Val::Float { bits, .. }, Ty::Float { bits: b }) => bits == b,
            _ => false,
        };
        if ok {
            return Ok(());
        }
        Err(rt(
            line,
            format!(
                "the host gave {v:?} for extern `{f}`, which is declared to return {:?}",
                e.ret
            ),
        ))
    }

    fn step(&mut self, inst: &'m Inst, env: &HashMap<&str, Val>) -> Result<Val, Fault> {
        let line = inst.line;
        let get = |n: &str| {
            env.get(n)
                .cloned()
                .ok_or_else(|| rt(line, format!("undefined value `{n}`")))
        };
        Ok(match &inst.op {
            Op::Const(t, l) => lit_val(t, *l, line)?,
            Op::Bin(op, ovf, a, b) => match (get(a)?, get(b)?) {
                (
                    Val::Int { v: x, signed, bits },
                    Val::Int {
                        v: y,
                        signed: s2,
                        bits: b2,
                    },
                ) if signed == s2 && bits == b2 => {
                    let (xi, yi) = (to_i128(x, signed, bits), to_i128(y, signed, bits));
                    let r = match op {
                        BinOp::Add => xi + yi,
                        BinOp::Sub => xi - yi,
                        BinOp::Mul => match xi.checked_mul(yi) {
                            Some(r) => r,
                            None if *ovf == Some(Overflow::Trap) => {
                                return Err(Fault::Err(Diag::new(
                                    "trap",
                                    line,
                                    "integer overflow",
                                )));
                            }
                            None => x.wrapping_mul(y) as i128,
                        },
                        BinOp::And => (x & y) as i128,
                        BinOp::Or => (x | y) as i128,
                        BinOp::Xor => (x ^ y) as i128,
                        BinOp::Div | BinOp::Rem if yi == 0 => {
                            return Err(Fault::Err(Diag::new("trap", line, "division by zero")));
                        }
                        // Truncates toward zero; MIN / -1 overflows and is handled by the mode below.
                        BinOp::Div => xi / yi,
                        BinOp::Rem => xi % yi,
                        BinOp::Shl | BinOp::Shr if y >= bits as u64 => {
                            return Err(Fault::Err(Diag::new(
                                "trap",
                                line,
                                format!("shift by {y} is not less than the width {bits}"),
                            )));
                        }
                        // Shifts drop bits shifted out (no overflow check); shr is arithmetic for signed types.
                        BinOp::Shl => (mask(x << y, bits)) as i128,
                        BinOp::Shr => xi >> y,
                    };
                    if *ovf == Some(Overflow::Trap) && !in_range(r, signed, bits) {
                        return Err(Fault::Err(Diag::new("trap", line, "integer overflow")));
                    }
                    Val::Int {
                        v: mask(r as u64, bits),
                        signed,
                        bits,
                    }
                }
                (Val::Bool(x), Val::Bool(y))
                    if matches!(op, BinOp::And | BinOp::Or | BinOp::Xor) =>
                {
                    Val::Bool(match op {
                        BinOp::And => x & y,
                        BinOp::Or => x | y,
                        _ => x ^ y,
                    })
                }
                (x, y) => return Err(rt(line, format!("operands do not match: {x:?}, {y:?}"))),
            },
            Op::Not(a) => match get(a)? {
                Val::Bool(b) => Val::Bool(!b),
                Val::Int { v, signed, bits } => Val::Int {
                    v: mask(!v, bits),
                    signed,
                    bits,
                },
                other => return Err(rt(line, format!("`not` needs bool or int, got {other:?}"))),
            },
            Op::Cmp(c, a, b) if matches!(get(a)?, Val::Float { .. }) => match (get(a)?, get(b)?) {
                (Val::Float { v: x, bits }, Val::Float { v: y, bits: b2 }) if bits == b2 => {
                    Val::Bool(match c {
                        // IEEE: every comparison with NaN is false, except `!=`.
                        CmpOp::Eq => x == y,
                        CmpOp::Ne => x != y,
                        CmpOp::Lt => x < y,
                        CmpOp::Le => x <= y,
                        CmpOp::Gt => x > y,
                        CmpOp::Ge => x >= y,
                    })
                }
                (x, y) => return Err(rt(line, format!("cannot compare {x:?} and {y:?}"))),
            },
            Op::FBin(f, a, b) => match (get(a)?, get(b)?) {
                (Val::Float { v: x, bits }, Val::Float { v: y, bits: b2 }) if bits == b2 => {
                    let r = match f {
                        FOp::Add => x + y,
                        FOp::Sub => x - y,
                        FOp::Mul => x * y,
                        FOp::Div => x / y,
                    };
                    Val::Float {
                        v: round_to(r, bits),
                        bits,
                    }
                }
                (x, y) => {
                    return Err(rt(
                        line,
                        format!("float operands do not match: {x:?}, {y:?}"),
                    ));
                }
            },
            Op::FNeg(a) => match get(a)? {
                Val::Float { v, bits } => Val::Float { v: -v, bits },
                other => return Err(rt(line, format!("`fneg` needs a float, got {other:?}"))),
            },
            Op::FCvt(t, a) => match (t, get(a)?) {
                (Ty::Float { bits }, Val::Float { v, .. }) => Val::Float {
                    v: round_to(v, *bits),
                    bits: *bits,
                },
                (Ty::Float { bits }, Val::Int { v, signed, bits: b }) => Val::Float {
                    v: int_to_float(to_i128(v, signed, b), *bits),
                    bits: *bits,
                },
                (Ty::Int { signed, bits }, Val::Float { v, .. }) => {
                    let tv = v.trunc();
                    if v.is_nan() || !in_range_f(tv, *signed, *bits) {
                        return Err(Fault::Err(Diag::new(
                            "trap",
                            line,
                            format!("{v} does not fit {t:?}"),
                        )));
                    }
                    Val::Int {
                        v: mask(tv as i128 as u64, *bits),
                        signed: *signed,
                        bits: *bits,
                    }
                }
                (t, v) => return Err(rt(line, format!("cannot convert {v:?} to {t:?}"))),
            },
            Op::Cmp(c, a, b) => {
                let (x, y) = match (get(a)?, get(b)?) {
                    (
                        Val::Int { v: x, signed, bits },
                        Val::Int {
                            v: y,
                            signed: s2,
                            bits: b2,
                        },
                    ) if signed == s2 && bits == b2 => {
                        (to_i128(x, signed, bits), to_i128(y, signed, bits))
                    }
                    (Val::Bool(x), Val::Bool(y)) if matches!(c, CmpOp::Eq | CmpOp::Ne) => {
                        (x as i128, y as i128)
                    }
                    (x, y) => return Err(rt(line, format!("cannot compare {x:?} and {y:?}"))),
                };
                Val::Bool(match c {
                    CmpOp::Eq => x == y,
                    CmpOp::Ne => x != y,
                    CmpOp::Lt => x < y,
                    CmpOp::Le => x <= y,
                    CmpOp::Gt => x > y,
                    CmpOp::Ge => x >= y,
                })
            }
            Op::Zext(t, a) | Op::Sext(t, a) | Op::Trunc(t, a) => {
                let Ty::Int { signed, bits } = t else {
                    return Err(rt(line, "conversion target must be an integer type"));
                };
                let src = match get(a)? {
                    Val::Bool(b) => b as i128,
                    Val::Int {
                        v,
                        signed: s,
                        bits: b,
                    } => match &inst.op {
                        Op::Sext(..) => to_i128(v, s, b),
                        _ => v as i128,
                    },
                    other => return Err(rt(line, format!("cannot convert {other:?}"))),
                };
                Val::Int {
                    v: mask(src as u64, *bits),
                    signed: *signed,
                    bits: *bits,
                }
            }
            Op::IntToPtr(a, t) => {
                let Ty::Ptr {
                    volatile, pointee, ..
                } = t
                else {
                    return Err(rt(line, "inttoptr target must be a pointer type"));
                };
                let Val::Int { v, .. } = get(a)? else {
                    return Err(rt(line, "inttoptr needs an integer"));
                };
                // ponytail: every integer address is a device (MMIO) address in v0; add memory-mapped RAM when a litmus needs it.
                Val::Ptr {
                    loc: Loc::Mmio(v),
                    volatile: *volatile,
                    pointee: self.tys.get(pointee, self.module),
                    tag: 0,
                }
            }
            Op::GlobalAddr(g) => {
                let idx = *self
                    .globals
                    .get(g)
                    .ok_or_else(|| rt(line, format!("unknown global `{g}`")))?;
                let ty = self.global_tys.get(g.as_str()).unwrap();
                self.mem.ptr_to(idx, self.tys.get(ty, self.module))
            }
            Op::FuncAddr(g) => {
                let k = *self
                    .fn_ix
                    .get(g.as_str())
                    .ok_or_else(|| rt(line, format!("unknown function `{g}`")))?;
                Val::Int {
                    v: code_addr(k),
                    signed: false,
                    bits: 64,
                }
            }
            Op::StackAlloc(t) => {
                let v = self.new_obj(t, line)?;
                // Given back when this call returns (`exec`); the debug checks free it
                // themselves (`dbg_leave`).
                if let (
                    None,
                    Val::Ptr {
                        loc: Loc::Obj { obj, .. },
                        ..
                    },
                ) = (&self.mem.dbg, &v)
                {
                    self.mem.stack.push(*obj);
                }
                if let (
                    Some(d),
                    Val::Ptr {
                        loc: Loc::Obj { obj, .. },
                        ..
                    },
                ) = (&mut self.mem.dbg, &v)
                    && let Some(fr) = d.frames.last_mut()
                {
                    fr.push(*obj);
                }
                v
            }
            Op::HeapAlloc(t) => {
                self.stats.heap_ops += 1;
                match self.heap_obj(t, 1, line)? {
                    Some(p) => p,
                    None => return Err(alloc_failed(line, "heap.alloc")),
                }
            }
            Op::HeapAllocN(t, n) | Op::HeapTryAllocN(t, n, _) => {
                self.stats.heap_ops += 1;
                let n = match get(n)? {
                    Val::Int { v, .. } => v,
                    _ => return Err(rt(line, "heap.alloc_n needs an integer count")),
                };
                match (self.heap_obj(t, n, line)?, &inst.op) {
                    (Some(p), Op::HeapAllocN(..)) => p,
                    (None, Op::HeapAllocN(..)) => {
                        return Err(alloc_failed(line, "heap.alloc_n"));
                    }
                    (Some(p), Op::HeapTryAllocN(_, _, d)) => {
                        let d = get(d)?;
                        self.mem.write(&d, 0, p).map_err(|m| rt(line, m))?;
                        Val::Bool(true)
                    }
                    (None, _) => Val::Bool(false),
                    (Some(_), _) => unreachable!(),
                }
            }
            Op::HeapFree(p) => {
                self.stats.heap_ops += 1;
                let p = get(p)?;
                // A free is no access of a slot: an object of zero slots (`heap.alloc_n T, 0`,
                // `heap.alloc [T; 0]`, a struct without fields) is freed like any other (#207).
                // Everything else (volatile, freed, out of bounds, a stale generation: #211)
                // reports what `resolve` does.
                let (o, i) = match &p {
                    Val::Ptr {
                        loc: Loc::Obj { obj, idx: 0, epoch },
                        volatile: false,
                        ..
                    } if !self.mem.objs[*obj].freed && self.mem.objs[*obj].epoch == *epoch => {
                        (*obj, 0)
                    }
                    _ => self.mem.resolve(&p, 0).map_err(|m| rt(line, m))?,
                };
                if i != 0 || !self.mem.objs[o].heap {
                    return Err(rt(
                        line,
                        "heap.free needs the pointer returned by heap.alloc (not a stack, global or interior pointer)",
                    ));
                }
                let n = self.mem.objs[o].slots.len() as u64;
                self.mem.objs[o].freed = true;
                self.heap_live = self.heap_live.saturating_sub(n);
                // The object stays as a tombstone (`freed`: every later access is `use after
                // free`, a second free too); its storage is given back. The debug checks and
                // the loan tracker read the slots of freed objects, so they keep it.
                if self.mem.dbg.is_none() {
                    self.mem.objs[o].slots = Vec::new();
                    self.mem.retained -= n;
                }
                Val::Unit
            }
            Op::Load(p) | Op::AtomicLoad(p) => {
                let p = get(p)?;
                if let Val::Ptr { pointee, .. } = &p
                    && let Ty::Array(..) = **pointee
                {
                    return Err(rt(line, "cannot load a whole array; use elem.addr"));
                }
                if let (
                    Op::Load(_),
                    Val::Ptr {
                        loc: Loc::Mmio(addr),
                        volatile: false,
                        pointee,
                        ..
                    },
                ) = (&inst.op, &p)
                    && let Some(r) = self.host.foreign_load(*addr, pointee)
                {
                    return r.map_err(|m| rt(line, m));
                }
                self.mem.read(&p, 0).map_err(|m| rt(line, m))?
            }
            Op::Store(p, v) | Op::AtomicStore(p, v) => {
                let (p, v) = (get(p)?, get(v)?);
                self.mem.write(&p, 0, v).map_err(|m| rt(line, m))?;
                Val::Unit
            }
            Op::AtomicAdd {
                ptr, val, scope, ..
            } => {
                let (p, v) = (get(ptr)?, get(val)?);
                let loc = self.mem.resolve(&p, 0).map_err(|m| rt(line, m))?;
                // A `workgroup`-scope atomic only orders the workgroup's own invocations, so
                // memory updated from several workgroups needs `device` (or `system`) scope.
                if let Some(g) = &self.gpu {
                    // Keyed by the object, not only its record: a workgroup's stack objects
                    // reuse the records of the workgroup before it (#211).
                    let key = (loc.0, self.mem.objs[loc.0].epoch, loc.1);
                    let e = self.atomic_scopes.entry(key).or_insert((g.group, false));
                    e.1 |= scope == "workgroup";
                    if e.1 && e.0 != g.group {
                        return Err(rt(
                            line,
                            "atomic with `workgroup` scope on memory that several workgroups update; use `device` scope (G7)",
                        ));
                    }
                }
                let old = self.mem.read(&p, 0).map_err(|m| rt(line, m))?;
                let new = match (&old, v) {
                    (
                        Val::Int { v: x, signed, bits },
                        Val::Int {
                            v: y,
                            signed: s2,
                            bits: b2,
                        },
                    ) if *bits == b2 && *signed == s2 => Val::Int {
                        v: mask(x.wrapping_add(y), *bits),
                        signed: *signed,
                        bits: *bits,
                    },
                    (Val::Float { v: x, bits }, Val::Float { v: y, bits: b2 }) if *bits == b2 => {
                        Val::Float {
                            v: round_to(x + y, *bits),
                            bits: *bits,
                        }
                    }
                    (x, y) => {
                        return Err(rt(
                            line,
                            format!("atomic.rmw add: {x:?} and {y:?} do not match"),
                        ));
                    }
                };
                self.mem.write(&p, 0, new).map_err(|m| rt(line, m))?;
                old
            }
            Op::ElemAddr(p, i) => match (get(p)?, get(i)?) {
                (
                    Val::Ptr {
                        loc: Loc::Obj { obj, idx, epoch },
                        volatile,
                        pointee,
                        tag,
                    },
                    Val::Int { v, signed, bits },
                ) => {
                    // Pointer to an array -> pointer to its element; pointer to an element -> pointer further along.
                    // A struct element written by name only steps by its definition.
                    let elem = self.elem_of(pointee);
                    // A scalar is one slot; anything else is measured once (`TyCache`).
                    let es = match *elem {
                        Ty::Array(..) | Ty::Struct(..) => self.tys.shape(&elem).slots,
                        _ => 1,
                    };
                    // The index keeps its type's sign: a negative signed index moves backwards.
                    // Two's-complement wrapping, so a pointer may leave the object and come
                    // back; only an access outside the object is an error (`resolve`).
                    let i = to_i128(v, signed, bits) as u64;
                    Val::Ptr {
                        loc: Loc::Obj {
                            obj,
                            idx: idx.wrapping_add(i.wrapping_mul(es)),
                            epoch,
                        },
                        volatile,
                        pointee: elem,
                        tag,
                    }
                }
                // A foreign address (`inttoptr`, RFC-0011 section 10.7 J1): byte arithmetic, as
                // natively. Only a host that maps the address can be read there.
                (
                    Val::Ptr {
                        loc: Loc::Mmio(addr),
                        volatile,
                        pointee,
                        tag,
                    },
                    Val::Int { v, signed, bits },
                ) => {
                    let elem = self.elem_of(pointee);
                    // The element's byte size, never that of a spelling without one (a
                    // struct written by name only has none: it is resolved above).
                    let Some(size) = self.tys.shape(&elem).size else {
                        return Err(rt(
                            line,
                            format!("elem.addr: the element type {elem:?} has no size"),
                        ));
                    };
                    let i = to_i128(v, signed, bits) as u64;
                    Val::Ptr {
                        loc: Loc::Mmio(addr.wrapping_add(i.wrapping_mul(size))),
                        volatile,
                        pointee: elem,
                        tag,
                    }
                }
                (p, i) => {
                    return Err(rt(
                        line,
                        format!(
                            "elem.addr needs a memory pointer and an integer, got {p:?}, {i:?}"
                        ),
                    ));
                }
            },
            Op::FieldAddr(p, k) => match self.named_struct(get(p)?) {
                Val::Ptr {
                    loc,
                    volatile,
                    pointee,
                    tag,
                } if matches!(&*pointee, Ty::Struct(_, fs) if (*k as usize) < fs.len()) => {
                    // The offset and the field's type, measured once per type (`TyCache`).
                    let shape = self.tys.shape(&pointee);
                    let (off, ft) = shape.fields[*k as usize].clone();
                    let loc = match loc {
                        Loc::Obj { obj, idx, epoch } => Loc::Obj {
                            obj,
                            idx: idx + off,
                            epoch,
                        },
                        // A field of a `#[layout(c)]` struct at a foreign address: IR structs
                        // are packed (the frontend wrote the padding), so the offset is the
                        // sizes before.
                        Loc::Mmio(addr) => Loc::Mmio(addr.wrapping_add(shape.bytes[*k as usize])),
                    };
                    Val::Ptr {
                        loc,
                        volatile,
                        pointee: ft,
                        tag,
                    }
                }
                other => {
                    return Err(rt(
                        line,
                        format!(
                            "field.addr {k} needs a pointer to a struct with that field, got {other:?}"
                        ),
                    ));
                }
            },
            Op::CopyBytes(d, s, n) => {
                let (d, s) = (get(d)?, get(s)?);
                let Val::Int { v: n, .. } = get(n)? else {
                    return Err(rt(line, "copy.bytes needs an integer count"));
                };
                if self.mem.dbg.is_some() {
                    // Debug checks (issue #201): which source slots may be dead, and whether
                    // the copy moves a resource.
                    let plan = self.mem.dbg_copy_plan(&s, n);
                    self.mem
                        .dbg_copy_reads(&s, n, &plan)
                        .map_err(|m| rt(line, m))?;
                    if let Some(g) = self.mem.dbg.as_mut() {
                        g.copy = Some(plan);
                    }
                    let r = (0..n).try_for_each(|k| self.mem.copy_slot(&d, &s, k));
                    if let Some(g) = self.mem.dbg.as_mut() {
                        g.copy = None;
                    }
                    r.map_err(|m| rt(line, m))?;
                } else {
                    for k in 0..n {
                        self.mem.copy_slot(&d, &s, k).map_err(|m| rt(line, m))?;
                    }
                }
                self.stats.byte_copies += n;
                if self.step_limit.is_some() || self.deadline.is_some() {
                    self.charge_moved(n);
                }
                // The loop ended, so `n` slots exist: no more than an object holds.
                self.mem.work += n;
                Val::Unit
            }
            Op::VolatileLoad(p) => match get(p)? {
                Val::Ptr {
                    loc: Loc::Mmio(addr),
                    volatile: true,
                    pointee,
                    ..
                } if let Ty::Int { signed, bits } = *pointee => Val::Int {
                    v: mask(self.host.mmio_read(addr, bits), bits),
                    signed,
                    bits,
                },
                other => {
                    return Err(rt(
                        line,
                        format!(
                            "volatile.load needs a volatile integer pointer to a device address, got {other:?}"
                        ),
                    ));
                }
            },
            Op::VolatileStore(p, v) => match (get(p)?, get(v)?) {
                (
                    Val::Ptr {
                        loc: Loc::Mmio(addr),
                        volatile: true,
                        ..
                    },
                    Val::Int { v, bits, .. },
                ) => {
                    self.host.mmio_store(addr, bits, v);
                    Val::Unit
                }
                (p, v) => {
                    return Err(rt(
                        line,
                        format!(
                            "volatile.store needs a volatile device pointer and an integer, got {p:?}, {v:?}"
                        ),
                    ));
                }
            },
            Op::CriticalEnter => {
                self.critical += 1;
                Val::Unit
            }
            Op::CriticalExit => {
                if self.critical == 0 {
                    return Err(rt(line, "critical.exit without critical.enter"));
                }
                self.critical -= 1;
                Val::Unit
            }
            Op::Call(f, a) => self.call_inst(f, a, env, line)?,
            Op::CallIndirect(p, a) => self.call_indirect(inst, p, a, env)?,
            // A null function pointer (the `Option<fn>` layout at a boundary) is address 0,
            // which no `code_addr` is.
            Op::FnPtrNull(_) => Val::Int {
                v: 0,
                signed: false,
                bits: 64,
            },
            Op::FnPtrIsNull(p) => match get(p)? {
                Val::Int { v, .. } => Val::Bool(v == 0),
                other => {
                    return Err(rt(
                        line,
                        format!("fnptr.is_null needs a function pointer, got {other:?}"),
                    ));
                }
            },
            Op::CallExtern(f, a) => {
                let args = a.iter().map(|n| get(n)).collect::<Result<Vec<_>, _>>()?;
                let name = f.trim_start_matches('@');
                if name == "rand_seed" {
                    self.seed_reads += 1;
                    // RFC-0007: the `Map` hash seed. Every interpreter host gives the same fixed
                    // seed, so runs replay exactly; native hosted targets ask the OS.
                    let seed = Val::Int {
                        v: self.map_seed,
                        signed: false,
                        bits: 64,
                    };
                    self.extern_result(f, &seed, line)?;
                    return Ok(seed);
                }
                if name == "wfi" && (self.critical > 0 || self.irq_depth > 0) {
                    return Err(rt(
                        line,
                        "`wfi` inside a critical section or an interrupt handler would deadlock or nest handlers",
                    ));
                }
                match self
                    .host
                    .call(name, &args, &mut self.mem)
                    .map_err(|m| rt(line, m))?
                {
                    Ext::Ret(v) => {
                        self.extern_result(f, &v, line)?;
                        v
                    }
                    Ext::Halt => return Err(Fault::Halt),
                    // The call itself gives `unit`, whatever the host runs meanwhile.
                    Ext::Interrupts(irqs) => {
                        self.extern_result(f, &Val::Unit, line)?;
                        for irq in irqs {
                            self.interrupt(irq, line)?;
                        }
                        Val::Unit
                    }
                    Ext::Reenter(g) => {
                        self.extern_result(f, &Val::Unit, line)?;
                        self.call(&g, Vec::new(), line)?;
                        Val::Unit
                    }
                    Ext::Call { addr, args, ret } => {
                        self.extern_result(f, &ret, line)?;
                        let f = self.fn_at(addr).ok_or_else(|| {
                            rt(
                                line,
                                format!(
                                    "{addr:#x} is not the address of a function whose address the program took"
                                ),
                            )
                        })?;
                        let v = self.call(&f.name, args, line)?;
                        self.host.reentered(&v).map_err(|m| rt(line, m))?;
                        ret
                    }
                }
            }
            Op::GpuLocalId(d) | Op::GpuWorkgroupId(d) => {
                let g = self
                    .gpu
                    .as_ref()
                    .ok_or_else(|| rt(line, "gpu ids exist only inside a kernel launch"))?;
                let v = if matches!(inst.op, Op::GpuLocalId(_)) {
                    g.local[*d as usize]
                } else {
                    g.group[*d as usize]
                };
                Val::Int {
                    v: v as u64,
                    signed: false,
                    bits: 32,
                }
            }
            Op::GpuBarrier => unreachable!("handled by run_frame"),
            Op::GpuSharedAlloc(t) => {
                let key = inst
                    .dest
                    .clone()
                    .ok_or_else(|| rt(line, "gpu.shared_alloc needs a result"))?;
                if self.gpu.is_none() {
                    return Err(rt(line, "shared memory exists only inside a kernel launch"));
                }
                match self.gpu.as_ref().unwrap().shared.get(&key) {
                    Some(p) => p.clone(),
                    None => {
                        let p = self.new_obj(t, line)?;
                        self.gpu.as_mut().unwrap().shared.insert(key, p.clone());
                        p
                    }
                }
            }
            Op::BoundsCheck(i, n) => {
                self.stats.bounds_checks += 1;
                match (get(i)?, get(n)?) {
                    (Val::Int { v: i, .. }, Val::Int { v: n, .. }) => {
                        if i >= n {
                            return Err(Fault::Err(Diag::new(
                                "trap",
                                line,
                                format!("index {i} out of bounds {n}"),
                            )));
                        }
                        Val::Unit
                    }
                    _ => return Err(rt(line, "bounds.check needs integers")),
                }
            }
        })
    }
}

/// The values of a call's arguments.
fn call_args(a: &[String], env: &HashMap<&str, Val>, line: usize) -> Result<Vec<Val>, Fault> {
    a.iter()
        .map(|n| {
            env.get(n.as_str())
                .cloned()
                .ok_or_else(|| rt(line, format!("undefined value `{n}`")))
        })
        .collect()
}

/// A fault from a call to `f` at `line`. Compiler-generated functions (RFC-0007
/// `@Vec<T>.push`, …) have no source lines: a fault in one is reported at the call that
/// reached it, naming it.
fn at_call(e: Fault, f: &str, line: usize) -> Fault {
    match e {
        Fault::Err(mut d) if d.line == 0 => {
            d.line = line;
            if !d.extra.iter().any(|(k, _)| *k == "in") {
                d.extra.push(("in", f.to_string()));
            }
            Fault::Err(d)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::{Loc, Memory, Ty, USE_AFTER_RETURN, Val, with_stack_sizes};

    /// A record whose generation cannot move on is retired, never reused: a pointer of its
    /// last generation stays `use after return`, and the next object gets a new record (#211).
    #[test]
    fn a_record_at_the_last_generation_is_retired() {
        let mut m = Memory::default();
        let int = Ty::Int {
            signed: false,
            bits: 32,
        };
        let Val::Ptr {
            loc: Loc::Obj { obj, .. },
            ..
        } = m.alloc_array(int.clone(), vec![Val::Unit])
        else {
            unreachable!()
        };
        m.objs[obj].epoch = u32::MAX;
        let p = m.ptr_to(obj, std::sync::Arc::new(int.clone()));
        assert_eq!(m.read(&p, 0), Ok(Val::Unit));
        m.stack.push(obj);
        m.release(0);
        assert!(m.spare.is_empty());
        assert_eq!(m.read(&p, 0), Err(USE_AFTER_RETURN.to_string()));
        let q = m.alloc_array(int, vec![Val::Unit]);
        assert!(matches!(&q, Val::Ptr { loc: Loc::Obj { obj: o, epoch: 0, .. }, .. } if *o != obj));
        assert_eq!(m.read(&p, 0), Err(USE_AFTER_RETURN.to_string()));
        assert_eq!(m.read(&q, 0), Ok(Val::Unit));
    }

    /// The generation fits in what was padding: a slot is still 40 bytes (ADR-0042
    /// decisions 6 and 14).
    #[test]
    fn a_slot_is_40_bytes() {
        assert_eq!(std::mem::size_of::<Option<Val>>(), 40);
    }

    /// Too large for any 64-bit address space: the spawn fails.
    const HUGE: usize = 1 << 46;

    #[test]
    fn with_stack_retries_with_smaller_stacks() {
        let here = std::thread::current().id();
        let ran = with_stack_sizes([HUGE, 8 << 20], || std::thread::current().id());
        assert_ne!(ran, here);
    }

    #[test]
    fn with_stack_falls_back_to_the_calling_thread() {
        let here = std::thread::current().id();
        let ran = with_stack_sizes([HUGE, HUGE], || std::thread::current().id());
        assert_eq!(ran, here);
    }
}
