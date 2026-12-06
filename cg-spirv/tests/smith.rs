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
//! the whole run, listing every such seed. With `ONURI_GPU_SMITH_REDUCE=1` the first four
//! mismatching kernels are also shrunk to `seed-<seed>.min.oir` (for at most
//! `ONURI_GPU_SMITH_REDUCE_SECS` seconds each, 120 by default); what the reducer keeps
//! verifies, is well typed and passes `spirv-val` when that is set.
//!
//! Every run of the interpreter here has a step budget and a wall-clock limit
//! (`common::interp_guarded`), which the interpreter's meter enforces for every kernel, one
//! that spins in `^l: br ^l` included (ADR-0042). One test function in this binary, so no
//! other thread reads the environment while it is set.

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

/// The wall-clock limit of one candidate's interpreter run in the reducer. A candidate that
/// passes it by is refused (`common::interp_guarded`: its run has ended, nothing is left
/// running), like one that spends [`REDUCE_STEPS`]; every later candidate is still judged on
/// its own run (issue #196 item 3).
const REDUCE_WALL: std::time::Duration = std::time::Duration::from_secs(30);

/// The step budget of one candidate in the reducer: a tenth of the smoke run's, so a candidate
/// whose loop no longer ends is refused by the budget in about a second, long before
/// [`REDUCE_WALL`]. A kernel that needs more is not reduced.
const REDUCE_STEPS: u64 = common::STEP_LIMIT / 10;

/// What the device and the interpreter say about `k`: `Some(first difference)` when both run
/// and differ. `None` when they agree, and when the kernel is not a valid test at all:
///
/// - it does not parse, or fails the verifier (`check::check`, which `cg_spirv::lower` runs
///   first, and `Machine::new`'s `verify`);
/// - it is ill-typed or outside the subset: `cg_spirv::lower` refuses mixed operand types, a
///   stored value or a block argument of another type, and a condition that is not `bool`,
///   whatever the verifier accepts;
/// - its module fails `spirv-val` (when `ONURI_SPIRV_VAL` is set);
/// - it does not run to its end on the interpreter within [`REDUCE_STEPS`] and
///   [`REDUCE_WALL`], or leaves something that is not a 32-bit scalar in a buffer.
///
/// So a kernel the reducer keeps is a valid module whose results the two sides disagree on.
fn differs(k: &Kernel, dev: &vk::Vk) -> Option<String> {
    let module = onuri_interp::parse::parse(&k.src).ok()?;
    onuri_interp::check::check(&module).ok()?;
    let opts = cg_spirv::Options {
        local_size: k.size,
        ..Default::default()
    };
    let spv = cg_spirv::lower(&module, &opts).ok()?;
    if let Some(Err(_)) = common::spirv_val(&format!("smith-reduce-{}", k.seed), &spv) {
        return None;
    }
    let c = case(k);
    let want = common::interp_guarded(&c, REDUCE_STEPS, REDUCE_WALL).ok()?;
    let args: Vec<vk::Arg> = k
        .args
        .iter()
        .map(|a| match a {
            Arg::Buf(w) => vk::Arg::Buf(w.clone()),
            Arg::Scalar(v) => vk::Arg::Scalar(*v),
        })
        .collect();
    let got = dev.run(&spv, gpu::KERNEL, &args, k.groups).ok()?;
    common::compare(&c, &want, &got).err()
}

/// The constants the reducer may put in place of the instruction that defines `dest` in
/// `src`: only ones of the destination's type (`0` and `1`, or `false` and `true`), so the
/// candidate stays well typed. None for a pointer, or when the kernel has no types.
fn typed_constants(src: &str, dest: &str) -> Vec<String> {
    use onuri_interp::ir::Ty;
    let Ok(m) = onuri_interp::parse::parse(src) else {
        return Vec::new();
    };
    let Some(f) = m.func(&format!("@{}", gpu::KERNEL)) else {
        return Vec::new();
    };
    let Ok(types) = cg_spirv::lower::value_types(f) else {
        return Vec::new();
    };
    match types.get(dest) {
        Some(Ty::Bool) => vec!["bool false".into(), "bool true".into()],
        Some(t @ Ty::Int { .. }) => {
            let t = onuri_interp::ir::print::ty(t);
            vec![format!("{t} 0"), format!("{t} 1")]
        }
        _ => Vec::new(),
    }
}

