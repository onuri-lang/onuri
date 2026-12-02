//! Oracle tests for the IR -> AArch64 lowering: every program of the shared
//! oracle corpus (`cg-x64/tests/corpus`: the pilot reference programs and
//! `cg-x64/tests/oracle/`) runs on the reference interpreter and as a static
//! AArch64 executable on `a64-sim`; output and end (exit, runtime error,
//! trap) must agree. On a Linux arm64 host the same executables also run
//! natively, and with `ONURI_QEMU_AARCH64=1` under `qemu-aarch64`
//! (ADR-0010 decision 7: the CI runner confirms what `a64-sim` shows).
//!
//! A program that cannot pass yet is listed in [`SKIP`] with the reason. A
//! listed program that passes fails the test, so the list only shrinks.
//!
//! Each oracle run prints fixed lines for CI to grep (run with
//! `--nocapture`), `<on>` being `a64-sim`, `native arm64` or `qemu-aarch64`:
//!
//! ```text
//! 130/130 programs pass on <on>
//! 102 passing programs make calls
//! 0 programs skipped
//! ```
//!
//! For example, on the arm64 runner:
//! `cargo test -p cg-a64 --test oracle native_oracle -- --nocapture 2>&1 | tee a64.log`
//! then `grep -E '^([0-9]+)/\1 programs pass on native arm64$' a64.log`.

#[path = "../../cg-x64/tests/corpus/mod.rs"]
mod corpus;

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use a64_sim::{Config, Machine, Signal, Stop};
use cg_a64::lower::lower;
use corpus::{End, Prog, check_coverage, interp, programs, root};
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::ir::{Module, Op};

/// Programs that do not pass yet, with the reason. Criterion 1a needs this
/// empty.
const SKIP: &[(&str, &str)] = &[];

/// At most this many instructions per run on the simulator.
const STEP_LIMIT: u64 = 4_000_000_000;

/// How a run ended natively: output lines and the end, or why it is not
/// comparable (a signal other than SIGILL, an unsupported instruction...).
type Run = Result<(Vec<u32>, End), String>;

/// Runs one case: (program name, executable, inputs).
type Runner<'a> = &'a (dyn Fn(&str, &[u8], &[u32]) -> Run + Sync);

fn lines(out: &[u8]) -> Result<Vec<u32>, String> {
    String::from_utf8_lossy(out)
        .lines()
        .map(|l| l.parse().map_err(|_| format!("bad output line {l:?}")))
        .collect()
}

/// Runs `elf` with these inputs on `a64-sim`.
fn run_sim(elf: &[u8], args: &[u32], cfg: Config) -> (Stop, Machine) {
    let argv: Vec<String> = std::iter::once("prog".to_string())
        .chain(args.iter().map(u32::to_string))
        .collect();
    let argv: Vec<&[u8]> = argv.iter().map(|s| s.as_bytes()).collect();
    let mut m = Machine::spawn(cfg, elf, &argv, &[]).unwrap();
    let stop = m.run(STEP_LIMIT);
    (stop, m)
}

fn sim(elf: &[u8], args: &[u32]) -> Run {
    let (stop, m) = run_sim(elf, args, Config::default());
    let end = match stop {
        Stop::Exit(0) => End::Ok,
        Stop::Exit(2) => End::Error,
        Stop::Signal {
            sig: Signal::Ill, ..
        } => End::Trap,
        s => return Err(format!("{s}")),
    };
    Ok((lines(&m.stdout)?, end))
}

/// Calls to IR functions (not only to the runtime's externs).
fn makes_calls(m: &Module) -> bool {
    m.fns
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
        .any(|i| matches!(i.op, Op::Call(..)))
}

