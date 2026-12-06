//! `const` items (RFC-0012 4.1, ADR-0012 step 4).
//!
//! [`prepare`] runs before lowering, on the whole program (or, for a package, on each module
//! with the folded consts of the modules it imports). It
//! - evaluates every `const` at compile time, by the run-time rules: a scalar part that is not
//!   a literal is lowered to a tiny program and run on the reference interpreter, so a folded
//!   value is exactly what the same expression gives at run time, and an operation that would
//!   trap there is a compile error that names it. A cycle between consts names every member;
//! - replaces each `[T; N]`, `FixedVec<T, N>`, `[x; N]` and `#[tasks(N)]` whose `N` names a
//!   `u32` const by the number;
//! - replaces each use of a scalar, text, struct or enum const by its value (a const is a value,
//!   not a place), and each `NAMES[i]` of a table of text by [`ExprKind::ConstText`];
//! - rejects uses that the rules forbid: `&mut C`, assigning to a const, whole uses and views of a
//!   const that holds references (`const_of_views`).
//!
//! Array consts of scalars stay names: lowering gives each one typed IR `rodata` ([`Table`]),
//! which indexing, views and `for` read like any immutable global array.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::lower::const_of_views;
use super::parse::{Expr, ExprKind, FnDecl, Item, Pat, Stmt, TyExpr};
use crate::Diag;
use crate::ir::{Lit, Ty};

type R<T> = Result<T, Diag>;

fn err(line: usize, msg: impl Into<String>) -> Diag {
    Diag::new("type", line, msg)
}

/// The most scalar values (and texts) one const may hold (ADR-0042 decision 10). A const is
/// folded element by element and its array becomes IR `rodata` with one literal per scalar,
/// so `const T: [u32; 16000000] = [7; 16000000];` took gigabytes to compile. The largest
/// const in the repository holds 256; a const over the limit is a compile error.
pub const CONST_LEAVES_LIMIT: u64 = 1 << 16;

/// The scalar values a value of `t` holds (an enum: its tag and its largest variant), up to
/// `u64::MAX`.
fn const_leaves(t: &CTy) -> u64 {
    match t {
        CTy::Array(e, n) => const_leaves(e).saturating_mul(*n),
        CTy::Struct(_, fs) => fs
            .iter()
            .fold(0u64, |a, (_, f)| a.saturating_add(const_leaves(f))),
        CTy::Enum(_, vs) => vs
            .iter()
            .map(|(_, ps)| {
                ps.iter()
                    .fold(0u64, |a, p| a.saturating_add(const_leaves(p)))
            })
            .max()
            .unwrap_or(0)
            .saturating_add(1),
        _ => 1,
    }
}

/// The type of a const value.
#[derive(Debug, Clone, PartialEq)]
enum CTy {
    Int { signed: bool, bits: u8 },
    Float(u8),
    Bool,
    Str,
    Array(Box<CTy>, u64),
    Struct(String, Vec<(String, CTy)>),
    Enum(String, Vec<(String, Vec<CTy>)>),
}

impl CTy {
    fn scalar(&self) -> bool {
        matches!(self, CTy::Int { .. } | CTy::Float(_) | CTy::Bool)
    }

    /// The suffix of a scalar literal of this type (`u32`, `f64`, …).
    fn suffix(&self) -> String {
        match self {
            CTy::Int { signed, bits } => format!("{}{bits}", if *signed { "i" } else { "u" }),
            CTy::Float(b) => format!("f{b}"),
            _ => String::new(),
        }
    }

    fn name(&self) -> String {
        match self {
            CTy::Bool => "bool".into(),
            CTy::Str => "&str".into(),
            CTy::Array(e, n) => format!("[{}; {n}]", e.name()),
            CTy::Struct(n, _) | CTy::Enum(n, _) => n.clone(),
            t => t.suffix(),
        }
    }

    /// The scalar leaf of an array of scalars (nested arrays included).
    fn leaf(&self) -> Option<&CTy> {
        match self {
            CTy::Array(e, _) => e.leaf(),
            t if t.scalar() => Some(t),
            _ => None,
        }
    }

    fn ir(&self) -> Option<Ty> {
        Some(match self {
            CTy::Int { signed, bits } => Ty::Int {
                signed: *signed,
                bits: *bits,
            },
            CTy::Float(b) => Ty::Float { bits: *b },
            CTy::Bool => Ty::Bool,
            CTy::Array(e, n) => Ty::Array(Box::new(e.ir()?), *n),
            _ => return None,
        })
    }

    /// The type as source writes it, for the program that evaluates a scalar.
    fn ty_expr(&self) -> TyExpr {
        match self {
            CTy::Str => TyExpr::Ref(false, Box::new(TyExpr::Named("str".into()))),
            CTy::Array(e, n) => TyExpr::Array(Box::new(e.ty_expr()), *n),
            CTy::Struct(n, _) | CTy::Enum(n, _) => TyExpr::Named(n.clone()),
            CTy::Bool => TyExpr::Named("bool".into()),
            t => TyExpr::Named(t.suffix()),
        }
    }
}

/// A `const` that lowering stores as typed read-only data: an array of scalars, or a table of
/// text (one byte blob `@NAME.text` plus `@NAME`, a `[u32; 2N]` of offsets and lengths).
#[derive(Debug, Clone, PartialEq)]
pub enum Table {
    Scalars {
        name: String,
        ty: Ty,
        elems: Vec<Lit>,
    },
    Texts {
        name: String,
        texts: Vec<String>,
    },
}

impl Table {
    pub fn name(&self) -> &str {
        match self {
            Table::Scalars { name, .. } | Table::Texts { name, .. } => name,
        }
    }
}

/// What a use of a const becomes.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    /// Its value, in place of the name.
    Value,
    /// A name of read-only data (an array of scalars).
    Array,
    /// A table of text, read only by index.
    Texts,
}

fn use_of(t: &CTy) -> Use {
    match t {
        CTy::Array(e, _) if **e == CTy::Str => Use::Texts,
        CTy::Array(..) => Use::Array,
        _ => Use::Value,
    }
}

