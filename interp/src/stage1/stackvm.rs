//! Stage-1 task `stackvm`: an interpreter loop with ordered error checks (error propagation,
//! fixed-capacity stacks, a step limit).

use crate::bench::{Task, any_u32, build};
use crate::pilot::Lcg;

pub static TASK: Task = Task {
    name: "stackvm",
    text: include_str!("../../../pilot/tasks/stackvm.md"),
    cases,
    expected,
    trace: None,
    no_heap: false,
    contract: None,
};

/// Opcodes with an operand word.
fn has_operand(op: u32) -> bool {
    matches!(op, 1 | 12 | 13 | 14 | 15 | 16 | 17 | 28)
}

/// The input for program `code` with input data `data`.
fn prog(code: &[u32], data: &[u32]) -> Vec<u32> {
    [vec![code.len() as u32], code.to_vec(), data.to_vec()].concat()
}

fn cases(hidden: bool) -> Vec<Vec<u32>> {
    // n! by a loop (memory cell 0 holds the product).
    let fact = [
        20, 1, 1, 16, 0, 8, 13, 19, 8, 15, 0, 5, 16, 0, 1, 1, 4, 12, 5, 15, 0, 19, 2, 0,
    ];
    // Every arithmetic, bit and memory instruction on the two data values, then a bad STOREI.
    let ops = [
        20, 20, 28, 1, 28, 1, 26, 19, 10, 10, 27, 19, 10, 10, 21, 19, 10, 10, 22, 19, 10, 10, 25,
        19, 10, 10, 23, 19, 10, 10, 24, 19, 10, 10, 4, 19, 10, 10, 5, 19, 10, 10, 7, 19, 10, 10, 6,
        19, 1, 5, 11, 19, 19, 19, 1, 7, 1, 3, 30, 1, 3, 29, 19, 1, 99, 1, 16, 30, 0,
    ];
    // A subroutine that squares its argument.
    let square = [20, 17, 5, 19, 0, 8, 5, 18];
    // Outputs 0, 1, 2, ... forever: stops at the output limit.
    let count = [1, 0, 8, 19, 1, 1, 3, 12, 2];
    let pushes: Vec<u32> = (0..17).flat_map(|i| [1, i]).collect();
    let full: Vec<u32> = (0..16).flat_map(|i| [1, i]).collect();
    build(
        "stackvm",
        hidden,
        [
            vec![7, 1, 2, 1, 3, 3, 19, 0],
            vec![5, 20, 20, 6, 19, 0, 7, 0],
        ],
        || {
            vec![
                vec![0],
                prog(&fact, &[10]),
                prog(&fact, &[13]),
                prog(&[17, 0], &[]),
                prog(&[12, 0], &[]),
                prog(&[18], &[]),
                prog(&[31], &[]),
                prog(&[1], &[]),
                prog(&[1, 4, 0], &[]),
                prog(&pushes, &[]),
                prog(&[1, 1, 3, 0], &[]),
                prog(&[15, 16, 0], &[]),
                prog(&[12, 50], &[]),
                prog(&[20, 20, 0], &[4]),
                prog(&count, &[]),
                prog(&ops, &[3, 33]),
                prog(&ops, &[u32::MAX, 31]),
                prog(&ops, &[5, 5]),
                prog(&ops, &[9, 0]),
                prog(&square, &[12]),
                prog(&square, &[70000]),
                prog(&[1, 1, 28, 1, 0], &[]),
                prog(&[1, 9, 1, 0, 7, 0], &[]),
                prog(&[13, 0, 0], &[]),
                prog(&[1, 0, 14, 0, 1, 2, 13, 9, 0, 1, 3, 0], &[]),
                // The 1000th instruction jumps out of range: the pc check (5) comes first.
                prog(&[20, 8, 2, 1, 1, 4, 8, 14, 3, 12, 99], &[249]),
                // PICK on a full stack overflows.
                prog(&[&full[..], &[28, 0, 0]].concat(), &[]),
            ]
        },
        random_program,
    )
}

fn random_program(rng: &mut Lcg) -> Vec<u32> {
    let len = 6 + rng.next(55) as usize;
    let mut code = Vec::new();
    for _ in 0..1 + rng.next(3) {
        if rng.next(2) == 0 {
            code.extend([1, rng.next(20)]);
        } else {
            code.push(20);
        }
    }
    while code.len() < len {
        let op = match rng.next(20) {
            0 => 31 + rng.next(3),
            1..=4 => 1,
            5 => 20,
            _ => rng.next(31),
        };
        code.push(op);
        if has_operand(op) {
            code.push(match op {
                1 if rng.next(3) == 0 => any_u32(rng),
                1 => rng.next(40),
                15 | 16 => rng.next(18),
                28 => rng.next(5),
                _ => rng.next(len as u32 + 2),
            });
        }
    }
    code.truncate(len);
    let data: Vec<u32> = (0..rng.next(12))
        .map(|_| {
            if rng.next(4) == 0 {
                any_u32(rng)
            } else {
                rng.next(10)
            }
        })
        .collect();
    prog(&code, &data)
}

