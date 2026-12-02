// Splits the input words into commands.

import { BAD_OPCODE, Stop, TRUNCATED } from "./codes.ts";

// Operand words after each opcode (index = opcode); -1: unknown opcode.
const ARITY = [
  -1, // 0 is no command
  3, // 1 IFUP i addr mtu
  1, // 2 IFDOWN i
  4, // 3 ROUTE p l i gw
  2, // 4 UNROUTE p l
  2, // 5 NEIGH addr mac
  1, // 6 TICK n
  6, // 7 PACKET i src dst ttl len chk
  1, // 8 STATS i
  1, // 9 LOOKUP addr
  0, // 10 ROUTES
  0, // 11 NEIGHBOURS
  5, // 12 ACL action sp sl dp dl
];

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

  /** The next command as [opcode, operands]; throws Stop for 7 and 8. */
  command(): [number, number[]] {
    const op = this.take(1)[0];
    if (op >= ARITY.length || ARITY[op] < 0) throw new Stop(BAD_OPCODE);
    return [op, this.take(ARITY[op])];
  }
}