/// Every const of `items` evaluated, every const length replaced, every use of a const replaced
/// by its value (see the module comment). `context` holds declarations the items may name but
/// that are not part of the output: the folded consts and the types of the modules a module
/// imports. Returns the items (each const's initializer is now its folded value) and the
/// consts that lowering stores as read-only data.
pub fn prepare(mut items: Vec<Item>, context: &[Item]) -> R<(Vec<Item>, Vec<Table>)> {
    // The declarations, apart from the items they rewrite (a program without consts needs none:
    // its const lengths, if any, name no const).
    let mut found = Vec::new();
    flat(&items, &mut found);
    let snapshot = if found.iter().any(|i| matches!(i, Item::Const { .. })) {
        items.clone()
    } else {
        Vec::new()
    };
    let mut all = Vec::new();
    flat(&snapshot, &mut all);
    let own: Vec<String> = all
        .iter()
        .filter_map(|i| match i {
            Item::Const { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect();
    flat(context, &mut all);
    let mut ev = Ev::new(&all);
    for n in &own {
        ev.get(n, 0)?;
    }
    let mut tables = Vec::new();
    for n in &own {
        let (t, v) = &ev.done[n];
        match use_of(t) {
            Use::Value => {}
            Use::Array => {
                let mut elems = Vec::new();
                leaves(v, &mut elems);
                tables.push(Table::Scalars {
                    name: n.clone(),
                    ty: t.ir().expect("an array of scalars"),
                    elems,
                });
            }
            Use::Texts => {
                let ExprKind::ArrayList(es) = &v.kind else {
                    unreachable!("folded")
                };
                let texts = es
                    .iter()
                    .map(|e| match &e.kind {
                        ExprKind::Str(s) => s.clone(),
                        _ => unreachable!("folded"),
                    })
                    .collect();
                tables.push(Table::Texts {
                    name: n.clone(),
                    texts,
                });
            }
        }
    }
    let mut sb = Subst {
        ev: &mut ev,
        scopes: Vec::new(),
        fresh: 0,
    };
    sb.items(&mut items)?;
    Ok((items, tables))
}

fn flat<'a>(items: &'a [Item], out: &mut Vec<&'a Item>) {
    for it in items {
        match it {
            Item::Mod { items, .. } => flat(items, out),
            _ => out.push(it),
        }
    }
}

/// The scalar literals of a folded array, in order.
fn leaves(v: &Expr, out: &mut Vec<Lit>) {
    match &v.kind {
        ExprKind::ArrayList(es) => es.iter().for_each(|e| leaves(e, out)),
        ExprKind::Int(i, _) => out.push(Lit::Int(*i)),
        ExprKind::Float(d, f, _) => out.push(Lit::Float(*d, *f)),
        ExprKind::Bool(b) => out.push(Lit::Bool(*b)),
        _ => unreachable!("an array of scalars"),
    }
}

fn at(e: &Expr, line: usize) -> Expr {
    let mut e = e.clone();
    set_line(&mut e, line);
    e
}

/// A folded value at another line (each use reports at its own line).
fn set_line(e: &mut Expr, line: usize) {
    e.line = line;
    match &mut e.kind {
        ExprKind::ArrayList(es) | ExprKind::Variant(_, _, es) => {
            es.iter_mut().for_each(|x| set_line(x, line))
        }
        ExprKind::StructLit(_, fs) => fs.iter_mut().for_each(|(_, x)| set_line(x, line)),
        _ => {}
    }
}

/// A folded value with every line 0 (interfaces do not change when code moves).
pub fn zero_lines(e: &mut Expr) {
    set_line(e, 0);
}

struct Decl<'a> {
    ty: &'a TyExpr,
    init: &'a Expr,
    line: usize,
}

struct Ev<'a> {
    decls: HashMap<&'a str, Decl<'a>>,
    structs: HashMap<&'a str, &'a [(String, TyExpr)]>,
    enums: HashMap<&'a str, &'a [(String, Vec<TyExpr>)]>,
    /// Resources and classes, for the message that a const holds plain data.
    owned: HashSet<&'a str>,
    done: BTreeMap<String, (CTy, Expr)>,
    /// Consts being evaluated, outermost first (a cycle is a suffix of it).
    stack: Vec<String>,
    /// Struct and enum types being resolved (a type that contains itself is lowering's error).
    types: Vec<String>,
    /// The const whose initializer is being folded, for messages.
    current: String,
}

