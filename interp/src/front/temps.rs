//! Borrowing a temporary: `&f(x)`, `&C`, `&mut e` (RFC-0012 4.5, ADR-0012 step 6).
//!
//! The pass runs on the AST after the const pass (candidate A only). It gives every temporary a
//! hidden `let` binding in the scope Rust's rules give the temporary, so the lowering drops it,
//! the borrow check tracks its loans and the value-scope rule (RFC-0012 10.8) sees it, exactly
//! as for a named binding:
//!
//! - a statement's temporaries live to the end of the statement: `g(&f());` becomes
//!   `{ let t = f(); g(&t); }`, and `let x = g(&f());` becomes `let x = { let t = f(); g(&t) };`
//!   (a value scope, so a temporary with a destructor is never dropped after a view the value
//!   holds was formed: `value_scope_drop`);
//! - `let r = &e;` extends the temporary to `r`'s scope: `let t = e; let r = &t;`;
//! - a condition (`if`, `while`), each operand of `&&`/`||`, a branch or arm value and a block
//!   tail are scopes of their own (Rust's temporary scopes), so a temporary made in a part that
//!   may not run is dropped only on the path that made it, and no drop flag is needed;
//! - a scrutinee's temporaries live to the end of the whole `match` (and a `for` iterable's to
//!   the end of the loop).
//!
//! A temporary is made before the rest of its statement. To keep the evaluation order, every
//! part of the statement that runs before the temporary in source order and could observe or be
//! observed by it (a call, a read of a `global var`, an operation that may trap) is bound first
//! by another hidden `let`, in order.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use super::parse::{Expr, ExprKind, Item, Pat, Stmt, TyExpr};
use crate::Diag;

type R<T> = Result<T, Diag>;

/// Prefix of the hidden binding of a temporary (`.` never appears in a source name).
pub(crate) const TEMP: &str = "temp.";
/// Prefix of the hidden binding of a part of a statement evaluated before a temporary.
const EARLY: &str = "early.";

