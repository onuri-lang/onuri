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
//! 134/134 programs pass on <on>
//! 106 passing programs make calls on <on>
//! 0 programs skipped on <on>
//! ```
//!
//! For example, on the arm64 runner:
//! `cargo test -p cg-a64 --test oracle native_oracle -- --nocapture 2>&1 | tee a64.log`
//! then `grep -E '^([0-9]+)/\1 programs pass on native arm64$' a64.log`.

#[path = "../../cg-x64/tests/corpus/mod.rs"]
mod corpus;
mod fnptr_corpus;
mod fnptr_src_corpus;

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use a64_sim::mem::{PROT_EXEC, PROT_READ};
use a64_sim::{Config, Machine, Signal, Stop};
use cg_a64::lower::{lower, trap_kind};
use corpus::{End, Prog, check_coverage, interp, programs, root};
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::ir::{Module, Op};

/// Programs that do not pass yet, with the reason. Criterion 1a needs this
/// empty.
const SKIP: &[(&str, &str)] = &[];

/// At most this many instructions per run on the simulator.
const STEP_LIMIT: u64 = 4_000_000_000;

/// How a run ended: output lines, the end and, for a trap, its kind when the
/// runner can tell (on `a64-sim`, from the `udf #k` the run stopped on); or
/// why it is not comparable (a signal other than SIGILL, a SIGILL that is
/// not a trap stub, an unsupported instruction...).
type Run = Result<(Vec<u32>, End, Option<&'static str>), String>;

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

/// The trap kind of the `udf` a SIGILL stopped on, or why it is not a trap.
fn stub_kind(m: &Machine, pc: u64) -> Result<&'static str, String> {
    let mut w = [0u8; 4];
    m.mem
        .read(pc, &mut w, PROT_EXEC)
        .map_err(|a| format!("SIGILL at {pc:#x}, unreadable {a:#x}"))?;
    let word = u32::from_le_bytes(w);
    trap_kind(word).ok_or_else(|| format!("SIGILL at {pc:#x} on {word:#010x}, not a trap stub"))
}

fn sim(elf: &[u8], args: &[u32]) -> Run {
    let (stop, m) = run_sim(elf, args, Config::default());
    let (end, kind) = match stop {
        Stop::Exit(0) => (End::Ok, None),
        Stop::Exit(2) => (End::Error, None),
        Stop::Signal {
            sig: Signal::Ill,
            pc,
            ..
        } => (End::Trap, Some(stub_kind(&m, pc)?)),
        s => return Err(format!("{s}")),
    };
    Ok((lines(&m.stdout)?, end, kind))
}

/// Calls to IR functions (not only to the runtime's externs).
fn makes_calls(m: &Module) -> bool {
    m.fns
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
        .any(|i| matches!(i.op, Op::Call(..)))
}

