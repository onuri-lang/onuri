//! The adversarial regression corpus (`docs/process/adversarial-corpus.md`): attack programs
//! that reviewers wrote against the frontend's borrow, drop and context rules, each run through
//! the same pipeline and recorded as one canonical text observation.
//!
//! A program is either rejected (`reject`: the frontend's diagnostic kind, rule id and line;
//! `check-reject` for the IR checker) or accepted, and then run once per input case on the
//! interpreter and on every backend that lowers it: x86-64 (native, Linux x86-64 hosts only),
//! AArch64 (`a64-sim`), Thumb-2 (`thumb-sim`) and Wasm (Node.js). A backend that agrees with the interpreter
//! (same outputs, same end: normal, trap or runtime error) is recorded as `same`; one that
//! cannot lower the program as `n/a`; anything else as `DIFF` with what it did.
//!
//! Programs marked `// lib` are compiled in C-library mode (`compile_library`). They, and
//! programs that re-enter through the host (`// reenter:`, `// export:`, `// host re-enters on
//! `output``, or an `ext_call` extern), run on the interpreter with a host that re-enters the
//! program the way foreign code would; the native backends cannot model that host, so only the
//! interpreter run (and, for a library, whether `cg-a64` builds the `.so`) is recorded.
//! `// export: sym 0` calls that export with those arguments; the program's `host_*` externs
//! return zero and are logged (`calls=[…]`).
//!
//! A library with `#[export(jni = …)]` natives runs on the interpreter's JVM (`host.jni`,
//! RFC-0011 core step 4): the generated `JNI_OnLoad` against a HotSpot model that declares
//! each native, then one Java call per `// jni: method args…` line ([`jni_run`]).
//!
//! Wasm (`cg-wasm`, the Web L1 subset) runs on Node.js when it is installed. Without Node.js
//! (and for x64 off Linux x86-64) a column says only `lowered` or `n/a`: the runner compares
//! that much and skips the run result.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use onuri_interp::Diag;
use onuri_interp::front::{Candidate, compile_library, compile_with};
use onuri_interp::host::TaskHost;
use onuri_interp::interp::{Ext, Host, Machine, Memory, Outcome, Val};
use onuri_interp::ir::{Module, Ty};

/// One corpus entry: a `.onu` source file, a `.oir` IR file or a package directory (a
/// directory with a `main.onu`), named by its path relative to the corpus root.
pub struct Prog {
    pub rel: String,
    pub path: PathBuf,
}

