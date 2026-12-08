// The key-value store: current versions and live snapshots (store.py).

export class Store {
  /** key -> number of the PUT that set its value */
  current: Map<number, number> = new Map();
  /** snapshot id -> {key: version} */
  snapshots: Map<number, Map<number, number>> = new Map();
  nextId = 1;

  put(key: number, num: number): void {
    this.current.set(key, num);
  }

  delete(key: number): void {
    this.current.delete(key);
  }

  takeSnapshot(): void {
    this.snapshots.set(this.nextId, new Map(this.current));
    this.nextId += 1;
  }

  free(sid: number): void {
    this.snapshots.delete(sid);
  }

  /** True if the value record (key, num) is the current version or a live snapshot's. */
  valueNeeded(key: number, num: number): boolean {
    if (this.current.get(key) === num) return true;
    for (const snap of this.snapshots.values()) {
      if (snap.get(key) === num) return true;
    }
    return false;
  }
}
