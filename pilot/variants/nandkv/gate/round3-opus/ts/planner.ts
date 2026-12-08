// planner.py: choosing what to do on the chip: depth-first search with failure memo.
//
// Python's time.process_time() (CPU time) is performance.now() (wall time) here, with the same
// limits. The fail dict's key (c, canon) is the JSON text of that pair. random.Random (MT19937,
// random(), shuffle) is ported at the end of this file.
import { Chip, cmpSeq, getk, pyMax, pyMin } from "./chip.ts";
import type { Counts, Pages } from "./chip.ts";
import { DELETE, VALUE } from "./model.ts";
import type { Info, Phase } from "./model.ts";
import type { Cmd } from "./reader.ts";
import { NONE } from "./writer.ts";

export class Abort {}

// An action option: ["E", p, np_, nc] or ["M", a, q, r].
type Opt = { k: "E"; p: number; np_: Pages; nc: Counts } | { k: "M"; a: number; q: number; r: number };
// A finish: (np_, res); res is a number or a list (of numbers or None).
type Fin = [Pages, number | (number | null)[]];

// time.process_time()
export function clock(): number {
  return performance.now() / 1000;
}

export class Planner {
  nodes = 0;
  nodeLimit = 2 ** 60;
  rng: Rng | null = null;
  deadline = 1e18;
  chip: Chip;
  M: number;
  cmds: Cmd[];
  pre: Phase[];
  post: Phase[];
  info: Info[];
  n: number;
  fail: Map<string, [number, number][]>;
  out: ((number | null)[] | null)[];
  acts: number[][];
  limit: number;
  base: number[];
  words: number;

  constructor(chip: Chip, M: number, cmds: Cmd[], pre: Phase[], post: Phase[], info: Info[]) {
    this.chip = chip;
    this.M = M;
    this.cmds = cmds;
    this.pre = pre;
    this.post = post;
    this.info = info;
    this.n = cmds.length;
    this.fail = new Map();
    this.out = new Array(this.n).fill(null);
    this.acts = [];
    this.limit = 256;
    this.base = new Array(this.n + 1).fill(0);
    this.words = 0;
  }

  // ---- helpers -------------------------------------------------------
  // Records that must survive: required value records and useful delete records,
  // mapped to their copy counts.
  needed(pages: Pages, phase: Phase): [Set<number>, Map<number, number>] {
    const chip = this.chip;
    const rkey = chip.rkey;
    const rkind = chip.rkind;
    const cnt = new Map<number, number>();
    const maxrec = new Map<number, number>();
    const haveval = new Set<number>();
    for (const pg of pages) {
      for (const r of pg) {
        const c0 = cnt.get(r);
        cnt.set(r, (c0 === undefined ? 0 : c0) + 1);
        const k = getk(rkey, r);
        const m = maxrec.get(k);
        if (r > (m === undefined ? -1 : m)) maxrec.set(k, r);
        if (getk(rkind, r) === VALUE) haveval.add(k);
      }
    }
    const need = new Set<number>();
    for (const r of cnt.keys()) {
      if (phase.req.has(r)) need.add(r);
      else if (getk(rkind, r) === DELETE && getk(maxrec, getk(rkey, r)) === r && haveval.has(getk(rkey, r))) need.add(r);
    }
    return [need, cnt];
  }

  actionOptions(pages: Pages, counts: Counts, phase: Phase, free: number): Opt[] {
    const chip = this.chip;
    const S = chip.S;
    const P = chip.P;
    const [need, cnt] = this.needed(pages, phase);
    const mn = pyMin(counts);
    const W = chip.W;
    // per page: number of sole-copy needed records
    const cost: number[] = [];
    for (let p = 0; p < P; p++) {
      let c = 0;
      for (const r of pages[p]) if (need.has(r) && cnt.get(r) === 1) c += 1;
      cost.push(c);
    }
    const erases: [number[], Opt][] = [];
    for (let p = 0; p < P; p++) {
      const pg = pages[p];
      if (pg.length === 0 && counts[p] !== mn) continue;
      const nc = counts.slice();
      nc[p] += 1;
      if (pyMax(nc) - pyMin(nc) > W) continue;
      const np_ = pages.slice();
      np_[p] = [];
      if (!chip.valid(np_, phase)) continue;
      const garbage = pg.length;
      // priority: reclaim more garbage, lower erase count
      erases.push([[garbage ? 0 : 1, -garbage, counts[p]], { k: "E", p, np_, nc }]);
    }
    const moves: [number[], Opt][] = [];
    const targets: number[] = [];
    for (let q = 0; q < P; q++) if (pages[q].length < S) targets.push(q);
    for (let p = 0; p < P; p++) {
      const pg = pages[p];
      if (!cost[p]) continue;
      const garbage = pg.length - cost[p];
      // can p be erased by wear afterwards?
      const nc = counts.slice();
      nc[p] += 1;
      const wearBad = pyMax(nc) - pyMin(nc) > W;
      for (let j = 0; j < pg.length; j++) {
        const r = pg[j];
        if (need.has(r) && cnt.get(r) === 1) {
          for (const q of targets) {
            if (q === p) continue;
            const prio = [wearBad ? 2 : 0, cost[p], -garbage - (S - pg.length) * 0, counts[p],
              -pages[q].length, counts[q]];
            moves.push([prio, { k: "M", a: p * S + j, q, r }]);
          }
        }
      }
    }
    const opts = erases.concat(moves);
    opts.sort((x, y) => cmpSeq(x[0], y[0])); // stable
    return opts.map((o) => o[1]);
  }

