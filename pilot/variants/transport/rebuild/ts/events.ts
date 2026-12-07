// The four connections and the events that act on them, with their checks in order.

import { BAD_ARG, BAD_CONN, CLOSING, EventError, FULL, IS_OPEN, NOT_OPEN } from "./errors.ts";
import { ACK, CLOSE, DATA, FIN, OPEN, STAT, TICK, WRITE } from "./reader.ts";
import { Receiver } from "./receiver.ts";
import { BUFFER, Sender } from "./sender.ts";
import { Totals } from "./totals.ts";

class Connection {
  handle: number;
  tx: Sender;
  rx: Receiver;

  constructor(id: number, totals: Totals, isn: number, irs: number, window: number, rto: number) {
    this.handle = host.conn_open(id);
    const link = (word: number) => host.conn_send(this.handle, word);
    this.tx = new Sender(link, totals, isn, window, rto);
    this.rx = new Receiver(link, totals, irs);
  }

  finished(): boolean {
    return this.tx.done && this.rx.peerFin;
  }
}

export class Transport {
  conns: (Connection | null)[] = [null, null, null, null];
  totals = new Totals();

  private close(id: number): void {
    host.conn_close(this.conns[id]!.handle);
    this.conns[id] = null;
  }

  private checkFinished(id: number): void {
    if (this.conns[id]!.finished()) {
      this.totals.finished++;
      this.close(id);
    }
  }

  private conn(id: number): Connection {
    if (id >= 4) throw new EventError(BAD_CONN);
    const c = this.conns[id];
    if (c === null) throw new EventError(NOT_OPEN);
    return c;
  }

  closeAll(): void {
    for (let id = 0; id < 4; id++) if (this.conns[id] !== null) this.close(id);
  }

  /** Runs one event; gives its results after status 0, or throws EventError. */
  run(op: number, args: number[]): number[] {
    if (op === TICK) {
      const k = args[0];
      if (k < 1 || k > 100) throw new EventError(BAD_ARG);
      let n = 0;
      for (let i = 0; i < k; i++) n += this.tick();
      return [n];
    }
    if (op === OPEN) {
      const [id, isn, irs, window, rto] = args;
      if (id >= 4) throw new EventError(BAD_CONN);
      if (this.conns[id] !== null) throw new EventError(IS_OPEN);
      if (isn > 255 || irs > 255 || window < 1 || window > 8 || rto < 1 || rto > 8) {
        throw new EventError(BAD_ARG);
      }
      this.conns[id] = new Connection(id, this.totals, isn, irs, window, rto);
      return [];
    }
    const id = args[0];
    const c = this.conn(id);
    c.rx.rebuild();
    switch (op) {
      case WRITE: {
        const data = args.slice(2);
        if (c.tx.closing) throw new EventError(CLOSING);
        if (data.length < 1 || data.length > BUFFER || data.some((b) => b > 255)) {
          throw new EventError(BAD_ARG);
        }
        if (c.tx.buf.length + data.length > BUFFER) throw new EventError(FULL);
        c.tx.write(data);
        return [];
      }
      case ACK:
        if (args[1] > 255) throw new EventError(BAD_ARG);
        c.tx.ack(args[1]);
        if (c.tx.done) this.checkFinished(id);
        return [];
      case DATA: {
        if (args[1] > 255 || args[2] > 255) throw new EventError(BAD_ARG);
        const got = c.rx.data(args[1], args[2]);
        return [got.length, ...got];
      }
      case FIN: {
        if (args[1] > 255) throw new EventError(BAD_ARG);
        const status = c.rx.fin(args[1]);
        this.checkFinished(id);
        if (status !== 0) throw new EventError(status);
        return [];
      }
      case CLOSE:
        if (c.tx.closing) throw new EventError(CLOSING);
        c.tx.close();
        return [];
      default: {
        const t = c.tx;
        return [t.una, t.nxt, t.buf.length, t.rto, t.left, c.rx.rcv];
      }
    }
  }

  private tick(): number {
    let n = 0;
    for (let id = 0; id < 4; id++) {
      const c = this.conns[id];
      if (c === null) continue;
      const what = c.tx.tick();
      if (what === "none") continue;
      n++;
      if (what === "abort") {
        this.totals.aborted++;
        this.close(id);
      }
    }
    return n;
  }
}
