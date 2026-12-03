//! `heap.*` on Wasm (ADR-0021 decision 1): the attack-list cases A8
//! (oversize allocations) and A10 (bad frees). The shared oracle
//! (`tests/oracle.rs`) checks ordinary allocation, reuse and the
//! collection programs against the interpreter; these are the failure
//! paths the oracle cannot compare (the interpreter's limits differ from a
//! real allocator's, spec/ir-v0.md "Allocation failure"). Prints
//! `cg-wasm node heap: PASS` when Node.js ran it.

mod common;

use cg_wasm::lower::{Lowered, Options, lower};

const HEAD: &str = "onuri.ir 0\nextern fn @output(u32) -> unit\n";

fn low(body: &str) -> Lowered {
    let src = format!("{HEAD}entry\nfn @main() -> unit {{\n^entry:\n{body}\n}}\n");
    let m = onuri_interp::parse::parse(&src).unwrap_or_else(|e| panic!("{e:?}\n{src}"));
    lower(&m, &Options::default()).unwrap_or_else(|e| panic!("{e:?}\n{src}"))
}

/// Runs each module's `_start` on Node.js: (end, trap kind, outputs).
fn run(name: &str, cases: &[(&str, Lowered)]) -> Option<Vec<(String, String, String)>> {
    let dir = common::work_dir(name);
    let mut man = String::from("[");
    for (i, (n, l)) in cases.iter().enumerate() {
        std::fs::write(dir.join(format!("m{i}.wasm")), &l.wasm).unwrap();
        let traps: Vec<String> = l
            .traps
            .iter()
            .map(|(k, t)| format!("\"{k}\":\"{t}\""))
            .collect();
        if i > 0 {
            man.push(',');
        }
        man.push_str(&format!(
            "{{\"name\":\"{n}\",\"file\":\"m{i}.wasm\",\"traps\":{{{}}}}}",
            traps.join(",")
        ));
    }
    man.push(']');
    std::fs::write(dir.join("man.json"), man).unwrap();
    std::fs::write(
        dir.join("t.mjs"),
        r#"
import {readFileSync} from "node:fs";
const man = JSON.parse(readFileSync(new URL("man.json", import.meta.url), "utf8"));
for (const p of man) {
  const out = [];
  const js = {output: v => out.push(v >>> 0)};
  let end = "ok", kind = "";
  try {
    new WebAssembly.Instance(new WebAssembly.Module(readFileSync(new URL(p.file, import.meta.url))), {js}).exports._start();
  } catch (e) {
    if (e instanceof WebAssembly.RuntimeError) {
      end = "trap";
      const m = /wasm-function\[(\d+)\]/.exec(e.stack || "");
      kind = (m && p.traps[m[1]]) || ("not a trap stub: " + e.message);
    } else { end = "other"; kind = String(e); }
  }
  console.log(`R ${p.name}\t${end}\t${kind}\t${out.join(",")}`);
}
console.log("DONE");
"#,
    )
    .unwrap();
    let out = common::run(&dir, "t.mjs")?;
    assert!(out.trim_end().ends_with("DONE"), "{out}");
    Some(
        out.lines()
            .filter_map(|l| l.strip_prefix("R "))
            .map(|l| {
                let f: Vec<&str> = l.split('\t').collect();
                (f[1].to_string(), f[2].to_string(), f[3].to_string())
            })
            .collect(),
    )
}

