//! The `externref` handle tables of RFC-0011 §4.6 (ADR-0021 decision 2)
//! through the generated shim on Node.js: the attack-list cases A1–A4, A7
//! and A8 (owned table full). The program is IR whose externs are bound
//! with `Options::bindings` (the form the frontend's typed handles will
//! produce); a handle is an `i32` in IR, a scoped slot or an owned handle.
//! Every case loads a fresh copy of the shim (a module URL with its own
//! query), so a stopped instance does not carry over. Prints
//! `cg-wasm node handles: PASS` when Node.js ran it.

mod common;

use cg_wasm::lower::{Binding, Options, lower};
use cg_wasm::shim::{ImportParam, JsOp, JsType, ShimExport, ShimImport, generate};

const PROGRAM: &str = r#"onuri.ir 0
extern fn @set_text(i32, ptr<u8, private>, u32) -> unit
extern fn @append(i32, i32) -> unit
extern fn @get_text(i32) -> i32
extern fn @kp(i32) -> i32
extern fn @gt(i32) -> i32
extern fn @rel(i32) -> unit
global @saved: i32 = 0

fn @mark(%s: i32) -> unit {
^entry:
    %b = stack.alloc [u8; 1]
    %z = const u32 0
    %p = elem.addr %b, %z
    %x = const u8 120
    store %p, %x
    %one = const u32 1
    call_extern @set_text(%s, %p, %one)
    ret
}

export("use_slot")
fn @use_slot(%s: i32) -> unit {
^entry:
    call @mark(%s)
    ret
}

export("echo")
fn @echo(%el: i32) -> i32 {
^entry:
    ret %el
}

export("outer")
fn @outer(%a: i32, %b: i32) -> unit {
^entry:
    call_extern @append(%a, %b)
    %g = global.addr @saved
    %s = load %g
    call @mark(%s)
    ret
}

export("inner")
fn @inner(%x: i32) -> unit {
^entry:
    %g = global.addr @saved
    store %g, %x
    ret
}

export("keep")
fn @keep(%x: i32) -> i32 {
^entry:
    %h = call_extern @kp(%x)
    ret %h
}

export("touch")
fn @touch(%h: i32) -> unit {
^entry:
    %s = call_extern @gt(%h)
    call @mark(%s)
    ret
}

export("drop")
fn @drop(%h: i32) -> unit {
^entry:
    call_extern @rel(%h)
    ret
}

export("opt")
fn @opt(%x: i32) -> bool {
^entry:
    %z = const i32 0
    %r = ne %x, %z
    ret %r
}

export("text_of")
fn @text_of(%el: i32) -> i32 {
^entry:
    %s = call_extern @get_text(%el)
    ret %s
}
"#;

fn imp(name: &str, op: JsOp, params: Vec<ImportParam>, result: Option<JsType>) -> Binding {
    Binding::Js(ShimImport {
        wasm_name: name.into(),
        op,
        params,
        result,
    })
}

fn exp(name: &str, params: &[JsType], result: Option<JsType>) -> ShimExport {
    ShimExport {
        name: name.into(),
        params: params
            .iter()
            .enumerate()
            .map(|(i, t)| (format!("p{i}"), *t))
            .collect(),
        result,
    }
}

fn options(owned_slots: u32) -> Options {
    use ImportParam::{Str, Val};
    use JsType::*;
    Options {
        bindings: vec![
            imp(
                "set_text",
                JsOp::Set("textContent".into()),
                vec![Val(Handle), Str],
                None,
            ),
            imp(
                "append",
                JsOp::Method("appendChild".into()),
                vec![Val(Handle), Val(Handle)],
                None,
            ),
            imp(
                "get_text",
                JsOp::Get("textContent".into()),
                vec![Val(Handle)],
                Some(Handle),
            ),
            Binding::Keep("kp".into()),
            Binding::Get("gt".into()),
            Binding::Release("rel".into()),
        ],
        exports: vec![
            exp("echo", &[Handle], Some(I32)),
            exp("outer", &[Handle, Handle], None),
            exp("inner", &[Handle], None),
            exp("keep", &[Handle], Some(I32)),
            exp("opt", &[OptHandle], Some(Bool)),
            exp("text_of", &[Handle], Some(I32)),
        ],
        owned_slots,
        test_exports: true,
        ..Options::default()
    }
}

