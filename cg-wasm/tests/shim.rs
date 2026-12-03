//! The JS shim generator: what it may contain (W3, W9), its size (W8), and a
//! run on Node.js against a hand-built module (argument checks, BigInt,
//! text both ways, the four JS operations, result checks, the dead flag).

mod common;

use Instr::*;
use NumOp::*;
use cg_wasm::shim::{
    self, ImportParam, JsOp, JsType, ShimExport, ShimImport, ShimKind, ShimSpec, TextIn,
};
use cg_wasm::*;

fn import(name: &str, op: JsOp, params: &[ImportParam], result: Option<JsType>) -> ShimImport {
    ShimImport {
        wasm_name: name.into(),
        op,
        params: params.to_vec(),
        result,
    }
}

fn export(name: &str, params: &[(&str, JsType)], result: Option<JsType>) -> ShimExport {
    ShimExport {
        name: name.into(),
        params: params.iter().map(|(n, t)| (n.to_string(), *t)).collect(),
        result,
    }
}

fn call(path: &str) -> JsOp {
    JsOp::Call(path.into())
}

use ImportParam::{Bytes, Str, Val};
use JsType::*;

/// The shim for `add(a: i32, b: i32) -> i32` and nothing else.
fn trivial() -> ShimSpec {
    ShimSpec {
        imports: vec![],
        exports: vec![export("add", &[("a", I32), ("b", I32)], Some(I32))],
        text_in: vec![],
    }
}

/// L1's boundary as RFC-0011 would declare it: create and find elements,
/// append, set text, a listener that calls `on_event`; `init`, `on_event`
/// and the `i64` `clicks`. (The `host.web` binding of the real L1 is
/// measured in `tests/litmus.rs`.)
fn l1_like() -> ShimSpec {
    ShimSpec {
        imports: vec![
            import(
                "create",
                call("document.createElement"),
                &[Str],
                Some(Handle),
            ),
            import(
                "query",
                call("document.querySelector"),
                &[Str],
                Some(OptHandle),
            ),
            import(
                "append",
                JsOp::Method("appendChild".into()),
                &[Val(Handle), Val(Handle)],
                None,
            ),
            import(
                "set_text",
                JsOp::Set("textContent".into()),
                &[Val(Handle), Str],
                None,
            ),
            import(
                "listen",
                JsOp::Listen("on_event".into()),
                &[Val(Handle), Str, Val(I32), Val(U32)],
                None,
            ),
        ],
        exports: vec![
            export("init", &[], None),
            export("on_event", &[("node", I32), ("kind", U32)], None),
            export("clicks", &[], Some(I64)),
        ],
        text_in: vec![],
    }
}

/// W3: every function in the shim is listed with one of the allowed kinds,
/// and the shim defines nothing else (no arrow functions, no `eval`, no
/// class, no markup sink).
fn check_inventory(s: &shim::Shim) {
    let mut defined: Vec<&str> =
        s.js.split("function ")
            .skip(1)
            .map(|rest| rest.split('(').next().unwrap())
            .collect();
    let mut listed: Vec<&str> = s.functions.iter().map(|(n, _)| n.as_str()).collect();
    defined.sort();
    listed.sort();
    assert_eq!(defined, listed, "functions in the JS vs. the inventory");
    for (n, k) in &s.functions {
        assert!(
            matches!(
                k,
                ShimKind::Glue | ShimKind::Text | ShimKind::Scheduling | ShimKind::Guard
            ),
            "{n}"
        );
    }
    for bad in [
        "=>",
        "eval",
        "Function(",
        "class ",
        "innerHTML",
        "outerHTML",
        "insertAdjacentHTML",
        "document.write",
    ] {
        assert!(!s.js.contains(bad), "shim contains {bad:?}:\n{}", s.js);
    }
}

#[test]
fn inventory_and_size() {
    let t = shim::generate(&trivial()).unwrap();
    check_inventory(&t);
    let l1 = shim::generate(&l1_like()).unwrap();
    check_inventory(&l1);
    let full = shim::generate(&full_spec()).unwrap();
    check_inventory(&full);
    println!(
        "shim bytes: trivial (add) {}, L1-like {}, full test spec {} \
         (each including the stack guard of {})",
        t.js.len(),
        l1.js.len(),
        full.js.len(),
        l1.stack_guard
    );
    // the stack guard is one fixed block with its own cap
    assert_eq!(t.stack_guard, l1.stack_guard);
    assert_eq!(t.stack_guard, full.stack_guard);
    assert!(
        l1.stack_guard <= shim::STACK_GUARD_MAX,
        "{}",
        l1.stack_guard
    );
    // W8 / criterion 2e: L1's shim is at most 4 KiB, not counting the stack
    // guard (ADR-0010 amendment note, review of #120)
    let w8 = |s: &shim::Shim| s.js.len() - s.stack_guard;
    assert!(w8(&t) <= 4096 && w8(&l1) <= 4096, "{} {}", w8(&t), w8(&l1));
    // unused pieces are not emitted
    assert!(
        !t.js.contains("TextDecoder") && !t.js.contains("$M"),
        "{}",
        t.js
    );
    assert!(
        l1.js
            .contains("TextDecoder(\"utf-8\",{fatal:1,ignoreBOM:1})")
    );
    assert!(
        !l1.js.contains("TextEncoder"),
        "the checked text-in path copies code units"
    );
    // the loader calls no export (W2)
    let load = l1.js.lines().find(|l| l.contains("$load")).unwrap();
    for e in ["init", "on_event", "clicks"] {
        assert!(!load.contains(&format!(".{e}")), "{load}");
    }
}

/// W9 as an allowlist: every route to code or markup that the review of #98
/// named is rejected when the shim is generated.
/// A listener must take (target, type, args…), return nothing, and pass
/// exactly the parameters of an export that returns nothing; its closure
/// is a named function in the inventory, and its event type is checked at
/// run time against `allow::EVENTS`.
#[test]
fn listeners_are_checked_at_generation() {
    let base = l1_like();
    assert!(shim::generate(&base).is_ok());
    let with = |params: &[ImportParam], export: &str| {
        let mut s = l1_like();
        s.imports[4] = import("listen", JsOp::Listen(export.into()), params, None);
        shim::generate(&s)
    };
    // no such export; an export with other parameters; one that returns
    assert!(with(&[Val(Handle), Str, Val(I32), Val(U32)], "nope").is_err());
    assert!(with(&[Val(Handle), Str, Val(I32)], "on_event").is_err());
    assert!(with(&[Val(Handle), Str], "clicks").is_err());
    // no receiver handle; no type string
    assert!(with(&[Val(I32), Str, Val(I32), Val(U32)], "on_event").is_err());
    assert!(with(&[Val(Handle), Val(I32), Val(U32)], "on_event").is_err());
    let s = shim::generate(&base).unwrap();
    assert!(s.js.contains("const $ev={__proto__:null,click:1,input:1};"));
    assert!(s.js.contains("js_denied_event"));
    assert!(
        s.functions
            .iter()
            .any(|(n, k)| n.starts_with("$l") && *k == ShimKind::Scheduling)
    );
}

