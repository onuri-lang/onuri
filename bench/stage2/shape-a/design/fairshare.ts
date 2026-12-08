// Shape-A design prototype for `fairshare`: the same three forms as fairshare.py, in
// TypeScript (Node.js strips the types). Times stay below 2^53, so plain numbers are exact.
// Usage: node fairshare.ts ref|drain|half|naive < words
import { readFileSync } from "node:fs";

const INF = 2 ** 52;
type Flow = { a: number; w: number; s: number };

function solveRef(fl: Flow[], drain = false): number[] {
  const n = fl.length;
  const rem = fl.map((f) => f.s);
  const w = fl.map((f) => f.w);
  const done = new Array<number>(n).fill(0);
  let q: number[] = [];
  let cur = -1, bud = 0, now = 0;
  const advance = (t: number) => {
    while (now < t) {
      if (cur >= 0) {
        const s = Math.min(bud, rem[cur], t - now);
        rem[cur] -= s; bud -= s; now += s;
        if (rem[cur] === 0) { done[cur] = now; cur = -1; }
        else if (bud === 0) { q.push(cur); cur = -1; }
        continue;
      }
      if (q.length === 0) { now = t; return; }
      // drain: turn by turn until the last arrival, whole passes only in the final run-on.
      let tw = 0, k = 0;
      if (!drain || t === INF) {
        k = INF;
        for (const f of q) { tw += w[f]; k = Math.min(k, Math.floor((rem[f] - 1) / w[f])); }
        k = Math.min(k, Math.floor((t - now) / tw));
      }
      if (k > 0) { for (const f of q) rem[f] -= k * w[f]; now += k * tw; }
      const len = q.length;
      for (let j = 0; j < len && now < t && q.length > 0; j++) {
        const f = q.shift()!;
        const s = Math.min(w[f], rem[f], t - now);
        rem[f] -= s; now += s;
        if (rem[f] === 0) done[f] = now;
        else if (s === w[f]) q.push(f);
        else { cur = f; bud = w[f] - s; break; }
      }
    }
  };
  let i = 0;
  while (i < n) {
    const t = fl[i].a;
    advance(t);
    while (i < n && fl[i].a === t) q.push(i++);
  }
  advance(INF);
  return done;
}

function solveHalf(fl: Flow[]): number[] {
  const n = fl.length;
  const rem = fl.map((f) => f.s);
  const done = new Array<number>(n).fill(0);
  const q: number[] = [];
  let cur = -1, bud = 0, now = 0, i = 0;
  for (;;) {
    while (i < n && fl[i].a <= now) q.push(i++);
    const nxt = i < n ? fl[i].a : INF;
    if (cur < 0) {
      if (q.length === 0) { if (i >= n) return done; now = nxt; continue; }
      cur = q.shift()!; bud = fl[cur].w;
    }
    const s = Math.min(bud, rem[cur], nxt - now);
    rem[cur] -= s; bud -= s; now += s;
    if (rem[cur] === 0) { done[cur] = now; cur = -1; }
    else if (bud === 0) { q.push(cur); cur = -1; }
  }
}

function solveNaive(fl: Flow[]): number[] {
  const n = fl.length;
  const rem = fl.map((f) => f.s);
  const done = new Array<number>(n).fill(0);
  const q: number[] = [];
  let cur = -1, bud = 0, t = 0, i = 0, left = n;
  while (left > 0) {
    while (i < n && fl[i].a === t) q.push(i++);
    if (cur < 0 && q.length > 0) { cur = q.shift()!; bud = fl[cur].w; }
    if (cur >= 0) {
      rem[cur]--; bud--;
      if (rem[cur] === 0) { done[cur] = t + 1; cur = -1; left--; }
      else if (bud === 0) { q.push(cur); cur = -1; }
    }
    t++;
  }
  return done;
}

const mode = process.argv[2];
const words = readFileSync(0, "utf-8").trim().split(/\s+/).map(Number);
const n = words[0];
const fl: Flow[] = [];
for (let i = 0; i < n; i++) {
  const [a, w, hi, lo] = words.slice(1 + 4 * i, 5 + 4 * i);
  fl.push({ a, w, s: hi * 2 ** 32 + lo });
}
const f = mode === "ref" ? solveRef : mode === "drain" ? (x: Flow[]) => solveRef(x, true)
  : mode === "half" ? solveHalf : solveNaive;
const out: number[] = [];
for (const d of f(fl)) out.push(Math.floor(d / 2 ** 32), d % 2 ** 32);
console.log(out.join(" "));