impl<'a> Ev<'a> {
    fn new(all: &[&'a Item]) -> Self {
        let mut ev = Ev {
            decls: HashMap::new(),
            structs: HashMap::new(),
            enums: HashMap::new(),
            owned: HashSet::new(),
            done: BTreeMap::new(),
            stack: Vec::new(),
            types: Vec::new(),
            current: String::new(),
        };
        for it in all {
            match it {
                Item::Const {
                    name,
                    ty,
                    init,
                    line,
                } => {
                    ev.decls.entry(name).or_insert(Decl {
                        ty,
                        init,
                        line: *line,
                    });
                }
                Item::Struct { name, fields, .. } => {
                    ev.structs.insert(name, fields);
                }
                Item::Enum { name, variants, .. } => {
                    ev.enums.insert(name, variants);
                }
                Item::Resource { name, .. } | Item::Class { name, .. } => {
                    ev.owned.insert(name);
                }
                _ => {}
            }
        }
        ev
    }

    fn is_const(&self, n: &str) -> bool {
        self.decls.contains_key(n)
    }

    /// The type and folded value of const `n`, evaluating it first if needed.
    fn get(&mut self, n: &str, line: usize) -> R<(CTy, Expr)> {
        if let Some(v) = self.done.get(n) {
            return Ok(v.clone());
        }
        if let Some(k) = self.stack.iter().position(|s| s == n) {
            let cycle: Vec<String> = self.stack[k..].to_vec();
            let first = &self.decls[cycle[0].as_str()];
            let path = cycle
                .iter()
                .chain(std::iter::once(&cycle[0]))
                .map(|c| format!("`{c}`"))
                .collect::<Vec<_>>()
                .join(" -> ");
            return Err(err(
                first.line.max(line),
                format!("const cycle: {path}; a const cannot depend on itself (RFC-0012 4.1)"),
            )
            .with("cycle", cycle.join(", ")));
        }
        let d = self
            .decls
            .get(n)
            .ok_or_else(|| err(line, format!("`{n}` is not a const")))?;
        let (ty, init, dl) = (d.ty, d.init, d.line);
        self.stack.push(n.to_string());
        let saved = std::mem::replace(&mut self.current, n.to_string());
        let r = self.cty(ty, dl, true).and_then(|t| {
            let k = const_leaves(&t);
            if k > CONST_LEAVES_LIMIT {
                return Err(err(
                    dl,
                    format!(
                        "const `{n}` holds {k} values, more than a const may ({CONST_LEAVES_LIMIT}; ADR-0042): it is folded and stored value by value, so make it a `global var` or compute it at run time"
                    ),
                )
                .with("rule", "const_too_large"));
            }
            let v = self.fold(init, &t)?;
            Ok((t, v))
        });
        self.current = saved;
        self.stack.pop();
        let v = r?;
        self.done.insert(n.to_string(), v.clone());
        Ok(v)
    }

    /// The value of the `u32` const `n` as a length or capacity.
    fn len(&mut self, n: &str, line: usize) -> R<u64> {
        if !self.is_const(n) {
            return Err(err(
                line,
                format!("`{n}` is not a const: a length is a number or a `u32` const"),
            ));
        }
        match self.get(n, line)? {
            (
                CTy::Int {
                    signed: false,
                    bits: 32,
                },
                Expr {
                    kind: ExprKind::Int(v, _),
                    ..
                },
            ) => Ok(v as u64),
            (t, _) => Err(err(
                line,
                format!(
                    "`{n}` is a `{}` const; a length or capacity is a `u32` const",
                    t.name()
                ),
            )),
        }
    }

    /// The type of a const. `top`: the const's own type (a `&str` may stand there, or as the
    /// elements of an array there, and nowhere else in stage 2).
    fn cty(&mut self, t: &TyExpr, line: usize, top: bool) -> R<CTy> {
        let no = |what: &str| {
            Err(err(
                line,
                format!(
                    "a const holds plain data: {what} (RFC-0012 4.1: integers, floats, `bool`, `&str`, arrays, plain structs and enums)"
                ),
            ))
        };
        Ok(match t {
            TyExpr::Named(n) => match n.as_str() {
                "bool" => CTy::Bool,
                "f32" => CTy::Float(32),
                "f64" => CTy::Float(64),
                "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64" => CTy::Int {
                    signed: n.starts_with('i'),
                    bits: n[1..].parse().unwrap(),
                },
                _ if self.structs.contains_key(n.as_str()) => {
                    if self.types.contains(n) {
                        return Err(err(line, format!("`{n}` contains itself")));
                    }
                    self.types.push(n.clone());
                    let fields = self.structs[n.as_str()];
                    let mut fs = Vec::new();
                    for (f, ft) in fields {
                        let ct = self.cty(ft, line, false);
                        fs.push((f.clone(), ct?));
                    }
                    self.types.pop();
                    CTy::Struct(n.clone(), fs)
                }
                _ if self.enums.contains_key(n.as_str()) => {
                    if self.types.contains(n) {
                        return Err(err(line, format!("`{n}` contains itself")));
                    }
                    self.types.push(n.clone());
                    let variants = self.enums[n.as_str()];
                    let mut vs = Vec::new();
                    for (v, ps) in variants {
                        let mut ts = Vec::new();
                        for p in ps {
                            ts.push(self.cty(p, line, false)?);
                        }
                        vs.push((v.clone(), ts));
                    }
                    self.types.pop();
                    CTy::Enum(n.clone(), vs)
                }
                _ if self.owned.contains(n.as_str()) => {
                    return no(&format!("`{n}` owns a resource"));
                }
                _ => return no(&format!("`{n}` is not a type it can hold")),
            },
            TyExpr::Ref(false, inner) if **inner == TyExpr::Named("str".into()) => {
                if !top {
                    return Err(const_of_views(
                        line,
                        "a const holds `&str` only as its own type or as the elements of an array: not in a struct, enum or nested array",
                    ));
                }
                CTy::Str
            }
            TyExpr::Ref(..) => {
                return no("no reference other than a text literal (`&str`)");
            }
            TyExpr::Array(e, n) => {
                let et = self.cty(e, line, top && matches!(**e, TyExpr::Ref(..)))?;
                self.array_ty(et, *n, line)?
            }
            TyExpr::ArrayN(e, c) => {
                let n = self.len(c, line)?;
                let et = self.cty(e, line, top && matches!(**e, TyExpr::Ref(..)))?;
                self.array_ty(et, n, line)?
            }
            TyExpr::Ptr(..) => return no("no raw pointer"),
            TyExpr::Fn { .. } => return no("no function pointer"),
            TyExpr::Std(g, ..) | TyExpr::StdN(g, ..) => {
                return no(&format!("no collection (`{g}`)"));
            }
            TyExpr::Generic(g, _) if g == "Option" => {
                return no("`Option` consts are not in the v0 frontend yet; use an enum");
            }
            TyExpr::Generic(g, _) => return no(&format!("no `{g}<…>`")),
            TyExpr::Result(..) => return no("no `Result`"),
            TyExpr::Slice(_) => return no("no slice"),
            TyExpr::Unit => return no("no `()`"),
        })
    }

    fn array_ty(&mut self, et: CTy, n: u64, line: usize) -> R<CTy> {
        if n == 0 {
            return Err(err(line, "a const array needs at least one element"));
        }
        if matches!(et, CTy::Struct(..) | CTy::Enum(..))
            || matches!(&et, CTy::Array(e, _) if e.leaf().is_none())
        {
            return Err(err(
                line,
                format!(
                    "a const array holds scalars (or arrays of them) or `&str` in v0, not `{}`: it is typed read-only data (IR `rodata`, RFC-0012 section 5)",
                    et.name()
                ),
            ));
        }
        Ok(CTy::Array(Box::new(et), n))
    }

    /// The folded value of `e` as type `t`: literals only (ints and floats carry their type).
    fn fold(&mut self, e: &Expr, t: &CTy) -> R<Expr> {
        let line = e.line;
        if let ExprKind::Block(st, Some(tail)) = &e.kind
            && st.is_empty()
        {
            return self.fold(tail, t);
        }
        if let Some((pt, v)) = self.path(e)? {
            if pt != *t {
                return Err(err(
                    line,
                    format!("expected `{}`, found `{}`", t.name(), pt.name()),
                ));
            }
            return Ok(at(&v, line));
        }
        let kind = match (t, &e.kind) {
            (t, _) if t.scalar() => return self.scalar(e, t),
            (CTy::Str, ExprKind::Str(s)) => ExprKind::Str(s.clone()),
            (CTy::Array(et, n), ExprKind::ArrayList(es)) => {
                if es.len() as u64 != *n {
                    return Err(err(
                        line,
                        format!(
                            "expected `{}`, found an array of {} elements",
                            t.name(),
                            es.len()
                        ),
                    ));
                }
                let mut out = Vec::new();
                for x in es {
                    out.push(self.fold(x, et)?);
                }
                ExprKind::ArrayList(out)
            }
            (CTy::Array(et, n), ExprKind::ArrayRepeat(x, _) | ExprKind::ArrayRepeatN(x, _)) => {
                let k = match &e.kind {
                    ExprKind::ArrayRepeatN(_, c) => self.len(c, line)?,
                    ExprKind::ArrayRepeat(_, k) => *k,
                    _ => unreachable!(),
                };
                if k != *n {
                    return Err(err(
                        line,
                        format!("expected `{}`, found an array of {k} elements", t.name()),
                    ));
                }
                let v = self.fold(x, et)?;
                ExprKind::ArrayList(vec![v; k as usize])
            }
            (CTy::Struct(name, fs), ExprKind::StructLit(sn, given)) if sn == name => {
                let mut out = Vec::new();
                for (f, ft) in fs {
                    let Some((_, x)) = given.iter().find(|(g, _)| g == f) else {
                        return Err(err(line, format!("missing field `{f}` of `{name}`")));
                    };
                    out.push((f.clone(), self.fold(x, ft)?));
                }
                if let Some((g, _)) = given.iter().find(|(g, _)| !fs.iter().any(|(f, _)| f == g)) {
                    return Err(err(line, format!("`{name}` has no field `{g}`")));
                }
                ExprKind::StructLit(name.clone(), out)
            }
            (CTy::Enum(name, vs), ExprKind::Variant(Some(en), v, args)) if en == name => {
                let Some((_, ts)) = vs.iter().find(|(x, _)| x == v) else {
                    return Err(err(line, format!("`{name}` has no variant `{v}`")));
                };
                if ts.len() != args.len() {
                    return Err(err(
                        line,
                        format!(
                            "`{name}::{v}` takes {} payload(s), found {}",
                            ts.len(),
                            args.len()
                        ),
                    ));
                }
                let mut out = Vec::new();
                for (x, pt) in args.iter().zip(ts) {
                    out.push(self.fold(x, pt)?);
                }
                ExprKind::Variant(Some(name.clone()), v.clone(), out)
            }
            (_, ExprKind::Var(n)) => {
                return Err(err(
                    line,
                    format!(
                        "`{n}` is not a const: a const is computed from literals, other consts and operators (RFC-0012 4.1)"
                    ),
                ));
            }
            _ => {
                self.allowed(e)?;
                return Err(err(
                    line,
                    format!(
                        "expected a value of type `{}` (a literal of it, or another const of it)",
                        t.name()
                    ),
                ));
            }
        };
        Ok(Expr {
            kind,
            line,
            text: Default::default(),
        })
    }

    /// `e` is a path into a const's value (`C`, `C.f`, `C[i]`, `C.tbl[i][j]`): its type and
    /// folded value. `None` when `e` is not such a path.
    fn path(&mut self, e: &Expr) -> R<Option<(CTy, Expr)>> {
        let line = e.line;
        match &e.kind {
            ExprKind::Var(n) if self.is_const(n) => self.get(n, line).map(Some),
            ExprKind::Field(b, f) => {
                let Some((bt, bv)) = self.path(b)? else {
                    return Ok(None);
                };
                let (CTy::Struct(sn, fs), ExprKind::StructLit(_, vs)) = (&bt, &bv.kind) else {
                    return Err(err(line, format!("`{}` has no fields", bt.name())));
                };
                let k = fs
                    .iter()
                    .position(|(x, _)| x == f)
                    .ok_or_else(|| err(line, format!("`{sn}` has no field `{f}`")))?;
                Ok(Some((fs[k].1.clone(), vs[k].1.clone())))
            }
            ExprKind::Index(b, i) => {
                let Some((bt, bv)) = self.path(b)? else {
                    return Ok(None);
                };
                let (CTy::Array(et, n), ExprKind::ArrayList(vs)) = (&bt, &bv.kind) else {
                    return Err(err(line, format!("`{}` cannot be indexed", bt.name())));
                };
                let u32t = CTy::Int {
                    signed: false,
                    bits: 32,
                };
                let ExprKind::Int(k, _) = self.fold(i, &u32t)?.kind else {
                    unreachable!("a folded u32")
                };
                if k < 0 || k as u64 >= *n {
                    return Err(err(
                        line,
                        format!(
                            "const `{}`: index {k} is out of bounds of the length {n}; evaluating it would trap",
                            self.current
                        ),
                    )
                    .with("operation", "index"));
                }
                Ok(Some(((**et).clone(), vs[k as usize].clone())))
            }
            _ => Ok(None),
        }
    }

    /// Forms a constant expression may not use, with the reason.
    fn allowed(&self, e: &Expr) -> R<()> {
        let no = |what: &str| {
            Err(err(
                e.line,
                format!(
                    "const `{}`: {what}; a const is computed from literals, other consts, operators, casts, `if` and `match` (RFC-0012 4.1)",
                    self.current
                ),
            ))
        };
        match &e.kind {
            ExprKind::Call(f, _) => no(&format!("it calls `{f}`, and a const calls no function")),
            ExprKind::Method(_, m, _) => no(&format!("`.{m}()` is a call")),
            ExprKind::Static(_, f, _) => no(&format!("`::{f}()` is a call")),
            ExprKind::Await(_) => no("`await` is not constant"),
            ExprKind::Try(_) => no("`?` is not constant"),
            ExprKind::Inout(_) | ExprKind::MutBorrow(_) | ExprKind::Deref(_) => {
                no("a const holds no reference")
            }
            ExprKind::UnsafeBlock(..) => no("`unsafe` is not constant"),
            ExprKind::Bytes(_) => no("a byte string is an array of bytes: write `[0x41u8, …]`"),
            ExprKind::Range(..) | ExprKind::Span(..) => no("a range is not a value"),
            ExprKind::Return(_) | ExprKind::Break(_) | ExprKind::Continue(_) => {
                no("control flow is not a value")
            }
            ExprKind::Block(st, _) if !st.is_empty() => no("a block with statements"),
            _ => Ok(()),
        }
    }

    /// A scalar: a literal of `t`, or the result of running the expression (its const parts
    /// replaced by their values) on the reference interpreter.
    fn scalar(&mut self, e: &Expr, t: &CTy) -> R<Expr> {
        let line = e.line;
        let mut bound = Vec::new();
        let x = self.pre(e, &mut bound)?;
        if let Some(v) = literal(&x, t) {
            return Ok(Expr {
                kind: v,
                line,
                text: Default::default(),
            });
        }
        if let ExprKind::Int(_, Some(s)) | ExprKind::Float(_, _, Some(s)) = &x.kind
            && *s != t.suffix()
        {
            return Err(err(
                line,
                format!(
                    "const `{}`: expected `{}`, found `{s}`",
                    self.current,
                    t.name()
                ),
            ));
        }
        let mut items = Vec::new();
        self.decls_for(&x, &mut items, &mut HashSet::new())?;
        items.push(Item::Fn(FnDecl {
            name: "main".into(),
            params: Vec::new(),
            ret: t.ty_expr(),
            attrs: crate::ir::Attrs {
                entry: true,
                ..Default::default()
            },
            body: vec![Stmt::Return(Some(x.clone()), line)],
            line,
            tasks: None,
            tasks_n: None,
            jni: None,
            jni_on_load: false,
        }));
        // A side lowering to fold one const: not the program's marked IR (RFC-0013 §4.3).
        let m =
            super::borrowck::without_capture(|| super::lower::lower(&items, super::Candidate::A))
                .map_err(|mut d| {
                if d.line == 0 {
                    d.line = line;
                }
                d
            })?;
        let host = crate::host::EmbeddedHost::new(0);
        let mut vm = crate::interp::Machine::new(&m, host)?;
        let out = vm.run_entry();
        use crate::interp::{Outcome, Val};
        let kind = match out {
            Ok(Outcome::Returned(Val::Int { v, signed, bits })) => {
                let i = if signed {
                    ((v << (64 - bits)) as i64 >> (64 - bits)) as i128
                } else {
                    v as i128
                };
                ExprKind::Int(i, Some(t.suffix()))
            }
            Ok(Outcome::Returned(Val::Float { v, .. })) => {
                ExprKind::Float(v, v as f32, Some(t.suffix()))
            }
            Ok(Outcome::Returned(Val::Bool(b))) => ExprKind::Bool(b),
            Ok(o) => {
                return Err(err(
                    line,
                    format!("const `{}`: no value ({o:?})", self.current),
                ));
            }
            Err(d) if d.kind == "trap" => {
                let op = trap_op(&x, &d.msg);
                return Err(err(
                    d.line.max(line),
                    format!(
                        "const `{}`: {op} traps at compile time ({}); a const is evaluated by the run-time rules (RFC-0012 4.1)",
                        self.current, d.msg
                    ),
                )
                .with("operation", op));
            }
            Err(d) => return Err(d),
        };
        Ok(Expr {
            kind,
            line,
            text: Default::default(),
        })
    }

    /// `e` with every const in it replaced by its value; rejects forms a const may not use.
    /// `bound`: names a `match` arm binds.
    fn pre(&mut self, e: &Expr, bound: &mut Vec<String>) -> R<Expr> {
        let line = e.line;
        if !matches!(&e.kind, ExprKind::Var(n) if bound.contains(n))
            && let Some((t, v)) = self.path(e)?
        {
            if !t.scalar() && !matches!(t, CTy::Enum(..)) {
                return Err(err(
                    line,
                    format!(
                        "const `{}`: a `{}` is not a scalar; index it or read a field",
                        self.current,
                        t.name()
                    ),
                ));
            }
            return Ok(at(&v, line));
        }
        self.allowed(e)?;
        let kind = match &e.kind {
            ExprKind::Var(n) if bound.contains(n) => e.kind.clone(),
            ExprKind::Var(n) => {
                return Err(err(
                    line,
                    format!(
                        "`{n}` is not a const: a const is computed from literals, other consts and operators (RFC-0012 4.1)"
                    ),
                ));
            }
            ExprKind::Int(..) | ExprKind::Float(..) | ExprKind::Bool(_) | ExprKind::Unit => {
                e.kind.clone()
            }
            ExprKind::Str(_) => {
                return Err(err(
                    line,
                    format!("const `{}`: text is not a scalar", self.current),
                ));
            }
            ExprKind::Bin(op, a, b) => ExprKind::Bin(
                op,
                Box::new(self.pre(a, bound)?),
                Box::new(self.pre(b, bound)?),
            ),
            ExprKind::Not(a) => ExprKind::Not(Box::new(self.pre(a, bound)?)),
            ExprKind::Neg(a) => {
                let from_const = const_root(a).is_some_and(|n| !bound.iter().any(|b| b == n));
                let a = self.pre(a, bound)?;
                ExprKind::Neg(Box::new(if from_const { opaque(a) } else { a }))
            }
            ExprKind::Cast(a, t) => ExprKind::Cast(Box::new(self.pre(a, bound)?), t.clone()),
            ExprKind::If(c, a, b) => ExprKind::If(
                Box::new(self.pre(c, bound)?),
                Box::new(self.pre(a, bound)?),
                match b {
                    Some(b) => Some(Box::new(self.pre(b, bound)?)),
                    None => None,
                },
            ),
            ExprKind::Block(st, Some(tail)) if st.is_empty() => {
                ExprKind::Block(Vec::new(), Some(Box::new(self.pre(tail, bound)?)))
            }
            ExprKind::Match(s, arms) => {
                let s = Box::new(self.pre(s, bound)?);
                let mut out = Vec::new();
                for (pat, x) in arms {
                    let mark = bound.len();
                    pat_names(pat, bound);
                    let r = self.pre(x, bound);
                    bound.truncate(mark);
                    out.push((pat.clone(), r?));
                }
                // `match` takes a place: a constant scrutinee is bound first, and the program
                // that evaluates the const checks the whole `match` (enum names, patterns,
                // exhaustiveness, every arm's type) exactly as at run time before running it.
                if folded(&s) {
                    let tmp = "const.scrutinee".to_string();
                    let bind = Stmt::Let {
                        mutable: false,
                        name: tmp.clone(),
                        ty: None,
                        init: *s,
                        line,
                    };
                    let m = Expr {
                        kind: ExprKind::Match(
                            Box::new(Expr {
                                kind: ExprKind::Var(tmp),
                                line,
                                text: Default::default(),
                            }),
                            out,
                        ),
                        line,
                        text: Default::default(),
                    };
                    ExprKind::Block(vec![bind], Some(Box::new(m)))
                } else {
                    ExprKind::Match(s, out)
                }
            }
            ExprKind::Variant(q, v, args) => {
                let mut out = Vec::new();
                for a in args {
                    out.push(self.pre(a, bound)?);
                }
                ExprKind::Variant(q.clone(), v.clone(), out)
            }
            ExprKind::StructLit(..)
            | ExprKind::ArrayList(_)
            | ExprKind::ArrayRepeat(..)
            | ExprKind::ArrayRepeatN(..) => {
                return Err(err(
                    line,
                    format!(
                        "const `{}`: an aggregate literal is not a scalar here",
                        self.current
                    ),
                ));
            }
            ExprKind::Index(..) | ExprKind::Field(..) => {
                return Err(err(
                    line,
                    format!(
                        "const `{}`: only a const is indexed or has fields read here",
                        self.current
                    ),
                ));
            }
            _ => return Err(err(line, format!("const `{}`: not constant", self.current))),
        };
        Ok(Expr {
            kind,
            line,
            text: Default::default(),
        })
    }

    /// Declarations of the enums (and the structs in their payloads) that `e` names, for the
    /// program that evaluates it.
    fn decls_for(&mut self, e: &Expr, out: &mut Vec<Item>, seen: &mut HashSet<String>) -> R<()> {
        let mut names = Vec::new();
        enum_names(e, &mut names);
        for n in names {
            if !seen.insert(n.clone()) || !self.enums.contains_key(n.as_str()) {
                continue;
            }
            let t = self.cty(&TyExpr::Named(n), e.line, false)?;
            type_decls(&t, out, seen);
        }
        Ok(())
    }
}

/// `e` is a folded value: literals only.
fn folded(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(..) | ExprKind::Float(..) | ExprKind::Bool(_) | ExprKind::Str(_) => true,
        ExprKind::Variant(Some(_), _, xs) | ExprKind::ArrayList(xs) => xs.iter().all(folded),
        ExprKind::StructLit(_, fs) => fs.iter().all(|(_, x)| folded(x)),
        _ => false,
    }
}

