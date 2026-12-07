//! The fixed-seed IR-Csmith smoke test: a thousand generated programs (5,000 runs) on the
//! interpreter and every backend this host runs (x86-64 natively on Linux x86-64, a64-sim,
//! thumb-sim for the small profile; qemu-aarch64 with `ONURI_QEMU_AARCH64=1`), in CI time.
//!
//! - Every generated program verifies, prints and reads back as the same text, and runs to a
//!   defined end on the interpreter (no runtime error, step budget or stack overflow).
//! - Every backend agrees with the interpreter on every run, except the programs listed in
//!   [`KNOWN`] with the miscompile they show (found by this generator and not fixed yet). A
//!   listed program that now agrees fails the test, so the list only shrinks.
//! - No backend rejects a generated program: the generator stays inside what each lowers.
//! - No run passes the process time limit (120 s here; `IRSMITH_TIMEOUT_S`), reported apart
//!   from mismatches.
//! - Every backend ran: x64 (on Linux x86-64), a64-sim and, when enabled, qemu-aarch64 on
//!   every program, thumb-sim on at least 30% of them. The summary prints one line per
//!   backend, `<backend>: N programs, N agree, …`, for CI to grep.
//!
//! `IRSMITH_SMOKE_N` sets the number of programs (default [`N`]), `IRSMITH_JOBS` the worker
//! threads; the long campaigns use the `irsmith` binary. The qemu-aarch64 CI job runs it with
//! `ONURI_QEMU_AARCH64=1 QEMU_STACK_SIZE=64M cargo test -p irsmith --test smoke -- --nocapture`
//! and greps `^qemu-a64: N programs, N agree`.

use std::collections::BTreeSet;

use irsmith::generator::{self, Profile};
use irsmith::run::{self, End};
use irsmith::text;

/// Programs in the smoke run.
const N: u64 = 1000;

/// (backend, seed, mismatch class): known miscompiles within seeds 1..=N.
const KNOWN: &[(&str, u64, &str)] = &[];

/// The most entries [`KNOWN`] may have. It only goes down: a new miscompile is fixed or
/// reported, never parked here.
const KNOWN_MAX: usize = 0;

// Checked when the test compiles: `KNOWN` only shrinks (lower it, never raise `KNOWN_MAX`).
#[allow(clippy::absurd_extreme_comparisons)]
const _: () = assert!(KNOWN.len() <= KNOWN_MAX, "KNOWN only shrinks");

#[test]
fn generated_programs_print_and_read_back() {
    irsmith::with_stack(|| {
        for seed in 1..=100 {
            let p = generator::generate(seed);
            let t = text::print(&p.module, &[]);
            let m = text::read(&t).unwrap_or_else(|e| panic!("seed {seed}: {e}\n{t}"));
            assert_eq!(text::print(&m, &[]), t, "seed {seed}");
            // The same values, not only the same text: the interpreter agrees with itself.
            for c in &p.cases {
                assert_eq!(run::interp(&p.module, c), run::interp(&m, c), "seed {seed}");
            }
        }
    });
}

#[test]
fn generator_is_deterministic_and_mixes_profiles() {
    let a = text::print(&generator::generate(7).module, &[]);
    let b = text::print(&generator::generate(7).module, &[]);
    assert_eq!(a, b);
    let small = (1..=200)
        .filter(|&s| generator::generate(s).profile == Profile::Small)
        .count();
    assert!((40..=120).contains(&small), "{small} of 200 small");
}

#[test]
fn reducer_keeps_the_mismatch() {
    // A backend that "miscompiles" every program with an output: it drops the last word.
    struct Lossy;
    impl run::Backend for Lossy {
        fn name(&self) -> &'static str {
            "lossy"
        }
        fn accepts(&self, _: Profile) -> bool {
            true
        }
        fn run(
            &self,
            m: &onuri_interp::ir::Module,
            cases: &[Vec<u32>],
        ) -> Result<Vec<run::Outcome>, String> {
            Ok(cases
                .iter()
                .map(|c| {
                    let mut o = run::interp(m, c);
                    o.out.pop();
                    o
                })
                .collect())
        }
    }
    irsmith::with_stack(|| {
        let p = (1..)
            .map(generator::generate)
            .find(|p| {
                let w = run::interp(&p.module, &p.cases[0]);
                w.end == End::Ok && w.out.len() > 3 && irsmith::reduce::size(&p.module) > 200
            })
            .unwrap();
        let t = irsmith::reduce::Target {
            backend: &Lossy,
            case: p.cases[0].clone(),
            class: "out".into(),
        };
        assert!(t.holds(&p.module));
        let small = irsmith::reduce::reduce(&p.module, &t, 3000);
        assert!(t.holds(&small));
        let (before, after) = (
            irsmith::reduce::size(&p.module),
            irsmith::reduce::size(&small),
        );
        assert!(after * 4 < before, "only {before} -> {after}");
    });
}

