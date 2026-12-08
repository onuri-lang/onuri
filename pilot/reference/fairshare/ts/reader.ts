// Splits the input words into commands.

export const OPEN = 1;
export const CANCEL = 2;
export const WEIGHT = 3;
export const HOLD = 4;
export const RELEASE = 5;
export const QUERY = 6;

// Operand words after the opcode and the tick (index = opcode); -1: unknown opcode.
const OPERANDS = [-1, 5, 1, 2, 0, 0, 1];

export interface Command {
  op: number;
  tick: number;
  args: number[];
}

export class Reader {
  private words: number[] = [];
  private pos = 0;

  constructor() {
    const n = host.input_len();
    for (let i = 0; i < n; i++) this.words.push(host.input(i));
  }

  done(): boolean {
    return this.pos >= this.words.length;
  }

  /** The next command, or null if the opcode is unknown or the input ends inside it. */
  next(): Command | null {
    const op = this.words[this.pos];
    const n = op < OPERANDS.length ? OPERANDS[op] : -1;
    if (n < 0 || this.pos + 2 + n > this.words.length) return null;
    const cmd = {
      op,
      tick: this.words[this.pos + 1],
      args: this.words.slice(this.pos + 2, this.pos + 2 + n),
    };
    this.pos += 2 + n;
    return cmd;
  }
}
