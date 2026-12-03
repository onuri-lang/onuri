//! Repros from the adversarial review of #137 (ADR-0021, "Review of
//! #137"), kept as regression tests: F1 the heap top at exactly 4 GiB, F2
//! owned-table generation wraparound, F3 a listener on a released node,
//! F4 owned-table capacity and forged numbers, and a randomized heap check
//! against a model.

mod common;

use cg_wasm::lower::Lowered;

/// Turns `stop wasm-function[N]` into `stop <trap kind>`.
fn kinds(l: &Lowered, out: &str) -> String {
    let mut o = out.to_string();
    for (idx, k) in &l.traps {
        o = o.replace(&format!("wasm-function[{idx}]"), k);
    }
    o
}

/// The JS that reports a stop: the trap stub's function index, or the
/// error's code or message.
const WHY: &str = "(e instanceof WebAssembly.RuntimeError ? (/wasm-function\\[\\d+\\]/.exec(e.stack)||[e.message])[0] : (e.code||e.message))";

use cg_wasm::lower::{Options, lower};
use cg_wasm::shim::generate;

fn parse(src: &str) -> onuri_interp::ir::Module {
    onuri_interp::parse::parse(src).unwrap_or_else(|e| panic!("{e:?}\n{src}"))
}

/// Heap top wrap at exactly 4 GiB.
#[test]
fn heap_top_wraps_at_4gib() {
    let src = r#"onuri.ir 0
extern fn @output(u32) -> unit
entry
fn @main() -> unit {
^entry:
    %d = stack.alloc ptr<u8, private>
    %big = const u32 2147483632
    %p1 = heap.alloc_n u8, %big
    %seven = const u8 7
    store %p1, %seven
    %eight = const u32 8
    br ^loop(%big)
^loop(%n: u32):
    %ok = heap.try_alloc_n u8, %n, %d
    cond_br %ok, ^done(%n), ^next(%n)
^next(%m: u32):
    %m2 = sub.wrap %m, %eight
    br ^loop(%m2)
^done(%n2: u32):
    call_extern @output(%n2)
    %q = heap.alloc_n u8, %eight
    %c = const u32 2147483648
    %b = sub.wrap %c, %n2
    %qa = elem.addr %q, %b
    %ft = const u8 42
    store %qa, %ft
    %v = load %p1
    %v32 = zext.u32 %v
    call_extern @output(%v32)
    ret
}
"#;
    let l = lower(&parse(src), &Options::default()).unwrap();
    let dir = common::work_dir("zz_wrap");
    std::fs::write(dir.join("m.wasm"), &l.wasm).unwrap();
    std::fs::write(dir.join("t.mjs"), r#"
import {readFileSync} from "node:fs";
const out=[];
try { new WebAssembly.Instance(new WebAssembly.Module(readFileSync(new URL("m.wasm", import.meta.url))), {js:{output:v=>out.push(v>>>0)}}).exports._start(); console.log("OK " + out.join(",")); }
catch(e) { console.log("ERR " + WHY + " " + out.join(",")); }
"#.replace("WHY", WHY)).unwrap();
    let out = common::run(&dir, "t.mjs").unwrap();
    let out = kinds(&l, &out);
    println!("WRAP: {out}");
    // the block that would end at 4 GiB is refused; a later 8-byte block
    // then has no room and traps, instead of landing on the first block
    assert!(out.starts_with("ERR out of memory "), "{out}");
    assert!(!out.contains(",42"), "{out}");
}

/// Generation wraparound in the owned table.
#[test]
fn owned_generation_wraps() {
    let src = r#"onuri.ir 0
extern fn @dom_body() -> i32
extern fn @dom_create(u32) -> i32
extern fn @dom_append(i32, i32) -> unit
extern fn @dom_release(i32) -> unit

export("init")
fn @init(%iters: u32) -> i32 {
^entry:
    %b = call_extern @dom_body()
    %div = const u32 1
    %span = const u32 2
    %btn = const u32 3
    %h0 = call_extern @dom_create(%div)
    call_extern @dom_release(%h0)
    %z = const u32 0
    %one = const u32 1
    br ^loop(%z)
^loop(%k: u32):
    %more = lt %k, %iters
    cond_br %more, ^body(%k), ^done
^body(%j: u32):
    %h = call_extern @dom_create(%span)
    call_extern @dom_release(%h)
    %j1 = add.wrap %j, %one
    br ^loop(%j1)
^done:
    %h1 = call_extern @dom_create(%btn)
    call_extern @dom_append(%b, %h0)
    ret %h1
}
"#;
    let m = parse(src);
    let o = Options {
        host_web: true,
        ..Options::default()
    };
    let l = lower(&m, &o).unwrap();
    let shim = generate(&l.shim_spec(&[]).unwrap()).unwrap();
    let dir = common::work_dir("zz_gen");
    std::fs::write(dir.join("m.wasm"), &l.wasm).unwrap();
    std::fs::write(dir.join("shim.mjs"), &shim.js).unwrap();
    std::fs::write(dir.join("t.mjs"), r#"
import {readFileSync} from "node:fs";
const bytes = readFileSync(new URL("m.wasm", import.meta.url));
let id=0;
class El { constructor(t){this.t=t;this.id=id++;this.localName=t;this.namespaceURI="http://www.w3.org/1999/xhtml";this.kids=[];}
  appendChild(c){this.kids.push(c.t);} }
const body = new El("body");
globalThis.document = { createElement(t){return new El(t)}, querySelector(s){return body} };
for (const iters of [16382, 16383]) {
  body.kids=[];
  const s = await import(new URL("shim.mjs?"+iters, import.meta.url));
  await s.default(bytes);
  let r;
  try { r = "ret " + s.init(iters) + " appended " + JSON.stringify(body.kids); } catch(e) { r = "stop " + WHY; }
  console.log(iters + ": " + r);
}
"#.replace("WHY", WHY)).unwrap();
    let out = common::run(&dir, "t.mjs").unwrap();
    let out = kinds(&l, &out);
    println!("GEN: {out}");
    // the released first handle never becomes valid again
    for it in ["16382", "16383"] {
        assert!(out.contains(&format!("{it}: stop js_bad_handle")), "{out}");
    }
}

const HELPERS: &str = r#"
fn @fill(%p: ptr<u8, private>, %n: u32, %v: u8) -> unit {
^entry:
    %z = const u32 0
    br ^l(%z)
^l(%i: u32):
    %c = lt %i, %n
    cond_br %c, ^b(%i), ^e
^b(%j: u32):
    %a = elem.addr %p, %j
    store %a, %v
    %one = const u32 1
    %j1 = add.wrap %j, %one
    br ^l(%j1)
^e:
    ret
}

fn @check(%p: ptr<u8, private>, %n: u32, %v: u8) -> u32 {
^entry:
    %z = const u32 0
    br ^l(%z, %z)
^l(%i: u32, %acc: u32):
    %c = lt %i, %n
    cond_br %c, ^b(%i, %acc), ^e(%acc)
^b(%j: u32, %a0: u32):
    %a = elem.addr %p, %j
    %x = load %a
    %d = ne %x, %v
    %one = const u32 1
    %inc = zext.u32 %d
    %a1 = add.wrap %a0, %inc
    %j1 = add.wrap %j, %one
    br ^l(%j1, %a1)
^e(%r: u32):
    ret %r
}
"#;

/// Random alloc/free sequences: every live block is filled with its own
/// byte, and all live blocks are checked after each step batch.
#[test]
fn heap_fuzz_vs_model() {
    let mut seed: u64 = 0x9e3779b97f4a7c15;
    let mut rnd = move |m: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % m
    };
    let mut cases = Vec::new();
    for case in 0..12 {
        let mut body = String::from("    %zero = const u32 0\n");
        let mut live: Vec<(usize, u64, u8)> = Vec::new();
        let mut k = 0usize;
        let steps = 150;
        for _ in 0..steps {
            if !live.is_empty() && rnd(3) == 0 {
                let i = rnd(live.len() as u64) as usize;
                let (id, _, _) = live.swap_remove(i);
                body.push_str(&format!("    heap.free %p{id}\n"));
            } else {
                let n = match rnd(10) {
                    0 => 1 + rnd(70000),
                    1..=3 => 1 + rnd(8),
                    _ => 1 + rnd(300),
                };
                let v = (k % 251 + 1) as u8;
                body.push_str(&format!(
                    "    %n{k} = const u32 {n}\n    %p{k} = heap.alloc_n u8, %n{k}\n    %v{k} = const u8 {v}\n    call @fill(%p{k}, %n{k}, %v{k})\n"
                ));
                live.push((k, n, v));
                k += 1;
            }
            // check all live blocks
            for (id, _, _) in &live {
                body.push_str(&format!(
                    "    %c{id}_{k}_{} = call @check(%p{id}, %n{id}, %v{id})\n    call_extern @output(%c{id}_{k}_{})\n",
                    body.len(), body.len()
                ));
            }
        }
        for (id, _, _) in &live {
            body.push_str(&format!("    heap.free %p{id}\n"));
        }
        let src = format!(
            "onuri.ir 0\nextern fn @output(u32) -> unit\n{HELPERS}\nentry\nfn @main() -> unit {{\n^entry:\n{body}    ret\n}}\n"
        );
        let m = parse(&src);
        let l = lower(&m, &Options::default()).unwrap();
        cases.push((format!("c{case}"), l));
    }
    let dir = common::work_dir("zz_fuzz");
    for (i, (_, l)) in cases.iter().enumerate() {
        std::fs::write(dir.join(format!("m{i}.wasm")), &l.wasm).unwrap();
    }
    std::fs::write(dir.join("t.mjs"), format!(r#"
import {{readFileSync}} from "node:fs";
for (let i = 0; i < {}; i++) {{
  let bad = 0, n = 0;
  try {{ new WebAssembly.Instance(new WebAssembly.Module(readFileSync(new URL("m"+i+".wasm", import.meta.url))), {{js:{{output:v=>{{n++; if (v) bad++;}}}}}}).exports._start(); console.log("case " + i + " checks " + n + " bad " + bad); }}
  catch(e) {{ console.log("case " + i + " ERR " + e.message); }}
}}
"#, cases.len())).unwrap();
    let out = common::run(&dir, "t.mjs").unwrap();
    println!("FUZZ:\n{out}");
    assert!(!out.contains("ERR") && !out.contains("bad 1"), "{out}");
    for line in out.lines() {
        assert!(line.ends_with("bad 0"), "{out}");
    }
}

/// Owned-table exhaustion, release then reuse, and the stale listener.
#[test]
fn owned_exhaustion_and_stale_listener() {
    let src = r#"onuri.ir 0
extern fn @dom_body() -> i32
extern fn @dom_create(u32) -> i32
extern fn @dom_append(i32, i32) -> unit
extern fn @dom_release(i32) -> unit
extern fn @dom_listen(i32, u32) -> unit
global @last: i32 = 0

export("make")
fn @make(%count: u32) -> i32 {
^entry:
    %div = const u32 3
    %z = const u32 0
    %one = const u32 1
    %zz = const i32 0
    br ^loop(%z, %zz)
^loop(%k: u32, %h: i32):
    %more = lt %k, %count
    cond_br %more, ^body(%k), ^done(%h)
^body(%j: u32):
    %h2 = call_extern @dom_create(%div)
    %j1 = add.wrap %j, %one
    br ^loop(%j1, %h2)
^done(%r: i32):
    ret %r
}

export("listen_release")
fn @listen_release() -> i32 {
^entry:
    %b = call_extern @dom_body()
    %btn = const u32 3
    %h = call_extern @dom_create(%btn)
    call_extern @dom_append(%b, %h)
    %click = const u32 1
    call_extern @dom_listen(%h, %click)
    call_extern @dom_release(%h)
    ret %h
}

export("on_event")
fn @on_event(%node: i32, %kind: u32) -> unit {
^entry:
    %g = global.addr @last
    store %g, %node
    %b = call_extern @dom_body()
    call_extern @dom_append(%b, %node)
    ret
}

export("raw")
fn @raw(%h: i32) -> unit {
^entry:
    %b = call_extern @dom_body()
    call_extern @dom_append(%b, %h)
    ret
}
"#;
    let m = parse(src);
    let o = Options {
        host_web: true,
        owned_slots: 8,
        ..Options::default()
    };
    let l = lower(&m, &o).unwrap();
    let shim = generate(&l.shim_spec(&[]).unwrap()).unwrap();
    let dir = common::work_dir("zz_owned");
    std::fs::write(dir.join("m.wasm"), &l.wasm).unwrap();
    std::fs::write(dir.join("shim.mjs"), &shim.js).unwrap();
    std::fs::write(dir.join("shim.js.txt"), &shim.js).unwrap();
    std::fs::write(dir.join("t.mjs"), r#"
import {readFileSync} from "node:fs";
const bytes = readFileSync(new URL("m.wasm", import.meta.url));
let id=0;
class El { constructor(t){this.t=t;this.id=id++;this.localName=t;this.namespaceURI="http://www.w3.org/1999/xhtml";this.kids=[];this.ls={};}
  appendChild(c){this.kids.push(c.t);} addEventListener(t,f){this.ls[t]=f;} }
const body = new El("body");
globalThis.document = { createElement(t){return new El(t)}, querySelector(s){return body} };
let q=0;
async function fresh(){ const s = await import(new URL("shim.mjs?"+(q++), import.meta.url)); await s.default(bytes); return s; }
const tryit = (f) => { try { return "ok " + f(); } catch(e) { return "stop " + WHY; } };
let s = await fresh();
console.log("make7: " + tryit(()=>s.make(7)));
s = await fresh();
console.log("make8: " + tryit(()=>s.make(8)));
s = await fresh();
console.log("make9: " + tryit(()=>s.make(9)));
s = await fresh();
for (const v of [0, -1, 1, 65536, 0x10001, 0x7fffffff, -2147483648, 1.5, NaN, null, undefined, "1", 2**32+0x10001, true]) {
  const s2 = await fresh();
  console.log("raw(" + String(v) + "): " + tryit(()=>s2.raw(v)));
}
s = await fresh();
let saved;
const orig = El.prototype.addEventListener;
El.prototype.addEventListener = function(t,f){ saved=f; return orig.call(this,t,f); };
console.log("listen_release: " + tryit(()=>s.listen_release()));
console.log("stale click: " + tryit(()=>saved()));
console.log("after: " + tryit(()=>s.make(1)));
"#.replace("WHY", WHY)).unwrap();
    let out = common::run(&dir, "t.mjs").unwrap();
    let out = kinds(&l, &out);
    println!("OWNED:\n{out}");
    let line = |p: &str| {
        out.lines()
            .find(|l| l.starts_with(p))
            .unwrap_or_else(|| panic!("{p}\n{out}"))
            .to_string()
    };
    // F4: owned_slots 8 means 8 live handles
    assert!(line("make8:").starts_with("make8: ok"), "{out}");
    assert_eq!(line("make9:"), "make9: stop js_table_full");
    // forged numbers stop, except the number of a live handle (body is
    // slot 1, generation 1): handles are checked, not secret (F4)
    for v in ["0", "-1", "1", "65536", "2147483647", "-2147483648"] {
        assert_eq!(
            line(&format!("raw({v}):")),
            format!("raw({v}): stop js_bad_handle")
        );
    }
    assert_eq!(line("raw(65537):"), "raw(65537): ok undefined");
    // F3: releasing a node that has a listener stops the instance, so the
    // listener never runs with a stale handle
    assert_eq!(line("listen_release:"), "listen_release: stop js_listening");
    assert_eq!(
        line("stale click:"),
        "stale click: stop onuri: instance stopped"
    );
}
