// Choosing what to do on the chip: a beam search over the whole command script.

import { Chip, maxOf, minOf } from "./chip.ts";
import type { Step } from "./store.ts";

const OUT_LIMIT = 256;

// An action: Python's (1, src, dst) or (2, page).
export type Act = [1, number, number] | [2, number];

type GcOption = [number[][], number[], Act[]];

export class Node {
  pages: number[][];
  cnt: number[];
  words: number;
  parent: Node | null;
  acts: Act[];
  target: number | null;
  score = 0;

  constructor(pages: number[][], cnt: number[], words: number, parent: Node | null, acts: Act[], target: number | null) {
    this.pages = pages;
    this.cnt = cnt;
    this.words = words;
    this.parent = parent;
    this.acts = acts;
    this.target = target;
  }
}

// Python's lexicographic tuple comparison.
function cmpTuple(a: number[], b: number[]): number {
  for (let i = 0; i < a.length; i++) {
    if (a[i] !== b[i]) return a[i] < b[i] ? -1 : 1;
  }
  return 0;
}

// An exact key for a (pages, cnt) pair (Python compares the tuples).
function layoutKey(pages: number[][], cnt: number[]): string {
  return pages.map((pg) => pg.join(",")).join("|") + "/" + cnt.join(",");
}

// A key for tuple(sorted(zip(c, pl))): equal exactly when the multisets of (count, page) are.
function sortedKey(c: number[], pl: number[][]): string {
  const parts = c.map((x, t) => x + ":" + pl[t].join(","));
  parts.sort();
  return parts.join("|");
}

function destOrder(pages: number[][], cnt: number[], v: number, S: number, policy: number): number[] {
  const cands: number[] = [];
  for (let p = 0; p < pages.length; p++) if (p !== v && pages[p].length < S) cands.push(p);
  let key: (p: number) => number[];
  if (policy === 0) key = (p) => [-pages[p].length, -cnt[p], p];
  else if (policy === 1) key = (p) => [-pages[p].length, cnt[p], p];
  else key = (p) => [-cnt[p], -pages[p].length, p];
  cands.sort((a, b) => cmpTuple(key(a), key(b)));
  return cands;
}

function doMoves(pages: number[][], cnt: number[], v: number, recs: number[], S: number, policy: number): [number[][], Act[]] | null {
  const pl = pages.map((pg) => pg.slice());
  const acts: Act[] = [];
  const src = pl[v];
  for (const n of recs) {
    const order = destOrder(pl, cnt, v, S, policy);
    if (order.length === 0) return null;
    const d = order[0];
    const j = src.indexOf(n);
    if (j < 0) throw new Error("ValueError: not in list");
    const a = v * S + j;
    const b = d * S + pl[d].length;
    pl[d].push(n);
    acts.push([1, a, b]);
  }
  return [pl, acts];
}

export class Planner {
  chip: Chip;
  steps: Step[];
  M: number;
  beam: number;
  wfree: number;
  wdead: number;
  wdebt: number;
  deadline: number;
  suf: number[];

  constructor(chip: Chip, steps: Step[], M: number, beam: number, wfree: number, wdead: number, deadline: number, wdebt = 1.0) {
    this.chip = chip;
    this.steps = steps;
    this.M = M;
    this.beam = beam;
    this.wfree = wfree;
    this.wdead = wdead;
    this.wdebt = wdebt;
    this.deadline = deadline;
    const n = steps.length;
    const suf: number[] = new Array(n + 1).fill(0);
    for (let i = n - 1; i >= 0; i--) suf[i] = suf[i + 1] + steps[i].min_words;
    this.suf = suf;
  }