/// Every program under `root`, one directory level of topics deep, sorted by name.
pub fn discover(root: &Path) -> Vec<Prog> {
    let mut out = Vec::new();
    let mut topics: Vec<PathBuf> = std::fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    topics.sort();
    for t in topics {
        let topic = t.file_name().unwrap().to_string_lossy().to_string();
        for e in std::fs::read_dir(&t).unwrap() {
            let p = e.unwrap().path();
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            let is_prog = if p.is_dir() {
                p.join("main.onu").is_file()
            } else {
                name.ends_with(".onu") || name.ends_with(".oir")
            };
            if is_prog {
                out.push(Prog {
                    rel: format!("{topic}/{name}"),
                    path: p,
                });
            }
        }
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    out
}

/// `// cases: 1 2 | 3 | ` (or `; cases:` in IR text) lists the inputs, one case per `|` group.
fn cases_of(src: &str) -> Vec<Vec<u32>> {
    src.lines()
        .find_map(|l| l.strip_prefix("// cases:").or(l.strip_prefix("; cases:")))
        .map(|c| {
            c.split('|')
                .map(|g| g.split_whitespace().map(|n| n.parse().unwrap()).collect())
                .collect()
        })
        .unwrap_or_else(|| vec![vec![]])
}

/// `// steps: N` (or `; steps:` in IR text): the program is run on the interpreter only, under
/// a budget of `N` steps.
fn steps_of(src: &str) -> Option<u64> {
    src.lines()
        .find_map(|l| l.strip_prefix("// steps:").or(l.strip_prefix("; steps:")))
        .map(|n| n.trim().parse().expect("`steps:` takes one number"))
}

fn diag(d: &Diag) -> String {
    let rule = d
        .extra
        .iter()
        .find(|(k, _)| *k == "rule")
        .map(|(_, v)| v.as_str());
    match rule {
        Some(r) => format!("{} rule={r} line={}", d.kind, d.line),
        // Without a rule id the message is the only thing that names the check.
        None => format!(
            "{} line={} msg={}",
            d.kind,
            d.line,
            d.msg.replace('\n', " ")
        ),
    }
}

/// Compiles a program the way its kind and markers say: `Err` holds the rejection line.
fn compile(path: &Path, src: &str, lib: bool) -> Result<Module, String> {
    if path.is_dir() {
        return onuri_interp::front::modules::compile_dir(path, Candidate::A)
            .map(|p| p.module)
            .map_err(|d| format!("reject {}", diag(&d)));
    }
    if path.extension().is_some_and(|e| e == "oir") {
        let m = onuri_interp::parse::parse(src).map_err(|d| format!("reject {}", diag(&d)))?;
        onuri_interp::check::verify(&m).map_err(|e| format!("verify-reject {}", diag(&e[0])))?;
        return Ok(m);
    }
    // `// candidate: c` compiles with memory candidate C (`#![memory(rc)]` classes), whose
    // class values are pointers to structs written by name only (ADR-0038 decision 8).
    let cand = if src.contains("// candidate: c") {
        Candidate::C
    } else {
        Candidate::A
    };
    let r = if lib {
        compile_library(src, cand)
    } else {
        compile_with(src, cand)
    };
    r.map_err(|d| format!("reject {}", diag(&d)))
}

/// The observation for one program: one or more lines, compared as text.
pub fn observe(path: &Path) -> String {
    let src = if path.is_dir() {
        std::fs::read_to_string(path.join("main.onu")).unwrap()
    } else {
        std::fs::read_to_string(path).unwrap()
    };
    let lib = src.contains("// lib");
    let m = match compile(path, &src, lib) {
        Ok(m) => m,
        Err(r) => return r,
    };
    if let Err(e) = onuri_interp::check::check(&m) {
        return format!("check-reject {}", diag(&e[0]));
    }
    let reentrant = lib
        || src.contains("// reenter:")
        || src.contains("// export:")
        || src.contains("// host re-enters on `output`")
        || m.externs.iter().any(|e| e.name == "@ext_call");
    if lib
        && !path.is_dir()
        && onuri_interp::front::jni::natives_of(&src).is_ok_and(|n| !n.is_empty())
    {
        return format!("accept\n{}", jni_run(&m, &src));
    }
    if reentrant {
        return format!("accept\n{}", host_run(&m, &src, lib));
    }
    let cases = cases_of(&src);
    if let Some(limit) = steps_of(&src) {
        // A program that may not end: only the interpreter has a budget (ADR-0042), so the
        // backends are lowered and not run.
        let mut lines = vec!["accept".to_string()];
        let x64 = cg_x64::lower::lower(&m).ok();
        let a64 = cg_a64::lower::lower(&m).ok();
        let lowered = |ok: bool| if ok { "lowered" } else { "n/a" };
        for c in &cases {
            let (run, steps) = interp_within(&m, c, Some(limit));
            lines.push(format!(
                "{c:?}: interp {} steps={steps} of {limit} | x64 {} | a64 {}",
                run.show(),
                lowered(x64.is_some()),
                lowered(a64.is_some())
            ));
        }
        return lines.join("\n");
    }
    format!("accept\n{}", observe_module(&m, &cases))
}

/// The run lines of an observation for a module that passed `check`: per case, the
/// interpreter's run and each backend's against it. For modules no source or IR text can
/// write (struct types have no text form), which a test builds in Rust.
pub fn observe_module(m: &Module, cases: &[Vec<u32>]) -> String {
    let mut lines = Vec::new();
    let x64 = cg_x64::lower::lower(m).ok();
    let a64 = cg_a64::lower::lower(m).ok();
    let wasm = run_wasm(m, cases);
    for (k, c) in cases.iter().enumerate() {
        let want = interp(m, c);
        let mut line = format!("{c:?}: interp {}", want.show());
        let x = match &x64 {
            Some(_) if !NATIVE_X64 => "lowered".to_string(),
            x => vs(&want, x.as_ref().map(|e| run_x64(e, c))),
        };
        line += &format!(" | x64 {x}");
        line += &format!(" | a64 {}", vs(&want, a64.as_ref().map(|e| run_a64(e, c))));
        line += &format!(" | thumb {}", vs(&want, run_thumb(m, c)));
        let w = match &wasm {
            Wasm::Unsupported => "n/a".to_string(),
            Wasm::NoNode => "lowered".to_string(),
            Wasm::Ran(runs) => vs(&want, runs.get(k).cloned()),
        };
        line += &format!(" | wasm {w}");
        lines.push(line);
    }
    lines.join("\n")
}

#[derive(PartialEq, Debug, Clone)]
enum End {
    Ok,
    Trap,
    /// A runtime error in the interpreter (exit status 2 natively).
    Error,
    /// Anything else a backend did: a signal, a fault, a time-out.
    Other(String),
}

#[derive(Clone)]
struct Run {
    out: Vec<u64>,
    end: End,
    /// Heap slots still live after the interpreter run, and those held by globals.
    heap: Option<(u64, u64)>,
    /// The interpreter's message for a runtime error, or the entry's return value.
    why: Option<String>,
}

impl Run {
    fn show(&self) -> String {
        let end = match &self.end {
            End::Ok => "ok".to_string(),
            End::Trap => "trap".to_string(),
            End::Error => "error".to_string(),
            End::Other(s) => s.clone(),
        };
        let heap = match self.heap {
            Some((live, held)) if live != 0 || held != 0 => format!(" live={live} held={held}"),
            _ => String::new(),
        };
        let why = self
            .why
            .as_ref()
            .map(|w| format!(" ({w})"))
            .unwrap_or_default();
        format!("{:?} {end}{why}{heap}", self.out)
    }
}

/// `same` when a backend run agrees with the interpreter's, `n/a` when it could not lower.
/// When the interpreter's test host lacks an extern the target provides (an embedded timer,
/// say), there is no reference run: the backend's own run is recorded as `ran …`.
fn vs(want: &Run, got: Option<Run>) -> String {
    let no_reference = want
        .why
        .as_ref()
        .is_some_and(|w| w.contains("host has no extern"));
    match got {
        None => "n/a".into(),
        Some(g) if no_reference => format!("ran {}", g.show()),
        Some(g) if g.out == want.out && g.end == want.end => "same".into(),
        Some(g) => format!("DIFF {}", g.show()),
    }
}

fn interp(m: &Module, input: &[u32]) -> Run {
    interp_within(m, input, None).0
}

/// The interpreter's run under a step budget (none: unmetered), and the steps it counted.
fn interp_within(m: &Module, input: &[u32], limit: Option<u64>) -> (Run, u64) {
    onuri_interp::interp::with_stack(|| {
        let mut vm = Machine::new(m, TaskHost::new(input.to_vec())).unwrap();
        vm.step_limit = limit;
        let (end, why) = match vm.run_entry() {
            // The entry's return value is not an output the backends print: record it here.
            Ok(Outcome::Returned(Val::Int { v, .. })) => (End::Ok, Some(format!("ret={v}"))),
            Ok(Outcome::Returned(Val::Bool(b))) => (End::Ok, Some(format!("ret={b}"))),
            Ok(_) => (End::Ok, None),
            Err(d) if d.kind == "trap" => (End::Trap, None),
            Err(d) => (End::Error, Some(format!("{}: {}", d.kind, d.msg))),
        };
        let run = Run {
            out: vm.host.output.iter().map(|&v| v as u64).collect(),
            end,
            heap: Some((vm.heap_live_slots(), vm.heap_held_by_globals())),
            why,
        };
        (run, vm.steps())
    })
}

/// Writes executables and starts processes under one lock: a child forked while another
/// thread still has an executable open for writing would make `exec` fail with ETXTBSY.
static EXEC_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn run_x64(elf: &[u8], input: &[u32]) -> Run {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::ExitStatusExt;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "onuri-adv-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let mut child = {
        let _g = EXEC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::fs::write(&path, elf).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::process::Command::new(&path)
            .args(input.iter().map(u32::to_string))
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap()
    };
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break Some(s);
        }
        if start.elapsed() > Duration::from_secs(20) {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    let mut stdout = String::new();
    use std::io::Read;
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut stdout)
        .unwrap();
    let _ = std::fs::remove_file(&path);
    let end = match status {
        None => End::Other("timeout".into()),
        Some(s) => match (s.code(), s.signal()) {
            (Some(0), _) => End::Ok,
            (Some(2), _) => End::Error,
            (_, Some(4)) => End::Trap,
            (c, sig) => End::Other(format!("exit {c:?} signal {sig:?}")),
        },
    };
    Run {
        out: stdout.lines().filter_map(|l| l.parse().ok()).collect(),
        end,
        heap: None,
        why: None,
    }
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
fn run_x64(_elf: &[u8], _input: &[u32]) -> Run {
    unreachable!("the x64 column is `lowered` on this host")
}

