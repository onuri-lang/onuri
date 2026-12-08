//! IR v0 data structures (spec/ir-v0.md sections 2-5) and the `ir::prune` pass (section 8.1).

pub mod print;
pub mod prune;
pub mod wire;

pub use prune::prune;

use std::collections::{HashMap, HashSet};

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
    /// `fnptr<(P, …) -> R>`, optionally with `, cap(no_heap)` and `, cap(ui_thread)`: the code address of a
    /// function with this signature (RFC-0011 section 4.2, IR `func.addr`, `call_indirect`).
    /// It may be null only through `fnptr.null` (the `Option<fn>` layout at a boundary).
    FnPtr(Box<FnSig>),
}

/// The signature a function pointer type carries, with its capabilities (RFC-0011 section 4.2:
/// capabilities are part of the type). Two pointer types are the same type only when all of
/// it is equal.
#[derive(Debug, Clone, PartialEq)]
pub struct FnSig {
    pub params: Vec<Ty>,
    pub ret: Ty,
    /// `cap(no_heap)`: a promise of the callee, so `no_heap` code may call through it (E1, E2).
    pub no_heap: bool,
    /// `cap(ui_thread)`: a demand of the callee (A7), so only `ui_thread` code may call
    /// through it, and a `ui_thread` function's address has only this type.
    pub ui_thread: bool,
    /// Source-only parts of the type, which the frontend uses to check it and erases before
    /// it hands the module out ([`Module::erase_source_types`]): always the default in IR.
    pub src: SrcFn,
}

/// What a source function-pointer type has beyond its IR signature (RFC-0011 section 4.2):
/// `unsafe fn`, and the source spelling of its parameter and result
/// types (`&u32` and `&mut u32` are both `ptr<u32>` in IR, but different types in source).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SrcFn {
    /// `unsafe fn(…)`: a pointer from foreign data; calling it needs `unsafe`.
    pub unsafe_fn: bool,
    /// The source spelling of the parameter and result types, `(&mut u32) -> u32`.
    pub sig: String,
}

