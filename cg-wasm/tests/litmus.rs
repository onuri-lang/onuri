//! Criterion 2c (ADR-0010): the Web litmus programs L1 and L2
//! (`litmus/web/`, domains/web/VALUES.md) lowered to Wasm with the
//! `host.web` binding (ADR-0021 decision 3), loaded through the generated
//! JS shim on Node.js with a test DOM host written here (no third-party
//! packages). The DOM trace of every step must equal the interpreter's on
//! `host.web`, after first-use renumbering of handles (VALUES.md, 2c).
//!
//! A `release n` line is not a DOM call: on Node.js it is read from the
//! module's owned table (exported for the test only, `Options::
//! test_exports`), as the nodes that left the table during the step. Both
//! traces list a step's releases at its end, so the comparison is exact
//! otherwise. W6 is checked the same way: after the run, every node not
//! reachable from `body` has been released, and the table holds as many
//! nodes as the interpreter's host. Also here: criterion 2e for L1 (sizes,
//! no start function, no work before `init`), the A5 corpus round trip of
//! 2d through L2, and the attack-list cases A5–A7 and A9 that need a page.
//! Prints `cg-wasm node litmus: PASS` when Node.js ran it.

mod common;

use cg_wasm::lower::{Lowered, Options, lower};
use cg_wasm::shim::{Shim, ShimKind, generate};
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::interp::{Machine, Outcome, Val};
use onuri_interp::ir::Module;
use onuri_interp::web::{WebHost, dispatch, ev, tag};

const L1: &str = include_str!("../../litmus/web/l1-counter.onu");
const L2: &str = include_str!("../../litmus/web/l2-preview.onu");

/// Criterion 2e (W8): the L1 `.wasm` is at most 8 KiB and its shim, the
/// stack guard not counted (ADR-0010 amendment note), at most 4 KiB.
const WASM_LIMIT: usize = 8 * 1024;
const SHIM_LIMIT: usize = 4 * 1024;

