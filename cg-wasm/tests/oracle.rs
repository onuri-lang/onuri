//! Oracle test of the IR -> Wasm lowering (ADR-0019): every program of the
//! shared oracle corpus (`cg-x64/tests/corpus`: the pilot reference
//! programs and `cg-x64/tests/oracle/`) that falls inside the lowered
//! subset runs as a Wasm module on Node.js, and its output and end (return,
//! trap and its kind, runtime error) must equal the interpreter's on every
//! input case. Every program outside the subset must be rejected with
//! `unsupported_wasm`, and the test decides which programs those are on its
//! own (`in_subset`), so a program cannot drop out of the oracle by being
//! rejected.
//!
//! The Node.js host gives the `TaskHost` imports (`input_len`, `input`,
//! `output`) and `rand_seed` (the interpreter's fixed `Map` seed); `input(i)` past the end throws a host error, which counts as
//! the interpreter's runtime error. A trap is a `RuntimeError` whose stack
//! trace starts in one of the module's trap stubs, which names its kind
//! (`Lowered::traps`); running out of the engine's call stack is a
//! `RangeError`, which counts as `stack overflow`.
//!
//! Prints, with `--nocapture`:
//!
//! ```text
//! <n>/<n> programs pass on Node.js
//! <k> programs rejected with unsupported_wasm
//! cg-wasm node oracle: PASS
//! ```

mod common;
#[path = "../../cg-x64/tests/corpus/mod.rs"]
mod corpus;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use cg_wasm::lower::{Lowered, Options, UNSUPPORTED, lower};
use corpus::{End, Prog, interp, programs};
use onuri_interp::ir::{Module, Op, Ty};

/// The oracle's shadow stack: room for the deepest frames of the corpus
/// (`large_frame.oir` keeps 9 MiB live), as a native process gets from its
/// raised stack limit.
const ORACLE_STACK: u32 = 32 << 20;

/// Whether the program uses only what the lowering supports (decided here,
/// independently of the lowering's own checks).
fn in_subset(m: &Module) -> bool {
    let m = onuri_interp::ir::prune(m, &[]).unwrap();
    let narrow = |t: &Ty| matches!(t, Ty::Int { bits, .. } if *bits < 32);
    let ok_fn = m
        .fns
        .iter()
        .all(|f| f.attrs.interrupt.is_none() && !f.attrs.kernel && !f.attrs.gpu);
    let ok_ext = m
        .externs
        .iter()
        .all(|e| !e.params.iter().chain([&e.ret]).any(narrow));
    let ok_ops = m
        .fns
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
        .all(|i| {
            !matches!(
                i.op,
                Op::VolatileLoad(_)
                    | Op::VolatileStore(..)
                    | Op::IntToPtr(..)
                    | Op::FuncAddr(_)
                    | Op::GpuLocalId(_)
                    | Op::GpuWorkgroupId(_)
                    | Op::GpuBarrier
                    | Op::GpuSharedAlloc(_)
            )
        });
    ok_fn && ok_ext && ok_ops
}