/// Source that copies the const `src` of type `t` into a `var x` that can change.
fn copy_fix(src: &str, t: &CTy) -> String {
    let mut dims = Vec::new();
    let mut et = t;
    while let CTy::Array(e, n) = et {
        dims.push(*n);
        et = e;
    }
    if dims.is_empty() {
        return format!("copy it into a `var` first: `var x = {src};`");
    }
    if *et == CTy::Str {
        return format!(
            "a table of text never changes; copy the entry you need: `let s = {src}[i];`"
        );
    }
    let ty = t.name();
    if let [n] = dims[..]
        && n <= 4
    {
        let es: Vec<String> = (0..n).map(|k| format!("{src}[{k}]")).collect();
        return format!(
            "copy it into a `var` first: `var x: {ty} = [{}];`",
            es.join(", ")
        );
    }
    let zero = match et {
        CTy::Bool => "false".to_string(),
        CTy::Float(_) => format!("0.0{}", et.suffix()),
        _ => format!("0{}", et.suffix()),
    };
    let init = dims
        .iter()
        .rev()
        .fold(zero, |inner, n| format!("[{inner}; {n}]"));
    let vars = ["i", "j", "k", "l", "m", "n"];
    let idx: String = vars[..dims.len()]
        .iter()
        .map(|v| format!("[{v}]"))
        .collect();
    let mut body = format!("x{idx} = {src}{idx};");
    for (d, n) in dims.iter().enumerate().rev() {
        body = format!("for {} in 0..{n}u32 {{ {body} }}", vars[d]);
    }
    format!("copy it into a `var` first: `var x: {ty} = {init}; {body}`")
}