/// One step a user takes.
#[derive(Clone, Debug)]
enum Step {
    /// The editor's value becomes this JS string (UTF-16), then `input`.
    Type(Vec<u16>),
    /// A click on the button with this label.
    Click(&'static str),
}

fn ty(s: &str) -> Step {
    Step::Type(s.encode_utf16().collect())
}

fn module(src: &str) -> Module {
    compile_with(src, Candidate::A).unwrap()
}

fn lowered(m: &Module) -> (Lowered, Shim) {
    let opts = Options {
        host_web: true,
        test_exports: true,
        ..Options::default()
    };
    let l = lower(m, &opts).unwrap();
    let shim = generate(&l.shim_spec(&[]).unwrap()).unwrap();
    (l, shim)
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
                // the length of `value?` and the text of `text` are not handles
                let handle =
                    handle && !(i > 1 && (l.starts_with("text") || l.starts_with("value?")));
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

/// Renumbers a trace given as steps, then lists each step's `release`
/// lines at its end, in handle order.
fn normalize(steps: &[Vec<String>]) -> Vec<Vec<String>> {
    let flat: Vec<String> = steps.concat();
    let mut r = renumber(&flat).into_iter();
    steps
        .iter()
        .map(|s| {
            let seg: Vec<String> = r.by_ref().take(s.len()).collect();
            let (mut rel, mut rest): (Vec<String>, Vec<String>) =
                seg.into_iter().partition(|l| l.starts_with("release "));
            rel.sort_by_key(|l| l[9..].trim_start_matches('h').parse::<u64>().unwrap_or(0));
            rest.append(&mut rel);
            rest
        })
        .collect()
}

/// The interpreter: init, then each step. Returns the trace per step, the
/// handles it still holds at the end and `clicks()` if the program has it.
fn interp(m: &Module, steps: &[Step]) -> (Vec<Vec<String>>, usize, Option<i64>) {
    let mut vm = Machine::new(m, WebHost::new()).unwrap();
    vm.step_limit = Some(5_000_000);
    let mut out = Vec::new();
    vm.call_export("init", vec![]).unwrap();
    out.push(vm.host.trace.clone());
    for s in steps {
        let n = vm.host.trace.len();
        match s {
            Step::Type(u) => {
                let ed = vm.host.find(tag::TEXTAREA)[0];
                vm.host.type_into(ed, u);
                dispatch(&mut vm, ed, ev::INPUT).unwrap();
            }
            Step::Click(label) => {
                let b = vm.host.the(tag::BUTTON, label);
                dispatch(&mut vm, b, ev::CLICK).unwrap();
            }
        }
        out.push(vm.host.trace[n..].to_vec());
    }
    vm.host.finish().unwrap();
    let clicks = m.fns.iter().any(|f| f.name == "@clicks").then(|| {
        match vm.call_export("clicks", vec![]).unwrap() {
            Outcome::Returned(Val::Int { v, .. }) => v as i64,
            o => panic!("clicks gave {o:?}"),
        }
    });
    (out, vm.host.live_nodes(), clicks)
}

/// The test DOM host and the driver. `opts.json` selects a page variant
/// (hooks) and `steps.json` the steps. Trace lines are `T` + tab-separated
/// fields, strings as comma-separated hex UTF-16 units.
const HOST: &str = r#"
import {readFileSync} from "node:fs";
const at = f => new URL(f, import.meta.url);
const bytes = readFileSync(at("m.wasm"));
const steps = JSON.parse(readFileSync(at("steps.json"), "utf8"));
const opts = JSON.parse(readFileSync(at("opts.json"), "utf8"));
const out = s => process.stdout.write(s + "\n");
// Page code before the shim is trusted: it keeps the instance, so the test
// can read the owned table and the heap top (Options::test_exports).
const RealI = WebAssembly.Instance;
let inst;
WebAssembly.Instance = function (m, i) { inst = new RealI(m, i); return inst; };
WebAssembly.Instance.prototype = RealI.prototype;
const hex = s => { const o = []; for (let i = 0; i < s.length; i++) o.push(s.charCodeAt(i).toString(16)); return o.join(","); };
const T = (...f) => out("T " + f.join("\t"));
const norm = s => s.replace(/\r\n?/g, "\n");
let nextId = 1, fired = 0;
const leaks = [];
// A5/A6: a page hook in a DOM call the glue makes
function hook(where, node) {
  const h = opts.hook;
  if (!h || h.at !== where || fired >= (h.times || 1) || !ready) return;
  fired++;
  if (h.action === "throw") throw new Error("hook");
  if (h.action === "reenter") { if (h.value !== undefined) editor()._value = h.value; fire(editor(), "input"); }
  if (h.action === "stack") {
    const prev = Error.prepareStackTrace;
    Error.prepareStackTrace = (e, cs) => cs.map(c => { try { return c.getThis(); } catch { return undefined; } });
    const o = {}; Error.captureStackTrace(o); const these = o.stack;
    Error.prepareStackTrace = prev;
    for (const x of these) if (x instanceof RealI || x instanceof WebAssembly.Memory || x instanceof WebAssembly.Table) leaks.push(String(x));
    for (const x of [node, ...arguments]) if (x instanceof RealI || x instanceof WebAssembly.Memory) leaks.push("arg");
  }
}
class El {
  constructor(tag) { this.id = nextId++; this.localName = tag; this.namespaceURI = "http://www.w3.org/1999/xhtml"; this.parent = null; this.kids = []; this._text = ""; this._value = ""; this.ls = {}; }
  detach() { if (this.parent) { const k = this.parent.kids; k.splice(k.indexOf(this), 1); this.parent = null; } }
  appendChild(c) {
    for (let x = this; x; x = x.parent) if (x === c) throw new Error("HierarchyRequestError");
    hook("append", c); c.detach(); this.kids.push(c); c.parent = this; T("append", this.id, c.id); return c;
  }
  remove() { hook("remove", this); this.detach(); T("remove", this.id); }
  replaceWith(n) {
    const p = this.parent; if (!p) throw new Error("replaceWith: not attached");
    hook("replace", n); n.detach(); p.kids[p.kids.indexOf(this)] = n; n.parent = p; this.parent = null; T("replace", this.id, n.id);
  }
  get textContent() { return this._text; }
  set textContent(s) { hook("text", this); for (const c of this.kids) c.parent = null; this.kids = []; this._text = s; T("text", this.id, hex(s)); }
  get value() { T("value?", this.id, new TextEncoder().encode(this._value).length); return this._value; }
  set value(s) { this._value = norm(s); T("value", this.id, hex(s)); }
  addEventListener(type, f) { if (this.ls[type]) throw new Error("a second listener"); this.ls[type] = f; T("listen", this.id, type); }
}
const body = new El("body");
let ready = false;
globalThis.document = {
  createElement(t) { const n = new El(t); T("create", n.id, t); hook("create", n); return n; },
  querySelector(s) { if (s !== "body" || opts.noBody) return null; T("body", body.id); return body; },
};
function walk(n, f) { for (const c of n.kids) { f(c); walk(c, f); } }
const find = p => { const r = []; walk(body, n => { if (p(n)) r.push(n); }); return r; };
const editor = () => find(n => n.localName === "textarea")[0];
function fire(n, type) { T("event", n.id, type); n.ls[type](); }
function owned() {
  const t = inst.exports.$owned, s = new Set();
  for (let i = 0; i < t.length; i++) { const v = t.get(i); if (v) s.add(v); }
  return s;
}
const shim = await import(at("shim.mjs"));
await shim.default(bytes);
// W2: loading made no DOM call and ran no export.
out("W2 " + (nextId === 2 && body.kids.length === 0));
let held = owned(), stopped = "";
const step = f => {
  try { f(); } catch (e) { stopped = e instanceof WebAssembly.RuntimeError ? "trap " + ((/wasm-function\[(\d+)\]/.exec(e.stack) || [])[1]) : "error " + (e.code || e.message); }
  const now = owned();
  for (const n of held) if (!now.has(n)) T("release", n.id);
  held = now;
  const h = inst.exports.$heap_top;
  out("S\t" + (h ? h.value : "-"));
};
step(() => shim.init());
ready = true;
for (const s of steps) {
  if (stopped) break;
  step(() => {
    if (s.type) { const e = editor(); e._value = norm(String.fromCharCode(...s.type)); fire(e, "input"); }
    else fire(find(n => n.localName === "button" && n._text === s.click)[0], "click");
  });
  // 2d: a corpus step "- x" shows x unchanged in its list item
  if (s.rt !== undefined && !stopped) {
    const li = find(n => n.localName === "li");
    out("RT " + (li.length === 1 && li[0]._text === s.rt));
  }
}
if (stopped) out("STOPPED " + stopped);
if (typeof shim.clicks === "function" && !stopped) {
  const c = shim.clicks();
  out("C " + (typeof c) + " " + c);
}
// W6: no node outside the page is held; the table holds what the page uses
const live = owned(), reach = new Set([body]);
walk(body, n => reach.add(n));
let detachedHeld = 0;
for (const n of live) if (!reach.has(n)) detachedHeld++;
out(`W6 ${detachedHeld} ${live.size}`);
out("LEAKS " + leaks.length);
let dead = false;
try { shim.init(); } catch (e) { dead = /instance stopped/.test(e.message); }
out("DEAD " + dead);
out("DONE");
"#;

/// What a run on Node.js gave.
#[derive(Debug, Default)]
struct NodeRun {
    steps: Vec<Vec<String>>,
    heap_tops: Vec<String>,
    rt: Vec<bool>,
    w2: bool,
    clicks: Option<String>,
    stopped: Option<String>,
    detached_held: usize,
    live: usize,
    leaks: usize,
    dead: bool,
}

fn unhex(s: &str) -> String {
    let units: Vec<u16> = s
        .split(',')
        .filter(|x| !x.is_empty())
        .map(|x| u16::from_str_radix(x, 16).unwrap())
        .collect();
    String::from_utf16(&units).expect("text from Onuri is valid UTF-16")
}

/// A `T` line as the interpreter writes it.
fn line(fields: &[&str]) -> String {
    match fields {
        ["text", n, s] => format!("text {n} {:?}", unhex(s)),
        ["value", n, s] => format!("value {n} {:?}", unhex(s)),
        f => f.join(" "),
    }
}

fn steps_json(steps: &[Step], rt: &[Option<&str>]) -> String {
    let items: Vec<String> = steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let rt = match rt.get(i).copied().flatten() {
                Some(x) => format!(",\"rt\":{}", json_str(x)),
                None => String::new(),
            };
            match s {
                Step::Type(u) => format!(
                    "{{\"type\":[{}]{rt}}}",
                    u.iter()
                        .map(|c| c.to_string())
                        .collect::<Vec<_>>()
                        .join(",")
                ),
                Step::Click(l) => format!("{{\"click\":{}{rt}}}", json_str(l)),
            }
        })
        .collect();
    format!("[{}]", items.join(","))
}

