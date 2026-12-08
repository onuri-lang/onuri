import type { Action } from "./chip.ts";

// Collects output words and sends them with host.output at the end.
export class Writer {
  words: number[] = [];

  emit(actions: Action[], result: number | null = null): void {
    const w = this.words;
    w.push(actions.length);
    for (const act of actions) {
      if (act[0] === "M") w.push(1, act[1], act[2] as number);
      else w.push(2, act[1]);
    }
    if (result !== null) w.push(result);
  }

  flush(): void {
    for (const v of this.words) host.output(v);
  }
}