/// A candidate of the reducer can degenerate into a cycle of blocks without instructions
/// (`^l: br ^l`). The interpreter's step budget ends it (ADR-0042; it used to hang the
/// worker), so it is a timeout and the reducer refuses it.
#[test]
fn a_program_that_spins_in_an_empty_block_is_a_timeout_not_a_hang() {
    let m = onuri_interp::parse::parse(
        "onuri.ir 0\nextern fn @output(u32) -> unit\nentry\nfn @main() -> unit {\n^entry:\n    %x = const u32 7\n    call_extern @output(%x)\n    br ^l\n^l:\n    br ^l\n}\n",
    )
    .unwrap();
    let w = irsmith::with_stack(|| run::interp(&m, &[]));
    assert_eq!(w.end, End::Timeout);
    assert_eq!(w.out, [7]);
    struct Never;
    impl run::Backend for Never {
        fn name(&self) -> &'static str {
            "never"
        }
        fn accepts(&self, _: Profile) -> bool {
            true
        }
        fn run(
            &self,
            _: &onuri_interp::ir::Module,
            _: &[Vec<u32>],
        ) -> Result<Vec<run::Outcome>, String> {
            panic!("a program the interpreter does not end is not sent to a backend")
        }
    }
    let t = irsmith::reduce::Target {
        backend: &Never,
        case: vec![],
        class: "out".into(),
    };
    assert!(!irsmith::with_stack(|| t.holds(&m)));
}

#[test]
fn smoke() {
    // A loaded CI host must not turn a slow run into a failure: a generous process limit.
    if std::env::var_os("IRSMITH_TIMEOUT_S").is_none() {
        // SAFETY: set before any thread of this test reads it; no other test reads it.
        unsafe { std::env::set_var("IRSMITH_TIMEOUT_S", "120") };
    }
    let n: u64 = std::env::var("IRSMITH_SMOKE_N")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(N);
    let backends = run::all_backends();
    let names: Vec<&str> = backends.iter().map(|b| b.name()).collect();
    let jobs = std::env::var("IRSMITH_JOBS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()));
    let t = irsmith::campaign(1..n + 1, jobs, &backends, &|_| {});
    // One line per backend for CI to grep: `^x64: N programs, N agree`.
    eprint!("{}", t.summary());
    assert!(t.bad_programs.is_empty(), "{:?}", t.bad_programs);
    assert!(t.rejected.is_empty(), "rejected: {:?}", t.rejected);
    assert!(
        t.timeouts.is_empty(),
        "runs past the {} s limit (a hang, or raise IRSMITH_TIMEOUT_S): {:?}",
        run::process_timeout().as_secs(),
        t.timeouts
    );
    // Which backends ran, and on how much: a runner that silently ran nothing is a failure.
    let ran = |b: &str| t.runs.get(b).copied().unwrap_or(0);
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        assert_eq!(ran("x64"), n, "x64 must run every program here");
    }
    assert_eq!(ran("a64"), n, "a64-sim must run every program");
    if names.contains(&"qemu-a64") {
        assert_eq!(ran("qemu-a64"), n, "qemu-aarch64 must run every program");
    }
    assert!(
        ran("thumb") * 10 >= n * 3,
        "thumb-sim ran only {} of {n} programs (the small profile is ~40%)",
        ran("thumb")
    );
    let ok = t.ends.get("ok").copied().unwrap_or(0);
    let runs: u64 = t.ends.values().sum();
    assert!(ok * 3 > runs, "only {ok} of {runs} runs end normally");
    // Known miscompiles: only allowed to shrink, and each must name a backend that ran.
    for (b, s, _) in KNOWN {
        assert!(
            names.contains(b),
            "KNOWN names {b} (seed {s}), which did not run here: {names:?}"
        );
        assert!(*s <= n, "KNOWN seed {s} is past the {n} programs run");
    }
    let found: BTreeSet<(&str, u64, String)> = t
        .mismatches
        .iter()
        .map(|(b, s, _, c)| (*b, *s, c.clone()))
        .collect();
    let known: BTreeSet<(&str, u64, String)> = KNOWN
        .iter()
        .map(|(b, s, c)| (*b, *s, c.to_string()))
        .collect();
    let new: Vec<_> = found.difference(&known).collect();
    let fixed: Vec<_> = known.difference(&found).collect();
    assert!(
        new.is_empty(),
        "new mismatches (reproduce with `irsmith show SEED`): {new:?}"
    );
    assert!(fixed.is_empty(), "fixed; remove from KNOWN: {fixed:?}");
}
