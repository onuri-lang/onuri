// The key-value store and its snapshots.
//
// current maps key -> (value, version) where version is the number of the PUT that set the
// value. snaps maps snapshot id -> a copy of current at its SNAP. named holds every key a PUT or
// DEL has touched so far. (JS Map and Set keep insertion order, as Python's dict does.)

export class Store {
  current: Map<number, [number, number]> = new Map();
  named: Set<number> = new Set();
  snaps: Map<number, Map<number, [number, number]>> = new Map();
  snapCount = 0;

  put(key: number, value: number, num: number): void {
    this.named.add(key);
    this.current.set(key, [value, num]);
  }

  delete(key: number): void {
    this.named.add(key);
    this.current.delete(key);
  }

  snapshot(): void {
    this.snapCount += 1;
    this.snaps.set(this.snapCount, new Map(this.current));
  }

  free(s: number): void {
    // del self.snaps[s]: KeyError if absent
    if (!this.snaps.delete(s)) throw new Error("KeyError");
  }

  // (key, version) pairs that must stay on the chip for live snapshots, as "key,version" strings
  // (a Python set of tuples).
  requiredPairs(): Set<string> {
    const pairs: Set<string> = new Set();
    for (const snap of this.snaps.values()) {
      for (const [key, entry] of snap) pairs.add(key + "," + entry[1]);
    }
    return pairs;
  }
}
