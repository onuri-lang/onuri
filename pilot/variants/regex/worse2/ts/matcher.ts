// The backtracking matcher, in continuation-passing style: each node gets the rest of the
// match as a function `k(pos, caps)`. Captures are copied, so backtracking needs no undo.

import { isWordByte } from "./nodes.ts";
import type { Node } from "./nodes.ts";

export const UNSET = 4294967295;

type Span = [number, number] | null;
type Cont = (j: number, caps: Span[]) => boolean;

class OutOfSteps extends Error {}

class Matcher {
  s: number[];
  budget: number;
  log: number[] = [];

  constructor(s: number[], budget: number) {
    this.s = s;
    this.budget = budget;
  }

  step(): void {
    // Deliberately inefficient variant (ADR-0054): the steps so far are counted by a nested rescan of the step log (every entry against every entry) on every step.
    let steps = 0;
    for (const a of this.log) for (const b of this.log) if (a === b) steps++;
    if (steps === this.budget) throw new OutOfSteps();
    this.log.push(steps);
  }

  word(i: number): boolean {
    return i >= 0 && i < this.s.length && isWordByte(this.s[i]);
  }

  holds(what: string, i: number): boolean {
    if (what === "^") return i === 0;
    if (what === "$") return i === this.s.length;
    const boundary = this.word(i - 1) !== this.word(i);
    return boundary === (what === "b");
  }

  match(n: Node, i: number, caps: Span[], k: Cont): boolean {
    const s = this.s;
    switch (n.kind) {
      case "byte":
        this.step();
        return i < s.length && n.set[s[i]] && k(i + 1, caps);
      case "assert":
        this.step();
        return this.holds(n.what, i) && k(i, caps);
      case "backref": {
        this.step();
        const span = caps[n.group];
        if (span === null) return false;
        const len = span[1] - span[0];
        if (i + len > s.length) return false;
        for (let x = 0; x < len; x++) if (s[span[0] + x] !== s[i + x]) return false;
        return k(i + len, caps);
      }
      case "group":
        return this.match(n.body, i, caps, (j, c) => {
          const c2 = c.slice();
          c2[n.index] = [i, j];
          return k(j, c2);
        });
      case "seq":
        return this.seq(n.items, 0, i, caps, k);
      case "alt":
        return n.alts.some((a) => this.match(a, i, caps, k));
      case "repeat":
        return this.repeat(n, 0, i, caps, k);
    }
  }

  seq(items: Node[], at: number, i: number, caps: Span[], k: Cont): boolean {
    if (at === items.length) return k(i, caps);
    return this.match(items[at], i, caps, (j, c) => this.seq(items, at + 1, j, c, k));
  }

  repeat(r: Extract<Node, { kind: "repeat" }>, count: number, i: number, caps: Span[], k: Cont): boolean {
    const again = (): boolean => {
      if (r.hi !== null && count === r.hi) return false;
      this.step();
      const c = caps.slice();
      for (let g = r.firstGroup; g <= r.lastGroup; g++) c[g] = null;
      return this.match(r.body, i, c, (j, c2) => {
        // An iteration past the minimum must consume a byte.
        if (count >= r.lo && j === i) return false;
        return this.repeat(r, count + 1, j, c2, k);
      });
    };
    if (count < r.lo) return again();
    if (r.greedy) return again() || k(i, caps);
    return k(i, caps) || again();
  }
}

/** The result words for one subject. */
export function search(node: Node, groups: number, s: number[], budget: number): number[] {
  const m = new Matcher(s, budget);
  let found: [number, Span[]] | null = null;
  const done: Cont = (j, caps) => {
    found = [j, caps];
    return true;
  };
  try {
    for (let start = 0; start <= s.length; start++) {
      const caps: Span[] = new Array(groups + 1).fill(null);
      if (m.match(node, start, caps, done)) {
        const [end, c] = found!;
        const out = [1, start, end];
        for (let g = 1; g <= groups; g++) {
          const span = c[g];
          if (span === null) out.push(UNSET, UNSET);
          else out.push(span[0], span[1]);
        }
        return out;
      }
    }
  } catch (e) {
    if (e instanceof OutOfSteps) return [2];
    throw e;
  }
  return [0];
}
