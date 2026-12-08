// Choosing chip actions: making room by copying live records and erasing pages (planner.py).

import { Chip, DELETE, VALUE, recEq } from "./chip.ts";
import type { Rec } from "./chip.ts";
import { Store } from "./store.ts";

function kn(key: number, num: number): string {
  return `${key},${num}`;
}

function recKey(rec: Rec): string {
  return `${rec[0]},${rec[1]},${rec[2]}`;
}

// Python tuple comparison: lexicographic.
function tupleLess(a: number[], b: number[]): boolean {
  for (let i = 0; i < a.length; i++) {
    if (a[i] < b[i]) return true;
    if (a[i] > b[i]) return false;
  }
  return false;
}

export class Planner {
  chip: Chip;
  store: Store;
  targetFree: number;

  constructor(chip: Chip, store: Store, targetFree: number) {
    this.chip = chip;
    this.store = store;
    this.targetFree = targetFree;
  }

  /** Records that must be copied off `page` before it is erased. */
  victimMoves(page: number): Rec[] {
    const chip = this.chip;
    // (key, num) pairs, as strings for the set and as pairs for the scan.
    const outsideValues: Map<string, [number, number]> = new Map();
    const outsideDeletes: Set<string> = new Set();
    for (let q = 0; q < chip.pages; q++) {
      if (q === page) continue;
      for (const rec of chip.records[q].slice(0, chip.fill[q]) as Rec[]) {
        const [kind, key, num] = rec;
        if (kind === VALUE) outsideValues.set(kn(key, num), [key, num]);
        else outsideDeletes.add(kn(key, num));
      }
    }
    const own = chip.records[page].slice(0, chip.fill[page]) as Rec[];
    const moves: Rec[] = [];
    const copied: Set<string> = new Set();
    for (const rec of own) {
      const [kind, key, num] = rec;
      if (kind !== VALUE || copied.has(recKey(rec)) || outsideValues.has(kn(key, num))) continue;
      if (this.store.valueNeeded(key, num)) {
        moves.push(rec);
        copied.add(recKey(rec));
        outsideValues.set(kn(key, num), [key, num]);
      }
    }
    for (const rec of own) {
      const [kind, key, num] = rec;
      if (kind !== DELETE || copied.has(recKey(rec))) continue;
      if (this.store.current.has(key) || outsideDeletes.has(kn(key, num))) continue;
      // A delete record shadows older value records; keep it while one survives.
      let any = false;
      for (const [k, n] of outsideValues.values()) {
        if (k === key && n < num) {
          any = true;
          break;
        }
      }
      if (any) {
        moves.push(rec);
        copied.add(recKey(rec));
        outsideDeletes.add(kn(key, num));
      }
    }
    return moves;
  }

  choose(budget: number, needGain: boolean): [number, Rec[]] | null {
    const chip = this.chip;
    let best: [number[], number, Rec[]] | null = null;
    for (let p = 0; p < chip.pages; p++) {
      if (chip.fill[p] === 0 || !chip.wearOkAfterErase(p)) continue;
      const moves = this.victimMoves(p);
      if (moves.length + 1 > budget || moves.length > chip.freeTotal(p)) continue;
      const gain = chip.fill[p] - moves.length;
      if (needGain && gain <= 0) continue;
      const key = [-gain, moves.length, chip.erases[p], p];
      if (best === null || tupleLess(key, best[0])) best = [key, p, moves];
    }
    if (best === null) return null;
    return [best[1], best[2]];
  }

  collect(page: number, moves: Rec[]): void {
    const chip = this.chip;
    for (const rec of moves) {
      const idx = chip.records[page].findIndex((r) => recEq(r, rec));
      if (idx < 0) throw new Error("not in list");
      const src = page * chip.slots + idx;
      chip.move(src, chip.writablePage(page));
    }
    chip.erase(page);
  }

  /** Spare actions of this command are used to keep some free slots and wear balanced. */
  makeRoom(): void {
    const chip = this.chip;
    while (chip.freeTotal() < this.targetFree) {
      const budget = chip.maxActions - chip.actions.length;
      const choice = this.choose(budget, true);
      if (choice === null) break;
      this.collect(choice[0], choice[1]);
    }
    // Wear at its limit: erase the least-worn pages now, while spare actions allow it.
    while (chip.wearGapNow() >= chip.wearGap) {
      const budget = chip.maxActions - chip.actions.length;
      const choice = this.choose(budget, false);
      if (choice === null) break;
      this.collect(choice[0], choice[1]);
    }
  }

  /** Return a page whose next slot can be written, erasing pages if needed. */
  reserveSlot(): number {
    const chip = this.chip;
    while (chip.writablePage() === null) {
      const budget = chip.maxActions - chip.actions.length;
      let choice = this.choose(budget, false);
      if (choice === null) choice = this.choose(10 ** 9, false);
      if (choice === null) throw new Error("no room on the chip");
      this.collect(choice[0], choice[1]);
    }
    return chip.writablePage() as number;
  }
}