/// The const a path (`C`, `C.f`, `C[i]`) starts from, by its name.
fn const_root(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Var(n) => Some(n),
        ExprKind::Field(b, _) | ExprKind::Index(b, _) => const_root(b),
        _ => None,
    }
}

/// A folded value that lowering treats as a computed value, not as a literal (`{ v }`): a
/// negation of it is the run-time negation.
fn opaque(v: Expr) -> Expr {
    let line = v.line;
    Expr {
        kind: ExprKind::Block(Vec::new(), Some(Box::new(v))),
        line,
        text: Default::default(),
    }
}

fn pat_names(p: &Pat, out: &mut Vec<String>) {
    match p {
        Pat::Bind(n) => out.push(n.clone()),
        Pat::Variant(_, _, ps) => ps.iter().for_each(|p| pat_names(p, out)),
        Pat::Wild | Pat::Unit => {}
    }
}

/// Enum names an expression or its patterns mention.
fn enum_names(e: &Expr, out: &mut Vec<String>) {
    fn pat(p: &Pat, out: &mut Vec<String>) {
        if let Pat::Variant(q, _, ps) = p {
            if let Some(q) = q {
                out.push(q.clone());
            }
            ps.iter().for_each(|p| pat(p, out));
        }
    }
    match &e.kind {
        ExprKind::Variant(q, _, args) => {
            if let Some(q) = q {
                out.push(q.clone());
            }
            args.iter().for_each(|a| enum_names(a, out));
        }
        ExprKind::Bin(_, a, b) => {
            enum_names(a, out);
            enum_names(b, out);
        }
        ExprKind::Not(a) | ExprKind::Neg(a) | ExprKind::Cast(a, _) => enum_names(a, out),
        ExprKind::If(c, a, b) => {
            enum_names(c, out);
            enum_names(a, out);
            if let Some(b) = b {
                enum_names(b, out);
            }
        }
        ExprKind::Block(st, t) => {
            for x in st {
                if let Stmt::Let { init, .. } = x {
                    enum_names(init, out);
                }
            }
            if let Some(t) = t {
                enum_names(t, out);
            }
        }
        ExprKind::Match(s, arms) => {
            enum_names(s, out);
            for (p, x) in arms {
                pat(p, out);
                enum_names(x, out);
            }
        }
        _ => {}
    }
}

