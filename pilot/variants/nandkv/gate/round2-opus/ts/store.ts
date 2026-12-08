import type { Cmd } from "./reader.ts";

// What one command means for the chip, independent of the chip layout.
export class Step {
  num = 0;
  op = 0;
  key: number | null = null;
  writes = false;
  has_result = false;
  query: number | null = null;
  need_pre: Set<number> = new Set();
  del_pre: Set<number> = new Set();
  need_post: Set<number> = new Set();
  del_post: Set<number> = new Set();
  min_words = 0;
}

function arg(args: number[], i: number): number {
  if (i >= args.length) throw new Error("IndexError: tuple index out of range");
  return args[i];
}

// Simulate the logical store; return [steps, rec_key, rec_is_value].
export function buildTimeline(cmds: Cmd[]): [Step[], Map<number, number>, Map<number, boolean>] {
  const store = new Map<number, number>();
  const snaps = new Map<number, Map<number, number>>();
  let nsnap = 0;
  const named = new Set<number>();
  const rec_key = new Map<number, number>();
  const rec_val = new Map<number, boolean>();
  const steps: Step[] = [];

  function needed(): Set<number> {
    const s = new Set<number>(store.values());
    for (const sn of snaps.values()) for (const v of sn.values()) s.add(v);
    return s;
  }

  function deleted(): Set<number> {
    const s = new Set<number>();
    for (const k of named) if (!store.has(k)) s.add(k);
    return s;
  }

  let need = needed();
  let dele = deleted();
  cmds.forEach(([op, args], idx) => {
    const num = idx + 1;
    const st = new Step();
    st.num = num;
    st.op = op;
    st.key = null;
    st.writes = false;
    st.query = null;
    st.has_result = op === 1 || op === 2 || op === 3 || op === 6;
    st.need_pre = need;
    st.del_pre = dele;
    if (op === 1) {
      // `key, val = args`: fails unless there are exactly two operands.
      if (args.length !== 2) throw new Error("ValueError: not enough values to unpack");
      const key = args[0];
      st.key = key;
      st.writes = true;
      rec_key.set(num, key);
      rec_val.set(num, true);
      store.set(key, num);
      named.add(key);
    } else if (op === 2) {
      const key = arg(args, 0);
      st.key = key;
      if (store.has(key)) {
        st.writes = true;
        rec_key.set(num, key);
        rec_val.set(num, false);
        store.delete(key);
      }
      named.add(key);
    } else if (op === 3) {
      const v = store.get(arg(args, 0));
      st.query = v === undefined ? null : v;
    } else if (op === 4) {
      nsnap += 1;
      snaps.set(nsnap, new Map(store));
    } else if (op === 5) {
      const id = arg(args, 0);
      if (!snaps.has(id)) throw new Error(`KeyError: ${id}`);
      snaps.delete(id);
    } else if (op === 6) {
      const sn = snaps.get(arg(args, 0));
      if (sn === undefined) throw new Error(`KeyError: ${args[0]}`);
      const v = sn.get(arg(args, 1));
      st.query = v === undefined ? null : v;
    }
    need = needed();
    dele = deleted();
    st.need_post = need;
    st.del_post = dele;
    st.min_words = 1 + (st.has_result ? 1 : 0);
    steps.push(st);
  });
  return [steps, rec_key, rec_val];
}
