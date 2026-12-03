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
//!
//! `IRSMITH_SMOKE_N` sets the number of programs (default [`N`]); the long campaigns use the
//! `irsmith` binary.

use std::collections::BTreeSet;

use irsmith::generator::{self, Profile};
use irsmith::run::{self, End};
use irsmith::text;

/// Programs in the smoke run.
const N: u64 = 1000;

/// (backend, seed, mismatch class): known miscompiles within seeds 1..=N.
const KNOWN: &[(&str, u64, &str)] = &[];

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

#[test]
fn smoke() {
    let n: u64 = std::env::var("IRSMITH_SMOKE_N")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(N);
    let backends = run::all_backends();
    let jobs = std::thread::available_parallelism().map_or(1, |n| n.get());
    let t = irsmith::campaign(1..n + 1, jobs, &backends, &|_| {});
    eprint!("{}", t.summary());
    assert!(t.bad_programs.is_empty(), "{:?}", t.bad_programs);
    assert!(t.rejected.is_empty(), "rejected: {:?}", t.rejected);
    let ok = t.ends.get("ok").copied().unwrap_or(0);
    let runs: u64 = t.ends.values().sum();
    assert!(ok * 3 > runs, "only {ok} of {runs} runs end normally");
    let found: BTreeSet<(&str, u64, String)> = t
        .mismatches
        .iter()
        .map(|(b, s, _, c)| (*b, *s, c.clone()))
        .collect();
    let known: BTreeSet<(&str, u64, String)> = KNOWN
        .iter()
        .filter(|(b, s, _)| *s <= n && backends.iter().any(|x| x.name() == *b))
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
