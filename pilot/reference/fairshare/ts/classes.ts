// A class: its line of waiting flows and the flow holding its turn, with its budget.

import { Flow } from "./flows.ts";

export const CLASSES = 4;

export class ClassLine {
  line: Flow[] = [];
  holder: Flow | null = null;
  budget = 0;

  busy(): boolean {
    return this.holder !== null || this.line.length > 0;
  }

  /** The flow at the front of the line takes the turn, with its weight as budget. */
  takeTurn(): Flow {
    const f = this.line.shift()!;
    this.holder = f;
    this.budget = f.weight;
    return f;
  }

  /** The holder's turn ends: it joins the back of the line. */
  endTurn(): void {
    this.line.push(this.holder!);
    this.holder = null;
  }

  remove(f: Flow): void {
    if (this.holder === f) this.holder = null;
    else this.line.splice(this.line.indexOf(f), 1);
  }
}