/// Source declarations of a struct or enum type and the types it contains.
fn type_decls(t: &CTy, out: &mut Vec<Item>, seen: &mut HashSet<String>) {
    match t {
        CTy::Array(e, _) => type_decls(e, out, seen),
        CTy::Struct(n, fs) => {
            fs.iter().for_each(|(_, t)| type_decls(t, out, seen));
            seen.insert(n.clone());
            if !out
                .iter()
                .any(|i| matches!(i, Item::Struct { name, .. } if name == n))
            {
                out.push(Item::Struct {
                    name: n.clone(),
                    fields: fs.iter().map(|(f, t)| (f.clone(), t.ty_expr())).collect(),
                    line: 0,
                    layout_c: false,
                });
            }
        }
        CTy::Enum(n, vs) => {
            vs.iter()
                .flat_map(|v| &v.1)
                .for_each(|t| type_decls(t, out, seen));
            seen.insert(n.clone());
            if !out
                .iter()
                .any(|i| matches!(i, Item::Enum { name, .. } if name == n))
            {
                out.push(Item::Enum {
                    name: n.clone(),
                    variants: vs
                        .iter()
                        .map(|(v, ts)| (v.clone(), ts.iter().map(CTy::ty_expr).collect()))
                        .collect(),
                    from: Vec::new(),
                    line: 0,
                });
            }
        }
        _ => {}
    }
}

/// `x` as a literal of the scalar type `t`, when it already is one.
fn literal(x: &Expr, t: &CTy) -> Option<ExprKind> {
    let (neg, x) = match &x.kind {
        ExprKind::Neg(a) => (true, a.as_ref()),
        _ => (false, x),
    };
    match (t, &x.kind) {
        (CTy::Int { signed, bits }, ExprKind::Int(v, s))
            if s.as_deref().is_none_or(|s| s == t.suffix()) =>
        {
            let v = if neg { -*v } else { *v };
            let ok = if *signed {
                v >= -(1i128 << (bits - 1)) && v < (1i128 << (bits - 1))
            } else {
                v >= 0 && v < (1i128 << bits)
            };
            ok.then(|| ExprKind::Int(v, Some(t.suffix())))
        }
        (CTy::Float(_), ExprKind::Float(d, f, s))
            if s.as_deref().is_none_or(|s| s == t.suffix()) =>
        {
            Some(if neg {
                ExprKind::Float(-d, -f, Some(t.suffix()))
            } else {
                ExprKind::Float(*d, *f, Some(t.suffix()))
            })
        }
        (CTy::Bool, ExprKind::Bool(b)) if !neg => Some(ExprKind::Bool(*b)),
        _ => None,
    }
}

/// The operation a trap names: the operator of its kind in `e` (the first one, outermost
/// first), else the kind.
fn trap_op(e: &Expr, msg: &str) -> String {
    let ops: &[&str] = if msg.contains("division by zero") {
        &["/", "%"]
    } else if msg.starts_with("shift") {
        &["<<", ">>"]
    } else if msg.contains("does not fit") {
        &["as"]
    } else {
        // Integer overflow; `MIN / -1` overflows too.
        &["+", "-", "*", "neg", "/"]
    };
    fn find(e: &Expr, ops: &[&str]) -> Option<String> {
        let here = match &e.kind {
            ExprKind::Bin(op, ..) if ops.contains(op) => Some(op.to_string()),
            // `-1` is a literal, not an operation.
            ExprKind::Neg(a)
                if ops.contains(&"neg")
                    && !matches!(a.kind, ExprKind::Int(..) | ExprKind::Float(..)) =>
            {
                Some("-".into())
            }
            ExprKind::Cast(_, t) if ops.contains(&"as") => Some(format!("as {}", ty_src(t))),
            _ => None,
        };
        let kids: Vec<&Expr> = match &e.kind {
            ExprKind::Bin(_, a, b) => vec![a, b],
            ExprKind::Not(a) | ExprKind::Neg(a) | ExprKind::Cast(a, _) => vec![a],
            ExprKind::If(c, a, b) => {
                let mut v: Vec<&Expr> = vec![c, a];
                v.extend(b.as_deref());
                v
            }
            ExprKind::Block(_, Some(t)) => vec![t],
            ExprKind::Match(s, arms) => {
                let mut v: Vec<&Expr> = vec![s];
                v.extend(arms.iter().map(|(_, x)| x));
                v
            }
            _ => Vec::new(),
        };
        // The innermost operator of the kind: its operands were computed without a trap.
        kids.iter().find_map(|k| find(k, ops)).or(here)
    }
    match find(e, ops) {
        Some(op) => format!("`{op}`"),
        None => "an operation".into(),
    }
}

fn ty_src(t: &TyExpr) -> String {
    match t {
        TyExpr::Named(n) => n.clone(),
        _ => format!("{t:?}"),
    }
}

/// Replaces const lengths and uses of consts in every item (see the module comment).
struct Subst<'e, 'a> {
    ev: &'e mut Ev<'a>,
    /// Local names in scope (a local hides a const of its name).
    scopes: Vec<Vec<String>>,
    /// Names made for `match` scrutinees.
    fresh: usize,
}

impl Subst<'_, '_> {
    fn local(&self, n: &str) -> bool {
        self.scopes.iter().any(|s| s.iter().any(|x| x == n))
    }

    fn bind(&mut self, n: &str) {
        if let Some(s) = self.scopes.last_mut() {
            s.push(n.to_string());
        }
    }

    /// The const `n` names here, if any, and how a use of it lowers.
    fn konst(&mut self, n: &str, line: usize) -> R<Option<(Use, Expr)>> {
        if self.local(n) || !self.ev.is_const(n) {
            return Ok(None);
        }
        let (t, v) = self.ev.get(n, line)?;
        Ok(Some((use_of(&t), v)))
    }

    /// A `match` on a const's value: `match` takes a place, so the value is bound to a new
    /// name first (`{ let v = C; match v { … } }`). Returns the name and the binding.
    fn bind_value(&mut self, scrut: &Expr, line: usize) -> Option<(Expr, Stmt)> {
        if !matches!(scrut.kind, ExprKind::Variant(..) | ExprKind::StructLit(..)) || !folded(scrut)
        {
            return None;
        }
        self.fresh += 1;
        let name = format!("const.{}", self.fresh);
        Some((
            Expr {
                kind: ExprKind::Var(name.clone()),
                line,
                text: Default::default(),
            },
            Stmt::Let {
                mutable: false,
                name,
                ty: None,
                init: scrut.clone(),
                line,
            },
        ))
    }

