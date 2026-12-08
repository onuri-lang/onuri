export type Cmd = [number, number[]];

export function readWords(): number[] {
  const n = host.input_len();
  const words: number[] = [];
  for (let i = 0; i < n; i++) words.push(host.input(i));
  return words;
}

const ARITY = new Map<number, number>([
  [1, 2],
  [2, 1],
  [3, 1],
  [4, 0],
  [5, 1],
  [6, 2],
]);

// Return [P, S, W, M, commands]; a command is [opcode, operands].
export function parse(words: number[]): [number, number, number, number, Cmd[]] {
  // Python's words[0..3] raise IndexError on a short list.
  if (words.length < 4) throw new Error("IndexError: list index out of range");
  const P = words[0], S = words[1], W = words[2], M = words[3];
  const cmds: Cmd[] = [];
  let i = 4;
  const n = words.length;
  while (i < n) {
    const op = words[i];
    const k = ARITY.get(op);
    if (k === undefined) throw new Error(`KeyError: ${op}`);
    cmds.push([op, words.slice(i + 1, i + 1 + k)]);
    i += 1 + k;
  }
  return [P, S, W, M, cmds];
}