/// A JSON string with every non-ASCII character escaped.
fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for u in s.encode_utf16() {
        match u {
            0x22 => o.push_str("\\\""),
            0x5c => o.push_str("\\\\"),
            0x20..=0x7e => o.push(u as u8 as char),
            u => o.push_str(&format!("\\u{u:04x}")),
        }
    }
    o.push('"');
    o
}

fn run_node(
    name: &str,
    l: &Lowered,
    shim: &Shim,
    steps: &[Step],
    rt: &[Option<&str>],
    opts: &str,
) -> Option<NodeRun> {
    let dir = common::work_dir(name);
    std::fs::write(dir.join("m.wasm"), &l.wasm).unwrap();
    std::fs::write(dir.join("shim.mjs"), &shim.js).unwrap();
    std::fs::write(dir.join("host.mjs"), HOST).unwrap();
    std::fs::write(dir.join("steps.json"), steps_json(steps, rt)).unwrap();
    std::fs::write(dir.join("opts.json"), opts).unwrap();
    let out = common::run(&dir, "host.mjs")?;
    assert!(out.trim_end().ends_with("DONE"), "{out}");
    let mut r = NodeRun::default();
    let mut cur = Vec::new();
    for l in out.lines() {
        if let Some(t) = l.strip_prefix("T ") {
            cur.push(line(&t.split('\t').collect::<Vec<_>>()));
        } else if let Some(h) = l.strip_prefix("S\t") {
            r.steps.push(std::mem::take(&mut cur));
            r.heap_tops.push(h.to_string());
        } else if let Some(x) = l.strip_prefix("RT ") {
            r.rt.push(x == "true");
        } else if let Some(x) = l.strip_prefix("W2 ") {
            r.w2 = x == "true";
        } else if let Some(x) = l.strip_prefix("C ") {
            r.clicks = Some(x.to_string());
        } else if let Some(x) = l.strip_prefix("STOPPED ") {
            r.stopped = Some(x.to_string());
        } else if let Some(x) = l.strip_prefix("W6 ") {
            let (a, b) = x.split_once(' ').unwrap();
            r.detached_held = a.parse().unwrap();
            r.live = b.parse().unwrap();
        } else if let Some(x) = l.strip_prefix("LEAKS ") {
            r.leaks = x.parse().unwrap();
        } else if let Some(x) = l.strip_prefix("DEAD ") {
            r.dead = x == "true";
        }
    }
    Some(r)
}