    /// The value of the length `n`. A local of that name in scope would make the length mean
    /// something other than what the code around it reads: an error, never a silent choice.
    fn len(&mut self, n: &str, line: usize) -> R<u64> {
        if self.local(n) {
            return Err(err(
                line,
                format!(
                    "`{n}` here names the const `{n}`, and a local `{n}` is in scope; rename one (a length is always a const)"
                ),
            )
            .with("rule", "length_shadowed"));
        }
        self.ev.len(n, line)
    }

    fn items(&mut self, items: &mut [Item]) -> R<()> {
        for it in items {
            self.item(it)?;
        }
        Ok(())
    }

    fn item(&mut self, it: &mut Item) -> R<()> {
        match it {
            Item::Fn(f) => {
                // A parameter is a local of the whole function, its signature included.
                self.scopes = vec![f.params.iter().map(|p| p.name.clone()).collect()];
                let r = (|| {
                    for p in &mut f.params {
                        self.ty(&mut p.ty, f.line)?;
                    }
                    self.ty(&mut f.ret, f.line)?;
                    if let Some(n) = f.tasks_n.take() {
                        f.tasks = Some(self.len(&n, f.line)?);
                    }
                    self.block(&mut f.body)
                })();
                self.scopes.clear();
                r?;
            }
            Item::Extern {
                params, ret, line, ..
            } => {
                for p in params {
                    self.ty(&mut p.ty, *line)?;
                }
                self.ty(ret, *line)?;
            }
            Item::Global { ty, init, line, .. } => {
                self.ty(ty, *line)?;
                self.expr(init)?;
            }
            Item::Const {
                name,
                ty,
                init,
                line,
            } => {
                let (_, v) = self.ev.get(name, *line)?;
                self.ty(ty, *line)?;
                *init = at(&v, init.line);
            }
            Item::Resource { fields, line, .. }
            | Item::Class { fields, line, .. }
            | Item::Struct { fields, line, .. } => {
                for (_, t) in fields {
                    self.ty(t, *line)?;
                }
            }
            Item::Enum { variants, line, .. } => {
                for t in variants.iter_mut().flat_map(|v| &mut v.1) {
                    self.ty(t, *line)?;
                }
            }
            Item::Mod { items, .. } => self.items(items)?,
        }
        Ok(())
    }

    fn ty(&mut self, t: &mut TyExpr, line: usize) -> R<()> {
        match t {
            TyExpr::ArrayN(e, n) => {
                self.ty(e, line)?;
                let k = self.len(n, line)?;
                *t = TyExpr::Array(e.clone(), k);
            }
            TyExpr::StdN(g, args, n) => {
                for a in args.iter_mut() {
                    self.ty(a, line)?;
                }
                let k = self.len(n, line)?;
                *t = TyExpr::Std(g.clone(), args.clone(), Some(k));
            }
            TyExpr::Generic(_, e)
            | TyExpr::Array(e, _)
            | TyExpr::Slice(e)
            | TyExpr::Ref(_, e)
            | TyExpr::Ptr(_, e) => self.ty(e, line)?,
            TyExpr::Result(a, b) => {
                self.ty(a, line)?;
                self.ty(b, line)?;
            }
            TyExpr::Std(_, args, _) => {
                for a in args {
                    self.ty(a, line)?;
                }
            }
            TyExpr::Fn { params, ret, .. } => {
                for a in params {
                    self.ty(a, line)?;
                }
                self.ty(ret, line)?;
            }
            TyExpr::Named(_) | TyExpr::Unit => {}
        }
        Ok(())
    }

    fn block(&mut self, stmts: &mut [Stmt]) -> R<()> {
        self.scopes.push(Vec::new());
        let r = stmts.iter_mut().try_for_each(|s| self.stmt(s));
        self.scopes.pop();
        r
    }

    /// A place that is a const (or a part of one) cannot be assigned or lent `&mut`.
    fn not_a_place(&mut self, place: &Expr, what: &str) -> R<()> {
        let mut root = place;
        while let ExprKind::Index(b, _) | ExprKind::Field(b, _) | ExprKind::Range(b, _, _) =
            &root.kind
        {
            root = b;
        }
        if let ExprKind::Var(n) = &root.kind
            && self.konst(n, place.line)?.is_some()
        {
            let (t, _) = self.ev.get(n, place.line)?;
            let src = super::modules::src_names(n);
            return Err(err(
                place.line,
                format!(
                    "{what} `{src}`: a const is a value, not a place; it would change a copy (RFC-0012 4.1)"
                ),
            )
            .with("fix", copy_fix(&src, &t)));
        }
        Ok(())
    }

    fn stmt(&mut self, s: &mut Stmt) -> R<()> {
        match s {
            Stmt::Let {
                name,
                ty,
                init,
                line,
                ..
            } => {
                if let Some(t) = ty {
                    self.ty(t, *line)?;
                }
                self.expr(init)?;
                let n = name.clone();
                self.bind(&n);
            }
            Stmt::Assign { target, value, .. } | Stmt::OpAssign { target, value, .. } => {
                self.not_a_place(target, "cannot assign to")?;
                self.expr(value)?;
                self.expr(target)?;
            }
            Stmt::Expr(e) | Stmt::Tail(e) | Stmt::Return(Some(e), _) => self.expr(e)?,
            Stmt::If { cond, then, els } => {
                self.expr(cond)?;
                self.block(then)?;
                self.block(els)?;
            }
            Stmt::While { cond, body } => {
                self.expr(cond)?;
                self.block(body)?;
            }
            Stmt::Loop(b, _) | Stmt::Critical(b, _) | Stmt::Block(b) | Stmt::Unsafe(b) => {
                self.block(b)?
            }
            Stmt::For {
                var,
                iter,
                end,
                body,
                ..
            } => {
                self.expr(iter)?;
                if let Some((e, _)) = end {
                    self.expr(e)?;
                }
                self.scopes.push(vec![var.clone()]);
                let r = self.block(body);
                self.scopes.pop();
                r?;
            }
            Stmt::Labeled(_, s) => self.stmt(s)?,
            Stmt::Match { scrut, arms, line } => {
                self.expr(scrut)?;
                if let Some((tmp, bind)) = self.bind_value(scrut, *line) {
                    *scrut = tmp;
                    let m = std::mem::replace(s, Stmt::Block(Vec::new()));
                    *s = Stmt::Block(vec![bind, m]);
                    let Stmt::Block(b) = s else { unreachable!() };
                    return self.block(b);
                }
                for (p, b) in arms {
                    let mut names = Vec::new();
                    pat_names(p, &mut names);
                    self.scopes.push(names);
                    let r = self.block(b);
                    self.scopes.pop();
                    r?;
                }
            }
            Stmt::Shared { name, ty, line } => {
                self.ty(ty, *line)?;
                let n = name.clone();
                self.bind(&n);
            }
            Stmt::Return(None, _) | Stmt::Break(..) | Stmt::Continue(..) => {}
        }
        Ok(())
    }

    fn exprs(&mut self, es: &mut [Expr]) -> R<()> {
        es.iter_mut().try_for_each(|e| self.expr(e))
    }