#[test]
fn routes_to_code_are_rejected_at_generation() {
    let blocked = [
        // markup parsers
        JsOp::Set("innerHTML".into()),
        JsOp::Set("outerHTML".into()),
        JsOp::Method("insertAdjacentHTML".into()),
        JsOp::Method("setHTMLUnsafe".into()),
        call("document.write"),
        call("document.writeln"),
        // attributes that run code or navigate
        JsOp::Method("setAttribute".into()),
        JsOp::Method("setAttributeNS".into()),
        JsOp::Set("src".into()),
        JsOp::Set("href".into()),
        JsOp::Set("srcdoc".into()),
        JsOp::Set("onclick".into()),
        JsOp::Set("onerror".into()),
        JsOp::Set("location".into()),
        JsOp::Get("location".into()),
        JsOp::Method("addEventListener".into()),
        JsOp::Method("style.setProperty".into()),
        // evaluators and other realms
        call("eval"),
        call("Function"),
        call("new Function"),
        call("Reflect.apply"),
        call("Reflect.construct"),
        call("open"),
        call("window.open"),
        call("location.assign"),
        call("location.replace"),
        call("new Worker"),
        call("new SharedWorker"),
        call("import"),
        call("setTimeout"),
        call("setInterval"),
        call("document.createElementNS"),
        call("document.body.constructor.constructor"),
        call("globalThis.eval"),
        // not even a path
        call("document[\"body\"]"),
        call("a..b"),
        call("a.b()"),
        call("new new X"),
        call(""),
        JsOp::Method("a.b".into()),
        JsOp::Get("new X".into()),
    ];
    for op in blocked {
        let spec = ShimSpec {
            imports: vec![import("f", op.clone(), &[Val(Handle), Str], None)],
            ..ShimSpec::default()
        };
        let e = shim::generate(&spec).expect_err(&format!("{op:?} accepted"));
        assert!(e.msg.contains("allowlist"), "{op:?}: {e}");
    }
    // every allowlisted member is accepted in its form
    for c in shim::allow::CALLS {
        let (ps, r): (&[ImportParam], _) = shim::allow::SIGNATURES
            .iter()
            .find(|(p, _, _)| p == c)
            .map_or((&[Str, Bytes, Val(U64)], None), |(_, ps, r)| (*ps, *r));
        let spec = ShimSpec {
            imports: vec![import("f", call(c), ps, r)],
            ..ShimSpec::default()
        };
        shim::generate(&spec).unwrap_or_else(|e| panic!("{c}: {e}"));
        // and only in that form
        let spec = ShimSpec {
            imports: vec![import("f", call(c), &[Val(I32)], Some(I32))],
            ..ShimSpec::default()
        };
        assert!(shim::generate(&spec).is_err(), "{c} with another signature");
    }
    // querySelector and getElementById return Option (None: no match)
    for c in ["document.querySelector", "document.getElementById"] {
        let spec = ShimSpec {
            imports: vec![import("f", call(c), &[Str], Some(Handle))],
            ..ShimSpec::default()
        };
        assert!(shim::generate(&spec).is_err(), "{c} -> Handle");
    }
    // console calls never take a format string from the program
    let spec = ShimSpec {
        imports: vec![import("f", call("console.log"), &[Str], None)],
        ..ShimSpec::default()
    };
    assert!(
        shim::generate(&spec)
            .unwrap()
            .js
            .contains("$g.console.log(\"%s\",$ts(a0,a1))")
    );
    // createElement only as (&str) -> handle, so its tag can be checked
    let spec = ShimSpec {
        imports: vec![import(
            "f",
            call("document.createElement"),
            &[Val(I32)],
            Some(Handle),
        )],
        ..ShimSpec::default()
    };
    assert!(shim::generate(&spec).is_err());
    // a method or property needs a receiver handle first
    let spec = ShimSpec {
        imports: vec![import(
            "f",
            JsOp::Get("value".into()),
            &[Val(I32)],
            Some(U32),
        )],
        ..ShimSpec::default()
    };
    assert!(shim::generate(&spec).is_err());
    // export names must be plain identifiers: no `$` (internal names), no
    // reserved word, no JS global the export would shadow, nothing to inject
    for n in [
        "$I",
        "default",
        "a-b",
        "x(){}",
        "",
        "await",
        "globalThis",
        "TypeError",
        "Error",
        "RangeError",
        "Number",
        "BigInt",
        "WebAssembly",
        "Uint8Array",
        "Uint16Array",
        "TextDecoder",
        "TextEncoder",
        "document",
        // protocol hooks: `then` would make the shim module a thenable
        "then",
        "catch",
        "finally",
        "constructor",
        "__proto__",
        "prototype",
        "toString",
        "valueOf",
        "toJSON",
        "toLocaleString",
        "hasOwnProperty",
        "isPrototypeOf",
        "propertyIsEnumerable",
        "__defineGetter__",
        "__lookupSetter__",
    ] {
        let spec = ShimSpec {
            exports: vec![export(n, &[], None)],
            ..ShimSpec::default()
        };
        assert!(shim::generate(&spec).is_err(), "{n:?} accepted");
    }
    // import names are quoted, so any Wasm name is safe, but unique
    let spec = ShimSpec {
        imports: vec![import("read_units", call("console.log"), &[], None)],
        text_in: vec![TextIn::Units],
        ..ShimSpec::default()
    };
    assert!(shim::generate(&spec).is_err());
}

/// The spec of the Node.js test module. Every import uses an allowlisted
/// operation in its allowed form; getters (whose result type the program
/// declares) carry the result checks.
fn full_spec() -> ShimSpec {
    ShimSpec {
        imports: vec![
            import("say", call("document.createTextNode"), &[Str], Some(Handle)),
            import(
                "count",
                JsOp::Get("selectionStart".into()),
                &[Val(Handle)],
                Some(I32),
            ),
            import(
                "ubig",
                call("console.log"),
                &[Val(U64), Val(U32), Val(Bool)],
                None,
            ),
            import(
                "big_back",
                JsOp::Get("value".into()),
                &[Val(Handle)],
                Some(I64),
            ),
            import(
                "push",
                JsOp::Method("appendChild".into()),
                &[Val(Handle), Val(I32)],
                None,
            ),
            import("len", JsOp::Get("value".into()), &[Val(Handle)], Some(U32)),
            import(
                "set_text",
                JsOp::Set("textContent".into()),
                &[Val(Handle), Str],
                None,
            ),
            import("mk", call("new Uint8Array"), &[Val(U32)], Some(Handle)),
            import(
                "create",
                call("document.createElement"),
                &[Str],
                Some(Handle),
            ),
            import(
                "lookup",
                call("document.querySelector"),
                &[Str],
                Some(OptHandle),
            ),
            import(
                "find",
                call("document.getElementById"),
                &[Str],
                Some(OptHandle),
            ),
            import("flag", call("document.hasFocus"), &[], Some(Bool)),
            import("bytes", call("console.log"), &[Bytes], None),
            import("fmt", call("console.log"), &[Str], None),
        ],
        exports: vec![
            export("add", &[("a", I32), ("b", I32)], Some(I32)),
            export("addu", &[("a", U32), ("b", U32)], Some(U32)),
            export("big", &[("x", I64)], Some(I64)),
            export("bigu", &[("x", U64)], Some(U64)),
            export("invert", &[("b", Bool)], Some(Bool)),
            export("half", &[("x", F64)], Some(F64)),
            export("same", &[("h", Handle)], Some(Handle)),
            export("is_none", &[("h", OptHandle)], Some(Bool)),
            export("say_at", &[("p", I32), ("n", I32)], Some(Handle)),
            export("count_of", &[("h", Handle)], Some(I32)),
            export("ubig_neg1", &[], None),
            export("big_back_of", &[("h", Handle)], Some(I64)),
            export("push7", &[("h", Handle)], None),
            export("len_of", &[("h", Handle)], Some(U32)),
            export(
                "set_text_at",
                &[("h", Handle), ("p", I32), ("n", I32)],
                None,
            ),
            export("make", &[("n", U32)], Some(Handle)),
            export("flag_of", &[], Some(Bool)),
            export("bytes_at", &[("p", I32), ("n", I32)], None),
            export("fmt_at", &[("p", I32), ("n", I32)], None),
            export("find_at", &[("p", I32), ("n", I32)], Some(OptHandle)),
            export("create_at", &[("p", I32), ("n", I32)], Some(Handle)),
            export("lookup_at", &[("p", I32), ("n", I32)], Some(OptHandle)),
            export("units", &[("h", Handle)], Some(I32)),
            export("unit", &[("i", I32)], Some(U32)),
            export("lossy", &[("h", Handle)], Some(I32)),
            export("byte", &[("i", I32)], Some(U32)),
        ],
        text_in: vec![TextIn::Units, TextIn::Utf8Lossy],
    }
}

/// The A5 corpus of `domains/android/VALUES.md` plus a leading U+FEFF (W4).
const CORPUS: &[&str] = &[
    "\u{feff}한글",
    "횟수: 5",
    "\u{1112}\u{1161}\u{11ab}", // conjoining jamo
    "ㅎ",
    "하",
    "한", // an IME composition sequence
    "😀𝄞",
    "",
    "a\u{0}b",
];