thread_local! {
    /// Hidden name → the source form it stands for, for messages.
    static NAMES: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

/// The source form a hidden binding stands for (`open(…)`), if `name` is one.
pub(crate) fn source_of(name: &str) -> Option<String> {
    NAMES.with(|n| n.borrow().get(name).cloned())
}

/// Whether `name` is the hidden binding of a temporary.
pub(crate) fn is_temp(name: &str) -> bool {
    name.starts_with(TEMP)
}

/// Whether `name` is the hidden binding of a part evaluated before a temporary.
pub(crate) fn is_early(name: &str) -> bool {
    name.starts_with(EARLY)
}

/// Whether `name` is a hidden binding of this pass (a temporary or an early part).
pub(crate) fn is_hidden(name: &str) -> bool {
    name.starts_with(TEMP) || name.starts_with(EARLY)
}

/// A message that names a hidden binding names the source form instead.
pub(crate) fn explain(mut d: Diag) -> Diag {
    let hidden = |s: &str| s.contains(TEMP) || s.contains(EARLY);
    if !hidden(&d.msg) && !d.extra.iter().any(|(_, v)| hidden(v)) {
        return d;
    }
    let mut names: Vec<(String, String)> = NAMES.with(|n| {
        n.borrow()
            .iter()
            .map(|(a, b)| (a.clone(), b.clone()))
            .collect()
    });
    // Longest first, so that `temp.1` is never replaced inside `temp.12`.
    names.sort_by_key(|(h, _)| std::cmp::Reverse(h.len()));
    let fix = |s: &str| {
        let mut s = s.to_string();
        for (h, src) in &names {
            let what = if is_temp(h) {
                format!("the temporary `{src}`")
            } else {
                format!("`{src}`")
            };
            s = s.replace(&format!("`{h}`"), &what).replace(h, &what);
        }
        s
    };
    d.msg = fix(&d.msg);
    for (_, v) in &mut d.extra {
        *v = fix(v);
    }
    d
}

/// A short source form of `e` for messages (`open(…)`, `Point { … }`, `7u32`).
pub(crate) fn describe(e: &Expr) -> String {
    let args = |a: &[Expr]| if a.is_empty() { "" } else { "…" };
    match &e.kind {
        ExprKind::Call(n, a) => format!("{}({})", super::modules::src_names(n), args(a)),
        ExprKind::Method(r, m, a) => format!("{}.{m}({})", describe(r), args(a)),
        ExprKind::Static(_, m, a) => format!("…::{m}({})", args(a)),
        ExprKind::StructLit(n, _) => format!("{} {{ … }}", super::modules::src_names(n)),
        ExprKind::Variant(q, v, a) => {
            let q = q
                .as_ref()
                .map(|q| format!("{}::", super::modules::src_names(q)));
            let a = if a.is_empty() {
                String::new()
            } else {
                "(…)".into()
            };
            format!("{}{v}{a}", q.unwrap_or_default())
        }
        ExprKind::Int(v, s) => format!("{v}{}", s.as_deref().unwrap_or("")),
        ExprKind::Float(v, _, s) => format!("{v}{}", s.as_deref().unwrap_or("")),
        ExprKind::Bool(b) => b.to_string(),
        ExprKind::Var(n) => super::modules::src_names(n),
        ExprKind::Field(b, f) => format!("{}.{f}", describe(b)),
        ExprKind::Index(b, _) => format!("{}[…]", describe(b)),
        ExprKind::ArrayList(_) => "[…]".into(),
        ExprKind::ArrayRepeat(_, n) => format!("[…; {n}]"),
        ExprKind::Bin(op, l, r) => format!("{} {op} {}", describe(l), describe(r)),
        ExprKind::Not(x) => format!("!{}", describe(x)),
        ExprKind::Neg(x) => format!("-{}", describe(x)),
        ExprKind::Cast(x, _) => format!("{} as …", describe(x)),
        ExprKind::Try(x) => format!("{}?", describe(x)),
        ExprKind::Range(b, ..) => format!("{}[…..…]", describe(b)),
        ExprKind::Deref(x) => format!("*{}", describe(x)),
        ExprKind::Inout(x) => format!("&{}", describe(x)),
        ExprKind::MutBorrow(x) => format!("&mut {}", describe(x)),
        ExprKind::If(..) => "if …".into(),
        ExprKind::Match(..) => "match …".into(),
        ExprKind::Block(..) => "{ … }".into(),
        _ => "…".into(),
    }
}

/// Integer type names: a `&T` parameter of one of these already takes `&e` of any value (it
/// is passed by value), so no temporary is made for it.
const SCALARS: &[&str] = &[
    "u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64", "f32", "f64", "bool", "usize", "isize",
];

/// The names a temporary made later in a statement changes: `def` for certain, `all` also
/// through references, views and holders (#149).
#[derive(Clone, Default)]
struct Muts {
    all: HashSet<String>,
    def: HashSet<String>,
}

/// Methods whose result is a view of the receiver (it borrows the receiver's place).
const VIEW_METHODS: &[&str] = &[
    "as_slice",
    "as_mut_slice",
    "as_str",
    "as_bytes",
    "to_bytes",
    "get",
    "get_ref",
    "get_mut",
];

/// The names a pattern binds.
fn pat_names(p: &Pat, out: &mut Vec<String>) {
    match p {
        Pat::Bind(n) => out.push(n.clone()),
        Pat::Variant(_, _, ps) => ps.iter().for_each(|p| pat_names(p, out)),
        Pat::Wild | Pat::Unit => {}
    }
}

/// Binary operators that never trap.
const NONTRAP: &[&str] = &[
    "==", "!=", "<", ">", "<=", ">=", "&", "|", "^", "+%", "-%", "*%",
];

/// Where an expression stands, which decides whether `&e` there makes a temporary.
#[derive(Clone, Copy)]
enum Ctx<'a> {
    /// No temporary (the existing rules apply).
    Value,
    /// A call argument for a parameter of this type.
    Arg(&'a TyExpr),
    /// The initializer of `let r` (written type, if any): the temporary is extended.
    Let(Option<&'a TyExpr>),
    /// A `match` scrutinee, a `for` iterable, a branch or arm value, a block tail.
    Own,
    /// A place: a method receiver, the base of a field, index or range, the operand of a
    /// borrow that is not a temporary.
    Place,
}

/// Rewrite every function body of a candidate A program.
pub(crate) fn rewrite(items: &mut [Item]) -> R<()> {
    NAMES.with(|n| n.borrow_mut().clear());
    let mut params: HashMap<String, Vec<TyExpr>> = HashMap::new();
    let mut globals = HashSet::new();
    for it in items.iter() {
        match it {
            Item::Fn(f) => {
                params.insert(
                    f.name.clone(),
                    f.params.iter().map(|p| p.ty.clone()).collect(),
                );
            }
            Item::Extern {
                name, params: ps, ..
            } => {
                params.insert(name.clone(), ps.iter().map(|p| p.ty.clone()).collect());
            }
            Item::Global { name, .. } => {
                globals.insert(name.clone());
            }
            _ => {}
        }
    }
    let mut n = 0;
    for it in items.iter_mut() {
        if let Item::Fn(f) = it {
            let mut p = Pass {
                params: &params,
                globals: &globals,
                locals: vec![f.params.iter().map(|p| p.name.clone()).collect()],
                ref_params: f
                    .params
                    .iter()
                    .filter(|p| matches!(p.ty, TyExpr::Ref(..)))
                    .map(|p| p.name.clone())
                    .collect(),
                // A reference or view parameter reaches only the caller's object.
                refs: vec![
                    f.params
                        .iter()
                        .filter(|p| matches!(p.ty, TyExpr::Ref(..) | TyExpr::Slice(..)))
                        .map(|p| (p.name.clone(), HashSet::new()))
                        .collect(),
                ],
                exact: vec![HashMap::new()],
                ids: vec![HashMap::new()],
                next_id: 0,
                n: &mut n,
            };
            let body = std::mem::take(&mut f.body);
            f.body = p.block(body)?;
        }
    }
    Ok(())
}

struct Pass<'a> {
    params: &'a HashMap<String, Vec<TyExpr>>,
    globals: &'a HashSet<String>,
    locals: Vec<HashSet<String>>,
    /// Reference parameters (`&T`, `&mut T`): what they point to may be a global.
    ref_params: HashSet<String>,
    /// Per scope (beside `locals`), the names each binding that may hold a reference, view or
    /// holder may reach (#149): `let ra = &mut a;` reaches `a`, `let s = l.as_mut_slice();`
    /// reaches `l`, a holder what its fields borrow, a reborrow what its source reaches. A
    /// binding with no entry reaches nothing; a name resolves to its innermost binding.
    refs: Vec<HashMap<String, HashSet<String>>>,
    /// Per scope, the bindings that are exactly `&mut x…` of a place rooted in a binding `x`
    /// that is no reference itself: a change through one is a change of `x` for certain, as
    /// `&mut x…` written in the temporary would be (Rust's E0502 for an earlier borrow).
    /// The target is the binding of `x` the `&mut` borrowed (its identity, [`Pass::binding_of`]),
    /// so a later binding that shadows `x` is not changed for certain (review of #162).
    exact: Vec<HashMap<String, (String, Option<u64>)>>,
    /// Per scope (beside `locals`), the identity of each binding of a name in it: a name bound
    /// again, in the same scope or an inner one, is another binding.
    ids: Vec<HashMap<String, u64>>,
    next_id: u64,
    n: &'a mut usize,
}

fn unit(line: usize) -> Expr {
    Expr {
        kind: ExprKind::Unit,
        line,
        text: Default::default(),
    }
}

fn var(n: &str, line: usize) -> Expr {
    Expr {
        kind: ExprKind::Var(n.to_string()),
        line,
        text: Default::default(),
    }
}

/// `lets` then `e`, as a block value (or `e` when there is nothing to bind).
fn wrap(lets: Vec<Stmt>, e: Expr) -> Expr {
    if lets.is_empty() {
        return e;
    }
    let line = e.line;
    Expr {
        kind: ExprKind::Block(lets, Some(Box::new(e))),
        line,
        text: Default::default(),
    }
}

fn wrap_stmt(mut lets: Vec<Stmt>, s: Stmt) -> Stmt {
    if lets.is_empty() {
        return s;
    }
    lets.push(s);
    Stmt::Block(lets)
}

/// A value form: `&e` of one borrows a temporary (RFC-0012 4.5). Places (names, fields,
/// elements, ranges, derefs), text literals and views keep their own meaning.
fn value_form(e: &Expr) -> bool {
    matches!(
        e.kind,
        ExprKind::Int(..)
            | ExprKind::Float(..)
            | ExprKind::Bool(_)
            | ExprKind::Bin(..)
            | ExprKind::Not(_)
            | ExprKind::Neg(_)
            | ExprKind::Call(..)
            | ExprKind::Method(..)
            | ExprKind::Static(..)
            | ExprKind::Cast(..)
            | ExprKind::StructLit(..)
            | ExprKind::Variant(..)
            | ExprKind::Try(_)
            | ExprKind::ArrayRepeat(..)
            | ExprKind::ArrayList(_)
            | ExprKind::If(..)
            | ExprKind::Match(..)
            | ExprKind::Block(..)
    )
}

/// Parts with no effect of their own whose subexpressions run in order (nothing to bind early
/// for the part itself).
fn aggregate(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::StructLit(..)
        | ExprKind::Variant(..)
        | ExprKind::ArrayList(_)
        | ExprKind::ArrayRepeat(..)
        | ExprKind::Not(_) => true,
        ExprKind::Bin(op, ..) => NONTRAP.contains(op),
        _ => false,
    }
}

/// A place path that forms no index (so it cannot trap): `x`, `x.f.g`, `*r`.
fn place_path(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Var(_) => true,
        ExprKind::Field(b, _) => place_path(b),
        ExprKind::Deref(b) => matches!(b.kind, ExprKind::Var(_)),
        _ => false,
    }
}

/// A place that is not a plain path (indexed or a range): it cannot be moved earlier.
fn indexed_place(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Index(..) | ExprKind::Range(..) => true,
        ExprKind::Field(b, _) | ExprKind::Deref(b) => indexed_place(b),
        _ => false,
    }
}

