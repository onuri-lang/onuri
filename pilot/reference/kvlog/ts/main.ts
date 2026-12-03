// kvlog: a log-structured key-value store on a simulated flash device, driven by a command script.

import { Commands } from "./commands.ts";
import { Stop } from "./errors.ts";
import { Reader } from "./reader.ts";

function main(): void {
  const cmds = new Commands();
  const reader = new Reader();
  while (!reader.done()) {
    let words: number[];
    try {
      words = cmds.run(reader.command());
    } catch (e) {
      if (!(e instanceof Stop)) throw e;
      host.output(e.code);
      break;
    }
    for (const v of words) host.output(v);
  }
}

main();
