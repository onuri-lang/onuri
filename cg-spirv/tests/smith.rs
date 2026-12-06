//! Differential fuzzing of cg-spirv (ADR-0025 criterion 5b, ADR-0033): the kernels of
//! `irsmith`'s `gpu` profile run on the interpreter and on a Vulkan device, and every buffer
//! must be equal word for word (integer types only, so the comparison is exact).
//!
//! Always, with no device: every generated kernel verifies, lowers (no `unsupported_spirv`:
//! the profile stays inside the subset), runs to the end on the interpreter, and the same
//! seed gives the same kernel. With `ONURI_SPIRV_VAL`, every module passes
//! `spirv-val --target-env vulkan1.2`. With `ONURI_VULKAN=1` or `ONURI_VK_ICD` (as in
//! `tests/vulkan.rs`), every kernel also runs on the device.
//!
//! `ONURI_GPU_SMITH_N` sets the number of kernels (default [`N`], the CI smoke run; the
//! recorded campaigns use 10,000 or more) and `ONURI_GPU_SMITH_SEED` the first seed
//! (default 1). A mismatch prints the seed and the first differing word, and writes the
//! kernel with its launch to `target/tmp/gpu-smith/seed-<seed>.oir`; the test fails after
//! the whole run, listing every such seed. One test function in this binary, so no other
//! thread reads the environment while it is set.

mod common;
#[path = "common/vk.rs"]
mod vk;

use common::corpus::{A, Case};
use irsmith::gpu::{self, Arg, Kernel};

/// Kernels in the smoke run (ADR-0025 5b: "a fixed-seed smoke run of 200 programs").
const N: u64 = 200;

fn env_u64(name: &str, default: u64) -> u64 {
    match std::env::var(name) {
        Ok(v) if !v.is_empty() => v.parse().unwrap_or_else(|_| panic!("{name}={v}")),
        _ => default,
    }
}

fn case(k: &Kernel) -> Case {
    Case {
        name: format!("seed {}", k.seed),
        src: k.src.clone(),
        kernel: gpu::KERNEL,
        args: k
            .args
            .iter()
            .map(|a| match a {
                Arg::Buf(w) => A::Buf(w.clone()),
                Arg::Scalar(v) => A::Scalar(*v),
            })
            .collect(),
        groups: k.groups,
        size: k.size,
    }
}

