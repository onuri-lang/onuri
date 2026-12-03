//! Running a module: on the reference interpreter, and on each backend's runner.
//!
//! Every runner reports an [`Outcome`]: the `@output` words and how the run ended. The
//! interpreter is the reference; a backend [`agrees`] with it when the words are equal and the
//! end is the same (a trap's kind is compared only when the runner can tell it, as on
//! `a64-sim`, which reads the `udf #k` the run stopped on).
//!
//! A new backend (cg-wasm on Node, a RISC-V simulator) is one more [`Backend`].

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use onuri_interp::host::TaskHost;
use onuri_interp::interp::Machine;
use onuri_interp::ir::Module;

use crate::generator::Profile;

/// How a run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    Ok,
    /// A trap, with its kind (the interpreter's words) when the runner can tell.
    Trap(Option<String>),
    /// Out of stack: an allowed divergence between targets (spec/ir-v0.md section 7).
    StackOverflow,
    /// A runtime error of the interpreter (never expected from a generated program), or exit
    /// status 2 natively.
    Error(String),
    /// Anything else: a signal other than SIGILL, a fault, an unsupported instruction.
    Crash(String),
    /// Ran past the step or time budget.
    Timeout,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub out: Vec<u32>,
    pub end: End,
}

impl std::fmt::Display for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let end = match &self.end {
            End::Ok => "ok".to_string(),
            End::Trap(Some(k)) => format!("trap ({k})"),
            End::Trap(None) => "trap".to_string(),
            End::StackOverflow => "stack overflow".to_string(),
            End::Error(e) => format!("error: {e}"),
            End::Crash(e) => format!("crash: {e}"),
            End::Timeout => "timeout".to_string(),
        };
        let n = self.out.len();
        let shown: Vec<String> = self.out.iter().take(24).map(u32::to_string).collect();
        let more = if n > 24 { ", …" } else { "" };
        write!(f, "{end} after {n} output(s) [{}{more}]", shown.join(", "))
    }
}

/// Whether `got` (a backend) agrees with `want` (the interpreter).
pub fn agrees(want: &Outcome, got: &Outcome) -> bool {
    want.out == got.out
        && match (&want.end, &got.end) {
            (End::Ok, End::Ok) => true,
            (End::Trap(a), End::Trap(b)) => a.is_none() || b.is_none() || a == b,
            _ => false,
        }
}

/// Steps the interpreter may take: far above any generated program (fuel bounds them).
pub const INTERP_STEPS: u64 = 30_000_000;

/// The kind of trap from the interpreter's message (`cg-x64/tests/corpus` names).
pub fn trap_kind(msg: &str) -> String {
    match msg {
        "trap" => "trap",
        "integer overflow" => "overflow",
        "division by zero" => "divide by zero",
        m if m.starts_with("shift by") => "shift amount",
        m if m.contains("out of bounds") => "bounds",
        m if m.contains("does not fit") => "fcvt",
        m => return m.to_string(),
    }
    .to_string()
}

/// Runs `m` on the interpreter with these inputs. Call on a thread with a big stack
/// ([`crate::STACK`]): the interpreter recurses once per IR call.
pub fn interp(m: &Module, input: &[u32]) -> Outcome {
    let mut vm = match Machine::new(m, TaskHost::new(input.to_vec())) {
        Ok(vm) => vm,
        Err(d) => {
            return Outcome {
                out: vec![],
                end: End::Error(format!("{}: {}", d.kind, d.msg)),
            };
        }
    };
    vm.step_limit = Some(INTERP_STEPS);
    let end = match vm.run_entry() {
        Ok(_) => End::Ok,
        Err(d) if d.kind == "trap" && d.msg == "stack overflow" => End::StackOverflow,
        Err(d) if d.kind == "trap" => End::Trap(Some(trap_kind(&d.msg))),
        Err(d) if d.msg.contains("step budget") => End::Timeout,
        Err(d) => End::Error(format!("{} at line {}: {}", d.kind, d.line, d.msg)),
    };
    Outcome {
        out: vm.host.output.clone(),
        end,
    }
}

