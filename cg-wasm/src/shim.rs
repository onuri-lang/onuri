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
//! **W9: an allowlist.** The JS a program can reach is a fixed allowlist of
//! DOM members that cannot run code ([`allow`]): calls such as
//! `document.createElement` (with the tag checked at run time against
//! [`allow::TAGS`]), methods such as `appendChild` and `classList.add`, and
//! the properties `textContent`, `value`, `checked`, … Anything else is
//! rejected when the shim is generated, so `setAttribute`, `innerHTML`,
//! `outerHTML`, `insertAdjacentHTML`, `src`, `href`, `on*` handlers,
//! `location`, `eval`, `Function`, `Reflect`, `open`, `Worker` and `import()`
//! are not reachable. An element handle from a `document` call must be an
//! XHTML element whose tag is in [`allow::TAGS`] (or `body`); anything else
//! (`script`, whose text runs if changed while connected; `style`; `xmp`;
//! `iframe`; SVG; MathML; …) stops the instance (`js_denied_element`). The
//! `document` calls have fixed signatures, `console` calls never take a
//! format string from the program, and `new Uint8Array(n)` is capped. A
//! name denylist is not a security boundary; the allowlist is, and only an
//! RFC extends it.
//!
//! **Threat model.** The program (its text and its data) is untrusted; the
//! page's own scripts are trusted. Handles that page code passes into an
//! export, and page code that replaces globals (`document`, `console`,
//! `Uint8Array`, …) before the shim module is evaluated, are outside the
//! threat model: such code can already run anything. The shim captures the
//! built-ins it uses when it is evaluated, so later replacements do not
//! change its checks, and it never hands the `Memory`, the `Instance`, a
//! table or a raw Wasm export to any object JS can reach (RFC-0011 §4.6,
//! B5-1): every prototype method or accessor it needs (the `buffer` getter
//! of `WebAssembly.Memory.prototype`, `TextDecoder.prototype.decode`,
//! `TextEncoder.prototype.encodeInto`, `String.prototype.charCodeAt`,
//! `%TypedArray%.prototype.set`, the `exports` getter of
//! `WebAssembly.Instance.prototype`, the `Element.prototype` getters `$el`
//! reads, …) is captured at load and called only through
//! `Function.prototype.call` or `Reflect.apply` captured with it, no
//! species-sensitive method (`slice`, `subarray`, `map`, `from`) is used,
//! and no `then` or `constructor` lookup on a promise reaches a getter that
//! could see the instance (see `$load`). `load` runs once per shim module.
//!
//! **A limit in V8 that the shim only narrows.** V8's stack-trace API
//! (`Error.prepareStackTrace`, `CallSite.prototype.getThis`) returns the
//! `WebAssembly.Instance` for a Wasm frame. The shim makes
//! `Error.prepareStackTrace` of its realm's intrinsic `%Error%` an accessor
//! that hides Wasm frames' `this` and function (`STACK`). That closes the
//! route for trap errors and for `Error.captureStackTrace` in code an
//! import runs. It keeps the save/restore and frame-cloning patterns of
//! common libraries working.
//!
//! It cannot close the route in two cases:
//! - code holding another realm's `Error` (a same-origin iframe's, which
//!   formats stacks captured with it, Wasm frames included);
//! - in Node.js, code that later replaces the global `Error` binding with
//!   one that has its own `prepareStackTrace`.
//!
//! On such a page the instance is reachable by page code; the program
//! still cannot run code.
//! Event listeners are a scheduling import ([`JsOp::Listen`]), not a
//! generic `addEventListener` method.
//!
//! What it emits:
//! - **Import glue** per import: arguments converted (`u32` through `>>> 0`,
//!   `u64` through `BigInt.asUintN`, `bool` as `true`/`false`, `&str` decoded,
//!   `&[u8]` copied), one allowlisted JS operation (call a path from
//!   `globalThis`, call a method, get or set a property), the dead flag
//!   checked after the call returns or throws, and the result checked
//!   (exact integer in range, exact `BigInt`, strict `boolean`, a handle
//!   neither `null` nor `undefined`, an element of an allowlisted tag) or the instance stopped with a
//!   `js_*` trap.
//! - **Export glue** per export: the dead flag checked, then the argument
//!   count and each argument (`TypeError` or `RangeError` naming the export
//!   and the parameter, before Wasm runs), the call, the result converted.
//!   Any exception that leaves Wasm marks the instance dead; later calls
//!   throw `Error("onuri: instance stopped")`.
//! - **Built-ins** the glue uses (`globalThis`, `Error`, `TypeError`,
//!   `BigInt.asIntN`, `WebAssembly`, `Uint8Array`, `Reflect.apply`, and the
//!   prototype methods and accessors above) are captured once at load in
//!   `$`-prefixed constants; export names may not be JS globals.
//! - **Text conversion**: Onuri to JS with
//!   `TextDecoder("utf-8", { fatal: true, ignoreBOM: true })` (W4: a leading
//!   U+FEFF survives); JS to Onuri by copying UTF-16 code units into a
//!   buffer the module passes (RFC-0011 §4.9, the checked default: Onuri
//!   decodes and decides about lone surrogates), and, only for a program
//!   that chose the lossy read in source, `TextEncoder.encodeInto`, which
//!   replaces lone surrogates with U+FFFD.
//! - **Loading**: the default export, once per shim module, compiles the
//!   module (or takes a `WebAssembly.Module`) and instantiates it with the
//!   `Instance` constructor, falling back to `instantiate` behind a fixed
//!   `Instance.prototype.then` where that is refused. It calls no export
//!   (W2).
//!
//! - **Scheduling**: a listener import ([`JsOp::Listen`]) makes a closure
//!   that calls one export through its glue (`$x`: dead flag first) with
//!   arguments the program fixed when it listened, and adds it to the
//!   target with `addEventListener`; the event type is checked against
//!   [`allow::EVENTS`] at run time. The shim keeps no registry.
//!
//! Not yet: removing a listener (the `Listener` resource of RFC-0011 §4.6
//! comes with the typed handles of the frontend), `Result` through memory
//! and `.code` on thrown errors. Each comes with the lowering that needs it.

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
    /// `&JsValue`: any JS value except `null` and `undefined`; `externref`
    /// in Wasm.
    Handle,
    /// `Option<&JsValue>`: any JS value; `null` and `undefined` are `None`
    /// (an import result or export argument `undefined` becomes `null`).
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
    /// A listener (scheduling, RFC-0011 §4.6): the parameters are the target
    /// handle, the event type (`&str`, checked at run time against
    /// [`allow::EVENTS`]) and the arguments the listener passes to the named
    /// export. The shim makes a closure that calls that export's glue (dead
    /// flag and argument checks first) with those arguments and adds it with
    /// `addEventListener`. The event object never reaches the program.
    Listen(String),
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
    /// Scheduling on the event loop: listener closures that call an export
    /// ([`JsOp::Listen`]).
    Scheduling,
    /// Guards of the instance against the page's JS (RFC-0011 §4.6, B5-1)
    /// that go beyond the glue: the V8 stack-trace guard, which redefines
    /// the intrinsic `Error.prepareStackTrace` for the page, and the loader's
    /// fixed `WebAssembly.Instance.prototype.then`. Beyond the lists of
    /// ADR-0010 decision 10 and ADR-0011 decision 6; within the shim's scope
    /// as confirmed by Lumina on 2026-12-03 (ADR-0017; ADR-0010 amendment
    /// note of 2026-12-03).
    Guard,
}

