// fairshare: reads commands, runs them on the shared link, then reports.

import { Commands } from "./commands.ts";
import { Failed, STOP } from "./errors.ts";
import { Reader } from "./reader.ts";
import { report } from "./report.ts";

function main(): void {
  const cmds = new Commands();
  const reader = new Reader();
  while (!reader.done()) {
    const cmd = reader.next();
    if (cmd === null) {
      host.output(STOP);
      break;
    }
    let results: number[];
    try {
      results = cmds.run(cmd);
    } catch (e) {
      if (!(e instanceof Failed)) throw e;
      host.output(e.code);
      continue;
    }
    host.output(0);
    for (const v of results) host.output(v);
  }
  cmds.link.runTo(Infinity);
  for (const v of report(cmds.flows)) host.output(v);
}

main();