/// Shrinks a mismatching kernel line by line while the device still differs from the
/// interpreter: an instruction is deleted or replaced by a constant of its own type, a
/// `cond_br` by a `br` to one of its targets. Every candidate is checked by [`differs`], so
/// what is left verifies, is well typed and is a valid module. The interpreter still checks
/// bounds and unwritten memory in it, but not races, so read the result before trusting it
/// (ADR-0033).
fn reduce(k: &Kernel, dev: &vk::Vk) -> Kernel {
    let mut best = k.clone();
    // The launch first: with one invocation no race is possible, so what is left of the
    // kernel cannot have got its difference from one. A smaller launch touches fewer slots
    // of the same buffers; a candidate that then reads unwritten shared memory is refused by
    // the interpreter.
    for (groups, size) in [([1, 1], [1, 1]), ([1, 1], k.size), (k.groups, [1, 1])] {
        let cand = Kernel {
            groups,
            size,
            ..best.clone()
        };
        if (groups, size) != (best.groups, best.size) && differs(&cand, dev).is_some() {
            best = cand;
            break;
        }
    }
    // Bounded: by this time limit (120 s unless `ONURI_GPU_SMITH_REDUCE_SECS` says otherwise),
    // and each candidate's interpreter run by the step budget and `REDUCE_WALL`.
    let start = std::time::Instant::now();
    let limit = std::time::Duration::from_secs(env_u64("ONURI_GPU_SMITH_REDUCE_SECS", 120));
    loop {
        let mut progress = false;
        let mut i = 0;
        loop {
            let lines: Vec<&str> = best.src.lines().collect();
            if i >= lines.len() || start.elapsed() > limit {
                break;
            }
            let l = lines[i];
            let mut tries: Vec<Option<String>> = Vec::new();
            // A loop's counter stays as it is, so every candidate still ends.
            let counter = l.trim_start().starts_with("%i") && l.contains(" = add.wrap %i");
            if l.starts_with("    ") && l.trim() != "ret" && !counter {
                tries.push(None);
                if let Some((d, rhs)) = l.split_once(" = ") {
                    if !rhs.starts_with("const ") {
                        for z in typed_constants(&best.src, d.trim()) {
                            tries.push(Some(format!("{d} = const {z}")));
                        }
                    }
                } else if let Some(rest) = l.trim().strip_prefix("cond_br ") {
                    // `cond_br %c, ^a(args), ^b(args)`: split at the comma outside brackets.
                    let rest = rest.split_once(", ").map_or("", |x| x.1);
                    let mut depth = 0;
                    let mut cut = None;
                    for (n, ch) in rest.char_indices() {
                        match ch {
                            '(' => depth += 1,
                            ')' => depth -= 1,
                            ',' if depth == 0 => cut = Some(n),
                            _ => {}
                        }
                    }
                    if let Some(n) = cut {
                        tries.push(Some(format!("    br {}", &rest[..n])));
                        tries.push(Some(format!("    br {}", rest[n + 1..].trim())));
                    }
                }
            }
            let mut took = false;
            for t in tries {
                let mut ls: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
                match t {
                    None => {
                        ls.remove(i);
                    }
                    Some(x) => ls[i] = x,
                }
                let cand = Kernel {
                    src: ls.join("\n") + "\n",
                    ..best.clone()
                };
                if differs(&cand, dev).is_some() {
                    took = lines.len() != ls.len();
                    let changed = cand.src != best.src;
                    best = cand;
                    progress |= changed;
                    break;
                }
            }
            if !took {
                i += 1;
            }
        }
        // Blocks nothing branches to any more.
        let src = best.src.clone();
        let mut out = String::new();
        let mut keep = true;
        for l in src.lines() {
            if l.starts_with('^') {
                let label = l.split(['(', ':']).next().unwrap();
                keep = label == "^entry"
                    || src.lines().any(|x| {
                        x.starts_with("    ")
                            && x.split(|c: char| !(c.is_alphanumeric() || c == '^' || c == '_'))
                                .any(|w| w == label)
                    });
            }
            if keep || l == "}" {
                out += l;
                out.push('\n');
            }
        }
        if out != best.src {
            let cand = Kernel {
                src: out,
                ..best.clone()
            };
            if differs(&cand, dev).is_some() {
                best = cand;
                progress = true;
            }
        }
        if !progress || start.elapsed() > limit {
            return best;
        }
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
    // The reducer's constants have the type of the value they stand in for.
    let typed = "onuri.ir 0\ncap(gpu)\nhandler(kernel)\nfn @k(%out: ptr<i32, global>, %s: i32) -> unit {\n^entry:\n    %z = const u32 0\n    %p = elem.addr %out, %z\n    %u = add.wrap %z, %z\n    %q = lt %s, %s\n    %w = zext.i32 %q\n    store %p, %w\n    ret\n}\n";
    assert_eq!(typed_constants(typed, "%u"), ["u32 0", "u32 1"]);
    assert_eq!(typed_constants(typed, "%w"), ["i32 0", "i32 1"]);
    assert_eq!(typed_constants(typed, "%q"), ["bool false", "bool true"]);
    assert!(typed_constants(typed, "%p").is_empty());
    assert!(typed_constants(typed, "%nothing").is_empty());

    let reduce_on = std::env::var("ONURI_GPU_SMITH_REDUCE").is_ok_and(|v| v == "1");
    let mut mismatched: Vec<Kernel> = Vec::new();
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
            ..Default::default()
        };
        let spv = match cg_spirv::lower(&module, &opts) {
            Ok(w) => w,
            Err(e) => {
                fail(&k, format!("rejected: {}", e.to_json()));
                continue;
            }
        };
        words += spv.len();
        let want = match common::interp_guarded(&c, common::STEP_LIMIT, common::WALL_LIMIT) {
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
                    Err(e) => {
                        fail(&k, format!("MISMATCH: {e}"));
                        mismatched.push(k.clone());
                    }
                },
            }
        }
    }
    if let (true, Some(d)) = (reduce_on, &dev) {
        for k in mismatched.iter().take(4) {
            let small = reduce(k, d);
            let what = differs(&small, d).unwrap_or_else(|| {
                "NOT reproduced by the reducer's own check (the kernel is unchanged, or the difference is not stable)".into()
            });
            let path = dir.join(format!("seed-{}.min.oir", k.seed));
            let races = if small.groups == [1, 1] && small.size == [1, 1] {
                "one invocation, so no race"
            } else {
                "several invocations: NOT checked for races, read it before trusting it"
            };
            std::fs::write(&path, small.repro(&[format!("reduced ({races}); {what}")])).unwrap();
            println!(
                "cg-spirv gpu smith seed {}: reduced to {} lines ({})",
                k.seed,
                small.src.lines().count(),
                path.display()
            );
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