impl Ty {
    /// Sets every [`SrcFn`] inside this type to its default (see [`Module::erase_source_types`]).
    pub fn erase_source(&mut self) {
        match self {
            Ty::FnPtr(s) => {
                s.src = SrcFn::default();
                s.params.iter_mut().for_each(Ty::erase_source);
                s.ret.erase_source();
            }
            Ty::Array(t, _) => t.erase_source(),
            Ty::Ptr { pointee, .. } => pointee.erase_source(),
            Ty::Struct(_, fs) => fs.iter_mut().for_each(Ty::erase_source),
            _ => {}
        }
    }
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
            Ty::Ptr { .. } | Ty::FnPtr(_) => Some(8),
        }
    }

    /// Whether this type holds a function pointer type at any depth (in a field, an element,
    /// a pointee or a pointer's signature).
    pub fn has_fnptr(&self) -> bool {
        match self {
            Ty::FnPtr(_) => true,
            Ty::Ptr { pointee, .. } | Ty::Array(pointee, _) => pointee.has_fnptr(),
            Ty::Struct(_, fs) => fs.iter().any(Ty::has_fnptr),
            _ => false,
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
    /// `import("lib", "sym")` on an `extern fn` (RFC-0011 §4.5, §7): the C function `sym`
    /// (the extern's own name) of the library `lib`, bound when the image is loaded
    /// (`DT_NEEDED`, `.dynsym`, PLT/GOT on `cg-a64`). Never on a function.
    pub import: Option<(String, String)>,
}

/// Whether `lib` may be the library of an `import("lib", "sym")` (RFC-0011 §4.5): a file name
/// the loader searches for, as it stands in `DT_NEEDED`. Letters, digits and `. _ + -` only,
/// not starting with `.` or `-`: a `/` would make the loader open a path instead of searching
/// its library directories, and a NUL or a space is no file name any linker writes
/// (ADR-0043 decision 3).
pub fn import_lib_ok(lib: &str) -> bool {
    !lib.is_empty()
        && lib.len() <= 255
        && !lib.starts_with(['.', '-'])
        && lib
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'+' | b'-'))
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
    /// `func.addr @f`: the code address of `@f` (spec/ir-v0.md section 4). For a function that
    /// is not exported it is a `fnptr` of `@f`'s signature and capabilities (RFC-0011 section
    /// 4.2), called with `call_indirect`. For an exported function it is still the interim
    /// `u64` of RFC-0014 (ADR-0014), which only foreign code calls; [`Module::func_addr_ty`].
    FuncAddr(String),
    /// `fnptr.null T`: the null function pointer of the `fnptr` type `T`, for the `Option<fn>`
    /// layout at a boundary (RFC-0011 section 7). Only frontend-generated code makes one.
    FnPtrNull(Ty),
    /// `fnptr.is_null %p`: whether `%p` is null (a `bool`).
    FnPtrIsNull(String),
    /// `call_indirect %p(args)`: calls the function `%p` points at, with the C ABI (RFC-0011
    /// section 4.2). The arguments and result follow `%p`'s `fnptr` type.
    CallIndirect(String, Vec<String>),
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
    /// The frontend generated this module's std collection functions (`@Vec<T>.m`,
    /// `@Map<K, V>.m`, their drop glue: `front::colls`). The interpreter's meter charges
    /// those a fixed cost per call instead of their instructions (ADR-0020 decision 6), and
    /// only in such a module: like `c_library`, the mark is not part of the IR text format,
    /// so a function of IR text that merely has such a name is metered like any other
    /// (ADR-0042 decision 7).
    pub std_colls: bool,
    /// Struct definitions by name (ADR-0038 decision 8): the field list of a struct that
    /// the module may name without fields (`Ty::Struct(name, [])`, a class object behind a
    /// class value) even where no type in the module writes the fields. A struct name has
    /// one field list in a module: `check::verify` rejects a second definition of a name and
    /// a type that writes other fields for it. See [`Module::structs`].
    ///
    /// Like struct types themselves, the definitions have no text form yet: `parse` gives
    /// none, and `ir::prune` keeps them all.
    pub struct_defs: Vec<(String, Vec<Ty>)>,
}

impl Func {
    /// [`Module::erase_source_types`] for one function.
    pub fn erase_source_types(&mut self) {
        self.params.iter_mut().for_each(|(_, t)| t.erase_source());
        self.ret.erase_source();
        for b in &mut self.blocks {
            b.params.iter_mut().for_each(|(_, t)| t.erase_source());
            for i in &mut b.insts {
                match &mut i.op {
                    Op::Const(t, _)
                    | Op::Zext(t, _)
                    | Op::Sext(t, _)
                    | Op::Trunc(t, _)
                    | Op::IntToPtr(_, t)
                    | Op::FnPtrNull(t)
                    | Op::StackAlloc(t)
                    | Op::HeapAlloc(t)
                    | Op::HeapAllocN(t, _)
                    | Op::HeapTryAllocN(t, ..)
                    | Op::GpuSharedAlloc(t)
                    | Op::FCvt(t, _) => t.erase_source(),
                    _ => {}
                }
            }
        }
    }

    /// The signature a `fnptr` to this function has (RFC-0011 section 4.2).
    pub fn sig(&self) -> FnSig {
        FnSig {
            params: self.params.iter().map(|(_, t)| t.clone()).collect(),
            ret: self.ret.clone(),
            no_heap: self.attrs.is_no_heap(),
            ui_thread: self.attrs.ui_thread,
            src: SrcFn::default(),
        }
    }
}

/// The struct types of a module by name (ADR-0038 decision 8): a struct name has one field
/// list in a module, and a struct written with no fields (`Ty::Struct(name, [])`) names that
/// one definition (a class object, whose type may refer to itself). The definition is the
/// module's own ([`Module::struct_defs`]) or, without one, the first type in the module that
/// writes the name with fields. `check::verify` rejects a module that gives one name two
/// different field lists, so the first one is the one.
#[derive(Debug, Default)]
pub struct Structs<'m> {
    defs: HashMap<&'m str, &'m [Ty]>,
    /// The names whose definition holds a function pointer type at any depth, through other
    /// names too: computed once, without recursion over names ([`Structs::has_fnptr`], #220).
    fnptr: HashSet<&'m str>,
}