/// Whether this host runs the x86-64 executables. Elsewhere the `x64` column says only
/// whether the program lowers (`lowered` or `n/a`).
pub const NATIVE_X64: bool = cfg!(all(target_os = "linux", target_arch = "x86_64"));

/// How long one Node.js run (all cases of one program) may take.
const NODE_TIMEOUT: Duration = Duration::from_secs(60);

fn run_a64(elf: &[u8], input: &[u32]) -> Run {
    use a64_sim::{Config, Machine, Signal, Stop};
    let argv: Vec<String> = std::iter::once("prog".to_string())
        .chain(input.iter().map(u32::to_string))
        .collect();
    let argv: Vec<&[u8]> = argv.iter().map(|s| s.as_bytes()).collect();
    let mut sim = Machine::spawn(Config::default(), elf, &argv, &[]).unwrap();
    let stop = sim.run(2_000_000_000);
    let end = match stop {
        Stop::Exit(0) => End::Ok,
        Stop::Exit(2) => End::Error,
        Stop::Signal {
            sig: Signal::Ill, ..
        } => End::Trap,
        s => End::Other(format!("{s}")),
    };
    Run {
        out: String::from_utf8_lossy(&sim.stdout)
            .lines()
            .filter_map(|l| l.parse().ok())
            .collect(),
        end,
        heap: None,
        why: None,
    }
}