/// A8: a count whose size passes the allocator's limit traps for
/// `heap.alloc_n` and gives `false` (writing nothing) for
/// `heap.try_alloc_n`, for 32- and 64-bit counts.
#[test]
fn huge_counts_trap_or_fail() {
    let alloc64 = low("    %n = const u64 1099511627776\n    %p = heap.alloc_n u8, %n\n    ret");
    let alloc32 = low("    %n = const u32 4294967295\n    %p = heap.alloc_n u64, %n\n    ret");
    // just under the limit in elements, over it in bytes
    let alloc_mul = low("    %n = const u32 536870911\n    %p = heap.alloc_n u32, %n\n    ret");
    let try64 = low("    %d = stack.alloc ptr<u8, private>
    %n = const u64 18446744073709551615
    %ok = heap.try_alloc_n u8, %n, %d
    %v = zext.u32 %ok
    call_extern @output(%v)
    %one = const u64 1
    %ok2 = heap.try_alloc_n u8, %one, %d
    %v2 = zext.u32 %ok2
    call_extern @output(%v2)
    ret");
    let cases = [
        ("alloc64", alloc64),
        ("alloc32", alloc32),
        ("alloc_mul", alloc_mul),
        ("try64", try64),
    ];
    let Some(r) = run("heap_huge", &cases) else {
        common::skip("cg-wasm node heap");
        return;
    };
    for (end, kind, _) in &r[..3] {
        assert_eq!((end.as_str(), kind.as_str()), ("trap", "out of memory"));
    }
    assert_eq!(r[3], ("ok".into(), "".into(), "0,1".into()));
    println!("cg-wasm node heap: PASS");
}

/// A8: blocks of 1 GiB until memory cannot grow: `heap.try_alloc_n` gives
/// `false` (Wasm32 memory ends at 4 GiB), and nothing traps.
#[test]
fn growth_past_4_gib_fails() {
    let l = low("    %d = stack.alloc ptr<u8, private>
    %n = const u32 1073741824
    %z = const u32 0
    %one = const u32 1
    br ^loop(%z)
^loop(%k: u32):
    %ok = heap.try_alloc_n u8, %n, %d
    cond_br %ok, ^more(%k), ^done(%k)
^more(%j: u32):
    %j1 = add.wrap %j, %one
    br ^loop(%j1)
^done(%r: u32):
    call_extern @output(%r)
    ret");
    let Some(r) = run("heap_grow", &[("grow", l)]) else {
        common::skip("cg-wasm node heap");
        return;
    };
    let (end, _, out) = &r[0];
    assert_eq!(end, "ok");
    let n: u32 = out.parse().unwrap();
    assert!(n < 4, "{n} blocks of 1 GiB fit in a 32-bit memory");
}

/// A10: a free of anything but a live block traps `heap.free`: an interior
/// pointer, a second free, a stack pointer.
#[test]
fn bad_frees_trap() {
    let interior = low("    %p = heap.alloc [u32; 4]
    %i = const u32 1
    %q = elem.addr %p, %i
    heap.free %q
    ret");
    let double = low("    %p = heap.alloc u64
    heap.free %p
    heap.free %p
    ret");
    let stack = low("    %p = stack.alloc u64
    heap.free %p
    ret");
    // reuse after a good free: a freed block is handed out again
    let reuse = low("    %p = heap.alloc u64
    %v = const u64 7
    store %p, %v
    heap.free %p
    %q = heap.alloc u64
    store %q, %v
    %w = load %q
    %w32 = trunc.u32 %w
    call_extern @output(%w32)
    heap.free %q
    ret");
    let Some(r) = run(
        "heap_free",
        &[
            ("interior", interior),
            ("double", double),
            ("stack", stack),
            ("reuse", reuse),
        ],
    ) else {
        common::skip("cg-wasm node heap");
        return;
    };
    for (end, kind, _) in &r[..3] {
        assert_eq!((end.as_str(), kind.as_str()), ("trap", "heap.free"));
    }
    assert_eq!(r[3], ("ok".into(), "".into(), "7".into()));
}

/// No `heap.*`, no allocator (W8): its helpers and globals are not placed.
#[test]
fn no_heap_no_allocator() {
    let without = low("    %v = const u32 1\n    call_extern @output(%v)\n    ret");
    let with = low("    %p = heap.alloc u32\n    heap.free %p\n    ret");
    assert!(
        with.wasm.len() > without.wasm.len() + 100,
        "{} vs {}",
        with.wasm.len(),
        without.wasm.len()
    );
    assert!(without.traps.iter().all(|(_, k)| *k != "heap.free"));
}
