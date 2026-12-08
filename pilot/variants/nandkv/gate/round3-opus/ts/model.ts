// model.py: logical store and snapshots: per-command phase information.
//
// Python dicts and sets are Maps and Sets (insertion-ordered, as Python's dicts).
import type { Cmd } from "./reader.ts";

export const VALUE = 0;
export const DELETE = 1;

export class Phase {
  req: Set<number>; // frozenset of record numbers that must be present
  instore: Map<number, number>; // dict key -> version
  constructor(req: Set<number>, instore: Map<number, number>) {
    this.req = req;
    this.instore = instore;
  }
}

// The per-command dict d: "op", "num", "key", "exists", "want" (null: None).
export interface Info {
  op: number;
  num: number;
  key: number | null;
  exists: boolean;
  want: number | null;
}

export interface Model {
  pre: Phase[];
  post: Phase[];
  rkey: Map<number, number>;
  rkind: Map<number, number>;
  info: Info[];
  liveUntil: Map<number, number>;
}

// snaps[s] with Python's KeyError.
function snapAt(snaps: Map<number, Map<number, number>>, s: number): Map<number, number> {
  const x = snaps.get(s);
  if (x === undefined) throw new Error("KeyError: " + s);
  return x;
}

// Returns (pre, post, rkey, rkind, info, live_until) lists indexed by command index.
export function buildPhases(cmds: Cmd[]): Model {
  const store = new Map<number, number>();
  const snaps = new Map<number, Map<number, number>>();
  let nsnap = 0;
  const rkey = new Map<number, number>();
  const rkind = new Map<number, number>();
  const pre: Phase[] = [];
  const post: Phase[] = [];
  const info: Info[] = [];

  function phase(): Phase {
    const req = new Set<number>(store.values());
    for (const s of snaps.values()) for (const v of s.values()) req.add(v);
    return new Phase(req, new Map(store));
  }

  for (let idx = 0; idx < cmds.length; idx++) {
    const c = cmds[idx];
    const num = idx + 1;
    pre.push(phase());
    const op = c[0];
    const d: Info = { op, num, key: null, exists: false, want: null };
    if (op === 1) {
      const k = c[1];
      rkey.set(num, k);
      rkind.set(num, VALUE);
      store.set(k, num);
      d.key = k;
    } else if (op === 2) {
      const k = c[1];
      d.key = k;
      d.exists = store.has(k);
      rkey.set(num, k);
      rkind.set(num, DELETE);
      if (store.has(k)) store.delete(k);
    } else if (op === 3) {
      const k = c[1];
      const v = store.get(k);
      d.want = v === undefined ? null : v;
    } else if (op === 4) {
      nsnap += 1;
      snaps.set(nsnap, new Map(store));
    } else if (op === 5) {
      snapAt(snaps, c[1]);
      snaps.delete(c[1]);
    } else if (op === 6) {
      const v = snapAt(snaps, c[1]).get(c[2]);
      d.want = v === undefined ? null : v;
    }
    post.push(phase());
    info.push(d);
  }
  const liveUntil = new Map<number, number>();
  for (let i = 0; i < cmds.length; i++) {
    for (const r of pre[i].req) liveUntil.set(r, i);
    for (const r of post[i].req) liveUntil.set(r, i + 1);
  }
  return { pre, post, rkey, rkind, info, liveUntil };
}