/// The Thumb image bakes the inputs in, so it is lowered once per case. `None`: no lowering.
fn run_thumb(m: &Module, input: &[u32]) -> Option<Run> {
    use cg_thumb::lower::{Options, lower};
    use thumb_sim::{CmsdkUart, Config, Machine, Stop};
    let o = Options {
        trace: true,
        max_ticks: 6,
        cycles_per_ms: 1000,
        input: input.to_vec(),
        uart_rx: 0,
    };
    let img = lower(m, &o).ok()?;
    let cfg = Config {
        vector_faults: true,
        ..Config::default()
    };
    let mut sim = Machine::with_mmio(cfg, CmsdkUart::uart0());
    sim.load_elf(&img.elf).unwrap();
    let stop = sim.run(200_000_000);
    let text = String::from_utf8_lossy(&sim.mmio.out).into_owned();
    let out = text
        .lines()
        .filter_map(|l| l.strip_prefix("O "))
        .map(|v| u64::from_str_radix(v.trim(), 16).unwrap())
        .collect();
    let trapped = text.lines().any(|l| l == "trap" || l == "stack overflow");
    let end = match stop {
        Stop::Breakpoint { imm: 0xAB, .. } if sim.r[0] == 0x18 => {
            match (sim.r[1] == 0x2_0026, trapped) {
                (true, _) => End::Ok,
                (false, true) => End::Trap,
                (false, false) => End::Error,
            }
        }
        s => End::Other(format!("{s:?}").chars().take(60).collect()),
    };
    Some(Run {
        out,
        end,
        heap: None,
        why: None,
    })
}

/// The Wasm column: not lowered (outside the subset `cg-wasm` supports), no Node.js on this
/// host (`?`, not compared), or one run per case.
enum Wasm {
    Unsupported,
    NoNode,
    Ran(Vec<Run>),
}

/// Node.js: `$ONURI_NODE`, then `node` on `PATH`, then the newest
/// `~/.nvm/versions/node/*/bin/node` (as `cg-wasm`'s tests look it up).
pub fn node() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("ONURI_NODE") {
        return Some(p.into());
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let c = dir.join("node");
            if c.is_file() {
                return Some(c);
            }
        }
    }
    let base = Path::new(&std::env::var_os("HOME")?).join(".nvm/versions/node");
    let mut found: Vec<(Vec<u32>, PathBuf)> = std::fs::read_dir(base)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let ver = name
                .trim_start_matches('v')
                .split('.')
                .map(|s| s.parse().ok())
                .collect::<Option<Vec<u32>>>()?;
            let bin = e.path().join("bin/node");
            bin.is_file().then_some((ver, bin))
        })
        .collect();
    found.sort();
    found.pop().map(|(_, p)| p)
}

