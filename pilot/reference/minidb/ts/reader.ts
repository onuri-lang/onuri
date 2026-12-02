// Splits the input words into commands.

import { BAD_OPCODE, Stop, TRUNCATED } from "./errors.ts";

// Operand words after each opcode (index = opcode); INSERT (3) then takes as many values as
// its second operand. -1: unknown opcode.
const ARITY = [-1, 2, 1, 2, 2, 2, 4, 3, 2, 4, 4, 3, 1, 0, 0, 0];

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

  /** The next command as [opcode, operands]; throws Stop for 10 and 11. */
  command(): [number, number[]] {
    const op = this.take(1)[0];
    if (op >= ARITY.length || ARITY[op] < 0) throw new Stop(BAD_OPCODE);
    let args = this.take(ARITY[op]);
    if (op === 3) args = args.concat(this.take(args[1]));
    return [op, args];
  }
}
