// Splits the input words into commands.

import { BAD_OPCODE, Stop, TRUNCATED } from "./errors.ts";

// Opcodes, and the number of operand words that follow each one.
export const PLAN = 1;
export const OPEN = 2;
export const CLOSE = 3;
export const USE = 4;
export const QUOTE = 5;
export const BILL = 6;
export const REFUND = 7;
export const INVOICE = 8;
export const ACCOUNT = 9;
export const PRICE = 10;
export const STATEMENT = 11;
export const CHANGE = 12;
export const CREDIT = 13;

const ARITY = new Map<number, number>([
  [PLAN, 7],
  [OPEN, 2],
  [CLOSE, 1],
  [USE, 3],
  [QUOTE, 1],
  [BILL, 1],
  [REFUND, 2],
  [INVOICE, 1],
  [ACCOUNT, 1],
  [PRICE, 2],
  [STATEMENT, 1],
  [CHANGE, 3],
  [CREDIT, 2],
]);

/** Reads the input once, then hands out one command at a time. */
export class Reader {
  words: number[] = [];
  pos = 0;

  constructor() {
    const n = host.input_len();
    for (let i = 0; i < n; i++) this.words.push(host.input(i));
  }

  /** Whether every word has been read. */
  done(): boolean {
    return this.pos >= this.words.length;
  }

  /** The next `n` words; throws Stop(TRUNCATED) if fewer are left. */
  take(n: number): number[] {
    if (this.pos + n > this.words.length) throw new Stop(TRUNCATED);
    const out = this.words.slice(this.pos, this.pos + n);
    this.pos += n;
    return out;
  }

  /** The next command as [opcode, operands]; throws Stop for 14 and 15. */
  command(): [number, number[]] {
    const op = this.take(1)[0];
    const n = ARITY.get(op);
    if (n === undefined) throw new Stop(BAD_OPCODE);
    return [op, this.take(n)];
  }
}
