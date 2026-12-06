//! Parser for surface syntax v0 (spec/syntax-v0.md). Produces the AST below.

use super::lex::{Tok, Token};
use crate::Diag;
use crate::ir::Attrs;

#[derive(Debug, Clone, PartialEq)]
pub enum TyExpr {
    /// `u32`, `bool`, `Conn`
    Named(String),
    /// `Atomic<bool>`, `Volatile<u32>`
    Generic(String, Box<TyExpr>),
    Array(Box<TyExpr>, u64),
    /// `[T; N]` with a `const` length `N` (RFC-0012 4.1); replaced by `Array` before lowering.
    ArrayN(Box<TyExpr>, String),
    /// `[T]`: a slice view, only as a parameter type (candidates B/C)
    Slice(Box<TyExpr>),
    /// `&T` / `&mut T` (candidate A)
    Ref(bool, Box<TyExpr>),
    /// `*T`, `*shared T`, `*global T`
    Ptr(crate::ir::Space, Box<TyExpr>),
    /// `Result<T, E>` (built-in; RFC-0004)
    Result(Box<TyExpr>, Box<TyExpr>),
    /// A std collection (RFC-0007): `Vec<T>`, `Map<K, V>`, `FixedVec<T, N>`,
    /// `FixedMap<K, V, N>`, `Ring<T, N>`: type arguments and the capacity `N`, if written.
    Std(String, Vec<TyExpr>, Option<u64>),
    /// A std collection whose capacity is a `const` (`FixedVec<T, N>`); replaced by `Std`
    /// before lowering.
    StdN(String, Vec<TyExpr>, String),
    Unit,
    /// `fn(T, …) -> R` or `unsafe fn(T, …) -> R`, optionally with `#[cap(no_heap)]` and
    /// `#[cap(ui_thread)]` written before it: a function pointer type (RFC-0011 4.2). The
    /// capabilities are part of the type.
    Fn {
        params: Vec<TyExpr>,
        ret: Box<TyExpr>,
        unsafe_fn: bool,
        no_heap: bool,
        ui_thread: bool,
    },
}

impl TyExpr {
    /// The types this type is made of (element, pointee, payloads, a function type's
    /// parameters and result), for walks over every type a type mentions.
    pub fn parts(&self) -> Vec<&TyExpr> {
        match self {
            TyExpr::Generic(_, t)
            | TyExpr::Array(t, _)
            | TyExpr::ArrayN(t, _)
            | TyExpr::Slice(t)
            | TyExpr::Ref(_, t)
            | TyExpr::Ptr(_, t) => vec![t],
            TyExpr::Result(a, b) => vec![a, b],
            TyExpr::Std(_, args, _) | TyExpr::StdN(_, args, _) => args.iter().collect(),
            TyExpr::Fn { params, ret, .. } => params.iter().chain([&**ret]).collect(),
            TyExpr::Named(_) | TyExpr::Unit => Vec::new(),
        }
    }