/// Runs a module once per case (`argv`: module path, cases as JSON) with the `TaskHost`
/// imports; any other import throws a host error, as the interpreter's test host has no other
/// extern. Prints `<end>\t<outputs>` per case.
const WASM_RUNNER: &str = r#"
import {readFileSync} from "node:fs";
class HostError extends Error {}
const mod = new WebAssembly.Module(readFileSync(process.argv[2]));
const cases = JSON.parse(process.argv[3]);
for (const c of cases) {
  const out = [];
  const known = {
    input_len: () => c.length,
    input: i => { i >>>= 0; if (i >= c.length) throw new HostError(`input(${i})`); return c[i]; },
    output: v => { out.push(v >>> 0); },
    // the interpreter's fixed `Map` hash seed (interp::MAP_SEED), as in
    // cg-wasm/tests/oracle.rs
    rand_seed: () => 0x0123456789abcdefn,
  };
  const js = new Proxy(known, { get: (t, k) => t[k] ?? (() => { throw new HostError(String(k)); }) });
  let end = "ok";
  try {
    const start = new WebAssembly.Instance(mod, {js}).exports._start;
    // No `entry` function: the interpreter's runtime error.
    if (typeof start !== "function") throw new HostError("no entry");
    start();
  } catch (e) {
    if (e instanceof HostError) end = "error";
    else if (e instanceof WebAssembly.RuntimeError) end = "trap";
    else if (e instanceof RangeError && /call stack/i.test(e.message)) end = "trap";
    else end = "other: " + String(e).replace(/[\t\n]/g, " ").slice(0, 60);
  }
  console.log(`${end}\t${out.join(",")}`);
}
"#;

/// Whether `e` is declared as the `TaskHost` implements it (`WASM_RUNNER`'s imports), or is
/// not one of its externs (a call of any other import is the host's error).
fn task_host_signature(e: &onuri_interp::ir::Extern) -> bool {
    let int = |bits| Ty::Int {
        signed: false,
        bits,
    };
    let (params, ret) = match e.name.as_str() {
        "@input_len" => (vec![], int(32)),
        "@input" => (vec![int(32)], int(32)),
        "@output" => (vec![int(32)], Ty::Unit),
        "@rand_seed" => (vec![], int(64)),
        _ => return true,
    };
    e.params == params && e.ret == ret
}

fn run_wasm(m: &Module, cases: &[Vec<u32>]) -> Wasm {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let opts = cg_wasm::lower::Options {
        stack_size: 32 << 20,
        ..cg_wasm::lower::Options::default()
    };
    let Ok(l) = cg_wasm::lower::lower(m, &opts) else {
        return Wasm::Unsupported;
    };
    // This runner is the module's embedder and gives it the `TaskHost` imports: a module that
    // declares one of them with another signature is not one this host can run, as cg-x64,
    // cg-a64 and cg-thumb refuse it against their runtimes (#190 item 6; cg-wasm itself has
    // no fixed host to compare with).
    if !m.externs.iter().all(task_host_signature) {
        return Wasm::Unsupported;
    }
    let Some(node) = node() else {
        return Wasm::NoNode;
    };
    let dir = std::env::temp_dir().join(format!(
        "onuri-adv-wasm-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("run.mjs"), WASM_RUNNER).unwrap();
    std::fs::write(dir.join("p.wasm"), &l.wasm).unwrap();
    let json = format!(
        "[{}]",
        cases
            .iter()
            .map(|c| format!(
                "[{}]",
                c.iter().map(u32::to_string).collect::<Vec<_>>().join(",")
            ))
            .collect::<Vec<_>>()
            .join(",")
    );
    // Forked under the lock, so it cannot inherit an x64 executable still open for writing.
    let mut child = {
        let _g = EXEC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::process::Command::new(node)
            .arg(dir.join("run.mjs"))
            .arg(dir.join("p.wasm"))
            .arg(json)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap()
    };
    // Read stdout on a thread (a full pipe would block the child) and kill a run that hangs.
    let mut pipe = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut pipe, &mut s).map(|_| s)
    });
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s.to_string();
        }
        if start.elapsed() > NODE_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            break format!("a time-out after {} s", NODE_TIMEOUT.as_secs());
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let stdout = reader.join().unwrap().unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let mut runs: Vec<Run> = stdout
        .lines()
        .map(|l| {
            let (end, outs) = l.split_once('\t').unwrap_or((l, ""));
            Run {
                out: outs.split(',').filter_map(|v| v.parse().ok()).collect(),
                end: match end {
                    "ok" => End::Ok,
                    "trap" => End::Trap,
                    "error" => End::Error,
                    e => End::Other(e.to_string()),
                },
                heap: None,
                why: None,
            }
        })
        .collect();
    // A Node.js process that died leaves cases without a line.
    while runs.len() < cases.len() {
        runs.push(Run {
            out: Vec::new(),
            end: End::Other(format!("node ended with {status}")),
            heap: None,
            why: None,
        });
    }
    Wasm::Ran(runs)
}

