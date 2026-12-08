// nandkv, the Haiku re-gate program (round 3) ported to TypeScript (main.py): an
// iterative-deepening search over MOVE/ERASE actions, run only when no slot is writable.
import { readWords, readHeader, parseCommands, PUT, DEL, GET, SNAP, FREE, READ } from "./reader.ts";
import { Chip, VALUE, DELETE, NONE_ADDR } from "./chip.ts";
import { Store } from "./store.ts";
import { makeRoom } from "./planner.ts";
import { Writer } from "./writer.ts";

function main(): void {
  const words = readWords();
  const [P, S, W, M] = readHeader(words);
  const chip = new Chip(P, S, W, M);
  const store = new Store();
  const writer = new Writer();
  for (const [num, op, a, b] of parseCommands(words)) {
    if (op === PUT) {
      const actions = makeRoom(chip, store);
      const addr = chip.pickWriteAddress() as number;
      writer.emit(actions, addr);
      chip.write(addr, [VALUE, a as number, b, num]);
      store.put(a as number, b as number, num);
    } else if (op === DEL) {
      if (store.current.has(a as number)) {
        const actions = makeRoom(chip, store);
        const addr = chip.pickWriteAddress() as number;
        writer.emit(actions, addr);
        chip.write(addr, [DELETE, a as number, null, num]);
      } else {
        writer.emit([], NONE_ADDR);
      }
      store.delete(a as number);
    } else if (op === GET) {
      const cur = store.current.get(a as number);
      const addr = cur === undefined ? NONE_ADDR : chip.find(VALUE, a as number, cur[1]);
      writer.emit([], addr);
    } else if (op === SNAP) {
      store.snapshot();
      writer.emit([]);
    } else if (op === FREE) {
      store.free(a as number);
      writer.emit([]);
    } else if (op === READ) {
      // store.snaps[a] raises KeyError for a snapshot that is not there
      const snap = store.snaps.get(a as number);
      if (snap === undefined) throw new Error("KeyError");
      const entry = snap.get(b as number);
      const addr = entry === undefined ? NONE_ADDR : chip.find(VALUE, b as number, entry[1]);
      writer.emit([], addr);
    }
  }
  writer.flush();
}

main();