/// Calls `name` on every struct written by name only inside `t`, and returns whether `t`
/// holds a function pointer type outside them (the written type only, no definition).
fn scan_written<'t>(t: &'t Ty, mut name: impl FnMut(&'t str)) -> bool {
    let mut fnptr = false;
    let mut stack = vec![t];
    while let Some(t) = stack.pop() {
        match t {
            Ty::FnPtr(_) => fnptr = true,
            Ty::Ptr { pointee: e, .. } | Ty::Array(e, _) => stack.push(e),
            Ty::Struct(n, fs) if fs.is_empty() => name(n),
            Ty::Struct(_, fs) => stack.extend(fs),
            _ => {}
        }
    }
    fnptr
}

impl<'m> Structs<'m> {
    /// The field list the module gives the struct `name`, when it writes one with fields.
    pub fn defined(&self, name: &str) -> Option<&'m [Ty]> {
        self.defs.get(name).copied()
    }

    /// The fields of the struct type `Struct(name, fs)`: `fs` itself, or for the name-only
    /// spelling the module's definition (none when the module has none: an empty struct).
    pub fn fields<'a>(&self, name: &str, fs: &'a [Ty]) -> &'a [Ty]
    where
        'm: 'a,
    {
        if fs.is_empty() {
            self.defined(name).unwrap_or(fs)
        } else {
            fs
        }
    }

    /// Whether `t`, or a type inside it at any depth (a field, an element, a pointee, a
    /// function pointer's signature), satisfies `f`, looking through a struct written by name
    /// only into its definition (each name once, so a struct that points at itself ends). A
    /// worklist, not recursion over names: a long chain of names cannot overflow the stack.
    pub fn any_inside(&self, t: &Ty, f: &impl Fn(&Ty) -> bool) -> bool {
        let mut seen: HashSet<&str> = HashSet::new();
        let mut stack = vec![t];
        while let Some(t) = stack.pop() {
            if f(t) {
                return true;
            }
            match t {
                Ty::Ptr { pointee: e, .. } | Ty::Array(e, _) => stack.push(e),
                Ty::Struct(n, fs) if fs.is_empty() => {
                    if seen.insert(n.as_str())
                        && let Some(fs) = self.defined(n)
                    {
                        stack.extend(fs);
                    }
                }
                Ty::Struct(_, fs) => stack.extend(fs),
                Ty::FnPtr(s) => stack.extend(s.params.iter().chain([&s.ret])),
                _ => {}
            }
        }
        false
    }

    /// [`Ty::has_fnptr`] that also looks through a struct written by name only: a function
    /// pointer field of its definition counts (ADR-0038 decision 8). Walks only the written
    /// type; a name is looked up in the set [`Module::structs`] computed once (#220).
    pub fn has_fnptr(&self, t: &Ty) -> bool {
        let mut named = false;
        scan_written(t, |n| named |= self.fnptr.contains(n)) || named
    }

    /// Fills [`Structs::fnptr`] from the definitions: the names whose own fields hold a
    /// function pointer, then, backwards along "is named inside the definition of", every
    /// name that reaches one of them. Linear in the size of the definitions.
    fn close_fnptr(&mut self) {
        let mut users: HashMap<&'m str, Vec<&'m str>> = HashMap::new();
        let mut work = Vec::new();
        for (&n, &fs) in &self.defs {
            let mut direct = false;
            for f in fs {
                direct |= scan_written(f, |inner| users.entry(inner).or_default().push(n));
            }
            if direct {
                work.push(n);
            }
        }
        while let Some(n) = work.pop() {
            if self.fnptr.insert(n) {
                work.extend(users.get(n).into_iter().flatten().copied());
            }
        }
    }

    /// The fields of the struct `t` points at, resolved as [`Structs::fields`]; `None` when
    /// `t` is not a pointer to a struct.
    pub fn pointee_fields<'a>(&self, t: &'a Ty) -> Option<&'a [Ty]>
    where
        'm: 'a,
    {
        match t {
            Ty::Ptr { pointee, .. } => match &**pointee {
                Ty::Struct(n, fs) => Some(self.fields(n, fs)),
                _ => None,
            },
            _ => None,
        }
    }
}

