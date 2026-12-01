//! Stage-1 task `conntrack` (STUB: to be replaced).

use crate::bench::Task;

pub static TASK: Task = Task {
    name: "conntrack",
    text: "# Task: conntrack\n",
    cases: |_| vec![vec![1], vec![2]],
    expected: |i| i.to_vec(),
    trace: None,
    no_heap: false,
};

/// Whether a case is within the limits the task text states (and the runtimes' 256-number cap).
pub fn within(_c: &[u32]) -> bool {
    true
}

/// Plausible mistakes in the Onuri reference (`from`, `to`); each must fail the grader.
pub const MUTATIONS: &[(&str, &str)] = &[];
