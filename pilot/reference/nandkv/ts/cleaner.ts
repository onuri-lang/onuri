// Chip actions before a command: clean one victim page at a time within the action budget,
// keeping the wear gap by the choice of victims and by erasing empty low-count pages.

import type { Chip } from "./chip.ts";
import { needed } from "./needed.ts";
import type { Placement } from "./placement.ts";
import type { Book } from "./store.ts";
import { Stuck } from "./stuck.ts";

export type Action = { kind: "move"; from: number; to: number } | { kind: "erase"; page: number };

// A safety stop for the planning loop.
const MAX_STEPS = 100;

export class Cleaner {
  private chip: Chip;
  private book: Book;
  private place: Placement;
  private maxGap: number;
  private maxActions: number;

  constructor(chip: Chip, book: Book, place: Placement, maxGap: number, maxActions: number) {
    this.chip = chip;
    this.book = book;
    this.place = place;
    this.maxGap = maxGap;
    this.maxActions = maxActions;
  }

  /** Plans and applies the actions before the next command. */
  actions(): Action[] {
    const acts: Action[] = [];
    const { chip, place } = this;
    const perPage = chip.perPage;
    let steps = 0;
    while (acts.length < this.maxActions) {
      if (++steps > MAX_STEPS) break;
      let v = place.victim;
      if (v === null) {
        if (place.freeSlots() >= perPage + 2) break;
        const lowEmpty = this.lowEmptyPage();
        v = this.pickVictim();
        if (v === null) {
          if (lowEmpty !== null && chip.gapAfter(lowEmpty) <= this.maxGap) {
            acts.push(this.eraseEmpty(lowEmpty));
            continue;
          }
          v = this.lowNonOpenPage();
        }
        place.victim = v;
        continue;
      }
      const todo = this.neededOn(v);
      if (todo.length > 0) {
        const rec = todo[0];
        let src = v * perPage;
        while (chip.slots[src] !== rec) src++;
        const to = place.dest();
        chip.write(to, rec);
        acts.push({ kind: "move", from: src, to });
        continue;
      }
      if (chip.gapAfter(v) > this.maxGap) {
        // Erasing the victim now would break the wear rule: raise a low empty page first.
        const lowEmpty = this.lowEmptyPage();
        if (lowEmpty !== null) {
          acts.push(this.eraseEmpty(lowEmpty));
          continue;
        }
        place.victim = null;
        break;
      }
      chip.erase(v);
      acts.push({ kind: "erase", page: v });
      place.victim = null;
      if (place.open === v) place.open = null;
    }
    return acts;
  }

  /** Records on page `v` that must be moved before it is erased, in slot order. */
  private neededOn(v: number): number[] {
    const out: number[] = [];
    for (let j = 0; j < this.chip.perPage; j++) {
      const rec = this.chip.at(v, j);
      if (rec !== null && needed(this.chip, this.book, rec, v)) out.push(rec);
    }
    return out;
  }

  /** The written page, not the open one, whose erase keeps the wear rule and costs the fewest
   * moves (then the fewest erases, then the lowest number); null if none. */
  private pickVictim(): number | null {
    let best: number | null = null;
    let bestCost = 0;
    for (let p = 0; p < this.chip.pages; p++) {
      if (this.chip.fill(p) === 0 || p === this.place.open) continue;
      if (this.chip.gapAfter(p) > this.maxGap) continue;
      const cost = this.neededOn(p).length;
      if (
        best === null ||
        cost < bestCost ||
        (cost === bestCost && this.chip.erases[p] < this.chip.erases[best])
      ) {
        best = p;
        bestCost = cost;
      }
    }
    return best;
  }

  /** The first spare empty page with the lowest erase count, or null. */
  private lowEmptyPage(): number | null {
    const lo = this.chip.lowestErases();
    for (const p of this.place.emptyPages()) if (this.chip.erases[p] === lo) return p;
    return null;
  }

  /** The first page with the lowest erase count that is not the open page. */
  private lowNonOpenPage(): number {
    const lo = this.chip.lowestErases();
    for (let p = 0; p < this.chip.pages; p++) {
      if (this.chip.erases[p] === lo && p !== this.place.open) return p;
    }
    throw new Stuck("wear: no low page");
  }

  private eraseEmpty(page: number): Action {
    this.chip.bumpErase(page);
    return { kind: "erase", page };
  }
}
