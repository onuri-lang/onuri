// The six commands, each checked in the text's order of errors.

import * as E from "./errors.ts";
import { CANCELLED, Flow, FlowTable, WAITING } from "./flows.ts";
import { Link } from "./link.ts";
import { CANCEL, HOLD, OPEN, QUERY, RELEASE, WEIGHT } from "./reader.ts";
import type { Command } from "./reader.ts";
import { CLASSES } from "./classes.ts";

const TWO32 = 2 ** 32;
const MAX_WEIGHT = 65535;

/** A value as two words (hi, lo). */
export function wide(v: number): number[] {
  return [Math.floor(v / TWO32), v % TWO32];
}

export class Commands {
  readonly link = new Link();
  readonly flows = new FlowTable();
  private last = 0;

  /** Runs `cmd`: its results after status 0; throws Failed otherwise. */
  run(cmd: Command): number[] {
    if (cmd.tick < this.last) throw new E.Failed(E.EARLY_TICK);
    this.last = cmd.tick;
    this.link.runTo(cmd.tick);
    switch (cmd.op) {
      case OPEN:
        return this.open(cmd.args);
      case CANCEL:
        return this.cancel(this.find(cmd.args[0]));
      case WEIGHT:
        return this.weight(this.find(cmd.args[0]), cmd.args[1]);
      case HOLD:
      case RELEASE:
        if (this.link.held === (cmd.op === HOLD)) throw new E.Failed(E.HOLD_STATE);
        this.link.held = cmd.op === HOLD;
        return [];
      case QUERY:
        return this.query(this.find(cmd.args[0]));
    }
    throw new Error(`opcode ${cmd.op}`);
  }

  private find(id: number): Flow {
    const f = this.flows.get(id);
    if (f === undefined) throw new E.Failed(E.UNKNOWN);
    return f;
  }

  private open([id, cls, weight, hi, lo]: number[]): number[] {
    if (id === 0 || this.flows.get(id) !== undefined) throw new E.Failed(E.BAD_ID);
    if (cls >= CLASSES) throw new E.Failed(E.BAD_CLASS);
    if (weight === 0 || weight > MAX_WEIGHT) throw new E.Failed(E.BAD_WEIGHT);
    if ((hi === 0 && lo === 0) || hi > 255) throw new E.Failed(E.BAD_SIZE);
    if (this.flows.full()) throw new E.Failed(E.TOO_MANY);
    const f = new Flow(id, cls, weight, hi * TWO32 + lo);
    this.flows.add(f);
    this.link.classes[cls].line.push(f);
    return [];
  }

  private cancel(f: Flow): number[] {
    if (f.state !== WAITING) throw new E.Failed(E.NOT_ACTIVE);
    this.link.classes[f.cls].remove(f);
    f.state = CANCELLED;
    return wide(f.sent);
  }

  private weight(f: Flow, weight: number): number[] {
    if (f.state !== WAITING) throw new E.Failed(E.NOT_ACTIVE);
    if (weight === 0 || weight > MAX_WEIGHT) throw new E.Failed(E.BAD_WEIGHT);
    f.weight = weight;
    return [];
  }

  private query(f: Flow): number[] {
    return [f.state, ...wide(f.sent), ...wide(f.finish)];
  }
}
