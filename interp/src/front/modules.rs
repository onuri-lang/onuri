//! Modules and multiple files (RFC-0008, decided by ADR-0005: F1 + I1 + V1 + U2 + P1).
//!
//! - A package is a directory. Its root file `main.onu` (a program) or `lib.onu` (a library) is
//!   the module `pkg`; every other `.onu` file is a module named by its path
//!   (`backend/x64.onu` is `pkg::backend::x64`). A directory without a file of its name is
//!   only a path segment.
//! - `use pkg::a::b;`, `use pkg::a::b as c;`, `use pkg::a::{x, y as z};`: absolute paths only.
//!   Items are private to their file unless `pub`.
//! - Imports form a DAG. Each module is resolved and checked against the **interfaces** of the
//!   modules it imports ([`Interface`]): never their bodies (U2). Code generation stays
//!   whole-program: every module's items are renamed to their IR names and lowered as one IR
//!   module (U3). Items of the root module keep their names; the others become `pkg.a.b.f`
//!   (section 13 item 6). `#[export("sym")]` functions are named `sym` (section 9.1).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::parse::{self, Expr, ExprKind, FnDecl, Item, Pat, Stmt, TyExpr};
use super::{Candidate, lex, lower};
use crate::{Diag, ir};

type R<T> = Result<T, Diag>;

/// What an item is, for name resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Fn,
    Type,
    Global,
    Extern,
}

/// Symbols an `#[export("sym")]` may not use: names the backends' runtimes define in every
/// image. `cg-x64/src/lower.rs`: the entry point `_start` and the internal routines `dec`
/// and `prepend` (its other internal labels contain a `.` and cannot be C identifiers).
/// `cg-thumb/src/lower.rs`: the vector-table routines `reset`, `fault`, `systick`,
/// `uart_rx`, the host routines `wfi`, `timer_start`, `uart_start` and the 64-bit helpers.
/// A host extern (`input`, `output`, `net_recv`, …) is defined only when the program declares
/// it, and an export may not collide with a declared extern anyway.
pub const RESERVED_SYMBOLS: &[&str] = &[
    "_start",
    "dec",
    "prepend",
    "reset",
    "fault",
    "systick",
    "uart_rx",
    "wfi",
    "timer_start",
    "uart_start",
    "mul64u",
    "mul64s",
    "divmod64u",
    "divmod64s",
];

/// One `pub` item as its importers see it.
#[derive(Debug, Clone, PartialEq)]
pub struct IfaceItem {
    pub kind: Kind,
    /// The IR-level name: `pkg.a.f`, the root's own name, or an exported symbol.
    pub ir_name: String,
    /// The declaration without its body: a function's signature and capabilities (its body
    /// is `loop { }`), a type's full layout, a global's type and literal. Lines are 0, so
    /// moving code inside the file does not change the interface.
    pub decl: Item,
}

/// What a module offers to the modules that import it (RFC-0008 sections 5.4 and 9.2):
/// `pub` signatures with their capabilities and `Result` returns (fallibility), the layout of
/// every type a `pub` item exposes, `pub` globals and exported symbols. A dependent module is
/// resolved and checked against this and nothing else, so a change that keeps a module's
/// interface equal cannot change its dependents' check results.
#[derive(Debug, Clone, PartialEq)]
pub struct Interface {
    /// `pkg::a::b`
    pub module: String,
    /// The file, relative to the package root (`a/b.onu`).
    pub file: String,
    pub items: BTreeMap<String, IfaceItem>,
    /// Private declarations the `pub` ones need: a private type that a `pub` type contains,
    /// and the destructor of a `pub` resource.
    pub support: Vec<Item>,
    /// Names of the private items, so that using one reports "needs `pub`".
    pub private: BTreeSet<String>,
    /// `#[export("sym")]` symbols defined by the module.
    pub exports: BTreeSet<String>,
}

/// A compiled package: one IR module plus what diagnostics need to name files.
#[derive(Debug, Clone)]
pub struct Package {
    pub module: ir::Module,
    /// Every module's interface, by module path.
    pub interfaces: BTreeMap<String, Interface>,
    /// `#![panic(..)]` of the entry module: the image's one panic strategy (section 9.4).
    pub panic: Option<String>,
    /// IR item names (without `@`) and the file that declares each.
    owners: BTreeMap<String, String>,
}

impl Package {
    /// The file that declares an IR function (`@pkg.a.f`, its `@drop.…` glue, an async
    /// function's `.poll`/`.start`, …), if it came from the package.
    pub fn file_of(&self, ir_fn: &str) -> Option<&str> {
        let n = ir_fn.trim_start_matches('@');
        if let Some(f) = self.owners.get(n) {
            return Some(f);
        }
        for pre in ["drop.", "rc.release."] {
            if let Some(f) = n.strip_prefix(pre).and_then(|t| self.owners.get(t)) {
                return Some(f);
            }
        }
        // Generated `name.suffix` functions.
        let mut best: Option<(&String, &String)> = None;
        for (k, f) in &self.owners {
            if n.len() > k.len()
                && n.starts_with(k.as_str())
                && n.as_bytes()[k.len()] == b'.'
                && best.is_none_or(|(b, _)| k.len() > b.len())
            {
                best = Some((k, f));
            }
        }
        best.map(|(_, f)| f.as_str())
    }

    /// Runs the IR capability checker on the whole program (E8 and `no_heap` reachability see
    /// every module) and names the file of each error's function.
    pub fn check(&self) -> Result<crate::check::Report, Vec<Diag>> {
        crate::check::check(&self.module).map_err(|ds| {
            ds.into_iter()
                .map(|d| {
                    let f = d
                        .extra
                        .iter()
                        .find(|(k, _)| *k == "fn")
                        .map(|(_, v)| v.clone());
                    match f.and_then(|f| self.file_of(&f)) {
                        Some(file) => {
                            let file = file.to_string();
                            source_diag(d).with("file", file)
                        }
                        None => source_diag(d),
                    }
                })
                .collect()
        })
    }
}

/// One source file of a package.
#[derive(Debug, Clone)]
struct Module {
    path: Vec<String>,
    /// `pkg::a::b`
    name: String,
    file: String,
    f: parse::File,
    /// The module's own items (inline `mod` items included: in v0 they share the file's
    /// namespace).
    table: BTreeMap<String, Local>,
    /// Modules this one names (`use`, or a `pkg::…` path anywhere), with a line for errors.
    deps: BTreeMap<String, usize>,
    /// Whether the file uses text (RFC-0006), so the text library is linked in.
    uses_text: bool,
}

#[derive(Debug, Clone)]
struct Local {
    kind: Kind,
    ir: String,
    public: bool,
    line: usize,
}

/// A parsed package: its module tree, before any checking.
#[derive(Debug, Clone)]
pub struct Parsed {
    modules: BTreeMap<String, Module>,
    /// Every module path, directory-only segments included.
    tree: BTreeSet<String>,
    cand: Candidate,
}

fn join(p: &[String]) -> String {
    p.join("::")
}

fn derr(kind: &'static str, line: usize, file: &str, msg: impl Into<String>) -> Diag {
    Diag::new(kind, line, msg).with("file", file.to_string())
}

