declare const host: any;

function main(): void {
  const n: number = host.input_len();
  if (n === 0) return;
  const L: number = host.input(0);
  const prog: number[] = [];
  for (let i = 0; i < L; i++) {
    prog.push(1 + i < n ? host.input(1 + i) : 0);
  }
  const data: number[] = [];
  for (let i = 1 + L; i < n; i++) data.push(host.input(i));
  let dataPos = 0;

  const stack: number[] = [];
  const calls: number[] = [];
  const mem: number[] = new Array(16).fill(0);
  let pc = 0;
  let steps = 0;
  let outCount = 0;

  const hasOperand = (op: number): boolean =>
    op === 1 || op === 12 || op === 13 || op === 14 || op === 15 || op === 16 || op === 17 || op === 28;

  const fail = (code: number): void => {
    host.output(code);
    host.output(pc >>> 0);
    host.output(steps);
  };

  while (true) {
    if (pc < 0 || pc > L - 1) { fail(5); return; }
    if (steps >= 1000) { fail(9); return; }
    const op = prog[pc];
    if (op > 30) { fail(6); return; }
    let operand = 0;
    if (hasOperand(op)) {
      if (pc + 1 > L - 1) { fail(5); return; }
      operand = prog[pc + 1];
    }
    // stack requirement
    let need = 0;
    switch (op) {
      case 2: case 8: case 13: case 14: case 16: case 19: case 29:
        need = 1; break;
      case 3: case 4: case 5: case 6: case 7: case 9: case 10:
      case 21: case 22: case 23: case 24: case 25: case 26: case 27: case 30:
        need = 2; break;
      case 11: need = 3; break;
      case 28: need = operand + 1; break;
      default: need = 0;
    }
    if (stack.length < need) { fail(1); return; }
    const grows = op === 1 || op === 8 || op === 10 || op === 15 || op === 20 || op === 28;
    if (grows && stack.length >= 16) { fail(2); return; }

    const sp = stack.length;
    let next = pc + (hasOperand(op) ? 2 : 1);
    switch (op) {
      case 0:
        steps++;
        host.output(0);
        host.output(stack.length);
        host.output(steps);
        return;
      case 1: stack.push(operand >>> 0); break;
      case 2: stack.pop(); break;
      case 3: case 4: case 5: case 6: case 7:
      case 21: case 22: case 23: case 24: case 25: case 26: case 27: {
        const b = stack[sp - 1];
        const a = stack[sp - 2];
        let r = 0;
        if ((op === 6 || op === 7) && b === 0) { fail(3); return; }
        switch (op) {
          case 3: r = (a + b) >>> 0; break;
          case 4: r = (a - b) >>> 0; break;
          case 5: r = Math.imul(a, b) >>> 0; break;
          case 6: r = Math.floor(a / b) >>> 0; break;
          case 7: r = (a % b) >>> 0; break;
          case 21: r = a < b ? 1 : 0; break;
          case 22: r = a === b ? 1 : 0; break;
          case 23: r = (a & b) >>> 0; break;
          case 24: r = (a | b) >>> 0; break;
          case 25: r = (a ^ b) >>> 0; break;
          case 26: r = b >= 32 ? 0 : (a << b) >>> 0; break;
          case 27: r = b >= 32 ? 0 : (a >>> b) >>> 0; break;
        }
        stack.pop(); stack.pop();
        stack.push(r);
        break;
      }
      case 8: stack.push(stack[sp - 1]); break;
      case 9: {
        const t = stack[sp - 1];
        stack[sp - 1] = stack[sp - 2];
        stack[sp - 2] = t;
        break;
      }
      case 10: stack.push(stack[sp - 2]); break;
      case 11: {
        const a = stack[sp - 3], b = stack[sp - 2], c = stack[sp - 1];
        stack[sp - 3] = b; stack[sp - 2] = c; stack[sp - 1] = a;
        break;
      }
      case 12: next = operand; break;
      case 13: { const v = stack.pop() as number; if (v === 0) next = operand; break; }
      case 14: { const v = stack.pop() as number; if (v !== 0) next = operand; break; }
      case 15:
        if (operand > 15) { fail(4); return; }
        stack.push(mem[operand]);
        break;
      case 16:
        if (operand > 15) { fail(4); return; }
        mem[operand] = stack.pop() as number;
        break;
      case 17:
        if (calls.length >= 8) { fail(7); return; }
        calls.push(pc + 2);
        next = operand;
        break;
      case 18:
        if (calls.length === 0) { fail(8); return; }
        next = calls.pop() as number;
        break;
      case 19:
        if (outCount >= 64) { fail(11); return; }
        outCount++;
        host.output((stack.pop() as number) >>> 0);
        break;
      case 20:
        if (dataPos >= data.length) { fail(10); return; }
        stack.push(data[dataPos++] >>> 0);
        break;
      case 28: stack.push(stack[sp - 1 - operand]); break;
      case 29: {
        const a = stack[sp - 1];
        if (a > 15) { fail(4); return; }
        stack[sp - 1] = mem[a];
        break;
      }
      case 30: {
        const a = stack[sp - 1];
        if (a > 15) { fail(4); return; }
        const v = stack[sp - 2];
        stack.pop(); stack.pop();
        mem[a] = v;
        break;
      }
    }
    steps++;
    pc = next;
  }
}

main();
