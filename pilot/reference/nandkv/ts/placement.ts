// Where records go: one open page written in order, and the victim page being cleaned.

import type { Chip } from "./chip.ts";
import { Stuck } from "./stuck.ts";

export class Placement {
  open: number | null = null;
  victim: number | null = null;
  private chip: Chip;

  constructor(chip: Chip) {
    this.chip = chip;
  }

  /** Empty pages other than the open page and the victim, in page order. */
  emptyPages(): number[] {
    const out: number[] = [];
    for (let p = 0; p < this.chip.pages; p++) {
      if (this.chip.fill(p) === 0 && p !== this.open && p !== this.victim) out.push(p);
    }
    return out;
  }

  /** Slots still writable: the open page's rest plus every spare empty page. */
  freeSlots(): number {
    const rest = this.open === null ? 0 : this.chip.perPage - this.chip.fill(this.open);
    return rest + this.chip.perPage * this.emptyPages().length;
  }

  /** The address the next record goes to; opens the least-erased empty page when needed. */
  dest(): number {
    if (this.open === null || this.chip.fill(this.open) === this.chip.perPage) {
      let best: number | null = null;
      for (const p of this.emptyPages()) {
        if (best === null || this.chip.erases[p] < this.chip.erases[best]) best = p;
      }
      if (best === null) throw new Stuck("no page to write");
      this.open = best;
    }
    return this.open * this.chip.perPage + this.chip.fill(this.open);
  }
}