/// The subexpressions of `e` in evaluation order (inner scopes excluded: `if`, `match`,
/// blocks, `&&`/`||` and `await` are handled by the caller).
fn kids_mut(e: &mut Expr) -> Vec<&mut Expr> {
    match &mut e.kind {
        ExprKind::Bin(_, a, b) | ExprKind::Index(a, b) | ExprKind::Span(a, b) => vec![a, b],
        ExprKind::Range(a, b, c) => vec![a, b, c],
        ExprKind::Not(x)
        | ExprKind::Neg(x)
        | ExprKind::Cast(x, _)
        | ExprKind::Try(x)
        | ExprKind::Field(x, _)
        | ExprKind::Deref(x)
        | ExprKind::Inout(x)
        | ExprKind::MutBorrow(x)
        | ExprKind::ArrayRepeat(x, _)
        | ExprKind::ArrayRepeatN(x, _)
        | ExprKind::ConstText(_, x) => vec![x],
        ExprKind::Return(Some(x)) => vec![x],
        ExprKind::Method(r, _, xs) => std::iter::once(&mut **r).chain(xs.iter_mut()).collect(),
        ExprKind::Call(_, xs)
        | ExprKind::Static(_, _, xs)
        | ExprKind::ArrayList(xs)
        | ExprKind::Variant(_, _, xs) => xs.iter_mut().collect(),
        ExprKind::StructLit(_, fs) => fs.iter_mut().map(|(_, x)| x).collect(),
        _ => Vec::new(),
    }
}

fn kids(e: &Expr) -> Vec<&Expr> {
    match &e.kind {
        ExprKind::Bin(_, a, b) | ExprKind::Index(a, b) | ExprKind::Span(a, b) => vec![a, b],
        ExprKind::Range(a, b, c) => vec![a, b, c],
        ExprKind::Not(x)
        | ExprKind::Neg(x)
        | ExprKind::Cast(x, _)
        | ExprKind::Try(x)
        | ExprKind::Field(x, _)
        | ExprKind::Deref(x)
        | ExprKind::Inout(x)
        | ExprKind::MutBorrow(x)
        | ExprKind::ArrayRepeat(x, _)
        | ExprKind::ArrayRepeatN(x, _)
        | ExprKind::ConstText(_, x) => vec![x],
        ExprKind::Return(Some(x)) => vec![x],
        ExprKind::Method(r, _, xs) => std::iter::once(&**r).chain(xs.iter()).collect(),
        ExprKind::Call(_, xs)
        | ExprKind::Static(_, _, xs)
        | ExprKind::ArrayList(xs)
        | ExprKind::Variant(_, _, xs) => xs.iter().collect(),
        ExprKind::StructLit(_, fs) => fs.iter().map(|(_, x)| x).collect(),
        _ => Vec::new(),
    }
}

/// An inner scope: its temporaries are its own, and to its statement it is one opaque part.
fn inner_scope(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::If(..)
        | ExprKind::Match(..)
        | ExprKind::Block(..)
        | ExprKind::UnsafeBlock(..)
        | ExprKind::Await(_) => true,
        ExprKind::Bin(op, ..) => *op == "&&" || *op == "||",
        _ => false,
    }
}

