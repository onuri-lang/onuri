// The simulated flash device: its bytes and the write budget.

import { Crash } from "./errors.ts";

export const SEG_SIZE = 512;

export class Device {
  n = 0; // 0: no FORMAT has run yet
  bytes = new Uint8Array(0);
  budget: number | null = null; // null: no budget, writes never crash

  format(n: number): void {
    this.n = n;
    this.bytes = new Uint8Array(n * SEG_SIZE).fill(0xff);
  }

  exists(): boolean {
    return this.n > 0;
  }

  private spend(): void {
    if (this.budget === null) return;
    if (this.budget === 0) {
      this.budget = null;
      throw new Crash();
    }
    this.budget--;
  }

  /** Writes `data` at byte `addr`, one byte at a time in increasing address order. */
  write(addr: number, data: Uint8Array): void {
    for (let i = 0; i < data.length; i++) {
      this.spend();
      this.bytes[addr + i] = data[i];
    }
  }

  erase(seg: number): void {
    this.spend();
    this.bytes.fill(0xff, seg * SEG_SIZE, (seg + 1) * SEG_SIZE);
  }
}
