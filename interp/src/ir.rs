//! IR v0 data structures (spec/ir-v0.md sections 2-5) and the `ir::prune` pass (section 8.1).

pub mod print;
pub mod prune;

pub use prune::prune;

#[derive(Debug, Clone, PartialEq)]
pub enum Ty {
    Int {
        signed: bool,
        bits: u8,
    },
    Bool,
    /// IEEE 754 binary32 / binary64 (f16/bf16 later)
    Float {
        bits: u8,
    },
    Unit,
    Array(Box<Ty>, u64),
    /// Nominal struct: name and field types (flattened into slots like arrays).
    Struct(String, Vec<Ty>),
    Ptr {
        volatile: bool,
        pointee: Box<Ty>,
        space: Space,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Space {
    Private,
    Global,
    Shared,
    Host,
}

impl Ty {
    /// Size in bytes, used for stack bounds (E3) and by the backends; `None` when it overflows
    /// `u64` (the verifier rejects such types).
    pub fn size(&self) -> Option<u64> {
        match self {
            Ty::Int { bits, .. } => Some((*bits as u64) / 8),
            Ty::Bool => Some(1),
            Ty::Float { bits } => Some((*bits as u64) / 8),
            Ty::Unit => Some(0),
            Ty::Array(t, n) => t.size()?.checked_mul(*n),
            Ty::Struct(_, fs) => fs.iter().try_fold(0u64, |a, f| a.checked_add(f.size()?)),
            Ty::Ptr { .. } => Some(8),
        }
    }

    /// Whether this type and every type it points to have a size.
    pub fn sized(&self) -> bool {
        self.size().is_some()
            && match self {
                Ty::Array(t, _) => t.sized(),
                Ty::Struct(_, fs) => fs.iter().all(Ty::sized),
                Ty::Ptr { pointee, .. } => pointee.sized(),
                _ => true,
            }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lit {
    Int(i128),
    Bool(bool),
    /// A float literal parsed once for each width (no double rounding): (as f64, as f32).
    Float(f64, f32),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Attrs {
    pub no_heap: bool,
    pub gpu: bool,
    pub entry: bool,
    pub interrupt: Option<u32>,
    /// `handler(kernel)`: launched by the GPU host over a grid of workgroups
    pub kernel: bool,
    pub bound: Option<u32>,
    /// `cap(nonblocking)` (RFC-0003 decision 13): reaches no blocking extern. The frontend
    /// puts it on the state machines it generates for `async fn`s.
    pub nonblocking: bool,
    /// `export("sym")` (RFC-0008 9.1): a platform finds this function by the symbol `sym`,
    /// which is also its IR name (`@sym`); never mangled, unique in the program.
    pub export: Option<String>,
    /// `cap(ui_thread)` (RFC-0011 §4.8, RFC-0012 §4.7.3): an export or callback that the
    /// platform only ever calls on the UI thread, so it belongs to the main context instead of
    /// the any-thread one.
    pub ui_thread: bool,
}

impl Attrs {
    /// `gpu` implies `no_heap` (spec section 5).
    pub fn is_no_heap(&self) -> bool {
        self.no_heap || self.gpu
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Extern {
    pub name: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub attrs: Attrs,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Global {
    pub name: String,
    pub ty: Ty,
    pub init: Lit,
    /// `rodata @g: [u8; N] = b"…"`: read-only static bytes (RFC-0006 text literals). When set,
    /// `ty` is `[u8; N]` with `N` = the byte count, `init` is unused and stores are errors.
    pub bytes: Option<Vec<u8>>,
    /// `rodata @g: [T; N] = [lit, …]`: a typed read-only array (RFC-0012 section 5, `const`
    /// arrays). `T` is a scalar or an array of scalars; the literals are its scalar leaves in
    /// order. When set, `init` is unused and stores are errors, as for `bytes`.
    pub elems: Option<Vec<Lit>>,
}

impl Global {
    /// Read-only data: a byte string or a typed array (`rodata`).
    pub fn is_rodata(&self) -> bool {
        self.bytes.is_some() || self.elems.is_some()
    }

    /// The scalar type of the leaves of a typed `rodata` array (or `u8` for bytes).
    pub fn leaf_ty(&self) -> &Ty {
        let mut t = &self.ty;
        while let Ty::Array(e, _) = t {
            t = e;
        }
        t
    }

    /// The bytes of a `rodata` object in little-endian order (every target so far): the byte
    /// string itself, or each leaf at its type's size. `None` for a writable global.
    pub fn rodata_le(&self) -> Option<Vec<u8>> {
        if let Some(bs) = &self.bytes {
            return Some(bs.clone());
        }
        let t = self.leaf_ty();
        let n = t.size()? as usize;
        let mut out = Vec::new();
        for l in self.elems.as_ref()? {
            let bits: u64 = match (t, l) {
                (Ty::Float { bits: 32 }, Lit::Float(_, f)) => f.to_bits() as u64,
                (Ty::Float { .. }, Lit::Float(d, _)) => d.to_bits(),
                (_, Lit::Int(v)) => *v as u64,
                (_, Lit::Bool(b)) => *b as u64,
                (_, Lit::Float(..)) => return None,
            };
            out.extend_from_slice(&bits.to_le_bytes()[..n]);
        }
        Some(out)
    }

    /// The alignment of a `rodata` object: its element type's natural alignment (the same as a
    /// `global` of that type; RFC-0012 section 5, E10). A backend never places it lower.
    pub fn rodata_align(&self) -> u64 {
        self.leaf_ty().size().unwrap_or(1).max(1)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Func {
    pub name: String,
    pub params: Vec<(String, Ty)>,
    pub ret: Ty,
    pub attrs: Attrs,
    pub blocks: Vec<Block>,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub label: String,
    pub params: Vec<(String, Ty)>,
    pub insts: Vec<Inst>,
    pub term: Term,
    pub term_line: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Inst {
    pub dest: Option<String>,
    pub op: Op,
    pub line: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    And,
    Or,
    Xor,
    Div,
    Rem,
    Shl,
    Shr,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FOp {
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Overflow {
    Wrap,
    Trap,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Const(Ty, Lit),
    Bin(BinOp, Option<Overflow>, String, String),
    Not(String),
    Cmp(CmpOp, String, String),
    Zext(Ty, String),
    Sext(Ty, String),
    Trunc(Ty, String),
    IntToPtr(String, Ty),
    ElemAddr(String, String),
    /// Pointer to field `k` of the struct `%p` points at.
    FieldAddr(String, u32),
    CopyBytes(String, String, String),
    GlobalAddr(String),
    /// `func.addr @f`: the C-ABI code address of the exported function `@f`, as a `u64`
    /// (spec/ir-v0.md section 4). Foreign code calls it (a NativeActivity callback table);
    /// IR v0 has no `call_indirect` of it.
    FuncAddr(String),
    StackAlloc(Ty),
    HeapAlloc(Ty),
    /// `heap.alloc_n T, %n`: `%n` consecutive `T`s (RFC-0007 growable buffers); gives `ptr<T>`.
    /// Traps when the size overflows or the allocation fails (RFC-0007 F3).
    HeapAllocN(Ty, String),
    /// `heap.try_alloc_n T, %n, %dst`: like `heap.alloc_n`, but a failure (size overflow or an
    /// allocator out of memory) gives `false` and writes nothing; success stores the `ptr<T>` to
    /// `*%dst` (a `ptr<ptr<T>>`) and gives `true` (RFC-0007 F3 `try_*`).
    HeapTryAllocN(Ty, String, String),
    HeapFree(String),
    Load(String),
    Store(String, String),
    VolatileLoad(String),
    VolatileStore(String, String),
    AtomicLoad(String),
    AtomicStore(String, String),
    /// `atomic.rmw add %p, %v, order, scope`: adds `%v` to `*%p` (wrapping for integers) and
    /// gives the old value. Order and scope are kept as written (G7).
    AtomicAdd {
        ptr: String,
        val: String,
        order: String,
        scope: String,
    },
    CriticalEnter,
    CriticalExit,
    Call(String, Vec<String>),
    CallExtern(String, Vec<String>),
    BoundsCheck(String, String),
    /// GPU: this invocation's id within its workgroup / its workgroup's id, in dimension 0 or 1
    GpuLocalId(u8),
    GpuWorkgroupId(u8),
    /// GPU: wait until every invocation of the workgroup reaches this barrier (kernel body only)
    GpuBarrier,
    /// GPU: workgroup-shared memory; every invocation of a workgroup gets the same object
    GpuSharedAlloc(Ty),
    /// Float arithmetic, rounded to the operand width (no fast-math, G4)
    FBin(FOp, String, String),
    FNeg(String),
    /// Convert int<->float or float<->float; float->int truncates and traps on NaN or out of range
    FCvt(Ty, String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Term {
    Br(String, Vec<String>),
    CondBr(String, (String, Vec<String>), (String, Vec<String>)),
    /// `switch %v, ^default(args), k: ^b(args), ...`: jumps to the case whose integer
    /// literal equals `%v`, else to the default.
    Switch(
        String,
        (String, Vec<String>),
        Vec<(i128, (String, Vec<String>))>,
    ),
    Ret(Option<String>),
    /// `trap` or `trap N`: panic with an optional static `u32` code (RFC-0005 section 4.8).
    Trap(Option<u32>),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Module {
    pub externs: Vec<Extern>,
    pub globals: Vec<Global>,
    pub fns: Vec<Func>,
    /// Compiled as a C library (`front::compile_library`, RFC-0014): every extern call and
    /// every `Volatile` access was checked to be inside `unsafe`. A backend that emits a
    /// shared library for C hosts (`cg_a64::lower::lower_so`) requires it.
    ///
    /// The mark is not part of the IR text format: `parse` always gives `false`, so a module
    /// read from text cannot claim checks its source never had, and `lower_so` refuses it
    /// (fails closed). Only the frontend sets it.
    pub c_library: bool,
}

impl Module {
    pub fn func(&self, name: &str) -> Option<&Func> {
        self.fns.iter().find(|f| f.name == name)
    }
    pub fn ext(&self, name: &str) -> Option<&Extern> {
        self.externs.iter().find(|e| e.name == name)
    }
}
