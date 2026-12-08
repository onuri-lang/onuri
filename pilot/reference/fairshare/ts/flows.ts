// Flows and the table of every flow opened, in opening order.

export const WAITING = 0;
export const FINISHED = 1;
export const CANCELLED = 2;

export const MAX_FLOWS = 32;

export class Flow {
  id: number;
  cls: number;
  weight: number;
  left: number;
  sent = 0;
  state = WAITING;
  finish = 0;

  constructor(id: number, cls: number, weight: number, size: number) {
    this.id = id;
    this.cls = cls;
    this.weight = weight;
    this.left = size;
  }
}

export class FlowTable {
  readonly all: Flow[] = [];
  private byId = new Map<number, Flow>();

  get(id: number): Flow | undefined {
    return this.byId.get(id);
  }

  full(): boolean {
    return this.all.length >= MAX_FLOWS;
  }

  add(f: Flow): void {
    this.all.push(f);
    this.byId.set(f.id, f);
  }
}