  jitter(opts0: Opt[]): Opt[] {
    const r = this.rng as Rng;
    const opts = opts0.slice();
    for (let i = 0; i < opts.length - 1; i++) {
      if (r.random() < 0.25) {
        const j = Math.min(opts.length - 1, i + 1 + Math.trunc(r.random() * 3));
        const t = opts[i];
        opts[i] = opts[j];
        opts[j] = t;
      }
    }
    return opts;
  }

  finishTargets(pages: Pages, counts: Counts): number[] {
    const S = this.chip.S;
    const t: number[] = [];
    for (let q = 0; q < this.chip.P; q++) if (pages[q].length < S) t.push(q);
    t.sort((a, b) => cmpSeq([-pages[a].length, counts[a]], [-pages[b].length, counts[b]]));
    return t;
  }

  setupBudget(N: number): void {
    this.limit = Math.min(256, (N - 4) * (3 * this.M + 2));
    const b = new Array(this.n + 1).fill(0);
    for (let i = this.n - 1; i >= 0; i--) {
      const op = this.info[i].op;
      b[i] = b[i + 1] + (op === 4 || op === 5 ? 1 : 2);
    }
    this.base = b;
  }

  // ---- search ---------------------------------------------------------
  solve(c: number, used: number, pages: Pages, counts: Counts): boolean {
    if (c === this.n) return true;
    this.nodes += 1;
    if (this.nodes > this.nodeLimit) throw new Abort();
    if (!(this.nodes % 1024) && clock() > this.deadline) throw new Abort();
    const chip = this.chip;
    const words = this.words;
    if (words + this.base[c] > this.limit) return false;
    const key = JSON.stringify([c, chip.canon(pages, counts, c)]);
    const fl = this.fail.get(key);
    if (fl !== undefined) {
      for (const [fu, fw] of fl) if (used >= fu && words >= fw) return false;
    }
    const d = this.info[c];
    const op = d.op;
    const num = d.num;
    const S = chip.S;
    const phase = this.pre[c];
    const post = this.post[c];
    let free = 0;
    for (const pg of pages) free += S - pg.length;

    let finishes: Fin[] = [];
    if (op === 1 || (op === 2 && d.exists)) {
      for (const q of this.finishTargets(pages, counts)) {
        const np_ = chip.write(pages, q, num);
        if (chip.valid(np_, post)) finishes.push([np_, q * S + pages[q].length]);
      }
    } else {
      let res: (number | null)[];
      if (op === 2) {
        res = [NONE];
      } else if (op === 3 || op === 6) {
        const w = d.want;
        res = [w === null ? NONE : chip.find(pages, w)];
      } else {
        res = [];
      }
      if (chip.valid(pages, post)) finishes.push([pages, res]);
    }
    const freeAfter = free - (op === 1 || (op === 2 && d.exists) ? 1 : 0);
    let lazy = freeAfter >= S + 1;
    let actsOpts: Opt[] | null = null;
    if (used < this.M) actsOpts = this.actionOptions(pages, counts, phase, free);
    if (this.rng !== null) {
      if (actsOpts && actsOpts.length) actsOpts = this.jitter(actsOpts);
      if (finishes.length > 1 && this.rng.random() < 0.3) this.rng.shuffle(finishes);
      if (this.rng.random() < 0.15) lazy = !lazy;
    }
    type O = ["F", Fin] | ["A", Opt];
    let order: O[];
    const fs: O[] = finishes.map((x) => ["F", x] as O);
    const as_: O[] = actsOpts && actsOpts.length ? actsOpts.map((a) => ["A", a] as O) : [];
    if (lazy) order = fs.concat(as_);
    else order = as_.concat(fs);

    for (const [kind, o] of order) {
      if (kind === "F") {
        const np_ = (o as Fin)[0];
        let res = (o as Fin)[1];
        if (!Array.isArray(res)) res = [res];
        const words_: (number | null)[] = [this.acts.length];
        for (const a of this.acts) words_.push(...a);
        words_.push(...res);
        this.out[c] = words_;
        const saved = this.acts;
        this.acts = [];
        this.words = words + 1 + res.length;
        if (this.solve(c + 1, 0, np_, counts)) return true;
        this.words = words;
        this.acts = saved;
      } else {
        const a = o as Opt;
        if (a.k === "E") {
          this.acts.push([2, a.p]);
          this.words = words + 2;
          if (this.solve(c, used + 1, a.np_, a.nc)) return true;
          this.words = words;
          this.acts.pop();
        } else {
          const np_ = chip.write(pages, a.q, a.r);
          const b = a.q * S + pages[a.q].length;
          if (chip.valid(np_, phase)) {
            this.acts.push([1, a.a, b]);
            this.words = words + 3;
            if (this.solve(c, used + 1, np_, counts)) return true;
            this.words = words;
            this.acts.pop();
          }
        }
      }
    }
    const nl: [number, number][] = (fl || []).filter(([fu, fw]) => !(fu >= used && fw >= words));
    nl.push([used, words]);
    this.fail.set(key, nl);
    return false;
  }
}

