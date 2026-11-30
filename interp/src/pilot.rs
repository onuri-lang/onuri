//! Graders for the RFC-0001 AI pilot tasks (pilot/README.md, pilot/tasks/*.md).
//!
//! Each task reads numbers through `@input`, writes numbers through `@output`, and is checked
//! against a reference written here, on the visible examples from the task text and on hidden
//! cases from a fixed seed. Some tasks add memory checks (no copies, no heap, files closed).

use crate::front::{Candidate, compile_with};
use crate::host::TaskHost;
use crate::interp::Machine;

pub const TASKS: [&str; 5] = ["ring", "checksum", "handles", "merge", "maxinc"];

/// Result of grading one submission.
#[derive(Debug, Clone, PartialEq)]
pub struct Grade {
    pub compiled: bool,
    /// First compile or check error, or the first failing case.
    pub error: Option<String>,
    pub passed: usize,
    pub total: usize,
}

impl Grade {
    pub fn ok(&self) -> bool {
        self.compiled && self.passed == self.total
    }
}

struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: u32) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n as u64) as u32
    }
}

/// Visible examples (also printed in the task text) followed by hidden cases.
pub fn cases(task: &str, hidden: bool) -> Vec<Vec<u32>> {
    let mut out: Vec<Vec<u32>> = match task {
        "ring" => vec![vec![5, 6, 0, 0, 0], vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 0]],
        "checksum" => vec![vec![1, 2, 3, 4], vec![255, 0, 7]],
        "handles" => vec![vec![1, 2, 3], vec![4]],
        "merge" => vec![vec![2, 1, 4, 3, 2, 3, 9], vec![0, 1, 5]],
        "maxinc" => vec![vec![3, 4, 9, 9, 2], vec![1, 0, 5]],
        _ => panic!("unknown task `{task}`"),
    };
    if hidden {
        let mut rng = Lcg(0x5EED ^ task.len() as u64);
        for _ in 0..8 {
            let n = 1 + rng.next(40);
            let c = match task {
                "ring" => (0..n)
                    .map(|_| {
                        if rng.next(3) == 0 {
                            0
                        } else {
                            1 + rng.next(1000)
                        }
                    })
                    .collect(),
                "checksum" => (0..n).map(|_| rng.next(256)).collect(),
                "handles" => (0..rng.next(12)).map(|_| rng.next(100)).collect(),
                "merge" => {
                    let (na, nb) = (rng.next(15), rng.next(15));
                    let mut a: Vec<u32> = (0..na).map(|_| rng.next(50)).collect();
                    let mut b: Vec<u32> = (0..nb).map(|_| rng.next(50)).collect();
                    a.sort();
                    b.sort();
                    [vec![na], a, vec![nb], b].concat()
                }
                _ => {
                    let len = 1 + rng.next(16);
                    let vals: Vec<u32> = (0..len).map(|_| rng.next(10)).collect();
                    [vec![len], vals, vec![rng.next(6)]].concat()
                }
            };
            out.push(c);
        }
    }
    out
}

fn fletcher(d: &[u32]) -> u32 {
    let (mut a, mut b) = (0u32, 0u32);
    for x in d {
        a = (a + x) % 255;
        b = (b + a) % 255;
    }
    (b << 8) | a
}

/// The expected output for one input.
pub fn expected(task: &str, input: &[u32]) -> Vec<u32> {
    match task {
        "ring" => {
            let mut q = std::collections::VecDeque::new();
            let mut out = Vec::new();
            for &v in input {
                if v == 0 {
                    out.push(q.pop_front().unwrap_or(0xFFFF_FFFE));
                } else if q.len() == 8 {
                    out.push(0xFFFF_FFFF);
                } else {
                    q.push_back(v);
                }
            }
            out
        }
        "checksum" => {
            let h = input.len() / 2;
            vec![
                fletcher(input),
                fletcher(&input[..h]),
                fletcher(&input[h..]),
            ]
        }
        "handles" => vec![input.iter().map(|id| id * 3 + 1).sum()],
        "merge" => {
            let na = input[0] as usize;
            let mut all = [&input[1..1 + na], &input[2 + na..]].concat();
            all.sort();
            all
        }
        "maxinc" => {
            let len = input[0] as usize;
            let mut a = input[1..1 + len].to_vec();
            for _ in 0..input[1 + len] {
                let m = *a.iter().max().unwrap();
                let i = a.iter().position(|&x| x == m).unwrap();
                a[i] += 1;
            }
            a
        }
        _ => panic!("unknown task `{task}`"),
    }
}

/// Compile `src` under `cand`, run every case, and check outputs and the task's memory rules.
pub fn grade(task: &str, cand: Candidate, src: &str, hidden: bool) -> Grade {
    let cs = cases(task, hidden);
    let total = cs.len();
    let fail = |compiled, error: String, passed| Grade {
        compiled,
        error: Some(error),
        passed,
        total,
    };
    let m = match compile_with(src, cand) {
        Ok(m) => m,
        Err(d) => return fail(false, d.to_json(), 0),
    };
    if let Err(ds) = crate::check::check(&m) {
        return fail(false, ds[0].to_json(), 0);
    }
    let mut passed = 0;
    let mut error = None;
    for (k, input) in cs.iter().enumerate() {
        let mut vm = match Machine::new(&m, TaskHost::new(input.clone())) {
            Ok(vm) => vm,
            Err(d) => return fail(true, d.to_json(), 0),
        };
        let result = vm
            .run_entry()
            .map_err(|d| d.to_json())
            .and_then(|_| vm.host.finish());
        let want = expected(task, input);
        let problem = match result {
            Err(e) => Some(e),
            Ok(()) if vm.host.output != want => Some(format!(
                "case {k}: output {:?}, expected {want:?}",
                vm.host.output
            )),
            Ok(())
                if matches!(task, "checksum" | "merge" | "maxinc" | "ring")
                    && vm.stats.heap_ops > 0 =>
            {
                Some(format!("case {k}: uses the heap"))
            }
            Ok(()) if task == "checksum" && vm.stats.byte_copies > 0 => {
                Some(format!("case {k}: copies bytes"))
            }
            Ok(()) => None,
        };
        match problem {
            None => passed += 1,
            Some(p) if error.is_none() => error = Some(p),
            Some(_) => {}
        }
    }
    Grade {
        compiled: true,
        error,
        passed,
        total,
    }
}