fn is_ident(s: &str) -> bool {
    let mut cs = s.chars();
    matches!(cs.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Reads every `.onu` file under `root`, as `(path relative to root with '/', source)`,
/// sorted by path (RFC-0008 4.5: deterministic order). Symbolic links are never followed: a
/// package is the files under its directory (4.6), and a link could leave the directory or
/// loop. A link that would be a module (a `.onu` file or a directory) is an error; any other
/// link is ignored.
pub fn load_dir(root: &Path) -> R<Vec<(String, String)>> {
    fn rel_of(root: &Path, p: &Path) -> String {
        p.strip_prefix(root)
            .expect("under root")
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/")
    }
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) -> R<()> {
        let rd = std::fs::read_dir(dir)
            .map_err(|e| Diag::new("module", 0, format!("cannot read {}: {e}", dir.display())))?;
        let mut entries = Vec::new();
        for e in rd {
            let e = e.map_err(|e| {
                Diag::new("module", 0, format!("cannot read {}: {e}", dir.display()))
            })?;
            let ft = e.file_type().map_err(|er| {
                Diag::new(
                    "module",
                    0,
                    format!("cannot read {}: {er}", e.path().display()),
                )
            })?;
            entries.push((e.path(), ft));
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        for (p, ft) in entries {
            let onu = p.extension().is_some_and(|e| e == "onu");
            if ft.is_symlink() {
                // Only to say what the link is; never read through it.
                let is_dir = std::fs::metadata(&p).is_ok_and(|m| m.is_dir());
                if onu || is_dir {
                    let rel = rel_of(root, &p);
                    return Err(Diag::new(
                        "module",
                        0,
                        format!(
                            "`{rel}` is a symbolic link: a package's modules are the files and directories under its directory, and links are not followed (RFC-0008 4.6); copy the file or move it into the package"
                        ),
                    )
                    .with("file", rel));
                }
            } else if ft.is_dir() {
                walk(root, &p, out)?;
            } else if ft.is_file() && onu {
                let rel = rel_of(root, &p);
                let src = std::fs::read_to_string(&p)
                    .map_err(|e| Diag::new("module", 0, format!("cannot read {rel}: {e}")))?;
                out.push((rel, src));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, root, &mut out)?;
    Ok(out)
}

/// Compiles the package in directory `root` (RFC-0008).
pub fn compile_dir(root: &Path, cand: Candidate) -> R<Package> {
    compile_package(&load_dir(root)?, cand)
}

/// Compiles a package given as `(relative path, source)` files: checks every module against
/// its imports' interfaces in import order, then lowers the whole tree into one IR module.
pub fn compile_package(files: &[(String, String)], cand: Candidate) -> R<Package> {
    let p = Parsed::new(files, cand)?;
    let mut ifaces = BTreeMap::new();
    let mut resolved = BTreeMap::new();
    for name in p.order()? {
        let items = p.resolve(&name, &ifaces)?;
        let iface = p.interface_of(&name, &items)?;
        p.check_items(&name, &items, &ifaces)?;
        ifaces.insert(name.clone(), iface);
        resolved.insert(name, items);
    }
    p.link(resolved, ifaces)
}

impl Parsed {
    /// Parses every file and builds the module tree and each module's item table.
    pub fn new(files: &[(String, String)], cand: Candidate) -> R<Parsed> {
        let mut tree = BTreeSet::new();
        let mut modules = BTreeMap::new();
        let roots: Vec<_> = files
            .iter()
            .filter(|(f, _)| f == "main.onu" || f == "lib.onu")
            .collect();
        match roots.len() {
            0 => {
                return Err(Diag::new(
                    "module",
                    0,
                    "a package needs a root file: `main.onu` (a program) or `lib.onu` (a library)",
                ));
            }
            1 => {}
            _ => {
                return Err(Diag::new(
                    "module",
                    0,
                    "a package has one root file: `main.onu` or `lib.onu`, not both",
                ));
            }
        }
        tree.insert("pkg".to_string());
        let mut raw_deps: BTreeMap<String, Vec<(Vec<String>, usize)>> = BTreeMap::new();
        // ADR-0031: in a package with a JNI export, every file writes JNI handles as `&JString`.
        let jni = files.iter().any(|(_, src)| {
            lex::lex(src)
                .map(|t| super::jni::uses_jni(&t))
                .unwrap_or(false)
        });
        for (file, src) in files {
            let rel = file.strip_suffix(".onu").unwrap_or(file);
            let mut path = vec!["pkg".to_string()];
            if file != "main.onu" && file != "lib.onu" {
                for seg in rel.split('/') {
                    if !is_ident(seg) || parse::KEYWORDS.contains(&seg) || seg == "pkg" {
                        return Err(Diag::new(
                            "module",
                            0,
                            format!(
                                "`{file}`: `{seg}` cannot name a module; file and directory names are identifiers"
                            ),
                        )
                        .with("file", file.clone()));
                    }
                    path.push(seg.to_string());
                    tree.insert(join(&path));
                }
            }
            let toks = lex::lex(src).map_err(|d| d.with("file", file.clone()))?;
            let uses_text = super::uses_text(&toks, cand);
            let written = paths(&toks);
            let f = parse::parse_file_jni(toks, Some(src), jni)
                .map_err(|d| d.with("file", file.clone()))?;
            // What the module names: every `use` path (groups expanded), then `pkg::…` paths in
            // code and paths through an imported name (`use pkg::a; … a::b::f()`).
            let mut deps: Vec<(Vec<String>, usize)> =
                f.uses.iter().map(|u| (u.path.clone(), u.line)).collect();
            for (p, line) in written {
                if p[0] == "pkg" {
                    deps.push((p, line));
                } else if let Some(u) = f.uses.iter().find(|u| u.alias == p[0]) {
                    let mut full = u.path.clone();
                    full.extend(p[1..].iter().cloned());
                    deps.push((full, line));
                }
            }
            raw_deps.insert(join(&path), deps);
            let name = join(&path);
            modules.insert(
                name.clone(),
                Module {
                    path,
                    name,
                    file: file.clone(),
                    f,
                    table: BTreeMap::new(),
                    deps: BTreeMap::new(),
                    uses_text,
                },
            );
        }
        // Item tables.
        // Exported symbols so far: (file, line). Checked here, before any module's check
        // lowers two declarations of one symbol together.
        let mut exported: BTreeMap<String, (String, usize)> = BTreeMap::new();
        for m in modules.values_mut() {
            let root = m.path.len() == 1;
            let mut table: BTreeMap<String, Local> = BTreeMap::new();
            let mut add = |name: &str, l: Local, file: &str| -> R<()> {
                if let Some(prev) = table.get(name) {
                    return Err(derr(
                        "module",
                        l.line,
                        file,
                        format!(
                            "`{name}` is defined more than once in this module (first at line {})",
                            prev.line
                        ),
                    ));
                }
                table.insert(name.to_string(), l);
                Ok(())
            };
            fn items<'a>(its: &'a [Item], pubs: Option<&[bool]>, out: &mut Vec<(&'a Item, bool)>) {
                for (i, it) in its.iter().enumerate() {
                    match it {
                        Item::Mod { items: inner, .. } => {
                            out.push((it, false));
                            items(inner, None, out);
                        }
                        _ => out.push((it, pubs.is_some_and(|p| p[i]))),
                    }
                }
            }
            let mut flat = Vec::new();
            items(&m.f.items, Some(&m.f.pubs), &mut flat);
            let mangle = |n: &str| {
                if root {
                    n.to_string()
                } else {
                    format!("{}.{n}", m.path.join("."))
                }
            };
            for (it, public) in flat {
                let (name, line, kind) = match it {
                    Item::Fn(f) => (&f.name, f.line, Kind::Fn),
                    Item::Extern { name, line, .. } => (name, *line, Kind::Extern),
                    Item::Global { name, line, .. } | Item::Const { name, line, .. } => {
                        (name, *line, Kind::Global)
                    }
                    Item::Resource { name, line, .. }
                    | Item::Class { name, line, .. }
                    | Item::Struct { name, line, .. }
                    | Item::Enum { name, line, .. } => (name, *line, Kind::Type),
                    Item::Mod { name, line, .. } => {
                        if name == "pkg" {
                            return Err(derr(
                                "module",
                                *line,
                                &m.file,
                                "`pkg` cannot name a module: it names this package in every path (RFC-0008 I1)",
                            ));
                        }
                        continue;
                    }
                };
                if name == "pkg" {
                    return Err(derr(
                        "module",
                        line,
                        &m.file,
                        "`pkg` cannot name an item: it names this package in every path (RFC-0008 I1)",
                    ));
                }
                if tree.contains(&format!("{}::{name}", m.name)) {
                    return Err(derr(
                        "module",
                        line,
                        &m.file,
                        format!(
                            "`{name}` is both an item and a child module of `{}`: items and modules share one namespace (RFC-0008 7)",
                            m.name
                        ),
                    ));
                }
                if kind == Kind::Extern && public {
                    return Err(derr(
                        "module",
                        line,
                        &m.file,
                        format!(
                            "`extern fn {name}` cannot be `pub`: externs are not namespaced; each module that calls it declares it (RFC-0008 4.3)"
                        ),
                    ));
                }
                let mut ir_name = if kind == Kind::Extern {
                    name.clone()
                } else {
                    mangle(name)
                };
                if let Item::Fn(f) = it
                    && f.jni.is_some()
                {
                    if !public {
                        return Err(derr(
                            "module",
                            line,
                            &m.file,
                            format!(
                                "`#[export(jni = \"…\")]` belongs on a `pub fn`: write `pub fn {name}`"
                            ),
                        ));
                    }
                    if !root {
                        return Err(derr(
                            "module",
                            line,
                            &m.file,
                            format!(
                                "the JNI native `{name}` is declared in the package's root file for now (`lib.onu`, ADR-0031): the generated `JNI_OnLoad` names it there"
                            ),
                        )
                        .with("rule", "not_in_v0"));
                    }
                }
                if let Item::Fn(f) = it
                    && let Some(sym) = &f.attrs.export
                {
                    if let Some(d) = super::jni::form_error(sym, line) {
                        return Err(d.with("file", m.file.clone()));
                    }
                    if !public {
                        return Err(derr(
                            "module",
                            line,
                            &m.file,
                            format!(
                                "`#[export(\"{sym}\")]` belongs on a `pub fn`: write `pub fn {name}`"
                            ),
                        ));
                    }
                    if !is_ident(sym) {
                        return Err(derr(
                            "module",
                            line,
                            &m.file,
                            format!("export symbol `{sym}` is not a C identifier"),
                        ));
                    }
                    if RESERVED_SYMBOLS.contains(&sym.as_str()) {
                        return Err(derr(
                            "module",
                            line,
                            &m.file,
                            format!(
                                "export symbol `{sym}` is reserved: the runtime or a backend defines it (RFC-0008 9.1); choose another symbol"
                            ),
                        )
                        .with("reserved", RESERVED_SYMBOLS.join(", ")));
                    }
                    if lower::is_builtin_call(sym) {
                        return Err(derr(
                            "module",
                            line,
                            &m.file,
                            format!(
                                "export symbol `{sym}` is the name of a built-in function: a call of it would mean the built-in (RFC-0008 9.1); choose another symbol"
                            ),
                        )
                        .with("builtins", lower::BUILTIN_FNS.join(", ")));
                    }
                    if let Some((pf, pl)) = exported.get(sym) {
                        return Err(derr(
                            "module",
                            line,
                            &m.file,
                            format!(
                                "symbol `{sym}` is exported twice: in {pf} and in {} (RFC-0008 9.1)",
                                m.file
                            ),
                        )
                        .with("other_file", pf.clone())
                        .with("other_line", pl.to_string()));
                    }
                    exported.insert(sym.clone(), (m.file.clone(), line));
                    ir_name = sym.clone();
                }
                // Root items and externs keep their names in IR, where a call of a built-in's
                // name means the built-in.
                if (root || kind == Kind::Extern)
                    && matches!(kind, Kind::Fn | Kind::Extern)
                    && lower::is_builtin_call(&ir_name)
                {
                    return Err(derr(
                        "module",
                        line,
                        &m.file,
                        format!(
                            "`{name}` is the name of a built-in function: a call of `{name}` always means the built-in; choose another name"
                        ),
                    )
                    .with("builtins", lower::BUILTIN_FNS.join(", ")));
                }
                // Likewise a root type named like a built-in type that a program may define:
                // every other module would check against the built-in but run with this type.
                if root && kind == Kind::Type && lower::BUILTIN_TYPES.contains(&name.as_str()) {
                    return Err(derr(
                        "module",
                        line,
                        &m.file,
                        format!(
                            "`{name}` is the name of a built-in type: in a package the root module's types keep bare names, so other modules would check against the built-in but run with this type; choose another name or define it in a submodule"
                        ),
                    )
                    .with("builtins", lower::BUILTIN_TYPES.join(", ")));
                }
                add(
                    name,
                    Local {
                        kind,
                        ir: ir_name,
                        public,
                        line,
                    },
                    &m.file,
                )?;
            }
            m.table = table;
        }
        // Dependencies, from what each path really names: the module a path walks to, or the
        // module of the item it ends in. A path that names neither (a typo) adds no dependency:
        // resolving it reports "no module" with candidates.
        let tables: BTreeMap<String, BTreeSet<String>> = modules
            .iter()
            .map(|(n, m)| (n.clone(), m.table.keys().cloned().collect()))
            .collect();
        for m in modules.values_mut() {
            let mut deps = BTreeMap::new();
            for (segs, line) in raw_deps.remove(&m.name).unwrap_or_default() {
                if segs.first().map(String::as_str) != Some("pkg") {
                    continue;
                }
                let mut k = 1;
                while k < segs.len() && tree.contains(&join(&segs[..=k])) {
                    k += 1;
                }
                let d = join(&segs[..k]);
                let names_item = || tables.get(&d).is_some_and(|t| t.contains(&segs[k]));
                if (k == segs.len() || names_item()) && d != m.name && tables.contains_key(&d) {
                    deps.entry(d).or_insert(line);
                }
            }
            m.deps = deps;
        }
        Ok(Parsed {
            modules,
            tree,
            cand,
        })
    }

    /// Module paths in an order where every module comes after the modules it imports; an
    /// import cycle is an error (RFC-0008 U2).
    pub fn order(&self) -> R<Vec<String>> {
        fn visit(
            p: &Parsed,
            n: &str,
            stack: &mut Vec<String>,
            done: &mut BTreeSet<String>,
            out: &mut Vec<String>,
        ) -> R<()> {
            if done.contains(n) {
                return Ok(());
            }
            if let Some(i) = stack.iter().position(|s| s == n) {
                let mut cyc: Vec<String> = stack[i..].to_vec();
                cyc.push(n.to_string());
                let m = &p.modules[&stack[i]];
                let next = &cyc[1];
                let shown: Vec<String> = cyc
                    .iter()
                    .map(|c| format!("{c} ({})", p.modules[c].file))
                    .collect();
                return Err(derr(
                    "module",
                    m.deps[next],
                    &m.file,
                    format!(
                        "import cycle: {}; imports must form a DAG (RFC-0008 U2): move the shared items into a module both import",
                        shown.join(" -> ")
                    ),
                )
                .with("via", cyc.join(" -> ")));
            }
            let Some(m) = p.modules.get(n) else {
                return Ok(()); // a directory-only segment: no items, no imports
            };
            stack.push(n.to_string());
            for d in m.deps.keys() {
                visit(p, d, stack, done, out)?;
            }
            stack.pop();
            done.insert(n.to_string());
            out.push(n.to_string());
            Ok(())
        }
        let (mut stack, mut done, mut out) = (Vec::new(), BTreeSet::new(), Vec::new());
        for n in self.modules.keys() {
            visit(self, n, &mut stack, &mut done, &mut out)?;
        }
        Ok(out)
    }

    /// The modules `name` depends on, directly or not (files only).
    fn closure(&self, name: &str) -> BTreeSet<String> {
        let mut seen = BTreeSet::new();
        let mut work: Vec<String> = self.modules[name].deps.keys().cloned().collect();
        while let Some(d) = work.pop() {
            if let Some(m) = self.modules.get(&d)
                && seen.insert(d.clone())
            {
                work.extend(m.deps.keys().cloned());
            }
        }
        seen
    }

    /// The module's items with every name resolved and renamed to its IR name, using only the
    /// interfaces of the modules it imports.
    pub fn resolve(&self, name: &str, ifaces: &BTreeMap<String, Interface>) -> R<Vec<Item>> {
        let items = self.rewrite(name, ifaces)?.0;
        // RFC-0012 4.1: fold the module's consts, with the folded consts (and types) of the
        // modules it imports, so its interface holds values and every length is a number.
        let context: Vec<Item> = ifaces
            .values()
            .flat_map(|i| {
                i.items
                    .values()
                    .map(|x| x.decl.clone())
                    .chain(i.support.clone())
            })
            .collect();
        super::consts::prepare(items, &context)
            .map(|r| r.0)
            .map_err(|d| source_diag(d).with("file", self.modules[name].file.clone()))
    }

    /// [`Parsed::resolve`], plus the hints for names not in scope and the IR names of the
    /// other modules' items that the module names.
    #[allow(clippy::type_complexity)]
    fn rewrite(
        &self,
        name: &str,
        ifaces: &BTreeMap<String, Interface>,
    ) -> R<(Vec<Item>, Vec<Hint>, BTreeSet<String>)> {
        let m = self
            .modules
            .get(name)
            .ok_or_else(|| Diag::new("module", 0, format!("no module `{name}`")))?;
        let mut rw = Rw {
            p: self,
            m,
            ifaces,
            imports: BTreeMap::new(),
            locals: Vec::new(),
            caps: ir::Attrs::default(),
            fn_name: String::new(),
            hints: RefCell::new(Vec::new()),
            used: RefCell::new(BTreeSet::new()),
        };
        rw.imports()?;
        // The program's entry is in its root file `main.onu` (ADR-0006): a library root
        // (`lib.onu`) and every other module have none.
        if m.file != "main.onu"
            && let Some(line) = entry_line(&m.f.items)
        {
            let library = self.modules.values().any(|r| r.file == "lib.onu");
            let (msg, fix) = if library {
                (
                    format!(
                        "`#[entry]` in {}: a library has no entry; `#[entry]` is allowed only in a program's root file `main.onu` (RFC-0008 4.4, ADR-0006)",
                        m.file
                    ),
                    "remove `#[entry]`: a library has no entry; a program's entry goes in its `main.onu`",
                )
            } else {
                (
                    format!(
                        "`#[entry]` in {}: `#[entry]` is allowed only in a program's root file `main.onu` (RFC-0008 4.4, ADR-0006)",
                        m.file
                    ),
                    "move the `#[entry]` function to `main.onu`",
                )
            };
            return Err(derr("module", line, &m.file, msg).with("fix", fix));
        }
        if let Some((_, line)) = &m.f.panic
            && !has_entry(&m.f.items)
        {
            return Err(derr(
                "module",
                *line,
                &m.file,
                "`#![panic(..)]` is allowed only in `main.onu`, the file that holds `#[entry]`: one panic strategy per image (RFC-0008 9.4)",
            ));
        }
        let items = m.f.items.iter().map(|it| rw.item(it)).collect::<R<_>>()?;
        Ok((items, rw.hints.take(), rw.used.take()))
    }

    /// Builds the interface of module `name` from its resolved items.
    pub fn interface_of(&self, name: &str, items: &[Item]) -> R<Interface> {
        let m = &self.modules[name];
        let mut flat = Vec::new();
        flat_items(items, &mut flat);
        let by_ir: BTreeMap<&str, (&String, &Local)> = m
            .table
            .iter()
            .map(|(n, l)| (l.ir.as_str(), (n, l)))
            .collect();
        let private_ty = |ir: &str| {
            by_ir
                .get(ir)
                .filter(|(_, l)| l.kind == Kind::Type && !l.public)
                .map(|(n, _)| (*n).clone())
        };
        let find = |ir: &str| {
            flat.iter().copied().find(|it| match it {
                Item::Fn(f) => f.name == ir,
                Item::Resource { name, .. }
                | Item::Class { name, .. }
                | Item::Struct { name, .. }
                | Item::Enum { name, .. } => name == ir,
                _ => false,
            })
        };
        let mut iface = Interface {
            module: m.name.clone(),
            file: m.file.clone(),
            items: BTreeMap::new(),
            support: Vec::new(),
            private: BTreeSet::new(),
            exports: BTreeSet::new(),
        };
        let mut need: Vec<String> = Vec::new();
        for (src, l) in &m.table {
            if l.kind == Kind::Extern {
                continue;
            }
            if !l.public {
                iface.private.insert(src.clone());
                continue;
            }
            let it = flat
                .iter()
                .copied()
                .find(|it| item_name(it) == Some(l.ir.as_str()))
                .expect("table matches the items");
            let mut tys = Vec::new();
            let decl = match it {
                Item::Fn(f) => {
                    if f.tasks.is_some() {
                        return Err(derr(
                            "module",
                            l.line,
                            &m.file,
                            format!(
                                "`pub async fn {src}`: async functions cannot cross modules in v0; offer a `pub fn` that starts it"
                            ),
                        ));
                    }
                    f.params.iter().for_each(|p| ty_names(&p.ty, &mut tys));
                    ty_names(&f.ret, &mut tys);
                    if let Some(s) = &f.attrs.export {
                        iface.exports.insert(s.clone());
                        c_abi(f, &m.file)?;
                    }
                    Item::Fn(stub(f))
                }
                Item::Global {
                    mutable: true,
                    line,
                    ..
                } => {
                    return Err(derr(
                        "module",
                        *line,
                        &m.file,
                        format!(
                            "`pub global var {src}`: mutable globals cannot be `pub` (RFC-0008 9.3, S1); keep it private and offer `pub fn` accessors, or use an `Atomic` `pub global`"
                        ),
                    ));
                }
                Item::Global { ty, .. } | Item::Const { ty, .. } => {
                    ty_names(ty, &mut tys);
                    zero_lines(it)
                }
                _ => {
                    need.push(l.ir.clone());
                    zero_lines(it)
                }
            };
            for t in tys {
                if let Some(n) = private_ty(&t) {
                    return Err(derr(
                        "module",
                        l.line,
                        &m.file,
                        format!("`pub` item `{src}` exposes the private type `{n}` in its signature (RFC-0008 5.3)"),
                    )
                    .with("type", n.clone())
                    .with("fix", format!("mark `{n}` `pub`")));
                }
            }
            iface.items.insert(
                src.clone(),
                IfaceItem {
                    kind: l.kind,
                    ir_name: l.ir.clone(),
                    decl,
                },
            );
        }
        // Private types and destructors that `pub` types need (their layout leaks).
        let mut seen: BTreeSet<String> = need.iter().cloned().collect();
        while let Some(t) = need.pop() {
            let Some(it) = find(&t) else { continue };
            let mut tys = Vec::new();
            match it {
                Item::Resource { fields, drop, .. } => {
                    fields.iter().for_each(|(_, t)| ty_names(t, &mut tys));
                    if let Some(d) = drop
                        && seen.insert(d.clone())
                        && let Some(Item::Fn(f)) = find(d)
                        && !iface.items.values().any(|i| &i.ir_name == d)
                    {
                        iface.support.push(Item::Fn(stub(f)));
                    }
                }
                Item::Struct { fields, .. } | Item::Class { fields, .. } => {
                    fields.iter().for_each(|(_, t)| ty_names(t, &mut tys));
                }
                Item::Enum { variants, .. } => {
                    variants
                        .iter()
                        .flat_map(|v| &v.1)
                        .for_each(|t| ty_names(t, &mut tys));
                }
                _ => {}
            }
            for t in tys {
                if private_ty(&t).is_some() && seen.insert(t.clone()) {
                    iface.support.push(zero_lines(find(&t).expect("own type")));
                    need.push(t);
                }
            }
        }
        Ok(iface)
    }

    /// Checks module `name` (its resolved `items`) against the interfaces of the modules it
    /// imports, directly or not: the frontend's type, ownership and capability rules run on
    /// its bodies plus body-less declarations of everything it can name. Returns the IR of
    /// that check (the dependencies' functions are stubs).
    pub fn check_items(
        &self,
        name: &str,
        items: &[Item],
        ifaces: &BTreeMap<String, Interface>,
    ) -> R<ir::Module> {
        let m = &self.modules[name];
        let (_, hints, used) = self.rewrite(name, ifaces)?;
        let mut all = items.to_vec();
        // The root's types (and destructors) keep their bare names in IR: those this module
        // does not name get a name no source can write, so their layouts reach lowering but
        // a bare `P` or `E::B` here does not resolve to them (RFC-0008 V1).
        let mut hidden: BTreeMap<String, String> = BTreeMap::new();
        let closure = self.closure(name);
        if closure.contains("pkg")
            && let Some(i) = ifaces.get("pkg")
        {
            let mut hide = |n: &String| {
                if !used.contains(n) {
                    hidden.insert(n.clone(), format!("pkg.{n}"));
                }
            };
            for x in i.items.values().map(|x| &x.decl).chain(&i.support) {
                match x {
                    Item::Resource { name: n, drop, .. } => {
                        hide(n);
                        if let Some(f) = drop {
                            hide(f);
                        }
                    }
                    Item::Struct { name: n, .. }
                    | Item::Class { name: n, .. }
                    | Item::Enum { name: n, .. } => hide(n),
                    _ => {}
                }
            }
        }
        for d in closure {
            let i = ifaces.get(&d).ok_or_else(|| {
                derr(
                    "module",
                    0,
                    &m.file,
                    format!("the interface of `{d}` is needed to check `{name}`"),
                )
            })?;
            // Every type (layouts and destructors), but only the functions and globals this
            // module names: a root item or an export keeps its bare name in IR and must not
            // become callable from a module that does not import it.
            let mut drops = BTreeSet::new();
            for x in i.items.values().map(|x| &x.decl).chain(&i.support) {
                if let Item::Resource { drop: Some(f), .. } = x {
                    drops.insert(f.clone());
                }
            }
            for x in i.items.values() {
                let callable = matches!(x.kind, Kind::Fn | Kind::Global);
                if !callable || used.contains(&x.ir_name) || drops.contains(&x.ir_name) {
                    all.push(x.decl.clone());
                }
            }
            all.extend(i.support.iter().cloned());
            for s in &i.exports {
                if let Some((n, l)) = m.table.iter().find(|(_, l)| &l.ir == s) {
                    let what = if l.kind == Kind::Extern {
                        "extern fn"
                    } else {
                        "item"
                    };
                    return Err(derr(
                        "module",
                        l.line,
                        &m.file,
                        format!(
                            "symbol `{s}` is exported by `{d}` ({}) and is also the name of the {what} `{n}` here (RFC-0008 9.1)",
                            i.file
                        ),
                    )
                    .with("other_file", i.file.clone()));
                }
            }
        }
        for it in &mut all[items.len()..] {
            rename_item(it, &hidden);
        }
        if self.modules.values().any(|m| m.uses_text) {
            super::check_reserved(&m.f.items).map_err(|d| d.with("file", m.file.clone()))?;
            all.extend(super::text_library());
        }
        // A per-module check: only the package's own lowering below is the marked IR.
        super::borrowck::without_capture(|| lower::lower(&all, self.cand)).map_err(|d| {
            let hint = hints
                .iter()
                .filter(|h| mentions(&d.msg, &h.name))
                .min_by_key(|h| h.line != d.line);
            match hint {
                Some(h) => derr(
                    "module",
                    h.line,
                    &m.file,
                    format!("`{}` is not in scope in `{}`; import it", h.name, m.name),
                )
                .with("candidates", h.cands.clone())
                .with("cause", src_names(&d.msg)),
                None => source_diag(d).with("file", m.file.clone()),
            }
        })
    }

    /// Whole-program checks and code generation: one IR module from every module's items.
    fn link(
        &self,
        resolved: BTreeMap<String, Vec<Item>>,
        interfaces: BTreeMap<String, Interface>,
    ) -> R<Package> {
        let mut owners: BTreeMap<String, String> = BTreeMap::new();
        let mut entry: Option<&Module> = None;
        let mut irqs: BTreeMap<u32, &Module> = BTreeMap::new();
        let mut exports: BTreeMap<String, (&Module, usize)> = BTreeMap::new();
        // IR symbols of functions and globals that are not exports: (file, line, kind).
        let mut symbols: BTreeMap<String, (&Module, usize, &str)> = BTreeMap::new();
        let mut externs: BTreeMap<String, (Item, &Module)> = BTreeMap::new();
        let mut all = Vec::new();
        for (name, items) in &resolved {
            let m = &self.modules[name];
            let mut flat = Vec::new();
            flat_items(items, &mut flat);
            for it in flat {
                if let Item::Fn(f) = it {
                    let a = &f.attrs;
                    if a.entry {
                        if let Some(e) = entry {
                            return Err(derr(
                                "module",
                                f.line,
                                &m.file,
                                format!(
                                    "a second `#[entry]`: the program's entry is already in {} (RFC-0008 4.4)",
                                    e.file
                                ),
                            ));
                        }
                        entry = Some(m);
                    }
                    if let Some(n) = a.interrupt
                        && let Some(prev) = irqs.insert(n, m)
                    {
                        return Err(derr(
                            "module",
                            f.line,
                            &m.file,
                            format!(
                                "a second handler for interrupt {n}: the first is in {} (RFC-0008 4.4)",
                                prev.file
                            ),
                        ));
                    }
                    if let Some(s) = &a.export
                        && let Some((prev, prev_line)) = exports.insert(s.clone(), (m, f.line))
                    {
                        return Err(derr(
                            "module",
                            f.line,
                            &m.file,
                            format!(
                                "symbol `{s}` is exported twice: in {} and in {} (RFC-0008 9.1)",
                                prev.file, m.file
                            ),
                        )
                        .with("other_file", prev.file.clone())
                        .with("other_line", prev_line.to_string()));
                    }
                    if a.export.is_none() {
                        symbols.insert(f.name.clone(), (m, f.line, "fn"));
                    }
                }
                if let Item::Global { name, line, .. } = it {
                    symbols.insert(name.clone(), (m, *line, "global"));
                }
                if let Item::Const { name, line, .. } = it {
                    symbols.insert(name.clone(), (m, *line, "const"));
                }
                if let Item::Extern { name: e, line, .. } = it {
                    match externs.get(e) {
                        Some((prev, pm)) => match extern_mismatch(prev, pm, it, m) {
                            Some((why, fix)) => {
                                return Err(derr(
                                    "module",
                                    *line,
                                    &m.file,
                                    format!(
                                        "`extern fn {e}` is declared differently in {} and {}: {why}. An extern is one program-wide symbol, so every declaration has the same parameter types, return type and capabilities (RFC-0008 4.3)",
                                        pm.file, m.file
                                    ),
                                )
                                .with("other_file", pm.file.clone())
                                .with("other_line", extern_line(prev).to_string())
                                .with("fix", fix));
                            }
                            None => continue,
                        },
                        None => {
                            externs.insert(e.clone(), (it.clone(), m));
                        }
                    }
                }
                if let Some(n) = item_name(it) {
                    owners.insert(n.to_string(), m.file.clone());
                }
            }
        }
        // An extern names a program-wide symbol, and the root's items keep their names in IR
        // (RFC-0008 4.2, 4.3): a root `fn input_len` and an `extern fn input_len` elsewhere
        // would be one symbol.
        for (e, (decl, em)) in &externs {
            if let Some((m, line, kind)) = symbols.get(e) {
                return Err(derr(
                    "module",
                    extern_line(decl),
                    &em.file,
                    format!(
                        "`extern fn {e}` in {} and `{kind} {e}` in {} (line {line}) are one symbol: externs are not namespaced and items of the root module keep their names (RFC-0008 4.2, 4.3)",
                        em.file, m.file
                    ),
                )
                .with("other_file", m.file.clone())
                .with("other_line", line.to_string())
                .with("fix", format!("rename `{e}` in {}", m.file)));
            }
        }
        // An exported symbol collides with no other IR-level name (section 9.1).
        for (s, (m, line)) in &exports {
            let other = if let Some((decl, em)) = externs.get(s) {
                Some((
                    format!("`extern fn {s}`"),
                    em.file.clone(),
                    extern_line(decl),
                ))
            } else {
                symbols
                    .get(s)
                    .map(|(om, l, kind)| (format!("`{kind} {s}`"), om.file.clone(), *l))
            };
            if let Some((what, file, l)) = other {
                return Err(derr(
                    "module",
                    *line,
                    &m.file,
                    format!(
                        "exported symbol `{s}` collides with {what} in {file} (line {l}): an exported symbol is no other item's or extern's name (RFC-0008 9.1)"
                    ),
                )
                .with("other_file", file)
                .with("other_line", l.to_string()));
            }
        }
        for m in self.modules.values() {
            if let Some((_, line)) = &m.f.panic
                && entry.is_none_or(|e| e.name != m.name)
            {
                return Err(derr(
                    "module",
                    *line,
                    &m.file,
                    "`#![panic(..)]` is allowed only in `main.onu`, the file that holds `#[entry]`: one panic strategy per image (RFC-0008 9.4)",
                ));
            }
        }
        let panic = entry.and_then(|e| e.f.panic.as_ref().map(|p| p.0.clone()));
        let mut seen_ext = BTreeSet::new();
        for items in resolved.into_values() {
            for it in items {
                match &it {
                    Item::Extern { name, .. } if !seen_ext.insert(name.clone()) => {}
                    _ => all.push(it),
                }
            }
        }
        if self.modules.values().any(|m| m.uses_text) {
            all.extend(super::text_library());
        }
        let module = lower::lower(&all, self.cand).map_err(source_diag)?;
        super::jni::thread_rule(&module).map_err(source_diag)?;
        Ok(Package {
            module,
            interfaces,
            panic,
            owners,
        })
    }
}

fn extern_line(it: &Item) -> usize {
    match it {
        Item::Extern { line, .. } => *line,
        _ => 0,
    }
}

/// How two declarations of one extern differ, and how to fix it; `None` when they agree.
/// Parameter names do not matter. The capability does: the program has one IR declaration
/// per extern and the capability checker reads `no_heap` from it, so a declaration that is
/// `no_heap` only because of its file's `#![cap(no_heap)]` still differs from one that is not.
fn extern_mismatch(a: &Item, am: &Module, b: &Item, bm: &Module) -> Option<(String, String)> {
    let (
        Item::Extern {
            name,
            params: pa,
            ret: ra,
            attrs: aa,
            must_use: ua,
            ..
        },
        Item::Extern {
            params: pb,
            ret: rb,
            attrs: ab,
            must_use: ub,
            ..
        },
    ) = (a, b)
    else {
        return None;
    };
    // The signature as written, with or without parameter names (types only to compare).
    let sig = |ps: &[parse::Param], r: &TyExpr, names: bool| {
        let ps: Vec<String> = ps
            .iter()
            .map(|p| {
                let mode = match p.mode {
                    parse::Mode::Let => "",
                    parse::Mode::Inout => "inout ",
                    parse::Mode::Sink => "sink ",
                };
                if names {
                    format!("{mode}{}: {}", p.name, ty_src(&p.ty))
                } else {
                    format!("{mode}{}", ty_src(&p.ty))
                }
            })
            .collect();
        match r {
            TyExpr::Unit => format!("({})", ps.join(", ")),
            r => format!("({}) -> {}", ps.join(", "), ty_src(r)),
        }
    };
    let (sa, sb) = (sig(pa, ra, false), sig(pb, rb, false));
    if sa != sb {
        return Some((
            format!("`{sa}` in {}, `{sb}` in {}", am.file, bm.file),
            format!(
                "declare `extern fn {name}{};` in {} as well",
                sig(pa, ra, true),
                bm.file
            ),
        ));
    }
    if aa.is_no_heap() != ab.is_no_heap() {
        let (yes, no) = if aa.is_no_heap() { (am, bm) } else { (bm, am) };
        let why = if yes.f.no_heap {
            format!(
                "it is `no_heap` in {} (its file starts with `#![cap(no_heap)]`) and not in {}",
                yes.file, no.file
            )
        } else {
            format!(
                "it is declared `#[cap(no_heap)]` in {} and not in {}",
                yes.file, no.file
            )
        };
        return Some((
            why,
            format!(
                "write `#[cap(no_heap)]` on the declaration in {} if the host function never allocates; otherwise call it only from files without `no_heap`",
                no.file
            ),
        ));
    }
    if ua != ub {
        let (yes, no) = if *ua { (am, bm) } else { (bm, am) };
        return Some((
            format!("it is `#[must_use]` in {} and not in {}", yes.file, no.file),
            format!(
                "write `#[must_use]` on the declaration in {} as well",
                no.file
            ),
        ));
    }
    if aa.import != ab.import {
        let lib = |a: &ir::Attrs| match &a.import {
            Some((l, _)) => format!("`#[import(c = \"{l}\")]`"),
            None => "no `#[import(…)]`".to_string(),
        };
        return Some((
            format!(
                "it has {} in {} and {} in {}",
                lib(aa),
                am.file,
                lib(ab),
                bm.file
            ),
            format!(
                "write the same `#[import(c = …)]` on every declaration of `{name}`: a symbol is bound to one library"
            ),
        ));
    }
    if aa != ab {
        return Some((
            "their capabilities differ".to_string(),
            format!("write the same `#[cap(..)]` attributes on every declaration of `{name}`"),
        ));
    }
    None
}

/// A diagnostic of the frontend's checks with IR names read as source paths.
fn source_diag(mut d: Diag) -> Diag {
    d.msg = src_names(&d.msg);
    d
}

/// A type as written in source: IR names of other modules read as paths (`pkg::a::S`).
pub(crate) fn ty_src(t: &TyExpr) -> String {
    match t {
        TyExpr::Named(n) => src_names(n),
        TyExpr::Generic(g, t) => format!("{g}<{}>", ty_src(t)),
        TyExpr::Array(t, n) => format!("[{}; {n}]", ty_src(t)),
        TyExpr::ArrayN(t, n) => format!("[{}; {}]", ty_src(t), src_names(n)),
        TyExpr::Slice(t) => format!("[{}]", ty_src(t)),
        TyExpr::Ref(m, t) => format!("&{}{}", if *m { "mut " } else { "" }, ty_src(t)),
        TyExpr::Ptr(s, t) => {
            let s = match s {
                ir::Space::Private => "",
                ir::Space::Shared => "shared ",
                ir::Space::Global => "global ",
                ir::Space::Host => "host ",
            };
            format!("*{s}{}", ty_src(t))
        }
        TyExpr::Result(a, b) => format!("Result<{}, {}>", ty_src(a), ty_src(b)),
        TyExpr::Fn {
            params,
            ret,
            unsafe_fn,
            no_heap,
            ui_thread,
        } => {
            let ps: Vec<String> = params.iter().map(ty_src).collect();
            format!(
                "{}{}{}fn({}){}",
                if *no_heap { "#[cap(no_heap)] " } else { "" },
                if *ui_thread { "#[cap(ui_thread)] " } else { "" },
                if *unsafe_fn { "unsafe " } else { "" },
                ps.join(", "),
                match &**ret {
                    TyExpr::Unit => String::new(),
                    r => format!(" -> {}", ty_src(r)),
                }
            )
        }
        TyExpr::Std(g, args, n) => {
            let mut parts: Vec<String> = args.iter().map(ty_src).collect();
            if let Some(n) = n {
                parts.push(n.to_string());
            }
            format!("{g}<{}>", parts.join(", "))
        }
        TyExpr::StdN(g, args, n) => {
            let mut parts: Vec<String> = args.iter().map(ty_src).collect();
            parts.push(src_names(n));
            format!("{g}<{}>", parts.join(", "))
        }
        TyExpr::Unit => "()".to_string(),
    }
}

/// Rewrites IR names of module items in a message to source paths: `pkg.a.S` and `@pkg.a.f`
/// read `pkg::a::S` and `pkg::a::f`.
pub fn src_names(msg: &str) -> String {
    let b = msg.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let ident_start = |i: usize| {
        b.get(i)
            .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
    };
    let mut out = String::with_capacity(msg.len());
    let mut i = 0;
    while i < b.len() {
        let starts =
            msg[i..].starts_with("pkg.") && (i == 0 || !ident(b[i - 1])) && ident_start(i + 4);
        if !starts {
            let c = msg[i..].chars().next().expect("in bounds");
            out.push(c);
            i += c.len_utf8();
            continue;
        }
        if out.ends_with('@') {
            out.pop();
        }
        out.push_str("pkg");
        i += 3;
        while i < b.len() && b[i] == b'.' && ident_start(i + 1) {
            out.push_str("::");
            i += 1;
            while i < b.len() && ident(b[i]) {
                out.push(b[i] as char);
                i += 1;
            }
        }
    }
    out
}

fn has_entry(items: &[Item]) -> bool {
    items.iter().any(|it| match it {
        Item::Fn(f) => f.attrs.entry,
        Item::Mod { items, .. } => has_entry(items),
        _ => false,
    })
}

/// The line of the first `#[entry]` function among `items` (inline modules included).
fn entry_line(items: &[Item]) -> Option<usize> {
    items.iter().find_map(|it| match it {
        Item::Fn(f) if f.attrs.entry => Some(f.line),
        Item::Mod { items, .. } => entry_line(items),
        _ => None,
    })
}

fn flat_items<'a>(items: &'a [Item], out: &mut Vec<&'a Item>) {
    for it in items {
        match it {
            Item::Mod { items, .. } => flat_items(items, out),
            _ => out.push(it),
        }
    }
}

fn item_name(it: &Item) -> Option<&str> {
    match it {
        Item::Fn(f) => Some(&f.name),
        Item::Extern { name, .. }
        | Item::Global { name, .. }
        | Item::Const { name, .. }
        | Item::Resource { name, .. }
        | Item::Class { name, .. }
        | Item::Struct { name, .. }
        | Item::Enum { name, .. } => Some(name),
        Item::Mod { .. } => None,
    }
}

/// Edit distance between two names (for candidates).
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cur = row[j + 1];
            row[j + 1] = (prev + usize::from(ca != cb)).min(row[j] + 1).min(cur + 1);
            prev = cur;
        }
    }
    row[b.len()]
}

