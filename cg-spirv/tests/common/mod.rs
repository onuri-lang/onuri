//! Shared helpers of the cg-spirv tests: the interpreter side of the oracle, lowering and
//! `spirv-val`.

#![allow(dead_code)]

pub mod corpus;

use corpus::{A, Case};
use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{Machine, Val};
use onuri_interp::ir::{Module, Ty};
use onuri_interp::parse::parse;

pub fn module(src: &str) -> Module {
    parse(src).unwrap_or_else(|e| panic!("parse: {}\n{src}", e.to_json()))
}

pub fn lower_case(c: &Case) -> Vec<u32> {
    lower_with(c, false)
}

/// Lowers the case, declaring `DenormPreserve 32` when the device reports it (ADR-0025
/// decision 5).
pub fn lower_with(c: &Case, denorm_preserve: bool) -> Vec<u32> {
    let opts = cg_spirv::Options {
        local_size: c.size,
        denorm_preserve,
        ..Default::default()
    };
    cg_spirv::lower(&module(&c.src), &opts)
        .unwrap_or_else(|e| panic!("{}: {}", c.name, e.to_json()))
}

/// The element type of each buffer parameter of the case's kernel, in order.
pub fn buffer_types(c: &Case) -> Vec<Ty> {
    let m = module(&c.src);
    let f = m.func(&format!("@{}", c.kernel)).expect("kernel").clone();
    f.params
        .iter()
        .filter_map(|(_, t)| match t {
            Ty::Ptr { pointee, .. } => Some((**pointee).clone()),
            _ => None,
        })
        .collect()
}

fn val(t: &Ty, w: u32) -> Val {
    match t {
        Ty::Float { bits } => Val::Float {
            v: f32::from_bits(w) as f64,
            bits: *bits,
        },
        Ty::Int { signed, bits } => Val::Int {
            v: w as u64,
            signed: *signed,
            bits: *bits,
        },
        t => panic!("no buffer of {t:?}"),
    }
}

/// The 32-bit word of a buffer element. A value of another kind (a `bool` an ill-typed kernel
/// stored into an integer buffer) is an error of the run, not a panic.
fn word(v: &Val) -> Result<u32, String> {
    match v {
        Val::Int { v, .. } => Ok(*v as u32),
        Val::Float { v, .. } => Ok((*v as f32).to_bits()),
        o => Err(format!("a buffer holds {o:?}, not a 32-bit scalar")),
    }
}

/// NaN bits are target behaviour (spec/ir-v0.md section 4): every NaN compares as one value.
pub fn canon(t: &Ty, w: u32) -> u32 {
    if matches!(t, Ty::Float { .. }) && f32::from_bits(w).is_nan() {
        0x7FC0_0000
    } else {
        w
    }
}

/// The step budget of one generated kernel's launch (`tests/smith.rs`); the largest take a
/// small part of it.
pub const STEP_LIMIT: u64 = 50_000_000;

/// Runs the case on the reference interpreter; gives every buffer afterwards.
pub fn interp(c: &Case) -> Result<Vec<Vec<u32>>, String> {
    interp_within(c, None)
}

/// As [`interp`], with a step budget: a kernel that does not end within `steps` is an error,
/// not a hang (and so is never sent to a device). Metering makes the run slower.
pub fn interp_within(c: &Case, steps: Option<u64>) -> Result<Vec<Vec<u32>>, String> {
    let m = module(&c.src);
    let f = m.func(&format!("@{}", c.kernel)).expect("kernel").clone();
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).map_err(|e| e.to_json())?;
    vm.step_limit = steps;
    let mut args = Vec::new();
    let mut bufs = Vec::new();
    for ((_, t), a) in f.params.iter().zip(&c.args) {
        match (t, a) {
            (Ty::Ptr { pointee, .. }, A::Buf(ws)) => {
                let p = vm.mem.alloc_array(
                    (**pointee).clone(),
                    ws.iter().map(|&w| val(pointee, w)).collect(),
                );
                bufs.push((p.clone(), ws.len()));
                args.push(p);
            }
            (t, A::Scalar(w)) => args.push(val(t, *w)),
            (t, a) => panic!("{}: argument {a:?} for {t:?}", c.name),
        }
    }
    vm.launch(&format!("@{}", c.kernel), args, c.groups, c.size)
        .map_err(|e| e.to_json())?;
    bufs.iter()
        .map(|(p, n)| {
            (0..*n as u64)
                .map(|i| vm.mem.read(p, i).and_then(|v| word(&v)))
                .collect::<Result<Vec<u32>, String>>()
        })
        .collect()
}