fn expected(input: &[u32]) -> Vec<u32> {
    let l = input[0] as usize;
    let (code, data) = (&input[1..1 + l], &input[1 + l..]);
    let mut st: Vec<u32> = Vec::new();
    let mut calls: Vec<usize> = Vec::new();
    let mut mem = [0u32; 16];
    let (mut pc, mut steps, mut next_in) = (0usize, 0u32, 0usize);
    let mut out = Vec::new();
    let code_err = loop {
        let Some(&op) = code.get(pc) else { break 5 };
        if steps == 1000 {
            break 9;
        }
        if op > 30 {
            break 6;
        }
        if has_operand(op) && pc + 1 >= code.len() {
            break 5;
        }
        let arg = if has_operand(op) { code[pc + 1] } else { 0 };
        let need: u64 = match op {
            2 | 8 | 13 | 14 | 16 | 19 | 29 => 1,
            3..=7 | 9 | 10 | 21..=27 | 30 => 2,
            11 => 3,
            28 => arg as u64 + 1,
            _ => 0,
        };
        if (st.len() as u64) < need {
            break 1;
        }
        if matches!(op, 1 | 8 | 10 | 15 | 20 | 28) && st.len() == 16 {
            break 2;
        }
        let top = st.last().copied().unwrap_or(0);
        match op {
            6 | 7 if top == 0 => break 3,
            15 | 16 if arg >= 16 => break 4,
            29 | 30 if top >= 16 => break 4,
            17 if calls.len() == 8 => break 7,
            18 if calls.is_empty() => break 8,
            20 if next_in == data.len() => break 10,
            19 if out.len() == 64 => break 11,
            _ => {}
        }
        steps += 1;
        let mut next = pc + if has_operand(op) { 2 } else { 1 };
        let n = st.len();
        match op {
            0 => {
                out.extend([0, n as u32, steps]);
                return out;
            }
            1 => st.push(arg),
            2 => {
                st.pop();
            }
            3..=7 | 21..=27 => {
                let b = st.pop().unwrap();
                let a = st.pop().unwrap();
                st.push(match op {
                    3 => a.wrapping_add(b),
                    4 => a.wrapping_sub(b),
                    5 => a.wrapping_mul(b),
                    6 => a / b,
                    7 => a % b,
                    21 => (a < b) as u32,
                    22 => (a == b) as u32,
                    23 => a & b,
                    24 => a | b,
                    25 => a ^ b,
                    26 => a.checked_shl(b).unwrap_or(0),
                    _ => a.checked_shr(b).unwrap_or(0),
                });
            }
            8 => st.push(top),
            9 => st.swap(n - 1, n - 2),
            10 => st.push(st[n - 2]),
            11 => {
                let a = st.remove(n - 3);
                st.push(a);
            }
            12 => next = arg as usize,
            13 | 14 => {
                let v = st.pop().unwrap();
                if (v == 0) == (op == 13) {
                    next = arg as usize;
                }
            }
            15 => st.push(mem[arg as usize]),
            16 => mem[arg as usize] = st.pop().unwrap(),
            17 => {
                calls.push(pc + 2);
                next = arg as usize;
            }
            18 => next = calls.pop().unwrap(),
            19 => out.push(st.pop().unwrap()),
            20 => {
                st.push(data[next_in]);
                next_in += 1;
            }
            28 => st.push(st[n - 1 - arg as usize]),
            29 => {
                let a = st.pop().unwrap();
                st.push(mem[a as usize]);
            }
            _ => {
                let a = st.pop().unwrap();
                let v = st.pop().unwrap();
                mem[a as usize] = v;
            }
        }
        pc = next;
    };
    out.extend([code_err, pc as u32, steps]);
    out
}

/// Whether a case is within the limits the task text states.
pub fn within(c: &[u32]) -> bool {
    match c.first() {
        Some(&l) => l <= 200 && c.len() > l as usize && c.len() - 1 - l as usize <= 40,
        None => false,
    }
}

/// Plausible mistakes in the Onuri reference (`from`, `to`); each must fail the grader.
pub const MUTATIONS: &[(&str, &str)] = &[
    // The step limit checked after the opcode instead of before it.
    ("if vm.steps == 1000 {", "if vm.steps == 1001 {"),
    // ROT moving the top value down instead of the third one up.
    ("vm.stack[d - 3] = b;", "vm.stack[d - 3] = c;"),
    // CALL pushing the address of the CALL itself.
    (
        "vm.calls[vm.ncalls] = vm.pc + 2;",
        "vm.calls[vm.ncalls] = vm.pc;",
    ),
    // Shifts by 32 or more not giving 0.
    (
        "if b >= 32 { r = 0; } else { r = a << b; }",
        "r = a << (b & 31);",
    ),
];
