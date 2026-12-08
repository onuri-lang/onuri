// Deliberately inefficient variant (ADR-0054): one turn at a time (a turn's units at once); idle stretches are skipped, whole passes never.
//
// The link: runs the classes tick by tick as the text states, but applies every whole pass
// through the serving line in which no flow finishes at once.

import { ClassLine, CLASSES } from "./classes.ts";
import { FINISHED } from "./flows.ts";

export class Link {
  now = 0;
  held = false;
  readonly classes: ClassLine[] = [];

  constructor() {
    for (let c = 0; c < CLASSES; c++) this.classes.push(new ClassLine());
  }

  serving(): ClassLine | null {
    for (const c of this.classes) if (c.busy()) return c;
    return null;
  }

  /** Runs every tick below `until` (Infinity: until nothing is left to send). */
  runTo(until: number): void {
    while (this.now < until && !this.held) {
      const c = this.serving();
      if (c === null) break;
      // Deliberately inefficient variant (ADR-0054): no whole passes, one turn per loop.
      if (c.holder === null) c.takeTurn();
      this.send(c, Math.min(c.budget, c.holder!.left, until - this.now));
    }
    if (this.now < until && until !== Infinity) this.now = until;
  }

  /** The holder of `c` sends `n` units in ticks now .. now + n - 1. */
  private send(c: ClassLine, n: number): void {
    const f = c.holder!;
    f.left -= n;
    f.sent += n;
    c.budget -= n;
    this.now += n;
    if (f.left === 0) {
      f.state = FINISHED;
      f.finish = this.now;
      c.holder = null;
    } else if (c.budget === 0) {
      c.endTurn();
    }
  }

  /** At a turn boundary: every flow of the line takes a whole turn `k` times over, if none
   * finishes and the last ends by `until`; the line's order is the same afterwards. */
  private wholePasses(c: ClassLine, until: number): void {
    let total = 0;
    let k = Infinity;
    for (const f of c.line) {
      total += f.weight;
      k = Math.min(k, Math.floor((f.left - 1) / f.weight));
    }
    k = Math.min(k, Math.floor((until - this.now) / total));
    if (k <= 0) return;
    for (const f of c.line) {
      f.left -= k * f.weight;
      f.sent += k * f.weight;
    }
    this.now += k * total;
  }
}