/// The wall-clock limit of one generated kernel's run on the interpreter in the smoke run and
/// in a campaign; a kernel within [`STEP_LIMIT`] takes a small part of it.
pub const WALL_LIMIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Interpreter runs that [`interp_guarded`] gave up on; their threads still run.
static ABANDONED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// After this many abandoned runs [`interp_guarded`] starts no other, so a test leaves at most
/// this many threads spinning until its process ends.
pub const MAX_ABANDONED: usize = 4;

/// As [`interp_within`], and at most `wall` of wall-clock time. The interpreter's step meter
/// counts instructions, not terminators, so a kernel that spins in `^l: br ^l` never spends
/// its budget (and never reaches the meter's own deadline check). The run is therefore made on
/// its own thread and given up after `wall`: an error, never a hang. The interpreter cannot be
/// stopped from outside, so an abandoned thread runs on until the test process ends;
/// [`MAX_ABANDONED`] bounds how many there can be. A panic of the run (a malformed case) is an
/// error too.
pub fn interp_guarded(
    c: &Case,
    steps: u64,
    wall: std::time::Duration,
) -> Result<Vec<Vec<u32>>, String> {
    use std::sync::atomic::Ordering;
    if ABANDONED.load(Ordering::SeqCst) >= MAX_ABANDONED {
        return Err(format!(
            "not run: {MAX_ABANDONED} interpreter runs were already abandoned at their wall-clock limit"
        ));
    }
    // Parsed here, so a case that does not parse is an error and not a panic on the thread.
    parse(&c.src).map_err(|e| e.to_json())?;
    let (tx, rx) = std::sync::mpsc::channel();
    let case = c.clone();
    std::thread::Builder::new()
        .name(format!("interp {}", c.name))
        .spawn(move || {
            let _ = tx.send(interp_within(&case, Some(steps)));
        })
        .map_err(|e| format!("interpreter thread: {e}"))?;
    match rx.recv_timeout(wall) {
        Ok(r) => r,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            ABANDONED.fetch_add(1, Ordering::SeqCst);
            Err(format!(
                "timed out: the interpreter did not end within {} s of wall-clock time",
                wall.as_secs()
            ))
        }
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            Err("the interpreter run panicked".into())
        }
    }
}

/// Compares two runs buffer by buffer, word by word (NaN canonicalised); names the first
/// difference.
pub fn compare(c: &Case, want: &[Vec<u32>], got: &[Vec<u32>]) -> Result<(), String> {
    let tys = buffer_types(c);
    for (k, (w, g)) in want.iter().zip(got).enumerate() {
        for (i, (x, y)) in w.iter().zip(g).enumerate() {
            if canon(&tys[k], *x) != canon(&tys[k], *y) {
                return Err(format!(
                    "{}: buffer {k} word {i}: interpreter {x:#010x}, device {y:#010x}",
                    c.name
                ));
            }
        }
    }
    Ok(())
}

/// The case as cg-spirv lowered it before ADR-0039: no initializer on a `Function` variable,
/// and `gpu.local_id` read from the built-in in a dimension of size 1 too. A valid module. For
/// the probes that report whether a driver still has the two defects (`tests/vulkan.rs`);
/// nothing else runs such a module.
pub fn lower_without_adr_0039(c: &Case) -> Vec<u32> {
    use cg_spirv::spirv::{self, en, op};
    let opts = cg_spirv::Options {
        local_size: c.size,
        builtin_local_id_of_size_1: true,
        ..Default::default()
    };
    let words = cg_spirv::lower(&module(&c.src), &opts)
        .unwrap_or_else(|e| panic!("{}: {}", c.name, e.to_json()));
    let (header, insts) = spirv::decode(&words).expect("a module");
    let mut out = header.to_vec();
    for mut i in insts {
        if i.opcode == op::VARIABLE && i.operands.len() == 4 && i.operands[2] == en::SC_FUNCTION {
            i.operands.truncate(3);
        }
        spirv::inst(&mut out, i.opcode, &i.operands);
    }
    out
}

/// `spirv-val --target-env vulkan1.2` on the module, when `ONURI_SPIRV_VAL` names the tool.
/// `None` when it is not set.
pub fn spirv_val(name: &str, words: &[u32]) -> Option<Result<(), String>> {
    let tool = std::env::var("ONURI_SPIRV_VAL")
        .ok()
        .filter(|s| !s.is_empty())?;
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("spirv");
    std::fs::create_dir_all(&dir).unwrap();
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = dir.join(format!("{name}-{}-{k}.spv", std::process::id()));
    std::fs::write(&path, cg_spirv::spirv::to_bytes(words)).unwrap();
    let out = std::process::Command::new(&tool)
        .args(["--target-env", "vulkan1.2"])
        .arg(&path)
        .output()
        .unwrap_or_else(|e| panic!("running {tool}: {e}"));
    Some(if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{name}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ))
    })
}