/// W3 (as `tests/shim.rs` checks it): the functions the shim defines are
/// exactly its inventory, each of an allowed kind, and it defines no arrow
/// function, class or code evaluator.
fn inventory(s: &Shim) {
    let mut defined: Vec<&str> =
        s.js.split("function ")
            .skip(1)
            .map(|rest| rest.split('(').next().unwrap())
            .collect();
    let mut listed: Vec<&str> = s.functions.iter().map(|(n, _)| n.as_str()).collect();
    defined.sort();
    listed.sort();
    assert_eq!(defined, listed);
    for bad in ["=>", "eval", "Function(", "class ", "innerHTML"] {
        assert!(!s.js.contains(bad), "{bad}");
    }
}

/// The trap kind of a `trap <function index>` stop.
fn trap_kind(l: &Lowered, stopped: &str) -> String {
    let idx: u32 = stopped
        .strip_prefix("trap ")
        .and_then(|i| i.parse().ok())
        .unwrap_or_else(|| panic!("not a trap: {stopped}"));
    l.traps
        .iter()
        .find(|(i, _)| *i == idx)
        .map_or_else(|| format!("not a stub: {idx}"), |(_, k)| k.to_string())
}

fn assert_same(want: &[Vec<String>], got: &[Vec<String>]) {
    let (w, g) = (normalize(want), normalize(got));
    assert_eq!(
        w.len(),
        g.len(),
        "steps: interpreter {want:#?}\nNode.js {got:#?}"
    );
    for (i, (a, b)) in w.iter().zip(&g).enumerate() {
        assert_eq!(
            a, b,
            "step {i}: interpreter (left) and Node.js (right) differ"
        );
    }
}

