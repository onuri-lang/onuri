// sched: reads commands, runs them on the simulated scheduler, then reports.

import { Failed, Stop } from "./errors.ts";
import { Reader } from "./reader.ts";
import { Scheduler } from "./scheduler.ts";

function main(): void {
  const s = new Scheduler();
  const reader = new Reader();
  while (!reader.done()) {
    let op: number;
    let args: number[];
    try {
      [op, args] = reader.command();
    } catch (e) {
      if (!(e instanceof Stop)) throw e;
      host.output(e.code);
      break;
    }
    let results: number[];
    try {
      results = s.run(op, args);
    } catch (e) {
      if (!(e instanceof Failed)) throw e;
      host.output(e.code);
      for (const v of e.words) host.output(v);
      continue;
    }
    host.output(0);
    host.output(s.log.length);
    for (const v of [...s.log, ...results]) host.output(v);
  }
  for (const v of s.totals()) host.output(v);
}

main();