/// The test host: elements of a fake DOM, an `Instance` hook that keeps the
/// instance (page code that ran before the shim is trusted; this is how
/// the test reads `$scoped`), and one case per function.
const SCRIPT: &str = r#"
import {readFileSync} from "node:fs";
const bytes = readFileSync(new URL("m.wasm", import.meta.url));
const RealI = WebAssembly.Instance;
let inst;
WebAssembly.Instance = function (m, i) { inst = new RealI(m, i); return inst; };
WebAssembly.Instance.prototype = RealI.prototype;
class El {
  constructor(n) { this.n = n; this.text = ""; this.kids = []; }
  get textContent() { return this.hook ? this.hook() : this.text; }
  set textContent(s) { this.text = s; }
  appendChild(c) { this.kids.push(c); if (this.onAppend) this.onAppend(c); return c; }
}
let n = 0;
async function fresh() {
  inst = undefined;
  const shim = await import(new URL("shim.mjs?" + n++, import.meta.url));
  await shim.default(bytes);
  return shim;
}
const results = [];
async function stops(name, f, code) {
  const s = await fresh();
  let got = "no error";
  try { await f(s); } catch (e) { got = e.code || (e instanceof WebAssembly.RuntimeError ? "trap:" + (/wasm-function\[(\d+)\]/.exec(e.stack) || [])[1] : e.constructor.name); }
  let dead = false;
  try { s.opt(null); } catch (e) { dead = /instance stopped/.test(e.message); }
  results.push(`${name}\t${got}\t${dead}`);
}
async function ok(name, f) {
  const s = await fresh();
  let r;
  try { r = await f(s); } catch (e) { r = "threw " + (e.code || e.constructor.name) + ": " + e.message; }
  results.push(`${name}\t${r}`);
}

// A1: forged scoped slots (nothing is in the scope: the top is 1)
await stops("forge_slot_0", s => s.use_slot(0));
await stops("forge_slot_1", s => s.use_slot(1));
await stops("forge_slot_big", s => s.use_slot(65537));
await stops("forge_slot_neg", s => s.use_slot(-1));
// A1: an owned handle used as a scoped slot, and a scoped slot as an owned handle
await stops("owned_as_scoped", s => { const h = s.keep(new El(1)); s.use_slot(h); });
await stops("scoped_as_owned", s => { s.touch(s.echo(new El(1))); });
await stops("forge_owned_0", s => s.touch(0));
await stops("forge_owned_big", s => s.touch(12345));
await stops("forge_owned_neg", s => s.touch(-1));
await stops("forge_owned_even_gen", s => { s.keep(new El(1)); s.touch((2 << 16) | 1); });
// an owned handle works, also in a later entry
await ok("owned_ok", s => { const e = new El(1); const h = s.keep(e); s.touch(h); return `${h}:${e.text}`; });
// A2: use after release, release twice
await stops("use_after_release", s => { const h = s.keep(new El(1)); s.drop(h); s.touch(h); });
await stops("double_release", s => { const h = s.keep(new El(1)); s.drop(h); s.drop(h); });
// A3: the slot is reused with a new generation; the old handle still stops
await ok("reuse", s => {
  const a = new El(1), b = new El(2);
  const h1 = s.keep(a); s.drop(h1); const h2 = s.keep(b);
  const same = (h1 & 0xffff) === (h2 & 0xffff);
  s.touch(h2);
  let old = "no error";
  try { s.touch(h1); } catch (e) { old = e instanceof WebAssembly.RuntimeError ? "trap" : String(e); }
  return `${same}:${h1 !== h2}:${b.text}:${a.text}:${old}`;
});
// A4: a nested entry's slots are nulled when it returns; its slot, kept in
// a global, is out of the outer scope
await stops("stale_nested_slot", s => {
  const a = new El(1), b = new El(2);
  a.onAppend = c => {
    s.inner(new El(3));
    const t = inst.exports.$scoped;
    if (t.get(1) !== a || t.get(2) !== b) throw new Error("outer slots changed");
    if (t.get(3) !== null) throw new Error("nested slot not nulled");
  };
  s.outer(a, b);
});
// a whole entry: on return every slot it used is null again
await ok("scope_reset", s => {
  const t = inst.exports.$scoped;
  const r = s.echo(new El(1));
  return `${r}:${t.get(1)}`;
});
// A7: null and undefined handles
await ok("null_param", s => { try { s.echo(null); return "no error"; } catch (e) { return e.constructor.name; } });
await ok("undefined_param", s => { try { s.echo(undefined); return "no error"; } catch (e) { return e.constructor.name; } });
await ok("opt_none", s => `${s.opt(null)}:${s.opt(undefined)}:${s.opt(0)}:${s.opt(new El(1))}`);
await stops("null_result", s => { const e = new El(1); e.hook = () => null; s.text_of(e); });
await stops("undefined_result", s => { const e = new El(1); e.hook = () => undefined; s.text_of(e); });
await ok("result_ok", s => s.text_of(new El(1)));
// A8: one more owned handle than the table holds
await stops("owned_full", s => { for (let i = 0; i < 5; i++) s.keep(new El(i)); });
await ok("owned_fits", s => { for (let i = 0; i < 4; i++) s.keep(new El(i)); return "fits"; });
for (const r of results) console.log("R " + r);
console.log("DONE");
"#;

