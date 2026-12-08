// Runs one command after its chip actions and gives its result word, if any.

import type { Chip } from "./chip.ts";
import type { Placement } from "./placement.ts";
import { DEL, FREE, GET, PUT, READ, SNAP } from "./reader.ts";
import type { Command } from "./reader.ts";
import type { Book } from "./store.ts";
import { Stuck } from "./stuck.ts";

export const NONE = 4294967295;

export class Commands {
  private chip: Chip;
  private book: Book;
  private place: Placement;

  constructor(chip: Chip, book: Book, place: Placement) {
    this.chip = chip;
    this.book = book;
    this.place = place;
  }

  /** The command's result words (none for SNAP and FREE). */
  run(cmd: Command): number[] {
    const [a, b] = cmd.args;
    switch (cmd.op) {
      case PUT: {
        this.book.put(cmd.num, a);
        return [this.writeRecord(cmd.num)];
      }
      case DEL:
        return [this.del(cmd.num, a)];
      case GET:
        return [this.locate(this.book.store.get(a))];
      case SNAP:
        this.book.snap();
        return [];
      case FREE:
        this.book.free(a);
        return [];
      case READ:
        return [this.locate(this.book.snaps.get(a)!.get(b))];
      default:
        throw new Stuck(`unknown opcode ${cmd.op}`);
    }
  }

  /** A DEL writes a delete record only while some record of the key is on the chip. */
  private del(num: number, key: number): number {
    this.book.store.delete(key);
    const onChip = this.chip.slots.some((x) => x !== null && this.book.keyOf(x) === key);
    if (!onChip) return NONE;
    this.book.addDelete(num, key);
    return this.writeRecord(num);
  }

  private writeRecord(num: number): number {
    const addr = this.place.dest();
    this.chip.write(addr, num);
    return addr;
  }

  /** The first slot holding record `want`, or NONE if there is no such version. */
  private locate(want: number | undefined): number {
    if (want === undefined) return NONE;
    const addr = this.chip.slots.indexOf(want);
    if (addr < 0) throw new Stuck(`record ${want} lost`);
    return addr;
  }
}