// ---- random.Random (CPython's _randommodule.c and random.py) --------------

export class Rng {
  mt: Uint32Array = new Uint32Array(624);
  mti = 625;

  initGenrand(s: number): void {
    const mt = this.mt;
    mt[0] = s >>> 0;
    for (let i = 1; i < 624; i++) {
      const x = mt[i - 1];
      mt[i] = (Math.imul(1812433253, (x ^ (x >>> 30)) >>> 0) + i) >>> 0;
    }
    this.mti = 624;
  }

  // random.Random(seed) for 0 <= seed < 2^32: init_by_array([seed]).
  constructor(seed: number) {
    if (!(seed >= 0 && seed < 2 ** 32)) throw new Error("seed out of range");
    this.initGenrand(19650218);
    const mt = this.mt;
    let i = 1;
    let j = 0;
    const klen = 1;
    for (let k = 624; k > 0; k--) {
      const x = mt[i - 1];
      mt[i] = ((mt[i] ^ Math.imul((x ^ (x >>> 30)) >>> 0, 1664525)) >>> 0) + seed + j;
      i += 1;
      j += 1;
      if (i >= 624) {
        mt[0] = mt[623];
        i = 1;
      }
      if (j >= klen) j = 0;
    }
    for (let k = 623; k > 0; k--) {
      const x = mt[i - 1];
      mt[i] = (((mt[i] ^ Math.imul((x ^ (x >>> 30)) >>> 0, 1566083941)) >>> 0) - i) >>> 0;
      i += 1;
      if (i >= 624) {
        mt[0] = mt[623];
        i = 1;
      }
    }
    mt[0] = 0x80000000;
  }

  genrandU32(): number {
    const mt = this.mt;
    if (this.mti >= 624) {
      let kk = 0;
      for (; kk < 227; kk++) {
        const y = (mt[kk] & 0x80000000) | (mt[kk + 1] & 0x7fffffff);
        mt[kk] = mt[kk + 397] ^ (y >>> 1) ^ (y & 1 ? 0x9908b0df : 0);
      }
      for (; kk < 623; kk++) {
        const y = (mt[kk] & 0x80000000) | (mt[kk + 1] & 0x7fffffff);
        mt[kk] = mt[kk - 227] ^ (y >>> 1) ^ (y & 1 ? 0x9908b0df : 0);
      }
      const y = (mt[623] & 0x80000000) | (mt[0] & 0x7fffffff);
      mt[623] = mt[396] ^ (y >>> 1) ^ (y & 1 ? 0x9908b0df : 0);
      this.mti = 0;
    }
    let y = mt[this.mti++];
    y ^= y >>> 11;
    y ^= (y << 7) & 0x9d2c5680;
    y ^= (y << 15) & 0xefc60000;
    y ^= y >>> 18;
    return y >>> 0;
  }

  // random(): (a * 67108864.0 + b) * (1.0 / 9007199254740992.0)
  random(): number {
    const a = this.genrandU32() >>> 5;
    const b = this.genrandU32() >>> 6;
    return (a * 67108864.0 + b) * (1.0 / 9007199254740992.0);
  }

  // getrandbits(k), 0 < k <= 32
  getrandbits(k: number): number {
    return this.genrandU32() >>> (32 - k);
  }

  // _randbelow_with_getrandbits(n), n > 0
  randbelow(n: number): number {
    const k = 32 - Math.clz32(n);
    let x = this.getrandbits(k);
    while (x >= n) x = this.getrandbits(k);
    return x;
  }

  // shuffle(x): for i in reversed(range(1, len(x))): j = _randbelow(i + 1); swap
  shuffle<T>(x: T[]): void {
    for (let i = x.length - 1; i > 0; i--) {
      const j = this.randbelow(i + 1);
      const t = x[i];
      x[i] = x[j];
      x[j] = t;
    }
  }
}