impl<'a> Pass<'a> {
    /// The contexts of `e`'s subexpressions, in the order of `kids`.
    fn kid_ctxs(&self, e: &Expr) -> Vec<Ctx<'a>> {
        let params: &'a HashMap<String, Vec<TyExpr>> = self.params;
        match &e.kind {
            ExprKind::Call(f, xs) => (0..xs.len())
                .map(|i| match params.get(f).and_then(|ps| ps.get(i)) {
                    Some(t) => Ctx::Arg(t),
                    None => Ctx::Value,
                })
                .collect(),
            ExprKind::Method(_, _, xs) => std::iter::once(Ctx::Place)
                .chain(xs.iter().map(|_| Ctx::Value))
                .collect(),
            ExprKind::Field(..)
            | ExprKind::Deref(_)
            | ExprKind::Inout(_)
            | ExprKind::MutBorrow(_) => {
                vec![Ctx::Place]
            }
            ExprKind::Index(..) => vec![Ctx::Place, Ctx::Value],
            ExprKind::Range(..) => vec![Ctx::Place, Ctx::Value, Ctx::Value],
            _ => kids(e).iter().map(|_| Ctx::Value).collect(),
        }
    }

    /// `Some(mutable)` when `e` is `&v` or `&mut v` that borrows a temporary here.
    fn site(&self, e: &Expr, ctx: Ctx) -> Option<bool> {
        let (m, v) = match &e.kind {
            ExprKind::Inout(v) => (false, v),
            ExprKind::MutBorrow(v) => (true, v),
            _ => return None,
        };
        if !value_form(v) {
            return None;
        }
        match ctx {
            Ctx::Let(_) | Ctx::Own => Some(m),
            Ctx::Arg(TyExpr::Ref(pm, inner)) if *pm == m => match &**inner {
                TyExpr::Named(n) if n == "str" || n == "CStr" => None,
                // `&e` to a `&u32` parameter already passes the value (no address is taken).
                TyExpr::Named(n) if !m && SCALARS.contains(&n.as_str()) => None,
                TyExpr::Slice(_) => {
                    matches!(v.kind, ExprKind::ArrayList(_) | ExprKind::ArrayRepeat(..))
                        .then_some(m)
                }
                _ => Some(m),
            },
            _ => None,
        }
    }

    /// The number of temporaries `e` makes in the current scope.
    fn sites(&self, e: &Expr, ctx: Ctx) -> usize {
        if inner_scope(e) {
            return 0;
        }
        if self.site(e, ctx).is_some() {
            let (ExprKind::Inout(v) | ExprKind::MutBorrow(v)) = &e.kind else {
                unreachable!()
            };
            return 1 + self.sites(v, Ctx::Value);
        }
        kids(e)
            .into_iter()
            .zip(self.kid_ctxs(e))
            .map(|(k, c)| self.sites(k, c))
            .sum()
    }

    /// The names the temporaries `e` makes in the current scope may change.
    fn site_muts(&self, e: &Expr, ctx: Ctx, out: &mut Muts) {
        if inner_scope(e) {
            return;
        }
        if self.site(e, ctx).is_some() {
            self.changes(e, out);
            return;
        }
        for (k, c) in kids(e).into_iter().zip(self.kid_ctxs(e)) {
            self.site_muts(k, c, out);
        }
    }

    /// Every name `e` may change, at any depth. Definitely (`def`): `&mut x…`, a name passed
    /// to a `&mut` parameter (a `&mut` reference passed on), the receiver of a changing method,
    /// and the target of an assignment in a block. Possibly (#149): every name such a name, or
    /// a reference, view or holder passed to any call (a function pointer's `&mut` parameter,
    /// a holder moved into a writer), may reach (`mkm(ra)` with `let ra = &mut a;` changes
    /// `a`).
    fn changes(&self, e: &Expr, out: &mut Muts) {
        let def = |n: Option<String>, out: &mut Muts| {
            if let Some(n) = n {
                if let Some((x, id)) = self.exact_of(&n)
                    && self.binding_of(x) == *id
                {
                    out.def.insert(x.clone());
                }
                out.def.insert(n.clone());
                self.reach_name(&n, &mut out.all);
            }
        };
        let args: &[Expr] = match &e.kind {
            ExprKind::Call(_, xs) | ExprKind::Static(_, _, xs) | ExprKind::Method(_, _, xs) => xs,
            _ => &[],
        };
        for x in args {
            if let Some(n) = root_name(x)
                && self.reach_of(&n).is_some()
            {
                self.reach_name(&n, &mut out.all);
            }
        }
        match &e.kind {
            ExprKind::MutBorrow(p) => def(root_name(p), out),
            ExprKind::Call(f, xs) => {
                if let Some(ps) = self.params.get(f) {
                    for (x, t) in xs.iter().zip(ps) {
                        if matches!(t, TyExpr::Ref(true, _)) {
                            def(root_name(x), out);
                        }
                    }
                }
            }
            ExprKind::Method(r, m, _)
                if super::lower::MUTATING_METHODS.contains(&m.as_str()) || m == "as_mut_slice" =>
            {
                def(root_name(r), out)
            }
            _ => {}
        }
        let mut st = Vec::new();
        if let ExprKind::Block(b, _) | ExprKind::UnsafeBlock(b, _) = &e.kind {
            stmt_targets(b, &mut st);
        }
        for t in st {
            def(root_name(t), out);
        }
        for k in all_exprs(e) {
            self.changes(k, out);
        }
    }

    /// What the innermost binding of `n` may reach, if it may hold a reference, view or holder.
    fn reach_of(&self, n: &str) -> Option<&HashSet<String>> {
        let i = self.locals.iter().rposition(|s| s.contains(n))?;
        self.refs[i].get(n)
    }

    /// The identity of the binding `n` names here (`None` outside every local scope: a global).
    fn binding_of(&self, n: &str) -> Option<u64> {
        let i = self.locals.iter().rposition(|s| s.contains(n))?;
        self.ids[i].get(n).copied()
    }

    /// The place the innermost binding of `n` is exactly `&mut` of, if it is.
    fn exact_of(&self, n: &str) -> Option<&(String, Option<u64>)> {
        let i = self.locals.iter().rposition(|s| s.contains(n))?;
        self.exact[i].get(n)
    }

    /// `n` and every name it may reach as a reference, view or holder.
    fn reach_name(&self, n: &str, out: &mut HashSet<String>) {
        out.insert(n.to_string());
        if let Some(r) = self.reach_of(n) {
            out.extend(r.iter().cloned());
        }
    }

    fn push_scope(&mut self, names: HashSet<String>) {
        let mut ids = HashMap::new();
        for n in &names {
            self.next_id += 1;
            ids.insert(n.clone(), self.next_id);
        }
        self.ids.push(ids);
        self.locals.push(names);
        self.refs.push(HashMap::new());
        self.exact.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.locals.pop();
        self.ids.pop();
        self.refs.pop();
        self.exact.pop();
    }

    /// The names a value of `e` may reach through a reference or view it holds (#149): what
    /// it borrows (`&x…`, `&mut x…`, a view of a receiver), and what every reference, view or
    /// holder it names reaches, at any depth (a call's result may be tied to any argument).
    fn reached(&self, e: &Expr, out: &mut HashSet<String>) {
        match &e.kind {
            ExprKind::Inout(p) | ExprKind::MutBorrow(p) => {
                if let Some(n) = root_name(p) {
                    self.reach_name(&n, out);
                }
            }
            ExprKind::Var(n) if self.reach_of(n).is_some() => self.reach_name(n, out),
            ExprKind::Method(r, m, _) if VIEW_METHODS.contains(&m.as_str()) => {
                if let Some(n) = root_name(r) {
                    self.reach_name(&n, out);
                }
            }
            _ => {}
        }
        for k in all_exprs(e) {
            self.reached(k, out);
        }
    }

    /// `name` is bound in the current scope to a value of `init`: it reaches what that value
    /// reaches, and nothing an earlier binding of the name reached.
    fn bind_refs(&mut self, name: &str, init: &Expr) {
        let mut r = HashSet::new();
        self.reached(init, &mut r);
        let exact = match &init.kind {
            ExprKind::MutBorrow(p) => root_name(p).filter(|x| r.len() == 1 && r.contains(x)),
            _ => None,
        };
        let entry = exact.map(|x| {
            let id = self.binding_of(&x);
            (x, id)
        });
        let ex = self.exact.last_mut().unwrap();
        match entry {
            Some(e) => ex.insert(name.to_string(), e),
            None => ex.remove(name),
        };
        let top = self.refs.last_mut().unwrap();
        if r.is_empty() {
            top.remove(name);
        } else {
            top.insert(name.to_string(), r);
        }
    }

    /// `target` (a binding or a place in one) is assigned a value of `value`: the binding may
    /// also reach what that value reaches.
    fn assign_refs(&mut self, target: &str, value: &Expr) {
        let mut r = HashSet::new();
        self.reached(value, &mut r);
        if r.is_empty() {
            return;
        }
        if let Some(i) = self.locals.iter().rposition(|s| s.contains(target)) {
            self.exact[i].remove(target);
            self.refs[i]
                .entry(target.to_string())
                .or_default()
                .extend(r);
        }
    }

    fn bind_reach(&mut self, name: &str, r: HashSet<String>) {
        if !r.is_empty() {
            self.refs.last_mut().unwrap().insert(name.to_string(), r);
        }
    }

    /// Every name a pattern binds reaches what its scrutinee reaches.
    fn bind_pat_refs(&mut self, p: &Pat, scrut: &Expr) {
        let mut r = HashSet::new();
        self.reached(scrut, &mut r);
        if r.is_empty() {
            return;
        }
        let mut names = Vec::new();
        pat_names(p, &mut names);
        for n in names {
            self.bind_reach(&n, r.clone());
        }
    }

    fn is_local(&self, n: &str) -> bool {
        self.locals.iter().any(|s| s.contains(n))
    }

    fn local(&mut self, n: &str) {
        self.locals.last_mut().unwrap().insert(n.to_string());
        self.next_id += 1;
        let id = self.next_id;
        self.ids.last_mut().unwrap().insert(n.to_string(), id);
    }

    /// Whether `e` may stay where it is when a temporary made later in the statement is
    /// evaluated before it: it runs no code, reads no `global var` and cannot trap.
    fn pure(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Int(..)
            | ExprKind::Float(..)
            | ExprKind::Bool(_)
            | ExprKind::Str(_)
            | ExprKind::Unit
            | ExprKind::Bytes(_) => true,
            ExprKind::Var(n) => self.is_local(n) || !self.globals.contains(n),
            ExprKind::Field(b, _) => place_path(b) && self.pure(root_of(b)),
            ExprKind::Deref(b) => matches!(b.kind, ExprKind::Var(_)) && self.pure(b),
            // Taking an address runs nothing (a global's address does not change).
            ExprKind::Inout(p) | ExprKind::MutBorrow(p) => place_path(p),
            ExprKind::Static(_, m, xs) => m == "new" && xs.is_empty(),
            _ if aggregate(e) => kids(e).into_iter().all(|k| self.pure(k)),
            _ => false,
        }
    }

    fn name(&mut self, prefix: &str, e: &Expr) -> String {
        *self.n += 1;
        let n = format!("{prefix}{}", self.n);
        NAMES.with(|m| m.borrow_mut().insert(n.clone(), describe(e)));
        n
    }

    /// Bind `e` early: `let early.N = e;`, and `e` becomes the name. `&v` of a value that is
    /// no temporary (it goes to a `&u32`-style parameter, which takes the value) binds `v`.
    fn hoist(&mut self, e: &mut Expr, lets: &mut Vec<Stmt>) {
        if let ExprKind::Inout(v) = &mut e.kind
            && value_form(v)
        {
            return self.hoist(v, lets);
        }
        let line = e.line;
        let name = self.name(EARLY, e);
        let init = std::mem::replace(e, var(&name, line));
        lets.push(Stmt::Let {
            mutable: false,
            name,
            ty: None,
            init,
            line,
        });
    }

    fn block(&mut self, stmts: Vec<Stmt>) -> R<Vec<Stmt>> {
        self.push_scope(HashSet::new());
        let mut out = Vec::new();
        let r = stmts.into_iter().try_for_each(|s| self.stmt(s, &mut out));
        self.pop_scope();
        r.map(|_| out)
    }

    /// A block value: its statements, and its tail, whose temporaries end with the block.
    fn block_val(&mut self, stmts: &mut Vec<Stmt>, tail: Option<&mut Expr>) -> R<()> {
        self.push_scope(HashSet::new());
        let r = (|| {
            let mut out = Vec::new();
            for s in std::mem::take(stmts) {
                self.stmt(s, &mut out)?;
            }
            if let Some(t) = tail {
                let mut lets = Vec::new();
                self.walk(t, Ctx::Own, false, &mut lets)?;
                out.extend(lets);
            }
            *stmts = out;
            Ok(())
        })();
        self.pop_scope();
        r
    }

    /// An expression that is a temporary scope of its own (a condition, an operand of
    /// `&&`/`||`): its temporaries end with it.
    fn scoped(&mut self, e: &mut Expr, ctx: Ctx) -> R<()> {
        let mut lets = Vec::new();
        self.walk(e, ctx, false, &mut lets)?;
        if !lets.is_empty() {
            let x = std::mem::replace(e, unit(e.line));
            *e = wrap(lets, x);
        }
        Ok(())
    }

    /// A branch or arm value.
    fn branch(&mut self, e: &mut Expr) -> R<()> {
        match &mut e.kind {
            ExprKind::Block(st, tail) => self.block_val(st, tail.as_deref_mut()),
            _ => self.scoped(e, Ctx::Own),
        }
    }

    fn pat_scope(&mut self, p: &Pat) {
        fn names(p: &Pat, out: &mut HashSet<String>) {
            match p {
                Pat::Bind(n) => {
                    out.insert(n.clone());
                }
                Pat::Variant(_, _, ps) => ps.iter().for_each(|p| names(p, out)),
                Pat::Wild | Pat::Unit => {}
            }
        }
        let mut s = HashSet::new();
        names(p, &mut s);
        self.push_scope(s);
    }

    /// Rewrite `e`, a part of the current temporary scope, pushing the hidden `let`s it needs
    /// onto `lets` in evaluation order. `later`: a temporary of this scope is made after `e`
    /// in source order, so whatever in `e` must run first is bound early.
    fn walk(&mut self, e: &mut Expr, ctx: Ctx, later: bool, lets: &mut Vec<Stmt>) -> R<()> {
        self.walk_m(e, ctx, later, &Muts::default(), lets)
    }

    /// `walk` with `muts`: the names a temporary made later in this scope may change (it
    /// borrows them `&mut`, passes a `&mut` reference of that name on, or calls a changing
    /// method on them). A part before that temporary which reads one of them is bound first
    /// (left to right, as Rust); one that borrows it in place is an error.
    fn walk_m(
        &mut self,
        e: &mut Expr,
        ctx: Ctx,
        later: bool,
        muts: &Muts,
        lets: &mut Vec<Stmt>,
    ) -> R<()> {
        if inner_scope(e) {
            match &mut e.kind {
                ExprKind::If(c, t, f) => {
                    self.scoped(c, Ctx::Value)?;
                    self.branch(t)?;
                    if let Some(f) = f {
                        self.branch(f)?;
                    }
                }
                ExprKind::Match(s, arms) => {
                    // The scrutinee's temporaries live to the end of the whole `match`.
                    let mut sl = Vec::new();
                    self.walk(s, Ctx::Own, false, &mut sl)?;
                    for (p, a) in arms.iter_mut() {
                        self.pat_scope(p);
                        self.bind_pat_refs(p, s);
                        let r = self.branch(a);
                        self.pop_scope();
                        r?;
                    }
                    if !sl.is_empty() {
                        let m = std::mem::replace(e, unit(e.line));
                        *e = wrap(sl, m);
                    }
                }
                ExprKind::Block(st, tail) => self.block_val(st, tail.as_deref_mut())?,
                ExprKind::UnsafeBlock(st, tail) => self.block_val(st, Some(tail))?,
                ExprKind::Bin(_, l, r) => {
                    self.scoped(l, Ctx::Value)?;
                    self.scoped(r, Ctx::Value)?;
                }
                _ => {}
            }
            if later && (!self.pure(e) || mentions(e, &muts.all)) {
                self.hoist(e, lets);
            }
            return Ok(());
        }
        if let Some(m) = self.site(e, ctx) {
            let line = e.line;
            let (ExprKind::Inout(v) | ExprKind::MutBorrow(v)) = &mut e.kind else {
                unreachable!()
            };
            let mut v = std::mem::replace(&mut **v, unit(line));
            self.walk(&mut v, Ctx::Value, false, lets)?;
            let name = self.name(TEMP, &v);
            let ty = match ctx {
                Ctx::Arg(TyExpr::Ref(_, t)) | Ctx::Let(Some(TyExpr::Ref(_, t))) => {
                    match (&**t, &v.kind) {
                        (TyExpr::Slice(el), ExprKind::ArrayList(xs)) => {
                            Some(TyExpr::Array(el.clone(), xs.len() as u64))
                        }
                        (TyExpr::Slice(el), ExprKind::ArrayRepeat(_, n)) => {
                            Some(TyExpr::Array(el.clone(), *n))
                        }
                        (TyExpr::Slice(_), _) => None,
                        (t, _) => Some(t.clone()),
                    }
                }
                _ => None,
            };
            // A `var`, so that a scalar temporary is a place in memory like any borrowed local
            // (nothing can name it to assign it).
            lets.push(Stmt::Let {
                mutable: true,
                name: name.clone(),
                ty,
                init: v,
                line,
            });
            let x = Box::new(var(&name, line));
            e.kind = if m {
                ExprKind::MutBorrow(x)
            } else {
                ExprKind::Inout(x)
            };
            return Ok(());
        }
        let ctxs = self.kid_ctxs(e);
        let counts: Vec<usize> = kids(e)
            .into_iter()
            .zip(&ctxs)
            .map(|(k, c)| self.sites(k, *c))
            .collect();
        let agg = aggregate(e);
        // An aggregate is never bound early itself: each of its parts is, in order. Any other
        // part is bound early as a whole (after its own temporaries), so only its parts before
        // a temporary of its own need binding first.
        let base = later && agg;
        let mut after_muts: Vec<Muts> = Vec::new();
        {
            let ks = kids(e);
            for i in 0..ks.len() {
                let mut m = if base { muts.clone() } else { Muts::default() };
                for (k, c) in ks[i + 1..].iter().zip(&ctxs[i + 1..]) {
                    self.site_muts(k, *c, &mut m);
                }
                after_muts.push(m);
            }
        }
        for (i, (k, c)) in kids_mut(e).into_iter().zip(ctxs).enumerate() {
            let after = counts[i + 1..].iter().sum::<usize>() > 0;
            self.walk_m(k, c, base || after, &after_muts[i], lets)?;
        }
        // A part that a later temporary may change stays in place only if it is a borrow,
        // which would overlap the temporary's `&mut`: an error, as in Rust (E0502).
        let changed = later && mentions(e, &muts.all);
        let borrow = matches!(e.kind, ExprKind::Inout(_) | ExprKind::MutBorrow(_));
        if later && mentions(e, &muts.def) && (matches!(ctx, Ctx::Place) || borrow) {
            let n = muts
                .def
                .iter()
                .find(|n| mentions(e, &HashSet::from([(*n).clone()])))
                .cloned()
                .unwrap_or_default();
            return Err(Diag::new(
                "type",
                e.line,
                format!(
                    "`{}` borrows `{n}`, and a temporary made later in this statement changes `{n}` (it borrows it `&mut`): the two borrows overlap (RFC-0012 4.5). Bind the temporary with `let` before this statement, then borrow the name",
                    describe(e)
                ),
            )
            .with("rule", "temporary_order"));
        }
        // A place (a receiver, a base) is not read here: the operation that uses it runs after
        // the statement's temporaries, as without them.
        // A borrow of a place the temporary only may change (through a reference) stays where
        // it is: it reads nothing, and the IR check sees whether the two overlap.
        if later
            && !agg
            && (!self.pure(e) || (changed && !borrow))
            && !(matches!(ctx, Ctx::Place) && place_path(e))
        {
            if matches!(ctx, Ctx::Place) && indexed_place(e) {
                return Err(Diag::new(
                    "type",
                    e.line,
                    format!(
                        "`{}` is a place formed before a temporary that this statement borrows, and a temporary is made first: the bounds check would move after it (RFC-0012 4.5). Bind the temporary with `let` before this statement, then borrow the name",
                        describe(e)
                    ),
                )
                .with("rule", "temporary_order"));
            }
            self.hoist(e, lets);
        }
        Ok(())
    }

    fn stmt(&mut self, s: Stmt, out: &mut Vec<Stmt>) -> R<()> {
        match s {
            Stmt::Let {
                mutable: false,
                name,
                ty,
                init,
                line,
            } if self.site(&init, Ctx::Let(ty.as_ref())).is_some() => {
                // `let r = &e;`: the temporary lives as long as `r` (Rust's extension).
                let mut lets = Vec::new();
                let mut init = init;
                self.walk(&mut init, Ctx::Let(ty.as_ref()), false, &mut lets)?;
                // `lets` ends with the temporary's own `let`; the parts before it are its
                // value's temporaries, which end with that `let` statement.
                let Some(Stmt::Let {
                    mutable: _,
                    name: t,
                    ty: tt,
                    init: v,
                    line: tl,
                }) = lets.pop()
                else {
                    unreachable!()
                };
                out.push(Stmt::Let {
                    mutable: true,
                    name: t.clone(),
                    ty: tt,
                    init: wrap(lets, v),
                    line: tl,
                });
                self.local(&t);
                self.bind_refs(&name, &init);
                out.push(Stmt::Let {
                    mutable: false,
                    name: name.clone(),
                    ty,
                    init,
                    line,
                });
                self.local(&name);
            }
            Stmt::Let {
                mutable,
                name,
                ty,
                mut init,
                line,
            } => {
                let mut lets = Vec::new();
                self.walk(&mut init, Ctx::Value, false, &mut lets)?;
                self.bind_refs(&name, &init);
                out.push(Stmt::Let {
                    mutable,
                    name: name.clone(),
                    ty,
                    init: wrap(lets, init),
                    line,
                });
                self.local(&name);
            }
            Stmt::Assign {
                target,
                mut value,
                line,
            } => {
                let mut lets = Vec::new();
                self.walk(&mut value, Ctx::Value, false, &mut lets)?;
                if !lets.is_empty() {
                    self.target_after(&target, false)?;
                }
                if let Some(n) = root_name(&target) {
                    // A reference stored into a binding or a holder's field.
                    self.assign_refs(&n, &value);
                }
                out.push(wrap_stmt(
                    lets,
                    Stmt::Assign {
                        target,
                        value,
                        line,
                    },
                ));
            }
            Stmt::OpAssign {
                op,
                target,
                mut value,
                line,
            } => {
                let mut lets = Vec::new();
                self.walk(&mut value, Ctx::Value, false, &mut lets)?;
                if !lets.is_empty() {
                    self.target_after(&target, true)?;
                }
                out.push(wrap_stmt(
                    lets,
                    Stmt::OpAssign {
                        op,
                        target,
                        value,
                        line,
                    },
                ));
            }
            Stmt::Expr(mut e) => {
                let mut lets = Vec::new();
                self.walk(&mut e, Ctx::Value, false, &mut lets)?;
                out.push(wrap_stmt(lets, Stmt::Expr(e)));
            }
            Stmt::Tail(mut e) => {
                let mut lets = Vec::new();
                self.walk(&mut e, Ctx::Value, false, &mut lets)?;
                out.push(wrap_stmt(lets, Stmt::Tail(e)));
            }
            Stmt::Return(Some(mut e), line) => {
                let mut lets = Vec::new();
                self.walk(&mut e, Ctx::Value, false, &mut lets)?;
                out.push(Stmt::Return(Some(wrap(lets, e)), line));
            }
            Stmt::If {
                mut cond,
                then,
                els,
            } => {
                self.scoped(&mut cond, Ctx::Value)?;
                let then = self.block(then)?;
                let els = self.block(els)?;
                out.push(Stmt::If { cond, then, els });
            }
            Stmt::While { mut cond, body } => {
                self.scoped(&mut cond, Ctx::Value)?;
                let body = self.block(body)?;
                out.push(Stmt::While { cond, body });
            }
            Stmt::Loop(b, l) => {
                let b = self.block(b)?;
                out.push(Stmt::Loop(b, l));
            }
            f @ Stmt::For { .. } => {
                let (lets, f) = self.for_stmt(f)?;
                out.push(wrap_stmt(lets, f));
            }
            Stmt::Labeled(l, inner) => {
                // The label stays on the loop; a `for` iterable's temporaries go before it.
                let (lets, s) = match *inner {
                    f @ Stmt::For { .. } => self.for_stmt(f)?,
                    s => {
                        let mut v = Vec::new();
                        self.stmt(s, &mut v)?;
                        (Vec::new(), v.pop().unwrap())
                    }
                };
                out.push(wrap_stmt(lets, Stmt::Labeled(l, Box::new(s))));
            }
            Stmt::Critical(b, l) => {
                let b = self.block(b)?;
                out.push(Stmt::Critical(b, l));
            }
            Stmt::Block(b) => {
                let b = self.block(b)?;
                out.push(Stmt::Block(b));
            }
            Stmt::Unsafe(b) => {
                let b = self.block(b)?;
                out.push(Stmt::Unsafe(b));
            }
            Stmt::Match {
                mut scrut,
                arms,
                line,
            } => {
                // The scrutinee's temporaries live to the end of the whole `match`.
                let mut lets = Vec::new();
                self.walk(&mut scrut, Ctx::Own, false, &mut lets)?;
                let mut out_arms = Vec::new();
                for (p, body) in arms {
                    self.pat_scope(&p);
                    self.bind_pat_refs(&p, &scrut);
                    let b = self.block(body);
                    self.pop_scope();
                    out_arms.push((p, b?));
                }
                out.push(wrap_stmt(
                    lets,
                    Stmt::Match {
                        scrut,
                        arms: out_arms,
                        line,
                    },
                ));
            }
            // No expression: nothing to rewrite. Every variant is named (no `_`), so a new
            // statement form must be handled here before it compiles.
            s @ (Stmt::Return(None, _)
            | Stmt::Break(..)
            | Stmt::Continue(..)
            | Stmt::Shared { .. }) => out.push(s),
        }
        Ok(())
    }

    /// `for`: the iterable's temporaries live to the end of the loop.
    fn for_stmt(&mut self, s: Stmt) -> R<(Vec<Stmt>, Stmt)> {
        let Stmt::For {
            var,
            mut iter,
            mut end,
            body,
            line,
        } = s
        else {
            unreachable!()
        };
        let mut lets = Vec::new();
        let after = end
            .as_ref()
            .is_some_and(|(e, _)| self.sites(e, Ctx::Value) > 0);
        // `start..end` runs left to right: a start that the end's temporary may change is read
        // first (review of #118: `for i in a..peek(&mkm(&mut a))`).
        let mut muts = Muts::default();
        if let Some((e, _)) = &end {
            self.site_muts(e, Ctx::Value, &mut muts);
        }
        self.walk_m(&mut iter, Ctx::Own, after, &muts, &mut lets)?;
        if let Some((e, _)) = &mut end {
            self.walk(e, Ctx::Value, false, &mut lets)?;
        }
        // The variable of `for x in &mut v` (or over a view) reaches what the iterable does.
        self.push_scope(HashSet::from([var.clone()]));
        self.bind_refs(&var, &iter);
        let body = self.block(body);
        self.pop_scope();
        Ok((
            lets,
            Stmt::For {
                var,
                iter,
                end,
                body: body?,
                line,
            },
        ))
    }

    /// The place an assignment writes is formed after its value, as without temporaries; it
    /// may not run code, and an `op=` (which reads it first) may only be a local path.
    fn target_after(&self, target: &Expr, reads: bool) -> R<()> {
        let mut bad = false;
        let mut check = |x: &Expr| {
            fn walk(x: &Expr, f: &mut dyn FnMut(&Expr)) {
                f(x);
                for k in kids(x) {
                    walk(k, f);
                }
            }
            walk(x, &mut |y| {
                bad |= matches!(
                    y.kind,
                    ExprKind::Call(..) | ExprKind::Method(..) | ExprKind::Try(_)
                ) || inner_scope(y);
            });
        };
        check(target);
        // `p op= v` reads `p` (and checks its index) before `v` is evaluated.
        let through_ref = |e: &Expr| {
            fn deref(e: &Expr) -> bool {
                match &e.kind {
                    ExprKind::Deref(_) => true,
                    ExprKind::Field(b, _) | ExprKind::Index(b, _) => deref(b),
                    _ => false,
                }
            }
            deref(e) || matches!(&root_of(e).kind, ExprKind::Var(n) if self.ref_params.contains(n))
        };
        if reads && (indexed_place(target) || through_ref(target) || !self.pure(root_of(target))) {
            bad = true;
        }
        if bad {
            return Err(Diag::new(
                "type",
                target.line,
                format!(
                    "`{}` is written by a statement that borrows a temporary, and a temporary is made before the rest of the statement (RFC-0012 4.5): its place {} Bind the temporary with `let` before this statement, then borrow the name",
                    describe(target),
                    if reads {
                        "is read after the temporary is made instead of before."
                    } else {
                        "would run code after the temporary is made."
                    }
                ),
            )
            .with("rule", "temporary_order"));
        }
        Ok(())
    }
}