/// The runner: one Node.js process for the whole corpus. Prints one line
/// per case: `R <program>\t<case>\t<end>\t<kind>\t<outputs, comma-separated>`.
const RUNNER: &str = r#"
import {readFileSync} from "node:fs";
import {Worker, isMainThread} from "node:worker_threads";
// The interpreter allows 65,536 frames; the main thread's ~1 MB of V8 stack
// does not hold `deep_recursion.onu`, so the corpus runs on a worker with a
// larger stack.
if (isMainThread) {
  new Worker(new URL(import.meta.url), {resourceLimits: {stackSizeMb: 256}});
} else {
const man = JSON.parse(readFileSync(new URL("manifest.json", import.meta.url), "utf8"));
class HostError extends Error {}
const lines = [];
for (const p of man) {
  const bytes = readFileSync(new URL(p.file, import.meta.url));
  if (!WebAssembly.validate(bytes)) { lines.push(`R ${p.name}\t-1\tinvalid\t\t`); continue; }
  const mod = new WebAssembly.Module(bytes);
  p.cases.forEach((c, k) => {
    const out = [];
    const js = {
      input_len: () => c.length,
      input: i => { i >>>= 0; if (i >= c.length) throw new HostError(`input(${i})`); return c[i]; },
      output: v => { if (out.length >= 1000000) throw new Error("output limit"); out.push(v >>> 0); },
      // the interpreter's fixed `Map` hash seed (interp::MAP_SEED); W7: no
      // output may depend on it
      rand_seed: () => 0x0123456789abcdefn,
    };
    let end = "ok", kind = "";
    try {
      new WebAssembly.Instance(mod, {js}).exports._start();
    } catch (e) {
      if (e instanceof HostError) end = "error";
      else if (e instanceof WebAssembly.RuntimeError) {
        end = "trap";
        const m = /wasm-function\[(\d+)\]/.exec(e.stack || "");
        kind = (m && p.traps[m[1]]) || ("not a trap stub: " + e.message);
      } else if (e instanceof RangeError && /call stack/i.test(e.message)) {
        end = "trap"; kind = "stack overflow";
      } else { end = "other"; kind = String(e).replace(/[\t\n]/g, " "); }
    }
    lines.push(`R ${p.name}\t${k}\t${end}\t${kind}\t${out.join(",")}`);
  });
}
console.log(lines.join("\n"));
console.log("DONE");
}
"#;

fn json_str(s: &str) -> String {
    format!("{s:?}")
}

fn manifest(progs: &[(&Prog, Lowered)]) -> String {
    let mut j = String::from("[");
    for (i, (p, l)) in progs.iter().enumerate() {
        if i > 0 {
            j.push(',');
        }
        let cases: Vec<String> = p
            .cases
            .iter()
            .map(|c| {
                format!(
                    "[{}]",
                    c.iter().map(u32::to_string).collect::<Vec<_>>().join(",")
                )
            })
            .collect();
        let traps: Vec<String> = l
            .traps
            .iter()
            .map(|(idx, k)| format!("\"{idx}\":{}", json_str(k)))
            .collect();
        let _ = write!(
            j,
            "{{\"name\":{},\"file\":\"p{i}.wasm\",\"cases\":[{}],\"traps\":{{{}}}}}",
            json_str(&p.name),
            cases.join(","),
            traps.join(",")
        );
    }
    j.push(']');
    j
}

fn end_name(e: &End) -> &'static str {
    match e {
        End::Ok => "ok",
        End::Trap => "trap",
        End::Error => "error",
    }
}

/// The interpreter's (output, end, trap kind) of every case, in parallel.
fn expected(progs: &[(&Prog, Lowered)]) -> HashMap<(String, usize), (Vec<u32>, String, String)> {
    let jobs: Vec<(&Prog, usize)> = progs
        .iter()
        .flat_map(|(p, _)| (0..p.cases.len()).map(move |k| (*p, k)))
        .collect();
    let next = AtomicUsize::new(0);
    let out = Mutex::new(HashMap::new());
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..cores {
            s.spawn(|| {
                while let Some(&(p, k)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let (o, end, kind) = interp(&p.module, &p.cases[k]);
                    let kind = if end == End::Trap { kind } else { "" };
                    out.lock().unwrap().insert(
                        (p.name.clone(), k),
                        (o, end_name(&end).to_string(), kind.to_string()),
                    );
                }
            });
        }
    });
    out.into_inner().unwrap()
}