fn l1_steps() -> Vec<Step> {
    vec![
        Step::Click("+1"),
        Step::Click("+1"),
        Step::Click("+1"),
        Step::Click("초기화"),
        Step::Click("+1"),
    ]
}

#[test]
fn l1_on_node() {
    let m = module(L1);
    let (l, shim) = lowered(&m);
    // 2e: sizes and no start function (W2, W8)
    assert!(!l.has_start, "W2: no start function");
    let program_shim = shim.js.len() - shim.stack_guard;
    eprintln!(
        "L1 .wasm: {} bytes (limit {WASM_LIMIT}); shim: {} bytes, {} without the stack guard \
         (limit {SHIM_LIMIT}), guard {}",
        l.wasm.len(),
        shim.js.len(),
        program_shim,
        shim.stack_guard
    );
    // test_exports adds two export entries; the shipped module is smaller
    let shipped = lower(
        &m,
        &Options {
            host_web: true,
            ..Options::default()
        },
    )
    .unwrap();
    assert!(
        shipped.wasm.len() <= WASM_LIMIT,
        "L1 .wasm is {} bytes",
        shipped.wasm.len()
    );
    assert!(
        program_shim <= SHIM_LIMIT,
        "L1 shim is {program_shim} bytes"
    );
    // W3: every function of the shim is glue, text, scheduling or the guard
    inventory(&shim);
    assert!(
        shim.functions
            .iter()
            .any(|(_, k)| *k == ShimKind::Scheduling)
    );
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
    eprintln!("L1 shipped .wasm: {} bytes", shipped.wasm.len());

    let steps = l1_steps();
    let (want, live, clicks) = interp(&m, &steps);
    assert_eq!(clicks, Some(5));
    let Some(r) = run_node("l1", &l, &shim, &steps, &[], "{}") else {
        common::skip("cg-wasm node litmus");
        return;
    };
    assert!(r.w2, "W2: work before the first export call");
    assert_eq!(r.stopped, None);
    assert_same(&want, &r.steps);
    // W5: i64 as BigInt
    assert_eq!(r.clicks.as_deref(), Some("bigint 5"));
    assert_eq!((r.detached_held, r.live), (0, live));
    println!("cg-wasm node litmus: PASS");
}

/// The A5 corpus (Android VALUES), with a leading U+FEFF and an IME
/// composition sequence, as in `interp/tests/web_l2.rs`.
const CORPUS: &[&str] = &[
    "한글",
    "\u{FEFF}한글",
    "\u{1112}\u{1161}\u{11AB}\u{1100}\u{1173}\u{11AF}",
    "😀 𝄞 𠀀",
    "e\u{301} ñ Ω",
    "ㅎ",
    "하",
    "한",
    "한ㄱ",
    "한그",
    "한글",
];

fn l2_steps() -> (Vec<Step>, Vec<Option<&'static str>>) {
    let mut s = vec![
        ty("# 제목\n안녕 세계\n- 하나"),
        ty("# 제목\n안녕 온누리\n- 하나"),
        ty("# 제목\n- 안녕 온누리\n- 하나"),
        ty("# 제목\n\n  \n"),
        Step::Click("지우기"),
    ];
    let mut rt = vec![None; s.len()];
    for c in CORPUS {
        s.push(ty(&format!("- {c}")));
        rt.push(Some(*c));
    }
    // A9: lone surrogates (the lossy read host.web models)
    for u in [
        &[0x41, 0xD800, 0x42, 0x20, 0xDC00][..],
        &[0x41, 0xD800],
        &[0xDC00, 0xD800],
        &[0xD800, 0xD800, 0xDC00],
        &[0xD83D, 0xDE00],
    ] {
        s.push(Step::Type(u.to_vec()));
    }
    s.push(ty("# a\r\nb\rc\r"));
    s.push(ty("- <b>x</b> & y"));
    // A8: too long keeps the preview; 2048 bytes fit
    s.push(ty("- 하나"));
    s.push(ty(&"가".repeat(683)));
    s.push(ty(&format!("{}ab", "가".repeat(682))));
    let many: String = (0..70).map(|i| format!("- {i}\n")).collect();
    s.push(ty(&many));
    s.push(ty("x"));
    for _ in 0..3 {
        s.push(ty("# a\nb\n- c"));
        s.push(ty("# a\n- b"));
    }
    s.push(Step::Click("지우기"));
    rt.resize(s.len(), None);
    (s, rt)
}