/// `a::b…` paths written in a file, with their lines.
fn paths(toks: &[lex::Token]) -> Vec<(Vec<String>, usize)> {
    use lex::Tok;
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        // `use` lines are taken from the parsed, expanded paths: `use pkg::{a, b};` written
        // as tokens would look like a path to `pkg` itself.
        if matches!(&toks[i].tok, Tok::Ident(k) if k == "use") {
            while i < toks.len() && !matches!(toks[i].tok, Tok::Punct(";")) {
                i += 1;
            }
            continue;
        }
        if let Tok::Ident(first) = &toks[i].tok
            && matches!(toks.get(i + 1).map(|t| &t.tok), Some(Tok::Punct("::")))
        {
            let line = toks[i].line;
            let mut path = vec![first.clone()];
            let mut j = i + 1;
            while matches!(toks.get(j).map(|t| &t.tok), Some(Tok::Punct("::"))) {
                match toks.get(j + 1).map(|t| &t.tok) {
                    Some(Tok::Ident(s)) => {
                        path.push(s.clone());
                        j += 2;
                    }
                    _ => break,
                }
            }
            out.push((path, line));
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// A function's interface form: its signature and attributes, body `loop { }`, line 0.
fn stub(f: &FnDecl) -> FnDecl {
    FnDecl {
        name: f.name.clone(),
        params: f.params.clone(),
        ret: f.ret.clone(),
        attrs: f.attrs.clone(),
        body: vec![Stmt::Loop(Vec::new(), 0)],
        line: 0,
        tasks: None,
        tasks_n: None,
        jni: None,
        jni_on_load: false,
    }
}

fn zero_lines(it: &Item) -> Item {
    let mut it = it.clone();
    match &mut it {
        Item::Fn(f) => {
            *f = stub(f);
        }
        Item::Extern { line, .. }
        | Item::Global { line, .. }
        | Item::Const { line, .. }
        | Item::Resource { line, .. }
        | Item::Class { line, .. }
        | Item::Struct { line, .. }
        | Item::Enum { line, .. }
        | Item::Mod { line, .. } => *line = 0,
    }
    if let Item::Global { init, .. } = &mut it {
        init.line = 0;
    }
    // A const's initializer is its folded value (`consts::prepare` ran on the module).
    if let Item::Const { init, .. } = &mut it {
        super::consts::zero_lines(init);
    }
    it
}

/// Renames the types and functions in `map` wherever a declaration names them (bodies are
/// not visited: this is for interface declarations, whose bodies are stubs).
fn rename_item(it: &mut Item, map: &BTreeMap<String, String>) {
    fn ty(t: &mut TyExpr, map: &BTreeMap<String, String>) {
        match t {
            TyExpr::Named(n) => {
                if let Some(r) = map.get(n.as_str()) {
                    *n = r.clone();
                }
            }
            TyExpr::Generic(_, t)
            | TyExpr::Array(t, _)
            | TyExpr::ArrayN(t, _)
            | TyExpr::Slice(t)
            | TyExpr::Ref(_, t)
            | TyExpr::Ptr(_, t) => ty(t, map),
            TyExpr::Result(a, b) => {
                ty(a, map);
                ty(b, map);
            }
            TyExpr::Std(_, args, _) | TyExpr::StdN(_, args, _) => {
                args.iter_mut().for_each(|a| ty(a, map))
            }
            TyExpr::Fn { .. } => t.parts_mut().into_iter().for_each(|a| ty(a, map)),
            TyExpr::Unit => {}
        }
    }
    if map.is_empty() {
        return;
    }
    let name = |n: &mut String| {
        if let Some(r) = map.get(n.as_str()) {
            *n = r.clone();
        }
    };
    match it {
        Item::Fn(f) => {
            name(&mut f.name);
            f.params.iter_mut().for_each(|p| ty(&mut p.ty, map));
            ty(&mut f.ret, map);
        }
        Item::Extern { params, ret, .. } => {
            params.iter_mut().for_each(|p| ty(&mut p.ty, map));
            ty(ret, map);
        }
        Item::Global { ty: t, .. } => ty(t, map),
        Item::Const { ty: t, init, .. } => {
            ty(t, map);
            // The struct and enum names in a folded value.
            fn val(e: &mut Expr, map: &BTreeMap<String, String>) {
                match &mut e.kind {
                    ExprKind::StructLit(n, fs) => {
                        if let Some(r) = map.get(n.as_str()) {
                            *n = r.clone();
                        }
                        fs.iter_mut().for_each(|(_, x)| val(x, map));
                    }
                    ExprKind::Variant(Some(n), _, xs) => {
                        if let Some(r) = map.get(n.as_str()) {
                            *n = r.clone();
                        }
                        xs.iter_mut().for_each(|x| val(x, map));
                    }
                    ExprKind::ArrayList(xs) => xs.iter_mut().for_each(|x| val(x, map)),
                    _ => {}
                }
            }
            val(init, map);
        }
        Item::Resource {
            name: n,
            fields,
            drop,
            ..
        } => {
            name(n);
            fields.iter_mut().for_each(|(_, t)| ty(t, map));
            if let Some(d) = drop {
                name(d);
            }
        }
        Item::Struct {
            name: n, fields, ..
        }
        | Item::Class {
            name: n, fields, ..
        } => {
            name(n);
            fields.iter_mut().for_each(|(_, t)| ty(t, map));
        }
        Item::Enum {
            name: n, variants, ..
        } => {
            name(n);
            variants
                .iter_mut()
                .flat_map(|v| &mut v.1)
                .for_each(|t| ty(t, map));
        }
        Item::Mod { items, .. } => items.iter_mut().for_each(|i| rename_item(i, map)),
    }
}

/// The named types a type mentions.
fn ty_names(t: &TyExpr, out: &mut Vec<String>) {
    match t {
        TyExpr::Named(n) => out.push(n.clone()),
        TyExpr::Generic(_, t)
        | TyExpr::Array(t, _)
        | TyExpr::ArrayN(t, _)
        | TyExpr::Slice(t)
        | TyExpr::Ref(_, t)
        | TyExpr::Ptr(_, t) => ty_names(t, out),
        TyExpr::Result(a, b) => {
            ty_names(a, out);
            ty_names(b, out);
        }
        TyExpr::Std(_, args, _) | TyExpr::StdN(_, args, _) => {
            args.iter().for_each(|a| ty_names(a, out))
        }
        TyExpr::Fn { .. } => t.parts().into_iter().for_each(|a| ty_names(a, out)),
        TyExpr::Unit => {}
    }
}

/// An exported function's signature uses C-ABI types only: IR scalars and raw pointers
/// (RFC-0008 9.1).
fn c_abi(f: &FnDecl, file: &str) -> R<()> {
    fn scalar(t: &TyExpr) -> bool {
        match t {
            // RFC-0011 4.1: named types, function pointers and references are checked by the
            // lowering, which knows `#[layout(c)]` structs (`boundary_type`).
            TyExpr::Ptr(..)
            | TyExpr::Unit
            | TyExpr::Fn { .. }
            | TyExpr::Ref(..)
            | TyExpr::Named(_) => true,
            _ => false,
        }
    }
    for t in f.params.iter().map(|p| &p.ty).chain([&f.ret]) {
        if !scalar(t) {
            return Err(derr(
                "module",
                f.line,
                file,
                format!(
                    "exported `{}` takes or returns `{}`: an export uses C-ABI types only (integers, floats, bool, raw pointers; RFC-0008 9.1)",
                    f.attrs.export.as_deref().unwrap_or(&f.name),
                    ty_src(t)
                ),
            ));
        }
    }
    Ok(())
}

/// What an import names.
#[derive(Debug, Clone)]
enum Target {
    Module(Vec<String>),
    Item { module: String, name: String },
}

/// What a path resolves to.
#[derive(Debug, Clone)]
enum Found {
    Module(Vec<String>),
    Item {
        kind: Kind,
        ir: String,
        /// `pkg::a`
        module: String,
        /// The item's name in its module.
        name: String,
        /// The function's attributes, for capability checks across modules.
        attrs: Option<ir::Attrs>,
    },
}

/// Resolves and renames one module's items.
struct Rw<'a> {
    p: &'a Parsed,
    m: &'a Module,
    ifaces: &'a BTreeMap<String, Interface>,
    imports: BTreeMap<String, (Target, usize)>,
    locals: Vec<Vec<String>>,
    /// Attributes of the function being resolved.
    caps: ir::Attrs,
    fn_name: String,
    /// Bare names that resolved to nothing here but are `pub` items of other modules: if
    /// the module's check then fails on one, the error says which `use` brings it in. A name
    /// that the check accepts is a built-in (lookup: locals, items, imports, built-ins).
    hints: RefCell<Vec<Hint>>,
    /// IR names of the other modules' items this module names.
    used: RefCell<BTreeSet<String>>,
}

/// Whether `msg` mentions the bare name `name` as a whole path head: `` `E` ``, `` `E::B` ``
/// and `` `E { .. }` `` do; `` `pkg::E` `` (another module's item) and `` `Ex` `` do not.
fn mentions(msg: &str, name: &str) -> bool {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    msg.match_indices(name).any(|(i, _)| {
        let before = msg[..i].chars().next_back();
        let after = msg[i + name.len()..].chars().next();
        !before.is_some_and(|c| ident(c) || c == ':' || c == '.') && !after.is_some_and(ident)
    })
}

/// A name that is not in scope, the line, and the `use` lines that would bring it in.
#[derive(Debug, Clone)]
struct Hint {
    name: String,
    line: usize,
    cands: String,
}

impl Rw<'_> {
    fn err(&self, line: usize, msg: impl Into<String>) -> Diag {
        derr("module", line, &self.m.file, msg)
    }

    fn imports(&mut self) -> R<()> {
        for u in &self.m.f.uses {
            let line = u.line;
            match u.path[0].as_str() {
                "pkg" => {}
                "std" => {
                    return Err(self.err(
                        line,
                        "`std` is not split into modules in v0: its types and functions are in scope without `use` (RFC-0008 9.5 deferred)",
                    ));
                }
                _ => {
                    return Err(self.err(
                        line,
                        format!(
                            "`use {}`: paths are absolute; start with `pkg::` (RFC-0008 I1)",
                            u.path.join("::")
                        ),
                    ));
                }
            }
            if u.path.len() == 1 {
                return Err(self.err(line, "`use pkg;` imports nothing: name a module or item"));
            }
            let target = match self.walk(&u.path[..1], &u.path[1..], line)? {
                Found::Module(p) => {
                    if join(&p) == self.m.name {
                        return Err(self.err(line, "a module cannot import itself"));
                    }
                    Target::Module(p)
                }
                Found::Item { module, .. } if module == self.m.name => {
                    return Err(self.err(
                        line,
                        format!(
                            "`use {}` names an item of this module; write `{}` directly",
                            u.path.join("::"),
                            u.path.last().unwrap()
                        ),
                    ));
                }
                Found::Item { module, .. } => Target::Item {
                    module,
                    name: u.path.last().unwrap().clone(),
                },
            };
            if u.alias == "pkg" {
                return Err(self.err(
                    line,
                    format!(
                        "`use {} as pkg`: `pkg` names this package in every path and cannot be an import's name (RFC-0008 I1)",
                        u.path.join("::")
                    ),
                ));
            }
            if let Some(l) = self.m.table.get(&u.alias) {
                return Err(self.err(
                    line,
                    format!(
                        "import `{}` collides with the item `{}` defined at line {} (RFC-0008 7: no shadowing between items)",
                        u.alias, u.alias, l.line
                    ),
                ));
            }
            if let Some((_, prev)) = self.imports.insert(u.alias.clone(), (target, line)) {
                return Err(self.err(
                    line,
                    format!("`{}` is imported twice (first at line {prev})", u.alias),
                ));
            }
        }
        Ok(())
    }

    /// The item `name` of module `module`, as seen from this module.
    fn lookup(&self, module: &str, name: &str, line: usize) -> R<Found> {
        if module == self.m.name {
            return match self.m.table.get(name) {
                Some(l) => Ok(Found::Item {
                    kind: l.kind,
                    ir: l.ir.clone(),
                    module: module.to_string(),
                    name: name.to_string(),
                    attrs: None,
                }),
                None => Err(self.unresolved(module, name, line)),
            };
        }
        // Which names exist is read from the item tables (names only, never bodies), so a typo
        // or a module this one does not depend on is reported as unresolved, not as a missing
        // interface.
        if !self
            .p
            .modules
            .get(module)
            .is_some_and(|m| m.table.contains_key(name))
        {
            return Err(self.unresolved(module, name, line));
        }
        let Some(i) = self.ifaces.get(module) else {
            return Err(self.err(
                line,
                format!("the interface of `{module}` is needed to resolve `{module}::{name}`"),
            ));
        };
        if let Some(it) = i.items.get(name) {
            self.used.borrow_mut().insert(it.ir_name.clone());
            return Ok(Found::Item {
                kind: it.kind,
                ir: it.ir_name.clone(),
                module: module.to_string(),
                name: name.to_string(),
                attrs: match &it.decl {
                    Item::Fn(f) => Some(f.attrs.clone()),
                    _ => None,
                },
            });
        }
        if i.private.contains(name) {
            return Err(self
                .err(
                    line,
                    format!(
                        "`{module}::{name}` is private to its module ({}); mark it `pub` to use it from `{}` (RFC-0008 V1)",
                        i.file, self.m.name
                    ),
                )
                .with("item", format!("{module}::{name}"))
                .with("defined_in", i.file.clone())
                .with("fix", format!("write `pub` before `{name}` in {}", i.file)));
        }
        Err(self.unresolved(module, name, line))
    }

    /// Modules and `pub` items whose name is `name` or close to it, nearest first (RFC-0008
    /// 7: "the nearest candidates by path"). Reads names only.
    fn candidates(&self, name: &str) -> Vec<String> {
        let mut c: Vec<(usize, String)> = Vec::new();
        let max = if name.len() <= 3 { 1 } else { 2 };
        for t in &self.p.tree {
            let last = t.rsplit("::").next().unwrap_or(t);
            let d = distance(last, name);
            if t != "pkg" && d <= max {
                c.push((d, t.clone()));
            }
        }
        for m in self.p.modules.values() {
            for (n, l) in &m.table {
                let d = distance(n, name);
                if d <= max && (l.public || m.name == self.m.name) && l.kind != Kind::Extern {
                    c.push((d, format!("{}::{n}", m.name)));
                }
            }
        }
        c.sort();
        c.dedup();
        c.into_iter().map(|(_, p)| p).take(8).collect()
    }

    /// "No item" (and, since items and modules share one namespace, "no module") with the
    /// nearest candidates by path (RFC-0008 7).
    fn unresolved(&self, module: &str, name: &str, line: usize) -> Diag {
        let msg = if self.p.modules.contains_key(module) {
            format!("no module `{module}::{name}` and no item `{name}` in `{module}`")
        } else {
            format!("no module `{module}::{name}`: `{module}` is a directory, not a file")
        };
        self.with_candidates(self.err(line, msg), name)
    }

    fn with_candidates(&self, d: Diag, name: &str) -> Diag {
        let cands = self.candidates(name);
        if cands.is_empty() {
            d
        } else {
            d.with("candidates", cands.join(", "))
        }
    }

    /// Walks `rest` down from module `base`: child modules, then at most one item.
    fn walk(&self, base: &[String], rest: &[String], line: usize) -> R<Found> {
        let mut cur = base.to_vec();
        let mut i = 0;
        while i < rest.len() {
            let mut next = cur.clone();
            next.push(rest[i].clone());
            if !self.p.tree.contains(&join(&next)) {
                break;
            }
            cur = next;
            i += 1;
        }
        if i == rest.len() {
            return Ok(Found::Module(cur));
        }
        if i + 1 == rest.len() {
            return self.lookup(&join(&cur), &rest[i], line);
        }
        let here = join(&cur);
        if self
            .p
            .modules
            .get(&here)
            .is_some_and(|m| m.table.contains_key(&rest[i]))
        {
            return Err(self.err(
                line,
                format!(
                    "`{here}::{}` is not a module: it is an item of `{here}`, and a path continues only through modules",
                    rest[i]
                ),
            ));
        }
        let d = self.err(line, format!("no module `{here}::{}`", rest[i]));
        Err(self.with_candidates(d, &rest[i]))
    }

    /// Resolves a path (`x`, `m::x`, `pkg::a::x`, `pkg::a`); `None` when its first segment is
    /// not an item, import or `pkg` (a local, a built-in, a std type).
    fn resolve(&self, segs: &[String], line: usize) -> R<Option<Found>> {
        let first = segs[0].as_str();
        if first == "pkg" {
            return self.walk(&segs[..1], &segs[1..], line).map(Some);
        }
        if let Some(l) = self.m.table.get(first) {
            if segs.len() > 1 {
                return Ok(None);
            }
            return Ok(Some(Found::Item {
                kind: l.kind,
                ir: l.ir.clone(),
                module: self.m.name.clone(),
                name: first.to_string(),
                attrs: None,
            }));
        }
        match self.imports.get(first) {
            Some((Target::Module(p), _)) => self.walk(p, &segs[1..], line).map(Some),
            Some((Target::Item { module, name }, _)) if segs.len() == 1 => {
                self.lookup(module, name, line).map(Some)
            }
            _ => Ok(None),
        }
    }

    fn is_local(&self, n: &str) -> bool {
        self.locals.iter().any(|s| s.iter().any(|x| x == n))
    }
    fn bind(&mut self, n: &str) {
        if let Some(s) = self.locals.last_mut() {
            s.push(n.to_string());
        }
    }

    fn item(&mut self, it: &Item) -> R<Item> {
        let ir_of = |n: &str| {
            self.m
                .table
                .get(n)
                .map(|l| l.ir.clone())
                .unwrap_or_default()
        };
        Ok(match it {
            Item::Fn(f) => {
                let mut g = f.clone();
                g.name = ir_of(&f.name);
                self.caps = f.attrs.clone();
                self.fn_name = f.name.clone();
                self.locals = vec![f.params.iter().map(|p| p.name.clone()).collect()];
                for p in &mut g.params {
                    p.ty = self.ty(&p.ty, f.line)?;
                }
                g.ret = self.ty(&f.ret, f.line)?;
                if let Some(n) = &f.tasks_n {
                    g.tasks_n = Some(self.value_name(n, f.line)?);
                }
                g.body = self.block(&f.body)?;
                self.locals.clear();
                Item::Fn(g)
            }
            Item::Extern {
                name,
                params,
                ret,
                attrs,
                must_use,
                line,
            } => {
                let mut ps = params.clone();
                for p in &mut ps {
                    p.ty = self.ty(&p.ty, *line)?;
                }
                Item::Extern {
                    name: name.clone(),
                    params: ps,
                    ret: self.ty(ret, *line)?,
                    attrs: attrs.clone(),
                    must_use: *must_use,
                    line: *line,
                }
            }
            Item::Global {
                name,
                mutable,
                ty,
                init,
                line,
            } => Item::Global {
                name: ir_of(name),
                mutable: *mutable,
                ty: self.ty(ty, *line)?,
                init: self.expr(init)?,
                line: *line,
            },
            Item::Const {
                name,
                ty,
                init,
                line,
            } => Item::Const {
                name: ir_of(name),
                ty: self.ty(ty, *line)?,
                init: self.expr(init)?,
                line: *line,
            },
            Item::Resource {
                name,
                fields,
                drop,
                line,
            } => Item::Resource {
                name: ir_of(name),
                fields: self.fields(fields, *line)?,
                drop: drop.as_ref().map(|d| match self.m.table.get(d) {
                    Some(l) if l.kind == Kind::Fn => l.ir.clone(),
                    _ => d.clone(),
                }),
                line: *line,
            },
            Item::Class { name, fields, line } => Item::Class {
                name: ir_of(name),
                fields: self.fields(fields, *line)?,
                line: *line,
            },
            Item::Struct {
                name,
                fields,
                line,
                layout_c,
            } => Item::Struct {
                name: ir_of(name),
                fields: self.fields(fields, *line)?,
                line: *line,
                layout_c: *layout_c,
            },
            Item::Enum {
                name,
                variants,
                from,
                line,
            } => {
                let mut vs = Vec::new();
                for (v, tys) in variants {
                    let tys = tys
                        .iter()
                        .map(|t| self.ty(t, *line))
                        .collect::<R<Vec<_>>>()?;
                    vs.push((v.clone(), tys));
                }
                Item::Enum {
                    name: ir_of(name),
                    variants: vs,
                    from: from.clone(),
                    line: *line,
                }
            }
            Item::Mod {
                name,
                rc,
                items,
                line,
            } => Item::Mod {
                name: name.clone(),
                rc: *rc,
                items: items.iter().map(|i| self.item(i)).collect::<R<_>>()?,
                line: *line,
            },
        })
    }

    fn fields(&self, fs: &[(String, TyExpr)], line: usize) -> R<Vec<(String, TyExpr)>> {
        fs.iter()
            .map(|(n, t)| Ok((n.clone(), self.ty(t, line)?)))
            .collect()
    }

    fn ty(&self, t: &TyExpr, line: usize) -> R<TyExpr> {
        Ok(match t {
            TyExpr::Named(n) => {
                let segs: Vec<String> = n.split("::").map(str::to_string).collect();
                match self.resolve(&segs, line)? {
                    Some(Found::Item {
                        kind: Kind::Type,
                        ir,
                        ..
                    }) => TyExpr::Named(ir),
                    Some(_) => {
                        return Err(self.err(line, format!("`{n}` is not a type")));
                    }
                    None if segs.len() > 1 => {
                        return Err(self.err(line, format!("cannot resolve the type `{n}`")));
                    }
                    None => {
                        self.not_imported(n, Kind::Type, line)?;
                        t.clone()
                    }
                }
            }
            TyExpr::Generic(g, inner) => {
                TyExpr::Generic(g.clone(), Box::new(self.ty(inner, line)?))
            }
            TyExpr::Array(e, n) => TyExpr::Array(Box::new(self.ty(e, line)?), *n),
            TyExpr::ArrayN(e, n) => {
                TyExpr::ArrayN(Box::new(self.ty(e, line)?), self.value_name(n, line)?)
            }
            TyExpr::StdN(g, args, n) => TyExpr::StdN(
                g.clone(),
                args.iter().map(|a| self.ty(a, line)).collect::<R<_>>()?,
                self.value_name(n, line)?,
            ),
            TyExpr::Slice(e) => TyExpr::Slice(Box::new(self.ty(e, line)?)),
            TyExpr::Ref(m, e) => TyExpr::Ref(*m, Box::new(self.ty(e, line)?)),
            TyExpr::Ptr(s, e) => TyExpr::Ptr(*s, Box::new(self.ty(e, line)?)),
            TyExpr::Result(a, b) => {
                TyExpr::Result(Box::new(self.ty(a, line)?), Box::new(self.ty(b, line)?))
            }
            TyExpr::Std(g, args, n) => TyExpr::Std(
                g.clone(),
                args.iter().map(|a| self.ty(a, line)).collect::<R<_>>()?,
                *n,
            ),
            TyExpr::Fn {
                params,
                ret,
                unsafe_fn,
                no_heap,
                ui_thread,
            } => TyExpr::Fn {
                params: params.iter().map(|a| self.ty(a, line)).collect::<R<_>>()?,
                ret: Box::new(self.ty(ret, line)?),
                unsafe_fn: *unsafe_fn,
                no_heap: *no_heap,
                ui_thread: *ui_thread,
            },
            TyExpr::Unit => TyExpr::Unit,
        })
    }

    /// The IR name of the const that a length names (`[u8; N]`, `#[tasks(N)]`).
    fn value_name(&self, n: &str, line: usize) -> R<String> {
        // A local of that name would make the length mean something else than the code around
        // it reads (`consts` reports the same for one file).
        if self.is_local(n) {
            return Err(self
                .err(
                    line,
                    format!(
                        "`{n}` here names the const `{n}`, and a local `{n}` is in scope; rename one (a length is always a const)"
                    ),
                )
                .with("rule", "length_shadowed"));
        }
        let segs: Vec<String> = n.split("::").map(str::to_string).collect();
        Ok(match self.resolve(&segs, line)? {
            Some(Found::Item {
                kind: Kind::Global,
                ir,
                ..
            }) => ir,
            _ => {
                self.not_imported(n, Kind::Global, line)?;
                n.to_string()
            }
        })
    }

    /// A bare name that is not in scope but is a `pub` item of another module: say which
    /// `use` brings it in.
    fn not_imported(&self, n: &str, kind: Kind, line: usize) -> R<()> {
        // Names only (never bodies) of the other modules, for the hint.
        let cands: Vec<String> = self
            .p
            .modules
            .values()
            .filter(|m| m.name != self.m.name)
            .filter(|m| m.table.get(n).is_some_and(|l| l.public && l.kind == kind))
            .map(|m| format!("use {}::{n};", m.name))
            .collect();
        if !cands.is_empty() {
            self.hints.borrow_mut().push(Hint {
                name: n.to_string(),
                line,
                cands: cands.join(" | "),
            });
        }
        Ok(())
    }

    fn block(&mut self, b: &[Stmt]) -> R<Vec<Stmt>> {
        self.locals.push(Vec::new());
        let r = b.iter().map(|s| self.stmt(s)).collect();
        self.locals.pop();
        r
    }

    fn stmt(&mut self, s: &Stmt) -> R<Stmt> {
        Ok(match s {
            Stmt::Let {
                mutable,
                name,
                ty,
                init,
                line,
            } => {
                let ty = ty.as_ref().map(|t| self.ty(t, *line)).transpose()?;
                let init = self.expr(init)?;
                self.bind(name);
                Stmt::Let {
                    mutable: *mutable,
                    name: name.clone(),
                    ty,
                    init,
                    line: *line,
                }
            }
            Stmt::Assign {
                target,
                value,
                line,
            } => Stmt::Assign {
                target: self.expr(target)?,
                value: self.expr(value)?,
                line: *line,
            },
            Stmt::OpAssign {
                op,
                target,
                value,
                line,
            } => Stmt::OpAssign {
                op,
                target: self.expr(target)?,
                value: self.expr(value)?,
                line: *line,
            },
            Stmt::Expr(e) => Stmt::Expr(self.expr(e)?),
            Stmt::Tail(e) => Stmt::Tail(self.expr(e)?),
            Stmt::If { cond, then, els } => Stmt::If {
                cond: self.expr(cond)?,
                then: self.block(then)?,
                els: self.block(els)?,
            },
            Stmt::While { cond, body } => Stmt::While {
                cond: self.expr(cond)?,
                body: self.block(body)?,
            },
            Stmt::Loop(b, l) => Stmt::Loop(self.block(b)?, *l),
            Stmt::For {
                var,
                iter,
                end,
                body,
                line,
            } => {
                let iter = self.expr(iter)?;
                let end = match end {
                    Some((e, incl)) => Some((self.expr(e)?, *incl)),
                    None => None,
                };
                self.locals.push(vec![var.clone()]);
                let body = self.block(body);
                self.locals.pop();
                Stmt::For {
                    var: var.clone(),
                    iter,
                    end,
                    body: body?,
                    line: *line,
                }
            }
            Stmt::Labeled(l, s) => Stmt::Labeled(l.clone(), Box::new(self.stmt(s)?)),
            Stmt::Break(..) | Stmt::Continue(..) => s.clone(),
            Stmt::Return(e, l) => Stmt::Return(e.as_ref().map(|e| self.expr(e)).transpose()?, *l),
            Stmt::Critical(b, l) => Stmt::Critical(self.block(b)?, *l),
            Stmt::Block(b) => Stmt::Block(self.block(b)?),
            Stmt::Shared { name, ty, line } => {
                let ty = self.ty(ty, *line)?;
                self.bind(name);
                Stmt::Shared {
                    name: name.clone(),
                    ty,
                    line: *line,
                }
            }
            Stmt::Unsafe(b) => Stmt::Unsafe(self.block(b)?),
            Stmt::Match { scrut, arms, line } => {
                let scrut = self.expr(scrut)?;
                let mut out = Vec::new();
                for (p, body) in arms {
                    self.locals.push(Vec::new());
                    let r = self.pat(p, *line).and_then(|p| Ok((p, self.block(body)?)));
                    self.locals.pop();
                    out.push(r?);
                }
                Stmt::Match {
                    scrut,
                    arms: out,
                    line: *line,
                }
            }
        })
    }

    fn pat(&mut self, p: &Pat, line: usize) -> R<Pat> {
        Ok(match p {
            Pat::Wild => Pat::Wild,
            Pat::Unit => Pat::Unit,
            Pat::Bind(n) => {
                self.bind(n);
                Pat::Bind(n.clone())
            }
            Pat::Variant(q, v, subs) => {
                let q = match q {
                    Some(q) => Some(self.enum_path(q, line)?),
                    None => None,
                };
                let subs = subs.iter().map(|s| self.pat(s, line)).collect::<R<_>>()?;
                Pat::Variant(q, v.clone(), subs)
            }
        })
    }

    /// The qualifier of `E::V`: an enum, by name or path.
    fn enum_path(&self, q: &str, line: usize) -> R<String> {
        let segs: Vec<String> = q.split("::").map(str::to_string).collect();
        Ok(match self.resolve(&segs, line)? {
            Some(Found::Item {
                kind: Kind::Type,
                ir,
                ..
            }) => ir,
            Some(_) => return Err(self.err(line, format!("`{q}` is not an enum"))),
            None => {
                if segs.len() == 1 {
                    self.not_imported(q, Kind::Type, line)?;
                }
                q.to_string()
            }
        })
    }

    /// A call into another module from `no_heap` or `gpu` code needs the callee's capability,
    /// read from its module's interface (RFC-0008 6, 9.2).
    fn cross_call(&self, f: &Found, line: usize) -> R<()> {
        let Found::Item {
            module,
            name,
            attrs: Some(a),
            ..
        } = f
        else {
            return Ok(());
        };
        if *module == self.m.name {
            return Ok(());
        }
        let file = self
            .ifaces
            .get(module)
            .map(|i| i.file.as_str())
            .unwrap_or("?");
        let (cap, missing, fix) = if self.caps.gpu && !a.gpu {
            ("gpu", true, format!("mark it `#[cap(gpu)]` in {file}"))
        } else if self.caps.is_no_heap() && !a.is_no_heap() {
            (
                "no_heap",
                true,
                format!(
                    "add `#![cap(no_heap)]` at the start of {file} (or `#[cap(no_heap)]` on the function)"
                ),
            )
        } else {
            ("", false, String::new())
        };
        if !missing {
            return Ok(());
        }
        Err(Diag::new(
            "capability",
            line,
            format!(
                "`{}` is `{cap}` but calls `{module}::{name}` from {file}, which is not (RFC-0008 9.2)",
                self.fn_name
            ),
        )
        .with("cap", cap)
        .with("fn", self.fn_name.clone())
        .with("callee", format!("{module}::{name}"))
        .with("callee_file", file.to_string())
        .with("fix", fix)
        .with("file", self.m.file.clone()))
    }

    fn exprs(&mut self, es: &[Expr]) -> R<Vec<Expr>> {
        es.iter().map(|e| self.expr(e)).collect()
    }

    fn expr(&mut self, e: &Expr) -> R<Expr> {
        let line = e.line;
        let b = |s: &mut Self, x: &Expr| s.expr(x).map(Box::new);
        let kind = match &e.kind {
            ExprKind::Int(..)
            | ExprKind::Bool(_)
            | ExprKind::Unit
            | ExprKind::Float(..)
            | ExprKind::Bytes(_)
            | ExprKind::Str(_) => e.kind.clone(),
            ExprKind::Var(n) => {
                if self.is_local(n) {
                    e.kind.clone()
                } else {
                    match self.resolve(std::slice::from_ref(n), line)? {
                        Some(Found::Item {
                            kind: Kind::Global,
                            ir,
                            ..
                        }) => ExprKind::Var(ir),
                        // A function as a value: its address (RFC-0011 4.2).
                        Some(Found::Item {
                            kind: Kind::Fn, ir, ..
                        }) => ExprKind::Var(ir),
                        Some(_) => e.kind.clone(),
                        None => {
                            self.not_imported(n, Kind::Global, line)?;
                            e.kind.clone()
                        }
                    }
                }
            }
            ExprKind::Bin(op, a, c) => ExprKind::Bin(op, b(self, a)?, b(self, c)?),
            ExprKind::Not(a) => ExprKind::Not(b(self, a)?),
            ExprKind::Neg(a) => ExprKind::Neg(b(self, a)?),
            // `export_addr(f)` names a function, not a value: resolve it as one.
            ExprKind::Call(name, args)
                if name == lower::BUILTIN_FNS[1]
                    && matches!(
                        args.as_slice(),
                        [Expr {
                            kind: ExprKind::Var(_),
                            ..
                        }]
                    ) =>
            {
                let ExprKind::Var(n) = &args[0].kind else {
                    unreachable!()
                };
                if self.is_local(n) {
                    return Err(self.err(
                        line,
                        format!("`export_addr({n})`: `{n}` is a local, not a function"),
                    ));
                }
                let f = match self.resolve(std::slice::from_ref(n), line)? {
                    Some(f @ Found::Item { kind: Kind::Fn, .. }) => f,
                    _ => {
                        return Err(self.err(
                            line,
                            format!("`export_addr({n})`: `{n}` is not a function in scope"),
                        ));
                    }
                };
                self.cross_call(&f, line)?;
                let Found::Item { ir, .. } = f else {
                    unreachable!()
                };
                ExprKind::Call(
                    name.clone(),
                    vec![Expr {
                        kind: ExprKind::Var(ir),
                        line: args[0].line,
                        text: Default::default(),
                    }],
                )
            }
            ExprKind::Call(name, args) => {
                let args = self.exprs(args)?;
                if let Some((t, op)) = name.split_once("::") {
                    // `task::start(…)` of an `async fn` of this module; `gpu::…` intrinsics.
                    let t = match self.m.table.get(t) {
                        Some(l) if l.kind == Kind::Fn => l.ir.clone(),
                        _ => t.to_string(),
                    };
                    ExprKind::Call(format!("{t}::{op}"), args)
                } else if name.contains('.') {
                    ExprKind::Call(name.clone(), args)
                } else {
                    match self.resolve(std::slice::from_ref(name), line)? {
                        Some(
                            f @ Found::Item {
                                kind: Kind::Fn | Kind::Extern,
                                ..
                            },
                        ) => {
                            self.cross_call(&f, line)?;
                            let Found::Item { ir, .. } = f else {
                                unreachable!()
                            };
                            ExprKind::Call(ir, args)
                        }
                        Some(_) => ExprKind::Call(name.clone(), args),
                        None => {
                            self.not_imported(name, Kind::Fn, line)?;
                            ExprKind::Call(name.clone(), args)
                        }
                    }
                }
            }
            ExprKind::Method(r, n, args) => {
                ExprKind::Method(b(self, r)?, n.clone(), self.exprs(args)?)
            }
            ExprKind::Static(t, f, args) => {
                ExprKind::Static(self.ty(t, line)?, f.clone(), self.exprs(args)?)
            }
            ExprKind::Cast(a, t) => ExprKind::Cast(b(self, a)?, self.ty(t, line)?),
            ExprKind::UnsafeBlock(stmts, x) => {
                self.locals.push(Vec::new());
                let r = stmts
                    .iter()
                    .map(|s| self.stmt(s))
                    .collect::<R<Vec<_>>>()
                    .and_then(|ss| Ok((ss, b(self, x)?)));
                self.locals.pop();
                let (ss, x) = r?;
                ExprKind::UnsafeBlock(ss, x)
            }
            ExprKind::Index(a, i) => ExprKind::Index(b(self, a)?, b(self, i)?),
            ExprKind::Span(a, c) => ExprKind::Span(b(self, a)?, b(self, c)?),
            ExprKind::ArrayRepeat(a, n) => ExprKind::ArrayRepeat(b(self, a)?, *n),
            ExprKind::ArrayRepeatN(a, n) => {
                ExprKind::ArrayRepeatN(b(self, a)?, self.value_name(n, line)?)
            }
            ExprKind::ArrayList(xs) => ExprKind::ArrayList(self.exprs(xs)?),
            ExprKind::ConstText(n, i) => ExprKind::ConstText(n.clone(), b(self, i)?),
            ExprKind::Range(a, lo, hi) => ExprKind::Range(b(self, a)?, b(self, lo)?, b(self, hi)?),
            ExprKind::Inout(a) => ExprKind::Inout(b(self, a)?),
            ExprKind::MutBorrow(a) => ExprKind::MutBorrow(b(self, a)?),
            ExprKind::Deref(a) => ExprKind::Deref(b(self, a)?),
            ExprKind::Field(a, f) => ExprKind::Field(b(self, a)?, f.clone()),
            ExprKind::StructLit(n, fs) => {
                let segs: Vec<String> = n.split("::").map(str::to_string).collect();
                let name = match self.resolve(&segs, line)? {
                    Some(Found::Item {
                        kind: Kind::Type,
                        ir,
                        ..
                    }) => ir,
                    _ => {
                        self.not_imported(n, Kind::Type, line)?;
                        n.clone()
                    }
                };
                let mut out = Vec::new();
                for (f, x) in fs {
                    out.push((f.clone(), self.expr(x)?));
                }
                ExprKind::StructLit(name, out)
            }
            ExprKind::Variant(None, v, args) => {
                ExprKind::Variant(None, v.clone(), self.exprs(args)?)
            }
            ExprKind::Variant(Some(q), v, args) => {
                let args = self.exprs(args)?;
                let segs: Vec<String> = q.split("::").map(str::to_string).collect();
                match self.resolve(&segs, line)? {
                    Some(Found::Item {
                        kind: Kind::Type,
                        ir,
                        ..
                    }) => ExprKind::Variant(Some(ir), v.clone(), args),
                    Some(Found::Module(p)) => match self.walk(&p, std::slice::from_ref(v), line)? {
                        f @ Found::Item {
                            kind: Kind::Fn | Kind::Extern,
                            ..
                        } => {
                            self.cross_call(&f, line)?;
                            let Found::Item { ir, .. } = f else {
                                unreachable!()
                            };
                            ExprKind::Call(ir, args)
                        }
                        Found::Item {
                            kind: Kind::Global,
                            ir,
                            ..
                        } if args.is_empty() => ExprKind::Var(ir),
                        _ => {
                            return Err(self.err(
                                line,
                                format!("`{q}::{v}` is not a function, global or enum variant"),
                            ));
                        }
                    },
                    Some(_) => {
                        return Err(self.err(line, format!("`{q}` is not an enum or module")));
                    }
                    None => {
                        if segs.len() == 1 {
                            self.not_imported(q, Kind::Type, line)?;
                        }
                        ExprKind::Variant(Some(q.clone()), v.clone(), args)
                    }
                }
            }
            ExprKind::Try(a) => ExprKind::Try(b(self, a)?),
            ExprKind::Await(a) => ExprKind::Await(b(self, a)?),
            ExprKind::Block(stmts, tail) => {
                self.locals.push(Vec::new());
                let r = stmts
                    .iter()
                    .map(|s| self.stmt(s))
                    .collect::<R<Vec<_>>>()
                    .and_then(|ss| Ok((ss, tail.as_ref().map(|t| b(self, t)).transpose()?)));
                self.locals.pop();
                let (ss, tail) = r?;
                ExprKind::Block(ss, tail)
            }
            ExprKind::If(c, t, els) => ExprKind::If(
                b(self, c)?,
                b(self, t)?,
                els.as_ref().map(|e| b(self, e)).transpose()?,
            ),
            ExprKind::Match(scrut, arms) => {
                let scrut = b(self, scrut)?;
                let mut out = Vec::new();
                for (p, body) in arms {
                    self.locals.push(Vec::new());
                    let r = self.pat(p, line).and_then(|p| Ok((p, self.expr(body)?)));
                    self.locals.pop();
                    out.push(r?);
                }
                ExprKind::Match(scrut, out)
            }
            ExprKind::Return(v) => ExprKind::Return(v.as_ref().map(|v| b(self, v)).transpose()?),
            ExprKind::Break(_) | ExprKind::Continue(_) => e.kind.clone(),
        };
        Ok(Expr {
            kind,
            line,
            text: Default::default(),
        })
    }
}
