// Mutexes (with priority inheritance) and counting semaphores.

import { Tasks, WAIT_MUTEX } from "./tasks.ts";

export class Sync {
  tasks: Tasks;
  owner = [0, 0, 0, 0, 0];
  count = new Map<number, number>(); // semaphore -> count, once created

  constructor(tasks: Tasks) {
    this.tasks = tasks;
  }

  /** The base priority raised to that of every task waiting, through any chain of owners,
   * for a mutex task n holds. */
  effective(n: number): number {
    let e = this.tasks.t.get(n)!.base;
    for (let m = 1; m <= 4; m++) {
      if (this.owner[m] !== n) continue;
      for (const w of this.tasks.waiting(WAIT_MUTEX, m)) e = Math.max(e, this.effective(w.num));
    }
    return e;
  }

  firstWaiter(state: number, what: number): number | null {
    let best: { num: number; e: number; since: number } | null = null;
    for (const w of this.tasks.waiting(state, what)) {
      const e = this.effective(w.num);
      if (best === null || e > best.e || (e === best.e && w.since < best.since)) {
        best = { num: w.num, e, since: w.since };
      }
    }
    return best === null ? null : best.num;
  }

  /** The tasks of the cycle LOCK m by r would close, or null. */
  cycle(r: number, m: number): number[] | null {
    const chain = [r];
    let x = this.owner[m];
    for (;;) {
      if (x === r) return chain;
      chain.push(x);
      const t = this.tasks.t.get(x)!;
      if (t.state !== WAIT_MUTEX) return null;
      x = this.owner[t.waitsFor];
    }
  }

  held(n: number): number {
    let bits = 0;
    for (let m = 1; m <= 4; m++) if (this.owner[m] === n) bits |= 1 << (m - 1);
    return bits;
  }
}
