// Splits the input words into commands.

import { BAD_OPCODE, Stop, TRUNCATED } from "./errors.ts";

export const BATCH = 5;

// Operand words after each opcode (index = opcode); -1: unknown; BATCH is read on its own.
const ARITY = [-1, 2, 3, 1, 1, -2, 2, 0, 1, 1, 0, 2, 2, 0, 3];

/** A command: its opcode and operands; for BATCH, `args` is [m] and `subs` its sub-operations. */
export interface Command {
  op: number;
  args: number[];
  subs: number[][]; // each: [2, key, L, w], [3, key], or [x] for a first word x that is neither
}

export class Reader {
  words: number[] = [];
  pos = 0;

  constructor() {
    const n = host.input_len();
    for (let i = 0; i < n; i++) this.words.push(host.input(i));
  }

  done(): boolean {
    return this.pos >= this.words.length;
  }

  private take(k: number): number[] {
    if (this.pos + k > this.words.length) throw new Stop(TRUNCATED);
    const w = this.words.slice(this.pos, this.pos + k);
    this.pos += k;
    return w;
  }

  /** The next command; throws Stop for 1 and 2. */
  command(): Command {
    const op = this.words[this.pos++];
    const n = op < ARITY.length ? ARITY[op] : -1;
    if (n === -1) throw new Stop(BAD_OPCODE);
    if (op !== BATCH) return { op, args: this.take(n), subs: [] };
    const [m] = this.take(1);
    const subs: number[][] = [];
    if (m < 1 || m > 8) return { op, args: [m], subs };
    for (let i = 0; i < m; i++) {
      const [sop] = this.take(1);
      if (sop === 2) subs.push([sop, ...this.take(3)]);
      else if (sop === 3) subs.push([sop, ...this.take(1)]);
      else {
        subs.push([sop]);
        break;
      }
    }
    return { op, args: [m], subs };
  }
}