/// The name a place path starts from.
fn root_of(e: &Expr) -> &Expr {
    match &e.kind {
        ExprKind::Field(b, _) | ExprKind::Index(b, _) | ExprKind::Deref(b) => root_of(b),
        _ => e,
    }
}

/// The variable a place (or a name passed on) is rooted in.
fn root_name(e: &Expr) -> Option<String> {
    match &e.kind {
        ExprKind::Var(n) => Some(n.clone()),
        ExprKind::Field(b, _)
        | ExprKind::Index(b, _)
        | ExprKind::Range(b, ..)
        | ExprKind::Deref(b) => root_name(b),
        _ => None,
    }
}

/// Whether `e` names any of `names`, at any depth.
fn mentions(e: &Expr, names: &HashSet<String>) -> bool {
    if names.is_empty() {
        return false;
    }
    if let ExprKind::Var(n) = &e.kind
        && names.contains(n)
    {
        return true;
    }
    all_exprs(e).into_iter().any(|k| mentions(k, names))
}

/// Every expression directly inside `e`, inner scopes and their statements included.
fn all_exprs(e: &Expr) -> Vec<&Expr> {
    let mut out = kids(e);
    match &e.kind {
        ExprKind::If(c, t, f) => {
            out.push(c);
            out.push(t);
            out.extend(f.as_deref());
        }
        ExprKind::Match(x, arms) => {
            out.push(x);
            out.extend(arms.iter().map(|(_, a)| a));
        }
        ExprKind::Block(st, t) => {
            stmt_exprs(st, &mut out);
            out.extend(t.as_deref());
        }
        ExprKind::UnsafeBlock(st, t) => {
            stmt_exprs(st, &mut out);
            out.push(t);
        }
        ExprKind::Await(x) => out.push(x),
        // `&&`/`||` are inner scopes for `kids`, but their operands are still inside.
        ExprKind::Bin(op, a, b) if *op == "&&" || *op == "||" => {
            out.push(a);
            out.push(b);
        }
        _ => {}
    }
    out
}

