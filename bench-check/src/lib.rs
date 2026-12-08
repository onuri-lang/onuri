//! Contract checkers (ADR-0056 decisions 1 and 6). Every checker is compiled **in this crate**,
//! so that ADR-0056 decision 6 rule 4 holds by construction: no checker can wrap.
//!
//! - **Only this crate builds a [`Contract`].** Its fields are private and its constructor is
//!   `pub(crate)`, so a contract's `max_output` and `check` are always plain functions of this
//!   crate, whose pointers are taken here: they are codegened here, under this crate's lints
//!   and build settings, never inlined into or instantiated in the grader. A contract written
//!   elsewhere does not compile:
//!
//!   ```compile_fail,E0451
//!   fn wraps(i: &[u32], _: &[u32]) -> Result<(), bench_check::Violation> {
//!       if i.iter().fold(0u32, |a, x| a.wrapping_add(*x)) == 1 { Ok(()) } else { Err(bench_check::Violation::new("sum", String::new())) }
//!   }
//!   static C: bench_check::Contract = bench_check::Contract { version: "x", max_output: |n| n, check: wraps };
//!   ```
//!
//!   ```compile_fail,E0624
//!   fn wraps(_: &[u32], _: &[u32]) -> Result<(), bench_check::Violation> { Ok(()) }
//!   static C: bench_check::Contract = bench_check::Contract::new("x", |n| n, wraps);
//!   ```
//!
//! - **No unchecked integer arithmetic at all.** The lints below are forbidden (no `allow` can
//!   undo them): no `+ - * / %` and no shifts on integers (use `checked_*` or `saturating_*`
//!   and handle `None`), no indexing that can panic, no `as` casts. CI runs clippy on this crate
//!   with `-D warnings` and checks that the attribute is here and no `#[inline]`, `allow` or
//!   generic `pub fn` is (`.github/workflows/ci.yml`).
//! - **Overflow checks in release too** (`[profile.release.package.bench-check]` in the
//!   workspace), as defence in depth for what the lints do not see (`Iterator::sum`, for
//!   example): an overflow panics, which the grader makes a held grade, never a pass. The
//!   release-mode tests in CI show it (`fixtures::SUM`).
//!
//! Public checkers of benchmark tasks go here, one module each, with a `pub static` contract.
//! The harness's hidden checkers follow the same pattern in a crate of their own.

// Without `external-checkers`, no crate but this one can build a contract.
#![cfg_attr(
    not(feature = "external-checkers"),
    doc = "\n```compile_fail,E0599\nfn ok(_: &[u32], _: &[u32]) -> Result<(), bench_check::Violation> { Ok(()) }\nstatic C: bench_check::Contract = bench_check::Contract::external(\"x\", |n| n, ok);\n```\n"
)]
#![forbid(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::as_conversions
)]

/// The first property of a contract an output violates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// The property's name, as the task text names it. A fixed string, so it cannot carry a
    /// case's data.
    pub property: &'static str,
    /// What is wrong, for this case: shown to the agent for visible cases only (as a wrong
    /// output shows the expected one); for hidden cases only to researchers.
    pub detail: String,
}

impl Violation {
    pub fn new(property: &'static str, detail: String) -> Violation {
        Violation { property, detail }
    }
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.detail.is_empty() {
            write!(f, "{}", self.property)
        } else {
            write!(f, "{}: {}", self.property, self.detail)
        }
    }
}

/// The checker of a contract-graded task (ADR-0056 decisions 1 and 6). Built only in this crate
/// (see the crate's documentation); the grader only reads it.
///
/// A checker is deterministic and stateless (no clock, no randomness, no state between cases),
/// sees only the case's input and the program's output, returns `Err` for every malformed
/// output and never panics on purpose. The grader rejects an output longer than `max_output`
/// before `check` sees it, and runs each check in a guarded thread: a panic (an overflow
/// included) or a check over 1 s is a harness fault of its case, and the grade is held.
pub struct Contract {
    version: &'static str,
    max_output: fn(usize) -> usize,
    check: fn(&[u32], &[u32]) -> Result<(), Violation>,
}

impl Contract {
    /// A contract: its checker `version` (change it with every change to the other two), the
    /// longest output the text allows for an input of `n` words, and the check.
    pub(crate) const fn new(
        version: &'static str,
        max_output: fn(usize) -> usize,
        check: fn(&[u32], &[u32]) -> Result<(), Violation>,
    ) -> Contract {
        Contract {
            version,
            max_output,
            check,
        }
    }