impl Module {
    /// Calls `f` on every type the module writes (signatures, globals, block parameters and
    /// the type operands of instructions), not on the types nested inside them.
    pub fn each_ty<'m>(&'m self, mut f: impl FnMut(&'m Ty)) {
        for e in &self.externs {
            e.params.iter().for_each(&mut f);
            f(&e.ret);
        }
        for g in &self.globals {
            f(&g.ty);
        }
        for g in &self.fns {
            g.params.iter().for_each(|(_, t)| f(t));
            f(&g.ret);
            for b in &g.blocks {
                b.params.iter().for_each(|(_, t)| f(t));
                for i in &b.insts {
                    match &i.op {
                        Op::Const(t, _)
                        | Op::Zext(t, _)
                        | Op::Sext(t, _)
                        | Op::Trunc(t, _)
                        | Op::IntToPtr(_, t)
                        | Op::FnPtrNull(t)
                        | Op::StackAlloc(t)
                        | Op::HeapAlloc(t)
                        | Op::HeapAllocN(t, _)
                        | Op::HeapTryAllocN(t, ..)
                        | Op::GpuSharedAlloc(t)
                        | Op::FCvt(t, _) => f(t),
                        _ => {}
                    }
                }
            }
        }
    }

    /// The module's struct definitions: for each struct name, its entry in
    /// [`Module::struct_defs`], else the first field list a type writes for it (see
    /// [`Structs`]).
    pub fn structs(&self) -> Structs<'_> {
        fn walk<'m>(t: &'m Ty, s: &mut Structs<'m>) {
            match t {
                Ty::Struct(n, fs) => {
                    if !fs.is_empty() {
                        s.defs.entry(n.as_str()).or_insert(fs.as_slice());
                    }
                    fs.iter().for_each(|f| walk(f, s));
                }
                Ty::Array(e, _) => walk(e, s),
                Ty::Ptr { pointee, .. } => walk(pointee, s),
                Ty::FnPtr(sig) => {
                    sig.params.iter().for_each(|p| walk(p, s));
                    walk(&sig.ret, s);
                }
                _ => {}
            }
        }
        let mut s = Structs::default();
        for (n, fs) in &self.struct_defs {
            if !fs.is_empty() {
                s.defs.entry(n.as_str()).or_insert(fs.as_slice());
            }
        }
        for (_, fs) in &self.struct_defs {
            fs.iter().for_each(|f| walk(f, &mut s));
        }
        self.each_ty(|t| walk(t, &mut s));
        s.close_fnptr();
        s
    }

    /// Erases the source-only parts of every function-pointer type in the module ([`SrcFn`]):
    /// the frontend calls it last, so IR types are only what the IR text format can say.
    pub fn erase_source_types(&mut self) {
        for e in &mut self.externs {
            e.params.iter_mut().for_each(Ty::erase_source);
            e.ret.erase_source();
        }
        for g in &mut self.globals {
            g.ty.erase_source();
        }
        for (_, fs) in &mut self.struct_defs {
            fs.iter_mut().for_each(Ty::erase_source);
        }
        self.fns.iter_mut().for_each(Func::erase_source_types);
    }

    /// The type of `func.addr @f`, or `None` when `@f` is not a function of the module: the
    /// interim `u64` of RFC-0014 for an exported function (removed when the frontend's
    /// function pointers replace `export_addr`, RFC-0014 section 5), a `fnptr` of `@f`'s
    /// signature for any other.
    pub fn func_addr_ty(&self, f: &str) -> Option<Ty> {
        let g = self.func(f)?;
        Some(if g.attrs.export.is_some() {
            Ty::Int {
                signed: false,
                bits: 64,
            }
        } else {
            Ty::FnPtr(Box::new(g.sig()))
        })
    }

    /// Every function that `call_indirect` may reach: the targets of `func.addr` of a
    /// non-exported function, in module order (each once).
    pub fn address_taken(&self) -> Vec<&Func> {
        let named: std::collections::HashSet<&str> = self
            .fns
            .iter()
            .flat_map(|f| &f.blocks)
            .flat_map(|b| &b.insts)
            .filter_map(|i| match &i.op {
                Op::FuncAddr(g) => Some(g.as_str()),
                _ => None,
            })
            .collect();
        self.fns
            .iter()
            .filter(|f| named.contains(f.name.as_str()) && f.attrs.export.is_none())
            .collect()
    }

    /// The first `import("lib", "sym")` extern of the module, as (extern, library). A backend
    /// whose images have no dynamic imports (`cg-x64` and `cg-thumb`, RFC-0011 sections 4.10
    /// and 7; a static `cg-a64` executable) rejects the module with `unsupported_target`
    /// naming it, on the module as written (spec/ir-v0.md section 8.1).
    pub fn import_use(&self) -> Option<(&str, &str)> {
        self.externs.iter().find_map(|e| {
            e.attrs
                .import
                .as_ref()
                .map(|(lib, _)| (e.name.as_str(), lib.as_str()))
        })
    }

    /// The first use of RFC-0011's function-pointer IR in the module, as (item, line,
    /// instruction): `func.addr`, `call_indirect`, `fnptr.null` or `fnptr.is_null`, else a
    /// `fnptr` type anywhere (`"fnptr"`). A backend that does not implement them (`cg-x64` and
    /// `cg-thumb` in stage 2, RFC-0011 section 4.2) rejects the module with
    /// `unsupported_target` naming it, before lowering anything.
    pub fn fnptr_use(&self) -> Option<(String, usize, &'static str)> {
        let st = self.structs();
        let has = |t: &Ty| st.has_fnptr(t);
        for f in &self.fns {
            for i in f.blocks.iter().flat_map(|b| &b.insts) {
                let what = match &i.op {
                    Op::FuncAddr(_) => "func.addr",
                    Op::CallIndirect(..) => "call_indirect",
                    Op::FnPtrNull(_) => "fnptr.null",
                    Op::FnPtrIsNull(_) => "fnptr.is_null",
                    _ => continue,
                };
                return Some((f.name.clone(), i.line, what));
            }
        }
        for g in &self.globals {
            if has(&g.ty) {
                return Some((g.name.clone(), 0, "fnptr"));
            }
        }
        for e in &self.externs {
            if e.params.iter().chain([&e.ret]).any(has) {
                return Some((e.name.clone(), 0, "fnptr"));
            }
        }
        for f in &self.fns {
            let found = |line, what| Some((f.name.clone(), line, what));
            if f.params.iter().map(|p| &p.1).chain([&f.ret]).any(has) {
                return found(f.line, "fnptr");
            }
            for b in &f.blocks {
                if b.params.iter().any(|p| has(&p.1)) {
                    return found(b.term_line, "fnptr");
                }
                for i in &b.insts {
                    let what = match &i.op {
                        Op::Const(t, _)
                        | Op::IntToPtr(_, t)
                        | Op::StackAlloc(t)
                        | Op::HeapAlloc(t)
                        | Op::HeapAllocN(t, _)
                        | Op::HeapTryAllocN(t, _, _)
                        | Op::GpuSharedAlloc(t)
                            if has(t) =>
                        {
                            "fnptr"
                        }
                        _ => continue,
                    };
                    return found(i.line, what);
                }
            }
        }
        None
    }

    /// The first function named `name`. O(1) inside [`Module::with_index`] of this module, a
    /// linear search otherwise; the answer is the same.
    pub fn func(&self, name: &str) -> Option<&Func> {
        let f = indexed(
            self,
            &self.fns,
            |ix| ix.fns.get(name).copied(),
            |f| f.name == name,
        );
        debug_assert!(same(f, self.fns.iter().find(|f| f.name == name)));
        f
    }
    /// The first extern named `name`; indexed like [`Module::func`].
    pub fn ext(&self, name: &str) -> Option<&Extern> {
        let e = indexed(
            self,
            &self.externs,
            |ix| ix.exts.get(name).copied(),
            |e| e.name == name,
        );
        debug_assert!(same(e, self.externs.iter().find(|e| e.name == name)));
        e
    }

    /// Runs `f` with [`Module::func`] and [`Module::ext`] of this module O(1) on this thread
    /// (issue #218: the verifier looks a callee up at every call, which made it quadratic in
    /// the number of functions). The index is built once, here, and dropped when `f` returns
    /// or unwinds. It cannot go stale: `self` stays borrowed for the whole call, so nothing
    /// changes the module while the index exists, and no handle to the index is given out,
    /// so it cannot outlive the call (a guard that could be leaked would leave an index
    /// behind for a module changed, or a new one put at the same address, later). Inside a
    /// call for the same module, a nested call builds nothing.
    pub fn with_index<R>(&self, f: impl FnOnce() -> R) -> R {
        /// Closes the indexes opened above `depth` when the call ends, also on unwind.
        struct Close(usize);
        impl Drop for Close {
            fn drop(&mut self) {
                INDEXES.with(|s| s.borrow_mut().truncate(self.0));
            }
        }
        let _close = INDEXES.with(|s| {
            let mut s = s.borrow_mut();
            let depth = s.len();
            if !s.iter().any(|ix| ix.of(self)) {
                // The first item of a name wins, as in the linear search.
                fn first<'a>(names: impl Iterator<Item = &'a str>) -> HashMap<Box<str>, usize> {
                    let mut m = HashMap::new();
                    for (k, n) in names.enumerate() {
                        m.entry(n.into()).or_insert(k);
                    }
                    m
                }
                s.push(FnIndex {
                    module: self,
                    fns_at: (self.fns.as_ptr(), self.fns.len()),
                    exts_at: (self.externs.as_ptr(), self.externs.len()),
                    fns: first(self.fns.iter().map(|f| f.name.as_str())),
                    exts: first(self.externs.iter().map(|e| e.name.as_str())),
                });
            }
            Close(depth)
        });
        f()
    }
}

