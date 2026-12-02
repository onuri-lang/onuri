//! The JS shim generator (skeleton).
//!
//! CONSTITUTION 2.4 accepts "a thin, compiler-generated JS shim for web DOM
//! access". ADR-0010 decision 10 reads that as: imports and exports between
//! the module and JS, the text conversion DOM calls need, and scheduling on
//! the JS event loop. ADR-0011 decision 6 (proposed, RFC-0011 under rework;
//! tentative here) adds a closed list of safety checks on the same calls:
//! argument checks of exports, result checks of imports, the dead-instance
//! flag and `&[u8]` copies. This generator emits only those, from a
//! [`ShimSpec`] that lists the imports and exports a program uses; every
//! emitted function is recorded with its [`ShimKind`] so a test can check
//! that nothing else got in (W3).
//!
//! What it emits:
//! - **Import glue** per import: arguments converted (`u32` through `>>> 0`,
//!   `u64` through `BigInt.asUintN`, `bool` as `true`/`false`, `&str` decoded,
//!   `&[u8]` copied), one fixed JS operation (call a path from `globalThis`,
//!   call a method, get or set a property), the dead flag checked after the
//!   call returns or throws, and the result checked (exact integer in range,
//!   exact `BigInt`, strict `boolean`, non-`null` handle) or the instance
//!   stopped with a `js_result_*` trap.
//! - **Export glue** per export: arguments checked (`TypeError` or
//!   `RangeError` naming the export and the parameter, before Wasm runs),
//!   the dead flag checked, the call, the result converted. Any exception
//!   that leaves Wasm marks the instance dead; later calls throw
//!   `Error("onuri: instance stopped")`.
//! - **Text conversion**: Onuri to JS with
//!   `TextDecoder("utf-8", { fatal: true, ignoreBOM: true })` (W4: a leading
//!   U+FEFF survives); JS to Onuri by copying UTF-16 code units into a
//!   buffer the module passes (RFC-0011 §4.9, the checked default: Onuri
//!   decodes and decides about lone surrogates), and, only for a program
//!   that chose the lossy read in source, `TextEncoder.encodeInto`, which
//!   replaces lone surrogates with U+FFFD.
//! - **Loading**: the default export instantiates the module. It calls no
//!   export (W2).
//!
//! Not yet: scheduling (listener closures that call an exported trampoline,
//! RFC-0011 §4.6), `Result` through memory and `.code` on thrown errors.
//! Each comes with the lowering that needs it.

use crate::Error;
use crate::types::{FuncType, ValType};
use std::fmt::Write as _;

/// A value at the JS boundary (RFC-0011 §4.6 "Numbers", "Handles").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JsType {
    /// `i32` (and smaller signed types): an integer `Number`.
    I32,
    /// `u32` (and smaller unsigned types): an integer `Number` ≥ 0.
    U32,
    /// `i64`: a `BigInt` (W5).
    I64,
    /// `u64`: a `BigInt` ≥ 0.
    U64,
    F32,
    F64,
    /// `bool`: a `boolean`; `i32` 0 or 1 in Wasm.
    Bool,
    /// `&JsValue`: any JS value except `null`; `externref` in Wasm.
    Handle,
    /// `Option<&JsValue>`: any JS value, `null` is `None`.
    OptHandle,
}

impl JsType {
    fn wasm(self) -> ValType {
        match self {
            JsType::I32 | JsType::U32 | JsType::Bool => ValType::I32,
            JsType::I64 | JsType::U64 => ValType::I64,
            JsType::F32 => ValType::F32,
            JsType::F64 => ValType::F64,
            JsType::Handle | JsType::OptHandle => ValType::EXTERNREF,
        }
    }

    /// The type code of the `$c` checker, or `None` if nothing is checked.
    fn check_code(self) -> Option<u8> {
        Some(match self {
            JsType::I32 => 0,
            JsType::U32 => 1,
            JsType::I64 => 2,
            JsType::U64 => 3,
            JsType::F32 | JsType::F64 => 4,
            JsType::Bool => 5,
            JsType::Handle => 6,
            JsType::OptHandle => return None,
        })
    }
}