#[test]
fn l2_on_node() {
    let m = module(L2);
    let (l, shim) = lowered(&m);
    let shipped = lower(
        &m,
        &Options {
            host_web: true,
            ..Options::default()
        },
    )
    .unwrap();
    inventory(&shim);
    eprintln!(
        "L2 .wasm: {} bytes; shim: {} bytes, {} without the stack guard",
        shipped.wasm.len(),
        shim.js.len(),
        shim.js.len() - shim.stack_guard
    );
    let (steps, rt) = l2_steps();
    let (want, live, _) = interp(&m, &steps);
    let Some(r) = run_node("l2", &l, &shim, &steps, &rt, "{}") else {
        common::skip("cg-wasm node litmus");
        return;
    };
    assert!(r.w2);
    assert_eq!(r.stopped, None);
    assert_same(&want, &r.steps);
    // 2d: each corpus string comes back unchanged
    assert_eq!(r.rt.len(), CORPUS.len());
    assert!(r.rt.iter().all(|x| *x), "{:?}", r.rt);
    // W6: nothing detached is held; the table holds what the interpreter's
    // host holds; repeating the same events does not grow the heap
    assert_eq!((r.detached_held, r.live), (0, live));
    let n = r.heap_tops.len();
    let tops = &r.heap_tops[n - 7..n - 1];
    assert!(
        tops.windows(2).all(|w| w[0] == w[1]),
        "heap top across identical events: {tops:?}"
    );
}

/// A5: a page hook that throws inside a DOM call the glue makes stops the
/// instance (an import without `Result`, RFC-0011 §4.7); later calls throw.
#[test]
fn a_throwing_hook_stops_the_instance() {
    let m = module(L2);
    let (l, shim) = lowered(&m);
    let (steps, _) = l2_steps();
    let opts = r#"{"hook":{"at":"append","action":"throw"}}"#;
    let Some(r) = run_node("l2_throw", &l, &shim, &steps[..2], &[], opts) else {
        return;
    };
    assert_eq!(r.stopped.as_deref(), Some("error hook"));
    assert!(r.dead, "the instance must stop");
}

