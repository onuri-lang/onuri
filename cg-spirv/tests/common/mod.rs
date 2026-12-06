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

fn word(v: &Val) -> u32 {
    match v {
        Val::Int { v, .. } => *v as u32,
        Val::Float { v, .. } => (*v as f32).to_bits(),
        o => panic!("{o:?}"),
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
                .map(|i| vm.mem.read(p, i).map(|v| word(&v)))
                .collect::<Result<Vec<u32>, String>>()
        })
        .collect()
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