/// Whether two lookups found the same item (or both nothing).
fn same<T>(a: Option<&T>, b: Option<&T>) -> bool {
    a.map(std::ptr::from_ref) == b.map(std::ptr::from_ref)
}

/// The name index of one module, open during its [`Module::with_index`] call.
struct FnIndex {
    module: *const Module,
    /// Where the module's lists were when the index was built: a second, cheap check that
    /// the index matches `module` as it is now (the call's borrow already guarantees it).
    fns_at: (*const Func, usize),
    exts_at: (*const Extern, usize),
    fns: HashMap<Box<str>, usize>,
    exts: HashMap<Box<str>, usize>,
}

impl FnIndex {
    fn of(&self, m: &Module) -> bool {
        std::ptr::eq(self.module, m)
            && self.fns_at == (m.fns.as_ptr(), m.fns.len())
            && self.exts_at == (m.externs.as_ptr(), m.externs.len())
    }
}

thread_local! {
    static INDEXES: std::cell::RefCell<Vec<FnIndex>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The first item of `items` that `is` holds for: from the open index of `m` (`get`) when
/// there is one, else by a linear search. A hit whose item does not hold `is` (an index that
/// does not match the list, which [`Module::with_index`] rules out) falls back to the search.
fn indexed<'a, T>(
    m: &Module,
    items: &'a [T],
    get: impl FnOnce(&FnIndex) -> Option<usize>,
    is: impl Fn(&T) -> bool,
) -> Option<&'a T> {
    match INDEXES.with(|s| s.borrow().iter().rev().find(|ix| ix.of(m)).map(get)) {
        Some(None) => None,
        Some(Some(k)) if items.get(k).is_some_and(&is) => items.get(k),
        _ => items.iter().find(|x| is(x)),
    }
}