/// A parameter of an import, as JS receives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportParam {
    Val(JsType),
    /// `&str`: a pointer and a byte length in Wasm; a JS string, decoded
    /// with the fatal `TextDecoder`.
    Str,
    /// `&[u8]`: a pointer and a length in Wasm; a new `Uint8Array` copy.
    Bytes,
}

/// The fixed JS operations of RFC-0011 §4.5. A path or name is JS
/// identifiers joined by `.`, with an optional `new ` prefix for `Call`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JsOp {
    /// `js = "document.getElementById"`: call that path from `globalThis`.
    Call(String),
    /// `js_method = "setAttribute"`: call a method on the first argument.
    Method(String),
    /// `js_get = "style"`: read a property of the first argument.
    Get(String),
    /// `js_set = "textContent"`: write the second argument to a property of
    /// the first.
    Set(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShimImport {
    /// The import's name in the Wasm module `js`.
    pub wasm_name: String,
    pub op: JsOp,
    pub params: Vec<ImportParam>,
    pub result: Option<JsType>,
}

impl ShimImport {
    /// The Wasm type of the import.
    pub fn wasm_type(&self) -> FuncType {
        let mut ps = Vec::new();
        for p in &self.params {
            match p {
                ImportParam::Val(t) => ps.push(t.wasm()),
                ImportParam::Str | ImportParam::Bytes => ps.extend([ValType::I32, ValType::I32]),
            }
        }
        FuncType::new(
            &ps,
            &self
                .result
                .map(JsType::wasm)
                .into_iter()
                .collect::<Vec<_>>(),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShimExport {
    /// The export's name: the same in the Wasm module and in the shim.
    pub name: String,
    /// Parameter names (for error messages) and types.
    pub params: Vec<(String, JsType)>,
    pub result: Option<JsType>,
}

impl ShimExport {
    pub fn wasm_type(&self) -> FuncType {
        let ps: Vec<ValType> = self.params.iter().map(|(_, t)| t.wasm()).collect();
        FuncType::new(
            &ps,
            &self
                .result
                .map(JsType::wasm)
                .into_iter()
                .collect::<Vec<_>>(),
        )
    }
}

/// Text from JS into Onuri: helpers the module imports when it reads a JS
/// string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextIn {
    /// `js.read_units(v: externref, ptr: i32, cap: i32) -> i32`: copies the
    /// UTF-16 code units of `v` to `ptr` (2-aligned) if there are at most
    /// `cap` of them; returns their count, or -1 if `v` is not a string.
    /// Onuri decodes, strictly or lossily as the source chose (RFC-0011 §4.9).
    /// A longer string is copied not at all and its count tells the caller
    /// `TooLong { len }`. The copy uses a `Uint16Array`, so a misaligned
    /// `ptr` throws (and stops the instance); its byte order is the host's,
    /// which is little-endian like Wasm memory on every JS engine Node.js
    /// ships for.
    Units,
    /// `js.read_utf8_lossy(v: externref, ptr: i32, cap: i32) -> i32`: writes
    /// `v` as UTF-8 with `TextEncoder.encodeInto` (lone surrogates become
    /// U+FFFD) if it fits in `cap` bytes; returns the byte length it needs,
    /// or -1 if `v` is not a string. Only for a lossy read chosen in source.
    Utf8Lossy,
}

impl TextIn {
    pub fn wasm_name(self) -> &'static str {
        match self {
            TextIn::Units => "read_units",
            TextIn::Utf8Lossy => "read_utf8_lossy",
        }
    }

    pub fn wasm_type(self) -> FuncType {
        FuncType::new(
            &[ValType::EXTERNREF, ValType::I32, ValType::I32],
            &[ValType::I32],
        )
    }
}

/// What the shim is generated from: the imports and exports the program
/// uses (unused imports get no glue, RFC-0011 §4.5).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShimSpec {
    pub imports: Vec<ShimImport>,
    pub exports: Vec<ShimExport>,
    pub text_in: Vec<TextIn>,
}

/// The kinds of JS that decision 10 (with ADR-0011 decision 6) allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShimKind {
    /// Import and export glue, with its argument and result checks, the dead
    /// flag and the loader.
    Glue,
    /// Text conversion.
    Text,
    /// Scheduling on the event loop (none yet).
    Scheduling,
}

