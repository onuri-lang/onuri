// nandkv: a key-value store with snapshots on a simulated flash chip (main.py, ported).

import { Chip, VALUE, DELETE, NO_SLOT } from "./chip.ts";
import { Store } from "./store.ts";
import { Planner } from "./planner.ts";
import { parseCommands } from "./commands.ts";
import { Output } from "./output.ts";

// Free slots kept in reserve when spare actions allow it.
const TARGET_FREE = 2;

/** Run one command; return its result word, or null for SNAP and FREE. */
function execute(num: number, op: number, args: number[], chip: Chip, store: Store, planner: Planner): number | null {
  if (op === 1) {
    const key = args[0];
    const page = planner.reserveSlot();
    const addr = chip.place(page, [VALUE, key, num]);
    store.put(key, num);
    return addr;
  }
  if (op === 2) {
    const key = args[0];
    if (!store.current.has(key)) return NO_SLOT;
    const page = planner.reserveSlot();
    const addr = chip.place(page, [DELETE, key, num]);
    store.delete(key);
    return addr;
  }
  if (op === 3) {
    const key = args[0];
    if (!store.current.has(key)) return NO_SLOT;
    return chip.find([VALUE, key, store.current.get(key) as number]);
  }
  if (op === 4) {
    store.takeSnapshot();
    return null;
  }
  if (op === 5) {
    store.free(args[0]);
    return null;
  }
  // op == 6: READ s key
  const [sid, key] = args;
  const snap = store.snapshots.get(sid);
  if (snap === undefined) throw new Error(`KeyError: ${sid}`);
  if (!snap.has(key)) return NO_SLOT;
  return chip.find([VALUE, key, snap.get(key) as number]);
}

function main(): void {
  const words: number[] = [];
  const n = host.input_len();
  for (let i = 0; i < n; i++) words.push(host.input(i));
  if (words.length < 4) throw new Error("list index out of range");
  const [pages, slots, wearGap, maxActions] = [words[0], words[1], words[2], words[3]];
  const chip = new Chip(pages, slots, wearGap, maxActions);
  const store = new Store();
  const planner = new Planner(chip, store, TARGET_FREE);
  const out = new Output();
  for (const [num, op, args] of parseCommands(words.slice(4))) {
    chip.beginCommand();
    planner.makeRoom();
    const result = execute(num, op, args, chip, store, planner);
    out.add(chip.actions, result);
  }
  for (const w of out.words) host.output(w);
}

main();
