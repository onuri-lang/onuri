declare const host: any;

function main(): void {
  const n: number = host.input_len();
  const rd = (i: number): number => (i < n ? host.input(i) : 0);
  const L: number = n > 0 ? host.input(0) : 0;
  const prog: number[] = [];
  for (let i = 0; i < L; i++) prog.push(rd(1 + i));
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

  const needs = (op: number, operand: number): number => {
    switch (op) {
      case 2: case 8: case 13: case 14: case 16: case 19: case 29:
        return 1;
      case 3: case 4: case 5: case 6: case 7: case 9: case 10:
      case 21: case 22: case 23: case 24: case 25: case 26: case 27: case 30:
        return 2;
      case 11:
        return 3;
      case 28:
        return operand + 1;
      default:
        return 0;
    }
  };

  const grows = (op: number): boolean =>
    op === 1 || op === 8 || op === 10 || op === 15 || op === 20 || op === 28;

  let err = 0;
  for (;;) {
    if (pc > L - 1 || pc < 0) { err = 5; break; }
    if (steps >= 1000) { err = 9; break; }
    const op = prog[pc];
    if (op > 30) { err = 6; break; }
    let operand = 0;
    if (hasOperand(op)) {
      if (pc + 1 > L - 1) { err = 5; break; }
      operand = prog[pc + 1];
    }
    if (stack.length < needs(op, operand)) { err = 1; break; }
    if (grows(op) && stack.length >= 16) { err = 2; break; }

    const sp = stack.length;
    let next = pc + (hasOperand(op) ? 2 : 1);

    if (op === 0) {
      steps++;
      host.output(0);
      host.output(stack.length);
      host.output(steps);
      return;
    }

    switch (op) {
      case 1: stack.push(operand >>> 0); break;
      case 2: stack.pop(); break;
      case 3: case 4: case 5: case 6: case 7:
      case 21: case 22: case 23: case 24: case 25: case 26: case 27: {
        const b = stack[sp - 1];
        const a = stack[sp - 2];
        let r = 0;
        if ((op === 6 || op === 7) && b === 0) { err = 3; break; }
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
          case 27: r = b >= 32 ? 0 : a >>> b; break;
        }
        stack.pop(); stack.pop(); stack.push(r);
        break;
      }
      case 8: stack.push(stack[sp - 1]); break;
      case 9: { const t = stack[sp - 1]; stack[sp - 1] = stack[sp - 2]; stack[sp - 2] = t; break; }
      case 10: stack.push(stack[sp - 2]); break;
      case 11: {
        const a = stack[sp - 3], b = stack[sp - 2], c = stack[sp - 1];
        stack[sp - 3] = b; stack[sp - 2] = c; stack[sp - 1] = a;
        break;
      }
      case 12: next = operand; break;
      case 13: { const v = stack.pop()!; if (v === 0) next = operand; break; }
      case 14: { const v = stack.pop()!; if (v !== 0) next = operand; break; }
      case 15:
        if (operand > 15) { err = 4; break; }
        stack.push(mem[operand]);
        break;
      case 16:
        if (operand > 15) { err = 4; break; }
        mem[operand] = stack.pop()!;
        break;
      case 17:
        if (calls.length >= 8) { err = 7; break; }
        calls.push(pc + 2);
        next = operand;
        break;
      case 18:
        if (calls.length === 0) { err = 8; break; }
        next = calls.pop()!;
        break;
      case 19:
        if (outCount >= 64) { err = 11; break; }
        host.output(stack.pop()! >>> 0);
        outCount++;
        break;
      case 20:
        if (dataPos >= data.length) { err = 10; break; }
        stack.push(data[dataPos++] >>> 0);
        break;
      case 28: stack.push(stack[sp - 1 - operand]); break;
      case 29: {
        const a = stack[sp - 1];
        if (a > 15) { err = 4; break; }
        stack[sp - 1] = mem[a];
        break;
      }
      case 30: {
        const a = stack[sp - 1];
        if (a > 15) { err = 4; break; }
        const v = stack[sp - 2];
        stack.pop(); stack.pop();
        mem[a] = v;
        break;
      }
    }
    if (err !== 0) break;
    steps++;
    pc = next;
  }

  host.output(err);
  host.output(pc >>> 0);
  host.output(steps);
}

main();