const UNITS_AT: i32 = 1024;
const LOSSY_AT: i32 = 2048;
const CAP: i32 = 64;
const CORPUS_AT: i32 = 4096;
const BAD_UTF8_AT: i32 = 8000;
/// "divscriptbody%cred": tags for `document.createElement` (div at +0,
/// script at +3, body at +9) and a would-be format string at +13.
const TAGS_AT: i32 = 8100;

/// Builds the module the shim of [`full_spec`] drives. Each export forwards
/// its parameters to one import, or does one small thing.
fn full_module(spec: &ShimSpec) -> Module {
    let mut m = Module::new();
    m.add_memory(MemoryType {
        limits: Limits::new(1, None),
    })
    .unwrap();
    let mut imp = std::collections::HashMap::new();
    for t in &spec.text_in {
        imp.insert(
            t.wasm_name().to_string(),
            m.import_func("js", t.wasm_name(), t.wasm_type()).unwrap(),
        );
    }
    for i in &spec.imports {
        imp.insert(
            i.wasm_name.clone(),
            m.import_func("js", &i.wasm_name, i.wasm_type()).unwrap(),
        );
    }
    let mut corpus = Vec::new();
    for s in CORPUS {
        corpus.extend_from_slice(s.as_bytes());
    }
    m.add_data(DataSegment {
        mode: DataMode::Active {
            offset: ConstExpr::I32(CORPUS_AT),
        },
        bytes: corpus,
    })
    .unwrap();
    m.add_data(DataSegment {
        mode: DataMode::Active {
            offset: ConstExpr::I32(BAD_UTF8_AT),
        },
        bytes: vec![b'o', b'k', 0xff],
    })
    .unwrap();
    m.add_data(DataSegment {
        mode: DataMode::Active {
            offset: ConstExpr::I32(TAGS_AT),
        },
        bytes: b"divscriptbody%cred".to_vec(),
    })
    .unwrap();
    let forward = |name: &str| -> Vec<Instr> { vec![Call(imp[name].0)] };
    for e in &spec.exports {
        let n_params = e.params.len() as u32;
        let mut body: Vec<Instr> = (0..n_params).map(LocalGet).collect();
        body.extend(match e.name.as_str() {
            "add" | "addu" => vec![Num(I32Add)],
            "big" => vec![I64Const(1), Num(I64Add)],
            "bigu" => vec![],
            "invert" => vec![Num(I32Eqz)],
            "half" => vec![F64Const(0.5), Num(F64Mul)],
            "same" => vec![],
            "is_none" => vec![RefIsNull],
            "say_at" => forward("say"),
            "count_of" => forward("count"),
            "ubig_neg1" => vec![I64Const(-1), I32Const(-1), I32Const(1), Call(imp["ubig"].0)],
            "big_back_of" => forward("big_back"),
            "push7" => vec![I32Const(7), Call(imp["push"].0)],
            "len_of" => forward("len"),
            "set_text_at" => forward("set_text"),
            "make" => forward("mk"),
            "flag_of" => forward("flag"),
            "bytes_at" => forward("bytes"),
            "find_at" => forward("find"),
            "fmt_at" => forward("fmt"),
            "create_at" => forward("create"),
            "lookup_at" => forward("lookup"),
            "units" => vec![I32Const(UNITS_AT), I32Const(CAP), Call(imp["read_units"].0)],
            "unit" => vec![
                I32Const(1),
                Num(I32Shl),
                Load(LoadOp::I32_16U, MemArg::new(1, UNITS_AT as u32)),
            ],
            "lossy" => vec![
                I32Const(LOSSY_AT),
                I32Const(CAP),
                Call(imp["read_utf8_lossy"].0),
            ],
            "byte" => vec![Load(LoadOp::I32_8U, MemArg::new(0, LOSSY_AT as u32))],
            other => panic!("no body for {other}"),
        });
        let f = m.define(e.wasm_type(), |f| f.ops(body)).unwrap();
        m.export(&e.name, ExportKind::Func(f)).unwrap();
    }
    m.export("memory", ExportKind::Memory).unwrap();
    m
}

