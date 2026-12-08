//! Contract checkers (ADR-0056 decisions 1 and 6), in a crate of their own so that they, and
//! only they, are built with overflow checks in release builds too (the workspace's
//! `[profile.release.package.bench-check]`): an overflow in a checker panics, which the grader
//! turns into a harness fault of its case (the grade is held), never a wrapped pass (decision 6
//! rule 4). The interpreter's own build, and so its step counts, are untouched.
//!
//! Every checker here is also held to checked arithmetic and no panicking index by the lints
//! below (`cargo clippy -D warnings` in CI). A checker in another crate (the harness's hidden
//! checkers) follows the same pattern: a crate of its own with the release-profile override in
//! its workspace, these lints, and its own [`overflow_probe`] (the grader calls a contract's
//! probe before every check and refuses to check if it does not panic).
//!
//! Public checkers of benchmark tasks go here, one module each. [`example`] is a test fixture,
//! not a benchmark task.

#![deny(clippy::arithmetic_side_effects, clippy::indexing_slicing)]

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
    pub fn new(property: &'static str, detail: impl Into<String>) -> Violation {
        Violation {
            property,
            detail: detail.into(),
        }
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

/// `x + 1` with plain `+`, built as this crate's checkers are: it panics on `u32::MAX` exactly
/// when this crate has overflow checks. A `Contract`'s `overflow_probe`; the grader calls it
/// with `u32::MAX` and refuses to check if it returns.
#[allow(clippy::arithmetic_side_effects)]
pub fn overflow_probe(x: u32) -> u32 {
    std::hint::black_box(x) + 1
}

/// A test fixture (not a benchmark task): the "order" contract. The input is `n` values; a
/// valid output is the indices `0..n`, each once, in an order in which the values never
/// decrease (ties in any order). At most `n` words.
pub mod example {
    use super::Violation;

    /// The contract's maximum: one word per input word.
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

#[cfg(test)]
mod tests {
    #[test]
    fn the_probe_panics_on_overflow() {
        assert_eq!(super::overflow_probe(1), 2);
        assert!(std::panic::catch_unwind(|| super::overflow_probe(u32::MAX)).is_err());
    }
}
