// Collecting the output words (output.py).

export class Output {
  words: number[] = [];

  add(actions: number[][], result: number | null): void {
    this.words.push(actions.length);
    for (const action of actions) this.words.push(...action);
    if (result !== null) this.words.push(result);
  }
}