#[test]
fn shim_on_node() {
    let spec = full_spec();
    let m = full_module(&spec);
    assert!(!m.has_start(), "W2");
    let s = shim::generate(&spec).unwrap();
    let dir = common::work_dir("shim");
    std::fs::write(dir.join("m.wasm"), m.encode().unwrap()).unwrap();
    std::fs::write(dir.join("shim.mjs"), &s.js).unwrap();

    // where each corpus string sits in memory
    let mut layout = String::from("[");
    let mut at = CORPUS_AT;
    for c in CORPUS {
        let units: Vec<String> = c.encode_utf16().map(|u| u.to_string()).collect();
        layout.push_str(&format!(
            "[{at},{},String.fromCharCode({})],",
            c.len(),
            units.join(",")
        ));
        at += c.len() as i32;
    }
    layout.push(']');

    let js = format!(
        r#"import {{readFileSync}} from "node:fs";
import assert from "node:assert/strict";
const bytes = readFileSync(new URL("m.wasm", import.meta.url));
assert.ok(WebAssembly.validate(bytes));
// `load` runs once per shim module: each instance gets a fresh copy
let s, nth = 0;
async function fresh() {{
  s = await import("./shim.mjs?" + ++nth);
  await s.default(bytes);
}}
// A test DOM host: a fake `document` with the allowlisted calls, elements
// as plain objects with a namespace and a local name, and a recording
// console.log.
const said = [], logged = [];
const XHTML = "http://www.w3.org/1999/xhtml";
const SVG = "http://www.w3.org/2000/svg";
const MATHML = "http://www.w3.org/1998/Math/MathML";
const elem = (localName, namespaceURI = XHTML) => ({{ localName, namespaceURI }});
let flagv = true, findv = null, lookv = null, createv;
globalThis.document = {{
  createTextNode: x => {{ said.push(x); return {{ nodeType: 3 }}; }},
  getElementById: () => findv,
  querySelector: () => lookv,
  hasFocus: () => flagv,
  createElement: t => createv === undefined ? elem(t) : createv,
}};
const realLog = console.log;
console.log = (...a) => logged.push(a);
await fresh();
assert.deepEqual(said, []); // W2: loading calls nothing
// a second load, also of a Module, is refused
await assert.rejects(s.default(bytes), {{ message: "onuri: load runs once" }});
await assert.rejects(s.default(new WebAssembly.Module(bytes)), {{ message: "onuri: load runs once" }});
assert.equal(s.add(1, 2), 3);

// numbers: checked before Wasm runs, and the instance stays usable
assert.equal(s.add(2, 3), 5);
assert.throws(() => s.add(2 ** 31, 0), RangeError);
assert.throws(() => s.add(-(2 ** 31) - 1, 0), RangeError);
assert.throws(() => s.add(1.5, 0), RangeError);
assert.throws(() => s.add("1", 0), TypeError);
assert.throws(() => s.add(1n, 0), TypeError);
assert.throws(() => s.add(1), {{ name: "TypeError", message: "add: expected 2 argument(s), got 1" }});
assert.throws(() => s.add(), TypeError);
assert.throws(() => s.add(1, 2, 3), TypeError); // arity is exact
assert.throws(() => s.add(NaN, 0), {{ name: "RangeError", message: "add: a: out of range" }});
assert.equal(s.addu(4294967295, 0), 4294967295); // u32 leaves unsigned
assert.equal(s.addu(4294967295, 1), 0);
assert.throws(() => s.addu(-1, 0), RangeError);
assert.equal(s.big(2n ** 62n), 2n ** 62n + 1n); // W5: exact past 2^53
assert.equal(s.big(2n ** 63n - 1n), -(2n ** 63n)); // i64 wraps in Wasm
assert.throws(() => s.big(2n ** 63n), RangeError);
assert.throws(() => s.big(1), TypeError);
assert.equal(s.bigu(2n ** 64n - 1n), 2n ** 64n - 1n); // u64 leaves unsigned
assert.throws(() => s.bigu(-1n), RangeError);
assert.equal(s.invert(true), false);
assert.equal(s.invert(false), true);
assert.throws(() => s.invert(1), TypeError);
assert.equal(s.half(3), 1.5);
assert.throws(() => s.half("3"), TypeError);
const o = {{}};
assert.equal(s.same(o), o);
assert.throws(() => s.same(undefined), {{ name: "TypeError", message: "same: h: wrong type" }}); // undefined is not a handle
assert.equal(s.is_none(undefined), true); // undefined is None, like null
assert.throws(() => s.same(null), {{ name: "TypeError", message: "same: h: wrong type" }});
assert.equal(s.is_none(null), true);
assert.equal(s.is_none(0), false);
assert.equal(s.add(1, 1), 2);

// text out: fatal TextDecoder with ignoreBOM, the A5 corpus exactly (W4)
const corpus = {layout};
for (const [p, n, want] of corpus) s.say_at(p, n);
assert.deepEqual(said, corpus.map(c => c[2]));
assert.equal(said[0].charCodeAt(0), 0xfeff); // the leading U+FEFF survives

// text in, checked default: UTF-16 code units copied as they are, lone
// surrogates included; Onuri decides (RFC-0011 §4.9)
const readUnits = str => {{
  const n = s.units(str);
  return Array.from({{ length: Math.min(n, {CAP}) }}, (_, i) => s.unit(i));
}};
for (const str of [...corpus.map(c => c[2]), "\ud800", "a\udc00b", "􏿿"]) {{
  assert.deepEqual(readUnits(str), Array.from({{ length: str.length }}, (_, i) => str.charCodeAt(i)));
}}
assert.equal(s.units(5), -1); // not a string: never coerced
assert.throws(() => s.units(undefined), TypeError); // not a handle
assert.equal(s.units("x".repeat(100)), 100); // too long: the length, nothing copied

// text in, lossy (only when chosen in source): TextEncoder.encodeInto
assert.equal(s.lossy("a\ud800"), 4);
assert.deepEqual([0, 1, 2, 3].map(i => s.byte(i)), [0x61, 0xef, 0xbf, 0xbd]);
assert.equal(s.lossy("한"), 3);
assert.equal(s.lossy("é".repeat(40)), 80); // needs 80 bytes, cap is {CAP}
assert.equal(s.lossy({{}}), -1);

// the four JS operations
const kids = [];
s.push7({{ appendChild: x => kids.push(x) }});
assert.deepEqual(kids, [7]);
assert.equal(s.len_of({{ value: 3 }}), 3);
const el = {{ textContent: "" }};
s.set_text_at(el, corpus[0][0], corpus[0][1]);
assert.equal(el.textContent, "﻿한글");
const u8 = s.make(5);
assert.ok(u8 instanceof Uint8Array && u8.length === 5);
assert.equal(s.make(2 ** 20).length, 2 ** 20); // the documented cap
// arguments to JS: u64 and u32 unsigned, bool as boolean; console calls
// get "%s" first, so program text is never a format string
s.ubig_neg1();
assert.deepEqual(logged.pop(), ["%s", 2n ** 64n - 1n, 4294967295, true]);
s.fmt_at({TAGS_AT} + 13, 5);
assert.deepEqual(logged.pop(), ["%s", "%cred"]);
// &[u8]: a copy, not a view of memory
s.bytes_at(corpus[1][0], 3);
const copy = logged.pop()[1];
assert.ok(copy instanceof Uint8Array && copy.buffer.byteLength === 3);
assert.deepEqual([...copy], [0xed, 0x9a, 0x9f]); // "횟"

// createElement: allowlisted tags only. Lookups: None when nothing
// matches, an allowlisted XHTML element or body otherwise
assert.equal(s.create_at({TAGS_AT}, 3).localName, "div");
assert.equal(s.lookup_at({TAGS_AT}, 3), null);
assert.equal(s.find_at({TAGS_AT}, 3), null);
for (const e of [elem("span"), elem("body"), elem("textarea")]) {{
  lookv = findv = e;
  assert.equal(s.lookup_at({TAGS_AT}, 3), e);
  assert.equal(s.find_at({TAGS_AT}, 3), e);
}}
lookv = findv = null;

// built-ins are captured at load: page code that replaces them later does
// not change what the glue throws or checks
{{
  const RealTypeError = TypeError, asIntN = BigInt.asIntN;
  globalThis.TypeError = function Fake() {{}};
  BigInt.asIntN = () => 0n;
  try {{
    assert.throws(() => s.add("1", 0), e => e instanceof RealTypeError);
    assert.throws(() => s.big(2n ** 63n), RangeError);
    assert.equal(s.big(5n), 6n);
  }} finally {{
    globalThis.TypeError = RealTypeError;
    BigInt.asIntN = asIntN;
  }}
}}

// import results: checked
assert.equal(s.count_of({{ selectionStart: 42 }}), 42);
assert.equal(s.flag_of(), true);
assert.equal(s.big_back_of({{ value: 2n ** 63n - 1n }}), 2n ** 63n - 1n);

// a failing check stops the instance; later calls throw
const stopped = {{ message: "onuri: instance stopped" }};
const T = {TAGS_AT};
const cases = [
  // import results
  ["count_of", [{{ selectionStart: 3.5 }}], () => {{}}, "js_result_range"],
  ["count_of", [{{ selectionStart: 2 ** 32 }}], () => {{}}, "js_result_range"],
  ["count_of", [{{ selectionStart: "1" }}], () => {{}}, "js_result_type"],
  ["flag_of", [], () => {{ flagv = 1; }}, "js_result_type"],
  ["big_back_of", [{{ value: 1n << 64n }}], () => {{}}, "js_result_range"],
  ["big_back_of", [{{ value: 5 }}], () => {{}}, "js_result_type"],
  ["create_at", [T, 3], () => {{ createv = null; }}, "js_result_type"],
  // tags the program may not create
  ["create_at", [T + 3, 6], () => {{}}, "js_denied_tag"],
  ["create_at", [T + 9, 4], () => {{}}, "js_denied_tag"],
  // a page whose createElement hands back something else
  ["create_at", [T, 3], () => {{ createv = elem("script"); }}, "js_denied_element"],
  ["make", [2 ** 20 + 1], () => {{}}, "js_denied_size"],
];
// elements a lookup may not hand to the program: each class of the review
const denied = [
  ...["script", "style", "xmp", "iframe", "noembed", "noframes", "noscript", "plaintext",
      "object", "embed", "link", "meta", "base", "template", "a", "img", "form", "head",
      "html", "title"].map(t => elem(t)),
  elem("svg", SVG), elem("script", SVG), elem("a", SVG), elem("span", SVG),
  elem("math", MATHML), elem("mi", MATHML),
  elem("div", null), {{ nodeType: 3 }}, "div", 7, {{}},
];
for (const d of denied) {{
  cases.push(["lookup_at", [T, 3], () => {{ lookv = d; }}, "js_denied_element"]);
  cases.push(["find_at", [T, 3], () => {{ findv = d; }}, "js_denied_element"]);
}}
for (const [f, args, setup, code] of cases) {{
  await fresh();
  flagv = true; findv = null; lookv = null; createv = undefined;
  setup();
  assert.throws(() => s[f](...args), {{ code }}, `${{f}} ${{String(args.map(String))}} ${{code}}`);
  assert.throws(() => s.add(1, 2), stopped);
  // the dead flag comes before the argument checks
  assert.throws(() => s.add("x"), stopped);
}}
createv = undefined;

// invalid UTF-8 going out: the fatal decoder throws, the instance stops
await fresh();
assert.throws(() => s.say_at({BAD_UTF8_AT}, 3), TypeError);
assert.throws(() => s.add(1, 2), stopped);

// a trap in Wasm stops the instance too
await fresh();
assert.throws(() => s.unit(40000), WebAssembly.RuntimeError);
assert.throws(() => s.add(1, 2), stopped);
// an exception thrown by JS inside an import does the same
await fresh();
globalThis.document.createTextNode = () => {{ throw new Error("boom"); }};
assert.throws(() => s.say_at(0, 0), {{ message: "boom" }});
assert.throws(() => s.add(1, 2), stopped);
realLog("DONE");
"#
    );
    std::fs::write(dir.join("t.mjs"), js).unwrap();
    match common::run(&dir, "t.mjs") {
        None => common::skip("cg-wasm node shim"),
        Some(out) => {
            assert!(out.trim_end().ends_with("DONE"), "{out}");
            println!("shim bytes for this module: {}", s.js.len());
            println!("cg-wasm node shim: PASS");
        }
    }
}