#[test]
fn oracle_on_node() {
    let all = programs();
    let opts = Options {
        stack_size: ORACLE_STACK,
        ..Options::default()
    };
    let mut lowered = Vec::new();
    let mut rejected = Vec::new();
    let mut wrong = Vec::new();
    for p in &all {
        let want = in_subset(&p.module);
        match lower(&p.module, &opts) {
            Ok(l) => {
                if !want {
                    wrong.push(format!("{}: lowered, but it is outside the subset", p.name));
                }
                assert!(!l.has_start, "{}: W2, no start function", p.name);
                lowered.push((p, l));
            }
            Err(d) if d.kind == UNSUPPORTED => {
                if want {
                    wrong.push(format!(
                        "{}: inside the subset, rejected: {}",
                        p.name,
                        d.to_json()
                    ));
                }
                rejected.push(p.name.clone());
            }
            Err(d) => wrong.push(format!("{}: {}", p.name, d.to_json())),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(
        lowered.len() >= 100,
        "only {} oracle programs inside the subset",
        lowered.len()
    );

    let dir = common::work_dir("oracle");
    for (i, (_, l)) in lowered.iter().enumerate() {
        std::fs::write(dir.join(format!("p{i}.wasm")), &l.wasm).unwrap();
    }
    std::fs::write(dir.join("manifest.json"), manifest(&lowered)).unwrap();
    std::fs::write(dir.join("run.mjs"), RUNNER).unwrap();
    let want = expected(&lowered);
    let Some(out) = common::run(&dir, "run.mjs") else {
        common::skip("cg-wasm node oracle");
        return;
    };
    assert!(out.trim_end().ends_with("DONE"), "{out}");

    let mut got: HashMap<(String, usize), (Vec<u32>, String, String)> = HashMap::new();
    let mut failed = Vec::new();
    for line in out.lines().filter_map(|l| l.strip_prefix("R ")) {
        let f: Vec<&str> = line.split('\t').collect();
        assert_eq!(f.len(), 5, "runner line {line:?}");
        if f[2] == "invalid" {
            failed.push(format!("{}: WebAssembly.validate fails", f[0]));
            continue;
        }
        let outs = if f[4].is_empty() {
            vec![]
        } else {
            f[4].split(',').map(|v| v.parse().unwrap()).collect()
        };
        got.insert(
            (f[0].to_string(), f[1].parse().unwrap()),
            (outs, f[2].to_string(), f[3].to_string()),
        );
    }
    let mut passed = 0;
    for (p, _) in &lowered {
        let mut ok = true;
        for (k, c) in p.cases.iter().enumerate() {
            let key = (p.name.clone(), k);
            let w = &want[&key];
            match got.get(&key) {
                Some(g) if g == w => {}
                g => {
                    failed.push(format!(
                        "{} {c:?}: Node.js {g:?}, interpreter {w:?}",
                        p.name
                    ));
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            passed += 1;
        }
    }
    assert!(
        failed.is_empty(),
        "{} of {} programs fail on Node.js:\n{}",
        lowered.len() - passed,
        lowered.len(),
        failed.join("\n")
    );
    for r in &rejected {
        eprintln!("rejected with unsupported_wasm: {r}");
    }
    eprintln!("{passed}/{} programs pass on Node.js", lowered.len());
    eprintln!("{} programs rejected with unsupported_wasm", rejected.len());
    println!("cg-wasm node oracle: PASS");
}

/// The programs inside the subset exercise every instruction and terminator
/// the lowering supports, by operation, overflow mode and operand type (the
/// keys of the shared corpus, `heap.*` included since ADR-0021).
#[test]
fn oracle_covers_the_subset() {
    let mut seen = std::collections::HashSet::new();
    for p in programs().iter().filter(|p| in_subset(&p.module)) {
        for f in &p.module.fns {
            let ty = corpus::value_types(&p.module, f);
            for b in &f.blocks {
                for i in &b.insts {
                    seen.extend(corpus::op_keys(&i.op, &ty).unwrap_or_default());
                }
                seen.insert(corpus::term_key(&b.term).to_string());
            }
        }
    }
    let missing: Vec<String> = corpus::supported_keys()
        .into_iter()
        .filter(|k| !seen.contains(k))
        .collect();
    assert!(missing.is_empty(), "not covered: {missing:?}");
}
