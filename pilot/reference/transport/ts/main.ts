// transport: runs the event script, then closes what is open and reports the totals.

import { EventError, Stop } from "./errors.ts";
import { Transport } from "./events.ts";
import { Reader } from "./reader.ts";

function main(): void {
  const net = new Transport();
  const reader = new Reader();
  while (!reader.done()) {
    let op: number;
    let args: number[];
    try {
      [op, args] = reader.event();
    } catch (e) {
      if (!(e instanceof Stop)) throw e;
      host.output(e.code);
      break;
    }
    let results: number[];
    try {
      results = net.run(op, args);
    } catch (e) {
      if (!(e instanceof EventError)) throw e;
      host.output(e.code);
      continue;
    }
    host.output(0);
    for (const v of results) host.output(v);
  }
  net.closeAll();
  for (const v of net.totals.words()) host.output(v);
}

main();
