// Splits the input words into commands.

import { BAD_OPCODE, Stop, TRUNCATED } from "./errors.ts";

// Operand words after each opcode (index = opcode); -1: unknown opcode.
const ARITY = [-1, 2, 0, 1, 1, 1, 1, 2, 1, 1, 0, 2, 1];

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

  /** The next command as [opcode, operands]; throws Stop for 12 and 13. */
  command(): [number, number[]] {
    const op = this.words[this.pos++];
    const n = op < ARITY.length ? ARITY[op] : -1;
    if (n < 0) throw new Stop(BAD_OPCODE);
    if (this.pos + n > this.words.length) throw new Stop(TRUNCATED);
    const args = this.words.slice(this.pos, this.pos + n);
    this.pos += n;
    return [op, args];
  }
}
