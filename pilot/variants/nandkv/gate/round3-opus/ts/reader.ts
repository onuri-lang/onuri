// reader.py: the input words, and the commands they spell.

// words[i] with Python's IndexError: a missing word throws.
export function at(a: number[], i: number): number {
  if (i < 0 || i >= a.length) throw new Error("IndexError: list index out of range");
  return a[i];
}

export function readInput(): number[] {
  const n = host.input_len();
  const words: number[] = [];
  for (let i = 0; i < n; i++) words.push(host.input(i));
  return words;
}

// A command tuple: [1, k, v], [op, k] for 2 and 3, [4], [5, s], [6, s, k].
export type Cmd = number[];

export function parse(words: number[]): [number, number, number, number, Cmd[]] {
  const P = at(words, 0), S = at(words, 1), W = at(words, 2), M = at(words, 3);
  const cmds: Cmd[] = [];
  let i = 4;
  const n = words.length;
  while (i < n) {
    const op = words[i];
    if (op === 1) {
      cmds.push([1, at(words, i + 1), at(words, i + 2)]);
      i += 3;
    } else if (op === 2 || op === 3) {
      cmds.push([op, at(words, i + 1)]);
      i += 2;
    } else if (op === 4) {
      cmds.push([4]);
      i += 1;
    } else if (op === 5) {
      cmds.push([5, at(words, i + 1)]);
      i += 2;
    } else if (op === 6) {
      cmds.push([6, at(words, i + 1), at(words, i + 2)]);
      i += 3;
    } else {
      break;
    }
  }
  return [P, S, W, M, cmds];
}
