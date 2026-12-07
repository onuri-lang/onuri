// The receiving half of a connection: the receive window, delivery, acks, the peer's FIN.

import { DUPLICATE, EventError, STALE } from "./errors.ts";
import { seq } from "./sender.ts";
import type { Totals } from "./totals.ts";

const WINDOW = 8;
const ACK_WORD = 131072;

export class Receiver {
  rcv: number;
  /** Sequence number -> byte, ahead of `rcv`. */
  held = new Map<number, number>();
  peerFin = false;
  link: (word: number) => void;
  totals: Totals;

  constructor(link: (word: number) => void, totals: Totals, irs: number) {
    this.link = link;
    this.totals = totals;
    this.rcv = irs;
  }

  /** Deliberately inefficient variant (ADR-0054): a fresh Map is built from the old one, every entry re-inserted, for every event that names the connection. */
  rebuild(): void {
    const fresh = new Map<number, number>();
    for (const [k, b] of this.held) fresh.set(k, b);
    this.held = fresh;
  }

  private ack(): void {
    this.totals.acks++;
    this.link(ACK_WORD + this.rcv);
  }

  /** Gives the bytes delivered; throws EventError for 7 and 8 after the ack. */
  data(s: number, b: number): number[] {
    const ahead = seq(s - this.rcv);
    const back = seq(this.rcv - s);
    let status = 0;
    if (ahead < WINDOW && !this.peerFin) {
      if (this.held.has(s)) status = DUPLICATE;
      else this.held.set(s, b);
    } else if (back >= 1 && back <= WINDOW) {
      status = DUPLICATE;
    } else {
      status = STALE;
    }
    const got: number[] = [];
    while (this.held.has(this.rcv)) {
      got.push(this.held.get(this.rcv)!);
      this.held.delete(this.rcv);
      this.rcv = seq(this.rcv + 1);
    }
    this.totals.delivered += got.length;
    this.ack();
    if (status !== 0) throw new EventError(status);
    return got;
  }

  /** Gives the status: 0, 7 or 8. */
  fin(s: number): number {
    let status: number;
    if (this.peerFin) {
      status = seq(s + 1) === this.rcv ? DUPLICATE : STALE;
    } else if (s === this.rcv) {
      this.peerFin = true;
      this.held.clear();
      this.rcv = seq(s + 1);
      status = 0;
    } else {
      status = STALE;
    }
    this.ack();
    return status;
  }
}
