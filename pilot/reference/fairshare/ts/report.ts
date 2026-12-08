// The final report: each flow's finish tick, in opening order.

import { wide } from "./commands.ts";
import { FINISHED, FlowTable } from "./flows.ts";

const NEVER = [4294967295, 4294967295];

export function report(flows: FlowTable): number[] {
  const out: number[] = [];
  for (const f of flows.all) out.push(...(f.state === FINISHED ? wide(f.finish) : NEVER));
  return out;
}