/// Names of well-known symbol hooks and ordinary namespace properties are
/// safe export names: JS looks the hooks up by `Symbol`, not by string.
#[test]
fn symbol_hook_names_are_ordinary_exports() {
    let names = [
        "match",
        "matchAll",
        "replace",
        "search",
        "split",
        "iterator",
        "asyncIterator",
        "toPrimitive",
        "toStringTag",
        "hasInstance",
        "species",
        "isConcatSpreadable",
        "unscopables",
        "dispose",
        "asyncDispose",
        "length",
        "name",
        "caller",
        "callee",
    ];
    let spec = ShimSpec {
        exports: names
            .iter()
            .map(|n| export(n, &[("x", I32)], Some(I32)))
            .collect(),
        ..ShimSpec::default()
    };
    let s = shim::generate(&spec).unwrap();
    check_inventory(&s);
    let mut m = Module::new();
    for (k, n) in names.iter().enumerate() {
        let f = m
            .define(spec.exports[k].wasm_type(), |f| {
                f.ops([LocalGet(0), I32Const(k as i32), Num(I32Add)])
            })
            .unwrap();
        m.export(n, ExportKind::Func(f)).unwrap();
    }
    let dir = common::work_dir("shim_names");
    std::fs::write(dir.join("m.wasm"), m.encode().unwrap()).unwrap();
    std::fs::write(dir.join("shim.mjs"), &s.js).unwrap();
    let list: Vec<String> = names.iter().map(|n| format!("\"{n}\"")).collect();
    let js = format!(
        r#"import {{readFileSync}} from "node:fs";
import assert from "node:assert/strict";
import load, * as s from "./shim.mjs";
await load(readFileSync(new URL("m.wasm", import.meta.url)));
const names = [{}];
names.forEach((n, k) => assert.equal(s[n](100), 100 + k, n));
// the namespace stays an ordinary, non-thenable module namespace
assert.equal(typeof s.then, "undefined");
// (a namespace has a null prototype, so String(s) throws with or without
// these exports; its @@toStringTag is untouched)
assert.equal(Object.prototype.toString.call(s), "[object Module]");
assert.equal(s.length(1), 1 + names.indexOf("length"));
// a dynamic import of it resolves to the namespace itself
const again = await import("./shim.mjs");
assert.equal(again, s);
// string coercion and spreading do not call the exports
assert.equal(`${{Object.keys(s).length}}`, String(names.length + 1));
console.log("DONE");
"#,
        list.join(",")
    );
    std::fs::write(dir.join("t.mjs"), js).unwrap();
    match common::run(&dir, "t.mjs") {
        None => common::skip("cg-wasm node shim_names"),
        Some(out) => {
            assert!(out.trim_end().ends_with("DONE"), "{out}");
            println!("cg-wasm node shim_names: PASS");
        }
    }
}

