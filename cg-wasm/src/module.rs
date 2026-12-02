//! The module: index spaces, sections and the binary writer (core spec 5.5).

use crate::func::{Body, FuncBuilder, encode_body};
use crate::types::{
    FuncType, GlobalType, Limits, MAX_PAGES, MemoryType, RefType, TableType, ValType,
};
use crate::{Error, Feature, leb128};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};

macro_rules! index {
    ($($(#[$doc:meta])* $name:ident),*) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub u32);
    )*};
}

index! {
    /// An index into the type section.
    TypeIdx,
    /// An index into the function index space (imports first).
    FuncIdx,
    /// An index into the table index space (imports first).
    TableIdx,
    /// An index into the global index space (imports first).
    GlobalIdx,
    /// An index into the element segments.
    ElemIdx,
    /// An index into the data segments.
    DataIdx,
    /// An index into a function's locals (parameters first).
    LocalIdx
}

/// A constant expression: a global initializer or a segment offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ConstExpr {
    I32(i32),
    I64(i64),
    F32(f32),
    F64(f64),
    /// Only an imported, immutable global (Wasm 2.0 rule; no extended-const).
    GlobalGet(GlobalIdx),
    RefNull(RefType),
    RefFunc(FuncIdx),
}

impl ConstExpr {
    fn encode(&self, out: &mut Vec<u8>) {
        match *self {
            ConstExpr::I32(v) => {
                out.push(0x41);
                leb128::write_i32(out, v);
            }
            ConstExpr::I64(v) => {
                out.push(0x42);
                leb128::write_i64(out, v);
            }
            ConstExpr::F32(v) => {
                out.push(0x43);
                out.extend_from_slice(&v.to_bits().to_le_bytes());
            }
            ConstExpr::F64(v) => {
                out.push(0x44);
                out.extend_from_slice(&v.to_bits().to_le_bytes());
            }
            ConstExpr::GlobalGet(g) => {
                out.push(0x23);
                leb128::write_u32(out, g.0);
            }
            ConstExpr::RefNull(t) => {
                out.push(0xd0);
                out.push(t.byte());
            }
            ConstExpr::RefFunc(f) => {
                out.push(0xd2);
                leb128::write_u32(out, f.0);
            }
        }
        out.push(0x0b);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ImportKind {
    Func(TypeIdx),
    Table(TableType),
    Memory(MemoryType),
    Global(GlobalType),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Import {
    pub module: String,
    pub name: String,
    pub kind: ImportKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportKind {
    Func(FuncIdx),
    Table(TableIdx),
    Memory,
    Global(GlobalIdx),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Export {
    pub name: String,
    pub kind: ExportKind,
}

/// Where an element segment goes. Elements are function indices (`funcref`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ElemMode {
    /// Copied into `table` at `offset` when the module is instantiated.
    Active { table: TableIdx, offset: ConstExpr },
    /// Used by `table.init` (bulk memory).
    Passive,
    /// Only declares functions for `ref.func` (reference types).
    Declarative,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ElemSegment {
    pub mode: ElemMode,
    pub funcs: Vec<FuncIdx>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DataMode {
    /// Copied into memory 0 at `offset` when the module is instantiated.
    Active { offset: ConstExpr },
    /// Used by `memory.init` (bulk memory).
    Passive,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DataSegment {
    pub mode: DataMode,
    pub bytes: Vec<u8>,
}

/// A Wasm module under construction. Indices are handed out as items are
/// added and never change, so a [`FuncBuilder`] can check every index it
/// sees against the module as it is at that point.
#[derive(Clone, Debug)]
pub struct Module {
    types: Vec<FuncType>,
    imports: Vec<Import>,
    /// Type of every function, imports first.
    funcs: Vec<TypeIdx>,
    imported_funcs: u32,
    /// One per defined function.
    bodies: Vec<Option<Body>>,
    tables: Vec<TableType>,
    imported_tables: u32,
    memory: Option<(MemoryType, bool)>,
    globals: Vec<GlobalType>,
    imported_globals: u32,
    global_inits: Vec<ConstExpr>,
    exports: Vec<Export>,
    start: Option<FuncIdx>,
    elems: Vec<ElemSegment>,
    datas: Vec<DataSegment>,
    module_name: Option<String>,
    func_names: BTreeMap<u32, String>,
    local_names: BTreeMap<u32, BTreeMap<u32, String>>,
    customs: Vec<(String, Vec<u8>)>,
    /// Identifies the module a [`Body`] was checked against.
    id: ModuleId,
}

static NEXT_MODULE_ID: AtomicU64 = AtomicU64::new(1);

/// A module's identity. A clone gets a fresh one, so a body checked against
/// one copy cannot be installed in another that may have diverged.
#[derive(Debug)]
struct ModuleId(u64);

impl ModuleId {
    fn fresh() -> ModuleId {
        ModuleId(NEXT_MODULE_ID.fetch_add(1, Ordering::Relaxed))
    }
}

impl Clone for ModuleId {
    fn clone(&self) -> ModuleId {
        ModuleId::fresh()
    }
}

/// Implementation limits of V8 (`src/wasm/wasm-limits.h`), the engine of
/// Node.js, the gating runtime (W10). A module over any of them fails to
/// compile on Node, so the writer rejects it when the item is added.
pub mod limits {
    pub const TYPES: usize = 1_000_000;
    pub const FUNCTIONS: usize = 1_000_000;
    pub const IMPORTS: usize = 100_000;
    pub const EXPORTS: usize = 100_000;
    pub const GLOBALS: usize = 1_000_000;
    pub const TABLES: usize = 100_000;
    pub const DATA_SEGMENTS: usize = 100_000;
    /// Initial or maximum size of a table, in elements.
    pub const TABLE_SIZE: u32 = 10_000_000;
    /// Initial or maximum size of a 32-bit memory, in 64 KiB pages (4 GiB).
    pub const MEMORY_PAGES: u32 = 65_536;
    /// Locals of one function, parameters included.
    pub const LOCALS: usize = 50_000;
    pub const PARAMS: usize = 1_000;
    pub const RESULTS: usize = 1_000;
    /// Bytes of one function body.
    pub const BODY_BYTES: usize = 7_654_321;
    /// Elements of one element segment.
    pub const SEGMENT_ELEMS: usize = 10_000_000;
    /// Bytes of one string (names).
    pub const STRING_BYTES: usize = 100_000;
    /// Targets of one `br_table`.
    pub const BR_TABLE_TARGETS: usize = 65_520;
}

fn cap(what: &str, n: usize, max: usize) -> Result<(), Error> {
    if n >= max {
        return err(format!(
            "{what}: more than {max}, the V8 limit Node.js enforces (W10)"
        ));
    }
    Ok(())
}

fn check_name(what: &str, s: &str) -> Result<(), Error> {
    if s.len() > limits::STRING_BYTES {
        return err(format!(
            "{what}: a name of {} bytes exceeds V8's {} (W10)",
            s.len(),
            limits::STRING_BYTES
        ));
    }
    Ok(())
}

impl Default for Module {
    fn default() -> Module {
        Module {
            types: vec![],
            imports: vec![],
            funcs: vec![],
            imported_funcs: 0,
            bodies: vec![],
            tables: vec![],
            imported_tables: 0,
            memory: None,
            globals: vec![],
            imported_globals: 0,
            global_inits: vec![],
            exports: vec![],
            start: None,
            elems: vec![],
            datas: vec![],
            module_name: None,
            func_names: BTreeMap::new(),
            local_names: BTreeMap::new(),
            customs: vec![],
            id: ModuleId::fresh(),
        }
    }
}

fn err<T>(msg: impl Into<String>) -> Result<T, Error> {
    Err(Error::new(msg.into()))
}

fn check_limits(what: &str, l: Limits, cap: u32) -> Result<(), Error> {
    if l.min > cap || l.max.is_some_and(|m| m > cap) {
        return err(format!("{what}: limits {l:?} exceed {cap}"));
    }
    if l.max.is_some_and(|m| m < l.min) {
        return err(format!(
            "{what}: maximum {:?} below minimum {}",
            l.max, l.min
        ));
    }
    Ok(())
}

impl Module {
    pub fn new() -> Module {
        Module::default()
    }

    // ---- queries used by the function builder ----

    pub fn types(&self) -> &[FuncType] {
        &self.types
    }

    pub fn func_type(&self, f: FuncIdx) -> Option<&FuncType> {
        self.funcs
            .get(f.0 as usize)
            .map(|t| &self.types[t.0 as usize])
    }

    pub fn table_type(&self, x: u32) -> Option<TableType> {
        self.tables.get(x as usize).copied()
    }

    pub fn global_type(&self, x: u32) -> Option<GlobalType> {
        self.globals.get(x as usize).copied()
    }

    pub fn has_memory(&self) -> bool {
        self.memory.is_some()
    }

    pub fn elem_count(&self) -> usize {
        self.elems.len()
    }

    pub fn data_count(&self) -> usize {
        self.datas.len()
    }

    /// Whether the module has a start function (W2: a module that uses no
    /// runtime feature must not).
    pub fn has_start(&self) -> bool {
        self.start.is_some()
    }

    // ---- types ----

    /// Adds a function type, or returns the index of an equal one.
    pub fn add_type(&mut self, ty: FuncType) -> Result<TypeIdx, Error> {
        if ty.results.len() > 1 {
            return err(format!(
                "function type with {} results: multi-value is not emitted (W10 list)",
                ty.results.len()
            ));
        }
        if let Some(i) = self.types.iter().position(|t| *t == ty) {
            return Ok(TypeIdx(i as u32));
        }
        if ty.params.len() > limits::PARAMS {
            return err(format!(
                "function type with {} parameters exceeds V8's {} (W10)",
                ty.params.len(),
                limits::PARAMS
            ));
        }
        cap("types", self.types.len(), limits::TYPES)?;
        self.types.push(ty);
        Ok(TypeIdx(self.types.len() as u32 - 1))
    }

    // ---- imports (must come before definitions of the same kind) ----

    /// Checks the import count and names before an import is added.
    fn check_import(&self, module: &str, name: &str) -> Result<(), Error> {
        cap("imports", self.imports.len(), limits::IMPORTS)?;
        check_name("import module name", module)?;
        check_name("import name", name)
    }

    fn import(&mut self, module: &str, name: &str, kind: ImportKind) {
        self.imports.push(Import {
            module: module.into(),
            name: name.into(),
            kind,
        });
    }

    fn check_table(&self, ty: &TableType) -> Result<(), Error> {
        cap("tables", self.tables.len(), limits::TABLES)?;
        check_limits("table", ty.limits, limits::TABLE_SIZE)
    }

    pub fn import_func(
        &mut self,
        module: &str,
        name: &str,
        ty: FuncType,
    ) -> Result<FuncIdx, Error> {
        if self.funcs.len() as u32 != self.imported_funcs {
            return err(format!(
                "import of function {module}.{name} after a defined function"
            ));
        }
        self.check_import(module, name)?;
        cap("functions", self.funcs.len(), limits::FUNCTIONS)?;
        let t = self.add_type(ty)?;
        self.import(module, name, ImportKind::Func(t));
        self.funcs.push(t);
        self.imported_funcs += 1;
        Ok(FuncIdx(self.funcs.len() as u32 - 1))
    }

    pub fn import_table(
        &mut self,
        module: &str,
        name: &str,
        ty: TableType,
    ) -> Result<TableIdx, Error> {
        if self.tables.len() as u32 != self.imported_tables {
            return err(format!(
                "import of table {module}.{name} after a defined table"
            ));
        }
        self.check_import(module, name)?;
        self.check_table(&ty)?;
        self.import(module, name, ImportKind::Table(ty));
        self.tables.push(ty);
        self.imported_tables += 1;
        Ok(TableIdx(self.tables.len() as u32 - 1))
    }

    pub fn import_memory(&mut self, module: &str, name: &str, ty: MemoryType) -> Result<(), Error> {
        if self.memory.is_some() {
            return err("a second memory: multi-memory is not emitted (W10 list)");
        }
        self.check_import(module, name)?;
        check_limits("memory", ty.limits, MAX_PAGES.min(limits::MEMORY_PAGES))?;
        self.import(module, name, ImportKind::Memory(ty));
        self.memory = Some((ty, true));
        Ok(())
    }

    pub fn import_global(
        &mut self,
        module: &str,
        name: &str,
        ty: GlobalType,
    ) -> Result<GlobalIdx, Error> {
        if self.globals.len() as u32 != self.imported_globals {
            return err(format!(
                "import of global {module}.{name} after a defined global"
            ));
        }
        self.check_import(module, name)?;
        cap("globals", self.globals.len(), limits::GLOBALS)?;
        self.import(module, name, ImportKind::Global(ty));
        self.globals.push(ty);
        self.imported_globals += 1;
        Ok(GlobalIdx(self.globals.len() as u32 - 1))
    }

    // ---- definitions ----

    /// Declares a function defined in this module; give it a body with
    /// [`Self::func`] and [`Self::set_body`] before [`Self::encode`].
    pub fn declare_func(&mut self, ty: FuncType) -> Result<FuncIdx, Error> {
        cap("functions", self.funcs.len(), limits::FUNCTIONS)?;
        let t = self.add_type(ty)?;
        self.funcs.push(t);
        self.bodies.push(None);
        Ok(FuncIdx(self.funcs.len() as u32 - 1))
    }

    /// A builder for the body of defined function `f`.
    pub fn func(&self, f: FuncIdx) -> Result<FuncBuilder<'_>, Error> {
        if f.0 < self.imported_funcs {
            return err(format!("function {} is imported and has no body", f.0));
        }
        let ty = self
            .func_type(f)
            .ok_or_else(|| Error::new(format!("no function {}", f.0)))?
            .clone();
        Ok(FuncBuilder::new(self, f, ty))
    }

    /// Declares a function and builds its body in one step. If `build`
    /// fails, the function stays declared without a body and
    /// [`Self::encode`] reports it.
    pub fn define(
        &mut self,
        ty: FuncType,
        build: impl FnOnce(&mut FuncBuilder<'_>) -> Result<(), Error>,
    ) -> Result<FuncIdx, Error> {
        let f = self.declare_func(ty)?;
        let body = {
            let mut b = self.func(f)?;
            build(&mut b)?;
            b.finish()?
        };
        self.set_body(body)?;
        Ok(f)
    }

    pub(crate) fn id(&self) -> u64 {
        self.id.0
    }

    /// Installs a body built by [`Self::func`] on this module. A body built
    /// against another module, a clone of this one included, is rejected.
    pub fn set_body(&mut self, b: Body) -> Result<(), Error> {
        if b.module != self.id.0 {
            return err("a body checked against another module (or a clone of this one)");
        }
        let i = match b.func.0.checked_sub(self.imported_funcs) {
            Some(i) if (i as usize) < self.bodies.len() => i as usize,
            _ => return err(format!("function {} is not defined here", b.func.0)),
        };
        if self.bodies[i].is_some() {
            return err(format!("function {} already has a body", b.func.0));
        }
        self.bodies[i] = Some(b);
        Ok(())
    }

    pub fn add_table(&mut self, ty: TableType) -> Result<TableIdx, Error> {
        self.check_table(&ty)?;
        self.tables.push(ty);
        Ok(TableIdx(self.tables.len() as u32 - 1))
    }

    pub fn add_memory(&mut self, ty: MemoryType) -> Result<(), Error> {
        if self.memory.is_some() {
            return err("a second memory: multi-memory is not emitted (W10 list)");
        }
        check_limits("memory", ty.limits, MAX_PAGES.min(limits::MEMORY_PAGES))?;
        self.memory = Some((ty, false));
        Ok(())
    }

    fn const_type(&self, e: &ConstExpr) -> Result<ValType, Error> {
        Ok(match *e {
            ConstExpr::I32(_) => ValType::I32,
            ConstExpr::I64(_) => ValType::I64,
            ConstExpr::F32(_) => ValType::F32,
            ConstExpr::F64(_) => ValType::F64,
            ConstExpr::RefNull(t) => ValType::Ref(t),
            ConstExpr::RefFunc(f) => {
                if self.func_type(f).is_none() {
                    return err(format!("constant ref.func of missing function {}", f.0));
                }
                ValType::FUNCREF
            }
            ConstExpr::GlobalGet(g) => {
                if g.0 >= self.imported_globals {
                    return err(format!(
                        "constant global.get {}: only imported globals",
                        g.0
                    ));
                }
                let t = self.globals[g.0 as usize];
                if t.mutable {
                    return err(format!(
                        "constant global.get {}: the global is mutable",
                        g.0
                    ));
                }
                t.val
            }
        })
    }

    pub fn add_global(&mut self, ty: GlobalType, init: ConstExpr) -> Result<GlobalIdx, Error> {
        let t = self.const_type(&init)?;
        if t != ty.val {
            return err(format!("global of type {} initialized with {t}", ty.val));
        }
        cap("globals", self.globals.len(), limits::GLOBALS)?;
        self.globals.push(ty);
        self.global_inits.push(init);
        Ok(GlobalIdx(self.globals.len() as u32 - 1))
    }

    pub fn export(&mut self, name: &str, kind: ExportKind) -> Result<(), Error> {
        if self.exports.iter().any(|e| e.name == name) {
            return err(format!("duplicate export name {name:?}"));
        }
        cap("exports", self.exports.len(), limits::EXPORTS)?;
        check_name("export name", name)?;
        let ok = match kind {
            ExportKind::Func(f) => self.func_type(f).is_some(),
            ExportKind::Table(t) => (t.0 as usize) < self.tables.len(),
            ExportKind::Memory => self.memory.is_some(),
            ExportKind::Global(g) => (g.0 as usize) < self.globals.len(),
        };
        if !ok {
            return err(format!("export {name:?} of a missing item {kind:?}"));
        }
        self.exports.push(Export {
            name: name.into(),
            kind,
        });
        Ok(())
    }

    /// Sets the start function. W2: a module that uses no runtime feature
    /// has no start function, and nothing in stage 2 sets one; this exists
    /// so that the writer covers the whole format, and [`Self::has_start`]
    /// lets a test check that it stayed unused.
    pub fn set_start(&mut self, f: FuncIdx) -> Result<(), Error> {
        match self.func_type(f) {
            Some(t) if t.params.is_empty() && t.results.is_empty() => {
                self.start = Some(f);
                Ok(())
            }
            Some(_) => err("the start function must have type [] -> []"),
            None => err(format!("no function {}", f.0)),
        }
    }

    pub fn add_elem(&mut self, seg: ElemSegment) -> Result<ElemIdx, Error> {
        if let ElemMode::Active { table, offset } = seg.mode {
            match self.tables.get(table.0 as usize) {
                Some(t) if t.elem == RefType::FuncRef => {}
                Some(_) => {
                    return err(format!(
                        "active element segment into non-funcref table {}",
                        table.0
                    ));
                }
                None => {
                    return err(format!(
                        "active element segment into missing table {}",
                        table.0
                    ));
                }
            }
            if self.const_type(&offset)? != ValType::I32 {
                return err("element segment offset must be i32");
            }
        }
        if let Some(f) = seg.funcs.iter().find(|f| self.func_type(**f).is_none()) {
            return err(format!("element segment names missing function {}", f.0));
        }
        if seg.funcs.len() > limits::SEGMENT_ELEMS {
            return err(format!(
                "element segment of {} functions exceeds V8's {} (W10)",
                seg.funcs.len(),
                limits::SEGMENT_ELEMS
            ));
        }
        self.elems.push(seg);
        Ok(ElemIdx(self.elems.len() as u32 - 1))
    }

    pub fn add_data(&mut self, seg: DataSegment) -> Result<DataIdx, Error> {
        if let DataMode::Active { offset } = seg.mode {
            if self.memory.is_none() {
                return err("active data segment without a memory");
            }
            if self.const_type(&offset)? != ValType::I32 {
                return err("data segment offset must be i32");
            }
        }
        cap("data segments", self.datas.len(), limits::DATA_SEGMENTS)?;
        self.datas.push(seg);
        Ok(DataIdx(self.datas.len() as u32 - 1))
    }

    // ---- names and custom sections ----

    pub fn set_module_name(&mut self, name: &str) {
        self.module_name = Some(name.into());
    }

    pub fn name_func(&mut self, f: FuncIdx, name: &str) {
        self.func_names.insert(f.0, name.into());
    }

    pub fn name_local(&mut self, f: FuncIdx, l: LocalIdx, name: &str) {
        self.local_names
            .entry(f.0)
            .or_default()
            .insert(l.0, name.into());
    }

    /// Adds a custom section, emitted after the data section and before the
    /// name section. The name must not be `name`.
    pub fn add_custom(&mut self, name: &str, bytes: Vec<u8>) -> Result<(), Error> {
        if name == "name" {
            return err("the name section is built from set_module_name/name_func/name_local");
        }
        self.customs.push((name.into(), bytes));
        Ok(())
    }

    // ---- writing ----

    /// The post-MVP features the module uses (W10). Every one of them must be
    /// in [`crate::FEATURES`]; nothing else can be expressed.
    pub fn features(&self) -> BTreeSet<Feature> {
        let mut fs = BTreeSet::new();
        for b in self.bodies.iter().flatten() {
            fs.extend(b.features.iter().copied());
        }
        let refs_in_sig = self
            .types
            .iter()
            .any(|t| t.params.iter().chain(&t.results).any(|v| !v.is_num()));
        let i64_in_sig = |t: &FuncType| {
            t.params
                .iter()
                .chain(&t.results)
                .any(|v| *v == ValType::I64)
        };
        let mut js_i64 = false;
        for i in &self.imports {
            match &i.kind {
                ImportKind::Func(t) => js_i64 |= i64_in_sig(&self.types[t.0 as usize]),
                ImportKind::Global(g) => {
                    js_i64 |= g.val == ValType::I64;
                    if g.mutable {
                        fs.insert(Feature::MutableGlobals);
                    }
                }
                _ => {}
            }
        }
        for e in &self.exports {
            match e.kind {
                ExportKind::Func(f) => js_i64 |= i64_in_sig(self.func_type(f).expect("checked")),
                ExportKind::Global(g) => {
                    let t = self.globals[g.0 as usize];
                    js_i64 |= t.val == ValType::I64;
                    if t.mutable {
                        fs.insert(Feature::MutableGlobals);
                    }
                }
                _ => {}
            }
        }
        if js_i64 {
            fs.insert(Feature::BigIntIntegration);
        }
        if refs_in_sig
            || self.tables.len() > 1
            || self.tables.iter().any(|t| t.elem != RefType::FuncRef)
            || self.globals.iter().any(|g| !g.val.is_num())
            || self.elems.iter().any(|e| e.mode == ElemMode::Declarative)
            || self
                .elems
                .iter()
                .any(|e| matches!(e.mode, ElemMode::Active { table, .. } if table.0 != 0))
        {
            fs.insert(Feature::ReferenceTypes);
        }
        if self.elems.iter().any(|e| e.mode == ElemMode::Passive)
            || self.datas.iter().any(|d| d.mode == DataMode::Passive)
        {
            fs.insert(Feature::BulkMemory);
        }
        fs
    }

    /// Checks what can only be checked once the module is complete, then
    /// writes the binary.
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        // Every defined function has a body.
        if let Some(i) = self.bodies.iter().position(Option::is_none) {
            return err(format!(
                "function {} has no body",
                i as u32 + self.imported_funcs
            ));
        }
        // ref.func in a body needs the function declared outside bodies
        // (core spec 3.4.10, C.refs): in an element segment, an export or a
        // global initializer.
        let mut declared: BTreeSet<u32> = BTreeSet::new();
        for e in &self.elems {
            declared.extend(e.funcs.iter().map(|f| f.0));
        }
        for e in &self.exports {
            if let ExportKind::Func(f) = e.kind {
                declared.insert(f.0);
            }
        }
        for g in &self.global_inits {
            if let ConstExpr::RefFunc(f) = g {
                declared.insert(f.0);
            }
        }
        for b in self.bodies.iter().flatten() {
            if let Some(f) = b.refs.iter().find(|f| !declared.contains(f)) {
                return err(format!(
                    "function {} uses ref.func {f}, which no element segment, export or global declares",
                    b.func.0
                ));
            }
        }

        let mut out = b"\0asm\x01\0\0\0".to_vec();
        let vec_len = |s: &mut Vec<u8>, n: usize| leb128::write_u32(s, n as u32);

        // 1 type
        if !self.types.is_empty() {
            let mut s = Vec::new();
            vec_len(&mut s, self.types.len());
            for t in &self.types {
                s.push(0x60);
                vec_len(&mut s, t.params.len());
                s.extend(t.params.iter().map(|v| v.byte()));
                vec_len(&mut s, t.results.len());
                s.extend(t.results.iter().map(|v| v.byte()));
            }
            section(&mut out, 1, &s);
        }
        // 2 import
        if !self.imports.is_empty() {
            let mut s = Vec::new();
            vec_len(&mut s, self.imports.len());
            for i in &self.imports {
                name(&mut s, &i.module);
                name(&mut s, &i.name);
                match &i.kind {
                    ImportKind::Func(t) => {
                        s.push(0x00);
                        leb128::write_u32(&mut s, t.0);
                    }
                    ImportKind::Table(t) => {
                        s.push(0x01);
                        table_type(&mut s, t);
                    }
                    ImportKind::Memory(m) => {
                        s.push(0x02);
                        limits(&mut s, m.limits);
                    }
                    ImportKind::Global(g) => {
                        s.push(0x03);
                        global_type(&mut s, g);
                    }
                }
            }
            section(&mut out, 2, &s);
        }
        // 3 function
        if !self.bodies.is_empty() {
            let mut s = Vec::new();
            let defined = &self.funcs[self.imported_funcs as usize..];
            vec_len(&mut s, defined.len());
            for t in defined {
                leb128::write_u32(&mut s, t.0);
            }
            section(&mut out, 3, &s);
        }
        // 4 table
        let tables = &self.tables[self.imported_tables as usize..];
        if !tables.is_empty() {
            let mut s = Vec::new();
            vec_len(&mut s, tables.len());
            for t in tables {
                table_type(&mut s, t);
            }
            section(&mut out, 4, &s);
        }
        // 5 memory
        if let Some((m, false)) = self.memory {
            let mut s = vec![1];
            limits(&mut s, m.limits);
            section(&mut out, 5, &s);
        }
        // 6 global
        if !self.global_inits.is_empty() {
            let mut s = Vec::new();
            vec_len(&mut s, self.global_inits.len());
            let defined = &self.globals[self.imported_globals as usize..];
            for (g, init) in defined.iter().zip(&self.global_inits) {
                global_type(&mut s, g);
                init.encode(&mut s);
            }
            section(&mut out, 6, &s);
        }
        // 7 export
        if !self.exports.is_empty() {
            let mut s = Vec::new();
            vec_len(&mut s, self.exports.len());
            for e in &self.exports {
                name(&mut s, &e.name);
                let (k, i) = match e.kind {
                    ExportKind::Func(f) => (0, f.0),
                    ExportKind::Table(t) => (1, t.0),
                    ExportKind::Memory => (2, 0),
                    ExportKind::Global(g) => (3, g.0),
                };
                s.push(k);
                leb128::write_u32(&mut s, i);
            }
            section(&mut out, 7, &s);
        }
        // 8 start
        if let Some(f) = self.start {
            let mut s = Vec::new();
            leb128::write_u32(&mut s, f.0);
            section(&mut out, 8, &s);
        }
        // 9 element
        if !self.elems.is_empty() {
            let mut s = Vec::new();
            vec_len(&mut s, self.elems.len());
            for e in &self.elems {
                match e.mode {
                    ElemMode::Active { table, offset } if table.0 == 0 => {
                        s.push(0);
                        offset.encode(&mut s);
                    }
                    ElemMode::Active { table, offset } => {
                        s.push(2);
                        leb128::write_u32(&mut s, table.0);
                        offset.encode(&mut s);
                        s.push(0x00); // elemkind funcref
                    }
                    ElemMode::Passive => s.extend_from_slice(&[1, 0x00]),
                    ElemMode::Declarative => s.extend_from_slice(&[3, 0x00]),
                }
                vec_len(&mut s, e.funcs.len());
                for f in &e.funcs {
                    leb128::write_u32(&mut s, f.0);
                }
            }
            section(&mut out, 9, &s);
        }
        // 12 data count (bulk memory), only when a body needs it
        if self.bodies.iter().flatten().any(|b| b.uses_data_count) {
            let mut s = Vec::new();
            vec_len(&mut s, self.datas.len());
            section(&mut out, 12, &s);
        }
        // 10 code
        if !self.bodies.is_empty() {
            let mut s = Vec::new();
            vec_len(&mut s, self.bodies.len());
            for b in self.bodies.iter().flatten() {
                encode_body(b, &mut s);
            }
            section(&mut out, 10, &s);
        }
        // 11 data
        if !self.datas.is_empty() {
            let mut s = Vec::new();
            vec_len(&mut s, self.datas.len());
            for d in &self.datas {
                match d.mode {
                    DataMode::Active { offset } => {
                        s.push(0);
                        offset.encode(&mut s);
                    }
                    DataMode::Passive => s.push(1),
                }
                vec_len(&mut s, d.bytes.len());
                s.extend_from_slice(&d.bytes);
            }
            section(&mut out, 11, &s);
        }
        // custom sections, then the name section (after data: appendix 7.4)
        for (n, bytes) in &self.customs {
            let mut s = Vec::new();
            name(&mut s, n);
            s.extend_from_slice(bytes);
            section(&mut out, 0, &s);
        }
        if let Some(s) = self.name_section() {
            section(&mut out, 0, &s);
        }
        Ok(out)
    }

    fn name_section(&self) -> Option<Vec<u8>> {
        if self.module_name.is_none() && self.func_names.is_empty() && self.local_names.is_empty() {
            return None;
        }
        let mut s = Vec::new();
        name(&mut s, "name");
        if let Some(n) = &self.module_name {
            let mut sub = Vec::new();
            name(&mut sub, n);
            subsection(&mut s, 0, &sub);
        }
        if !self.func_names.is_empty() {
            let mut sub = Vec::new();
            name_map(&mut sub, &self.func_names);
            subsection(&mut s, 1, &sub);
        }
        if !self.local_names.is_empty() {
            let mut sub = Vec::new();
            leb128::write_u32(&mut sub, self.local_names.len() as u32);
            for (f, m) in &self.local_names {
                leb128::write_u32(&mut sub, *f);
                name_map(&mut sub, m);
            }
            subsection(&mut s, 2, &sub);
        }
        Some(s)
    }
}

fn section(out: &mut Vec<u8>, id: u8, content: &[u8]) {
    out.push(id);
    leb128::write_u32(out, content.len() as u32);
    out.extend_from_slice(content);
}

fn subsection(out: &mut Vec<u8>, id: u8, content: &[u8]) {
    section(out, id, content);
}

fn name(out: &mut Vec<u8>, s: &str) {
    leb128::write_u32(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

fn name_map(out: &mut Vec<u8>, m: &BTreeMap<u32, String>) {
    leb128::write_u32(out, m.len() as u32);
    for (i, n) in m {
        leb128::write_u32(out, *i);
        name(out, n);
    }
}

fn limits(out: &mut Vec<u8>, l: Limits) {
    match l.max {
        None => {
            out.push(0x00);
            leb128::write_u32(out, l.min);
        }
        Some(max) => {
            out.push(0x01);
            leb128::write_u32(out, l.min);
            leb128::write_u32(out, max);
        }
    }
}

fn table_type(out: &mut Vec<u8>, t: &TableType) {
    out.push(t.elem.byte());
    limits(out, t.limits);
}

fn global_type(out: &mut Vec<u8>, g: &GlobalType) {
    out.push(g.val.byte());
    out.push(u8::from(g.mutable));
}