#[test]
fn handle_tables_on_node() {
    let m = onuri_interp::parse::parse(PROGRAM).unwrap();
    let l = lower(&m, &options(4)).unwrap();
    let spec = l.shim_spec(&[]).unwrap();
    let shim = generate(&spec).unwrap();
    let dir = common::work_dir("handles");
    std::fs::write(dir.join("m.wasm"), &l.wasm).unwrap();
    std::fs::write(dir.join("shim.mjs"), &shim.js).unwrap();
    std::fs::write(dir.join("t.mjs"), SCRIPT).unwrap();
    let Some(out) = common::run(&dir, "t.mjs") else {
        common::skip("cg-wasm node handles");
        return;
    };
    assert!(out.trim_end().ends_with("DONE"), "{out}");
    let trap = |kind: &str| {
        let (idx, _) = l
            .traps
            .iter()
            .find(|(_, k)| *k == kind)
            .unwrap_or_else(|| panic!("no {kind} stub"));
        format!("trap:{idx}")
    };
    let bad = trap("js_bad_handle");
    let full = trap("js_table_full");
    let rows: Vec<(&str, &str)> = out
        .lines()
        .filter_map(|l| l.strip_prefix("R "))
        .map(|l| l.split_once('\t').unwrap())
        .collect();
    let row = |n: &str| {
        rows.iter()
            .find(|(k, _)| *k == n)
            .unwrap_or_else(|| panic!("no case {n}\n{out}"))
            .1
    };
    let stopped = |n: &str, want: &str| {
        assert_eq!(row(n), format!("{want}\ttrue"), "{n}\n{out}");
    };
    for n in [
        "forge_slot_0",
        "forge_slot_1",
        "forge_slot_big",
        "forge_slot_neg",
        "owned_as_scoped",
        "scoped_as_owned",
        "forge_owned_0",
        "forge_owned_big",
        "forge_owned_neg",
        "forge_owned_even_gen",
        "use_after_release",
        "double_release",
        "stale_nested_slot",
    ] {
        stopped(n, &bad);
    }
    // the first owned handle: slot 1, generation 1
    assert_eq!(row("owned_ok"), format!("{}:x", (1 << 16) | 1));
    assert_eq!(row("reuse"), "true:true:x::trap");
    assert_eq!(row("scope_reset"), "1:null");
    assert_eq!(row("null_param"), "TypeError");
    assert_eq!(row("undefined_param"), "TypeError");
    assert_eq!(row("opt_none"), "false:false:true:true");
    stopped("null_result", "js_result_type");
    stopped("undefined_result", "js_result_type");
    // the element in slot 1, its text in slot 2
    assert_eq!(row("result_ok"), "2");
    stopped("owned_full", &full);
    assert_eq!(row("owned_fits"), "fits");
    println!("cg-wasm node handles: PASS");
}

/// Bindings are checked against the IR signature: a handle must be a
/// 32-bit integer, a text-in helper `(handle, ptr, u32) -> i32`.
#[test]
fn bindings_must_fit_the_ir() {
    let m = onuri_interp::parse::parse(PROGRAM).unwrap();
    let mut o = options(8);
    o.bindings[2] = imp(
        "get_text",
        JsOp::Get("textContent".into()),
        vec![ImportParam::Val(JsType::Handle)],
        Some(JsType::I64),
    );
    let e = lower(&m, &o).unwrap_err();
    assert!(e.msg.contains("get_text"), "{e:?}");
    let mut o = options(8);
    o.exports[0] = exp("echo", &[JsType::Handle], Some(JsType::I64));
    let e = lower(&m, &o).unwrap_err();
    assert!(e.msg.contains("echo"), "{e:?}");
    let mut o = options(8);
    o.owned_slots = 65537;
    assert!(lower(&m, &o).is_err());
}