  gc_options(pages: number[][], cnt: number[], need: Set<number>, dele: Set<number>): GcOption[] {
    const chip = this.chip;
    const S = chip.S;
    const M = this.M;
    const out: GcOption[] = [[pages, cnt, []]];
    const seen = new Set<string>([layoutKey(pages, cnt)]);

    const add = (pg: number[][], c: number[], acts: Act[]): boolean => {
      const k = layoutKey(pg, c);
      if (seen.has(k)) return false;
      seen.add(k);
      out.push([pg, c, acts]);
      return true;
    };

    const explore = (pages: number[][], cnt: number[], acts: Act[], depth: number): void => {
      const rem = M - acts.length;
      if (rem <= 0) return;
      let info: [number, number, number[]][] = [];
      for (let v = 0; v < pages.length; v++) {
        if (pages[v].length === 0) continue;
        const L = chip.must_move(pages, v, need, dele);
        if (L === null) continue;
        info.push([L.length, v, L]);
      }
      if (info.length === 0) return;
      let pols: number[];
      if (depth > 0) {
        const m = minOf(info.map((x) => x[0]));
        info = info.filter((x) => x[0] === m);
        pols = [0];
      } else {
        pols = [0, 1, 2];
      }
      for (const [ln, v, L] of info) {
        const can_erase = chip.wear_ok_erase(cnt, v);
        for (const pol of ln ? pols : [0]) {
          if (can_erase && ln + 1 <= rem) {
            const r = doMoves(pages, cnt, v, L, S, pol);
            if (r === null) continue;
            const [pl, mv] = r;
            pl[v] = [];
            const c2 = cnt.slice();
            c2[v] += 1;
            const pg2 = pl;
            if (!chip.valid(pg2, need, dele)) continue;
            const acts2: Act[] = [...acts, ...mv, [2, v]];
            if (add(pg2, c2, acts2) && depth < 2) explore(pg2, c2, acts2, depth + 1);
          } else if (ln > 0 && depth === 0) {
            const k = Math.min(rem, ln);
            const r = doMoves(pages, cnt, v, L.slice(0, k), S, pol);
            if (r === null) continue;
            const [pl, mv] = r;
            add(pl, cnt, [...acts, ...mv]);
          }
        }
      }
    };

    explore(pages, cnt, [], 0);
    return out;
  }

  score(node: Node, need: Set<number>): number {
    const pages = node.pages;
    const S = this.chip.S;
    let free = 0;
    let filled = 0;
    const present = new Set<number>();
    for (const pg of pages) {
      free += S - pg.length;
      filled += pg.length;
      for (const n of pg) present.add(n);
    }
    let live = 0;
    for (const n of present) if (need.has(n)) live++;
    const dead = filled - live;
    const cnt = node.cnt;
    const lo = minOf(cnt);
    const gap = maxOf(cnt) - lo;
    let debt = 0;
    const slack = this.chip.W - gap;
    if (slack <= 1) {
      pages.forEach((pg, p) => {
        if (cnt[p] === lo) {
          let k = 0;
          for (const r of pg) if (!need.has(r)) k++;
          debt += pg.length - k * 0.5;
        }
      });
      if (slack === 1) debt *= 0.4;
    }
    return node.words - this.wfree * free - this.wdead * dead + this.wdebt * debt;
  }

  run(): Node[] | null {
    const chip = this.chip;
    const P = chip.P;
    const S = chip.S;
    const rootPages: number[][] = [];
    const rootCnt: number[] = [];
    for (let i = 0; i < P; i++) {
      rootPages.push([]);
      rootCnt.push(0);
    }
    const root = new Node(rootPages, rootCnt, 0, null, [], null);
    let beam: Node[] = [root];
    const steps = this.steps;
    for (let i = 0; i < steps.length; i++) {
      const st = steps[i];
      if (Date.now() > this.deadline) return null;
      // Python's insertion-ordered dict; replacing a value keeps its place.
      const best = new Map<string, Node>();
      const limit = OUT_LIMIT - this.suf[i + 1];
      for (const node of beam) {
        for (const [pg, c, acts] of this.gc_options(node.pages, node.cnt, st.need_pre, st.del_pre)) {
          let extra = 0;
          for (const a of acts) extra += a[0] === 1 ? 3 : 2;
          const w = node.words + st.min_words + extra;
          if (w > limit) continue;
          if (st.writes) {
            const groups = new Set<string>();
            for (let t = 0; t < P; t++) {
              if (pg[t].length >= S) continue;
              const g = pg[t].length + "," + c[t];
              if (groups.has(g)) continue;
              groups.add(g);
              const pl = pg.slice();
              pl[t] = [...pg[t], st.num];
              const key = sortedKey(c, pl);
              const old = best.get(key);
              if (old === undefined || old.words > w) best.set(key, new Node(pl, c, w, node, acts, t));
            }
          } else {
            const key = sortedKey(c, pg);
            const old = best.get(key);
            if (old === undefined || old.words > w) best.set(key, new Node(pg, c, w, node, acts, null));
          }
        }
      }
      if (best.size === 0) return null;
      const cands = [...best.values()];
      const need = st.need_post;
      for (const nd of cands) nd.score = this.score(nd, need);
      // Array.prototype.sort is stable, as Python's list.sort.
      cands.sort((a, b) => (a.score < b.score ? -1 : b.score < a.score ? 1 : 0));
      beam = cands.slice(0, this.beam);
    }
    let node = beam[0];
    const seq: Node[] = [];
    while (node.parent !== null) {
      seq.push(node);
      node = node.parent;
    }
    seq.reverse();
    return seq;
  }
}
