// Splits the input words into the chip's shape and the command list.

export const PUT = 1;
export const DEL = 2;
export const GET = 3;
export const SNAP = 4;
export const FREE = 5;
export const READ = 6;

// Operand words after the opcode (index = opcode).
const OPERANDS = [0, 2, 1, 1, 0, 1, 2];

export interface Shape {
  pages: number; // P
  slots: number; // S, slots per page
  maxGap: number; // W, the largest allowed wear gap
  maxActions: number; // M, chip actions per command
}

export interface Command {
  num: number; // 1, 2, ... in input order
  op: number;
  args: number[];
}

export function readInput(): { shape: Shape; commands: Command[] } {
  const words: number[] = [];
  const n = host.input_len();
  for (let i = 0; i < n; i++) words.push(host.input(i));
  const shape = { pages: words[0], slots: words[1], maxGap: words[2], maxActions: words[3] };
  const commands: Command[] = [];
  let pos = 4;
  while (pos < words.length) {
    const op = words[pos];
    const k = OPERANDS[op];
    commands.push({ num: commands.length + 1, op, args: words.slice(pos + 1, pos + 1 + k) });
    pos += 1 + k;
  }
  return { shape, commands };
}