/// A backend and the runner its images run on.
pub trait Backend: Send + Sync {
    /// Short name: `x64`, `a64`, `qemu-a64`, `thumb`.
    fn name(&self) -> &'static str;
    /// Whether programs of this profile are meant for it (others are not run).
    fn accepts(&self, p: Profile) -> bool;
    /// Runs every case; `Err` when the backend rejects the module.
    fn run(&self, m: &Module, cases: &[Vec<u32>]) -> Result<Vec<Outcome>, String>;
}

/// Every backend this host can run: x86-64 natively (on Linux x86-64), AArch64 on `a64-sim`
/// and, with `ONURI_QEMU_AARCH64=1`, under `qemu-aarch64`, Thumb on `thumb-sim`.
pub fn all_backends() -> Vec<Box<dyn Backend>> {
    let mut v: Vec<Box<dyn Backend>> = Vec::new();
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        v.push(Box::new(X64));
    }
    v.push(Box::new(A64Sim));
    if crate::flag("ONURI_QEMU_AARCH64") {
        v.push(Box::new(Qemu));
    }
    v.push(Box::new(Thumb));
    v
}

/// The backends named in a comma-separated list (`x64,a64,qemu-a64,thumb`).
pub fn backends_named(list: &str) -> Result<Vec<Box<dyn Backend>>, String> {
    list.split(',')
        .filter(|s| !s.is_empty())
        .map(|s| -> Result<Box<dyn Backend>, String> {
            Ok(match s.trim() {
                "x64" => Box::new(X64),
                "a64" => Box::new(A64Sim),
                "qemu-a64" => Box::new(Qemu),
                "thumb" => Box::new(Thumb),
                o => return Err(format!("unknown backend `{o}` (x64, a64, qemu-a64, thumb)")),
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------- processes

/// Writes executables and starts processes under one lock, so that no child inherits an
/// executable another thread still has open for writing (ETXTBSY).
static EXEC_LOCK: Mutex<()> = Mutex::new(());
static EXE_SERIAL: AtomicU64 = AtomicU64::new(0);

/// Default wall-clock limit of one native or qemu run; `IRSMITH_TIMEOUT_S` overrides it.
pub const PROCESS_TIMEOUT: Duration = Duration::from_secs(20);

/// The wall-clock limit of one process run.
pub fn process_timeout() -> Duration {
    std::env::var("IRSMITH_TIMEOUT_S")
        .ok()
        .and_then(|s| s.parse().ok())
        .map_or(PROCESS_TIMEOUT, Duration::from_secs)
}

fn scratch() -> PathBuf {
    let d = std::env::var_os("IRSMITH_TMP")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("irsmith-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Runs `elf` as a process (under `wrapper` when given) once per case.
#[cfg(unix)]
fn processes(elf: &[u8], cases: &[Vec<u32>], wrapper: Option<&str>) -> Vec<Outcome> {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::ExitStatusExt;
    let k = EXE_SERIAL.fetch_add(1, Ordering::Relaxed);
    let dir = scratch();
    let exe = dir.join(format!("p{k}"));
    let outp = dir.join(format!("p{k}.out"));
    {
        let _g = EXEC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::fs::write(&exe, elf).expect("write executable");
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut res = Vec::new();
    for c in cases {
        let file = std::fs::File::create(&outp).expect("output file");
        let mut cmd = match wrapper {
            Some(w) => {
                let mut c = std::process::Command::new(w);
                c.arg(&exe);
                if std::env::var_os("QEMU_STACK_SIZE").is_none() {
                    c.env("QEMU_STACK_SIZE", "64M");
                }
                c
            }
            None => std::process::Command::new(&exe),
        };
        cmd.args(c.iter().map(u32::to_string))
            .stdin(std::process::Stdio::null())
            .stdout(file)
            .stderr(std::process::Stdio::null());
        let child = {
            let _g = EXEC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            cmd.spawn()
        };
        let child = match child {
            Ok(ch) => ch,
            Err(e) => {
                res.push(Outcome {
                    out: vec![],
                    end: End::Crash(format!("spawn: {e}")),
                });
                continue;
            }
        };
        let status = wait_with_watchdog(child, process_timeout());
        let text = std::fs::read(&outp).unwrap_or_default();
        let (out, bad) = parse_lines(&text);
        let end = match status {
            None => End::Timeout,
            Some(s) => match (s.code(), s.signal()) {
                (Some(0), _) => End::Ok,
                (Some(2), _) => End::Error("exit status 2".into()),
                (_, Some(4)) => End::Trap(None),
                (code, sig) => End::Crash(format!("exit {code:?}, signal {sig:?}")),
            },
        };
        let end = match bad {
            Some(l) if end == End::Ok => End::Crash(format!("bad output line {l:?}")),
            _ => end,
        };
        res.push(Outcome { out, end });
    }
    let _ = std::fs::remove_file(&exe);
    let _ = std::fs::remove_file(&outp);
    res
}

/// Waits for `child` (blocking, no polling); a watchdog kills it once `limit` passes, and
/// then the run is `None` (a timeout).
#[cfg(unix)]
fn wait_with_watchdog(
    mut child: std::process::Child,
    limit: Duration,
) -> Option<std::process::ExitStatus> {
    let pid = child.id();
    let (tx, rx) = std::sync::mpsc::channel();
    let waiter = std::thread::spawn(move || {
        let s = child.wait();
        let _ = tx.send(());
        s
    });
    let timed_out = rx.recv_timeout(limit).is_err();
    if timed_out {
        // The waiter still owns the child (and has not reaped it, so the pid is still ours).
        let _ = std::process::Command::new("kill")
            .args(["-KILL", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status();
    }
    let s = waiter.join().expect("waiter thread").expect("wait");
    (!timed_out).then_some(s)
}

/// Decimal output lines; the first bad line, if any.
fn parse_lines(text: &[u8]) -> (Vec<u32>, Option<String>) {
    let mut out = Vec::new();
    for l in String::from_utf8_lossy(text).lines() {
        match l.trim().parse() {
            Ok(v) => out.push(v),
            Err(_) => return (out, Some(l.to_string())),
        }
    }
    (out, None)
}

/// cg-x64, run natively.
pub struct X64;

impl Backend for X64 {
    fn name(&self) -> &'static str {
        "x64"
    }
    fn accepts(&self, _: Profile) -> bool {
        true
    }
    fn run(&self, m: &Module, cases: &[Vec<u32>]) -> Result<Vec<Outcome>, String> {
        let elf = cg_x64::lower::lower(m)?;
        #[cfg(unix)]
        {
            Ok(processes(&elf, cases, None))
        }
        #[cfg(not(unix))]
        {
            let _ = (elf, cases);
            Err("native runs need a Unix host".into())
        }
    }
}

/// cg-a64 under `qemu-aarch64` (ADR-0010 decision 7). The binary is `ONURI_QEMU_AARCH64_BIN`,
/// else `qemu-aarch64` from `PATH`.
pub struct Qemu;

impl Backend for Qemu {
    fn name(&self) -> &'static str {
        "qemu-a64"
    }
    fn accepts(&self, _: Profile) -> bool {
        true
    }
    fn run(&self, m: &Module, cases: &[Vec<u32>]) -> Result<Vec<Outcome>, String> {
        let elf = cg_a64::lower::lower(m)?;
        let bin = std::env::var("ONURI_QEMU_AARCH64_BIN").unwrap_or_else(|_| "qemu-aarch64".into());
        #[cfg(unix)]
        {
            Ok(processes(&elf, cases, Some(&bin)))
        }
        #[cfg(not(unix))]
        {
            let _ = (elf, cases, bin);
            Err("qemu runs need a Unix host".into())
        }
    }
}

/// cg-a64 on `a64-sim`.
pub struct A64Sim;

/// Instructions one `a64-sim` run may execute.
pub const A64_STEPS: u64 = 400_000_000;

impl Backend for A64Sim {
    fn name(&self) -> &'static str {
        "a64"
    }
    fn accepts(&self, _: Profile) -> bool {
        true
    }
    fn run(&self, m: &Module, cases: &[Vec<u32>]) -> Result<Vec<Outcome>, String> {
        let elf = cg_a64::lower::lower(m)?;
        Ok(cases.iter().map(|c| a64_sim_run(&elf, c)).collect())
    }
}

fn a64_sim_run(elf: &[u8], args: &[u32]) -> Outcome {
    use a64_sim::mem::PROT_EXEC;
    use a64_sim::{Config, Machine, Signal, Stop};
    let argv: Vec<String> = std::iter::once("prog".to_string())
        .chain(args.iter().map(u32::to_string))
        .collect();
    let argv: Vec<&[u8]> = argv.iter().map(|s| s.as_bytes()).collect();
    let mut m = match Machine::spawn(Config::default(), elf, &argv, &[]) {
        Ok(m) => m,
        Err(e) => {
            return Outcome {
                out: vec![],
                end: End::Crash(format!("load: {e}")),
            };
        }
    };
    let stop = m.run(A64_STEPS);
    let (out, bad) = parse_lines(&m.stdout);
    let end = match stop {
        Stop::Exit(0) => End::Ok,
        Stop::Exit(2) => End::Error("exit status 2".into()),
        Stop::Signal {
            sig: Signal::Ill,
            pc,
            ..
        } => {
            let mut w = [0u8; 4];
            match m.mem.read(pc, &mut w, PROT_EXEC) {
                Ok(()) => match cg_a64::lower::trap_kind(u32::from_le_bytes(w)) {
                    Some(k) => End::Trap(Some(k.to_string())),
                    None => End::Crash(format!("SIGILL at {pc:#x}, not a trap stub")),
                },
                Err(_) => End::Crash(format!("SIGILL at unreadable {pc:#x}")),
            }
        }
        Stop::StepLimit => End::Timeout,
        s => End::Crash(s.to_string()),
    };
    let end = match bad {
        Some(l) if end == End::Ok => End::Crash(format!("bad output line {l:?}")),
        _ => end,
    };
    Outcome { out, end }
}

/// cg-thumb on `thumb-sim` (the `mps2-an385` model), one image per input (the image holds
/// its input words).
pub struct Thumb;

/// Instructions one `thumb-sim` run may execute.
pub const THUMB_STEPS: u64 = 200_000_000;

impl Backend for Thumb {
    fn name(&self) -> &'static str {
        "thumb"
    }
    fn accepts(&self, p: Profile) -> bool {
        p == Profile::Small
    }
    fn run(&self, m: &Module, cases: &[Vec<u32>]) -> Result<Vec<Outcome>, String> {
        cases
            .iter()
            .map(|c| {
                let o = cg_thumb::lower::Options {
                    input: c.clone(),
                    ..Default::default()
                };
                let img = cg_thumb::lower::lower(m, &o).map_err(|d| d.msg)?;
                Ok(thumb_sim_run(&img.elf))
            })
            .collect()
    }
}

fn thumb_sim_run(elf: &[u8]) -> Outcome {
    use thumb_sim::{CmsdkUart, Config, Machine, Stop};
    let cfg = Config {
        vector_faults: true,
        ..Config::default()
    };
    let mut m = Machine::with_mmio(cfg, CmsdkUart::uart0());
    if let Err(e) = m.load_elf(elf) {
        return Outcome {
            out: vec![],
            end: End::Crash(format!("load: {e:?}")),
        };
    }
    let stop = m.run(THUMB_STEPS);
    let text = String::from_utf8_lossy(&m.mmio.out).into_owned();
    let mut out = Vec::new();
    let mut last = "";
    for l in text.lines() {
        match l.strip_prefix("O ") {
            Some(h) => match u32::from_str_radix(h.trim(), 16) {
                Ok(v) => out.push(v),
                Err(_) => last = l,
            },
            None => last = l,
        }
    }
    let end = match stop {
        Stop::Breakpoint { imm: 0xAB, .. } if m.r[0] == 0x18 => match last {
            "ret" => End::Ok,
            "trap" => End::Trap(None),
            // The guard can fire in the middle of an output line (`O stack overflow`).
            l if l.ends_with("stack overflow") => End::StackOverflow,
            l => End::Crash(format!("ended with {l:?}")),
        },
        Stop::StepLimit => End::Timeout,
        s => End::Crash(format!("{s:?}")),
    };
    Outcome { out, end }
}
