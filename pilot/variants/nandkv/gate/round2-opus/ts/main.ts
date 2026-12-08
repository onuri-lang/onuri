// nandkv, round-2 Opus program: a beam search over the whole command script, retried with
// wider beams and other score weights until a plan replays cleanly. The 40 s deadline uses
// Date.now() (Python: time.time()).

import { readWords, parse } from "./reader.ts";
import { buildTimeline } from "./store.ts";
import { Chip } from "./chip.ts";
import { Planner } from "./planner.ts";
import { render, emit, NONE } from "./writer.ts";

const WEIGHTS: [number, number, number][] = [
  [2.0, 0.0, 1.0],
  [1.0, 0.0, 0.0],
  [1.5, 0.5, 1.0],
  [3.0, 0.0, 2.0],
  [1.5, 0.0, 0.5],
  [1.0, 0.5, 0.0],
  [2.5, 0.0, 0.0],
  [1.2, 0.0, 2.0],
];
const SCHEDULE: [number, number, number, number][] = [];
for (const b of [8, 25, 70, 200, 600]) for (const [wf, wd, wb] of WEIGHTS) SCHEDULE.push([b, wf, wd, wb]);

function main(): void {
  const start = Date.now();
  const words = readWords();
  const [P, S, W, M, cmds] = parse(words);
  const [steps, rec_key, rec_val] = buildTimeline(cmds);
  const chip = new Chip(P, S, W, rec_key, rec_val);
  const deadline = start + 40000;
  let result: number[] | null = null;
  for (const [beam, wf, wd, wb] of SCHEDULE) {
    if (Date.now() > deadline) break;
    const seq = new Planner(chip, steps, M, beam, wf, wd, deadline, wb).run();
    if (seq === null) continue;
    result = render(chip, steps, M, seq);
    if (result !== null) break;
  }
  if (result === null) {
    result = [];
    for (const st of steps) {
      result.push(0);
      if (st.has_result) result.push(NONE);
    }
  }
  emit(result);
}

main();