/// B5-1 (RFC-0011 §4.6): JS that patches built-ins after the shim has
/// loaded never sees the memory, the instance or the raw exports, and does
/// not change what the glue does. Every prototype method, accessor and
/// global function the glue could have looked up at call time is replaced
/// by a hook that records the call and throws; then the same run (loading
/// from bytes and from a `Module`, text out and in both ways, `&[u8]`,
/// `i64`/`u64`, DOM glue, a failing result check, a trap) is done once
/// before and once while the hooks are in place, and the two must agree
/// with no hook called.
#[test]
fn intrinsics_patched_after_load() {
    let spec = full_spec();
    let m = full_module(&spec);
    let s = shim::generate(&spec).unwrap();
    check_inventory(&s);
    for bad in [
        ".buffer",
        ".slice(",
        ".subarray(",
        ".decode(",
        ".encodeInto(",
        ".charCodeAt(",
        "instantiate",
        ".instance",
        ".exports",
    ] {
        let glue = s.js.split_once("function ").unwrap().1;
        assert!(!glue.contains(bad), "call-time lookup {bad:?}:\n{}", s.js);
    }
    let dir = common::work_dir("shim_hostile");
    std::fs::write(dir.join("m.wasm"), m.encode().unwrap()).unwrap();
    std::fs::write(dir.join("shim.mjs"), &s.js).unwrap();
    let mut corpus = String::from("[");
    let mut at = CORPUS_AT;
    for c in CORPUS {
        corpus.push_str(&format!("[{at},{}],", c.len()));
        at += c.len() as i32;
    }
    corpus.push(']');
    let js = format!(
        r#"import {{readFileSync}} from "node:fs";
import assert from "node:assert/strict";
const bytes = readFileSync(new URL("m.wasm", import.meta.url));
const mod = new WebAssembly.Module(bytes);
// `load` runs once per shim module: three copies per run, all evaluated
// before the hooks go in (the shim captures at evaluation)
const copies = [];
for (let i = 0; i < 6; i++) copies.push(await import("./shim.mjs?" + i));
let s, next = 0;
async function load(b) {{
  s = copies[next++];
  await s.default(b);
}}
const XHTML = "http://www.w3.org/1999/xhtml";
let said = [], logged = [];
globalThis.document = {{
  createTextNode(x) {{ said.push(x); return {{ text: x }}; }},
  createElement(t) {{ return {{ localName: t, namespaceURI: XHTML }}; }},
  getElementById() {{ return {{ localName: "span", namespaceURI: XHTML }}; }},
  querySelector() {{ return undefined; }},
  hasFocus() {{ return true; }},
}};
const info = console.info;
console.log = function (...a) {{ logged.push(a); }};
const corpus = {corpus};
const strs = ["\ud800", "a\udc00b", "한글😀", "x".repeat(100)];
const wide = "é".repeat(40);

// Only plain syntax below (indexed loops, `push`, `try`): no method the
// hooks replace.
let out;
async function run() {{
  const r = [];
  said = []; logged = [];
  await load(bytes);
  r.push(s.add(2, 3), s.addu(4294967295, 1));
  try {{ s.add(1.5, 0); }} catch (e) {{ r.push(e.name, e.message); }}
  try {{ s.add("1", 0); }} catch (e) {{ r.push(e.name, e.message); }}
  r.push(s.big(2n ** 62n), s.big(2n ** 63n - 1n), s.bigu(2n ** 64n - 1n));
  try {{ s.big(2n ** 63n); }} catch (e) {{ r.push(e.name); }}
  r.push(s.big_back_of({{ value: -5n }}), s.invert(true), s.half(3));
  r.push(s.is_none(undefined), s.is_none(null), s.is_none(0));
  try {{ s.same(undefined); }} catch (e) {{ r.push(e.name, e.message); }}
  s.ubig_neg1();
  // text out
  for (let i = 0; i < corpus.length; i++) s.say_at(corpus[i][0], corpus[i][1]);
  const el = {{ textContent: "" }};
  s.set_text_at(el, corpus[0][0], corpus[0][1]);
  r.push(el.textContent);
  s.fmt_at({TAGS_AT} + 13, 5);
  // text in: code units and lossy UTF-8
  for (let k = 0; k < strs.length; k++) {{
    const n = s.units(strs[k]);
    r.push(n);
    for (let i = 0; i < n && i < {CAP}; i++) r.push(s.unit(i));
  }}
  r.push(s.units(5));
  r.push(s.lossy("a\ud800"), s.byte(0), s.byte(1), s.byte(2), s.byte(3));
  r.push(s.lossy(wide), s.lossy({{}}));
  // &[u8]: a copy
  s.bytes_at(corpus[1][0], 3);
  // DOM glue
  r.push(s.create_at({TAGS_AT}, 3).localName, s.find_at({TAGS_AT}, 3).localName);
  r.push(s.lookup_at({TAGS_AT}, 3), s.flag_of(), s.count_of({{ selectionStart: 42 }}));
  r.push(s.len_of({{ value: 7 }}));
  const kids = [];
  s.push7({{ appendChild(x) {{ kids.push(x); }} }});
  r.push(kids[0]);
  r.push(s.make(4));
  // a failing result check stops the instance, with a code
  try {{ s.count_of({{ selectionStart: 3.5 }}); }} catch (e) {{ r.push(e.code, e.message); }}
  try {{ s.add(1, 2); }} catch (e) {{ r.push(e.message); }}
  // a Module loads too; a trap and bad UTF-8 stop the instance
  await load(mod);
  r.push(s.add(40, 2));
  try {{ s.unit(40000); }} catch (e) {{ r.push(e instanceof WebAssembly.RuntimeError); }}
  await load(bytes);
  try {{ s.say_at({BAD_UTF8_AT}, 3); }} catch (e) {{ r.push(e.name); }}
  r.push(said, logged);
  // not returned: resolving the promise with an object looks up `then`
  out = r;
}}

await run();
const want = out;

// The hooks. They use only copies taken here.
const hits = [];
const HookError = Error, toStr = Object.prototype.toString, apply = Reflect.apply;
const dp = Object.defineProperty, gd = Object.getOwnPropertyDescriptor, del = Reflect.deleteProperty;
const WModule = WebAssembly.Module;
const saved = [];
function hook(name) {{
  return function () {{ hits.push(name); throw new HookError("hook called: " + name); }};
}}
function patch(obj, key, name, desc) {{
  saved.push([obj, key, gd(obj, key)]);
  dp(obj, key, desc || {{ configurable: true, writable: true, value: hook(name) }});
}}
function getter(name) {{
  return {{ configurable: true, get: hook(name), set: hook(name + " (set)") }};
}}
const TA = Object.getPrototypeOf(Uint8Array.prototype);
const AIP = Object.getPrototypeOf([][Symbol.iterator]());
function arm() {{
  patch(WebAssembly.Memory.prototype, "buffer", "", getter("Memory.prototype.buffer"));
  patch(WebAssembly.Memory.prototype, "grow", "Memory.prototype.grow");
  patch(WebAssembly.Instance.prototype, "exports", "", getter("Instance.prototype.exports"));
  patch(WebAssembly, "instantiate", "WebAssembly.instantiate");
  patch(WebAssembly, "compile", "WebAssembly.compile");
  patch(WebAssembly, "Instance", "WebAssembly.Instance");
  patch(WebAssembly, "Memory", "WebAssembly.Memory");
  patch(WebAssembly.Module, "exports", "WebAssembly.Module.exports");
  patch(TextDecoder.prototype, "decode", "TextDecoder.prototype.decode");
  patch(TextEncoder.prototype, "encodeInto", "TextEncoder.prototype.encodeInto");
  patch(TextEncoder.prototype, "encode", "TextEncoder.prototype.encode");
  patch(String.prototype, "charCodeAt", "String.prototype.charCodeAt");
  patch(String.prototype, "codePointAt", "String.prototype.codePointAt");
  patch(String, "fromCharCode", "String.fromCharCode");
  const ks = ["set", "subarray", "slice", "map", "filter", "fill", "copyWithin"];
  for (let i = 0; i < ks.length; i++) {{
    patch(TA, ks[i], "%TypedArray%.prototype." + ks[i]);
    patch(Uint8Array.prototype, ks[i], "Uint8Array.prototype." + ks[i]);
  }}
  patch(TA, "length", "", getter("%TypedArray%.prototype.length"));
  patch(TA, "buffer", "", getter("%TypedArray%.prototype.buffer"));
  patch(Uint8Array, "from", "Uint8Array.from");
  patch(Uint8Array, Symbol.species, "", getter("Uint8Array[Symbol.species]"));
  patch(Uint16Array, Symbol.species, "", getter("Uint16Array[Symbol.species]"));
  patch(Uint8Array.prototype, "constructor", "", getter("Uint8Array.prototype.constructor"));
  patch(Number, "isInteger", "Number.isInteger");
  patch(BigInt, "asIntN", "BigInt.asIntN");
  patch(BigInt, "asUintN", "BigInt.asUintN");
  patch(Reflect, "apply", "Reflect.apply");
  patch(Function.prototype, "call", "Function.prototype.call");
  patch(Function.prototype, "apply", "Function.prototype.apply");
  patch(Function.prototype, "bind", "Function.prototype.bind");
  patch(Object, "defineProperty", "Object.defineProperty");
  patch(Object, "getOwnPropertyDescriptor", "Object.getOwnPropertyDescriptor");
  patch(Promise.prototype, "then", "Promise.prototype.then");
  patch(AIP, "next", "%ArrayIteratorPrototype%.next");
  patch(Array.prototype, Symbol.iterator, "Array.prototype[Symbol.iterator]");
  patch(globalThis, "Uint8Array", "Uint8Array");
  patch(globalThis, "Uint16Array", "Uint16Array");
  patch(globalThis, "TextDecoder", "TextDecoder");
  patch(globalThis, "TextEncoder", "TextEncoder");
  // names looked up on ordinary objects: the import object, the result of
  // `instantiate`, a thrown error's `code`
  const os = ["instance", "exports", "memory", "js", "env"];
  for (let i = 0; i < os.length; i++) {{
    patch(Object.prototype, os[i], "", getter("Object.prototype." + os[i]));
  }}
  // the shim defines `code` on its errors; Node's own errors (the fatal
  // decoder's) assign it, so only an assignment to an `onuri:` error is a hit
  const startsWith = String.prototype.startsWith;
  patch(Object.prototype, "code", "", {{
    configurable: true,
    get() {{ return undefined; }},
    set(v) {{
      if (typeof this.message == "string" && apply(startsWith, this.message, ["onuri:"])) hits.push("code (set)");
      dp(this, "code", {{ value: v, writable: true, enumerable: true, configurable: true }});
    }},
  }});
  // `then` is looked up on whatever a promise resolves to. Here that may be
  // only the compiled `Module` (the promise of `compile`), which reveals no
  // instance; an instance, a `{{module, instance}}` or anything else is a hit.
  patch(Object.prototype, "then", "", {{
    configurable: true,
    get() {{
      if (this instanceof WModule) return undefined;
      hits.push("Object.prototype.then on " + apply(toStr, this, []));
      throw new HookError("hook called: then");
    }},
  }});
}}
function disarm() {{
  for (let i = saved.length - 1; i >= 0; i--) {{
    const d = saved[i];
    if (d[2]) dp(d[0], d[1], d[2]); else del(d[0], d[1]);
  }}
  saved.length = 0;
}}
let got, err;
arm();
try {{ await run(); got = out; }} catch (e) {{ err = e; }} finally {{ disarm(); }}
assert.deepEqual(hits, []);
assert.equal(err, undefined);
assert.deepEqual(got, want);
// the &[u8] copy owns its bytes
const copy = got.at(-1).at(-1)[1];
assert.ok(copy instanceof Uint8Array && copy.buffer.byteLength === 3);
assert.deepEqual([...copy], [0xed, 0x9a, 0x9f]);
// the run did what it says (the comparison above is not vacuous)
assert.ok(want.includes("onuri: js_result_range in import count"));
assert.equal(want.at(-2).length, {n_corpus});
info("DONE");
"#,
        n_corpus = CORPUS.len()
    );
    std::fs::write(dir.join("t.mjs"), js).unwrap();
    match common::run(&dir, "t.mjs") {
        None => common::skip("cg-wasm node shim_hostile"),
        Some(out) => {
            assert!(out.trim_end().ends_with("DONE"), "{out}");
            println!("cg-wasm node shim_hostile: PASS");
        }
    }
}