/// A generated shim: an ES module whose default export loads the Wasm
/// module (`await load(bytesOrModule)`) and whose named exports are the
/// program's exports.
#[derive(Clone, Debug)]
pub struct Shim {
    pub js: String,
    /// Every function the shim defines, with its kind (W3).
    pub functions: Vec<(String, ShimKind)>,
}

/// Names that parse markup or evaluate code: never emitted (W9, W3). A
/// `write`/`writeln` method is rejected whatever the receiver, since the
/// receiver may be `document`; `setTimeout`/`setInterval` evaluate a string
/// argument, and scheduling is generated separately.
const DENIED: &[&str] = &[
    "innerHTML",
    "outerHTML",
    "insertAdjacentHTML",
    "setHTMLUnsafe",
    "parseHTMLUnsafe",
    "createContextualFragment",
    "srcdoc",
    "write",
    "writeln",
    "eval",
    "Function",
    "constructor",
    "__proto__",
    "prototype",
    "setTimeout",
    "setInterval",
    "importScripts",
];

const RESERVED: &[&str] = &[
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "function",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "interface",
    "let",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
    "arguments",
    "eval",
];

fn is_ident(s: &str) -> bool {
    let mut cs = s.chars();
    matches!(cs.next(), Some(c) if c.is_ascii_alphabetic() || c == '_' || c == '$')
        && cs.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

fn check_path(path: &str, allow_new: bool) -> Result<(bool, Vec<&str>), Error> {
    let (is_new, rest) = match path.strip_prefix("new ") {
        Some(r) if allow_new => (true, r),
        Some(_) => {
            return Err(Error::new(format!(
                "js path {path:?}: `new` only in a call path"
            )));
        }
        None => (false, path),
    };
    let segs: Vec<&str> = rest.split('.').collect();
    for s in &segs {
        if !is_ident(s) {
            return Err(Error::new(format!(
                "js path {path:?}: {s:?} is not a JS identifier (js_path)"
            )));
        }
        if DENIED.contains(s) {
            return Err(Error::new(format!(
                "js path {path:?}: {s:?} parses markup or evaluates code (W9, W3)"
            )));
        }
    }
    Ok((is_new, segs))
}

/// A JS string literal.
fn js_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

struct Gen {
    out: String,
    functions: Vec<(String, ShimKind)>,
}

impl Gen {
    fn func(&mut self, name: &str, kind: ShimKind, src: &str) {
        self.functions.push((name.into(), kind));
        self.out.push_str(src);
        self.out.push('\n');
    }
}

/// The checker shared by export arguments and import results. `t` is a
/// [`JsType::check_code`]; `w` names the export and parameter, or the
/// import; `r` is 1 for an import result (a failure stops the instance) and
/// 0 for an export argument (a failure throws before Wasm runs).
const CHECK: &str = "function $c(v,t,w,r){let k=typeof v,o,g=1;\
if(t<2){o=k==\"number\";g=Number.isInteger(v)&&(t?v>=0&&v<=4294967295:v>=-2147483648&&v<=2147483647)}\
else if(t<4){o=k==\"bigint\";g=o&&(t>2?BigInt.asUintN(64,v):BigInt.asIntN(64,v))===v}\
else if(t<5)o=k==\"number\";else if(t<6)o=k==\"boolean\";else o=v!==null;\
if(!o||!g){if(r){$D=1;let e=new Error(\"onuri: \"+(o?\"js_result_range\":\"js_result_type\")+\" in \"+w);e.code=o?\"js_result_range\":\"js_result_type\";throw e}\
throw new(o?RangeError:TypeError)(w+(o?\": out of range\":\": wrong type\"))}\
return t==5?+v:v}";

/// Generates the shim. Fails on a description outside decision 10: a path
/// that is not identifiers, a denied name (W9), an export name that is not a
/// plain JS identifier, a `Method`/`Get`/`Set` without a receiver handle.
pub fn generate(spec: &ShimSpec) -> Result<Shim, Error> {
    let mut g = Gen {
        out: String::from("// Generated by cg-wasm. Do not edit.\n"),
        functions: Vec::new(),
    };
    let uses_str = spec
        .imports
        .iter()
        .any(|i| i.params.contains(&ImportParam::Str));
    let uses_mem = uses_str
        || !spec.text_in.is_empty()
        || spec
            .imports
            .iter()
            .any(|i| i.params.contains(&ImportParam::Bytes));
    let checks = spec
        .exports
        .iter()
        .any(|e| e.params.iter().any(|(_, t)| t.check_code().is_some()))
        || spec
            .imports
            .iter()
            .any(|i| i.result.and_then(JsType::check_code).is_some());

    // Names: internal ones start with `$`, which export names may not have.
    let mut seen = Vec::new();
    for e in &spec.exports {
        if !is_ident(&e.name) || e.name.contains('$') || RESERVED.contains(&e.name.as_str()) {
            return Err(Error::new(format!(
                "export {:?}: not a plain JS identifier, so the shim cannot export it",
                e.name
            )));
        }
        if seen.contains(&&e.name) {
            return Err(Error::new(format!("duplicate export {:?}", e.name)));
        }
        seen.push(&e.name);
    }
    let mut wasm_names: Vec<&str> = spec.text_in.iter().map(|t| t.wasm_name()).collect();
    for i in &spec.imports {
        if wasm_names.contains(&i.wasm_name.as_str()) {
            return Err(Error::new(format!(
                "duplicate import name {:?}",
                i.wasm_name
            )));
        }
        wasm_names.push(&i.wasm_name);
    }

    g.out.push_str(if uses_mem {
        "let $I,$M,$D=0;\n"
    } else {
        "let $I,$D=0;\n"
    });
    if uses_str {
        g.out
            .push_str("const $td=new TextDecoder(\"utf-8\",{fatal:true,ignoreBOM:true});\n");
    }
    if spec.text_in.contains(&TextIn::Utf8Lossy) {
        g.out.push_str("const $te=new TextEncoder();\n");
    }
    g.func(
        "$s",
        ShimKind::Glue,
        "function $s(){return new Error(\"onuri: instance stopped\")}",
    );
    if !spec.exports.is_empty() {
        g.func(
            "$x",
            ShimKind::Glue,
            "function $x(f,a){if($D)throw $s();try{return f(...a)}catch(e){$D=1;throw e}}",
        );
    }
    if checks {
        g.func("$c", ShimKind::Glue, CHECK);
    }

    // Text in.
    let mut import_obj: Vec<(String, String)> = Vec::new();
    for t in &spec.text_in {
        let (name, src) = match t {
            TextIn::Units => (
                "$tu",
                "function $tu(v,p,c){if(typeof v!=\"string\")return -1;let n=v.length;\
if(n<=c>>>0){let a=new Uint16Array($M.buffer,p>>>0,n);for(let i=0;i<n;i++)a[i]=v.charCodeAt(i)}return n}",
            ),
            TextIn::Utf8Lossy => (
                "$t8",
                "function $t8(v,p,c){if(typeof v!=\"string\")return -1;\
let r=$te.encodeInto(v,new Uint8Array($M.buffer,p>>>0,c>>>0));\
return r.read<v.length?$te.encode(v).length:r.written}",
            ),
        };
        g.func(name, ShimKind::Text, src);
        import_obj.push((t.wasm_name().into(), name.into()));
    }
    if uses_str {
        g.func(
            "$ts",
            ShimKind::Text,
            "function $ts(p,n){return $td.decode(new Uint8Array($M.buffer,p>>>0,n>>>0))}",
        );
    }

    // Imports.
    for (k, imp) in spec.imports.iter().enumerate() {
        let fname = format!("$i{k}");
        let mut params = Vec::new();
        let mut args = Vec::new();
        let mut n = 0;
        for p in &imp.params {
            let a = format!("a{n}");
            n += 1;
            params.push(a.clone());
            let arg = match p {
                ImportParam::Val(JsType::U32) => format!("{a}>>>0"),
                ImportParam::Val(JsType::U64) => format!("BigInt.asUintN(64,{a})"),
                ImportParam::Val(JsType::Bool) => format!("{a}!==0"),
                ImportParam::Val(_) => a,
                ImportParam::Str | ImportParam::Bytes => {
                    let b = format!("a{n}");
                    n += 1;
                    params.push(b.clone());
                    if *p == ImportParam::Str {
                        format!("$ts({a},{b})")
                    } else {
                        format!("new Uint8Array($M.buffer,{a}>>>0,{b}>>>0).slice()")
                    }
                }
            };
            args.push(arg);
        }
        let needs_recv = |what: &str| -> Result<String, Error> {
            match imp.params.first() {
                Some(ImportParam::Val(JsType::Handle | JsType::OptHandle)) => Ok(args[0].clone()),
                _ => Err(Error::new(format!(
                    "import {:?}: {what} needs a handle as its first parameter",
                    imp.wasm_name
                ))),
            }
        };
        let call = match &imp.op {
            JsOp::Call(path) => {
                let (is_new, segs) = check_path(path, true)?;
                format!(
                    "{}globalThis.{}({})",
                    if is_new { "new " } else { "" },
                    segs.join("."),
                    args.join(",")
                )
            }
            JsOp::Method(m) => {
                check_path(m, false)?;
                if m.contains('.') {
                    return Err(Error::new(format!(
                        "method name {m:?} must be one identifier"
                    )));
                }
                format!("{}.{m}({})", needs_recv("js_method")?, args[1..].join(","))
            }
            JsOp::Get(p) => {
                check_path(p, false)?;
                if imp.params.len() != 1 || p.contains('.') {
                    return Err(Error::new(format!(
                        "import {:?}: js_get takes the receiver only, and one property name",
                        imp.wasm_name
                    )));
                }
                format!("{}.{p}", needs_recv("js_get")?)
            }
            JsOp::Set(p) => {
                check_path(p, false)?;
                if imp.params.len() != 2 || imp.result.is_some() || p.contains('.') {
                    return Err(Error::new(format!(
                        "import {:?}: js_set takes the receiver and one value, returns nothing, and names one property",
                        imp.wasm_name
                    )));
                }
                format!("{}.{p}={}", needs_recv("js_set")?, args[1])
            }
        };
        let ret = match imp.result {
            None => String::new(),
            Some(t) => match t.check_code() {
                Some(c) => format!(
                    "return $c(r,{c},{},1)",
                    js_str(&format!("import {}", imp.wasm_name))
                ),
                None => "return r".into(),
            },
        };
        let assign = if imp.result.is_some() { "r=" } else { "" };
        let decl = if imp.result.is_some() { "let r;" } else { "" };
        g.func(
            &fname,
            ShimKind::Glue,
            &format!(
                "function {fname}({}){{{decl}try{{{assign}{call}}}catch(e){{$D=1;throw e}}if($D)throw $s();{ret}}}",
                params.join(",")
            ),
        );
        import_obj.push((imp.wasm_name.clone(), fname));
    }

    // Loader: instantiates, calls no export (W2).
    let imports: Vec<String> = import_obj
        .iter()
        .map(|(k, v)| format!("{}:{v}", js_str(k)))
        .collect();
    let import_arg = if imports.is_empty() {
        "{}".to_string()
    } else {
        format!("{{js:{{{}}}}}", imports.join(","))
    };
    g.func(
        "$load",
        ShimKind::Glue,
        &format!(
            "export default async function $load(s){{let r=await WebAssembly.instantiate(s,{import_arg});$I=(r.instance||r).exports;$D=0;{}}}",
            if uses_mem { "$M=$I.memory" } else { "" }
        ),
    );

    // Exports.
    for e in &spec.exports {
        let ps: Vec<String> = (0..e.params.len()).map(|i| format!("a{i}")).collect();
        let args: Vec<String> = e
            .params
            .iter()
            .enumerate()
            .map(|(i, (pn, t))| match t.check_code() {
                Some(c) => format!("$c(a{i},{c},{},0)", js_str(&format!("{}: {pn}", e.name))),
                None => format!("a{i}"),
            })
            .collect();
        let call = format!("$x($I.{},[{}])", e.name, args.join(","));
        let body = match e.result {
            None => call,
            Some(JsType::U32) => format!("return {call}>>>0"),
            Some(JsType::U64) => format!("return BigInt.asUintN(64,{call})"),
            Some(JsType::Bool) => format!("return {call}!==0"),
            Some(_) => format!("return {call}"),
        };
        g.func(
            &e.name,
            ShimKind::Glue,
            &format!("export function {}({}){{{body}}}", e.name, ps.join(",")),
        );
    }

    Ok(Shim {
        js: g.out,
        functions: g.functions,
    })
}
