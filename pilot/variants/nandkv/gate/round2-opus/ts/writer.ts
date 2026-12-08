// Turning a plan into output words, checking every rule on the way.

import { Chip, find_slot, maxOf, minOf } from "./chip.ts";
import type { Node } from "./planner.ts";
import type { Step } from "./store.ts";

export const NONE = 4294967295;

// Python's divmod for non-negative ints (ZeroDivisionError on 0).
function divmod(a: number, b: number): [number, number] {
  if (b === 0) throw new Error("ZeroDivisionError: integer division or modulo by zero");
  return [Math.floor(a / b), a % b];
}

function at<T>(xs: T[], i: number): T {
  if (i < 0 || i >= xs.length) throw new Error("IndexError: list index out of range");
  return xs[i];
}

// Replay the plan from an empty chip; return the output words or null if any rule breaks.
export function render(chip: Chip, steps: Step[], M: number, seq: Node[]): number[] | null {
  const P = chip.P, S = chip.S, W = chip.W;
  const pages: number[][] = [];
  const cnt: number[] = [];
  for (let i = 0; i < P; i++) {
    pages.push([]);
    cnt.push(0);
  }
  const out: number[] = [];
  const n = Math.min(steps.length, seq.length);
  for (let i = 0; i < n; i++) {
    const st = steps[i];
    const node = seq[i];
    const acts = node.acts;
    if (acts.length > M) return null;
    out.push(acts.length);
    for (const a of acts) {
      if (a[0] === 1) {
        const [, src, dst] = a;
        const [sp, sj] = divmod(src, S);
        const [dp, dj] = divmod(dst, S);
        if (sj >= at(pages, sp).length || dj !== at(pages, dp).length || dj >= S) return null;
        pages[dp].push(pages[sp][sj]);
        out.push(1, src, dst);
      } else {
        const v = a[1];
        pages[v] = [];
        cnt[v] += 1;
        if (maxOf(cnt) - minOf(cnt) > W) return null;
        out.push(2, v);
      }
      if (!chip.valid(pages, st.need_pre, st.del_pre)) return null;
    }
    if (st.writes) {
      const t = node.target;
      if (t === null || pages[t].length >= S) return null;
      const addr = t * S + pages[t].length;
      pages[t].push(st.num);
      out.push(addr);
    } else if (st.op === 2) {
      out.push(NONE);
    } else if (st.op === 3 || st.op === 6) {
      if (st.query === null) {
        out.push(NONE);
      } else {
        const addr = find_slot(pages, S, st.query);
        if (addr === null) return null;
        out.push(addr);
      }
    }
    if (!chip.valid(pages, st.need_post, st.del_post)) return null;
  }
  if (out.length > 256) return null;
  return out;
}

export function emit(words: number[]): void {
  for (const w of words) host.output(w);
}