/// Runs every case of every program with `run`; returns the names of the
/// programs that pass and the failures.
fn oracle(progs: &[Prog], run: Runner) -> (Vec<String>, Vec<String>) {
    let next = AtomicUsize::new(0);
    let passed = Mutex::new(Vec::new());
    let failed = Mutex::new(Vec::new());
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..cores {
            s.spawn(|| {
                while let Some(p) = progs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let elf = match lower(&p.module) {
                        Ok(e) => e,
                        Err(e) => {
                            failed
                                .lock()
                                .unwrap()
                                .push(format!("{}: lower: {e}", p.name));
                            continue;
                        }
                    };
                    let mut ok = true;
                    for c in &p.cases {
                        let (want_out, want_end, _) = interp(&p.module, c);
                        let want = Ok((want_out, want_end));
                        let got = run(&p.name, &elf, c);
                        if got != want {
                            ok = false;
                            failed.lock().unwrap().push(format!(
                                "{} {c:?}: got {got:?}, interpreter {want:?}",
                                p.name
                            ));
                            break;
                        }
                    }
                    if ok {
                        passed.lock().unwrap().push(p.name.clone());
                    }
                }
            });
        }
    });
    let mut passed = passed.into_inner().unwrap();
    passed.sort();
    (passed, failed.into_inner().unwrap())
}

/// The corpus split into the programs that must pass and the skipped ones.
fn corpus() -> (Vec<Prog>, Vec<Prog>) {
    let all = programs();
    for (name, _) in SKIP {
        assert!(
            all.iter().any(|p| p.name == *name),
            "SKIP names {name}, which is not in the corpus"
        );
    }
    all.into_iter()
        .partition(|p| !SKIP.iter().any(|(n, _)| *n == p.name))
}

/// Checks the result of a backend's oracle run and prints the pass lines.
fn report(progs: &[Prog], passed: &[String], failed: &[String], skipped: &[Prog], on: &str) {
    assert!(
        failed.is_empty(),
        "{} of {} programs fail on {on}:\n{}",
        failed.len(),
        progs.len(),
        failed.join("\n")
    );
    let calls = progs
        .iter()
        .filter(|p| makes_calls(&p.module) && passed.contains(&p.name))
        .count();
    for p in skipped {
        let why = SKIP.iter().find(|(n, _)| *n == p.name).unwrap().1;
        eprintln!("skipped {}: {why}", p.name);
    }
    eprintln!("{}/{} programs pass on {on}", passed.len(), progs.len());
    eprintln!("{calls} passing programs make calls");
    eprintln!("{} programs skipped", skipped.len());
}

/// Criterion 1a: at least 100 programs, and the ones that must pass cover
/// every instruction the lowering supports (the same set as on x86-64: the
/// two lowerings accept the same IR apart from host.net).
#[test]
fn oracle_covers_every_supported_instruction() {
    let (progs, _) = corpus();
    assert!(progs.len() >= 100, "only {} oracle programs", progs.len());
    check_coverage(&progs);
}

#[test]
fn sim_oracle() {
    let (progs, skipped) = corpus();
    let (passed, failed) = oracle(&progs, &|_, elf, c| sim(elf, c));
    report(&progs, &passed, &failed, &skipped, "a64-sim");
    // A skipped program that now passes must leave the list.
    let (now, _) = oracle(&skipped, &|_, elf, c| sim(elf, c));
    assert!(
        now.is_empty(),
        "skipped programs that pass now; remove them from SKIP: {now:?}"
    );
}

/// Writes executables and starts processes under one lock, so that no child
/// inherits an executable still open for writing (ETXTBSY).
#[cfg(unix)]
static EXEC_LOCK: Mutex<()> = Mutex::new(());