    fn expr(&mut self, e: &mut Expr) -> R<()> {
        let line = e.line;
        match &mut e.kind {
            ExprKind::Var(n) => match self.konst(n, line)? {
                Some((Use::Value, v)) => *e = at(&v, line),
                Some((Use::Array, _)) | None => {}
                Some((Use::Texts, _)) => {
                    return Err(const_of_views(
                        line,
                        &format!(
                            "`{n}` holds text, stored as offsets into one blob: it is read only by index (`{n}[i]`), never used whole"
                        ),
                    ));
                }
            },
            ExprKind::Index(b, i) => {
                let from_const = {
                    let mut r: &Expr = b;
                    while let ExprKind::Field(x, _) = &r.kind {
                        r = x;
                    }
                    matches!(&r.kind, ExprKind::Var(n) if self.konst(n, line)?.is_some())
                };
                if let ExprKind::Var(n) = &b.kind
                    && let Some((Use::Texts, _)) = self.konst(n, line)?
                {
                    let n = n.clone();
                    self.expr(i)?;
                    let i = std::mem::replace(
                        i,
                        Box::new(Expr {
                            kind: ExprKind::Unit,
                            line,
                            text: Default::default(),
                        }),
                    );
                    e.kind = ExprKind::ConstText(n, i);
                    return Ok(());
                }
                self.expr(b)?;
                self.expr(i)?;
                if from_const && matches!(b.kind, ExprKind::ArrayList(_)) {
                    return Err(err(
                        line,
                        "an array inside a struct or enum const is indexed through a binding: `let c = C;`, then `c.tbl[i]` (only array consts are read-only data)",
                    ));
                }
            }
            ExprKind::Field(b, f) => {
                // `C.f` (and `C.f.g`) of a struct const: the field's value.
                let from_const = {
                    let mut r: &Expr = b;
                    while let ExprKind::Field(x, _) = &r.kind {
                        r = x;
                    }
                    matches!(&r.kind, ExprKind::Var(n) if self.konst(n, line)?.is_some())
                };
                self.expr(b)?;
                if from_const
                    && let ExprKind::StructLit(_, fs) = &b.kind
                    && let Some((_, v)) = fs.iter().find(|(g, _)| g == f)
                {
                    *e = at(v, line);
                }
            }
            ExprKind::MutBorrow(x) => {
                self.not_a_place(x, "`&mut` of")?;
                self.expr(x)?;
            }
            ExprKind::Inout(x) => {
                let mut root: &Expr = x;
                while let ExprKind::Range(b, _, _) | ExprKind::Index(b, _) = &root.kind {
                    root = b;
                }
                if let ExprKind::Var(n) = &root.kind
                    && let Some((Use::Texts, _)) = self.konst(n, line)?
                {
                    return Err(const_of_views(
                        line,
                        &format!(
                            "`&{n}…` would be a view of a table stored as offsets: a const of text is read only by index (`{n}[i]`)"
                        ),
                    ));
                }
                // `&N` of a scalar, struct or enum const borrows a temporary copy of its value
                // (RFC-0012 4.5): the use is replaced by the value here.
                self.expr(x)?;
            }
            ExprKind::Range(b, lo, hi) => {
                if let ExprKind::Var(n) = &b.kind
                    && let Some((Use::Texts, _)) = self.konst(n, line)?
                {
                    return Err(const_of_views(
                        line,
                        &format!(
                            "`{n}[a..b]` would be a view of a table of text stored as offsets"
                        ),
                    ));
                }
                self.expr(b)?;
                self.expr(lo)?;
                self.expr(hi)?;
            }
            ExprKind::Method(r, m, args) => {
                if let ExprKind::Var(n) = &r.kind
                    && let Some((Use::Texts, _)) = self.konst(n, line)?
                {
                    return Err(const_of_views(
                        line,
                        &format!("`{n}.{m}()` uses the table of text whole"),
                    ));
                }
                self.expr(r)?;
                self.exprs(args)?;
            }
            ExprKind::ArrayRepeatN(x, n) => {
                self.expr(x)?;
                let k = self.len(n, line)?;
                let x = std::mem::replace(
                    x,
                    Box::new(Expr {
                        kind: ExprKind::Unit,
                        line,
                        text: Default::default(),
                    }),
                );
                e.kind = ExprKind::ArrayRepeat(x, k);
            }
            ExprKind::Cast(x, t) => {
                self.ty(t, line)?;
                self.expr(x)?;
            }
            ExprKind::Static(t, _, args) => {
                self.ty(t, line)?;
                self.exprs(args)?;
            }
            ExprKind::Int(..)
            | ExprKind::Float(..)
            | ExprKind::Bool(_)
            | ExprKind::Unit
            | ExprKind::Bytes(_)
            | ExprKind::Str(_)
            | ExprKind::Break(_)
            | ExprKind::Continue(_) => {}
            ExprKind::ConstText(_, i) => self.expr(i)?,
            ExprKind::Bin(_, a, b) | ExprKind::Span(a, b) => {
                self.expr(a)?;
                self.expr(b)?;
            }
            // `-C`: the run-time negation of the value, not a literal written with a minus
            // sign (`-C` of an unsigned const is an error, `-MIN` traps), as for a variable.
            ExprKind::Neg(x) => {
                let from_const = match const_root(x) {
                    Some(n) => self.konst(n, line)?.is_some(),
                    None => false,
                };
                self.expr(x)?;
                if from_const {
                    let v = std::mem::replace(
                        &mut **x,
                        Expr {
                            kind: ExprKind::Unit,
                            line,
                            text: Default::default(),
                        },
                    );
                    **x = opaque(v);
                }
            }
            ExprKind::Not(x)
            | ExprKind::ArrayRepeat(x, _)
            | ExprKind::Deref(x)
            | ExprKind::Try(x)
            | ExprKind::Await(x) => self.expr(x)?,
            ExprKind::Call(_, xs) | ExprKind::ArrayList(xs) | ExprKind::Variant(_, _, xs) => {
                self.exprs(xs)?
            }
            ExprKind::StructLit(_, fs) => {
                for (_, x) in fs {
                    self.expr(x)?;
                }
            }
            ExprKind::UnsafeBlock(st, x) => {
                self.scopes.push(Vec::new());
                let r = st
                    .iter_mut()
                    .try_for_each(|s| self.stmt(s))
                    .and_then(|_| self.expr(x));
                self.scopes.pop();
                r?;
            }
            ExprKind::Block(st, tail) => {
                self.scopes.push(Vec::new());
                let r = st
                    .iter_mut()
                    .try_for_each(|s| self.stmt(s))
                    .and_then(|_| match tail {
                        Some(t) => self.expr(t),
                        None => Ok(()),
                    });
                self.scopes.pop();
                r?;
            }
            ExprKind::If(c, a, b) => {
                self.expr(c)?;
                self.expr(a)?;
                if let Some(b) = b {
                    self.expr(b)?;
                }
            }
            ExprKind::Match(s, arms) => {
                self.expr(s)?;
                if let Some((tmp, bind)) = self.bind_value(s, line) {
                    **s = tmp;
                    let m = std::mem::replace(&mut e.kind, ExprKind::Unit);
                    e.kind = ExprKind::Block(
                        vec![bind],
                        Some(Box::new(Expr {
                            kind: m,
                            line,
                            text: Default::default(),
                        })),
                    );
                    return self.expr(e);
                }
                for (p, x) in arms {
                    let mut names = Vec::new();
                    pat_names(p, &mut names);
                    self.scopes.push(names);
                    let r = self.expr(x);
                    self.scopes.pop();
                    r?;
                }
            }
            ExprKind::Return(v) => {
                if let Some(v) = v {
                    self.expr(v)?;
                }
            }
        }
        Ok(())
    }
}
