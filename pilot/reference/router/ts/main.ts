// router: reads commands, runs them, then reports the counters of every interface.
//
// The package:
//   codes.ts       status codes, limits, prefix arithmetic
//   reader.ts      splits the input words into commands
//   router.ts      the router's state and one handler per command
//   interfaces.ts  interfaces, their counters, which addresses are the router's own
//   routes.ts      the routing table and longest-prefix match
//   neighbours.ts  the neighbour cache and its clock
//   forwarding.ts  the path of a packet through the router
//   acl.ts         the access list

import { Stop } from "./codes.ts";
import { Reader } from "./reader.ts";
import { Router } from "./router.ts";

function main(): void {
  const router = new Router();
  const reader = new Reader();
  while (!reader.done()) {
    let op: number;
    let args: number[];
    try {
      [op, args] = reader.command();
    } catch (e) {
      if (!(e instanceof Stop)) throw e;
      // A cut-off command or an unknown opcode ends the run; the report still follows.
      host.output(e.code);
      break;
    }
    for (const w of router.run(op, args)) host.output(w);
  }
  for (const w of router.report()) host.output(w);
}

main();
