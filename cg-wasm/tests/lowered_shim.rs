//! A lowered module through the generated JS shim (ADR-0019): the imports
//! the lowering emits are bound with `Lowered::shim_spec`, the shim is
//! generated from that spec unchanged, and on Node.js the exports run
//! through the glue (argument checks, `i64` as `BigInt`), an import reaches
//! JS, and a trap stops the instance (the shim's trap path). Prints
//! `cg-wasm node lowered_shim: PASS` when Node.js ran it.

mod common;

use cg_wasm::lower::{Options, UNSUPPORTED, lower};
use cg_wasm::shim::{ImportParam, JsOp, JsType, ShimImport, generate};

const PROGRAM: &str = r#"onuri.ir 0
extern fn @log(i32) -> unit
global @sum: i64 = 0

export("add")
fn @add(%a: i32, %b: i32) -> i32 {
^entry:
    %s = add.trap %a, %b
    call_extern @log(%s)
    %p = global.addr @sum
    %t = load %p
    %w = sext.i64 %s
    %n = add.wrap %t, %w
    store %p, %n
    ret %s
}

export("total")
fn @total() -> i64 {
^entry:
    %p = global.addr @sum
    %t = load %p
    ret %t
}
"#;

fn log_binding() -> ShimImport {
    ShimImport {
        wasm_name: "log".into(),
        op: JsOp::Call("console.log".into()),
        params: vec![ImportParam::Val(JsType::I32)],
        result: None,
    }
}

const SCRIPT: &str = r#"
import {readFileSync} from "node:fs";
const seen = [];
const out = s => process.stdout.write(s + "\n");
globalThis.console.log = (...a) => { seen.push(a.join(" ")); };
const shim = await import(new URL("shim.mjs", import.meta.url));
await shim.default(readFileSync(new URL("m.wasm", import.meta.url)));
const r = shim.add(2, 3);
if (r !== 5) throw new Error("add gave " + r);
if (shim.total() !== 5n) throw new Error("total is not 5n");
try { shim.add(1.5, 1); throw new Error("no TypeError"); } catch (e) { if (!(e instanceof RangeError || e instanceof TypeError)) throw e; }
let trapped = false;
try { shim.add(2147483647, 1); } catch (e) { trapped = e instanceof WebAssembly.RuntimeError; }
if (!trapped) throw new Error("overflow did not trap");
let stopped = false;
try { shim.total(); } catch (e) { stopped = /instance stopped/.test(e.message); }
if (!stopped) throw new Error("the instance did not stop after the trap");
out("LOG " + JSON.stringify(seen));
out("DONE");
"#;

