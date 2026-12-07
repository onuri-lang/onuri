// The tasks, their states and priorities, and the ready line.

export const FREE = 0;
export const READY = 1;
export const RUNNING = 2;
export const SLEEPING = 3;
export const WAIT_MUTEX = 4;
export const WAIT_SEM = 5;

export class Task {
  num: number;
  state = FREE;
  base = 0;
  shown = 0; // the effective priority last logged
  place = 0; // place in the ready line
  wakeAt = 0;
  waitsFor = 0; // the mutex or semaphore it waits for
  since = 0; // when it started waiting
  constructor(num: number) {
    this.num = num;
  }
}

export class Tasks {
  t = new Map<number, Task>();
  front = 0;
  back = 0;
  waits = 0;

  constructor() {
    for (let n = 0; n <= 8; n++) this.t.set(n, new Task(n));
  }

  all(): Task[] {
    return [...this.t.values()].slice(1);
  }

  live(n: number): boolean {
    return this.t.get(n)!.state !== FREE;
  }

  // Deliberately inefficient variant (ADR-0054): the task table (a Map) is rebuilt from the old one for every command
  rebuild(): void {
    const fresh = new Map<number, Task>();
    for (const [n, task] of this.t) fresh.set(n, task);
    this.t = fresh;
  }

  free(n: number): void {
    this.t.set(n, new Task(n));
  }

  toBack(n: number): void {
    this.t.get(n)!.state = READY;
    this.t.get(n)!.place = ++this.back;
  }

  toFront(n: number): void {
    this.t.get(n)!.state = READY;
    this.t.get(n)!.place = --this.front;
  }

  startWait(n: number, state: number, what: number): void {
    const task = this.t.get(n)!;
    task.state = state;
    task.waitsFor = what;
    task.since = ++this.waits;
  }

  waiting(state: number, what: number): Task[] {
    return this.all().filter((t) => t.state === state && t.waitsFor === what);
  }
}
