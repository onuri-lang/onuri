export const PUT = 1;
export const DEL = 2;
export const GET = 3;
export const SNAP = 4;
export const FREE = 5;
export const READ = 6;

export type Command = [number, number, number | null, number | null];

export function readWords(): number[] {
  const n = host.input_len();
  const words: number[] = [];
  for (let i = 0; i < n; i++) words.push(host.input(i));
  return words;
}

export function readHeader(words: number[]): [number, number, number, number] {
  return [words[0], words[1], words[2], words[3]];
}

// Return a list of (number, opcode, operand_a, operand_b); unused operands are null.
export function parseCommands(words: number[]): Command[] {
  const commands: Command[] = [];
  let i = 4;
  let num = 0;
  while (i < words.length) {
    num += 1;
    const op = words[i];
    if (op === PUT || op === READ) {
      commands.push([num, op, words[i + 1], words[i + 2]]);
      i += 3;
    } else if (op === DEL || op === GET || op === FREE) {
      commands.push([num, op, words[i + 1], null]);
      i += 2;
    } else if (op === SNAP) {
      commands.push([num, op, null, null]);
      i += 1;
    } else {
      throw new Error("unknown opcode");
    }
  }
  return commands;
}