/// Runs `elf` as a process: natively, or under `qemu-aarch64` when `qemu`.
#[cfg(unix)]
fn process(name: &str, elf: &[u8], args: &[u32], qemu: bool) -> Run {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::ExitStatusExt;
    let path = std::env::temp_dir().join(format!("cg-a64-oracle-{}-{name}", std::process::id()));
    let child = {
        let _g = EXEC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if !path.exists() {
            std::fs::write(&path, elf).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut cmd = if qemu {
            let mut c = std::process::Command::new("qemu-aarch64");
            c.arg(&path);
            c
        } else {
            std::process::Command::new(&path)
        };
        cmd.args(args.iter().map(u32::to_string))
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?
    };
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let end = match (out.status.code(), out.status.signal()) {
        (Some(0), _) => End::Ok,
        (Some(2), _) => End::Error,
        (_, Some(4)) => End::Trap,
        (code, sig) => return Err(format!("exit {code:?}, signal {sig:?}")),
    };
    Ok((lines(&out.stdout)?, end))
}

#[cfg(unix)]
fn process_oracle(qemu: bool, on: &str) {
    let (progs, skipped) = corpus();
    let (passed, failed) = oracle(&progs, &|name, elf, c| process(name, elf, c, qemu));
    for p in progs.iter().chain(&skipped) {
        let path =
            std::env::temp_dir().join(format!("cg-a64-oracle-{}-{}", std::process::id(), p.name));
        let _ = std::fs::remove_file(path);
    }
    report(&progs, &passed, &failed, &skipped, on);
}

/// The oracle on the arm64 CI runner (ADR-0010 decision 7).
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
#[test]
fn native_oracle() {
    process_oracle(false, "native arm64");
}

/// The `qemu-aarch64` fallback (ADR-0010 decision 7), when asked for.
#[cfg(unix)]
#[test]
fn qemu_oracle() {
    if std::env::var_os("ONURI_QEMU_AARCH64").is_none() {
        return;
    }
    process_oracle(true, "qemu-aarch64");
}

fn compile_src(src: &str) -> Module {
    onuri_interp::parse::parse(src).unwrap_or_else(|d| panic!("{}", d.to_json()))
}

/// `body` as the entry block of `@main`, which may print with `@output`.
fn main_with(body: &str) -> Module {
    compile_src(&format!(
        "onuri.ir 0\nextern fn @output(u32) -> unit\nentry\nfn @main() -> unit {{\n^entry:\n{body}\n}}\n"
    ))
}

const OOM: &str = "trap: heap allocation failed";
const BAD_FREE: &str = "trap: heap.free of a pointer not live";

/// The heap's failure traps write the same message as on x86-64, then die
/// by SIGILL: a block too big for any address space, a double free, an
/// interior pointer and a stack pointer.
#[test]
fn heap_traps_write_their_message() {
    for (name, body, msg) in [
        (
            "huge",
            "    %p = heap.alloc [u8; 1152921504606846976]\n    ret",
            OOM,
        ),
        (
            "double",
            "    %p = heap.alloc u64\n    heap.free %p\n    heap.free %p\n    ret",
            BAD_FREE,
        ),
        (
            "interior",
            "    %p = heap.alloc [u64; 4]\n    %i = const u32 1\n    %q = elem.addr %p, %i\n    heap.free %q\n    ret",
            BAD_FREE,
        ),
        (
            "stack",
            "    %p = stack.alloc [u64; 4]\n    heap.free %p\n    ret",
            BAD_FREE,
        ),
    ] {
        let elf = lower(&main_with(body)).unwrap();
        let (stop, m) = run_sim(&elf, &[], Config::default());
        assert!(
            matches!(
                stop,
                Stop::Signal {
                    sig: Signal::Ill,
                    ..
                }
            ),
            "{name}: {stop}"
        );
        let err = String::from_utf8_lossy(&m.stderr);
        assert!(err.contains(msg), "{name}: stderr {err:?}");
    }
}

/// First fit skips a free block that is too small and takes a later one,
/// and `heap.try_alloc_n` of a size past any address space gives `false`
/// while a plain allocation still works.
#[test]
fn heap_reuse_and_try_alloc() {
    let body = "    %z = const u32 2
    %small = heap.alloc [u32; 4]
    %big = heap.alloc [u32; 64]
    %s0 = elem.addr %small, %z
    %b0 = elem.addr %big, %z
    %v1 = const u32 111
    %v2 = const u32 222
    store %s0, %v1
    store %b0, %v2
    heap.free %big
    heap.free %small
    %c = heap.alloc [u32; 64]
    %c0 = elem.addr %c, %z
    %w1 = load %c0
    call_extern @output(%w1)
    %d = heap.alloc [u32; 4]
    %d0 = elem.addr %d, %z
    %w2 = load %d0
    call_extern @output(%w2)
    %dst = stack.alloc ptr<u8, private>
    %huge = const u64 1152921504606846976
    %ok = heap.try_alloc_n u8, %huge, %dst
    %r = zext.u32 %ok
    call_extern @output(%r)
    %n = const u64 100
    %ok2 = heap.try_alloc_n u8, %n, %dst
    %r2 = zext.u32 %ok2
    call_extern @output(%r2)
    ret";
    let elf = lower(&main_with(body)).unwrap();
    let (stop, m) = run_sim(&elf, &[], Config::default());
    assert_eq!(stop, Stop::Exit(0));
    assert_eq!(lines(&m.stdout).unwrap(), vec![222, 111, 0, 1]);
}

/// `large_frame.oir` runs 9 nested 1 MiB frames. With room it matches the
/// interpreter; with an 8 MiB stack it runs out and dies by SIGSEGV below
/// the stack (big frames are probed page by page, never stepped over).
#[test]
fn stack_overflow_faults_below_the_stack() {
    let src = std::fs::read_to_string(root().join("cg-x64/tests/oracle/large_frame.oir")).unwrap();
    let elf = lower(&compile_src(&src)).unwrap();
    let (stop, m) = run_sim(&elf, &[8], Config::default());
    assert_eq!(stop, Stop::Exit(0));
    assert_eq!(String::from_utf8_lossy(&m.stdout), "36036\n131070\n");
    let small = Config {
        stack_size: 8 << 20,
        ..Config::default()
    };
    let (stop, _) = run_sim(&elf, &[8], small);
    let bottom = a64_sim::STACK_TOP - (8 << 20);
    match stop {
        Stop::Signal {
            sig: Signal::Segv,
            addr,
            ..
        } => assert!(addr < bottom && addr >= bottom - 4096, "{addr:#x}"),
        s => panic!("{s}"),
    }
}

/// RFC-0008: a package of several modules lowers to one image; its exported
/// function keeps its symbol in the ELF symbol table, and it matches the
/// interpreter on every case of its root file.
#[test]
fn package_keeps_exported_symbols() {
    let dir = root().join("interp/tests/modules/calc");
    let p = onuri_interp::front::modules::compile_dir(&dir, Candidate::A)
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
    let elf = lower(&p.module).unwrap();
    let syms = cg_a64::elf::symbols(&elf);
    assert_eq!(syms.len(), 1, "{syms:?}");
    assert_eq!(syms[0].0, "onuri_mix");
    let cases = corpus::cases_of(&std::fs::read_to_string(dir.join("main.onu")).unwrap());
    assert!(cases.len() >= 4);
    for c in &cases {
        let (want_out, want_end, _) = interp(&p.module, c);
        assert_eq!(sim(&elf, c), Ok((want_out, want_end)), "{c:?}");
    }
}

fn rejects(src: &str, what: &str) {
    let m = compile_src(src);
    let e = lower(&m).expect_err(what);
    assert!(e.contains(what), "`{e}` does not mention `{what}`");
}

#[test]
fn rejects_unsupported_programs() {
    let wrap = |body: &str| {
        format!("onuri.ir 0\nentry\nfn @main() -> unit {{\n^entry:\n{body}\n    ret\n}}\n")
    };
    rejects(
        &wrap(
            "    %a = const u32 4\n    %p = inttoptr %a, ptr<volatile u32, private>\n    %v = volatile.load %p",
        ),
        "volatile",
    );
    rejects(&wrap("    gpu.barrier"), "gpu");
    rejects(
        "onuri.ir 0\nhandler(interrupt(3))\nfn @h() -> unit {\n^entry:\n    ret\n}\nentry\nfn @main() -> unit {\n^entry:\n    ret\n}\n",
        "handler",
    );
    rejects(
        "onuri.ir 0\nextern fn @net_accept() -> i32\nentry\nfn @main() -> unit {\n^entry:\n    ret\n}\n",
        "not supported by the native runtime",
    );
    rejects(
        "onuri.ir 0\nextern fn @output(u64) -> unit\nentry\nfn @main() -> unit {\n^entry:\n    ret\n}\n",
        "wrong signature",
    );
    rejects(
        "onuri.ir 0\nfn @main() -> unit {\n^entry:\n    ret\n}\n",
        "no `entry`",
    );
    rejects(
        "onuri.ir 0\nentry\nfn @main(%a: u32) -> unit {\n^entry:\n    ret\n}\n",
        "no parameters",
    );
    rejects(&wrap("    %x = const u8 256"), "does not fit");
    rejects(
        &wrap("    %p = stack.alloc [u32; 4]\n    %v = load %p"),
        "cannot load",
    );
    let src = std::fs::read_to_string(root().join("pilot/reference/relay.a.onu")).unwrap();
    let m = compile_with(&src, Candidate::A).unwrap();
    assert!(
        lower(&m)
            .unwrap_err()
            .contains("not supported by the native runtime")
    );
}
