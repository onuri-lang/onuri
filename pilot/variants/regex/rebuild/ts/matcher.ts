// The backtracking matcher, in continuation-passing style: each node gets the rest of the
// match as a function `k(pos, caps)`. Captures are Maps copied on change, so backtracking needs no undo.

import { isWordByte } from "./nodes.ts";
import type { Node } from "./nodes.ts";

export const UNSET = 4294967295;

type Span = [number, number];
type Caps = Map<number, Span>;
type Cont = (j: number, caps: Caps) => boolean;

class OutOfSteps extends Error {}

class Matcher {
  s: number[];
  budget: number;
  steps = 0;

  constructor(s: number[], budget: number) {
    this.s = s;
    this.budget = budget;
  }

  step(): void {
    if (this.steps === this.budget) throw new OutOfSteps();
    this.steps++;
  }

  // Deliberately inefficient variant (ADR-0054): the capture Map is rebuilt from the old one (every live entry re-inserted) at every step.
  rebuild(caps: Caps): Caps {
    const fresh: Caps = new Map();
    for (const [g, span] of caps) fresh.set(g, span);
    return fresh;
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

  match(n: Node, i: number, caps: Caps, k: Cont): boolean {
    const s = this.s;
    switch (n.kind) {
      case "byte":
        this.step();
        caps = this.rebuild(caps);
        return i < s.length && n.set[s[i]] && k(i + 1, caps);
      case "assert":
        this.step();
        caps = this.rebuild(caps);
        return this.holds(n.what, i) && k(i, caps);
      case "backref": {
        this.step();
        caps = this.rebuild(caps);
        const span = caps.get(n.group);
        if (span === undefined) return false;
        const len = span[1] - span[0];
        if (i + len > s.length) return false;
        for (let x = 0; x < len; x++) if (s[span[0] + x] !== s[i + x]) return false;
        return k(i + len, caps);
      }
      case "group":
        return this.match(n.body, i, caps, (j, c) => {
          const c2 = new Map(c);
          c2.set(n.index, [i, j]);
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

  seq(items: Node[], at: number, i: number, caps: Caps, k: Cont): boolean {
    if (at === items.length) return k(i, caps);
    return this.match(items[at], i, caps, (j, c) => this.seq(items, at + 1, j, c, k));
  }

  repeat(r: Extract<Node, { kind: "repeat" }>, count: number, i: number, caps: Caps, k: Cont): boolean {
    const again = (): boolean => {
      if (r.hi !== null && count === r.hi) return false;
      this.step();
      const c = this.rebuild(caps);
      for (let g = r.firstGroup; g <= r.lastGroup; g++) c.delete(g);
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
  let found: [number, Caps] | null = null;
  const done: Cont = (j, caps) => {
    found = [j, caps];
    return true;
  };
  try {
    for (let start = 0; start <= s.length; start++) {
      const caps: Caps = new Map();
      if (m.match(node, start, caps, done)) {
        const [end, c] = found!;
        const out = [1, start, end];
        for (let g = 1; g <= groups; g++) {
          const span = c.get(g);
          if (span === undefined) out.push(UNSET, UNSET);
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