#[test]
fn lowered_module_through_the_shim() {
    let m = onuri_interp::parse::parse(PROGRAM).unwrap();
    let l = lower(&m, &Options::default()).unwrap();
    let spec = l.shim_spec(&[log_binding()]).unwrap();
    let shim = generate(&spec).unwrap();
    let dir = common::work_dir("lowered_shim");
    std::fs::write(dir.join("m.wasm"), &l.wasm).unwrap();
    std::fs::write(dir.join("shim.mjs"), &shim.js).unwrap();
    std::fs::write(dir.join("t.mjs"), SCRIPT).unwrap();
    let Some(out) = common::run(&dir, "t.mjs") else {
        common::skip("cg-wasm node lowered_shim");
        return;
    };
    assert!(out.trim_end().ends_with("DONE"), "{out}");
    // The glue passes "%s" first, so the program's value is never a format.
    assert!(out.contains(r#"LOG ["%s 5"]"#), "{out}");
    println!("cg-wasm node lowered_shim: PASS");
}

#[test]
fn shim_spec_checks_the_bindings() {
    let m = onuri_interp::parse::parse(PROGRAM).unwrap();
    let l = lower(&m, &Options::default()).unwrap();
    assert!(l.shim_spec(&[]).is_err(), "an unbound import");
    let mut wrong = log_binding();
    wrong.params = vec![ImportParam::Val(JsType::I64)];
    assert!(l.shim_spec(&[wrong]).is_err(), "a binding of another type");
    let mut extra = log_binding();
    extra.wasm_name = "other".into();
    assert!(
        l.shim_spec(&[log_binding(), extra]).is_err(),
        "a binding of no import"
    );
    let spec = l.shim_spec(&[log_binding()]).unwrap();
    let ex: Vec<(&str, Option<JsType>)> = spec
        .exports
        .iter()
        .map(|e| (e.name.as_str(), e.result))
        .collect();
    assert_eq!(
        ex,
        [("add", Some(JsType::I32)), ("total", Some(JsType::I64))]
    );
}

fn rejected(src: &str) -> String {
    let m = onuri_interp::parse::parse(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    match lower(&m, &Options::default()) {
        Ok(_) => panic!("lowered:\n{src}"),
        Err(d) => {
            assert_eq!(d.kind, UNSUPPORTED, "{}", d.to_json());
            d.msg
        }
    }
}

/// Outside the subset: rejected with `unsupported_wasm`, never lowered.
#[test]
fn outside_the_subset_is_rejected() {
    // heap.* is lowered since ADR-0021; func.addr is not
    let addr = "onuri.ir 0\nexport(\"f\")\nfn @f() -> u64 {\n^entry:\n    %a = func.addr @f\n    ret %a\n}\n";
    assert!(rejected(addr).contains("func.addr"));
    let narrow = "onuri.ir 0\nextern fn @f(u8) -> unit\nentry\nfn @main() -> unit {\n^entry:\n    %x = const u8 1\n    call_extern @f(%x)\n    ret\n}\n";
    assert!(rejected(narrow).contains("8- or 16-bit"));
    let ptr_export = "onuri.ir 0\nglobal @g: u32 = 0\nexport(\"f\")\nfn @f(%p: ptr<u32, private>) -> unit {\n^entry:\n    ret\n}\n";
    assert!(rejected(ptr_export).contains("pointer"));
    let narrow_export =
        "onuri.ir 0\nexport(\"f\")\nfn @f(%x: i16) -> i16 {\n^entry:\n    ret %x\n}\n";
    assert!(rejected(narrow_export).contains("8- or 16-bit"));
}

/// A frame that does not fit in the shadow stack traps with `stack
/// overflow` before it touches memory below the stack (the globals sit
/// above it; addresses below 16 are unused).
#[test]
fn shadow_stack_overflow_traps() {
    let src = r#"onuri.ir 0
global @mark: u32 = 77

export("deep")
fn @deep(%n: u32) -> u32 {
^entry:
    %a = stack.alloc [u8; 1024]
    %z = const u32 0
    %p = elem.addr %a, %z
    %b = const u8 1
    store %p, %b
    %done = eq %n, %z
    cond_br %done, ^base, ^rec
^base:
    %g = global.addr @mark
    %v = load %g
    ret %v
^rec:
    %one = const u32 1
    %m = sub.wrap %n, %one
    %r = call @deep(%m)
    ret %r
}
"#;
    let m = onuri_interp::parse::parse(src).unwrap();
    let l = lower(
        &m,
        &Options {
            stack_size: 16 * 1024,
            ..Options::default()
        },
    )
    .unwrap();
    let stub = l
        .traps
        .iter()
        .find(|(_, k)| *k == "stack overflow")
        .unwrap()
        .0;
    let dir = common::work_dir("stack_overflow");
    std::fs::write(dir.join("m.wasm"), &l.wasm).unwrap();
    let script = format!(
        r#"
import {{readFileSync}} from "node:fs";
const x = new WebAssembly.Instance(new WebAssembly.Module(readFileSync(new URL("m.wasm", import.meta.url))), {{}}).exports;
if (x.deep(10) !== 77) throw new Error("deep(10)");
try {{ x.deep(20); throw new Error("no trap"); }} catch (e) {{
  if (!(e instanceof WebAssembly.RuntimeError) || !e.stack.includes("wasm-function[{stub}]")) throw e;
}}
console.log("DONE");
"#
    );
    std::fs::write(dir.join("t.mjs"), script).unwrap();
    let Some(out) = common::run(&dir, "t.mjs") else {
        common::skip("cg-wasm node stack_overflow");
        return;
    };
    assert!(out.trim_end().ends_with("DONE"), "{out}");
    println!("cg-wasm node stack_overflow: PASS");
}
