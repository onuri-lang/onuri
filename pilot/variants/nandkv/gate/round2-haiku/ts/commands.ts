// Reading the command script from the input words (commands.py).

export type Command = [number, number, number[]];

function at(words: number[], i: number): number {
  if (i >= words.length) throw new Error("list index out of range");
  return words[i];
}

/** Return a list of [number, opcode, operands]; numbers count from 1. */
export function parseCommands(words: number[]): Command[] {
  const commands: Command[] = [];
  let i = 0;
  let num = 0;
  while (i < words.length) {
    const op = words[i];
    num += 1;
    let args: number[];
    let size: number;
    if (op === 1 || op === 6) {
      args = [at(words, i + 1), at(words, i + 2)];
      size = 3;
    } else if (op === 2 || op === 3 || op === 5) {
      args = [at(words, i + 1)];
      size = 2;
    } else if (op === 4) {
      args = [];
      size = 1;
    } else {
      throw new Error(`unknown opcode ${op}`);
    }
    commands.push([num, op, args]);
    i += size;
  }
  return commands;
}