/// Without bindings that use them, no handle table is placed (W8): the
/// table helpers and their traps are not in the module.
#[test]
fn tables_only_when_used() {
    let src = "onuri.ir 0\nexport(\"f\")\nfn @f(%x: i32) -> i32 {\n^entry:\n    ret %x\n}\n";
    let m = onuri_interp::parse::parse(src).unwrap();
    let l = lower(&m, &Options::default()).unwrap();
    assert!(l.traps.is_empty());
    assert!(l.wasm.len() < 64, "{} bytes", l.wasm.len());
}

/// A listener (scheduling): its closure calls the export with the
/// arguments the program fixed, ignoring `this` and the event; an event
/// type outside `allow::EVENTS` (program text) stops the instance
/// (`js_denied_event`, W9).
#[test]
fn listener_calls_the_export_and_checks_the_type() {
    let src = r#"onuri.ir 0
extern fn @listen(i32, ptr<u8, private>, u32, i32, u32) -> unit
global @seen: u32 = 0

export("on")
fn @on(%el: i32, %first32: u32) -> unit {
^entry:
    %first = trunc.u8 %first32
    %b = stack.alloc [u8; 5]
    %i0 = const u32 0
    %i1 = const u32 1
    %i2 = const u32 2
    %i3 = const u32 3
    %i4 = const u32 4
    %p0 = elem.addr %b, %i0
    store %p0, %first
    %p1 = elem.addr %b, %i1
    %l = const u8 108
    store %p1, %l
    %p2 = elem.addr %b, %i2
    %c = const u8 105
    store %p2, %c
    %p3 = elem.addr %b, %i3
    %cc = const u8 99
    store %p3, %cc
    %p4 = elem.addr %b, %i4
    %k = const u8 107
    store %p4, %k
    %n = const u32 5
    %node = const i32 7
    %kind = const u32 41
    call_extern @listen(%el, %p0, %n, %node, %kind)
    ret
}

export("on_event")
fn @on_event(%node: i32, %kind: u32) -> unit {
^entry:
    %g = global.addr @seen
    %n = zext.u32 %node
    %s = add.wrap %n, %kind
    store %g, %s
    ret
}

export("got")
fn @got() -> u32 {
^entry:
    %g = global.addr @seen
    %v = load %g
    ret %v
}
"#;
    use ImportParam::{Str, Val};
    use JsType::*;
    let m = onuri_interp::parse::parse(src).unwrap();
    let o = Options {
        bindings: vec![imp(
            "listen",
            JsOp::Listen("on_event".into()),
            vec![Val(Handle), Str, Val(I32), Val(U32)],
            None,
        )],
        exports: vec![exp("on", &[Handle, U32], None)],
        ..Options::default()
    };
    let l = lower(&m, &o).unwrap();
    let shim = generate(&l.shim_spec(&[]).unwrap()).unwrap();
    let dir = common::work_dir("handles_listen");
    std::fs::write(dir.join("m.wasm"), &l.wasm).unwrap();
    std::fs::write(dir.join("shim.mjs"), &shim.js).unwrap();
    std::fs::write(
        dir.join("t.mjs"),
        r#"
import {readFileSync} from "node:fs";
const bytes = readFileSync(new URL("m.wasm", import.meta.url));
const el = { ls: {}, addEventListener(t, f) { this.ls[t] = f; } };
let s = await import(new URL("shim.mjs?a", import.meta.url));
await s.default(bytes);
s.on(el, 99);
const types = Object.keys(el.ls).join(",");
el.ls.click.call({}, {target: 1});
console.log("A " + types + " " + s.got());
s = await import(new URL("shim.mjs?b", import.meta.url));
await s.default(bytes);
let code = "none";
try { s.on(el, 120); } catch (e) { code = e.code; }
console.log("B " + code);
console.log("DONE");
"#,
    )
    .unwrap();
    let Some(out) = common::run(&dir, "t.mjs") else {
        return;
    };
    assert!(out.contains("A click 48"), "{out}");
    assert!(out.contains("B js_denied_event"), "{out}");
}