#[test]
fn gpu_smith() {
    let n = env_u64("ONURI_GPU_SMITH_N", N);
    let first = env_u64("ONURI_GPU_SMITH_SEED", 1);
    let icd = std::env::var("ONURI_VK_ICD").ok().filter(|s| !s.is_empty());
    let on = std::env::var("ONURI_VULKAN").is_ok_and(|v| v == "1");
    if let Some(icd) = &icd {
        // SAFETY: the only test of this binary; nothing else reads the environment now.
        unsafe { std::env::set_var("VK_DRIVER_FILES", icd) };
    }
    let dev =
        (icd.is_some() || on).then(|| vk::Vk::new().unwrap_or_else(|e| panic!("Vulkan: {e}")));
    if let Some(d) = &dev {
        let i = &d.info;
        println!(
            "\ncg-spirv device: {} | driver {} ({}) raw {:#x} | Vulkan {}",
            i.name, i.driver_name, i.driver_info, i.driver_version_raw, i.api_version
        );
    }
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("gpu-smith");
    std::fs::create_dir_all(&dir).unwrap();

    let mut failures: Vec<String> = Vec::new();
    let mut fail = |k: &Kernel, what: String| {
        let path = dir.join(format!("seed-{}.oir", k.seed));
        std::fs::write(&path, k.repro(std::slice::from_ref(&what))).unwrap();
        println!(
            "cg-spirv gpu smith seed {}: {what} ({})",
            k.seed,
            path.display()
        );
        failures.push(format!("seed {}: {what}", k.seed));
    };
    let (mut valid, mut agree) = (0u64, 0u64);
    let mut val_ran = false;
    let mut shape = [0u64; 8];
    let mut words = 0usize;
    for seed in first..first + n {
        let k = gpu::generate(seed);
        if seed < first + 20 {
            assert_eq!(
                k.src,
                gpu::generate(seed).src,
                "seed {seed} is not deterministic"
            );
            // The repro text is the same module (line numbers aside).
            let print = |src: &str| irsmith::text::print(&common::module(src), &[]);
            assert_eq!(
                print(&k.repro(&["note".into()])),
                print(&k.src),
                "seed {seed}"
            );
        }
        let s = &k.shape;
        for (slot, has) in shape.iter_mut().zip([
            s.barriers > 0,
            s.loops > 0,
            s.sync_loops > 0,
            s.ifs > 0,
            s.returns > 0,
            s.atomics > 0,
            s.slots,
            s.two_d,
        ]) {
            *slot += has as u64;
        }
        let c = case(&k);
        let module = match onuri_interp::parse::parse(&k.src) {
            Ok(m) => m,
            Err(e) => {
                fail(&k, format!("does not parse: {}", e.to_json()));
                continue;
            }
        };
        let opts = cg_spirv::Options {
            local_size: k.size,
            denorm_preserve: false,
        };
        let spv = match cg_spirv::lower(&module, &opts) {
            Ok(w) => w,
            Err(e) => {
                fail(&k, format!("rejected: {}", e.to_json()));
                continue;
            }
        };
        words += spv.len();
        let want = match common::interp(&c) {
            Ok(w) => w,
            Err(e) => {
                fail(&k, format!("interpreter: {e}"));
                continue;
            }
        };
        match common::spirv_val(&format!("smith-{seed}"), &spv) {
            None => {}
            Some(Ok(())) => {
                val_ran = true;
                valid += 1;
            }
            Some(Err(e)) => {
                val_ran = true;
                fail(&k, format!("spirv-val: {e}"));
                continue;
            }
        }
        if let Some(d) = &dev {
            let args: Vec<vk::Arg> = k
                .args
                .iter()
                .map(|a| match a {
                    Arg::Buf(w) => vk::Arg::Buf(w.clone()),
                    Arg::Scalar(v) => vk::Arg::Scalar(*v),
                })
                .collect();
            match d.run(&spv, gpu::KERNEL, &args, k.groups) {
                Err(e) => fail(&k, format!("device: {e}")),
                Ok(got) => match common::compare(&c, &want, &got) {
                    Ok(()) => agree += 1,
                    Err(e) => fail(&k, format!("MISMATCH: {e}")),
                },
            }
        }
    }
    // The validated modules are only scratch: remove this run's (a campaign writes thousands).
    let mine = format!("-{}-", std::process::id());
    if let Ok(rd) =
        std::fs::read_dir(std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("spirv"))
    {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("smith-") && name.contains(&mine) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    println!(
        "\ncg-spirv gpu smith: {n} kernels (seeds {first}..={}), {} SPIR-V words; with barriers {}, loops {}, barrier loops {}, selections {}, early returns {}, atomics {}, stack slots {}, 2-D {}",
        first + n - 1,
        words,
        shape[0],
        shape[1],
        shape[2],
        shape[3],
        shape[4],
        shape[5],
        shape[6],
        shape[7]
    );
    if val_ran {
        println!("cg-spirv gpu smith spirv-val: {n} modules, {valid} valid");
    } else {
        println!("cg-spirv gpu smith spirv-val: skipped (ONURI_SPIRV_VAL not set)");
    }
    match &dev {
        Some(d) => println!(
            "cg-spirv gpu smith ({}): {n} kernels, {agree} agree, {} mismatches",
            d.info.name,
            failures.iter().filter(|f| f.contains("MISMATCH")).count()
        ),
        None => {
            println!("cg-spirv gpu smith device: skipped (ONURI_VULKAN and ONURI_VK_ICD not set)")
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {n} kernels failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
    // The profile's spread: every construct appears in a fair share of a 200-kernel run.
    if n >= 200 {
        for (name, count, min) in [
            ("barriers", shape[0], n / 5),
            ("loops", shape[1], n / 4),
            ("barrier loops", shape[2], n / 50),
            ("selections", shape[3], n / 4),
            ("early returns", shape[4], n / 10),
            ("atomics", shape[5], n / 4),
            ("stack slots", shape[6], n / 4),
            ("2-D grids", shape[7], n / 10),
        ] {
            assert!(count >= min, "only {count} of {n} kernels have {name}");
        }
    }
}