/// A generated shim: an ES module whose default export loads the Wasm
/// module (`await load(bytesOrModule)`) and whose named exports are the
/// program's exports.
#[derive(Clone, Debug)]
pub struct Shim {
    pub js: String,
    /// Every function the shim defines, with its kind (W3).
    pub functions: Vec<(String, ShimKind)>,
    /// Bytes of `js` that are the stack guard ([`STACK_GUARD_MAX`]): the
    /// same block in every shim, counted apart from the W8 budget.
    pub stack_guard: usize,
}

/// The cap on the stack guard, the one program-independent block of the
/// shim. W8 (L1's shim at most 4 KiB) counts the rest. ADR-0010 amendment
/// note of the review of #120 (security over size, ADR-0007 principle 2).
pub const STACK_GUARD_MAX: usize = 1280;

/// The JS operations a stage-2 program may reach (W9 as decided in the
/// review of #98). This is an **allowlist**, not a denylist: a name list of
/// dangerous members is not a security boundary, because the platform has
/// too many routes to code (`setAttribute("onclick")`, `src`/`href` with
/// `javascript:`, `location`, `Reflect`, `open`, `Worker`, `import()`, a
/// `<script>` element whose text changes while it is connected). Every
/// member here reads or writes text or structure and cannot run code.
/// Extending it needs an RFC.
pub mod allow {
    use super::{ImportParam, JsType};

    /// `js = "…"`: paths called from `globalThis`. Each `document` call
    /// and the constructor have a fixed signature ([`SIGNATURES`]); the
    /// `console` calls take any arguments and return nothing, and their
    /// first argument is never a format string (the glue passes `"%s"`
    /// first, so `%c` cannot load CSS).
    pub const CALLS: &[&str] = &[
        "document.createElement",
        "document.createTextNode",
        "document.getElementById",
        "document.querySelector",
        "document.hasFocus",
        "console.log",
        "console.warn",
        "console.error",
        "new Uint8Array",
    ];
    /// The fixed signatures of the calls above, as (path, params, result).
    pub const SIGNATURES: &[(&str, &[ImportParam], Option<JsType>)] = &[
        (
            "document.createElement",
            &[ImportParam::Str],
            Some(JsType::Handle),
        ),
        (
            "document.createTextNode",
            &[ImportParam::Str],
            Some(JsType::Handle),
        ),
        (
            "document.getElementById",
            &[ImportParam::Str],
            Some(JsType::OptHandle),
        ),
        (
            "document.querySelector",
            &[ImportParam::Str],
            Some(JsType::OptHandle),
        ),
        ("document.hasFocus", &[], Some(JsType::Bool)),
        (
            "new Uint8Array",
            &[ImportParam::Val(JsType::U32)],
            Some(JsType::Handle),
        ),
    ];
    /// The largest `new Uint8Array(n)` the glue makes; a larger `n` stops
    /// the instance (`js_denied_size`). 1 MiB: a UI-thread allocation the
    /// program asks for by number should stay small (W2, W8).
    pub const NEW_UINT8ARRAY_MAX: u32 = 1 << 20;
    /// Besides [`TAGS`], what a handle from `document.getElementById` or
    /// `querySelector` may be. Every element handle from a `document` call
    /// is checked at run time: an element in the XHTML namespace whose local
    /// name is in [`TAGS`] or here. Anything else (a `style`, `xmp`,
    /// `iframe`, `noscript`, `object`, `link`, `script`, an SVG or MathML
    /// element, a non-element) stops the instance (`js_denied_element`).
    pub const LOOKUP_EXTRA: &[&str] = &["body"];
    /// `js_method = "…"`, called on the first argument.
    pub const METHODS: &[&str] = &[
        "appendChild",
        "removeChild",
        "replaceChild",
        "insertBefore",
        "remove",
        "replaceWith",
        "focus",
        "blur",
        "classList.add",
        "classList.remove",
    ];
    /// Event types a listener ([`super::JsOp::Listen`]) may take, checked at
    /// run time (the type is program text). The listener is a closure the
    /// shim makes; it calls an export, never program text.
    pub const EVENTS: &[&str] = &["click", "input"];
    /// `js_get = "…"`.
    pub const GETS: &[&str] = &[
        "textContent",
        "value",
        "checked",
        "disabled",
        "selectionStart",
        "selectionEnd",
        "isConnected",
    ];
    /// `js_set = "…"`.
    pub const SETS: &[&str] = &["textContent", "value", "checked", "disabled", "hidden"];
    /// Tags `document.createElement` may create, checked at run time (the
    /// tag is program text). No `script`, `style`, `iframe`, `object`,
    /// `embed`, `link`, `meta`, `base`, `svg`, `math`, `template`, `a`,
    /// `img`, `form`.
    pub const TAGS: &[&str] = &[
        "div",
        "span",
        "p",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "ul",
        "ol",
        "li",
        "button",
        "label",
        "textarea",
        "input",
        "select",
        "option",
        "section",
        "article",
        "header",
        "footer",
        "nav",
        "main",
        "aside",
        "strong",
        "em",
        "b",
        "i",
        "code",
        "pre",
        "br",
        "hr",
        "table",
        "thead",
        "tbody",
        "tr",
        "td",
        "th",
        "caption",
        "small",
        "blockquote",
    ];
}

