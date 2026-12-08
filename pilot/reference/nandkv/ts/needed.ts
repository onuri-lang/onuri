// The needed-record test: must a record survive the erase of a victim page?

import type { Chip } from "./chip.ts";
import type { Book } from "./store.ts";

export function needed(chip: Chip, book: Book, rec: number, victim: number): boolean {
  // A copy off the victim page already keeps it.
  for (let a = 0; a < chip.size; a++) {
    if (chip.pageOf(a) !== victim && chip.slots[a] === rec) return false;
  }
  const { isValue, key } = book.records.get(rec)!;
  if (isValue) return book.store.get(key) === rec || book.pinned(key, rec);
  // A delete record matters only while the key is deleted, it is the key's newest record,
  // and an older record of the key would stay on the chip without it.
  if (book.store.has(key)) return false;
  let newest: number | null = null;
  for (const x of chip.slots) {
    if (x !== null && book.keyOf(x) === key && (newest === null || x > newest)) newest = x;
  }
  if (newest !== rec) return false;
  for (let a = 0; a < chip.size; a++) {
    const x = chip.slots[a];
    if (chip.pageOf(a) !== victim && x !== null && book.keyOf(x) === key && x < rec) return true;
  }
  return false;
}
