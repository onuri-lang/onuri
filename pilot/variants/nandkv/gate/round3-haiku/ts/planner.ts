// Chooses the chip actions (MOVE and ERASE) needed before a write.
//
// The search erases pages one at a time. Before erasing a page it copies the records of that
// page that must survive (a subset, tried smallest first) into writable slots elsewhere, then
// checks the rules. Iterative deepening on the number of actions makes the first plan found a
// shortest one.
import { writableAddresses, pickAddress, holds, wearOk, recKey } from "./chip.ts";
import type { Chip, Rec, Slot, Action } from "./chip.ts";
import type { Store } from "./store.ts";

// Ensure a writable slot exists; apply and return the actions used.
export function makeRoom(chip: Chip, store: Store): Action[] {
  if (writableAddresses(chip.slots, chip.P, chip.S).length > 0) return [];
  const actions = planRoom(chip.slots, chip.erases, chip.P, chip.S, chip.W, chip.M, store);
  if (actions === null) throw new Error("no plan within the action limit");
  chip.apply(actions);
  return actions;
}

export function planRoom(slots: Slot[], erases: number[], P: number, S: number, W: number, M: number, store: Store): Action[] | null {
  const required = store.requiredPairs();
  for (let budget = 0; budget < M + 1; budget++) {
    const seen: Set<string> = new Set();
    const found = search(slots, erases, budget, P, S, W, store, required, seen);
    if (found !== null) return found;
  }
  return null;
}

// itertools.combinations(items, size), in Python's order.
function* combinations<T>(items: T[], size: number): Generator<T[]> {
  const n = items.length;
  if (size > n) return;
  const idx: number[] = [];
  for (let i = 0; i < size; i++) idx.push(i);
  yield idx.map((i) => items[i]);
  for (;;) {
    let i = size - 1;
    while (i >= 0 && idx[i] === i + n - size) i--;
    if (i < 0) return;
    idx[i] += 1;
    for (let j = i + 1; j < size; j++) idx[j] = idx[j - 1] + 1;
    yield idx.map((k) => items[k]);
  }
}

// (tuple(slots), tuple(erases), budget) as a string.
function stateKey(slots: Slot[], erases: number[], budget: number): string {
  const parts: string[] = [];
  for (const r of slots) parts.push(r === null ? "-" : recKey(r));
  return parts.join(";") + "|" + erases.join(",") + "|" + budget;
}

function search(slots: Slot[], erases: number[], budget: number, P: number, S: number, W: number,
  store: Store, required: Set<string>, seen: Set<string>): Action[] | null {
  if (writableAddresses(slots, P, S).length > 0) return [];
  if (budget === 0) return null;
  const state = stateKey(slots, erases, budget);
  if (seen.has(state)) return null;
  seen.add(state);
  const order: number[] = [];
  for (let q = 0; q < P; q++) order.push(q);
  order.sort((x, y) => (erases[x] - erases[y]) || (x - y));
  for (const p of order) {
    const newErases = erases.slice();
    newErases[p] += 1;
    if (!wearOk(newErases, W)) continue;
    const recs: [number, Rec][] = [];
    const distinct: Set<string> = new Set();
    for (let j = 0; j < S; j++) {
      const addr = p * S + j;
      const rec = slots[addr];
      if (rec === null || distinct.has(recKey(rec))) continue;
      distinct.add(recKey(rec));
      recs.push([addr, rec]);
    }
    for (let size = 0; size < recs.length + 1; size++) {
      if (size + 1 > budget) break;
      for (const keep of combinations(recs, size)) {
        const s2 = slots.slice();
        const moves: Action[] = [];
        let ok = true;
        for (const [src, rec] of keep) {
          const dst = pickAddress(s2, P, S, p);
          if (dst === null) {
            ok = false;
            break;
          }
          s2[dst] = rec;
          moves.push(["M", src, dst]);
        }
        if (!ok) continue;
        for (let j = 0; j < S; j++) s2[p * S + j] = null;
        if (!holds(s2, newErases, W, store, required)) continue;
        const rest = search(s2, newErases, budget - size - 1, P, S, W, store, required, seen);
        if (rest !== null) return [...moves, ["E", p] as Action, ...rest];
      }
    }
  }
  return null;
}
