// The sending half of a connection: buffer, window, timer, acks and the FIN.

import { DUPLICATE, EventError, STALE } from "./errors.ts";
import type { Totals } from "./totals.ts";

export const BUFFER = 16;
const MAX_RTO = 32;
const MAX_RETRIES = 5;
const FIN_WORD = 65536;

export function seq(x: number): number {
  return ((x % 256) + 256) % 256;
}

export type Tick = "none" | "timeout" | "abort";

export class Sender {
  una: number;
  nxt: number;
  rto: number;
  /** Bytes not yet acked, the one at `una` first. */
  buf: number[] = [];
  /** How many of `buf` are in flight. */
  sent = 0;
  /** Timer ticks left; 0 when stopped. */
  left = 0;
  retries = 0;
  dups = 0;
  closing = false;
  finSent = false;
  done = false;
  link: (word: number) => void;
  totals: Totals;
  window: number;
  rto0: number;

  constructor(link: (word: number) => void, totals: Totals, isn: number, window: number, rto: number) {
    this.link = link;
    this.totals = totals;
    this.una = isn;
    this.nxt = isn;
    this.window = window;
    this.rto0 = rto;
    this.rto = rto;
  }

  inFlight(): number {
    return seq(this.nxt - this.una);
  }

  private firstSend(word: number): void {
    this.nxt = seq(this.nxt + 1);
    if (this.left === 0) this.left = this.rto;
    this.totals.first++;
    this.link(word);
  }

  pump(): void {
    while (this.sent < this.buf.length && this.sent < this.window) {
      const byte = this.buf[this.sent];
      this.sent++;
      this.firstSend(this.nxt * 256 + byte);
    }
    if (this.closing && this.buf.length === 0 && !this.finSent) {
      this.finSent = true;
      this.firstSend(FIN_WORD + this.nxt);
    }
  }

  retransmit(): void {
    const word = this.sent > 0 ? this.una * 256 + this.buf[0] : FIN_WORD + this.una;
    this.totals.retransmits++;
    this.link(word);
  }

  write(data: number[]): void {
    this.buf.push(...data);
    this.pump();
  }

  close(): void {
    this.closing = true;
    this.pump();
  }

  ack(a: number): void {
    const flight = this.inFlight();
    const d = seq(a - this.una);
    if (d === 0) {
      if (flight > 0) {
        this.dups++;
        if (this.dups === 3) this.retransmit();
      }
      throw new EventError(DUPLICATE);
    }
    if (d > flight) throw new EventError(STALE);
    const data = Math.min(d, this.sent);
    this.buf.splice(0, data);
    this.sent -= data;
    this.una = a;
    this.dups = 0;
    this.retries = 0;
    this.rto = this.rto0;
    if (d === flight) this.left = 0;
    if (d > data) this.done = true;
    else this.pump();
  }

  tick(): Tick {
    if (this.left === 0) return "none";
    this.left--;
    if (this.left > 0) return "none";
    this.retries++;
    if (this.retries === MAX_RETRIES) return "abort";
    this.rto = Math.min(this.rto * 2, MAX_RTO);
    this.left = this.rto;
    this.retransmit();
    return "timeout";
  }
}
