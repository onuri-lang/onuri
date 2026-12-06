//! v0 frontend: temporary surface syntax → IR v0 (spec/syntax-v0.md).
//! The ownership rules differ per RFC-0001 candidate (spec/syntax-v0.md section 6).

pub mod borrowck;
pub mod consts;
pub mod jni;
pub mod lex;
pub mod loans;
pub mod lower;
pub mod modules;
pub mod parse;
pub(crate) mod temps;

use crate::{Diag, ir::Module};

/// Which RFC-0001 candidate's ownership rules to apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Candidate {
    /// References with lifetimes (`&T`, `&mut T`).
    A,
    /// Parameter modes (`let`, `inout`, `sink`) and views; no reference types.
    B,
    /// Candidate B plus reference-counted `class` types inside `#![memory(rc)]` modules.
    C,
}

/// Lex, parse and lower one source file under candidate B (the default for candidate-neutral code).
pub fn compile(src: &str) -> Result<Module, Diag> {
    compile_with(src, Candidate::B)
}

/// Lex, parse and lower one source file under the given candidate's rules.
pub fn compile_with(src: &str, cand: Candidate) -> Result<Module, Diag> {
    let toks = lex::lex(src)?;
    // An `#[export("sym")]` function is renamed, with every call to it: resolve the file as
    // a one-module package (RFC-0008 9.1).
    if toks.windows(2).any(|w| {
        matches!((&w[0].tok, &w[1].tok), (lex::Tok::Ident(e), lex::Tok::Punct("(")) if e == "export")
    }) {
        let files = [("main.onu".to_string(), src.to_string())];
        return modules::compile_package(&files, cand)
            .map(|p| p.module)
            .map_err(|mut d| {
                d.extra.retain(|(k, _)| *k != "file");
                d
            });
    }
    let uses_text = uses_text(&toks, cand);
    let mut items = parse::parse_src(toks, Some(src))?;
    if uses_text {
        check_reserved(&items)?;
        items.extend(text_library());
    }
    lower::lower(&items, cand)
}

/// The reference parameters of each function of a single-file candidate-A program, read by
/// the parser, for the interpreter's debug checks (`Machine::enable_debug_checks`): `&T` and
/// `&mut T` parameters, with the length parameter of a view (`&[T]`, `&str`, `&CStr`). The
/// IR names follow the lowering: `@f`, `%arg.s` and `%arg.s.len`. Also the destructors the
/// resources name (`#[drop(f)]`), for the loan tracker's poisoning (RFC-0013 §11.4).
pub fn ref_params(src: &str) -> Result<crate::interp::DebugChecks, Diag> {
    use parse::{Item, TyExpr};
    let mut protect = std::collections::HashMap::new();
    let mut destructors = std::collections::HashSet::new();
    for it in parse::parse(lex::lex(src)?)? {
        if let Item::Resource { drop: Some(d), .. } = &it {
            destructors.insert(format!("@{d}"));
        }
        let Item::Fn(f) = it else { continue };
        let ps: Vec<crate::interp::Protect> = f
            .params
            .iter()
            .filter_map(|p| match &p.ty {
                TyExpr::Ref(m, t) => {
                    let view = matches!(&**t, TyExpr::Slice(_))
                        || matches!(&**t, TyExpr::Named(n) if n == "str" || n == "CStr");
                    Some(crate::interp::Protect {
                        ptr: format!("%arg.{}", p.name),
                        len: view.then(|| format!("%arg.{}.len", p.name)),
                        unique: *m,
                    })
                }
                _ => None,
            })
            .collect();
        if !ps.is_empty() {
            protect.insert(format!("@{}", f.name), ps);
        }
    }
    Ok(crate::interp::DebugChecks {
        protect,
        destructors,
    })
}