    /// [`TyExpr::parts`], mutably.
    pub fn parts_mut(&mut self) -> Vec<&mut TyExpr> {
        match self {
            TyExpr::Generic(_, t)
            | TyExpr::Array(t, _)
            | TyExpr::ArrayN(t, _)
            | TyExpr::Slice(t)
            | TyExpr::Ref(_, t)
            | TyExpr::Ptr(_, t) => vec![t],
            TyExpr::Result(a, b) => vec![a, b],
            TyExpr::Std(_, args, _) | TyExpr::StdN(_, args, _) => args.iter_mut().collect(),
            TyExpr::Fn { params, ret, .. } => params.iter_mut().chain([&mut **ret]).collect(),
            TyExpr::Named(_) | TyExpr::Unit => Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Let,
    Inout,
    Sink,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub ty: TyExpr,
    pub mode: Mode,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FnDecl {
    pub name: String,
    pub params: Vec<Param>,
    pub ret: TyExpr,
    pub attrs: Attrs,
    pub body: Vec<Stmt>,
    pub line: usize,
    /// `#[tasks(N)] async fn` (RFC-0003 a2): the number of task slots in its pool.
    pub tasks: Option<u64>,
    /// `#[tasks(N)]` with a `const` `N` (RFC-0012 4.1): its name, until it is replaced by its
    /// value (`tasks` is `Some(0)` meanwhile).
    pub tasks_n: Option<String>,
    /// `#[export(jni = "pkg.Class.method")]` (RFC-0011 4.5): the Java native method this
    /// function implements. Frontend-only: the generated glue registers it (`front::jni`).
    pub jni: Option<String>,
    /// `#[jni_on_load]` (RFC-0011 4.8): the program's load work, called by the generated
    /// `JNI_OnLoad` after it registered the natives.
    pub jni_on_load: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Fn(FnDecl),
    Extern {
        name: String,
        params: Vec<Param>,
        ret: TyExpr,
        attrs: Attrs,
        /// `#[must_use]`: a call whose result is never used is `unused_result` (RFC-0005 S4).
        must_use: bool,
        line: usize,
    },
    Global {
        name: String,
        mutable: bool,
        ty: TyExpr,
        init: Expr,
        line: usize,
    },
    /// `const NAME: T = e;` (RFC-0012 4.1): a value computed at compile time.
    Const {
        name: String,
        ty: TyExpr,
        init: Expr,
        line: usize,
    },
    /// `#[drop(f)] resource struct Name { field: T, … }`
    Resource {
        name: String,
        fields: Vec<(String, TyExpr)>,
        drop: Option<String>,
        line: usize,
    },
    /// `class Name { field: T, … }` (candidate C, only inside a `#![memory(rc)]` module)
    Class {
        name: String,
        fields: Vec<(String, TyExpr)>,
        line: usize,
    },
    /// `struct Name { field: T, … }`: plain data (RFC-0004), candidate A only
    Struct {
        name: String,
        fields: Vec<(String, TyExpr)>,
        line: usize,
        /// `#[layout(c)]`: the C layout, for foreign code (RFC-0011 4.1)
        layout_c: bool,
    },
    /// `enum Name { A, B(T, U), … }` (RFC-0004), candidate A only
    Enum {
        name: String,
        variants: Vec<(String, Vec<TyExpr>)>,
        /// Variants marked `#[from]` (RFC-0005 C3): `?` wraps an error into them.
        from: Vec<String>,
        line: usize,
    },
    /// `mod name { #![memory(rc)] items }`. Item names stay global in v0.
    Mod {
        name: String,
        rc: bool,
        items: Vec<Item>,
        line: usize,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Let {
        mutable: bool,
        name: String,
        ty: Option<TyExpr>,
        init: Expr,
        line: usize,
    },
    Assign {
        /// A place: a name or an index expression.
        target: Expr,
        value: Expr,
        line: usize,
    },
    Expr(Expr),
    /// A block's tail or a `P => e,` arm whose value is discarded (an `if`/`match`/block in
    /// statement position, or a unit function's body): its value must be `()` (RFC-0012 4.3).
    Tail(Expr),
    If {
        cond: Expr,
        then: Vec<Stmt>,
        els: Vec<Stmt>,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
    },
    Loop(Vec<Stmt>, usize),
    /// `for var in iter { … }`; with `end`, `iter` is the start of `iter..end` (`..=` when the
    /// bool is true). RFC-0009.
    For {
        var: String,
        iter: Expr,
        end: Option<(Expr, bool)>,
        body: Vec<Stmt>,
        line: usize,
    },
    /// `'label: <loop>`: a `while`, `loop` or `for` that `break 'label` / `continue 'label` name.
    Labeled(String, Box<Stmt>),
    /// `break;` / `break 'label;`
    Break(Option<String>, usize),
    Continue(Option<String>, usize),
    /// `place op= value` (RFC-0009 C2): `op` is the binary operator (`+`, `+%`, `<<`, …).
    OpAssign {
        op: &'static str,
        target: Expr,
        value: Expr,
        line: usize,
    },
    Return(Option<Expr>, usize),
    Critical(Vec<Stmt>, usize),
    /// A nested `{ … }` scope.
    Block(Vec<Stmt>),
    /// `shared var name: T;` workgroup-shared memory in a GPU kernel
    Shared {
        name: String,
        ty: TyExpr,
        line: usize,
    },
    Unsafe(Vec<Stmt>),
    /// `match e { pat => { … } … }`; `if let pat = e { … } else { … }` is a match with a `_` arm.
    Match {
        scrut: Expr,
        arms: Vec<(Pat, Vec<Stmt>)>,
        line: usize,
    },
}

/// A `match` pattern (RFC-0004).
#[derive(Debug, Clone, PartialEq)]
pub enum Pat {
    Wild,
    /// `()`: matches a `()` payload (`Ok(())`)
    Unit,
    Bind(String),
    /// `E::V(p, …)`, or `Some(p)` / `None` / `Ok(p)` / `Err(p)` with no enum name
    Variant(Option<String>, String, Vec<Pat>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Int(i128, Option<String>),
    Bool(bool),
    Var(String),
    Bin(&'static str, Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    Neg(Box<Expr>),
    Call(String, Vec<Expr>),
    /// `recv.name(args)`
    Method(Box<Expr>, String, Vec<Expr>),
    /// `Volatile<u32>::at(args)`
    Static(TyExpr, String, Vec<Expr>),
    Cast(Box<Expr>, TyExpr),
    /// `unsafe { stmts; expr }`
    UnsafeBlock(Vec<Stmt>, Box<Expr>),
    /// `a[i]`
    Index(Box<Expr>, Box<Expr>),
    /// (as f64, as f32, suffix)
    Float(f64, f32, Option<String>),
    /// `b"…"`: an array of bytes (a `let` initializer or a view argument)
    Bytes(Vec<u8>),
    /// `"…"`: a static text literal, `&'static str` (RFC-0006)
    Str(String),
    /// `lo..hi` as a call argument (`s.get(a..b)`, RFC-0006)
    Span(Box<Expr>, Box<Expr>),
    /// `[e; N]`
    ArrayRepeat(Box<Expr>, u64),
    /// `[e; N]` with a `const` `N`; replaced by `ArrayRepeat` before lowering.
    ArrayRepeatN(Box<Expr>, String),
    /// `[e1, …, en]`, `n >= 1` (RFC-0012 4.2)
    ArrayList(Vec<Expr>),
    /// `NAMES[i]` of a `const` table of text (RFC-0012 4.1): made by the const pass, never
    /// parsed. Gives the `&str` at index `i` (bounds-checked) from the table's blob.
    ConstText(String, Box<Expr>),
    /// `a[lo..hi]`, a projection (candidates B/C: only as a call argument)
    Range(Box<Expr>, Box<Expr>, Box<Expr>),
    /// `&place` at a call site: passes an `inout` argument (candidates B/C)
    Inout(Box<Expr>),
    /// `&mut place` (candidate A)
    MutBorrow(Box<Expr>),
    /// `*r` (candidate A)
    Deref(Box<Expr>),
    /// `e.field`
    Field(Box<Expr>, String),
    /// `Name { field: e, … }`
    StructLit(String, Vec<(String, Expr)>),
    /// `E::V(args)`, or `Some(e)` / `None` / `Ok(e)` / `Err(e)` with no enum name
    Variant(Option<String>, String, Vec<Expr>),
    /// `e?` (RFC-0005): the `Ok` payload, or return the (converted) `Err` early
    Try(Box<Expr>),
    /// `await f(args)` (RFC-0003 a2), only inside an `async fn`
    Await(Box<Expr>),
    /// `()`: the unit value, only as a `()` payload (`Ok(())`, RFC-0005)
    Unit,
    /// `{ stmts; tail }` in expression position (RFC-0012 4.3): a block whose last item is an
    /// expression without `;` has that value, otherwise `()`.
    Block(Vec<Stmt>, Option<Box<Expr>>),
    /// `if c { a } else { b }` as an expression; the branches are `Block`s, an `else if` chain
    /// an `If`. `else` is required where a value is needed.
    If(Box<Expr>, Box<Expr>, Option<Box<Expr>>),
    /// `match e { P => e, … }` as an expression (`if let` is a `match` with a `_` arm). An arm
    /// is any expression, a `Block` included.
    Match(Box<Expr>, Vec<(Pat, Expr)>),
    /// `return e` as an `if`/`match` branch value (it never gives a value).
    Return(Option<Box<Expr>>),
    /// `break 'l` as an `if`/`match` branch value.
    Break(Option<String>),
    /// `continue 'l` as an `if`/`match` branch value.
    Continue(Option<String>),
}

#[derive(Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub line: usize,
    /// The expression's source text, sliced from the source by its tokens' byte offsets
    /// (RFC-0013 §4.3 side table); empty for an expression the frontend made.
    pub text: SrcText,
}

impl std::fmt::Debug for Expr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Expr")
            .field("kind", &self.kind)
            .field("line", &self.line)
            .finish()
    }
}

/// Source text of an expression. It never takes part in comparing expressions.
#[derive(Clone, Default)]
pub struct SrcText(pub Option<std::rc::Rc<str>>);

impl PartialEq for SrcText {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl SrcText {
    pub fn get(&self) -> Option<&str> {
        self.0.as_deref()
    }
}

/// Reserved words (spec/syntax-v0.md section 2). `mut` is contextual: only special after `&`.
pub const KEYWORDS: &[&str] = &[
    "fn", "extern", "global", "let", "var", "if", "else", "while", "loop", "break", "continue",
    "return", "unsafe", "critical", "struct", "resource", "as", "inout", "sink", "class", "mod",
    "self", "Self", "shared", "Some", "None", "Ok", "Err", "enum", "match", "for", "async",
    "await", "pub", "use", "const",
];

/// Variants of the built-in `Option` and `Result`, written without an enum name.
pub const BUILTIN_VARIANTS: &[&str] = &["Some", "None", "Ok", "Err"];

/// Compound assignment operators (RFC-0009 C2) and the binary operators they apply.
const COMPOUND: &[&str] = &[
    "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=", "+%=", "-%=", "*%=",
];
const PUNCT_OPS: &[&str] = &[
    "+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>", "+%", "-%", "*%",
];

const GENERIC_TYPES: &[&str] = &["Atomic", "Volatile", "Option", "Box", "Rc", "Arc", "Weak"];

/// The std collections (RFC-0007), the only generic types besides the built-ins above.
pub const STD_TYPES: &[&str] = &["Vec", "Map", "FixedVec", "FixedMap", "Ring", "FixedString"];

struct P {
    toks: Vec<Token>,
    pos: usize,
    /// The source the tokens come from, when known: expressions keep their text.
    src: Option<std::rc::Rc<str>>,
    /// Names declared with `async fn` anywhere in the file: `name::op(…)` is a task operation.
    tasks: std::collections::HashSet<String>,
    /// Whether the item just parsed was written `pub`.
    last_pub: bool,
    /// `#[layout(c)]` was written before the item being parsed (RFC-0011 4.1).
    layout_c: bool,
    /// The package has a JNI export (`front::jni`): `&JString` and the other JNI handle types
    /// are the interim by-value handles of ADR-0031.
    jni: bool,
    /// `#[export(jni = "…")]` was written before the item being parsed.
    jni_target: Option<String>,
    /// `#[jni_on_load]` was written before the item being parsed.
    jni_on_load: bool,
}

type R<T> = Result<T, Diag>;

impl P {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos].tok
    }
    fn peek_at(&self, n: usize) -> &Tok {
        &self.toks[(self.pos + n).min(self.toks.len() - 1)].tok
    }
    fn line(&self) -> usize {
        self.toks[self.pos].line
    }
    fn next(&mut self) -> Tok {
        let t = self.toks[self.pos].tok.clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }
    fn err(&self, msg: impl Into<String>) -> Diag {
        Diag::new("parse", self.line(), msg)
    }
    fn is(&self, p: &str) -> bool {
        matches!(self.peek(), Tok::Punct(x) if *x == p)
    }
    fn is_kw(&self, k: &str) -> bool {
        matches!(self.peek(), Tok::Ident(x) if x == k)
    }
    fn eat(&mut self, p: &str) -> bool {
        if self.is(p) {
            self.next();
            true
        } else {
            false
        }
    }
    fn eat_kw(&mut self, k: &str) -> bool {
        if self.is_kw(k) {
            self.next();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, p: &str) -> R<()> {
        // `>>` closes two generic lists at once; `>=` closes one and leaves `=`.
        if p == ">" && self.is(">>") {
            self.toks[self.pos].tok = Tok::Punct(">");
            return Ok(());
        }
        if p == ">" && self.is(">>=") {
            self.toks[self.pos].tok = Tok::Punct(">=");
            return Ok(());
        }
        if p == ">" && self.is(">=") {
            self.toks[self.pos].tok = Tok::Punct("=");
            return Ok(());
        }
        if self.eat(p) {
            Ok(())
        } else {
            Err(self.err(format!("expected `{p}`, found {:?}", self.peek())))
        }
    }
    fn ident(&mut self) -> R<String> {
        match self.next() {
            Tok::Ident(s) if KEYWORDS.contains(&s.as_str()) => Err(Diag::new(
                "parse",
                self.toks[self.pos.saturating_sub(1)].line,
                format!("`{s}` is a reserved keyword"),
            )),
            Tok::Ident(s) => Ok(s),
            t => Err(Diag::new(
                "parse",
                self.toks[self.pos.saturating_sub(1)].line,
                format!("expected a name, found {t:?}"),
            )),
        }
    }
    fn int(&mut self) -> R<i128> {
        match self.next() {
            Tok::Int(v, None) => Ok(v),
            t => Err(self.err(format!("expected a number, found {t:?}"))),
        }
    }

    fn ty(&mut self) -> R<TyExpr> {
        // A function pointer type (RFC-0011 4.2): `#[cap(…)]`, then `unsafe fn` or `fn`.
        if self.is("#[") || self.is_kw("fn") || self.is_kw("unsafe") {
            let (mut no_heap, mut ui_thread) = (false, false);
            while self.eat("#[") {
                if self.ident()? != "cap" {
                    return Err(self.err(
                        "a function pointer type takes only `#[cap(no_heap)]` and `#[cap(ui_thread)]`",
                    ));
                }
                self.expect("(")?;
                match self.ident()?.as_str() {
                    "no_heap" => no_heap = true,
                    "ui_thread" => ui_thread = true,
                    c => {
                        return Err(self.err(format!(
                            "a function pointer type cannot carry `cap({c})`: only `no_heap` and `ui_thread` are part of it (RFC-0011 4.2)"
                        )));
                    }
                }
                self.expect(")")?;
                self.expect("]")?;
            }
            let unsafe_fn = self.eat_kw("unsafe");
            if !self.eat_kw("fn") {
                return Err(self.err("expected `fn(…) -> T` (a function pointer type)"));
            }
            self.expect("(")?;
            let mut params = Vec::new();
            while !self.eat(")") {
                params.push(self.ty()?);
                if !self.is(")") {
                    self.expect(",")?;
                }
            }
            let ret = Box::new(self.ret()?);
            return Ok(TyExpr::Fn {
                params,
                ret,
                unsafe_fn,
                no_heap,
                ui_thread,
            });
        }
        if self.eat("&") {
            let m = self.eat_kw("mut");
            // ADR-0031: in a package with a JNI export, `&JString` is the interim handle
            // `JString`, a copy of the JNI reference that only lives for the native call.
            if self.jni
                && let Tok::Ident(h) = self.peek().clone()
                && super::jni::is_handle(&h)
                && !matches!(self.peek_at(1), Tok::Punct("::"))
            {
                if m {
                    return Err(self
                        .err(format!(
                            "`&mut {h}`: a JNI handle is only shared, `&{h}` (RFC-0011 4.3)"
                        ))
                        .with("rule", "boundary_type"));
                }
                self.next();
                return Ok(TyExpr::Named(h));
            }
            // ADR-0034: `Env` is the JVM's `JNIEnv`, valid only at the address the JVM gave:
            // it is written `&Env` and nothing else, so no `Env` value exists to copy it into.
            if self.jni
                && matches!(self.peek(), Tok::Ident(e) if e == "Env")
                && !matches!(self.peek_at(1), Tok::Punct("::"))
            {
                if m {
                    return Err(self
                        .err("`&mut Env`: the `JNIEnv` is the JVM's and is only shared, `&Env` (RFC-0011 4.4)")
                        .with("rule", "boundary_type"));
                }
                self.next();
                return Ok(TyExpr::Ref(false, Box::new(TyExpr::Named("Env".into()))));
            }
            return Ok(TyExpr::Ref(m, Box::new(self.ty()?)));
        }
        if self.eat("*") {
            let space = if self.eat_kw("shared") {
                crate::ir::Space::Shared
            } else if self.eat_kw("global") {
                crate::ir::Space::Global
            } else {
                crate::ir::Space::Private
            };
            // `*mut T` (RFC-0011's spelling) is the v0 raw pointer `*T`.
            if space == crate::ir::Space::Private {
                self.eat_kw("mut");
            }
            return Ok(TyExpr::Ptr(space, Box::new(self.ty()?)));
        }
        if self.eat("[") {
            let t = self.ty()?;
            if self.eat("]") {
                return Ok(TyExpr::Slice(Box::new(t)));
            }
            self.expect(";")?;
            if let Tok::Ident(n) = self.peek().clone() {
                self.next();
                self.expect("]")?;
                return Ok(TyExpr::ArrayN(Box::new(t), n));
            }
            let n = self.int()? as u64;
            self.expect("]")?;
            return Ok(TyExpr::Array(Box::new(t), n));
        }
        if self.eat("(") {
            self.expect(")")?;
            return Ok(TyExpr::Unit);
        }
        if self.eat_kw("Result") {
            self.expect("<")?;
            let ok = self.ty()?;
            self.expect(",")?;
            let e = self.ty()?;
            self.expect(">")?;
            return Ok(TyExpr::Result(Box::new(ok), Box::new(e)));
        }
        let name = self.ident()?;
        if self.jni && name == "Env" && !self.is("::") {
            return Err(self
                .err("write `&Env`: the `JNIEnv` is valid only at the address the JVM gave, so no `Env` value, raw pointer or `&mut Env` exists (RFC-0011 4.4, ADR-0034)")
                .with("rule", "boundary_type"));
        }
        if self.jni && super::jni::is_handle(&name) && !self.is("::") {
            return Err(self
                .err(format!(
                    "write `&{name}`: a JNI handle is a reference that lives for the native call (RFC-0011 4.3, 4.4)"
                ))
                .with("rule", "boundary_type"));
        }
        // RFC-0011 4.4: `Global<JString>`, an owned JNI global reference (`front::jni`,
        // ADR-0037): one generated resource per handle type.
        if self.jni && name == "Global" && self.is("<") {
            self.expect("<")?;
            let h = self.ident()?;
            if !super::jni::is_handle(&h) {
                return Err(self
                    .err(format!(
                        "`Global<{h}>`: a global reference holds one of std's JNI classes (`Global<JString>`, `Global<JObject>`, …; RFC-0011 4.12)"
                    ))
                    .with("rule", "binding_mismatch"));
            }
            self.expect(">")?;
            return Ok(TyExpr::Named(super::jni::global_ty(&h)));
        }
        if STD_TYPES.contains(&name.as_str()) {
            self.expect("<")?;
            let (mut args, mut n) = (Vec::new(), None);
            // The capacity of a fixed collection may name a `const` (RFC-0012 4.1): the
            // argument after the element types.
            let types = match name.as_str() {
                "FixedVec" | "Ring" => 1,
                "FixedMap" => 2,
                "FixedString" => 0,
                _ => usize::MAX,
            };
            loop {
                if let Tok::Int(v, None) = self.peek().clone() {
                    self.next();
                    n = Some(v as u64);
                    self.expect(">")?;
                    break;
                }
                if args.len() == types
                    && matches!(self.peek_at(1), Tok::Punct(">"))
                    && let Tok::Ident(c) = self.peek().clone()
                {
                    self.next();
                    self.next();
                    return Ok(TyExpr::StdN(name, args, c));
                }
                args.push(self.ty()?);
                if !self.eat(",") {
                    self.expect(">")?;
                    break;
                }
            }
            return Ok(TyExpr::Std(name, args, n));
        }
        if GENERIC_TYPES.contains(&name.as_str()) {
            self.expect("<")?;
            let inner = self.ty()?;
            self.expect(">")?;
            return Ok(TyExpr::Generic(name, Box::new(inner)));
        }
        // `m::T`, `pkg::a::T` (RFC-0008): the resolver maps the path to the item.
        let mut name = name;
        while self.eat("::") {
            name = format!("{name}::{}", self.ident()?);
        }
        Ok(TyExpr::Named(name))
    }

    /// Parses attributes; returns the destructor named by `#[drop(f)]`, if any, whether
    /// `#[must_use]` was written, and the `#[tasks(N)]` slot count.
    #[allow(clippy::type_complexity)]
    fn attrs(&mut self, a: &mut Attrs) -> R<(Option<String>, bool, Option<u64>, Option<String>)> {
        let (mut drop, mut must_use, mut tasks, mut tasks_n) = (None, false, None, None);
        while self.eat("#[") {
            let name = self.ident()?;
            if name == "jni_on_load" {
                // RFC-0011 4.8: the generated `JNI_OnLoad` calls it (`front::jni`, ADR-0037).
                if !self.jni {
                    return Err(self
                        .err("`#[jni_on_load]` belongs to a library with a JNI native: the generated `JNI_OnLoad` calls it after it registered the natives (RFC-0011 4.8, ADR-0037)")
                        .with("rule", "not_in_v0"));
                }
                if self.jni_on_load {
                    return Err(self.err("`#[jni_on_load]` is written once"));
                }
                self.jni_on_load = true;
                self.expect("]")?;
                continue;
            }
            if name != "entry" && name != "must_use" {
                self.expect("(")?;
            }
            match name.as_str() {
                "entry" => a.entry = true,
                "must_use" => must_use = true,
                "cap" => {
                    match self.ident()?.as_str() {
                        "no_heap" => a.no_heap = true,
                        "gpu" => a.gpu = true,
                        "ui_thread" => a.ui_thread = true,
                        c => return Err(self.err(format!("unknown capability `{c}`"))),
                    }
                    self.expect(")")?;
                }
                "export" => {
                    // `#[export(jni = "pkg.Class.method")]` (RFC-0011 4.5).
                    if matches!(self.peek(), Tok::Ident(k) if k == "jni")
                        && matches!(self.peek_at(1), Tok::Punct("="))
                    {
                        self.next();
                        self.next();
                        let Tok::Str(t) = self.next() else {
                            return Err(self.err(
                                "write the Java method as a string: `#[export(jni = \"pkg.Class.method\")]`",
                            ));
                        };
                        if self.jni_target.is_some() {
                            return Err(self.err(
                                "`#[export(jni = \"…\")]` is written once: a function implements one Java method (RFC-0011 4.5)",
                            ));
                        }
                        self.jni_target = Some(t);
                        self.expect(")")?;
                        self.expect("]")?;
                        continue;
                    }
                    let Tok::Str(sym) = self.next() else {
                        return Err(self.err("write the symbol as a string: `#[export(\"sym\")]`"));
                    };
                    if let Some(first) = &a.export {
                        return Err(self.err(format!(
                            "`#[export(\"{sym}\")]` after `#[export(\"{first}\")]`: a function is exported under one symbol"
                        )));
                    }
                    a.export = Some(sym);
                    self.expect(")")?;
                }
                "bound" => {
                    a.bound = Some(self.int()? as u32);
                    self.expect(")")?;
                }
                "drop" => {
                    drop = Some(self.ident()?);
                    self.expect(")")?;
                }
                "layout" => {
                    let l = self.ident()?;
                    if l != "c" {
                        return Err(self.err(format!(
                            "`#[layout({l})]` is not in v0: `#[layout(c)]` is the one layout (RFC-0011 4.1; packed layouts are RFC-0011 section 9 item 10)"
                        )));
                    }
                    self.layout_c = true;
                    self.expect(")")?;
                }
                "tasks" => {
                    if let Tok::Ident(n) = self.peek().clone() {
                        self.next();
                        tasks = Some(0);
                        tasks_n = Some(n);
                    } else {
                        tasks = Some(self.int()? as u64);
                    }
                    self.expect(")")?;
                }
                "import" => {
                    // `#[import(c = "libandroid.so")]` (RFC-0011 4.5): the C function of
                    // that name in that library, bound when the image is loaded.
                    let key = self.ident()?;
                    if !self.eat("=") {
                        return Err(self.err(format!(
                            "write the library as a string: `#[import({key} = \"lib.so\")]` (RFC-0011 4.5)"
                        )));
                    }
                    let Tok::Str(lib) = self.next() else {
                        return Err(self.err(format!(
                            "write the library as a string: `#[import({key} = \"lib.so\")]` (RFC-0011 4.5)"
                        )));
                    };
                    match key.as_str() {
                        "c" => {}
                        "js" | "js_method" | "js_get" | "js_set" => {
                            return Err(self
                                .err(format!(
                                    "`#[import({key} = …)]` is not in v0 yet: JS imports are bound by the Web lowering's bindings until the frontend has `&Js` and `js_type` handles (RFC-0011 4.5, ADR-0021)"
                                ))
                                .with("rule", "not_in_v0"));
                        }
                        _ => {
                            return Err(self
                                .err(format!(
                                    "`#[import({key} = …)]`: unknown binding `{key}`; a C import is `#[import(c = \"lib.so\")]` (RFC-0011 4.5)"
                                ))
                                .with("rule", "import_form"));
                        }
                    }
                    if !crate::ir::import_lib_ok(&lib) {
                        return Err(self
                            .err(format!(
                                "`#[import(c = \"{}\")]`: the library is a file name the loader searches for (letters, digits, `.`, `_`, `+`, `-`; for example `libandroid.so`), not a path (RFC-0011 4.5)",
                                lib.escape_default()
                            ))
                            .with("rule", "import_form"));
                    }
                    if a.import.is_some() {
                        return Err(self
                            .err("`#[import(…)]` is written once: a function is imported from one library")
                            .with("rule", "import_form"));
                    }
                    // The symbol is the function's name (set where the item is parsed).
                    a.import = Some((lib, String::new()));
                    self.expect(")")?;
                }
                "handler" => {
                    let kind = self.ident()?;
                    if kind == "kernel" {
                        a.kernel = true;
                        self.expect(")")?;
                        self.expect("]")?;
                        continue;
                    }
                    if kind != "interrupt" {
                        return Err(self.err(format!(
                            "handler `{kind}` is not supported by the v0 frontend yet"
                        )));
                    }
                    self.expect("(")?;
                    a.interrupt = Some(self.int()? as u32);
                    self.expect(")")?;
                    self.expect(")")?;
                }
                other => return Err(self.err(format!("unknown attribute `{other}`"))),
            }
            self.expect("]")?;
        }
        Ok((drop, must_use, tasks, tasks_n))
    }

    /// Parses `#![memory(rc)]` / `#![cap(no_heap)]`; returns `(rc, no_heap)`.
    /// `#![panic(..)]` is only accepted at file level (see [`P::file_attrs`]).
    fn inner_attrs(&mut self) -> R<(bool, bool)> {
        if self.is("#![") && matches!(self.peek_at(1), Tok::Ident(a) if a == "panic") {
            return Err(self.err(
                "`#![panic(..)]` belongs at the start of the file that holds `#[entry]` (RFC-0008 9.4)",
            ));
        }
        let (mut rc, mut no_heap) = (false, false);
        while self.eat("#![") {
            let a = self.ident()?;
            self.expect("(")?;
            let v = self.ident()?;
            self.expect(")")?;
            self.expect("]")?;
            match (a.as_str(), v.as_str()) {
                ("memory", "rc") => rc = true,
                ("cap", "no_heap") => no_heap = true,
                _ => return Err(self.err(format!("unknown module attribute `{a}({v})`"))),
            }
        }
        Ok((rc, no_heap))
    }

    fn params(&mut self) -> R<Vec<Param>> {
        self.expect("(")?;
        let mut ps = Vec::new();
        while !self.eat(")") {
            let mode = if self.eat_kw("inout") {
                Mode::Inout
            } else if self.eat_kw("sink") {
                Mode::Sink
            } else {
                Mode::Let
            };
            let name = self.ident()?;
            self.expect(":")?;
            ps.push(Param {
                name,
                ty: self.ty()?,
                mode,
            });
            if !self.is(")") {
                self.expect(",")?;
            }
        }
        Ok(ps)
    }

    fn ret(&mut self) -> R<TyExpr> {
        if self.eat("->") {
            self.ty()
        } else {
            Ok(TyExpr::Unit)
        }
    }

    /// The error for `global NAME: T = e;` without `var` (RFC-0012 4.1): a `const` when `T`
    /// can be one, else a `global var`. The fix is paste-ready only when the item's text can be
    /// rebuilt exactly (no literal that rounds or overflows on the way back).
    fn immutable_global(
        &self,
        name: &str,
        el: &TyExpr,
        ty: (usize, usize),
        init: (usize, usize),
        line: usize,
    ) -> Diag {
        let f32_el = matches!(el, TyExpr::Named(n) if n == "f32");
        let text =
            render(&self.toks[ty.0..ty.1], f32_el).zip(render(&self.toks[init.0..init.1], f32_el));
        let as_const = match el {
            TyExpr::Named(_) => true,
            TyExpr::Ref(false, t) => **t == TyExpr::Named("str".into()),
            _ => false,
        };
        let pubs = if self.last_pub { "pub " } else { "" };
        let (msg, fix) = if as_const {
            (
                format!(
                    "`global {name}` is neither `var` nor `Atomic`: a value that never changes is a `const` (RFC-0012 4.1)"
                ),
                text.map(|(t, i)| format!("write `{pubs}const {name}: {t} = {i};`")),
            )
        } else if matches!(el, TyExpr::Ref(..)) {
            (
                format!("`global {name}`: a reference cannot be stored in a global"),
                None,
            )
        } else if self.last_pub {
            (
                format!(
                    "`pub global {name}` is neither `var` nor `Atomic`, and its type cannot be a `const` (RFC-0012 4.1); a `pub global var` is not allowed either (RFC-0008 9.3)"
                ),
                Some(format!(
                    "make it a private `global var {name}` and offer `pub fn` accessors"
                )),
            )
        } else {
            (
                format!(
                    "`global {name}` is neither `var` nor `Atomic`, and its type cannot be a `const` (RFC-0012 4.1): state is a `global var`"
                ),
                text.map(|(t, i)| format!("write `global var {name}: {t} = {i};`")),
            )
        };
        let d = Diag::new("parse", line, msg).with("rule", "immutable_global");
        match fix {
            Some(f) => d.with("fix", f),
            None => d,
        }
    }

    fn item(&mut self) -> R<Item> {
        let mut attrs = Attrs::default();
        self.layout_c = false;
        self.jni_target = None;
        self.jni_on_load = false;
        let (drop, must_use, tasks, tasks_n) = self.attrs(&mut attrs)?;
        let layout_c = std::mem::take(&mut self.layout_c);
        let jni = self.jni_target.take();
        let jni_on_load = std::mem::take(&mut self.jni_on_load);
        let on_fn = self.is_kw("fn")
            || (self.is_kw("pub") && matches!(self.peek_at(1), Tok::Ident(s) if s == "fn"));
        if jni_on_load && (!on_fn || jni.is_some() || attrs.export.is_some()) {
            return Err(self.err(
                "`#[jni_on_load]` belongs on a plain `fn f(env: &Env) -> Result<(), JniError>` (RFC-0011 4.8)",
            ));
        }
        if jni.is_some()
            && !self.is_kw("fn")
            && !(self.is_kw("pub") && matches!(self.peek_at(1), Tok::Ident(s) if s == "fn"))
        {
            return Err(self.err("`#[export(jni = \"…\")]` belongs on a `pub fn` (RFC-0011 4.5)"));
        }
        if jni.is_some() && attrs.export.is_some() {
            return Err(self.err(
                "a function is either a JNI native (`#[export(jni = \"…\")]`) or a C export (`#[export(\"sym\")]`), not both",
            ));
        }
        if layout_c
            && !self.is_kw("struct")
            && !(self.is_kw("pub") && matches!(self.peek_at(1), Tok::Ident(s) if s == "struct"))
        {
            return Err(self.err("`#[layout(c)]` belongs on a `struct` (RFC-0011 4.1)"));
        }
        self.last_pub = self.eat_kw("pub");
        let line = self.line();
        if self.is_kw("use") {
            return Err(self.err(if self.last_pub {
                "`pub use` re-exports are not in v0 (RFC-0008 5.2)"
            } else {
                "`use` goes at file level, before the items it serves"
            }));
        }
        if attrs.export.is_some() && !self.is_kw("fn") {
            return Err(self.err("`#[export(\"sym\")]` belongs on a `pub fn` (RFC-0008 9.1)"));
        }
        if attrs.import.is_some() && !self.is_kw("extern") {
            return Err(self
                .err("`#[import(c = …)]` belongs on an `extern fn` declaration: `#[import(c = \"lib.so\")] extern fn name(…) -> T;` (RFC-0011 4.5)")
                .with("rule", "import_form"));
        }
        if must_use && !self.is_kw("extern") {
            return Err(self.err("`#[must_use]` belongs on an `extern fn` in v0"));
        }
        if tasks.is_some() && !self.is_kw("async") {
            return Err(self.err("`#[tasks(N)]` belongs on an `async fn`"));
        }
        let is_async = self.eat_kw("async");
        if is_async && !self.is_kw("fn") {
            return Err(self.err("expected `fn` after `async`"));
        }
        if self.eat_kw("mod") {
            if attrs != Attrs::default() || drop.is_some() {
                return Err(
                    self.err("attributes go inside a module: write `mod m { #![cap(no_heap)] … }`")
                );
            }
            let name = self.ident()?;
            self.expect("{")?;
            let (rc, no_heap) = self.inner_attrs()?;
            if rc && no_heap {
                return Err(self.err("a `#![memory(rc)]` module cannot be `#![cap(no_heap)]`"));
            }
            let mut items = Vec::new();
            while !self.eat("}") {
                if matches!(self.peek(), Tok::Eof) {
                    return Err(self.err("unclosed `mod`"));
                }
                items.push(self.item()?);
            }
            if no_heap {
                mark_no_heap(&mut items)?;
            }
            return Ok(Item::Mod {
                name,
                rc,
                items,
                line,
            });
        }
        if self.eat_kw("class") {
            let name = self.ident()?;
            self.expect("{")?;
            let mut fields = Vec::new();
            while !self.eat("}") {
                let f = self.ident()?;
                self.expect(":")?;
                fields.push((f, self.ty()?));
                if !self.is("}") {
                    self.expect(",")?;
                }
            }
            return Ok(Item::Class { name, fields, line });
        }
        if self.eat_kw("resource") {
            if !self.eat_kw("struct") {
                return Err(self.err("expected `struct` after `resource`"));
            }
            let name = self.ident()?;
            self.expect("{")?;
            let mut fields = Vec::new();
            while !self.eat("}") {
                let f = self.ident()?;
                self.expect(":")?;
                fields.push((f, self.ty()?));
                if !self.is("}") {
                    self.expect(",")?;
                }
            }
            return Ok(Item::Resource {
                name,
                fields,
                drop,
                line,
            });
        }
        if drop.is_some() {
            return Err(self.err("`#[drop(f)]` belongs on a `resource struct`"));
        }
        if self.eat_kw("struct") {
            let name = self.ident()?;
            self.expect("{")?;
            let mut fields = Vec::new();
            while !self.eat("}") {
                let f = self.ident()?;
                self.expect(":")?;
                fields.push((f, self.ty()?));
                if !self.is("}") {
                    self.expect(",")?;
                }
            }
            return Ok(Item::Struct {
                name,
                fields,
                line,
                layout_c,
            });
        }
        if self.eat_kw("enum") {
            let name = self.ident()?;
            self.expect("{")?;
            let (mut variants, mut from) = (Vec::new(), Vec::new());
            while !self.eat("}") {
                if self.eat("#[") {
                    if !self.eat_kw("from") {
                        return Err(self.err("the only variant attribute is `#[from]`"));
                    }
                    self.expect("]")?;
                    from.push(match self.peek() {
                        Tok::Ident(v) => v.clone(),
                        _ => String::new(),
                    });
                }
                let v = self.ident()?;
                let mut tys = Vec::new();
                if self.eat("(") {
                    while !self.eat(")") {
                        tys.push(self.ty()?);
                        if !self.is(")") {
                            self.expect(",")?;
                        }
                    }
                }
                variants.push((v, tys));
                if !self.is("}") {
                    self.expect(",")?;
                }
            }
            return Ok(Item::Enum {
                name,
                variants,
                from,
                line,
            });
        }
        if self.eat_kw("extern") {
            if !self.eat_kw("fn") {
                return Err(self.err("expected `fn` after `extern`"));
            }
            let name = self.ident()?;
            let params = self.params()?;
            let ret = self.ret()?;
            self.expect(";")?;
            let mut attrs = attrs;
            if let Some((_, sym)) = &mut attrs.import {
                // RFC-0011 4.5: the symbol is the function name, never mangled.
                sym.clone_from(&name);
            }
            return Ok(Item::Extern {
                name,
                params,
                ret,
                attrs,
                must_use,
                line,
            });
        }
        if self.eat_kw("const") {
            if attrs != Attrs::default() || must_use || tasks.is_some() {
                return Err(self.err("a `const` takes no attributes"));
            }
            let name = self.ident()?;
            self.expect(":")?;
            if self.is_kw("fn") {
                return Err(self.err(format!(
                    "`const {name}` cannot hold a function pointer: no const or global initializer holds a code address (RFC-0012 4.1); build a function table at run time"
                )));
            }
            let ty = self.ty()?;
            self.expect("=")?;
            let init = self.expr(0)?;
            self.expect(";")?;
            return Ok(Item::Const {
                name,
                ty,
                init,
                line,
            });
        }
        if self.eat_kw("global") {
            let mutable = self.eat_kw("var");
            let name = self.ident()?;
            self.expect(":")?;
            let ty_at = self.pos;
            let ty = self.ty()?;
            let ty_end = self.pos;
            self.expect("=")?;
            let init_at = self.pos;
            let init = self.expr(0)?;
            let init_end = self.pos;
            self.expect(";")?;
            // RFC-0012 4.1 (ADR-0012 step 5): a constant is a `const`; a `global` is `var`
            // state or an `Atomic` cell (an array of them included).
            let mut el = &ty;
            while let TyExpr::Array(e, _) | TyExpr::ArrayN(e, _) = el {
                el = e;
            }
            if !mutable && !matches!(el, TyExpr::Generic(g, _) if g == "Atomic") {
                return Err(self.immutable_global(
                    &name,
                    el,
                    (ty_at, ty_end),
                    (init_at, init_end),
                    line,
                ));
            }
            return Ok(Item::Global {
                name,
                mutable,
                ty,
                init,
                line,
            });
        }
        if self.eat_kw("fn") {
            let name = self.ident()?;
            let params = self.params()?;
            let ret = self.ret()?;
            let (mut body, tail) = self.block_val()?;
            if let Some(t) = tail {
                body.push(if ret == TyExpr::Unit {
                    to_stmt(t)
                } else {
                    let l = t.line;
                    Stmt::Return(Some(t), l)
                });
            }
            if is_async && tasks.is_none() {
                return Err(Diag::new(
                    "parse",
                    line,
                    format!("write the size of its task pool: `#[tasks(N)] async fn {name}`"),
                ));
            }
            return Ok(Item::Fn(FnDecl {
                name,
                params,
                ret,
                attrs,
                body,
                line,
                tasks,
                tasks_n,
                jni,
                jni_on_load,
            }));
        }
        Err(self.err(format!(
            "expected `fn`, `extern`, `global` or `const`, found {:?}",
            self.peek()
        )))
    }

    /// A block in statement position: a tail expression becomes the last statement.
    fn block(&mut self) -> R<Vec<Stmt>> {
        let (mut stmts, tail) = self.block_val()?;
        stmts.extend(tail.map(to_stmt));
        Ok(stmts)
    }

    /// `{ items }`: its statements, and the tail expression when the last item is an
    /// expression without `;` (RFC-0012 4.3, Rust's rule).
    fn block_val(&mut self) -> R<(Vec<Stmt>, Option<Expr>)> {
        self.expect("{")?;
        let mut out = Vec::new();
        loop {
            if self.eat("}") {
                return Ok((out, None));
            }
            if matches!(self.peek(), Tok::Eof) {
                return Err(self.err("unclosed `{`"));
            }
            match self.stmt_or_tail()? {
                Ok(s) => out.push(s),
                Err(e) => {
                    self.expect("}")?;
                    return Ok((out, Some(e)));
                }
            }
        }
    }

    /// `{ items }` as an expression.
    fn block_expr(&mut self) -> R<Expr> {
        let line = self.line();
        let (stmts, tail) = self.block_val()?;
        Ok(Expr {
            kind: ExprKind::Block(stmts, tail.map(Box::new)),
            line,
            text: Default::default(),
        })
    }

    fn stmt(&mut self) -> R<Stmt> {
        Ok(self.stmt_or_tail()?.unwrap_or_else(to_stmt))
    }

    /// One statement, or (`Err`) the expression that ends a block without `;`.
    fn stmt_or_tail(&mut self) -> R<Result<Stmt, Expr>> {
        let line = self.line();
        // `if`, `match` and `{ … }` are statements, or the block's value when they come last
        // and a branch has a value.
        if self.is_kw("if") || self.is_kw("match") || self.is("{") {
            let e = if self.eat_kw("if") {
                self.if_expr(line)?
            } else if self.eat_kw("match") {
                self.match_expr(line)?
            } else {
                self.block_expr()?
            };
            if self.is("}") && has_value(&e) {
                return Ok(Err(e));
            }
            self.eat(";");
            return Ok(Ok(to_stmt(e)));
        }
        const KWS: &[&str] = &[
            "let", "var", "while", "loop", "for", "shared", "critical", "break", "continue",
            "return",
        ];
        if KWS.iter().any(|k| self.is_kw(k))
            || matches!(self.peek(), Tok::Label(_))
            || (self.is_kw("unsafe") && matches!(self.peek_at(1), Tok::Punct("{")))
        {
            return self.stmt_kw(line).map(Ok);
        }
        let e = self.expr(0)?;
        if self.eat("=") {
            let value = self.expr(0)?;
            self.expect(";")?;
            return Ok(Ok(Stmt::Assign {
                target: e,
                value,
                line,
            }));
        }
        if let Tok::Punct(p) = *self.peek()
            && let Some(op) = p.strip_suffix('=').filter(|_| COMPOUND.contains(&p))
        {
            self.next();
            let value = self.expr(0)?;
            self.expect(";")?;
            let op = PUNCT_OPS
                .iter()
                .copied()
                .find(|o| *o == op)
                .expect("listed");
            return Ok(Ok(Stmt::OpAssign {
                op,
                target: e,
                value,
                line,
            }));
        }
        if self.is("}") {
            return Ok(Err(e));
        }
        self.expect(";")?;
        Ok(Ok(Stmt::Expr(e)))
    }

    /// A statement that starts with a keyword or a label.
    fn stmt_kw(&mut self, line: usize) -> R<Stmt> {
        if self.is_kw("let") || self.is_kw("var") {
            let mutable = matches!(self.next(), Tok::Ident(k) if k == "var");
            let name = self.ident()?;
            let ty = if self.eat(":") {
                Some(self.ty()?)
            } else {
                None
            };
            self.expect("=")?;
            let init = self.expr(0)?;
            self.expect(";")?;
            return Ok(Stmt::Let {
                mutable,
                name,
                ty,
                init,
                line,
            });
        }
        if self.eat_kw("while") {
            let cond = self.expr(0)?;
            return Ok(Stmt::While {
                cond,
                body: self.block()?,
            });
        }
        if self.eat_kw("loop") {
            return Ok(Stmt::Loop(self.block()?, line));
        }
        if self.eat_kw("for") {
            let var = self.ident()?;
            if !self.eat_kw("in") {
                return Err(self.err("expected `in` after the `for` variable"));
            }
            let iter = self.expr(0)?;
            let end = if self.eat("..") {
                Some((self.expr(0)?, false))
            } else if self.eat("..=") {
                Some((self.expr(0)?, true))
            } else {
                None
            };
            let body = self.block()?;
            return Ok(Stmt::For {
                var,
                iter,
                end,
                body,
                line,
            });
        }
        if let Tok::Label(l) = self.peek().clone() {
            self.next();
            self.expect(":")?;
            if !(self.is_kw("while") || self.is_kw("loop") || self.is_kw("for")) {
                return Err(self.err(format!("label `'{l}` must be followed by a loop")));
            }
            return Ok(Stmt::Labeled(l, Box::new(self.stmt()?)));
        }
        if self.eat_kw("shared") {
            if !self.eat_kw("var") {
                return Err(self.err("expected `var` after `shared`"));
            }
            let name = self.ident()?;
            self.expect(":")?;
            let ty = self.ty()?;
            self.expect(";")?;
            return Ok(Stmt::Shared { name, ty, line });
        }
        if self.eat_kw("critical") {
            return Ok(Stmt::Critical(self.block()?, line));
        }
        if self.is_kw("unsafe") && matches!(self.peek_at(1), Tok::Punct("{")) {
            self.next();
            return Ok(Stmt::Unsafe(self.block()?));
        }
        // `;` may be left out before the `}` that closes the block (Rust).
        if self.eat_kw("break") {
            let l = self.label();
            self.end_stmt()?;
            return Ok(Stmt::Break(l, line));
        }
        if self.eat_kw("continue") {
            let l = self.label();
            self.end_stmt()?;
            return Ok(Stmt::Continue(l, line));
        }
        if self.eat_kw("return") {
            let v = if self.ends_expr() {
                None
            } else {
                Some(self.expr(0)?)
            };
            self.end_stmt()?;
            return Ok(Stmt::Return(v, line));
        }
        Err(self.err("expected a statement"))
    }

    fn end_stmt(&mut self) -> R<()> {
        if self.is("}") {
            return Ok(());
        }
        self.expect(";")
    }

    /// The next token ends an expression (a `return` without a value).
    fn ends_expr(&self) -> bool {
        matches!(self.peek(), Tok::Punct(";" | "," | ")" | "}" | "]"))
    }

    fn label(&mut self) -> Option<String> {
        match self.peek().clone() {
            Tok::Label(l) => {
                self.next();
                Some(l)
            }
            _ => None,
        }
    }

    /// After `if`: `if c { … } else …` or `if let P = e { … } else …` (a `match` with a `_` arm).
    fn if_expr(&mut self, line: usize) -> R<Expr> {
        let pat = if self.eat_kw("let") {
            let p = self.pat()?;
            self.expect("=")?;
            Some(p)
        } else {
            None
        };
        let cond = self.expr(0)?;
        let then = self.block_expr()?;
        let els = if self.eat_kw("else") {
            if self.is_kw("if") {
                let l = self.line();
                self.next();
                Some(self.if_expr(l)?)
            } else {
                Some(self.block_expr()?)
            }
        } else {
            None
        };
        let kind = match pat {
            Some(p) => {
                let els = els.unwrap_or(Expr {
                    kind: ExprKind::Block(Vec::new(), None),
                    line,
                    text: Default::default(),
                });
                ExprKind::Match(Box::new(cond), vec![(p, then), (Pat::Wild, els)])
            }
            None => ExprKind::If(Box::new(cond), Box::new(then), els.map(Box::new)),
        };
        Ok(Expr {
            kind,
            line,
            text: Default::default(),
        })
    }

    /// After `match`: the scrutinee and the arms `P => e,` (a block arm needs no comma).
    fn match_expr(&mut self, line: usize) -> R<Expr> {
        let scrut = self.expr(0)?;
        self.expect("{")?;
        let mut arms = Vec::new();
        while !self.eat("}") {
            let p = self.pat()?;
            self.expect("=>")?;
            if self.is("{") {
                arms.push((p, self.block_expr()?));
                self.eat(",");
            } else {
                arms.push((p, self.expr(0)?));
                if !self.is("}") {
                    self.expect(",")?;
                }
            }
        }
        Ok(Expr {
            kind: ExprKind::Match(Box::new(scrut), arms),
            line,
            text: Default::default(),
        })
    }

    /// `_`, a name, `E::V(p, …)`, `Some(p)`, `None`, `Ok(p)`, `Err(p)`.
    fn pat(&mut self) -> R<Pat> {
        if self.eat_kw("_") {
            return Ok(Pat::Wild);
        }
        if self.is("(") && matches!(self.peek_at(1), Tok::Punct(")")) {
            self.next();
            self.next();
            return Ok(Pat::Unit);
        }
        let (q, v) = match self.peek().clone() {
            Tok::Ident(b) if BUILTIN_VARIANTS.contains(&b.as_str()) => {
                self.next();
                (None, b)
            }
            _ => {
                let name = self.ident()?;
                if !self.eat("::") {
                    return Ok(Pat::Bind(name));
                }
                // `E::V`, or a path to the enum: `m::E::V`, `pkg::m::E::V` (RFC-0008).
                let mut q = name;
                let mut v = self.ident()?;
                while self.eat("::") {
                    q = format!("{q}::{v}");
                    v = self.ident()?;
                }
                (Some(q), v)
            }
        };
        let mut subs = Vec::new();
        if self.eat("(") {
            while !self.eat(")") {
                subs.push(self.pat()?);
                if !self.is(")") {
                    self.expect(",")?;
                }
            }
        }
        Ok(Pat::Variant(q, v, subs))
    }

    fn expr(&mut self, min: u8) -> R<Expr> {
        let first = self.pos;
        let mut e = self.expr_inner(min)?;
        if let Some(src) = &self.src
            && self.pos > first
        {
            let (a, b) = (self.toks[first].start, self.toks[self.pos - 1].end);
            if let Some(t) = src.get(a..b) {
                e.text = SrcText(Some(t.into()));
            }
        }
        Ok(e)
    }

    fn expr_inner(&mut self, min: u8) -> R<Expr> {
        let mut lhs = self.unary()?;
        loop {
            let line = self.line();
            if self.is_kw("as") && 10 >= min {
                self.next();
                let t = self.ty()?;
                lhs = Expr {
                    kind: ExprKind::Cast(Box::new(lhs), t),
                    line,
                    text: Default::default(),
                };
                continue;
            }
            let Tok::Punct(op) = *self.peek() else { break };
            let prec = match op {
                "||" => 1,
                "&&" => 2,
                "==" | "!=" | "<" | "<=" | ">" | ">=" => 3,
                "|" => 4,
                "^" => 5,
                "&" => 6,
                "<<" | ">>" => 7,
                "+" | "-" | "+%" | "-%" => 8,
                "*" | "/" | "%" | "*%" => 9,
                _ => break,
            };
            if prec < min {
                break;
            }
            self.next();
            let rhs = self.expr(prec + 1)?;
            lhs = Expr {
                kind: ExprKind::Bin(op, Box::new(lhs), Box::new(rhs)),
                line,
                text: Default::default(),
            };
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> R<Expr> {
        let line = self.line();
        if self.eat("&") {
            if self.eat_kw("mut") {
                return Ok(Expr {
                    kind: ExprKind::MutBorrow(Box::new(self.unary()?)),
                    line,
                    text: Default::default(),
                });
            }
            return Ok(Expr {
                kind: ExprKind::Inout(Box::new(self.unary()?)),
                line,
                text: Default::default(),
            });
        }
        if self.eat("*") {
            return Ok(Expr {
                kind: ExprKind::Deref(Box::new(self.unary()?)),
                line,
                text: Default::default(),
            });
        }
        if self.eat("!") {
            return Ok(Expr {
                kind: ExprKind::Not(Box::new(self.unary()?)),
                line,
                text: Default::default(),
            });
        }
        if self.eat("-") {
            return Ok(Expr {
                kind: ExprKind::Neg(Box::new(self.unary()?)),
                line,
                text: Default::default(),
            });
        }
        if self.eat_kw("await") {
            return Ok(Expr {
                kind: ExprKind::Await(Box::new(self.unary()?)),
                line,
                text: Default::default(),
            });
        }
        let mut e = self.primary()?;
        loop {
            if self.eat(".") {
                let name = self.ident()?;
                if !self.is("(") {
                    e = Expr {
                        kind: ExprKind::Field(Box::new(e), name),
                        line,
                        text: Default::default(),
                    };
                    continue;
                }
                let args = self.args()?;
                e = Expr {
                    kind: ExprKind::Method(Box::new(e), name, args),
                    line,
                    text: Default::default(),
                };
            } else if self.eat("?") {
                e = Expr {
                    kind: ExprKind::Try(Box::new(e)),
                    line,
                    text: Default::default(),
                };
            } else if self.eat("[") {
                let i = self.expr(0)?;
                if self.eat("..") {
                    let hi = self.expr(0)?;
                    self.expect("]")?;
                    e = Expr {
                        kind: ExprKind::Range(Box::new(e), Box::new(i), Box::new(hi)),
                        line,
                        text: Default::default(),
                    };
                    continue;
                }
                self.expect("]")?;
                e = Expr {
                    kind: ExprKind::Index(Box::new(e), Box::new(i)),
                    line,
                    text: Default::default(),
                };
            } else {
                break;
            }
        }
        Ok(e)
    }

    fn args(&mut self) -> R<Vec<Expr>> {
        self.expect("(")?;
        let mut out = Vec::new();
        while !self.eat(")") {
            let e = self.expr(0)?;
            out.push(if self.eat("..") {
                let line = e.line;
                Expr {
                    kind: ExprKind::Span(Box::new(e), Box::new(self.expr(0)?)),
                    line,
                    text: Default::default(),
                }
            } else {
                e
            });
            if !self.is(")") {
                self.expect(",")?;
            }
        }
        Ok(out)
    }

    fn primary(&mut self) -> R<Expr> {
        let line = self.line();
        match self.peek().clone() {
            Tok::Float(v, vf, s) => {
                self.next();
                Ok(Expr {
                    kind: ExprKind::Float(v, vf, s),
                    line,
                    text: Default::default(),
                })
            }
            Tok::Bytes(bs) => {
                self.next();
                Ok(Expr {
                    kind: ExprKind::Bytes(bs),
                    line,
                    text: Default::default(),
                })
            }
            Tok::Str(t) => {
                self.next();
                Ok(Expr {
                    kind: ExprKind::Str(t),
                    line,
                    text: Default::default(),
                })
            }
            Tok::Int(v, s) => {
                self.next();
                Ok(Expr {
                    kind: ExprKind::Int(v, s),
                    line,
                    text: Default::default(),
                })
            }
            Tok::Punct("[") => {
                self.next();
                if self.is("]") {
                    return Err(self.err(
                        "an array needs at least one element: `[a, b]` or `[x; N]` (RFC-0012 4.2)",
                    ));
                }
                let v = self.expr(0)?;
                if self.eat(";") {
                    let kind = if let Tok::Ident(n) = self.peek().clone() {
                        self.next();
                        ExprKind::ArrayRepeatN(Box::new(v), n)
                    } else {
                        ExprKind::ArrayRepeat(Box::new(v), self.int()? as u64)
                    };
                    self.expect("]")?;
                    return Ok(Expr { kind, line, text: Default::default() });
                }
                // `[a, b, c]` (RFC-0012 4.2); a trailing comma is allowed, as in Rust.
                let mut es = vec![v];
                while self.eat(",") {
                    if self.is("]") {
                        break;
                    }
                    es.push(self.expr(0)?);
                }
                self.expect("]")?;
                Ok(Expr {
                    kind: ExprKind::ArrayList(es),
                    line,
                    text: Default::default(),
                })
            }
            Tok::Punct("(") => {
                self.next();
                // `()`: the unit value, a payload of `Ok(())` (RFC-0005).
                if self.eat(")") {
                    return Ok(Expr {
                        kind: ExprKind::Unit,
                        line,
                        text: Default::default(),
                    });
                }
                let e = self.expr(0)?;
                self.expect(")")?;
                Ok(e)
            }
            Tok::Punct("{") => self.block_expr(),
            Tok::Ident(k) if k == "if" => {
                self.next();
                self.if_expr(line)
            }
            Tok::Ident(k) if k == "match" => {
                self.next();
                self.match_expr(line)
            }
            Tok::Ident(k) if k == "return" => {
                self.next();
                let v = if self.ends_expr() {
                    None
                } else {
                    Some(Box::new(self.expr(0)?))
                };
                Ok(Expr {
                    kind: ExprKind::Return(v),
                    line,
                    text: Default::default(),
                })
            }
            Tok::Ident(k) if k == "break" || k == "continue" => {
                self.next();
                let l = self.label();
                let kind = if k == "break" {
                    ExprKind::Break(l)
                } else {
                    ExprKind::Continue(l)
                };
                Ok(Expr { kind, line, text: Default::default() })
            }
            Tok::Ident(k) if matches!(k.as_str(), "loop" | "while" | "for") => Err(self.err(format!(
                "`{k}` is a statement, not an expression, in v0 (RFC-0012 4.3 makes only `if` and `match` expressions); bind the value with `var` in the loop and read it after"
            ))),
            Tok::Ident(name) => {
                if name == "unsafe" {
                    self.next();
                    self.expect("{")?;
                    let mut stmts = Vec::new();
                    loop {
                        if self.eat("}") {
                            return Err(self.err(
                                "`unsafe { … }` used as a value must end with an expression",
                            ));
                        }
                        let (save, snapshot) = (self.pos, self.toks.clone());
                        let e = self.expr(0);
                        if let Ok(e) = e
                            && self.eat("}")
                        {
                            return Ok(Expr {
                                kind: ExprKind::UnsafeBlock(stmts, Box::new(e)),
                                line,
                                text: Default::default(),
                            });
                        }
                        // Backtrack fully: `expect` may have split `>>`/`>=` in place.
                        self.pos = save;
                        self.toks = snapshot;
                        stmts.push(self.stmt()?);
                    }
                }
                if BUILTIN_VARIANTS.contains(&name.as_str()) {
                    self.next();
                    let args = if self.is("(") {
                        self.args()?
                    } else {
                        Vec::new()
                    };
                    return Ok(Expr {
                        kind: ExprKind::Variant(None, name, args),
                        line,
                        text: Default::default(),
                    });
                }
                if KEYWORDS.contains(&name.as_str()) {
                    return Err(self.err(format!("expected an expression, found keyword `{name}`")));
                }
                self.next();
                match name.as_str() {
                    "true" => {
                        return Ok(Expr {
                            kind: ExprKind::Bool(true),
                            line,
                            text: Default::default(),
                        });
                    }
                    "false" => {
                        return Ok(Expr {
                            kind: ExprKind::Bool(false),
                            line,
                            text: Default::default(),
                        });
                    }
                    _ => {}
                }
                // `gpu::f(…)`, and the task operations `serve::start(…)` of an `async fn`.
                // and `mem::take(…)` / `mem::replace(…)` (RFC-0012 §4.7.1, Rust's names).
                if (name == "gpu" || name == "mem" || self.tasks.contains(&name)) && self.eat("::")
                {
                    let f = self.ident()?;
                    let args = self.args()?;
                    return Ok(Expr {
                        kind: ExprKind::Call(format!("{name}::{f}"), args),
                        line,
                        text: Default::default(),
                    });
                }
                // RFC-0006 library functions: `text::from_utf8(b)` calls `text.from_utf8`; in a
                // package with a JNI native, `jni::read_str(…)` calls std's `jni.read_str`
                // (RFC-0011 4.12, ADR-0037).
                if (matches!(name.as_str(), "text" | "CStr") || (self.jni && name == "jni"))
                    && self.eat("::")
                {
                    let f = self.ident()?;
                    let args = self.args()?;
                    return Ok(Expr {
                        kind: ExprKind::Call(format!("{name}.{f}"), args),
                        line,
                        text: Default::default(),
                    });
                }
                if self.eat("::") {
                    // `E::V`, or a path (RFC-0008): `m::f(…)`, `m::E::V`, `pkg::m::G`. The
                    // qualifier keeps every segment but the last, joined by `::`.
                    let mut name = name;
                    let mut v = self.ident()?;
                    while self.eat("::") {
                        name = format!("{name}::{v}");
                        v = self.ident()?;
                    }
                    let args = if self.is("(") {
                        self.args()?
                    } else {
                        Vec::new()
                    };
                    return Ok(Expr {
                        kind: ExprKind::Variant(Some(name), v, args),
                        line,
                        text: Default::default(),
                    });
                }
                if GENERIC_TYPES.contains(&name.as_str()) && self.is("<") {
                    self.expect("<")?;
                    let inner = self.ty()?;
                    self.expect(">")?;
                    self.expect("::")?;
                    let f = self.ident()?;
                    let args = self.args()?;
                    return Ok(Expr {
                        kind: ExprKind::Static(TyExpr::Generic(name, Box::new(inner)), f, args),
                        line,
                        text: Default::default(),
                    });
                }
                if self.is("(") {
                    let args = self.args()?;
                    return Ok(Expr {
                        kind: ExprKind::Call(name, args),
                        line,
                        text: Default::default(),
                    });
                }
                // `Name { field: e, … }`: only when `{` is followed by `field:` or `}` right away,
                // so `if ready {` is never read as a struct literal.
                let is_lit = self.is("{")
                    && name.starts_with(|c: char| c.is_ascii_uppercase())
                    && (matches!(self.peek_at(1), Tok::Punct("}"))
                        || (matches!(self.peek_at(1), Tok::Ident(_))
                            && matches!(self.peek_at(2), Tok::Punct(":"))));
                if is_lit {
                    self.expect("{")?;
                    let mut fields = Vec::new();
                    while !self.eat("}") {
                        let f = self.ident()?;
                        self.expect(":")?;
                        fields.push((f, self.expr(0)?));
                        if !self.is("}") {
                            self.expect(",")?;
                        }
                    }
                    return Ok(Expr {
                        kind: ExprKind::StructLit(name, fields),
                        line,
                        text: Default::default(),
                    });
                }
                Ok(Expr {
                    kind: ExprKind::Var(name),
                    line,
                    text: Default::default(),
                })
            }
            t => Err(self.err(format!("expected an expression, found {t:?}"))),
        }
    }
}

/// A block-like expression in statement position: the statement form, whose tails are
/// expression statements (`if c { f() } else { g() }` is `if c { f(); } else { g(); }`).
pub fn to_stmt(e: Expr) -> Stmt {
    let line = e.line;
    match e.kind {
        ExprKind::If(c, t, els) => Stmt::If {
            cond: *c,
            then: block_stmts(*t),
            els: els.map(|e| block_stmts(*e)).unwrap_or_default(),
        },
        ExprKind::Match(s, arms) => Stmt::Match {
            scrut: *s,
            arms: arms.into_iter().map(|(p, b)| (p, block_stmts(b))).collect(),
            line,
        },
        ExprKind::Block(..) => Stmt::Block(block_stmts(e)),
        ExprKind::Return(v) => Stmt::Return(v.map(|b| *b), line),
        ExprKind::Break(l) => Stmt::Break(l, line),
        ExprKind::Continue(l) => Stmt::Continue(l, line),
        kind => Stmt::Tail(Expr {
            kind,
            line,
            text: Default::default(),
        }),
    }
}

/// A branch or arm as statements.
fn block_stmts(e: Expr) -> Vec<Stmt> {
    match e.kind {
        ExprKind::Block(mut st, tail) => {
            st.extend(tail.map(|t| to_stmt(*t)));
            st
        }
        _ => vec![to_stmt(e)],
    }
}

/// Whether a block-like expression gives a value: some branch ends in an expression.
fn has_value(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::If(_, t, els) => has_value(t) || els.as_ref().is_some_and(|e| has_value(e)),
        ExprKind::Match(_, arms) => arms.iter().any(|(_, b)| has_value(b)),
        ExprKind::Block(_, tail) => tail.is_some(),
        _ => true,
    }
}

/// `use pkg::a::b;`, `use pkg::a::b as c;` or one name of `use pkg::a::{b, c as d};`
/// (RFC-0008 I1): the absolute path and the name it binds in the importing module.
#[derive(Debug, Clone, PartialEq)]
pub struct Use {
    pub path: Vec<String>,
    pub alias: String,
    pub line: usize,
}

/// One parsed source file (RFC-0008: a file is a module).
#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub items: Vec<Item>,
    /// Whether each item of `items` was written `pub`.
    pub pubs: Vec<bool>,
    pub uses: Vec<Use>,
    /// `#![cap(no_heap)]` at the start of the file.
    pub no_heap: bool,
    /// `#![panic(halt)]` / `#![panic(abort)]` and its line (RFC-0008 9.4).
    pub panic: Option<(String, usize)>,
}

/// Parses a single-file program: `pub` is accepted and changes nothing; `use` needs a package.
pub fn parse(toks: Vec<Token>) -> R<Vec<Item>> {
    parse_src(toks, None)
}

/// [`parse`], with the source the tokens were lexed from: expressions keep their text.
pub fn parse_src(toks: Vec<Token>, src: Option<&str>) -> R<Vec<Item>> {
    let f = parse_file_src(toks, src)?;
    if let Some(u) = f.uses.first() {
        return Err(Diag::new(
            "parse",
            u.line,
            "`use` imports from other files of a package: compile the package directory (RFC-0008)",
        ));
    }
    Ok(f.items)
}

/// Parses one file of a package (RFC-0008): file attributes, `use` lines, then items.
pub fn parse_file(toks: Vec<Token>) -> R<File> {
    parse_file_src(toks, None)
}

/// [`parse_file`], with the source the tokens were lexed from.
pub fn parse_file_src(toks: Vec<Token>, src: Option<&str>) -> R<File> {
    parse_file_jni(toks, src, false)
}

/// [`parse_file_src`] for a file of a package that has a JNI export (`jni`, ADR-0031): a JNI
/// handle type is written `&JString` and parsed as the interim handle `JString`.
pub fn parse_file_jni(toks: Vec<Token>, src: Option<&str>, jni: bool) -> R<File> {
    if jni && src.is_some() {
        super::jni::check_user_tokens(&toks)?;
    }
    let tasks = toks
        .windows(3)
        .filter_map(|w| match (&w[0].tok, &w[1].tok, &w[2].tok) {
            (Tok::Ident(a), Tok::Ident(f), Tok::Ident(n)) if a == "async" && f == "fn" => {
                Some(n.clone())
            }
            _ => None,
        })
        .collect();
    let mut p = P {
        toks,
        pos: 0,
        src: src.map(std::rc::Rc::from),
        tasks,
        last_pub: false,
        layout_c: false,
        jni,
        jni_target: None,
        jni_on_load: false,
    };
    let mut panic = None;
    while p.is("#![") && matches!(p.peek_at(1), Tok::Ident(a) if a == "panic") {
        let line = p.line();
        p.next();
        p.next();
        p.expect("(")?;
        let v = p.ident()?;
        if v != "halt" && v != "abort" {
            return Err(p.err(format!(
                "unknown panic strategy `{v}`: write `halt` or `abort`"
            )));
        }
        p.expect(")")?;
        p.expect("]")?;
        if panic.is_some() {
            return Err(Diag::new("parse", line, "`#![panic(..)]` is written twice"));
        }
        panic = Some((v, line));
    }
    let (rc, no_heap) = p.inner_attrs()?;
    if rc {
        return Err(p.err(
            "file-level `#![memory(rc)]` is not supported by the v0 frontend; use `mod m { #![memory(rc)] … }`",
        ));
    }
    let mut uses = Vec::new();
    while p.eat_kw("use") {
        let line = p.line();
        let mut path = vec![p.ident()?];
        let mut group = None;
        while p.eat("::") {
            if p.eat("{") {
                let mut names = Vec::new();
                while !p.eat("}") {
                    let n = p.ident()?;
                    let alias = if p.eat_kw("as") {
                        p.ident()?
                    } else {
                        n.clone()
                    };
                    names.push((n, alias));
                    if !p.is("}") {
                        p.expect(",")?;
                    }
                }
                if names.is_empty() {
                    return Err(Diag::new("parse", line, "empty `use` group"));
                }
                group = Some(names);
                break;
            }
            path.push(p.ident()?);
        }
        match group {
            Some(names) => {
                for (n, alias) in names {
                    let mut full = path.clone();
                    full.push(n);
                    uses.push(Use {
                        path: full,
                        alias,
                        line,
                    });
                }
            }
            None => {
                let alias = if p.eat_kw("as") {
                    p.ident()?
                } else {
                    path.last().unwrap().clone()
                };
                uses.push(Use { path, alias, line });
            }
        }
        p.expect(";")?;
    }
    let (mut items, mut pubs) = (Vec::new(), Vec::new());
    while !matches!(p.peek(), Tok::Eof) {
        items.push(p.item()?);
        pubs.push(p.last_pub);
    }
    if no_heap {
        mark_no_heap(&mut items)?;
    }
    Ok(File {
        items,
        pubs,
        uses,
        no_heap,
        panic,
    })
}

/// Source text for a run of tokens, for a fix that is pasted back: one space where the
/// source had whitespace or a comment, literals in a form the lexer reads to the same value.
/// An unsuffixed float is written at `f32` width when the item's scalar type is `f32`, so it
/// is rounded once, as the original was. `None` when a literal has no such form (a float
/// literal that overflows to infinity).
fn render(toks: &[Token], f32_el: bool) -> Option<String> {
    let mut s = String::new();
    for (i, t) in toks.iter().enumerate() {
        if i > 0 && toks[i - 1].end < t.start {
            s.push(' ');
        }
        match &t.tok {
            Tok::Ident(n) => s += n,
            Tok::Int(v, suf) => s += &format!("{v}{}", suf.as_deref().unwrap_or("")),
            Tok::Float(d, f, suf) => {
                let narrow = match suf.as_deref() {
                    Some("f32") => true,
                    Some(_) => false,
                    None => f32_el,
                };
                if (narrow && !f.is_finite()) || (!narrow && !d.is_finite()) {
                    return None;
                }
                // The shortest text that reads back to the same value at that width.
                let mut v = if narrow {
                    format!("{f}")
                } else {
                    format!("{d}")
                };
                if !v.contains('.') {
                    v += ".0";
                }
                s += &v;
                s += suf.as_deref().unwrap_or("");
            }
            Tok::Str(x) => {
                s.push('"');
                for c in x.chars() {
                    match c {
                        '"' => s += "\\\"",
                        '\\' => s += "\\\\",
                        '\n' => s += "\\n",
                        '\r' => s += "\\r",
                        '\t' => s += "\\t",
                        c => s.push(c),
                    }
                }
                s.push('"');
            }
            Tok::Bytes(b) => {
                s += "b\"";
                for &c in b {
                    if c.is_ascii_graphic() && c != b'"' && c != b'\\' || c == b' ' {
                        s.push(c as char);
                    } else {
                        s += &format!("\\x{c:02x}");
                    }
                }
                s.push('"');
            }
            Tok::Punct(p) => s += p,
            Tok::Label(l) => s += &format!("'{l}"),
            Tok::Eof => {}
        }
    }
    Some(s)
}

/// `#![cap(no_heap)]`: every fn and extern declaration under it is `no_heap`. The programmer
/// asserts this for the externs too.
fn mark_no_heap(items: &mut [Item]) -> R<()> {
    for i in items {
        match i {
            Item::Fn(FnDecl { attrs, .. }) | Item::Extern { attrs, .. } => attrs.no_heap = true,
            Item::Mod { rc: true, line, .. } => {
                return Err(Diag::new(
                    "parse",
                    *line,
                    "a `#![memory(rc)]` module cannot be inside a `#![cap(no_heap)]` module",
                ));
            }
            Item::Mod { items, .. } => mark_no_heap(items)?,
            // RFC-0007 R2: a `no_heap` module names no heap type, not even in a type it declares.
            Item::Struct { fields, line, .. } | Item::Resource { fields, line, .. } => {
                for (_, t) in fields.iter() {
                    no_heap_ty(t, *line)?;
                }
            }
            Item::Enum { variants, line, .. } => {
                for t in variants.iter().flat_map(|v| &v.1) {
                    no_heap_ty(t, *line)?;
                }
            }
            // RFC-0012 §4.7.1: nor declares a global holding one.
            Item::Global { ty, line, .. } => no_heap_ty(ty, *line)?,
            _ => {}
        }
    }
    Ok(())
}

/// A heap type written in `t` (RFC-0007 4.4: `Vec`, `Map`, `Box`, also as a type argument).
fn heap_named(t: &TyExpr) -> Option<&str> {
    match t {
        TyExpr::Std(n, _, _) if matches!(n.as_str(), "Vec" | "Map") => Some(n),
        TyExpr::Generic(n, _) if n == "Box" => Some(n),
        TyExpr::Named(n) if n == "String" => Some(n),
        TyExpr::StdN(n, _, _) if matches!(n.as_str(), "Vec" | "Map") => Some(n),
        TyExpr::Std(_, args, _) | TyExpr::StdN(_, args, _) => args.iter().find_map(heap_named),
        TyExpr::Generic(_, t)
        | TyExpr::Array(t, _)
        | TyExpr::ArrayN(t, _)
        | TyExpr::Slice(t)
        | TyExpr::Ref(_, t)
        | TyExpr::Ptr(_, t) => heap_named(t),
        TyExpr::Result(a, b) => heap_named(a).or_else(|| heap_named(b)),
        TyExpr::Fn { .. } => t.parts().into_iter().find_map(heap_named),
        TyExpr::Named(_) | TyExpr::Unit => None,
    }
}

fn no_heap_ty(t: &TyExpr, line: usize) -> R<()> {
    match heap_named(t) {
        Some(h) => Err(Diag::new(
            "capability",
            line,
            format!("a `#![cap(no_heap)]` module cannot name the heap type `{h}` (RFC-0007 R2)"),
        )
        .with("cap", "no_heap")
        .with("type", h)
        .with(
            "fix",
            "use a fixed-capacity type (`FixedVec`, `FixedMap`, `FixedString`)",
        )),
        None => Ok(()),
    }
}