/// The expressions of statements, at any depth.
fn stmt_exprs<'e>(st: &'e [Stmt], out: &mut Vec<&'e Expr>) {
    for s in st {
        match s {
            Stmt::Let { init: e, .. }
            | Stmt::Expr(e)
            | Stmt::Tail(e)
            | Stmt::Return(Some(e), _) => out.push(e),
            Stmt::Assign { target, value, .. } | Stmt::OpAssign { target, value, .. } => {
                out.push(target);
                out.push(value);
            }
            Stmt::If { cond, then, els } => {
                out.push(cond);
                stmt_exprs(then, out);
                stmt_exprs(els, out);
            }
            Stmt::While { cond, body } => {
                out.push(cond);
                stmt_exprs(body, out);
            }
            Stmt::For {
                iter, end, body, ..
            } => {
                out.push(iter);
                if let Some((e, _)) = end {
                    out.push(e);
                }
                stmt_exprs(body, out);
            }
            Stmt::Match { scrut, arms, .. } => {
                out.push(scrut);
                arms.iter().for_each(|(_, b)| stmt_exprs(b, out));
            }
            Stmt::Loop(b, _) | Stmt::Critical(b, _) | Stmt::Block(b) | Stmt::Unsafe(b) => {
                stmt_exprs(b, out)
            }
            Stmt::Labeled(_, s) => stmt_exprs(std::slice::from_ref(&**s), out),
            _ => {}
        }
    }
}