/// JS global names an export may not take: a module-level `export function`
/// of that name would shadow the global inside the shim (and is confusing
/// for callers). The shim also captures the built-ins it uses once, at
/// load, in `$`-prefixed constants.
const JS_GLOBALS: &[&str] = &[
    "globalThis",
    "Object",
    "Function",
    "Array",
    "Number",
    "BigInt",
    "String",
    "Boolean",
    "Symbol",
    "Error",
    "TypeError",
    "RangeError",
    "SyntaxError",
    "ReferenceError",
    "EvalError",
    "URIError",
    "AggregateError",
    "Math",
    "JSON",
    "Reflect",
    "Proxy",
    "Promise",
    "WebAssembly",
    "ArrayBuffer",
    "SharedArrayBuffer",
    "DataView",
    "Uint8Array",
    "Uint8ClampedArray",
    "Uint16Array",
    "Uint32Array",
    "Int8Array",
    "Int16Array",
    "Int32Array",
    "Float32Array",
    "Float64Array",
    "BigInt64Array",
    "BigUint64Array",
    "TextDecoder",
    "TextEncoder",
    "Map",
    "Set",
    "WeakMap",
    "WeakSet",
    "WeakRef",
    "FinalizationRegistry",
    "Date",
    "RegExp",
    "Intl",
    "Atomics",
    "console",
    "undefined",
    "NaN",
    "Infinity",
    "isNaN",
    "isFinite",
    "parseInt",
    "parseFloat",
    "encodeURI",
    "decodeURI",
    "encodeURIComponent",
    "decodeURIComponent",
    "queueMicrotask",
    "structuredClone",
    "setTimeout",
    "setInterval",
    "clearTimeout",
    "clearInterval",
    "window",
    "self",
    "document",
    "location",
    "navigator",
    "process",
    "require",
    "module",
    "exports",
    "Event",
    "EventTarget",
    "fetch",
    "performance",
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

fn allowed(what: &str, name: &str, list: &[&str]) -> Result<(), Error> {
    if list.contains(&name) {
        return Ok(());
    }
    Err(Error::new(format!(
        "{what} {name:?} is not in the stage-2 allowlist of DOM members that cannot run code \
         (W9; cg_wasm::shim::allow, extended only by RFC)"
    )))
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

/// Built-ins, captured once when the shim loads, so neither an export name
/// nor later changes to these globals or to their prototypes by page code
/// change what the glue calls (RFC-0011 §4.6, B5-1). `$ap` is
/// `Reflect.apply`; `$cl` is `Function.prototype.call`, and `$cl.bind(f)`
/// makes a function that calls `f` with its first argument as `this`
/// without looking anything up at call time. `$xg` is the `exports`
/// getter of `WebAssembly.Instance.prototype`; it doubles as the brand check
/// "is this an `Instance`".
const CAPTURE: &str = "const $g=globalThis,$TE=TypeError,$RE=RangeError,$Er=Object.getPrototypeOf($RE),$P=Promise,\
$isI=Number.isInteger,$aI=BigInt.asIntN,$aU=BigInt.asUintN,$W=WebAssembly,$U8=Uint8Array,\
$ap=Reflect.apply,$dp=Object.defineProperty,$gd=Object.getOwnPropertyDescriptor,\
$cl=Function.prototype.call,$Wc=$W.compile,$Wi=$W.instantiate,$WI=$W.Instance,\
$Wm=$W.Module.exports,$xg=$gg($WI.prototype,\"exports\");\n\
let $I,$D=0,$L=1;\n";

/// The state of the stack guard ([`STACK`]), emitted with it.
const STACK_CAPTURE: &str = "let $B=$cl.bind($cl.bind),$S=Symbol.for(\"onuri.pst\"),\
$R=new WeakMap,$Q=$cl.bind($R.get),$V=$cl.bind($R.set),$U,$G=$cs,$K=[];\n";

/// **V8 stack traces** (RFC-0011 §4.6, B5-1, reviews of #120). With
/// `Error.prepareStackTrace` set, V8 hands it `CallSite` objects, and
/// `getThis()` of a Wasm frame is the `WebAssembly.Instance`. So any error
/// whose stack is captured while Wasm is on the stack would give out the
/// memory and the raw exports: a trap, a `js_*` error, or
/// `Error.captureStackTrace` in page code an import ran.
///
/// The guard works on the intrinsic `%Error%`, found as the prototype of
/// `RangeError`. V8 reads `prepareStackTrace` there, not from
/// `globalThis.Error`, which page code may have replaced (zone.js does).
/// When the shim is evaluated, the guard makes that property a
/// non-configurable accessor:
/// - The setter stores the page's function in `$U`. Setting one of the
///   guard's own wrappers stores the function that wrapper stands for
///   (`$R`, a `WeakMap`). So the save/restore pattern
///   (`prev = Error.prepareStackTrace; …; Error.prepareStackTrace = prev`,
///   used by depd and Express) restores the page's function and does not
///   recurse.
/// - The getter returns a wrapper: a new closure `$pw` that calls `$ps`
///   with `$U`. It is a plain function because V8 ignores a bound function
///   or a proxy as `prepareStackTrace` (it would format a string instead,
///   and the page's formatter would stop working).
/// - The wrapper replaces every `CallSite` whose `getThis()` passes the
///   `Instance` brand check with a stand-in, then calls the page's function.
///   The stand-in is `{__proto__: x}`, where `x` is a null-prototype object
///   holding the methods. Code that copies the methods of the prototype of
///   a frame (source-map-support's `cloneCallSite`) therefore finds them.
///   Its `getThis` and `getFunction` are `$cs`, which returns its second
///   argument (`undefined` when called as a method without one). Its other
///   methods are the `CallSite.prototype` methods captured at load, bound
///   to the real `CallSite`.
///
/// `CallSite.prototype` is found once at load with
/// `Error.captureStackTrace`. Only the wrappers and the stand-ins are
/// reachable from JS, and both call only captured functions.
///
/// **When the property cannot be redefined** (set up before the shim), the
/// guard checks what V8 would find. V8 looks `prepareStackTrace` up through
/// the prototype chain of `%Error%` (`Function.prototype`,
/// `Object.prototype`). It walks that chain:
/// - Another shim's accessor, recognised by `Symbol.for("onuri.pst")`, is
///   used as it is. Code that ran before the shim could forge that symbol;
///   such code is trusted by the threat model.
/// - A non-writable, non-configurable data property whose value is not a
///   function is safe: V8 then formats strings only.
/// - An object without the property is safe only if it is non-extensible;
///   then the walk goes on to its prototype. So `Object.freeze(Error)`
///   alone is not enough (`Function.prototype.prepareStackTrace` could
///   still be added); an SES-style lockdown, which freezes the whole chain,
///   is.
/// - Anything else makes `load` refuse to run (`onuri: stack unguarded`),
///   since the leak would be open. This includes Node.js after
///   `Object.freeze(Error)`: Node.js defines `Error.prepareStackTrace` as
///   its default formatter, a function, which the freeze locks in.
///
/// When the guard is installed, it captures one stack at load. A string
/// means an engine without the `CallSite` API (Firefox and Safari have
/// `Error.captureStackTrace` but format strings), which needs no guard. An
/// array-like without `getThis` makes `load` refuse: `Error.stackTraceLimit`
/// at 0, or, in Node.js, a global `Error` replaced before the shim with its
/// own `prepareStackTrace`.
///
/// Because the property is a non-configurable accessor, strict-mode
/// `delete Error.prepareStackTrace` and `Object.defineProperty` on it
/// throw a `TypeError`. Assigning to it works as before.
///
/// **What this does not close**, because the shim cannot:
/// - V8 formats a stack with the `Error` of the realm that captures it. So
///   code with a same-origin iframe's `Error`
///   (`frames[0].Error.captureStackTrace` during an import) still gets the
///   instance.
/// - Node.js reads the global `Error`'s own `prepareStackTrace` first. So
///   code that replaces the global `Error` binding with one that has its
///   own `prepareStackTrace` (later, or before the shim with a formatter
///   that returns a string) bypasses the guard in Node.js.
///
/// Engines other than V8 have no `CallSite`, and the accessor is inert
/// there. The guard is a fixed block counted apart from W8
/// ([`STACK_GUARD_MAX`]).
const STACK: &[(&str, &str)] = &[
    (
        "$ps",
        "function $ps(u,e,s){let o=[];for(let i=0;i<s.length;i++){let c=s[i],x;try{$xg($G(c));\
x={__proto__:null};for(let j=0;j<$K.length;j++)x[$K[j][0]]=$B($K[j][1],c);\
x.getThis=x.getFunction=$cs;c={__proto__:x}}catch{}o[i]=c}return $ap(u,$Er,[e,o])}",
    ),
    (
        "$pg",
        "function $pg(){let u=$U,w=u;if(typeof u==\"function\")\
$V($R,w=function $pw(e,t){return $ps(u,e,t)},u);return w}",
    ),
    ("$pz", "function $pz(f){$U=$Q($R,f)||f}"),
    ("$cs", "function $cs(e,s){return s}"),
    (
        "$pl",
        "function $pl(){let n=\"prepareStackTrace\",d=$gd($Er,n),u=$Er[n],p,o;\
if(d?!d.configurable:!Object.isExtensible($Er)){for(o=$Er;o;o=Object.getPrototypeOf(o)){d=$gd(o,n);\
if(d)return $L=d.get?d.get===$Er[$S]:!d.writable&&!d.configurable&&typeof d.value!=\"function\";\
if(Object.isExtensible(o))return $L=0}return}\
$dp($Er,n,{get:$pg,set:$pz,configurable:!1});$dp($Er,$S,{value:$pg});\
if($Er.captureStackTrace){$U=$cs;$Er.captureStackTrace(p={});p=p.stack;\
if(typeof p!=\"string\")if(!p?.[0]?.getThis)$L=0;else{$G=$cl.bind((p=Object.getPrototypeOf(p[0])).getThis);\
for(let k of Reflect.ownKeys(p))if(typeof p[k]==\"function\")$K.push([k,p[k]])}}$U=u}",
    ),
];

/// The loader's fallback when `new WebAssembly.Instance` is refused
/// (`$load`): `Instance.prototype.then` fixed to `undefined`, then
/// `instantiate` with the `Module`, its promise given its own `constructor`.
const THEN_LOCK: &str = "function $tl(m,j){$dp($WI.prototype,\"then\",{__proto__:null,value:void 0,writable:!1,configurable:!1});\
let p=$Wi(m,j);$dp(p,\"constructor\",{__proto__:null,value:$P});return p}";

/// Captured when the shim reads or writes memory: the `buffer` getter of
/// `WebAssembly.Memory.prototype`.
const CAPTURE_MEM: &str = "let $M;const $bg=$gg($W.Memory.prototype,\"buffer\");\n";

/// Captured for `&[u8]` copies: `%TypedArray%.prototype.set`. The copy is a
/// `Uint8Array` made with the captured constructor and filled with `set`
/// from a view, so no species lookup happens (`slice` would make its result
/// through `constructor[Symbol.species]`).
const CAPTURE_BYTES: &str = "const $st=$cl.bind(Object.getPrototypeOf($U8.prototype).set);\n";

/// Stops the instance with a trap code (`js_result_range`, …).
/// `code` is defined, not assigned, so no setter on `Object.prototype` runs.
const TRAP: &str = "function $tr(c,w){$D=1;let e=new $Er(\"onuri: \"+c+\" in \"+w);\
$dp(e,\"code\",{__proto__:null,value:c,enumerable:1});throw e}";

/// The checker shared by export arguments and import results. `t` is a
/// [`JsType::check_code`]; `w` names the export and parameter, or the
/// import; `r` is 1 for an import result (a failure stops the instance) and
/// 0 for an export argument (a failure throws before Wasm runs).
const CHECK: &str = "function $c(v,t,w,r){\
let o=t>5?v!=null:typeof v==(t<2||t==4?\"number\":t<4?\"bigint\":\"boolean\"),\
g=!o||t>3||(t<2?$isI(v)&&(t?v>=0&&v<2**32:v>=-(2**31)&&v<2**31):(t>2?$aU(64,v):$aI(64,v))===v);\
if(!o||!g){if(r)$tr(o?\"js_result_range\":\"js_result_type\",w);\
throw new(o?$RE:$TE)(w+(o?\": out of range\":\": wrong type\"))}\
return t==5?+v:v}";

/// Entry of every export: the dead flag first, then the argument count.
const ENTRY: &str = "function $a(a,n,w){if($D)throw $s();\
if(a.length!=n)throw new $TE(w+\": expected \"+n+\" argument(s), got \"+a.length)}";

/// An element handle from a `document` call must be an XHTML element whose
/// tag is allowlisted (or `body`): a `<script>` would run if its text
/// changed while connected, a `<style>` takes CSS, SVG and MathML have
/// their own scripts and links ([`allow::LOOKUP_EXTRA`]). Where `Element`
/// exists, its `namespaceURI` and `localName` getters are captured at load
/// ([`ELEMENT_CAPTURE`]): they brand-check, so a proxy or a non-element is
/// denied, and a getter patched later is not consulted. A host without
/// `Element` (the Node.js test host) gets the properties read.
const ELEMENT: &str = "function $el(r,w){if(r==null)return null;let n,l;\
try{if($eN){n=$eN(r);l=$eL(r)}else{n=r.namespaceURI;l=r.localName}}catch(e){}\
if(n!==\"http://www.w3.org/1999/xhtml\"||$T[l]!==1)$tr(\"js_denied_element\",w);return r}";

/// The `Element.prototype` getters `$el` uses, captured at load.
const ELEMENT_CAPTURE: &str = "let $E=$g.Element,$eN,$eL;\
if($E){$E=$E.prototype;$eN=$gg($E,\"namespaceURI\");$eL=$gg($E,\"localName\")}\n";

/// Names an export may not take because JS looks them up **by string** on
/// an object: `then`/`catch`/`finally` (promise duck-typing; `then` would
/// make the shim module a thenable, so `await import()` would call it),
/// `toString`/`valueOf`/`toLocaleString`/`toJSON` (conversions, JSON), and
/// the `Object.prototype` names. Well-known symbol hooks (`iterator`,
/// `toPrimitive`, `match`, …) are looked up by `Symbol`, never by string, and
/// `length`/`name` are ordinary properties of a module namespace (null
/// prototype), so exports with those names are allowed (ADR-0007
/// principle 3: do not reject safe code).
const PROTOCOL: &[&str] = &[
    "then",
    "catch",
    "finally",
    "constructor",
    "__proto__",
    "prototype",
    "toString",
    "toLocaleString",
    "valueOf",
    "toJSON",
    "hasOwnProperty",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "__defineGetter__",
    "__defineSetter__",
    "__lookupGetter__",
    "__lookupSetter__",
];

/// `document` calls whose handle results are checked by `$el`.
const ELEMENT_CALLS: &[&str] = &[
    "document.createElement",
    "document.getElementById",
    "document.querySelector",
];

/// Generates the shim. Fails on a description outside decision 10 or the
/// W9 allowlist ([`allow`]): a JS operation not in the allowlist, a
/// `document.createElement` import that is not `(&str) -> handle`, an
/// export name that is not a plain JS identifier or is a JS global, a
/// `Method`/`Get`/`Set` without a receiver handle.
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
    let creates = spec
        .imports
        .iter()
        .any(|i| matches!(&i.op, JsOp::Call(p) if ELEMENT_CALLS.contains(&p.as_str())));
    let sized = spec
        .imports
        .iter()
        .any(|i| i.op == JsOp::Call("new Uint8Array".into()));
    let listens = spec.imports.iter().any(|i| matches!(i.op, JsOp::Listen(_)));

    // Names: internal ones start with `$`, which export names may not have.
    let mut seen = Vec::new();
    for e in &spec.exports {
        if !is_ident(&e.name) || e.name.contains('$') || RESERVED.contains(&e.name.as_str()) {
            return Err(Error::new(format!(
                "export {:?}: not a plain JS identifier, so the shim cannot export it",
                e.name
            )));
        }
        if PROTOCOL.contains(&e.name.as_str()) {
            return Err(Error::new(format!(
                "export {:?}: a name JS looks up implicitly (a protocol hook such as `then`)",
                e.name
            )));
        }
        if JS_GLOBALS.contains(&e.name.as_str()) {
            return Err(Error::new(format!(
                "export {:?}: the name of a JS global, which the export would shadow",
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

    g.out.push_str(CAPTURE);
    // captures a getter as a function of its receiver
    g.func(
        "$gg",
        ShimKind::Glue,
        "function $gg(o,k){return $cl.bind($gd(o,k).get)}",
    );
    let guard_start = g.out.len();
    g.out.push_str(STACK_CAPTURE);
    for (name, src) in STACK {
        g.func(name, ShimKind::Guard, src);
    }
    // the closure `$pg` hands out (V8 ignores a bound function or a proxy
    // as `prepareStackTrace`)
    g.functions.push(("$pw".into(), ShimKind::Guard));
    g.out.push_str("$pl();\n");
    let stack_guard = g.out.len() - guard_start;
    g.func("$tl", ShimKind::Guard, THEN_LOCK);
    let uses_bytes = spec
        .imports
        .iter()
        .any(|i| i.params.contains(&ImportParam::Bytes));
    if uses_mem {
        g.out.push_str(CAPTURE_MEM);
    }
    if uses_bytes {
        g.out.push_str(CAPTURE_BYTES);
    }
    if uses_str {
        g.out.push_str(
            "const $td=new TextDecoder(\"utf-8\",{fatal:1,ignoreBOM:1}),\
$dc=$cl.bind($td.decode);\n",
        );
    }
    if spec.text_in.contains(&TextIn::Utf8Lossy) {
        // `encode` and the `length` getter only for the size of a string
        // that does not fit
        g.out.push_str(
            "const $te=new TextEncoder(),$ei=$cl.bind($te.encodeInto),\
$en=$cl.bind($te.encode),\
$ln=$gg(Object.getPrototypeOf($U8.prototype),\"length\");\n",
        );
    }
    if spec.text_in.contains(&TextIn::Units) {
        g.out
            .push_str("const $U16=Uint16Array,$cc=$cl.bind(\"\".charCodeAt);\n");
    }
    if creates {
        let tags: Vec<&str> = allow::TAGS
            .iter()
            .chain(allow::LOOKUP_EXTRA)
            .copied()
            .collect();
        let _ = writeln!(
            g.out,
            "const $T={{__proto__:null}};for(const t of \"{}\".split(\" \"))$T[t]=1;",
            tags.join(" ")
        );
        g.out.push_str(ELEMENT_CAPTURE);
    }
    if listens {
        let evs: Vec<String> = allow::EVENTS.iter().map(|e| format!("{e}:1")).collect();
        let _ = writeln!(g.out, "const $ev={{__proto__:null,{}}};", evs.join(","));
    }
    g.func(
        "$s",
        ShimKind::Glue,
        "function $s(){return new $Er(\"onuri: instance stopped\")}",
    );
    if !spec.exports.is_empty() {
        g.func("$a", ShimKind::Glue, ENTRY);
        g.func(
            "$x",
            ShimKind::Glue,
            "function $x(f,a){if($D)throw $s();try{return $ap(f,$I,a)}catch(e){$D=1;throw e}}",
        );
    }
    if checks || creates || sized || listens {
        g.func("$tr", ShimKind::Glue, TRAP);
    }
    if checks {
        g.func("$c", ShimKind::Glue, CHECK);
    }
    if creates {
        g.func("$el", ShimKind::Glue, ELEMENT);
    }
    if uses_mem {
        // a fresh view of memory for each copy: `memory.grow` detaches old
        // ones
        g.func(
            "$mb",
            ShimKind::Glue,
            "function $mb(p,n){return new $U8($bg($M),p>>>0,n>>>0)}",
        );
    }
    if uses_bytes {
        g.func(
            "$cp",
            ShimKind::Glue,
            "function $cp(p,n){let v=$mb(p,n),d=new $U8(n>>>0);$st(d,v);return d}",
        );
    }

    // Text in.
    let mut import_obj: Vec<(String, String)> = Vec::new();
    for t in &spec.text_in {
        let (name, src) = match t {
            TextIn::Units => (
                "$tu",
                "function $tu(v,p,c){if(typeof v!=\"string\")return -1;let n=v.length;\
if(n<=c>>>0){let a=new $U16($bg($M),p>>>0,n);for(let i=0;i<n;i++)a[i]=$cc(v,i)}return n}",
            ),
            TextIn::Utf8Lossy => (
                "$t8",
                "function $t8(v,p,c){if(typeof v!=\"string\")return -1;\
let r=$ei($te,v,$mb(p,c));return r.read<v.length?$ln($en($te,v)):r.written}",
            ),
        };
        g.func(name, ShimKind::Text, src);
        import_obj.push((t.wasm_name().into(), name.into()));
    }
    if uses_str {
        g.func(
            "$ts",
            ShimKind::Text,
            "function $ts(p,n){return $dc($td,$mb(p,n))}",
        );
    }

    // Imports.
    for (k, imp) in spec.imports.iter().enumerate() {
        let fname = format!("$i{k}");
        let w = js_str(&format!("import {}", imp.wasm_name));
        let mut params = Vec::new();
        let mut args = Vec::new();
        let mut n = 0;
        for p in &imp.params {
            let a = format!("a{n}");
            n += 1;
            params.push(a.clone());
            let arg = match p {
                ImportParam::Val(JsType::U32) => format!("{a}>>>0"),
                ImportParam::Val(JsType::U64) => format!("$aU(64,{a})"),
                ImportParam::Val(JsType::Bool) => format!("{a}!==0"),
                ImportParam::Val(_) => a,
                ImportParam::Str | ImportParam::Bytes => {
                    let b = format!("a{n}");
                    n += 1;
                    params.push(b.clone());
                    if *p == ImportParam::Str {
                        format!("$ts({a},{b})")
                    } else {
                        format!("$cp({a},{b})")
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
        let mut pre = String::new();
        let call = match &imp.op {
            JsOp::Call(path) => {
                allowed("js path", path, allow::CALLS)?;
                if let Some((_, ps, r)) = allow::SIGNATURES.iter().find(|(p, _, _)| p == path) {
                    if imp.params != *ps || imp.result != *r {
                        return Err(Error::new(format!(
                            "import {:?}: {path} is declared {ps:?} -> {r:?} (allow::SIGNATURES)",
                            imp.wasm_name
                        )));
                    }
                } else if imp.result.is_some() {
                    return Err(Error::new(format!(
                        "import {:?}: {path} returns nothing",
                        imp.wasm_name
                    )));
                }
                if path == "document.createElement" {
                    // the tag is program text: only allowlisted tags (not `body`)
                    pre = format!(
                        "let t={};if($T[t]!==1||t===\"body\")$tr(\"js_denied_tag\",{w});",
                        args[0]
                    );
                    args[0] = "t".into();
                }
                if path == "new Uint8Array" {
                    pre = format!(
                        "if({}>{})$tr(\"js_denied_size\",{w});",
                        args[0],
                        allow::NEW_UINT8ARRAY_MAX
                    );
                }
                if path.starts_with("console.") && !args.is_empty() {
                    // never a format string from the program
                    args.insert(0, "\"%s\"".into());
                }
                match path.strip_prefix("new ") {
                    // the one constructor on the list, captured at load
                    Some("Uint8Array") => format!("new $U8({})", args.join(",")),
                    Some(ctor) => format!("new $g.{ctor}({})", args.join(",")),
                    None => format!("$g.{path}({})", args.join(",")),
                }
            }
            JsOp::Method(m) => {
                allowed("js_method", m, allow::METHODS)?;
                format!("{}.{m}({})", needs_recv("js_method")?, args[1..].join(","))
            }
            JsOp::Get(p) => {
                allowed("js_get", p, allow::GETS)?;
                if imp.params.len() != 1 {
                    return Err(Error::new(format!(
                        "import {:?}: js_get takes the receiver only",
                        imp.wasm_name
                    )));
                }
                format!("{}.{p}", needs_recv("js_get")?)
            }
            JsOp::Set(p) => {
                allowed("js_set", p, allow::SETS)?;
                if imp.params.len() != 2 || imp.result.is_some() {
                    return Err(Error::new(format!(
                        "import {:?}: js_set takes the receiver and one value and returns nothing",
                        imp.wasm_name
                    )));
                }
                format!("{}.{p}={}", needs_recv("js_set")?, args[1])
            }
            JsOp::Listen(export) => {
                let rest: Vec<JsType> = imp
                    .params
                    .iter()
                    .skip(2)
                    .filter_map(|p| match p {
                        ImportParam::Val(t) => Some(*t),
                        _ => None,
                    })
                    .collect();
                let shape = imp.params.len() >= 2
                    && imp.params[1] == ImportParam::Str
                    && rest.len() + 2 == imp.params.len()
                    && imp.result.is_none();
                let target = spec.exports.iter().find(|e| e.name == *export);
                let fits = target.is_some_and(|e| {
                    e.result.is_none() && e.params.iter().map(|(_, t)| *t).eq(rest.iter().copied())
                });
                if !shape || !fits {
                    return Err(Error::new(format!(
                        "import {:?}: a listener takes (target, type: &str, args…), returns \
                         nothing, and its args are the parameters of export {export:?}, which \
                         returns nothing",
                        imp.wasm_name
                    )));
                }
                pre = format!(
                    "let y={};if($ev[y]!==1)$tr(\"js_denied_event\",{w});",
                    args[1]
                );
                // the closure: named, so the inventory lists it (W3); it
                // ignores `this` and the event
                g.functions.push((format!("$l{k}"), ShimKind::Scheduling));
                format!(
                    "{}.addEventListener(y,function $l{k}(){{$x($I.{export},[{}])}})",
                    needs_recv("a listener")?,
                    args[2..].join(",")
                )
            }
        };
        let element = matches!(&imp.op, JsOp::Call(p) if ELEMENT_CALLS.contains(&p.as_str()));
        let ret = match imp.result {
            None => String::new(),
            Some(JsType::OptHandle) if element => format!("return $el(r,{w})"),
            Some(JsType::Handle) if element => format!("return $el($c(r,6,{w},1),{w})"),
            Some(JsType::OptHandle) => "return r??null".into(),
            Some(t) => match t.check_code() {
                Some(c) => format!("return $c(r,{c},{w},1)"),
                None => "return r".into(),
            },
        };
        let assign = if imp.result.is_some() { "r=" } else { "" };
        let decl = if imp.result.is_some() { "let r;" } else { "" };
        let kind = if matches!(imp.op, JsOp::Listen(_)) {
            ShimKind::Scheduling
        } else {
            ShimKind::Glue
        };
        g.func(
            &fname,
            kind,
            &format!(
                "function {fname}({}){{{decl}try{{{pre}{assign}{call}}}catch(e){{$D=1;throw e}}if($D)throw $s();{ret}}}",
                params.join(",")
            ),
        );
        import_obj.push((imp.wasm_name.clone(), fname));
    }

    // Loader: instantiates, calls no export (W2).
    let imports: Vec<String> = import_obj
        .iter()
        .map(|(k, v)| {
            if is_ident(k) {
                format!("{k}:{v}")
            } else {
                format!("{}:{v}", js_str(k))
            }
        })
        .collect();
    // The instance looks up the module `js` (an own property) and in it
    // exactly these names; a null prototype makes a missing one a
    // `LinkError`, never a getter on `Object.prototype`.
    let import_arg = if imports.is_empty() {
        "{}".to_string()
    } else {
        format!("{{js:{{__proto__:null,{}}}}}", imports.join(","))
    };
    // Runs once: a second call (also one made during an import) throws, so
    // `$I`, `$M` and the dead flag never change under a running instance.
    // A `Module` is used as it is (`$Wm` throws on anything else); bytes are
    // compiled first (that promise gives out only the `Module`: `await`
    // reads its `constructor`, so a getter there sees it, and nothing more).
    // The instance comes from the `Instance` constructor: a promise that
    // resolves to an instance looks up `then` on it, which a getter on
    // `Object.prototype` would see. Where the constructor refuses a large
    // module on the main thread (Chrome: `RangeError`), the fallback is
    // `instantiate` after `Instance.prototype.then` is fixed to `undefined`
    // (non-writable, non-configurable), so the lookup stops there; the
    // promise gets its own `constructor`, so `await` reads nothing
    // inherited. If `then` cannot be fixed, `$dp` throws and the shim does
    // not load. The exports object has a null prototype and is frozen.
    g.func(
        "$load",
        ShimKind::Glue,
        &format!(
            "export default async function $load(s){{if($L-1)throw new $Er($L?\"onuri: load runs once\":\"onuri: stack unguarded\");$L=2;\
let m=s,i,j={import_arg};try{{$Wm(s)}}catch(e){{m=await $Wc(s)}}\
try{{i=new $WI(m,j)}}catch(e){{if(!(e instanceof $RE))throw e;i=await $tl(m,j)}}\
$I=$xg(i);{}}}",
            if uses_mem { "$M=$I.memory" } else { "" }
        ),
    );

    // Exports: dead flag and arity first, then the argument checks, then the
    // call.
    for e in &spec.exports {
        let args: Vec<String> = e
            .params
            .iter()
            .enumerate()
            .map(|(i, (pn, t))| match t.check_code() {
                Some(c) => format!("$c(a[{i}],{c},{},0)", js_str(&format!("{}: {pn}", e.name))),
                // `Option<&JsValue>`: `undefined` is `None`, like `null`
                None => format!("a[{i}]??null"),
            })
            .collect();
        let call = format!("$x($I.{},[{}])", e.name, args.join(","));
        let body = match e.result {
            None => call,
            Some(JsType::U32) => format!("return {call}>>>0"),
            Some(JsType::U64) => format!("return $aU(64,{call})"),
            Some(JsType::Bool) => format!("return {call}!==0"),
            Some(_) => format!("return {call}"),
        };
        g.func(
            &e.name,
            ShimKind::Glue,
            &format!(
                "export function {}(...a){{$a(a,{},{});{body}}}",
                e.name,
                e.params.len(),
                js_str(&e.name)
            ),
        );
    }

    Ok(Shim {
        js: g.out,
        functions: g.functions,
        stack_guard,
    })
}
