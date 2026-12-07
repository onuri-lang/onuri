// The scheduler: commands, steps, the log and the dispatch.

import * as E from "./errors.ts";
import { Failed } from "./errors.ts";
import { Sync } from "./sync.ts";
import { FREE, READY, RUNNING, SLEEPING, Task, Tasks, WAIT_MUTEX, WAIT_SEM } from "./tasks.ts";

const SLICE = 4;

function taskNum(t: number): number {
  if (t < 1 || t > 8) throw new Failed(E.BAD_TASK);
  return t;
}

function oneToFour(x: number): number {
  if (x < 1 || x > 4) throw new Failed(E.BAD_ARG);
  return x;
}

function priority(p: number): number {
  if (p > 7) throw new Failed(E.BAD_ARG);
  return p;
}

function ticks(k: number): number {
  if (k < 1 || k > 50) throw new Failed(E.BAD_ARG);
  return k;
}

export class Scheduler {
  tasks = new Tasks();
  sync = new Sync(this.tasks);
  cur = 0;
  used = 0;
  clock = 0;
  switches = 0;
  changes = 0;
  deadlocks = 0;
  log: number[] = [];

  eff(n: number): number {
    return this.sync.effective(n);
  }

  running(): number {
    if (this.cur === 0) throw new Failed(E.IDLE);
    return this.cur;
  }

  wake(n: number): void {
    this.log.push(200 + n);
    this.tasks.toBack(n);
  }

  wait(n: number, state: number, what: number, x: number): void {
    this.tasks.startWait(n, state, what);
    this.log.push(300 + 10 * n + x);
    this.cur = 0;
  }

  release(m: number): void {
    const w = this.sync.firstWaiter(WAIT_MUTEX, m);
    this.sync.owner[m] = w ?? 0;
    if (w !== null) this.wake(w);
  }

  start(n: number): void {
    this.tasks.t[n].state = RUNNING;
    this.cur = n;
    this.used = 0;
    this.switches++;
    this.log.push(100 + n);
  }

  readyFirst(): number | null {
    // Deliberately inefficient variant (ADR-0054): as worse1, and each rank is recomputed inside a pairwise rescan, O(n^3)
    const ready = this.tasks.all().filter((t) => t.state === READY);
    const before = (a: Task, b: Task): boolean => {
      const ea = this.eff(a.num);
      const eb = this.eff(b.num);
      return ea > eb || (ea === eb && a.place < b.place);
    };
    const rank = (a: Task): number => ready.filter((b) => b !== a && before(b, a)).length;
    for (const a of ready) {
      if (ready.filter((b) => rank(b) < rank(a)).length === 0) return a.num;
    }
    return null;
  }

  endStep(busy: boolean, tick: boolean): void {
    for (const t of this.tasks.all()) {
      if (t.state === FREE) continue;
      const e = this.eff(t.num);
      if (e !== t.shown) {
        t.shown = e;
        this.changes++;
        this.log.push(400 + 10 * t.num + e);
      }
    }
    const h = this.readyFirst();
    const r = this.cur;
    if (h === null) {
      if (busy && r === 0) this.log.push(500);
    } else if (r === 0) {
      this.start(h);
    } else if (this.eff(h) > this.eff(r)) {
      this.tasks.toFront(r);
      this.start(h);
    } else if (tick && this.used >= SLICE && this.eff(h) === this.eff(r)) {
      this.tasks.toBack(r);
      this.start(h);
    }
  }

  /** Runs one command; returns its results (after the log) or throws Failed. */
  run(op: number, a: number[]): number[] {
    this.log = [];
    const busy = this.cur !== 0;
    switch (op) {
      case 1: this.spawn(a[0], a[1]); break;
      case 2: this.yieldCpu(); break;
      case 3: this.sleep(a[0]); break;
      case 4: this.tick(a[0]); return [];
      case 5: this.lock(a[0]); break;
      case 6: this.unlock(a[0]); break;
      case 7: this.sem(a[0], a[1]); break;
      case 8: this.down(a[0]); break;
      case 9: this.up(a[0]); break;
      case 10: this.exit(); break;
      case 11: this.prio(a[0], a[1]); break;
      case 12: return this.stat(a[0]);
      default: throw new Error(`reader gave opcode ${op}`);
    }
    this.endStep(busy, false);
    return [];
  }

