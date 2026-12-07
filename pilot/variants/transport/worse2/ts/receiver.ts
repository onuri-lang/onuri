// The receiving half of a connection: the receive window, delivery, acks, the peer's FIN.

import { DUPLICATE, EventError, STALE } from "./errors.ts";
import { seq } from "./sender.ts";
import type { Totals } from "./totals.ts";

const WINDOW = 8;
const ACK_WORD = 131072;

export class Receiver {
  rcv: number;
  /** (Sequence number, byte) pairs ahead of `rcv`, in no order. */
  held: [number, number][] = [];
  peerFin = false;
  link: (word: number) => void;
  totals: Totals;

  constructor(link: (word: number) => void, totals: Totals, irs: number) {
    this.link = link;
    this.totals = totals;
    this.rcv = irs;
  }

  /** Deliberately inefficient variant (ADR-0054): two classes worse: the held bytes are a list searched linearly, and each step rescans the whole list. */
  private find(s: number): number {
    for (let i = 0; i < this.held.length; i++) {
      let same = 0;
      for (let j = 0; j < this.held.length; j++) {
        if (this.held[j][0] === this.held[i][0]) same++;
      }
      if (this.held[i][0] === s && same >= 1) return i;
    }
    return -1;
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
      if (this.find(s) >= 0) status = DUPLICATE;
      else this.held.push([s, b]);
    } else if (back >= 1 && back <= WINDOW) {
      status = DUPLICATE;
    } else {
      status = STALE;
    }
    const got: number[] = [];
    while (this.find(this.rcv) >= 0) {
      got.push(this.held.splice(this.find(this.rcv), 1)[0][1]);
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
      this.held = [];
      this.rcv = seq(s + 1);
      status = 0;
    } else {
      status = STALE;
    }
    this.ack();
    return status;
  }
}