/// A5: a hook that formats a stack trace during an import (V8's
/// `CallSite.getThis`) never sees the instance, its memory or a table, and
/// no hook argument is one (RFC-0011 §4.6, B5-1).
#[test]
fn hooks_see_no_instance_or_memory() {
    let m = module(L2);
    let (l, shim) = lowered(&m);
    let (steps, _) = l2_steps();
    for at in ["append", "text", "create", "replace", "remove"] {
        let opts = format!(r#"{{"hook":{{"at":"{at}","action":"stack","times":100}}}}"#);
        let Some(r) = run_node(
            &format!("l2_stack_{at}"),
            &l,
            &shim,
            &steps[..5],
            &[],
            &opts,
        ) else {
            return;
        };
        assert_eq!(r.stopped, None, "{at}");
        assert_eq!(r.leaks, 0, "a hook at {at} saw the instance");
    }
}

/// A6: an `input` event fired synchronously inside a DOM call of L2's
/// render (a re-entrant `on_event` during an import). The run either
/// completes with a consistent page (W6 holds, the table and the DOM agree)
/// or stops with a trap; it never goes on with a corrupt state.
#[test]
fn reentrant_event_during_an_import() {
    let m = module(L2);
    let (l, shim) = lowered(&m);
    let (steps, _) = l2_steps();
    for (at, value) in [
        ("text", None),
        ("text", Some("- 다른\n# 글")),
        ("create", Some("x")),
        ("append", Some("a\nb\nc\nd")),
        ("replace", Some("")),
        ("remove", Some("# z")),
    ] {
        let v = value.map_or(String::new(), |v| format!(",\"value\":{}", json_str(v)));
        let opts = format!(r#"{{"hook":{{"at":"{at}","action":"reenter","times":3{v}}}}}"#);
        let Some(r) = run_node("l2_reenter", &l, &shim, &steps[..5], &[], &opts) else {
            return;
        };
        let kind = r.stopped.as_deref().map(|s| trap_kind(&l, s));
        eprintln!("re-entrant input at {at}, value {value:?}: {kind:?}");
        match kind {
            None => assert_eq!(r.detached_held, 0, "{at}: a detached node is held"),
            Some(k) => assert!(
                ["bounds", "js_bad_handle"].contains(&k.as_str()),
                "{at}: stopped with {k}"
            ),
        }
    }
}

/// A7: `document.querySelector("body")` giving `null` stops the instance
/// (`js_bad_value`) before the program sees a handle.
#[test]
fn missing_body_stops() {
    let m = module(L1);
    let (l, shim) = lowered(&m);
    let Some(r) = run_node("l1_nobody", &l, &shim, &[], &[], r#"{"noBody":true}"#) else {
        return;
    };
    assert_eq!(trap_kind(&l, &r.stopped.unwrap()), "js_bad_value");
    assert!(r.dead);
}

/// The `host.web` binding checks each extern's signature against
/// `host.web`'s, and an extern that is neither `host.web`'s nor bound is
/// rejected.
#[test]
fn host_web_signatures_are_checked() {
    let opts = Options {
        host_web: true,
        ..Options::default()
    };
    let prog = |ext: &str, call: &str| {
        let src = format!(
            "onuri.ir 0\n{ext}\nexport(\"init\")\nfn @init() -> unit {{\n^entry:\n{call}\n    ret\n}}\n"
        );
        onuri_interp::parse::parse(&src).unwrap()
    };
    let good = prog(
        "extern fn @dom_create(u32) -> i32",
        "    %t = const u32 1\n    %n = call_extern @dom_create(%t)",
    );
    assert!(lower(&good, &opts).is_ok());
    let bad = prog(
        "extern fn @dom_create(i32) -> i32",
        "    %t = const i32 1\n    %n = call_extern @dom_create(%t)",
    );
    let e = lower(&bad, &opts).unwrap_err();
    assert!(e.msg.contains("host.web signature"), "{e:?}");
    let other = prog("extern fn @now() -> u64", "    %t = call_extern @now()");
    let e = lower(&other, &opts).unwrap_err();
    assert!(e.msg.contains("not a host.web import"), "{e:?}");
}

#[test]
fn renumbering_maps_handles_by_first_use() {
    let a: Vec<String> = ["body 1", "create 2 span", "value? 2 31", "append 1 2"]
        .map(String::from)
        .to_vec();
    let b: Vec<String> = ["body 100", "create 7 span", "value? 7 31", "append 100 7"]
        .map(String::from)
        .to_vec();
    assert_eq!(renumber(&a), renumber(&b));
    let c: Vec<String> = ["body 100", "create 7 span", "value? 7 31", "append 7 100"]
        .map(String::from)
        .to_vec();
    assert_ne!(renumber(&a), renumber(&c));
}

/// Writes L2 with the `host.web` binding (as shipped) and its shim for
/// `tests/browser/listen.html`, which runs it on a real DOM: listeners
/// (scheduling) and `replaceWith`. Manual only, through
/// `tests/browser/run.sh`.
#[test]
#[ignore = "writes a fixture of tests/browser/run.sh"]
fn browser_fixture() {
    let Some(out) = std::env::var_os("ONURI_BROWSER_OUT") else {
        return;
    };
    let out = std::path::PathBuf::from(out);
    let l = lower(
        &module(L2),
        &Options {
            host_web: true,
            ..Options::default()
        },
    )
    .unwrap();
    let shim = generate(&l.shim_spec(&[]).unwrap()).unwrap();
    std::fs::write(out.join("l2.wasm"), &l.wasm).unwrap();
    std::fs::write(out.join("l2shim.mjs"), &shim.js).unwrap();
}
