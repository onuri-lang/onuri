const STACK = 16;
const CALLS = 8;
const MAX_STEPS = 1000;
const MAX_OUT = 64;

const UNDERFLOW = 1, OVERFLOW = 2, DIV_ZERO = 3, BAD_ADDR = 4, PC_RANGE = 5;
const BAD_OP = 6, CALL_OVERFLOW = 7, EMPTY_RETURN = 8, STEP_LIMIT = 9, NO_INPUT = 10;
const OUT_LIMIT = 11;

const WITH_OPERAND = new Set([1, 12, 13, 14, 15, 16, 17, 28]);
const GROWS = new Set([1, 8, 10, 15, 20, 28]);

class Fault {
  code: number;
  constructor(code: number) {
    this.code = code;
  }
}

function needs(op: number, arg: number): number {
  if ([2, 8, 13, 14, 16, 19, 29].includes(op)) return 1;
  if ((op >= 3 && op <= 7) || op === 9 || op === 10 || (op >= 21 && op <= 27) || op === 30) {
    return 2;
  }
  if (op === 11) return 3;
  if (op === 28) return arg + 1;
  return 0;
}

function binary(op: number, a: number, b: number): number {
  switch (op) {
    case 3: return (a + b) >>> 0;
    case 4: return (a - b) >>> 0;
    case 5: return Math.imul(a, b) >>> 0;
    case 6: return Math.floor(a / b);
    case 7: return a % b;
    case 21: return a < b ? 1 : 0;
    case 22: return a === b ? 1 : 0;
    case 23: return (a & b) >>> 0;
    case 24: return (a | b) >>> 0;
    case 25: return (a ^ b) >>> 0;
    case 26: return b >= 32 ? 0 : (a << b) >>> 0;
    default: return b >= 32 ? 0 : a >>> b;
  }
}

class Vm {
  code: number[];
  data: number[];
  stack: number[] = [];
  calls: number[] = [];
  mem: number[] = new Array(16).fill(0);
  pc = 0;
  steps = 0;
  nextIn = 0;
  outs = 0;

  constructor(code: number[], data: number[]) {
    this.code = code;
    this.data = data;
  }

  check(): [number, number] {
    if (this.pc >= this.code.length) throw new Fault(PC_RANGE);
    if (this.steps === MAX_STEPS) throw new Fault(STEP_LIMIT);
    const op = this.code[this.pc];
    if (op > 30) throw new Fault(BAD_OP);
    let arg = 0;
    if (WITH_OPERAND.has(op)) {
      if (this.pc + 1 >= this.code.length) throw new Fault(PC_RANGE);
      arg = this.code[this.pc + 1];
    }
    if (this.stack.length < needs(op, arg)) throw new Fault(UNDERFLOW);
    if (GROWS.has(op) && this.stack.length === STACK) throw new Fault(OVERFLOW);
    const top = this.stack.length > 0 ? this.stack[this.stack.length - 1] : 0;
    if ((op === 6 || op === 7) && top === 0) throw new Fault(DIV_ZERO);
    if ((op === 15 || op === 16) && arg >= 16) throw new Fault(BAD_ADDR);
    if ((op === 29 || op === 30) && top >= 16) throw new Fault(BAD_ADDR);
    if (op === 17 && this.calls.length === CALLS) throw new Fault(CALL_OVERFLOW);
    if (op === 18 && this.calls.length === 0) throw new Fault(EMPTY_RETURN);
    if (op === 20 && this.nextIn === this.data.length) throw new Fault(NO_INPUT);
    if (op === 19 && this.outs === MAX_OUT) throw new Fault(OUT_LIMIT);
    return [op, arg];
  }

  pop(): number {
    return this.stack.pop() as number;
  }

  // Runs one instruction; true when the machine halted.
  step(): boolean {
    const [op, arg] = this.check();
    this.steps++;
    let next = this.pc + (WITH_OPERAND.has(op) ? 2 : 1);
    const st = this.stack;
    const n = st.length;
    if (op === 0) {
      return true;
    } else if (op === 1) {
      st.push(arg);
    } else if (op === 2) {
      st.pop();
    } else if ((op >= 3 && op <= 7) || (op >= 21 && op <= 27)) {
      const b = this.pop();
      const a = this.pop();
      st.push(binary(op, a, b));
    } else if (op === 8) {
      st.push(st[n - 1]);
    } else if (op === 9) {
      [st[n - 1], st[n - 2]] = [st[n - 2], st[n - 1]];
    } else if (op === 10) {
      st.push(st[n - 2]);
    } else if (op === 11) {
      st.push(st.splice(n - 3, 1)[0]);
    } else if (op === 12) {
      next = arg;
    } else if (op === 13 || op === 14) {
      const v = this.pop();
      if ((v === 0) === (op === 13)) next = arg;
    } else if (op === 15) {
      st.push(this.mem[arg]);
    } else if (op === 16) {
      this.mem[arg] = this.pop();
    } else if (op === 17) {
      this.calls.push(this.pc + 2);
      next = arg;
    } else if (op === 18) {
      next = this.calls.pop() as number;
    } else if (op === 19) {
      host.output(this.pop());
      this.outs++;
    } else if (op === 20) {
      st.push(this.data[this.nextIn++]);
    } else if (op === 28) {
      st.push(st[n - 1 - arg]);
    } else if (op === 29) {
      st.push(this.mem[this.pop()]);
    } else {
      const a = this.pop();
      this.mem[a] = this.pop();
    }
    this.pc = next;
    return false;
  }
}

function main(): void {
  const input: number[] = [];
  for (let i = 0; i < host.input_len(); i++) input.push(host.input(i));
  const l = input[0];
  const vm = new Vm(input.slice(1, 1 + l), input.slice(1 + l));
  try {
    while (!vm.step()) {
      // keep running
    }
    host.output(0);
    host.output(vm.stack.length);
    host.output(vm.steps);
  } catch (e) {
    if (!(e instanceof Fault)) throw e;
    host.output(e.code);
    host.output(vm.pc);
    host.output(vm.steps);
  }
}

main();
