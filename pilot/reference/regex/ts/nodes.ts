// The pattern tree the parser builds and the matcher walks, and the byte sets in it.

export type Node =
  | { kind: "byte"; set: boolean[] }
  | { kind: "assert"; what: string }
  | { kind: "backref"; group: number }
  | { kind: "group"; index: number; body: Node }
  | { kind: "seq"; items: Node[] }
  | { kind: "alt"; alts: Node[] }
  | {
      kind: "repeat";
      body: Node;
      lo: number;
      hi: number | null;
      greedy: boolean;
      firstGroup: number;
      lastGroup: number;
    };

export function setOf(test: (b: number) => boolean): boolean[] {
  const s: boolean[] = [];
  for (let b = 0; b < 256; b++) s.push(test(b));
  return s;
}

export const isDigit = (b: number): boolean => b >= 48 && b <= 57;
export const isWordByte = (b: number): boolean =>
  isDigit(b) || (b >= 65 && b <= 90) || (b >= 97 && b <= 122) || b === 95;
const isSpace = (b: number): boolean => b === 32 || (b >= 9 && b <= 13);
export const isAlnum = (b: number): boolean =>
  isDigit(b) || (b >= 65 && b <= 90) || (b >= 97 && b <= 122);

/** `\d \D \w \W \s \S` as a set, or null for another byte. */
export function classEscape(e: number): boolean[] | null {
  const tests: Record<string, (b: number) => boolean> = {
    d: isDigit,
    w: isWordByte,
    s: isSpace,
  };
  const c = String.fromCharCode(e);
  const base = tests[c.toLowerCase()];
  if (base === undefined || !"dwsDWS".includes(c)) return null;
  const negate = c !== c.toLowerCase();
  return setOf((b) => base(b) !== negate);
}

/** `\n \t \r` as their byte, or null. */
export function control(e: number): number | null {
  if (e === 110) return 10;
  if (e === 116) return 9;
  if (e === 114) return 13;
  return null;
}