/// The shim's own guards beyond captured intrinsics (review of #120), each
/// in its own Node.js process because they change globals for good:
/// - V8 stack traces: with `Error.prepareStackTrace` set, `CallSite`s of
///   Wasm frames have no `this` and no function, both for a trap error and
///   for `Error.captureStackTrace` in page code run during an import; the
///   property cannot be redefined; a page that locked it first makes `load`
///   refuse.
/// - The loader's fallback for a refused `new WebAssembly.Instance`
///   (Chrome, modules over 8 MB on the main thread; forced here with a
///   proxy that throws `RangeError`): neither a getter on
///   `Object.prototype.then` nor one on `Promise.prototype.constructor` sees
///   the instance, and a `then` it cannot fix makes `load` refuse.
/// - `$el` with `Element` present: the getters captured at load decide, so
///   later patches are not called and a proxy or a look-alike is denied.
#[test]
fn stack_loader_and_element_guards() {
    let spec = full_spec();
    let m = full_module(&spec);
    let s = shim::generate(&spec).unwrap();
    let dir = common::work_dir("shim_guards");
    std::fs::write(dir.join("m.wasm"), m.encode().unwrap()).unwrap();
    std::fs::write(dir.join("shim.mjs"), &s.js).unwrap();
    let head = r#"import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
const bytes = readFileSync(new URL("m.wasm", import.meta.url));
const XHTML = "http://www.w3.org/1999/xhtml";
let nth = 0;
const fresh = () => import("./shim.mjs?" + ++nth);
const isInst = t => t instanceof WebAssembly.Instance;
"#;
    let scripts: [(&str, String); 12] = [
        (
            "stack.mjs",
            r#"
// control: without the shim's accessor V8 hands out the instance
{
  const { instance } = await WebAssembly.instantiate(bytes, { js: new Proxy({}, { get: () => () => 0 }) });
  const P = Error.prepareStackTrace;
  Error.prepareStackTrace = (e, cs) => cs;
  let st; try { instance.exports.unit(40000); } catch (e) { st = e.stack; }
  Error.prepareStackTrace = P;
  console.info("control (V8 leaks without the guard):", st.some(c => isInst(c.getThis())));
}
const s = await fresh();
let captured;
globalThis.document = {
  createTextNode(x) {
    // page code run during an import (route 2)
    const o = {};
    Error.captureStackTrace(o);
    captured = o.stack;
    return {};
  },
};
await s.default(bytes);
const page = (e, cs) => cs;
Error.prepareStackTrace = page;
// the page's function runs, with stand-ins for Wasm frames
s.say_at(0, 0);
assert.ok(Array.isArray(captured) && captured.length > 2);
const wasmFrames = cs => cs.filter(c => String(c.getFileName()).startsWith("wasm://"));
assert.ok(wasmFrames(captured).length >= 1, "a Wasm frame is on the stack");
for (const c of captured) {
  assert.ok(!isInst(c.getThis()), "route 2: no instance");
}
for (const c of wasmFrames(captured)) {
  assert.equal(c.getThis(), undefined);
  assert.equal(c.getFunction(), undefined);
  assert.ok(String(c.getFileName()).startsWith("wasm://")); // the other methods work
  assert.equal(typeof c.toString(), "string");
}
// route 1: a trap error, formatted after the fact
let st;
try { s.unit(40000); } catch (e) { st = e.stack; }
assert.ok(Array.isArray(st) && wasmFrames(st).length >= 1);
assert.ok(!st.some(c => isInst(c.getThis())), "route 1: no instance");
// the accessor stays
assert.throws(() => Object.defineProperty(Error, "prepareStackTrace", { value: page }), TypeError);
assert.equal(Reflect.deleteProperty(Error, "prepareStackTrace"), false);
// unset: the default string
Error.prepareStackTrace = undefined;
assert.equal(typeof new Error("x").stack, "string");
// A: save/restore (depd, Express) does not recurse: the getter hands out
// a wrapper of the page's function and the setter maps it back
const U = function U(e, cs) { return "U:" + cs.length; };
Error.prepareStackTrace = U;
const prev = Error.prepareStackTrace;
assert.notEqual(prev, U);
Error.prepareStackTrace = (e, cs) => cs;
{ const o = {}; Error.captureStackTrace(o); assert.ok(Array.isArray(o.stack)); }
Error.prepareStackTrace = prev;
assert.match(new Error("x").stack, /^U:\d+$/);
Error.prepareStackTrace = Error.prepareStackTrace; // a wrapper of a wrapper is still U
assert.match(new Error("x").stack, /^U:\d+$/);
// B: source-map-support's install() and cloneCallSite, then depd's getStack
// with save/restore, during an import and outside
const clones = [];
function CallSiteToString() { return this.getFileName() + ":" + this.getLineNumber(); }
function cloneCallSite(frame) {
  const object = {};
  Object.getOwnPropertyNames(Object.getPrototypeOf(frame)).forEach(name => {
    object[name] = /^(?:is|get)/.test(name) ? function () { return frame[name].call(frame); } : frame[name];
  });
  object.toString = CallSiteToString;
  clones.push(object);
  return object;
}
Error.prepareStackTrace = function prepareStackTrace(error, stack) {
  return error + stack.map(f => "\n    at " + cloneCallSite(f)).join("");
};
function getStack() {
  const limit = Error.stackTraceLimit, obj = {}, prep = Error.prepareStackTrace;
  Error.prepareStackTrace = (o, st) => st;
  Error.stackTraceLimit = Math.max(10, limit);
  Error.captureStackTrace(obj, getStack);
  const st = obj.stack.slice(1);
  Error.prepareStackTrace = prep;
  Error.stackTraceLimit = limit;
  return st;
}
let depdStack;
globalThis.document.createTextNode = () => { depdStack = getStack(); return {}; };
const s3 = await fresh(); // the trap above stopped the first instance
await s3.default(bytes);
s3.say_at(0, 0);
assert.ok(depdStack.some(c => String(c.getFileName()).startsWith("wasm://")));
assert.ok(!depdStack.some(c => isInst(c.getThis())));
getStack();
let trap;
try { s3.unit(40000); } catch (e) { trap = e.stack; }
assert.match(trap, /^RuntimeError: .*\n {4}at /);
assert.ok(trap.includes("wasm://"), trap);
const wasmClones = clones.filter(c => String(c.getFileName()).startsWith("wasm://"));
assert.ok(wasmClones.length >= 1);
for (const c of clones) assert.ok(!isInst(c.getThis()));
for (const c of wasmClones) assert.equal(c.getFunction(), undefined);
assert.match(new Error("y").stack, /^Error: y\n {4}at /);
Error.prepareStackTrace = undefined;
// a second shim copy in the same realm recognises the accessor and loads
const s2 = await fresh();
await s2.default(bytes);
assert.equal(s2.add(1, 2), 3);
console.info("DONE");
"#
            .to_string(),
        ),
        (
            "locked_fn.mjs",
            r#"
// locked before the shim with a function: the leak would be open
Object.defineProperty(Error, "prepareStackTrace", { value: (e, cs) => cs, writable: false, configurable: false });
const s = await fresh();
await assert.rejects(s.default(bytes), { message: "onuri: stack unguarded" });
console.info("DONE");
"#
            .to_string(),
        ),
        (
            "locked_safe.mjs",
            r#"
// E: locked before the shim with no function (SES-style): V8 formats
// strings only, so the shim loads
Object.defineProperty(Error, "prepareStackTrace", { value: undefined, writable: false, configurable: false });
const s = await fresh();
await s.default(bytes);
let st;
try { s.unit(40000); } catch (e) { st = e.stack; }
assert.equal(typeof st, "string");
console.info("DONE");
"#
            .to_string(),
        ),
        (
            "frozen.mjs",
            r#"
// A frozen Error without the property is not enough: V8 looks the property
// up through Function.prototype and Object.prototype, which page code could
// still extend. The shim refuses.
delete Error.prepareStackTrace;
Object.freeze(Error);
const s = await fresh();
await assert.rejects(s.default(bytes), { message: "onuri: stack unguarded" });
console.info("DONE");
"#
            .to_string(),
        ),
        (
            "lockdown.mjs",
            r#"
// E: SES-style lockdown, the whole lookup chain frozen without the
// property: nothing can install a formatter, the shim loads
delete Error.prepareStackTrace;
Object.freeze(Error);
Object.freeze(Function.prototype);
Object.freeze(Object.prototype);
const s = await fresh();
await s.default(bytes);
let st;
try { s.unit(40000); } catch (e) { st = e.stack; }
assert.equal(typeof st, "string");
console.info("DONE");
"#
            .to_string(),
        ),
        (
            "subclass.mjs",
            r#"
// C: the guard is on the intrinsic %Error%; page code that replaced the
// global Error with a subclass before the shim (zone.js style) still sets
// the guarded property through the inherited accessor
const NativeError = Error;
globalThis.Error = class AppError extends NativeError {};
const s = await fresh();
await s.default(bytes);
assert.equal(Object.getOwnPropertyDescriptor(NativeError, "prepareStackTrace").configurable, false);
Error.prepareStackTrace = (e, cs) => cs;
assert.ok(!Object.hasOwn(Error, "prepareStackTrace"));
let st;
try { s.unit(40000); } catch (e) { st = e.stack; }
assert.ok(Array.isArray(st) && st.length > 0);
assert.ok(!st.some(c => isInst(c.getThis())));
console.info("DONE");
"#
            .to_string(),
        ),
        (
            "replaced.mjs",
            r#"
// C: Node.js formats with the global Error's own prepareStackTrace. One set
// up before the shim that hands back something other than CallSites leaves
// the shim nothing to capture, so it refuses. (One that returns a string
// looks like an engine without the CallSite API, which needs no guard, and
// is the documented Node.js limit.)
globalThis.Error = function NotError() {};
globalThis.Error.prepareStackTrace = (e, cs) => [{}];
const s = await fresh();
await assert.rejects(s.default(bytes), { message: "onuri: stack unguarded" });
console.info("DONE");
"#
            .to_string(),
        ),
        (
            "fallback_accessor.mjs",
            r#"
// D: a configurable accessor `then` there before is replaced by a
// non-writable, non-configurable `undefined`
WebAssembly.Instance = new Proxy(WebAssembly.Instance, {
  construct() { throw new RangeError("too large"); },
});
const proto = WebAssembly.Instance.prototype;
Object.defineProperty(proto, "then", { configurable: true, get() { return undefined; } });
const s = await fresh();
await s.default(bytes);
assert.deepEqual(Object.getOwnPropertyDescriptor(proto, "then"),
  { value: undefined, writable: false, enumerable: false, configurable: false });
assert.equal(s.add(2, 3), 5);
console.info("DONE");
"#
            .to_string(),
        ),
        (
            "fallback.mjs",
            r#"
const RealInstance = WebAssembly.Instance;
let refused = 0;
WebAssembly.Instance = new Proxy(RealInstance, {
  construct() {
    refused++;
    throw new RangeError("WebAssembly.Instance is disallowed on the main thread, if the buffer size is larger than 8MB.");
  },
});
const copies = [await fresh(), await fresh()];
// installed after the shim loaded: the two routes to an instance promise
const hits = [];
const realThen = Promise.prototype.then;
let inHook = false;
const leaky = v => isInst(v) || (v !== null && typeof v == "object" && Object.hasOwn(v, "instance"));
Object.defineProperty(Object.prototype, "then", {
  configurable: true,
  get() { if (leaky(this)) hits.push("Object.prototype.then"); return undefined; },
});
Object.defineProperty(Promise.prototype, "constructor", {
  configurable: true,
  get() {
    // `then` reads `constructor` too: one level only
    if (!inHook) {
      inHook = true;
      try { Reflect.apply(realThen, this, [v => { if (leaky(v)) hits.push("Promise.prototype.constructor"); }, () => {}]); }
      finally { inHook = false; }
    }
    return Promise;
  },
});
await copies[0].default(bytes);
await copies[1].default(new WebAssembly.Module(bytes));
delete Object.prototype.then;
Object.defineProperty(Promise.prototype, "constructor", { value: Promise, writable: true, configurable: true });
assert.equal(refused, 2);
assert.deepEqual(hits, []);
assert.equal(copies[0].add(2, 3), 5);
assert.equal(copies[1].add(2, 3), 5);
assert.deepEqual(Object.getOwnPropertyDescriptor(RealInstance.prototype, "then"),
  { value: undefined, writable: false, enumerable: false, configurable: false });
console.info("DONE");
"#
            .to_string(),
        ),
        (
            "fallback_refused.mjs",
            r#"
WebAssembly.Instance = new Proxy(WebAssembly.Instance, {
  construct() { throw new RangeError("too large"); },
});
Object.defineProperty(WebAssembly.Instance.prototype, "then", { value() {}, configurable: false });
const s = await fresh();
await assert.rejects(s.default(bytes), TypeError);
assert.throws(() => s.add(1, 2));
console.info("DONE");
"#
            .to_string(),
        ),
        (
            "element.mjs",
            r#"
globalThis.Element = class Element {
  #n; #l;
  constructor(n, l) { this.#n = n; this.#l = l; }
  get namespaceURI() { return this.#n; }
  get localName() { return this.#l; }
};
let found;
globalThis.document = {
  createElement: t => new Element(XHTML, t),
  getElementById: () => found,
};
const copies = [];
for (let i = 0; i < 5; i++) copies.push(await fresh());
// patched after load: never called
const hits = [];
for (const k of ["namespaceURI", "localName"]) {
  Object.defineProperty(Element.prototype, k, { configurable: true, get() { hits.push(k); return k == "localName" ? "div" : XHTML; } });
}
let s = copies[0];
await s.default(bytes);
assert.equal(s.create_at(TAGS_AT, 3) instanceof Element, true);
found = new Element(XHTML, "span");
assert.equal(s.find_at(TAGS_AT, 3), found);
found = undefined;
assert.equal(s.find_at(TAGS_AT, 3), null);
const fakes = [
  { namespaceURI: XHTML, localName: "div" },  // a look-alike
  new Proxy(new Element(XHTML, "div"), {}),   // a proxy: the brand check fails
  new Element(XHTML, "script"),
  new Element(null, "div"),
];
for (let i = 0; i < fakes.length; i++) {
  s = copies[i + 1];
  await s.default(bytes);
  found = fakes[i];
  assert.throws(() => s.find_at(TAGS_AT, 3), { code: "js_denied_element" }, String(i));
}
assert.deepEqual(hits, []);
console.info("DONE");
"#
            .replace("TAGS_AT", &TAGS_AT.to_string()),
        ),
        (
            "reentrant.mjs",
            r#"
// a load started during an import (the instance is running) is refused,
// and the dead flag stays set
const s = await fresh();
let again;
globalThis.document = { createTextNode() { again = s.default(bytes); return {}; } };
await s.default(bytes);
s.say_at(0, 0);
await assert.rejects(again, { message: "onuri: load runs once" });
assert.throws(() => s.unit(40000), WebAssembly.RuntimeError);
await assert.rejects(s.default(bytes), { message: "onuri: load runs once" });
assert.throws(() => s.add(1, 1), { message: "onuri: instance stopped" });
console.info("DONE");
"#
            .to_string(),
        ),
    ];
    for (name, body) in &scripts {
        std::fs::write(dir.join(name), format!("{head}{body}")).unwrap();
        match common::run(&dir, name) {
            None => {
                common::skip("cg-wasm node shim_guards");
                return;
            }
            Some(out) => {
                assert!(out.trim_end().ends_with("DONE"), "{name}: {out}");
                print!("{name}: {out}");
            }
        }
    }
    println!("cg-wasm node shim_guards: PASS");
}

/// Writes what `tests/browser/run.sh` serves: the shim and module of
/// [`full_spec`] and a copy of the module over 8 MB (a custom section), so
/// Chrome refuses to instantiate it synchronously on the main thread.
/// Manual only: `ONURI_BROWSER_OUT=dir cargo test -p cg-wasm --test shim
/// browser_fixture -- --ignored`.
#[test]
#[ignore = "writes the fixture of tests/browser/run.sh"]
fn browser_fixture() {
    let Some(out) = std::env::var_os("ONURI_BROWSER_OUT") else {
        return;
    };
    let out = std::path::PathBuf::from(out);
    let spec = full_spec();
    let bytes = full_module(&spec).encode().unwrap();
    std::fs::write(out.join("shim.mjs"), shim::generate(&spec).unwrap().js).unwrap();
    std::fs::write(out.join("m.wasm"), &bytes).unwrap();
    // a custom section "x" with 9 MiB of zeros
    let payload = 9 << 20;
    let mut big = bytes;
    big.push(0);
    let mut size = payload + 2;
    loop {
        let b = (size & 0x7f) as u8;
        size >>= 7;
        if size == 0 {
            big.push(b);
            break;
        }
        big.push(b | 0x80);
    }
    big.extend_from_slice(&[1, b'x']);
    big.resize(big.len() + payload, 0);
    std::fs::write(out.join("big.wasm"), big).unwrap();
}
