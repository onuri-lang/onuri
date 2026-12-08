// The store, its snapshots and the table of records written so far.

export interface RecordInfo {
  isValue: boolean; // a PUT's value record (true) or a DEL's delete record (false)
  key: number;
}

export class Book {
  /** Every record by number. */
  readonly records = new Map<number, RecordInfo>();
  /** key -> version (number of the PUT that set it). */
  readonly store = new Map<number, number>();
  /** Live snapshots by number: key -> version. */
  readonly snaps = new Map<number, Map<number, number>>();
  private snapCount = 0;

  keyOf(rec: number): number {
    return this.records.get(rec)!.key;
  }

  put(num: number, key: number): void {
    this.records.set(num, { isValue: true, key });
    this.store.set(key, num);
  }

  addDelete(num: number, key: number): void {
    this.records.set(num, { isValue: false, key });
  }

  snap(): void {
    this.snapCount++;
    this.snaps.set(this.snapCount, new Map(this.store));
  }

  free(s: number): void {
    this.snaps.delete(s);
  }

  /** Is `rec` the version of its key in some live snapshot? */
  pinned(key: number, rec: number): boolean {
    for (const m of this.snaps.values()) if (m.get(key) === rec) return true;
    return false;
  }
}
