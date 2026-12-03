//! Web L1 (`litmus/web/l1-counter.onu`, domains/web/VALUES.md) lowered to
//! Wasm (ADR-0018): its size against criterion 2e, and a run on Node.js
//! whose DOM trace must equal the interpreter's on `host.web`.
//!
//! L1's imports are `host.web`'s DOM calls with `i32` handles. Binding them
//! through the generated shim needs RFC-0011's `#[import(js…)]` attributes
//! in the frontend and the module's `externref` handle tables, which are
//! later steps; here a test DOM host in JS gives the same calls directly,
//! as `host.web` does for the interpreter. Its handles start at 100, so
//! the traces are compared after first-use renumbering (VALUES.md, 2c).
//! Prints `cg-wasm node l1: PASS` when Node.js ran it.

mod common;

use cg_wasm::lower::{Options, lower};
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::interp::Machine;
use onuri_interp::ir::Module;
use onuri_interp::web::{WebHost, dispatch, ev, tag};

const L1: &str = include_str!("../../litmus/web/l1-counter.onu");

/// Criterion 2e (W8): the L1 `.wasm` is at most 8 KiB.
const WASM_LIMIT: usize = 8 * 1024;

fn module() -> Module {
    compile_with(L1, Candidate::A).unwrap()
}

/// Renames each handle (a number after an op name) by first appearance.
fn renumber(trace: &[String]) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    trace
        .iter()
        .map(|l| {
            let mut out = Vec::new();
            for (i, w) in l.splitn(4, ' ').enumerate() {
                let handle = i > 0 && !w.starts_with('"') && w.parse::<i64>().is_ok();
                let handle = handle && !(l.starts_with("text") && i > 1);
                if handle {
                    let k = seen.iter().position(|s| s == w).unwrap_or_else(|| {
                        seen.push(w.to_string());
                        seen.len() - 1
                    });
                    out.push(format!("h{k}"));
                } else {
                    out.push(w.to_string());
                }
            }
            out.join(" ")
        })
        .collect()
}

/// The interpreter's trace for: init, "+1" three times, "초기화", "+1".
fn interp_trace(m: &Module) -> (Vec<String>, i64) {
    let mut vm = Machine::new(m, WebHost::new()).unwrap();
    vm.call_export("init", vec![]).unwrap();
    let plus = vm.host.the(tag::BUTTON, "+1");
    let reset = vm.host.the(tag::BUTTON, "초기화");
    for _ in 0..3 {
        dispatch(&mut vm, plus, ev::CLICK).unwrap();
    }
    dispatch(&mut vm, reset, ev::CLICK).unwrap();
    dispatch(&mut vm, plus, ev::CLICK).unwrap();
    let clicks = match vm.call_export("clicks", vec![]).unwrap() {
        onuri_interp::interp::Outcome::Returned(onuri_interp::interp::Val::Int { v, .. }) => {
            v as i64
        }
        o => panic!("clicks gave {o:?}"),
    };
    (vm.host.trace.clone(), clicks)
}

/// The test DOM host and the same script, on Node.js.
const HOST: &str = r#"
import {readFileSync} from "node:fs";
const bytes = readFileSync(new URL("l1.wasm", import.meta.url));
if (!WebAssembly.validate(bytes)) throw new Error("WebAssembly.validate");
const TAGS = {1: "div", 2: "span", 3: "button"}, EV = {1: "click"};
const nodes = new Map(), trace = [];
let next = 100, mem;
const body = next++;
nodes.set(body, {tag: "body", text: "", listen: []});
const text = (p, n) => new TextDecoder("utf-8", {fatal: true}).decode(new Uint8Array(mem.buffer, p >>> 0, n >>> 0));
const js = {
  dom_body: () => { trace.push(`body ${body}`); return body; },
  dom_create: t => { const id = next++; nodes.set(id, {tag: TAGS[t], text: "", listen: []}); trace.push(`create ${id} ${TAGS[t]}`); return id; },
  dom_append: (p, c) => { trace.push(`append ${p} ${c}`); },
  dom_set_text: (n, p, len) => { const s = text(p, len); nodes.get(n).text = s; trace.push(`text ${n} ${JSON.stringify(s)}`); },
  dom_listen: (n, k) => { nodes.get(n).listen.push(k); trace.push(`listen ${n} ${EV[k]}`); },
};
const inst = new WebAssembly.Instance(new WebAssembly.Module(bytes), {js});
mem = inst.exports.memory;
// W2: nothing ran at instantiation.
if (trace.length) throw new Error("work before the first export call");
const x = inst.exports;
x.init();
const find = s => [...nodes].find(([, n]) => n.tag === "button" && n.text === s)[0];
const plus = find("+1"), reset = find("초기화");
const click = n => { trace.push(`event ${n} click`); x.on_event(n, 1); };
click(plus); click(plus); click(plus); click(reset); click(plus);
const c = x.clicks();
if (typeof c !== "bigint") throw new Error("clicks is not a BigInt (W5)");
for (const l of trace) console.log("T " + l);
console.log("C " + c);
console.log("DONE");
"#;

#[test]
fn l1_size_and_trace_on_node() {
    let m = module();
    let l = lower(&m, &Options::default()).unwrap();
    assert!(!l.has_start, "W2: no start function");
    let names: Vec<&str> = l.imports.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "dom_body",
            "dom_create",
            "dom_append",
            "dom_set_text",
            "dom_listen"
        ]
    );
    let exports: Vec<&str> = l.exports.iter().map(|(n, _, _)| n.as_str()).collect();
    assert_eq!(exports, ["init", "on_event", "clicks"]);
    assert!(
        l.wasm.len() <= WASM_LIMIT,
        "L1 .wasm is {} bytes, over {WASM_LIMIT} (criterion 2e)",
        l.wasm.len()
    );
    eprintln!(
        "L1 .wasm: {} bytes (criterion 2e limit {WASM_LIMIT})",
        l.wasm.len()
    );

    let (want, clicks) = interp_trace(&m);
    assert_eq!(clicks, 5);
    let dir = common::work_dir("l1");
    std::fs::write(dir.join("l1.wasm"), &l.wasm).unwrap();
    std::fs::write(dir.join("host.mjs"), HOST).unwrap();
    let Some(out) = common::run(&dir, "host.mjs") else {
        common::skip("cg-wasm node l1");
        return;
    };
    assert!(out.trim_end().ends_with("DONE"), "{out}");
    let got: Vec<String> = out
        .lines()
        .filter_map(|l| l.strip_prefix("T "))
        .map(String::from)
        .collect();
    assert_eq!(renumber(&got), renumber(&want));
    assert!(out.lines().any(|l| l == "C 5"), "{out}");
    println!("cg-wasm node l1: PASS");
}

#[test]
fn renumbering_maps_handles_by_first_use() {
    let a: Vec<String> = ["body 1", "create 2 span", "text 2 \"7 8\"", "append 1 2"]
        .map(String::from)
        .to_vec();
    let b: Vec<String> = [
        "body 100",
        "create 101 span",
        "text 101 \"7 8\"",
        "append 100 101",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(renumber(&a), renumber(&b));
    let c: Vec<String> = ["body 100", "create 101 span", "append 101 100"]
        .map(String::from)
        .to_vec();
    assert_ne!(
        renumber(
            &a[..2]
                .iter()
                .cloned()
                .chain([a[3].clone()])
                .collect::<Vec<_>>()
        ),
        renumber(&c)
    );
}