/// A host that records `output(u32)` and re-enters the program at `reenter` (an IR function
/// name the compiler cannot see, as `dlsym` would find it) from `ext_call()`, or from the
/// first `output` when `out_reenter` is set.
#[derive(Default)]
struct Reentry {
    out: Vec<u64>,
    reenter: Option<String>,
    /// Re-enter only at this `ext_call` (0-based), or at every one when `None`.
    at: Option<usize>,
    ext_calls: usize,
    out_reenter: bool,
    /// The program's `host_*` externs (a C library's host callbacks) and their result types:
    /// each call is logged and returns zero.
    host_fns: std::collections::HashMap<String, Ty>,
    calls: Vec<String>,
}

/// The zero value of a scalar type.
fn zero(t: &Ty) -> Val {
    match t {
        Ty::Int { signed, bits } => Val::Int {
            v: 0,
            signed: *signed,
            bits: *bits,
        },
        Ty::Bool => Val::Bool(false),
        _ => Val::Unit,
    }
}

/// `n` as an argument of type `t`.
fn arg(t: &Ty, n: u64) -> Val {
    match t {
        Ty::Int { signed, bits } => Val::Int {
            v: n,
            signed: *signed,
            bits: *bits,
        },
        Ty::Bool => Val::Bool(n != 0),
        t => panic!("`// export:` argument of type {t:?}"),
    }
}

impl Host for Reentry {
    fn call(&mut self, name: &str, args: &[Val], _mem: &mut Memory) -> Result<Ext, String> {
        match (name, args) {
            ("output", [Val::Int { v, .. }]) => {
                self.out.push(*v);
                if self.out_reenter {
                    self.out_reenter = false;
                    if let Some(f) = &self.reenter {
                        return Ok(Ext::Reenter(f.clone()));
                    }
                }
                Ok(Ext::Ret(Val::Unit))
            }
            ("ext_call", []) => {
                let k = self.ext_calls;
                self.ext_calls += 1;
                Ok(match &self.reenter {
                    Some(f) if self.at.is_none_or(|a| a == k) => Ext::Reenter(f.clone()),
                    _ => Ext::Ret(Val::Unit),
                })
            }
            _ if self.host_fns.contains_key(name) => {
                self.calls.push(name.to_string());
                Ok(Ext::Ret(zero(&self.host_fns[name])))
            }
            _ => Err(format!("unknown extern `{name}`")),
        }
    }
    fn mmio_read(&mut self, _addr: u64, _bits: u8) -> u64 {
        0
    }
    fn mmio_write(&mut self, _addr: u64, _value: u64) {}
}

