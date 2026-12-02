// Recursive-descent parser: pattern bytes to a tree, or the first syntax error.

import {
  BAD_BACKREF,
  BAD_ESCAPE,
  BAD_GROUP,
  BAD_RANGE,
  BAD_REPEAT,
  NOTHING_TO_REPEAT,
  REPEAT_ORDER,
  RegexError,
  TOO_MANY_GROUPS,
  UNCLOSED_CLASS,
  UNCLOSED_GROUP,
  UNMATCHED_PAREN,
} from "./errors.ts";
import { classEscape, control, isAlnum, isDigit, setOf } from "./nodes.ts";
import type { Node } from "./nodes.ts";

const MAX_GROUPS = 9;
const ch = (s: string): number => s.charCodeAt(0);
const isQuantifier = (c: number | undefined): boolean =>
  c === ch("*") || c === ch("+") || c === ch("?") || c === ch("{");

class Parser {
  p: number[];
  i = 0;
  groups = 0;
  closed = new Set<number>();

  constructor(p: number[]) {
    this.p = p;
  }

  peek(ahead = 0): number | undefined {
    return this.p[this.i + ahead];
  }

  alternation(): Node {
    const alts = [this.sequence()];
    while (this.peek() === ch("|")) {
      this.i++;
      alts.push(this.sequence());
    }
    return alts.length === 1 ? alts[0] : { kind: "alt", alts };
  }

  sequence(): Node {
    const items: Node[] = [];
    for (;;) {
      const c = this.peek();
      if (c === undefined || c === ch("|") || c === ch(")")) break;
      if (isQuantifier(c)) throw new RegexError(NOTHING_TO_REPEAT, this.i);
      const firstGroup = this.groups + 1;
      let [node, repeatable] = this.atom();
      if (isQuantifier(this.peek())) {
        if (!repeatable) throw new RegexError(NOTHING_TO_REPEAT, this.i);
        const [lo, hi] = this.quantifier();
        const greedy = this.peek() !== ch("?");
        if (!greedy) this.i++;
        node = { kind: "repeat", body: node, lo, hi, greedy, firstGroup, lastGroup: this.groups };
      }
      items.push(node);
    }
    return { kind: "seq", items };
  }

  quantifier(): [number, number | null] {
    const q = this.p[this.i];
    this.i++;
    if (q === ch("*")) return [0, null];
    if (q === ch("+")) return [1, null];
    if (q === ch("?")) return [0, 1];
    const at = this.i - 1;
    const lo = this.number(at);
    let hi: number | null = lo;
    if (this.peek() === ch(",")) {
      this.i++;
      hi = this.peek() === ch("}") ? null : this.number(at);
    }
    if (this.peek() !== ch("}")) throw new RegexError(BAD_REPEAT, at);
    this.i++;
    if (lo > 255 || (hi !== null && hi > 255)) throw new RegexError(BAD_REPEAT, at);
    if (hi !== null && lo > hi) throw new RegexError(REPEAT_ORDER, at);
    return [lo, hi];
  }

  number(at: number): number {
    let n = 0;
    let digits = 0;
    while (this.peek() !== undefined && isDigit(this.peek()!)) {
      n = n * 10 + this.p[this.i] - 48;
      digits++;
      this.i++;
    }
    if (digits < 1 || digits > 3) throw new RegexError(BAD_REPEAT, at);
    return n;
  }

  atom(): [Node, boolean] {
    const at = this.i;
    const c = this.p[this.i++];
    if (c === ch("(")) return [this.group(at), true];
    if (c === ch("[")) return [{ kind: "byte", set: this.cls(at) }, true];
    if (c === ch(".")) return [{ kind: "byte", set: setOf(() => true) }, true];
    if (c === ch("^") || c === ch("$")) return [{ kind: "assert", what: String.fromCharCode(c) }, false];
    if (c === ch("\\")) return this.escape(at);
    return [{ kind: "byte", set: setOf((b) => b === c) }, true];
  }

  group(at: number): Node {
    let index = 0;
    if (this.peek() === ch("?")) {
      if (this.peek(1) !== ch(":")) throw new RegexError(BAD_GROUP, at);
      this.i += 2;
    } else {
      if (this.groups === MAX_GROUPS) throw new RegexError(TOO_MANY_GROUPS, at);
      index = ++this.groups;
    }
    const body = this.alternation();
    if (this.peek() !== ch(")")) throw new RegexError(UNCLOSED_GROUP, at);
    this.i++;
    if (index === 0) return body;
    this.closed.add(index);
    return { kind: "group", index, body };
  }

  escape(at: number): [Node, boolean] {
    const e = this.peek();
    if (e === undefined) throw new RegexError(BAD_ESCAPE, at);
    this.i++;
    const set = classEscape(e);
    if (set !== null) return [{ kind: "byte", set }, true];
    if (e === ch("b") || e === ch("B")) return [{ kind: "assert", what: String.fromCharCode(e) }, false];
    if (e >= 49 && e <= 57) {
      if (!this.closed.has(e - 48)) throw new RegexError(BAD_BACKREF, at);
      return [{ kind: "backref", group: e - 48 }, true];
    }
    const b = control(e);
    if (b !== null) return [{ kind: "byte", set: setOf((x) => x === b) }, true];
    if (isAlnum(e)) throw new RegexError(BAD_ESCAPE, at);
    return [{ kind: "byte", set: setOf((x) => x === e) }, true];
  }

  /** A single byte (number) or a set (boolean[]). */
  classItem(): number | boolean[] {
    const at = this.i;
    const c = this.p[this.i++];
    if (c !== ch("\\")) return c;
    const e = this.peek();
    if (e === undefined) throw new RegexError(BAD_ESCAPE, at);
    this.i++;
    const set = classEscape(e);
    if (set !== null) return set;
    const b = control(e);
    if (b !== null) return b;
    if (isAlnum(e)) throw new RegexError(BAD_ESCAPE, at);
    return e;
  }

  cls(start: number): boolean[] {
    const negate = this.peek() === ch("^");
    if (negate) this.i++;
    const members = setOf(() => false);
    let first = true;
    for (;;) {
      const c = this.peek();
      if (c === undefined) throw new RegexError(UNCLOSED_CLASS, start);
      if (c === ch("]") && !first) {
        this.i++;
        break;
      }
      first = false;
      const at = this.i;
      const item = this.classItem();
      if (typeof item !== "number") {
        for (let b = 0; b < 256; b++) if (item[b]) members[b] = true;
        continue;
      }
      let hi = item;
      const next = this.peek(1);
      if (this.peek() === ch("-") && next !== undefined && next !== ch("]")) {
        this.i++;
        const end = this.classItem();
        if (typeof end !== "number" || end < item) throw new RegexError(BAD_RANGE, at);
        hi = end;
      }
      for (let b = item; b <= hi; b++) members[b] = true;
    }
    return members.map((m) => m !== negate);
  }
}

/** The tree and the number of capture groups; throws RegexError. */
export function parse(pattern: number[]): [Node, number] {
  const ps = new Parser(pattern);
  const node = ps.alternation();
  if (ps.i < pattern.length) throw new RegexError(UNMATCHED_PAREN, ps.i);
  return [node, ps.groups];
}
