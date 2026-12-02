// Splits the input words into the pattern, the step budget and the subjects.

export interface Input {
  pattern: number[];
  budget: number;
  subjects: number[][];
}

export function read(): Input {
  const words: number[] = [];
  const n = host.input_len();
  for (let i = 0; i < n; i++) words.push(host.input(i));
  const plen = words[0];
  const pattern = words.slice(1, 1 + plen);
  const budget = words[1 + plen];
  const count = words[2 + plen];
  const subjects: number[][] = [];
  let pos = 3 + plen;
  for (let k = 0; k < count; k++) {
    const len = words[pos];
    subjects.push(words.slice(pos + 1, pos + 1 + len));
    pos += 1 + len;
  }
  return { pattern, budget, subjects };
}