/// One argument of a `// jni:` call, by the Java type `d` of its descriptor: an integer, a
/// float, `true`/`false` (or a raw `jboolean` byte), `null`, `s:text` (a `String`; `_` is not
/// special, the text has no spaces), `u:d800,41` (a `String` of these UTF-16 units, hex),
/// `obj:java/lang/Integer` (an instance of that class) or `ref:0x77000010` (a raw reference).
fn jni_arg(d: &str, a: &str) -> onuri_interp::jni_host::JVal {
    use onuri_interp::jni_host::{JVal, Obj};
    let bad = || -> ! { panic!("`// jni:` argument `{a}` for the Java type `{d}`") };
    if let Some(r) = a.strip_prefix("ref:") {
        let r = r.trim_start_matches("0x");
        return JVal::Ref(u64::from_str_radix(r, 16).unwrap_or_else(|_| bad()));
    }
    match d {
        "Z" => JVal::Z(match a {
            "true" => 1,
            "false" => 0,
            n => n.parse().unwrap_or_else(|_| bad()),
        }),
        "B" => JVal::B(a.parse().unwrap_or_else(|_| bad())),
        "C" => JVal::C(a.parse().unwrap_or_else(|_| bad())),
        "S" => JVal::S(a.parse().unwrap_or_else(|_| bad())),
        "I" => JVal::I(a.parse().unwrap_or_else(|_| bad())),
        "J" => JVal::J(a.parse().unwrap_or_else(|_| bad())),
        "F" => JVal::F(a.parse().unwrap_or_else(|_| bad())),
        "D" => JVal::D(a.parse().unwrap_or_else(|_| bad())),
        _ if a == "null" => JVal::L(None),
        _ => JVal::L(Some(if let Some(t) = a.strip_prefix("s:") {
            Obj::Str(t.encode_utf16().collect())
        } else if let Some(u) = a.strip_prefix("u:") {
            Obj::Str(
                u.split(',')
                    .filter(|x| !x.is_empty())
                    .map(|x| u16::from_str_radix(x, 16).unwrap_or_else(|_| bad()))
                    .collect(),
            )
        } else if let Some(c) = a.strip_prefix("obj:") {
            Obj::Other(c.to_string())
        } else {
            bad()
        })),
    }
}

/// A JNI library on `host.jni`: the load, then each `// jni: method args…` call in order on
/// one machine (`// jni: @thread` continues on a new Java thread). One line per step: the
/// result, the exception left pending (then cleared, as a Java caller that catches it), or
/// the trap or host error that stopped the call.
fn jni_run(m: &Module, src: &str) -> String {
    use onuri_interp::jni_host::{JVal, JniHost, Model, Obj};
    let natives = onuri_interp::front::jni::natives_of(src).unwrap();
    let short = |s: &str| -> String { s.chars().take(200).collect() };
    let show = |v: &JVal| match v {
        JVal::L(Some(Obj::Str(u))) => match String::from_utf16(u) {
            Ok(t) => format!("String({t:?})"),
            Err(_) => format!("String({u:x?})"),
        },
        v => format!("{v:?}"),
    };
    let mut lines = onuri_interp::interp::with_stack(|| {
        let mut vm = Machine::new(m, JniHost::new(Model::for_source(src).unwrap())).unwrap();
        let mut out = Vec::new();
        let pending = |vm: &mut Machine<JniHost>| match vm.host.jvm.pending() {
            Some((c, msg)) => {
                vm.host.jvm.clear_pending();
                format!(" pending={c}({msg:?})")
            }
            None => String::new(),
        };
        let load = match vm.jni_on_load() {
            Ok(v) => format!("load={v}"),
            Err(d) if d.kind == "trap" => format!("load trap {}", short(&d.msg)),
            Err(d) => format!("load error {}", short(&d.msg)),
        };
        let p = pending(&mut vm);
        out.push(format!(
            "host: jni {load}{p} natives={} globals={}",
            vm.host.jvm.natives.len(),
            vm.host.jvm.global_count()
        ));
        for l in src.lines() {
            let Some(call) = l.strip_prefix("// jni: ") else {
                continue;
            };
            let mut it = call.split_whitespace();
            let name = it.next().expect("`// jni:` names a method");
            if name == "@thread" {
                let t = vm.host.jvm.new_thread(true);
                vm.host.jvm.set_thread(t);
                out.push(format!("jni @thread {t}"));
                continue;
            }
            let n = natives
                .iter()
                .find(|n| n.method == name)
                .unwrap_or_else(|| panic!("`// jni: {name}`: no such native"));
            let args: Vec<&str> = it.collect();
            let ptys = n.desc[1..n.desc.find(')').unwrap()].to_string();
            // The parameters of the descriptor, one string each.
            let mut tys = Vec::new();
            let b: Vec<char> = ptys.chars().collect();
            let mut i = 0;
            while i < b.len() {
                let s0 = i;
                while b[i] == '[' {
                    i += 1;
                }
                if b[i] == 'L' {
                    while b[i] != ';' {
                        i += 1;
                    }
                }
                i += 1;
                tys.push(b[s0..i].iter().collect::<String>());
            }
            assert_eq!(tys.len(), args.len(), "`// jni: {call}` arguments");
            let vals: Vec<JVal> = tys.iter().zip(&args).map(|(d, a)| jni_arg(d, a)).collect();
            let recv = (!n.is_static).then(|| Obj::Other(n.class.clone()));
            let r = match vm.call_native(&n.class, &n.method, &n.desc, recv, &vals) {
                Ok(v) => show(&v),
                Err(d) if d.kind == "trap" => format!("trap {}", short(&d.msg)),
                Err(d) => format!("error {}", short(&d.msg)),
            };
            let p = pending(&mut vm);
            out.push(format!(
                "jni {call}: {r}{p} locals={} globals={}",
                vm.host.jvm.local_count(),
                vm.host.jvm.global_count()
            ));
        }
        out
    });
    let so = cg_a64::lower::lower_so(
        m,
        &cg_a64::lower::SoOptions {
            soname: "libadv.so".into(),
            needed: vec![],
        },
    );
    lines[0] += if so.is_ok() {
        " | a64-so ok"
    } else {
        " | a64-so n/a"
    };
    lines.join("\n")
}

