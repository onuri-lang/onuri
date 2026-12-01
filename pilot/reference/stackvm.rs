#[derive(Clone, Copy, Debug)]
enum Fault {
    Underflow,
    Overflow,
    DivZero,
    BadAddr,
    PcRange,
    BadOp,
    CallOverflow,
    EmptyReturn,
    StepLimit,
    NoInput,
    OutLimit,
}

impl Fault {
    fn code(self) -> u32 {
        match self {
            Fault::Underflow => 1,
            Fault::Overflow => 2,
            Fault::DivZero => 3,
            Fault::BadAddr => 4,
            Fault::PcRange => 5,
            Fault::BadOp => 6,
            Fault::CallOverflow => 7,
            Fault::EmptyReturn => 8,
            Fault::StepLimit => 9,
            Fault::NoInput => 10,
            Fault::OutLimit => 11,
        }
    }
}

const STACK: usize = 16;
const CALLS: usize = 8;
const MAX_STEPS: u32 = 1000;
const MAX_OUT: u32 = 64;

fn has_operand(op: u32) -> bool {
    matches!(op, 1 | 12 | 13 | 14 | 15 | 16 | 17 | 28)
}

/// How many values an instruction pops or reads (PICK depends on its operand).
fn needs(op: u32, arg: u32) -> u64 {
    match op {
        2 | 8 | 13 | 14 | 16 | 19 | 29 => 1,
        3..=7 | 9 | 10 | 21..=27 | 30 => 2,
        11 => 3,
        28 => arg as u64 + 1,
        _ => 0,
    }
}

fn grows(op: u32) -> bool {
    matches!(op, 1 | 8 | 10 | 15 | 20 | 28)
}

struct Vm<'a> {
    code: &'a [u32],
    data: &'a [u32],
    stack: Vec<u32>,
    calls: Vec<usize>,
    mem: [u32; 16],
    pc: usize,
    steps: u32,
    next_in: usize,
    outs: u32,
}

impl<'a> Vm<'a> {
    fn new(code: &'a [u32], data: &'a [u32]) -> Self {
        Vm {
            code,
            data,
            stack: Vec::new(),
            calls: Vec::new(),
            mem: [0; 16],
            pc: 0,
            steps: 0,
            next_in: 0,
            outs: 0,
        }
    }

    fn top(&self) -> u32 {
        self.stack.last().copied().unwrap_or(0)
    }

    fn pop(&mut self) -> u32 {
        self.stack.pop().expect("checked before")
    }

    /// All checks before an instruction runs; gives the opcode and its operand.
    fn check(&self) -> Result<(u32, u32), Fault> {
        let op = *self.code.get(self.pc).ok_or(Fault::PcRange)?;
        if self.steps == MAX_STEPS {
            return Err(Fault::StepLimit);
        }
        if op > 30 {
            return Err(Fault::BadOp);
        }
        let mut arg = 0;
        if has_operand(op) {
            arg = *self.code.get(self.pc + 1).ok_or(Fault::PcRange)?;
        }
        if (self.stack.len() as u64) < needs(op, arg) {
            return Err(Fault::Underflow);
        }
        if grows(op) && self.stack.len() == STACK {
            return Err(Fault::Overflow);
        }
        let top = self.top();
        match op {
            6 | 7 if top == 0 => Err(Fault::DivZero),
            15 | 16 if arg >= 16 => Err(Fault::BadAddr),
            29 | 30 if top >= 16 => Err(Fault::BadAddr),
            17 if self.calls.len() == CALLS => Err(Fault::CallOverflow),
            18 if self.calls.is_empty() => Err(Fault::EmptyReturn),
            20 if self.next_in == self.data.len() => Err(Fault::NoInput),
            19 if self.outs == MAX_OUT => Err(Fault::OutLimit),
            _ => Ok((op, arg)),
        }
    }

    /// Runs one instruction; `Ok(true)` when the machine halted.
    fn step(&mut self) -> Result<bool, Fault> {
        let (op, arg) = self.check()?;
        self.steps += 1;
        let mut next = self.pc + if has_operand(op) { 2 } else { 1 };
        let n = self.stack.len();
        match op {
            0 => return Ok(true),
            1 => self.stack.push(arg),
            2 => {
                self.pop();
            }
            3..=7 | 21..=27 => {
                let b = self.pop();
                let a = self.pop();
                self.stack.push(binary(op, a, b));
            }
            8 => self.stack.push(self.stack[n - 1]),
            9 => self.stack.swap(n - 1, n - 2),
            10 => self.stack.push(self.stack[n - 2]),
            11 => {
                let a = self.stack.remove(n - 3);
                self.stack.push(a);
            }
            12 => next = arg as usize,
            13 | 14 => {
                let v = self.pop();
                if (v == 0) == (op == 13) {
                    next = arg as usize;
                }
            }
            15 => self.stack.push(self.mem[arg as usize]),
            16 => self.mem[arg as usize] = self.pop(),
            17 => {
                self.calls.push(self.pc + 2);
                next = arg as usize;
            }
            18 => next = self.calls.pop().expect("checked before"),
            19 => {
                let v = self.pop();
                host::output(v);
                self.outs += 1;
            }
            20 => {
                self.stack.push(self.data[self.next_in]);
                self.next_in += 1;
            }
            28 => self.stack.push(self.stack[n - 1 - arg as usize]),
            29 => {
                let a = self.pop() as usize;
                self.stack.push(self.mem[a]);
            }
            _ => {
                let a = self.pop() as usize;
                let v = self.pop();
                self.mem[a] = v;
            }
        }
        self.pc = next;
        Ok(false)
    }
}

fn binary(op: u32, a: u32, b: u32) -> u32 {
    match op {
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
    }
}

fn main() {
    let input: Vec<u32> = (0..host::input_len()).map(host::input).collect();
    let l = input[0] as usize;
    let mut vm = Vm::new(&input[1..1 + l], &input[1 + l..]);
    loop {
        match vm.step() {
            Ok(false) => {}
            Ok(true) => {
                host::output(0);
                host::output(vm.stack.len() as u32);
                host::output(vm.steps);
                break;
            }
            Err(f) => {
                host::output(f.code());
                host::output(vm.pc as u32);
                host::output(vm.steps);
                break;
            }
        }
    }
}
