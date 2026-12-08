// nandkv, the Opus re-gate program (round 3) ported to TypeScript from main.py: a depth-first
// search with restarts, a growing node limit and random jitter after the first attempt.
//
// Python's time.process_time() (CPU seconds) is performance.now() (wall seconds) here, with the
// same 80 s / 79 s limits. sys.setrecursionlimit(14000) has no counterpart: the search depth is
// bounded by the word budget (at most 256 words).
import * as reader from "./reader.ts";
import * as model from "./model.ts";
import { Chip } from "./chip.ts";
import type { Counts, Pages } from "./chip.ts";
import { Abort, clock, Planner, Rng } from "./planner.ts";
import * as writer from "./writer.ts";

function main(): void {
  const words = reader.readInput();
  const [P, S, W, M, cmds] = reader.parse(words);
  const md = model.buildPhases(cmds);
  const ch = new Chip(P, S, W, md.rkey, md.rkind);
  ch.setLife(md.liveUntil);
  const pl = new Planner(ch, M, cmds, md.pre, md.post, md.info);
  pl.setupBudget(words.length);
  const pages: Pages = [];
  const counts: Counts = [];
  for (let i = 0; i < P; i++) {
    pages.push([]);
    counts.push(0);
  }
  let ok = false;
  let limit = 20000;
  let attempt = 0;
  const start = clock();
  pl.deadline = start + 80;
  while (true) {
    pl.nodes = 0;
    pl.nodeLimit = limit;
    pl.acts = [];
    pl.words = 0;
    try {
      ok = pl.solve(0, 0, pages, counts);
      break;
    } catch (e) {
      if (!(e instanceof Abort)) throw e;
    }
    if (clock() - start > 79) break;
    attempt += 1;
    pl.rng = new Rng(attempt);
    limit = Math.trunc(limit * 1.3);
  }
  let out: ((number | null)[] | null)[] = pl.out;
  if (!ok) out = out.map((w) => (w !== null ? w : [0]));
  for (const w of out) if (w === null) throw new Error("TypeError: 'NoneType' object is not iterable");
  writer.emit(out as (number | null)[][]);
}

main();
