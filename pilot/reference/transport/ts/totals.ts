// The six totals reported at the end.

export class Totals {
  first = 0;
  retransmits = 0;
  acks = 0;
  delivered = 0;
  finished = 0;
  aborted = 0;

  words(): number[] {
    return [this.first, this.retransmits, this.acks, this.delivered, this.finished, this.aborted];
  }
}