/// [`compile_with`] for a C library (RFC-0014 §3.2): a program a C host enters through its
/// exports (`cg_a64::lower::lower_so`). Every extern call and every `Volatile` access must be
/// inside `unsafe`, because the host owns the handles and the C memory and may free them. The
/// module is marked `c_library`.
pub fn compile_library(src: &str, cand: Candidate) -> Result<Module, Diag> {
    lower::with_c_library(|| compile_with(src, cand))
}

/// Whether the IR function `name` is std code the frontend adds to a program, not lowered
/// from the program's own source: the text library (`@text.*`, RFC-0006) and the functions of
/// a std collection or built-in generic instance (`@Vec<u32>.push`, `@drop.Option<T>`, ...;
/// every such name holds `<`, which no source identifier does). A user type's drop glue
/// (`@drop.Surface`) is the program's own destructor and is not std.
pub fn is_std_helper(name: &str) -> bool {
    name.starts_with("@text.") || name.contains('<')
}

/// Whether a file uses text (RFC-0006), so the text library is linked in. The symbol of an
/// `#[export("sym")]`, and the Java method of an `#[export(jni = "…")]`, are not text.
fn uses_text(toks: &[lex::Token], cand: Candidate) -> bool {
    // `std::jni` (RFC-0011 4.9) is built on the text library.
    cand == Candidate::A && jni::uses_jni(toks)
        || cand == Candidate::A
            && toks.iter().enumerate().any(|(i, t)| match &t.tok {
                lex::Tok::Str(_) => {
                    !(i >= 2
                    && matches!(&toks[i - 1].tok, lex::Tok::Punct("("))
                    && matches!(&toks[i - 2].tok, lex::Tok::Ident(e) if e == "export"))
                    // `#[export(jni = "pkg.Class.method")]` names a Java method, not text.
                    && !(i >= 4
                        && matches!(&toks[i - 1].tok, lex::Tok::Punct("="))
                        && matches!(&toks[i - 2].tok, lex::Tok::Ident(j) if j == "jni")
                        && matches!(&toks[i - 3].tok, lex::Tok::Punct("("))
                        && matches!(&toks[i - 4].tok, lex::Tok::Ident(e) if e == "export"))
                }
                lex::Tok::Ident(n) => TEXT_NAMES.contains(&n.as_str()),
                _ => false,
            })
}

/// Names that mean a program uses text (RFC-0006), so the text library is linked in.
const TEXT_NAMES: &[&str] = &[
    "str",
    "text",
    "CStr",
    "Utf8Error",
    "TranscodeError",
    "TranscodeErrorKind",
    "CStrError",
];

/// Names the text library defines; a program that uses text cannot define them itself.
const TEXT_RESERVED: &[&str] = &[
    "text",
    "Utf8Error",
    "TranscodeError",
    "TranscodeErrorKind",
    "CStrError",
];

fn check_reserved(items: &[parse::Item]) -> Result<(), Diag> {
    use parse::Item;
    for it in items {
        let (name, line) = match it {
            Item::Fn(f) => (&f.name, f.line),
            Item::Mod { items, .. } => {
                check_reserved(items)?;
                continue;
            }
            Item::Extern { name, line, .. }
            | Item::Global { name, line, .. }
            | Item::Const { name, line, .. }
            | Item::Resource { name, line, .. }
            | Item::Class { name, line, .. }
            | Item::Struct { name, line, .. }
            | Item::Enum { name, line, .. } => (name, *line),
        };
        if TEXT_RESERVED.contains(&name.as_str()) {
            return Err(Diag::new(
                "type",
                line,
                format!("`{name}` is reserved by the text library (RFC-0006); choose another name"),
            ));
        }
    }
    Ok(())
}

/// The RFC-0006 text library (`text.onu`, v0 source), with each function renamed `text.f`.
fn text_library() -> Vec<parse::Item> {
    let mut items = parse::parse(lex::lex(include_str!("text.onu")).expect("text.onu lexes"))
        .expect("text.onu parses");
    for it in &mut items {
        if let parse::Item::Fn(f) = it {
            f.name = format!("text.{}", f.name);
        }
    }
    items
}