fn host_run(m: &Module, src: &str, lib: bool) -> String {
    let mut host = Reentry::default();
    for l in src.lines() {
        if let Some(r) = l.strip_prefix("// reenter: ") {
            let mut it = r.split_whitespace();
            host.reenter = it.next().map(|s| s.to_string());
            host.at = it.next().map(|s| s.parse().unwrap());
        }
    }
    host.out_reenter = src.contains("// host re-enters on `output`");
    host.host_fns = m
        .externs
        .iter()
        .filter_map(|e| {
            let n = e.name.trim_start_matches('@');
            n.starts_with("host_")
                .then(|| (n.to_string(), e.ret.clone()))
        })
        .collect();
    // `// export: sym 1 2` calls the export `sym` with those arguments, typed as its parameters.
    let export = src.lines().find_map(|l| {
        let mut it = l.strip_prefix("// export: ")?.split_whitespace();
        let sym = it.next()?.to_string();
        let f = m
            .fns
            .iter()
            .find(|f| f.attrs.export.as_deref() == Some(sym.as_str()))
            .unwrap_or_else(|| panic!("no export `{sym}`"));
        let args: Vec<Val> = it
            .zip(&f.params)
            .map(|(n, (_, t))| arg(t, n.parse().unwrap()))
            .collect();
        assert_eq!(args.len(), f.params.len(), "`// export: {sym}` arguments");
        Some((sym, args))
    });
    let mut line = onuri_interp::interp::with_stack(|| {
        let mut vm = Machine::new(m, host).unwrap();
        let r = match &export {
            Some((e, args)) => vm.call_export(e, args.clone()),
            None => vm.run_entry(),
        };
        let r = match r {
            Ok(Outcome::Returned(Val::Unit)) => "ok".to_string(),
            Ok(Outcome::Returned(Val::Int { v, .. })) => format!("ok ret={v}"),
            Ok(o) => format!("ok {o:?}"),
            Err(d) if d.kind == "trap" => format!("trap {}", d.msg),
            Err(d) => format!("error {}", d.kind),
        };
        let (live, held) = (vm.heap_live_slots(), vm.heap_held_by_globals());
        let calls = if vm.host.calls.is_empty() {
            String::new()
        } else {
            format!(" calls={:?}", vm.host.calls)
        };
        format!(
            "host: interp {:?} {r}{calls} live={live} held={held}",
            vm.host.out
        )
    });
    if lib {
        let so = cg_a64::lower::lower_so(
            m,
            &cg_a64::lower::SoOptions {
                soname: "libadv.so".into(),
                needed: vec!["libhost.so".into()],
            },
        );
        line += if so.is_ok() {
            " | a64-so ok"
        } else {
            " | a64-so n/a"
        };
    }
    line
}