  spawn(t: number, p: number): void {
    t = taskNum(t);
    p = priority(p);
    if (this.tasks.live(t)) throw new Failed(E.LIVE);
    const task = this.tasks.t[t];
    task.base = task.shown = p;
    this.tasks.toBack(t);
  }

  yieldCpu(): void {
    const r = this.running();
    this.cur = 0;
    this.tasks.toBack(r);
  }

  sleep(k: number): void {
    const r = this.running();
    k = ticks(k);
    this.tasks.t[r].state = SLEEPING;
    this.tasks.t[r].wakeAt = this.clock + k;
    this.cur = 0;
  }

  tick(k: number): void {
    k = ticks(k);
    for (let i = 0; i < k; i++) {
      const busy = this.cur !== 0;
      this.clock++;
      if (busy) this.used++;
      for (const t of this.tasks.all()) {
        if (t.state === SLEEPING && t.wakeAt === this.clock) this.wake(t.num);
      }
      this.endStep(busy, true);
    }
  }

  lock(m: number): void {
    const r = this.running();
    m = oneToFour(m);
    const owner = this.sync.owner[m];
    if (owner === r) throw new Failed(E.RELOCK);
    if (owner === 0) {
      this.sync.owner[m] = r;
      return;
    }
    const cycle = this.sync.cycle(r, m);
    if (cycle !== null) {
      this.deadlocks++;
      throw new Failed(E.DEADLOCK, [cycle.length, ...cycle]);
    }
    this.wait(r, WAIT_MUTEX, m, m);
  }

  unlock(m: number): void {
    const r = this.running();
    m = oneToFour(m);
    if (this.sync.owner[m] !== r) throw new Failed(E.NOT_OWNER);
    this.release(m);
  }

  sem(s: number, n: number): void {
    if (s < 1 || s > 4 || n > 15) throw new Failed(E.BAD_ARG);
    if (this.sync.count.has(s)) throw new Failed(E.SEM_EXISTS);
    this.sync.count.set(s, n);
  }

  down(s: number): void {
    const r = this.running();
    s = oneToFour(s);
    const n = this.sync.count.get(s);
    if (n === undefined) throw new Failed(E.NO_SEM);
    if (n > 0) this.sync.count.set(s, n - 1);
    else this.wait(r, WAIT_SEM, s, 4 + s);
  }

  up(s: number): void {
    s = oneToFour(s);
    const n = this.sync.count.get(s);
    if (n === undefined) throw new Failed(E.NO_SEM);
    const w = this.sync.firstWaiter(WAIT_SEM, s);
    if (w !== null) this.wake(w);
    else if (n === 15) throw new Failed(E.OVERFLOW);
    else this.sync.count.set(s, n + 1);
  }

  exit(): void {
    const r = this.running();
    this.tasks.free(r);
    this.cur = 0;
    for (let m = 1; m <= 4; m++) if (this.sync.owner[m] === r) this.release(m);
  }

  prio(t: number, p: number): void {
    t = taskNum(t);
    p = priority(p);
    if (!this.tasks.live(t)) throw new Failed(E.NOT_LIVE);
    this.tasks.t[t].base = p;
  }

  stat(t: number): number[] {
    t = taskNum(t);
    const task = this.tasks.t[t];
    if (task.state === FREE) return [0, 0, 0, 0];
    return [task.state, task.base, this.eff(t), this.sync.held(t)];
  }

  totals(): number[] {
    return [this.switches, this.changes, this.deadlocks, this.clock, ...this.sync.owner.slice(1)];
  }
}