    /// A contract built by a checker crate outside this repository: the harness's crate of
    /// hidden checkers (ADR-0008 decision 2), which cannot live here. Only with the feature
    /// `external-checkers`, off by default, which no crate of this repository enables (CI
    /// checks). A crate that enables it is bound by this crate's rules, and checks them itself:
    ///
    /// - `#![forbid(clippy::arithmetic_side_effects, clippy::indexing_slicing,
    ///   clippy::as_conversions)]`, with clippy `-D warnings` in its CI;
    /// - `[profile.release.package.<crate>] overflow-checks = true` in its workspace;
    /// - every contract a `pub static` of that crate, built with this function there, whose
    ///   `max_output` and `check` are plain functions of that crate: no `#[inline]`, no
    ///   `allow(`, no generic `pub fn` (the same source check as `.github/workflows/ci.yml`);
    /// - its contract tests run in release too, with a wrapping-sum reproducer that must be a
    ///   fault, never accepted.
    ///
    /// ```
    /// fn check(_: &[u32], _: &[u32]) -> Result<(), bench_check::Violation> { Ok(()) }
    /// fn max_output(n: usize) -> usize { n }
    /// pub static CONTRACT: bench_check::Contract =
    ///     bench_check::Contract::external("x-1", max_output, check);
    /// assert_eq!(CONTRACT.version(), "x-1");
    /// ```
    #[cfg(feature = "external-checkers")]
    #[doc(hidden)]
    pub const fn external(
        version: &'static str,
        max_output: fn(usize) -> usize,
        check: fn(&[u32], &[u32]) -> Result<(), Violation>,
    ) -> Contract {
        Contract::new(version, max_output, check)
    }

    /// The checker's version: every grade records it, and a regrade names it (decision 6 rule 1).
    pub fn version(&self) -> &'static str {
        self.version
    }

    /// The longest output the contract allows for an input of `input_len` words.
    pub fn max_output(&self, input_len: usize) -> usize {
        (self.max_output)(input_len)
    }

    /// Whether `output` meets the contract for `input`; `Err` names the first violated property.
    /// The grader calls it only with `output.len() <= max_output(input.len())`.
    pub fn check(&self, input: &[u32], output: &[u32]) -> Result<(), Violation> {
        (self.check)(input, output)
    }
}

/// The "order" contract, a test fixture's (not a benchmark task's): the input is `n` values; a
/// valid output is the indices `0..n`, each once, in an order in which the values never
/// decrease (ties in any order); at most `n` words.
pub mod example {
    use super::{Contract, Violation};

    /// The contract.
    pub static CONTRACT: Contract = Contract::new("order-1", max_output, check);

    /// One word per input word.
    pub fn max_output(n: usize) -> usize {
        n
    }

    /// Properties, in the order the text states them: `count`, `range`, `distinct`, `order`.
    pub fn check(input: &[u32], output: &[u32]) -> Result<(), Violation> {
        let n = input.len();
        if output.len() != n {
            return Err(Violation::new(
                "count",
                format!("{} indices for {n} values", output.len()),
            ));
        }
        let mut seen = vec![false; n];
        for (at, &p) in output.iter().enumerate() {
            let Some(slot) = usize::try_from(p).ok().and_then(|p| seen.get_mut(p)) else {
                return Err(Violation::new(
                    "range",
                    format!("index {p} at position {at}"),
                ));
            };
            if std::mem::replace(slot, true) {
                return Err(Violation::new(
                    "distinct",
                    format!("index {p} again at position {at}"),
                ));
            }
        }
        let value = |p: u32| usize::try_from(p).ok().and_then(|p| input.get(p)).copied();
        for (at, w) in output.windows(2).enumerate() {
            let (Some(&a), Some(&b)) = (w.first(), w.get(1)) else {
                continue;
            };
            if value(a) > value(b) {
                return Err(Violation::new(
                    "order",
                    format!("the value at position {at} is larger than the next"),
                ));
            }
        }
        Ok(())
    }
}

/// Contracts the grader's tests use (feature `fixtures`; never in a benchmark grader).
#[cfg(feature = "fixtures")]
pub mod fixtures {
    use super::{Contract, Violation, example};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Duration;

    /// Until set, [`FAULTY`] panics on any output that starts with index 0 of an input of 3 or
    /// more values (the "fixed" checker is the same version: a test stands in for a rebuild).
    pub static FIXED: AtomicBool = AtomicBool::new(false);

    /// The order contract with a bug: it panics (see [`FIXED`]).
    pub static FAULTY: Contract = Contract::new("faulty-1", example::max_output, faulty);

    fn faulty(input: &[u32], output: &[u32]) -> Result<(), Violation> {
        if !FIXED.load(Ordering::SeqCst) && input.len() >= 3 && output.first() == Some(&0) {
            panic!("the faulty checker's bug");
        }
        example::check(input, output)
    }

    /// Checks of [`SLOW`] started.
    pub static SLOW_STARTED: AtomicUsize = AtomicUsize::new(0);

    /// The order contract, 150 ms per check.
    pub static SLOW: Contract = Contract::new("slow-1", example::max_output, slow);

    fn slow(input: &[u32], output: &[u32]) -> Result<(), Violation> {
        SLOW_STARTED.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(150));
        example::check(input, output)
    }

    /// A contract whose check panics whenever it is called.
    pub static PANICS: Contract = Contract::new("p", example::max_output, panics);

    fn panics(_: &[u32], _: &[u32]) -> Result<(), Violation> {
        panic!("called")
    }

    /// The security review's reproducer of a wrapping check (#267, V3): "the input sums to 1".
    /// `[u32::MAX, 2]` sums to 1 only by wrapping; built in this crate, the sum overflows and
    /// panics (a held grade), in debug and in release alike.
    pub static SUM: Contract = Contract::new("sum-1", example::max_output, sums_to_one);

    fn sums_to_one(input: &[u32], _: &[u32]) -> Result<(), Violation> {
        let s: u32 = input.iter().sum();
        if s == 1 {
            Ok(())
        } else {
            Err(Violation::new("sum", format!("the input sums to {s}")))
        }
    }
}
