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

/// L1's boundary as RFC-0011 would declare it, minus the listener
/// (scheduling is not generated yet): create and find elements, append,
/// set text; `init`, `on_event` and the `i64` `clicks`.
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
            matches!(k, ShimKind::Glue | ShimKind::Text | ShimKind::Scheduling),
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
        "shim bytes: trivial (add) {}, L1-like {}, full test spec {}",
        t.js.len(),
        l1.js.len(),
        full.js.len()
    );
    // W8 / criterion 2e: L1's shim is at most 4 KiB
    assert!(
        t.js.len() <= 4096 && l1.js.len() <= 4096,
        "{} {}",
        t.js.len(),
        l1.js.len()
    );
    // unused pieces are not emitted
    assert!(
        !t.js.contains("TextDecoder") && !t.js.contains("$M"),
        "{}",
        t.js
    );
    assert!(
        l1.js
            .contains("TextDecoder(\"utf-8\",{fatal:true,ignoreBOM:true})")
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

#[test]
fn markup_and_code_paths_are_rejected() {
    let bad_paths = [
        call("document.write"),
        call("eval"),
        call("Function"),
        call("document.body.constructor.constructor"),
        call("setTimeout"),
        JsOp::Set("innerHTML".into()),
        JsOp::Set("outerHTML".into()),
        JsOp::Method("insertAdjacentHTML".into()),
        JsOp::Method("setHTMLUnsafe".into()),
        JsOp::Method("write".into()),
        // not identifiers joined by `.`
        call("document[\"body\"]"),
        call("a..b"),
        call("a.b()"),
        call("new new X"),
        call(""),
        JsOp::Method("a.b".into()),
        JsOp::Get("new X".into()),
    ];
    for op in bad_paths {
        let spec = ShimSpec {
            imports: vec![import("f", op.clone(), &[Val(Handle), Str], None)],
            ..ShimSpec::default()
        };
        assert!(shim::generate(&spec).is_err(), "{op:?} accepted");
    }
    // a method or property needs a receiver handle first
    let spec = ShimSpec {
        imports: vec![import(
            "f",
            JsOp::Get("length".into()),
            &[Val(I32)],
            Some(U32),
        )],
        ..ShimSpec::default()
    };
    assert!(shim::generate(&spec).is_err());
    // export names must be plain identifiers: no `$` (internal names), no
    // reserved word, nothing to inject
    for n in ["$I", "default", "a-b", "x(){}", "", "await"] {
        let spec = ShimSpec {
            exports: vec![export(n, &[], None)],
            ..ShimSpec::default()
        };
        assert!(shim::generate(&spec).is_err(), "{n:?} accepted");
    }
    // import names are quoted, so any Wasm name is safe, but unique
    let spec = ShimSpec {
        imports: vec![import("read_units", call("f"), &[], None)],
        text_in: vec![TextIn::Units],
        ..ShimSpec::default()
    };
    assert!(shim::generate(&spec).is_err());
}

/// The spec of the Node.js test module.
fn full_spec() -> ShimSpec {
    ShimSpec {
        imports: vec![
            import("say", call("host.say"), &[Str], None),
            import("count", call("host.count"), &[Val(I32)], Some(I32)),
            import(
                "ubig",
                call("host.ubig"),
                &[Val(U64), Val(U32), Val(Bool)],
                None,
            ),
            import("big_back", call("host.big_back"), &[], Some(I64)),
            import(
                "push",
                JsOp::Method("push".into()),
                &[Val(Handle), Val(I32)],
                None,
            ),
            import("len", JsOp::Get("length".into()), &[Val(Handle)], Some(U32)),
            import(
                "set_text",
                JsOp::Set("textContent".into()),
                &[Val(Handle), Str],
                None,
            ),
            import("mk", call("new Uint8Array"), &[Val(U32)], Some(Handle)),
            import("flag", call("host.flag"), &[], Some(Bool)),
            import("bytes", call("host.bytes"), &[Bytes], None),
            import("find", call("host.find"), &[], Some(Handle)),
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
            export("say_at", &[("p", I32), ("n", I32)], None),
            export("count_of", &[("x", I32)], Some(I32)),
            export("ubig_neg1", &[], None),
            export("big_back_of", &[], Some(I64)),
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
            export("find_of", &[], Some(Handle)),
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
            "find_of" => forward("find"),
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
import load, * as s from "./shim.mjs";
const bytes = readFileSync(new URL("m.wasm", import.meta.url));
assert.ok(WebAssembly.validate(bytes));
const said = [], got = [];
let flagv = true, countv = null, findv = {{}}, bigv = 0n;
globalThis.host = {{
  say: t => said.push(t),
  count: x => countv ?? x * 2,
  ubig: (u64, u32, b) => got.push([u64, u32, b]),
  big_back: () => bigv,
  flag: () => flagv,
  bytes: b => got.push(b),
  find: () => findv,
}};
await load(bytes);
assert.deepEqual(said, []); // W2: loading calls nothing

// numbers: checked before Wasm runs, and the instance stays usable
assert.equal(s.add(2, 3), 5);
assert.throws(() => s.add(2 ** 31, 0), RangeError);
assert.throws(() => s.add(-(2 ** 31) - 1, 0), RangeError);
assert.throws(() => s.add(1.5, 0), RangeError);
assert.throws(() => s.add("1", 0), TypeError);
assert.throws(() => s.add(1n, 0), TypeError);
assert.throws(() => s.add(1), TypeError); // missing is undefined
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
assert.equal(s.same(undefined), undefined); // undefined is a value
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
assert.equal(s.units(undefined), -1);
assert.equal(s.units("x".repeat(100)), 100); // too long: the length, nothing copied

// text in, lossy (only when chosen in source): TextEncoder.encodeInto
assert.equal(s.lossy("a\ud800"), 4);
assert.deepEqual([0, 1, 2, 3].map(s.byte), [0x61, 0xef, 0xbf, 0xbd]);
assert.equal(s.lossy("한"), 3);
assert.equal(s.lossy("é".repeat(40)), 80); // needs 80 bytes, cap is {CAP}
assert.equal(s.lossy({{}}), -1);

// the four JS operations
const arr = [];
s.push7(arr);
assert.deepEqual(arr, [7]);
assert.equal(s.len_of("abc"), 3);
const el = {{ textContent: "" }};
s.set_text_at(el, corpus[0][0], corpus[0][1]);
assert.equal(el.textContent, "﻿한글");
const u8 = s.make(5);
assert.ok(u8 instanceof Uint8Array && u8.length === 5);
// arguments to JS: u64 and u32 unsigned, bool as boolean
s.ubig_neg1();
assert.deepEqual(got.pop(), [2n ** 64n - 1n, 4294967295, true]);
// &[u8]: a copy, not a view of memory
s.bytes_at(corpus[1][0], 3);
const copy = got.pop();
assert.ok(copy instanceof Uint8Array && copy.buffer.byteLength === 3);
assert.deepEqual([...copy], [0xed, 0x9a, 0x9f]); // "횟"

// import results: checked
assert.equal(s.count_of(21), 42);
assert.equal(s.flag_of(), true);
bigv = 2n ** 63n - 1n;
assert.equal(s.big_back_of(), 2n ** 63n - 1n);
assert.equal(s.find_of(), findv);

// a failing result check stops the instance; later calls throw
const stopped = {{ message: "onuri: instance stopped" }};
const cases = [
  ["count_of", () => {{ countv = 3.5; }}, "js_result_range"],
  ["count_of", () => {{ countv = 2 ** 32; }}, "js_result_range"],
  ["count_of", () => {{ countv = "1"; }}, "js_result_type"],
  ["flag_of", () => {{ flagv = 1; }}, "js_result_type"],
  ["big_back_of", () => {{ bigv = 1n << 64n; }}, "js_result_range"],
  ["big_back_of", () => {{ bigv = 5; }}, "js_result_type"],
  ["find_of", () => {{ findv = null; }}, "js_result_type"],
];
for (const [f, setup, code] of cases) {{
  await load(bytes);
  countv = null; flagv = true; findv = {{}}; bigv = 0n;
  setup();
  assert.throws(() => s[f](...(f === "count_of" ? [1] : [])), {{ code }});
  assert.throws(() => s.add(1, 2), stopped);
}}

// invalid UTF-8 going out: the fatal decoder throws, the instance stops
await load(bytes);
assert.throws(() => s.say_at({BAD_UTF8_AT}, 3), TypeError);
assert.throws(() => s.add(1, 2), stopped);

// a trap in Wasm stops the instance too
await load(bytes);
assert.throws(() => s.unit(40000), WebAssembly.RuntimeError);
assert.throws(() => s.add(1, 2), stopped);
// an exception thrown by JS inside an import does the same
await load(bytes);
globalThis.host.say = () => {{ throw new Error("boom"); }};
assert.throws(() => s.say_at(0, 0), {{ message: "boom" }});
assert.throws(() => s.add(1, 2), stopped);
console.log("DONE");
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
