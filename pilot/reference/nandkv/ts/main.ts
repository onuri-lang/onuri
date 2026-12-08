// nandkv: a key-value store on a simulated flash chip. For each command: the chip actions
// done first, then the command's result.

import { Chip } from "./chip.ts";
import { Cleaner } from "./cleaner.ts";
import type { Action } from "./cleaner.ts";
import { Commands } from "./commands.ts";
import { Placement } from "./placement.ts";
import { readInput } from "./reader.ts";
import { Book } from "./store.ts";
import { Stuck } from "./stuck.ts";

function actionWords(acts: Action[]): number[] {
  const out = [acts.length];
  for (const x of acts) {
    if (x.kind === "move") out.push(1, x.from, x.to);
    else out.push(2, x.page);
  }
  return out;
}

function main(): void {
  const { shape, commands } = readInput();
  const chip = new Chip(shape.pages, shape.slots);
  const book = new Book();
  const place = new Placement(chip);
  const cleaner = new Cleaner(chip, book, place, shape.maxGap, shape.maxActions);
  const runner = new Commands(chip, book, place);
  for (const cmd of commands) {
    let words: number[];
    try {
      words = actionWords(cleaner.actions());
      words.push(...runner.run(cmd));
    } catch (e) {
      // The design found no valid next step: stop here.
      if (e instanceof Stuck) return;
      throw e;
    }
    for (const v of words) host.output(v);
  }
}

main();