/// Whether a run agrees with the interpreter: same output and end, and for a
/// trap the same kind when the runner reports one.
fn agrees(got: &Run, out: &[u32], end: &End, kind: &str) -> bool {
    match got {
        Ok((o, e, k)) => o == out && e == end && k.is_none_or(|k| k == kind),
        Err(_) => false,
    }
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
                        let (out, end, kind) = interp(&p.module, c);
                        let got = run(&p.name, &elf, c);
                        if !agrees(&got, &out, &end, kind) {
                            ok = false;
                            failed.lock().unwrap().push(format!(
                                "{} {c:?}: got {got:?}, interpreter {:?}",
                                p.name,
                                (out, end, kind)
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

/// Runs the oracle on one backend, checks it and prints the pass lines; a
/// skipped program that now passes there must leave [`SKIP`].
fn check_backend(run: Runner, on: &str) {
    let (progs, skipped) = corpus();
    let (passed, failed) = oracle(&progs, run);
    assert!(
        failed.is_empty(),
        "{} of {} programs fail on {on}:\n{}",
        failed.len(),
        progs.len(),
        failed.join("\n")
    );
    let (now, _) = oracle(&skipped, run);
    assert!(
        now.is_empty(),
        "skipped programs that pass on {on} now; remove them from SKIP: {now:?}"
    );
    let calls = progs
        .iter()
        .filter(|p| makes_calls(&p.module) && passed.contains(&p.name))
        .count();
    for p in &skipped {
        let why = SKIP.iter().find(|(n, _)| *n == p.name).unwrap().1;
        eprintln!("skipped on {on}: {}: {why}", p.name);
    }
    eprintln!("{}/{} programs pass on {on}", passed.len(), progs.len());
    eprintln!("{calls} passing programs make calls on {on}");
    eprintln!("{} programs skipped on {on}", skipped.len());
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
    check_backend(&|_, elf, c| sim(elf, c), "a64-sim");
}

/// A SIGILL counts as a trap only on one of the lowering's `udf #k` stubs,
/// and the stub names the kind.
#[test]
fn only_trap_stubs_count_as_traps() {
    assert_eq!(trap_kind(0), None, "udf #0 (zeroed memory) is not a trap");
    assert_eq!(trap_kind(cg_a64::lower::trap::FCVT as u32), Some("fcvt"));
    assert_eq!(trap_kind(0xD420_0000), None);
    // A jump into zeroed memory stops with SIGILL on `udf #0`, which the
    // oracle does not take for a trap.
    let mut sim = Machine::new(Config::default());
    assert!(sim.mem.map(0x1_0000, 4096, PROT_EXEC | PROT_READ));
    assert!(stub_kind(&sim, 0x1_0000).is_err());
}

#[test]
fn qemu_flag_is_a_boolean() {
    // SAFETY: no other test reads or writes this variable.
    unsafe { std::env::set_var("ONURI_TEST_FLAG_A64", "0") };
    assert!(!flag("ONURI_TEST_FLAG_A64"));
    unsafe { std::env::set_var("ONURI_TEST_FLAG_A64", "1") };
    assert!(flag("ONURI_TEST_FLAG_A64"));
    unsafe { std::env::remove_var("ONURI_TEST_FLAG_A64") };
    assert!(!flag("ONURI_TEST_FLAG_A64"));
}

/// Writes executables and starts processes under one lock, so that no child
/// inherits an executable still open for writing (ETXTBSY).
#[cfg(unix)]
static EXEC_LOCK: Mutex<()> = Mutex::new(());

/// The executable of `name` for a process runner (`tag`: native or qemu).
#[cfg(unix)]
fn exe_path(tag: &str, name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("cg-a64-oracle-{tag}-{}-{name}", std::process::id()))
}

/// Runs `elf` as a process: natively, or under `qemu-aarch64` when `qemu`.
/// A process cannot report which `udf` it stopped on, so the trap kind is
/// left to `a64-sim`.
#[cfg(unix)]
fn process(name: &str, elf: &[u8], args: &[u32], qemu: bool) -> Run {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::ExitStatusExt;
    let path = exe_path(if qemu { "qemu" } else { "native" }, name);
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
    Ok((lines(&out.stdout)?, end, None))
}

#[cfg(unix)]
fn process_oracle(qemu: bool, on: &str) {
    check_backend(&|name, elf, c| process(name, elf, c, qemu), on);
    let tag = if qemu { "qemu" } else { "native" };
    for p in programs() {
        let _ = std::fs::remove_file(exe_path(tag, &p.name));
    }
    // The function-pointer programs (RFC-0011 Android step 1), which only cg-a64 lowers.
    let fn_progs = fnptr_corpus::programs();
    let mut failed = Vec::new();
    for (name, src) in &fn_progs {
        let m = compile_src(src);
        let (out, end, kind) = interp(&m, &[]);
        let name = format!("fnptr-{name}");
        let got = process(&name, &lower(&m).unwrap(), &[], qemu);
        let _ = std::fs::remove_file(exe_path(tag, &name));
        if !agrees(&got, &out, &end, kind) {
            failed.push(format!(
                "{name}: got {got:?}, interpreter {:?}",
                (out, end, kind)
            ));
        }
    }
    // The plain-slot relabel programs (ADR-0022): built with the Rust API, each traps.
    let relabel = fnptr_corpus::relabel_programs(false);
    for (name, m) in &relabel {
        let (out, end, kind) = interp(m, &[]);
        let name = format!("fnptr-{name}");
        let got = process(&name, &lower(m).unwrap(), &[], qemu);
        let _ = std::fs::remove_file(exe_path(tag, &name));
        if end != End::Trap || !agrees(&got, &out, &end, kind) {
            failed.push(format!(
                "{name}: got {got:?}, interpreter {:?}",
                (out, end, kind)
            ));
        }
    }
    // The same features from source (RFC-0011 core steps 1-2).
    for (name, src, _, _) in fnptr_src_corpus::programs() {
        let m = compile_with(src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
        let (out, end, kind) = interp(&m, &[]);
        let name = format!("fnsrc-{name}");
        let got = process(&name, &lower(&m).unwrap(), &[], qemu);
        let _ = std::fs::remove_file(exe_path(tag, &name));
        if !agrees(&got, &out, &end, kind) {
            failed.push(format!(
                "{name}: got {got:?}, interpreter {:?}",
                (out, end, kind)
            ));
        }
    }
    assert!(failed.is_empty(), "on {on}:\n{}", failed.join("\n"));
    eprintln!(
        "{} function-pointer source programs pass on {on}",
        fnptr_src_corpus::programs().len()
    );
    eprintln!(
        "{}/{} function-pointer programs pass on {on}",
        fn_progs.len() + relabel.len(),
        fn_progs.len() + relabel.len()
    );
}

/// The oracle on the arm64 CI runner (ADR-0010 decision 7).
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
#[test]
fn native_oracle() {
    process_oracle(false, "native arm64");
}

/// Whether an environment flag is set: present and not empty, `0`, `false`
/// or `no`.
fn flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| {
        !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "" | "0" | "false" | "no" | "off"
        )
    })
}

/// The `qemu-aarch64` fallback (ADR-0010 decision 7), when asked for with
/// `ONURI_QEMU_AARCH64=1`.
#[cfg(unix)]
#[test]
fn qemu_oracle() {
    if !flag("ONURI_QEMU_AARCH64") {
        eprintln!("skipped: set ONURI_QEMU_AARCH64=1 to run the oracle under qemu-aarch64");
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
        let got = sim(&elf, c);
        assert!(agrees(&got, &want_out, &want_end, ""), "{c:?}: {got:?}");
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
    // Extern declarations are checked on the module as written, before `ir::prune`: an
    // unsupported or mistyped extern is an error even when nothing calls it (spec/ir-v0.md
    // section 8.1).
    rejects(
        "onuri.ir 0\nextern fn @net_accept() -> i32\nentry\nfn @main() -> unit {\n^entry:\n    ret\n}\n",
        "not supported by the native runtime",
    );
    rejects(
        "onuri.ir 0\nextern fn @output(u64) -> unit\nentry\nfn @main() -> unit {\n^entry:\n    ret\n}\n",
        "wrong signature",
    );
    // A valid extern nothing calls lowers and is not emitted: the same image as without it.
    let main = "entry\nfn @main() -> unit {\n^entry:\n    ret\n}\n";
    let with = lower(&compile_src(&format!(
        "onuri.ir 0\nextern fn @output(u32) -> unit\nextern fn @clock_now_ms() -> u64\n{main}"
    )))
    .unwrap();
    assert_eq!(
        with,
        lower(&compile_src(&format!("onuri.ir 0\n{main}"))).unwrap()
    );
    rejects(
        "onuri.ir 0\nfn @main() -> unit {\n^entry:\n    ret\n}\n",
        "no `entry`",
    );
    rejects(
        "onuri.ir 0\nentry\nfn @main(%a: u32) -> unit {\n^entry:\n    ret\n}\n",
        "no parameters",
    );
    // The IR verifier refuses these two before the backend sees them (spec section 8, types).
    rejects(
        &wrap("    %x = const u8 256"),
        "is not a literal of that type",
    );
    rejects(
        &wrap("    %p = stack.alloc [u32; 4]\n    %v = load %p"),
        "load: needs a pointer to one scalar",
    );
    let src = std::fs::read_to_string(root().join("pilot/reference/relay.a.onu")).unwrap();
    let m = compile_with(&src, Candidate::A).unwrap();
    assert!(
        lower(&m)
            .unwrap_err()
            .contains("not supported by the native runtime")
    );
}

/// A function of more than 1 MiB of code (50,000 checked adds): every trap
/// branch still reaches a stub (B.cond reaches only +-1 MiB), and the
/// overflow deep in it traps as an overflow.
#[test]
fn traps_reach_their_stubs_in_a_huge_function() {
    let mut src = String::from(
        "onuri.ir 0\nextern fn @input(u32) -> u32\nextern fn @output(u32) -> unit\nentry\nfn @main() -> unit {\n^entry:\n    %z = const u32 0\n    %x = call_extern @input(%z)\n    %v0 = zext.i32 %x\n",
    );
    const N: usize = 50_000;
    for k in 1..=N {
        src += &format!("    %v{k} = add.trap %v{}, %v0\n", k - 1);
    }
    src += &format!("    %r = zext.u32 %v{N}\n    call_extern @output(%r)\n    ret\n}}\n");
    let m = compile_src(&src);
    let elf = lower(&m).unwrap();
    assert!(elf.len() > 2 << 20, "only {} bytes", elf.len());
    for input in [1u32, 3, 100_000] {
        let (out, end, kind) = interp(&m, &[input]);
        let got = sim(&elf, &[input]);
        assert!(agrees(&got, &out, &end, kind), "{input}: {got:?}");
    }
    assert!(matches!(
        sim(&elf, &[100_000]),
        Ok((_, End::Trap, Some("overflow")))
    ));
}

/// An atomic access through a misaligned field of a packed struct is a
/// verify error, not a SIGBUS at run time.
#[test]
fn misaligned_atomics_are_rejected() {
    // [i8; 9999] stands for struct { u8, u16, i64 }: the i64 is at offset 3.
    let src = "onuri.ir 0\n; struct [i8; 9999] = u8, u16, i64\nentry\nfn @main() -> unit {\n^entry:\n    %p = stack.alloc [i8; 9999]\n    %f = field.addr %p, 2\n    %one = const i64 1\n    atomic.store %f, %one, release, system\n    ret\n}\n";
    let mut m = compile_src(src);
    corpus::substitute_struct(src, &mut m);
    let e = lower(&m).unwrap_err();
    assert!(e.contains("not provably 8-byte aligned"), "{e}");
}

/// #168: a function and an extern of the same name (a source `fn rand_seed` next to the `Map`
/// seed import). `call_extern` takes the extern's type (`u64`, stored to a `u64` slot) and `call`
/// the function's (`u32`); the backend used to type both from the function.
const SAME_NAME: &str = "onuri.ir 0
extern fn @output(u32) -> unit
extern fn @rand_seed() -> u64
fn @rand_seed(%x: u32) -> u32 {
^entry:
    %one = const u32 1
    %r = add.wrap %x, %one
    ret %r
}
entry
fn @main() -> unit {
^entry:
    %p = stack.alloc u64
    %q = stack.alloc u32
    %s = call_extern @rand_seed()
    store %p, %s
    %t = load %p
    %d = sub.wrap %t, %s
    %d32 = trunc.u32 %d
    call_extern @output(%d32)
    %six = const u32 6
    %l = call @rand_seed(%six)
    store %q, %l
    %v = load %q
    call_extern @output(%v)
    ret
}
";

#[test]
fn a_function_and_an_extern_may_share_a_name() {
    let elf = lower(&compile_src(SAME_NAME)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(sim(&elf, &[]), Ok((vec![0, 7], End::Ok, None)));
    #[cfg(unix)]
    if flag("ONURI_QEMU_AARCH64") {
        let r = process("same-name", &elf, &[], true);
        let _ = std::fs::remove_file(exe_path("qemu", "same-name"));
        assert_eq!(r, Ok((vec![0, 7], End::Ok, None)));
    }
}

/// Prints the `Map` seed (`@rand_seed`) as two words, low first.
const SEED: &str = "onuri.ir 0
extern fn @output(u32) -> unit
extern fn @rand_seed() -> u64
entry
fn @main() -> unit {
^entry:
    %s = call_extern @rand_seed()
    %lo = trunc.u32 %s
    %k = const u64 32
    %h = shr %s, %k
    %hi = trunc.u32 %h
    call_extern @output(%lo)
    call_extern @output(%hi)
    ret
}
";

/// #168: when `getrandom` fails (a kernel older than Linux 3.17, as on some devices of Android
/// API levels 21 to 25, `ENOSYS`; or a filter's errno), the seed routine reads 8 bytes of
/// `/dev/urandom` instead and closes it. The simulator answers both from one generator, so the
/// seed is the same either way. With neither, the seed stays 0 (fixed, not unsafe).
#[test]
fn the_seed_falls_back_to_dev_urandom() {
    let elf = lower(&compile_src(SEED)).unwrap_or_else(|e| panic!("{e}"));
    let run = |cfg: Config| {
        let (stop, m) = run_sim(&elf, &[], cfg);
        assert_eq!(stop, Stop::Exit(0));
        assert!(m.urandom_fds.is_empty(), "left open: {:?}", m.urandom_fds);
        lines(&m.stdout).unwrap()
    };
    let seed = run(Config::default());
    assert_ne!(seed, vec![0, 0]);
    for errno in [38, 1, 4] {
        let cfg = Config {
            getrandom_errno: errno,
            ..Config::default()
        };
        assert_eq!(run(cfg), seed, "getrandom fails with {errno}");
    }
    let none = Config {
        getrandom_errno: 38,
        urandom: false,
        ..Config::default()
    };
    assert_eq!(run(none), vec![0, 0]);
    #[cfg(unix)]
    if flag("ONURI_QEMU_AARCH64") {
        let r = process("seed", &elf, &[], true);
        let _ = std::fs::remove_file(exe_path("qemu", "seed"));
        let (out, end, _) = r.unwrap();
        assert_eq!((out.len(), end), (2, End::Ok));
        assert_ne!(out, vec![0, 0]);
    }
}
