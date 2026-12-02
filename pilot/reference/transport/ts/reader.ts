// Splits the input words into events.

import { BAD_OPCODE, Stop, TRUNCATED } from "./errors.ts";

export const OPEN = 1;
export const WRITE = 2;
export const ACK = 3;
export const DATA = 4;
export const FIN = 5;
export const CLOSE = 6;
export const TICK = 7;
export const STAT = 8;

// Operand words after each opcode (index = opcode); WRITE then takes as many bytes as its
// second operand. -1: unknown opcode.
const ARITY = [-1, 5, 2, 2, 3, 2, 1, 1, 1];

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

  take(n: number): number[] {
    if (this.pos + n > this.words.length) throw new Stop(TRUNCATED);
    const out = this.words.slice(this.pos, this.pos + n);
    this.pos += n;
    return out;
  }

  /** The next event as [opcode, operands]; throws Stop for 9 and 10. */
  event(): [number, number[]] {
    const op = this.take(1)[0];
    if (op >= ARITY.length || ARITY[op] < 0) throw new Stop(BAD_OPCODE);
    let args = this.take(ARITY[op]);
    if (op === WRITE) args = args.concat(this.take(args[1]));
    return [op, args];
  }
}