/// The places statements assign, at any depth.
fn stmt_targets<'e>(st: &'e [Stmt], out: &mut Vec<&'e Expr>) {
    for s in st {
        match s {
            Stmt::Assign { target, .. } | Stmt::OpAssign { target, .. } => out.push(target),
            Stmt::If { then, els, .. } => {
                stmt_targets(then, out);
                stmt_targets(els, out);
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => stmt_targets(body, out),
            Stmt::Match { arms, .. } => arms.iter().for_each(|(_, b)| stmt_targets(b, out)),
            Stmt::Loop(b, _) | Stmt::Critical(b, _) | Stmt::Block(b) | Stmt::Unsafe(b) => {
                stmt_targets(b, out)
            }
            Stmt::Labeled(_, s) => stmt_targets(std::slice::from_ref(&**s), out),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every statement form, named without a `_` arm: a new form fails to compile here until
    /// it has a sample below (and `Pass::stmt`, which also names every form, handles it).
    fn form(s: &Stmt) -> &'static str {
        match s {
            Stmt::Let { .. } => "let",
            Stmt::Assign { .. } => "assign",
            Stmt::Expr(_) => "expr",
            Stmt::Tail(_) => "tail",
            Stmt::If { .. } => "if",
            Stmt::While { .. } => "while",
            Stmt::Loop(..) => "loop",
            Stmt::For { .. } => "for",
            Stmt::Labeled(..) => "labeled",
            Stmt::Break(..) => "break",
            Stmt::Continue(..) => "continue",
            Stmt::OpAssign { .. } => "op_assign",
            Stmt::Return(..) => "return",
            Stmt::Critical(..) => "critical",
            Stmt::Block(_) => "block",
            Stmt::Shared { .. } => "shared",
            Stmt::Unsafe(_) => "unsafe",
            Stmt::Match { .. } => "match",
        }
    }

    const FORMS: &[&str] = &[
        "let",
        "assign",
        "expr",
        "tail",
        "if",
        "while",
        "loop",
        "for",
        "labeled",
        "break",
        "continue",
        "op_assign",
        "return",
        "critical",
        "block",
        "shared",
        "unsafe",
        "match",
    ];

    /// Forms that hold no expression, so no temporary (`shared var` is GPU-only).
    const NO_EXPR: &[&str] = &["break", "continue", "shared"];

    fn temps_in(st: &[Stmt]) -> usize {
        let mut n = 0;
        for s in st {
            if matches!(s, Stmt::Let { name, .. } if is_temp(name)) {
                n += 1;
            }
            match s {
                Stmt::Block(b) | Stmt::Unsafe(b) | Stmt::Critical(b, _) | Stmt::Loop(b, _) => {
                    n += temps_in(b)
                }
                Stmt::Labeled(_, s) => n += temps_in(std::slice::from_ref(&**s)),
                Stmt::For { body, .. } | Stmt::While { body, .. } => n += temps_in(body),
                _ => {}
            }
        }
        fn in_expr(e: &Expr) -> usize {
            let own = match &e.kind {
                ExprKind::Block(st, _) | ExprKind::UnsafeBlock(st, _) => temps_in(st),
                _ => 0,
            };
            own + all_exprs(e).into_iter().map(in_expr).sum::<usize>()
        }
        let mut es = Vec::new();
        stmt_exprs(st, &mut es);
        n + es.into_iter().map(in_expr).sum::<usize>()
    }

    fn forms(st: &[Stmt], v: &mut Vec<&'static str>) {
        for s in st {
            v.push(form(s));
            match s {
                Stmt::Loop(b, _) | Stmt::Block(b) | Stmt::Unsafe(b) | Stmt::Critical(b, _) => {
                    forms(b, v)
                }
                Stmt::While { body, .. } | Stmt::For { body, .. } => forms(body, v),
                Stmt::Labeled(_, s) => forms(std::slice::from_ref(&**s), v),
                _ => {}
            }
        }
    }

    /// Every statement form that holds an expression gives a temporary in it a hidden `let`
    /// (review of #118: a form the pass skipped kept the old order, `for i in a..peek(…)`).
    #[test]
    fn every_statement_form_goes_through_the_pass() {
        let samples: &[(&str, &str)] = &[
            ("let", "let x = peek(&mk(a));"),
            ("assign", "var y = 0u32; y = peek(&mk(a));"),
            ("expr", "use_it(&mk(a));"),
            ("tail", "use_it(&mk(a))"),
            ("if", "if peek(&mk(a)) > 1 { }"),
            ("while", "while peek(&mk(a)) > 9 { }"),
            ("loop", "loop { use_it(&mk(a)); break; }"),
            ("for", "for i in a..peek(&mk(a)) { }"),
            ("labeled", "'l: for i in a..peek(&mk(a)) { break 'l; }"),
            ("break", "loop { break; }"),
            ("continue", "while false { continue; }"),
            ("op_assign", "var z = 0u32; z += peek(&mk(a));"),
            ("return", "return use_it(&mk(a));"),
            ("critical", "critical { use_it(&mk(a)); }"),
            ("block", "{ use_it(&mk(a)); }"),
            ("unsafe", "unsafe { use_it(&mk(a)); }"),
            ("match", "match peek(&mk(a)) { _ => { } }"),
        ];
        let pre = "struct T { id: u32 }\nfn mk(a: u32) -> T { return T { id: a }; }\nfn peek(t: &T) -> u32 { return t.id; }\nfn use_it(t: &T) { }\n";
        let mut seen: HashSet<&str> = HashSet::from(["shared"]);
        for (want, body) in samples {
            let src = format!("{pre}fn f(a: u32) {{ {body} }}\n");
            let toks = super::super::lex::lex(&src).unwrap();
            let mut items = super::super::parse::parse(toks)
                .unwrap_or_else(|d| panic!("{want}: {}", d.to_json()));
            let Some(Item::Fn(f)) = items.last() else {
                unreachable!()
            };
            let mut got = Vec::new();
            forms(&f.body, &mut got);
            assert!(got.contains(want), "{want}: parsed as {got:?}");
            seen.insert(want);
            rewrite(&mut items).unwrap_or_else(|d| panic!("{want}: {}", d.to_json()));
            let Some(Item::Fn(f)) = items.last() else {
                unreachable!()
            };
            let n = temps_in(&f.body);
            if NO_EXPR.contains(want) {
                assert_eq!(n, 0, "{want}");
            } else {
                assert!(n > 0, "{want}: no hidden temporary in {:?}", f.body);
            }
        }
        for f in FORMS {
            assert!(seen.contains(f), "no sample for `{f}`");
        }
    }
}
