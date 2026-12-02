declare const host: any;

const CELLS = 64;
const SLOTS = 16;

function main(): void {
  const cells: number[] = new Array(CELLS).fill(0);
  const live: boolean[] = new Array(SLOTS).fill(false);
  const start: number[] = new Array(SLOTS).fill(0);
  const size: number[] = new Array(SLOTS).fill(0);
  const gen: number[] = new Array(SLOTS).fill(0);

  const len: number = host.input_len();
  let pos = 0;

  function out(v: number): void {
    host.output(v >>> 0);
  }

  function owner(addr: number): number {
    for (let s = 0; s < SLOTS; s++) {
      if (live[s] && addr >= start[s] && addr < start[s] + size[s]) return s;
    }
    return -1;
  }

  function isFree(addr: number): boolean {
    return owner(addr) < 0;
  }

  function firstFit(n: number): number {
    for (let a = 0; a + n <= CELLS; a++) {
      let ok = true;
      for (let i = a; i < a + n; i++) {
        if (!isFree(i)) { ok = false; break; }
      }
      if (ok) return a;
    }
    return -1;
  }

  function validSlot(h: number): number {
    const s = h % SLOTS;
    const g = Math.floor(h / SLOTS);
    if (live[s] && gen[s] === g) return s;
    return -1;
  }

  function freeRuns(): [number, number] {
    let runs = 0;
    let largest = 0;
    let cur = 0;
    for (let a = 0; a < CELLS; a++) {
      if (isFree(a)) {
        if (cur === 0) runs++;
        cur++;
        if (cur > largest) largest = cur;
      } else {
        cur = 0;
      }
    }
    return [runs, largest];
  }

  function usedCells(): number {
    let u = 0;
    for (let s = 0; s < SLOTS; s++) if (live[s]) u += size[s];
    return u;
  }

  while (pos < len) {
    const op: number = host.input(pos);
    let argc: number;
    switch (op) {
      case 1: argc = 1; break;
      case 2: argc = 1; break;
      case 3: argc = 3; break;
      case 4: argc = 2; break;
      case 5: argc = 0; break;
      case 6: argc = 0; break;
      case 7: argc = 2; break;
      case 8: argc = 1; break;
      default:
        out(9);
        return;
    }
    if (pos + 1 + argc > len) {
      out(9);
      return;
    }
    const args: number[] = [];
    for (let i = 0; i < argc; i++) args.push(host.input(pos + 1 + i));
    pos += 1 + argc;

    if (op === 1) {
      const n = args[0];
      if (n < 1 || n > CELLS) { out(5); continue; }
      let slot = -1;
      for (let s = 0; s < SLOTS; s++) if (!live[s]) { slot = s; break; }
      if (slot < 0) { out(1); continue; }
      const a = firstFit(n);
      if (a < 0) { out(2); continue; }
      live[slot] = true;
      start[slot] = a;
      size[slot] = n;
      for (let i = a; i < a + n; i++) cells[i] = 0;
      out(0);
      out(slot + SLOTS * gen[slot]);
    } else if (op === 2) {
      const s = validSlot(args[0]);
      if (s < 0) { out(3); continue; }
      live[s] = false;
      gen[s]++;
      out(0);
    } else if (op === 3) {
      const s = validSlot(args[0]);
      if (s < 0) { out(3); continue; }
      const off = args[1];
      if (off >= size[s]) { out(4); continue; }
      cells[start[s] + off] = args[2] >>> 0;
      out(0);
    } else if (op === 4) {
      const s = validSlot(args[0]);
      if (s < 0) { out(3); continue; }
      const off = args[1];
      if (off >= size[s]) { out(4); continue; }
      out(0);
      out(cells[start[s] + off]);
    } else if (op === 5) {
      const order: number[] = [];
      for (let s = 0; s < SLOTS; s++) if (live[s]) order.push(s);
      order.sort((x, y) => start[x] - start[y]);
      let next = 0;
      for (const s of order) {
        const from = start[s];
        if (from !== next) {
          for (let i = 0; i < size[s]; i++) cells[next + i] = cells[from + i];
          start[s] = next;
        }
        next += size[s];
      }
      for (let i = next; i < CELLS; i++) cells[i] = 0;
      const [, largest] = freeRuns();
      out(0);
      out(largest);
    } else if (op === 6) {
      const [runs, largest] = freeRuns();
      out(0);
      out(usedCells());
      out(runs);
      out(largest);
    } else if (op === 7) {
      const s = validSlot(args[0]);
      if (s < 0) { out(3); continue; }
      const n = args[1];
      if (n < 1 || n > CELLS) { out(5); continue; }
      const st = start[s];
      const sz = size[s];
      if (n <= sz) {
        size[s] = n;
        out(0);
        out(st);
        continue;
      }
      let growOk = st + n <= CELLS;
      if (growOk) {
        for (let i = st + sz; i < st + n; i++) {
          if (!isFree(i)) { growOk = false; break; }
        }
      }
      if (growOk) {
        for (let i = st + sz; i < st + n; i++) cells[i] = 0;
        size[s] = n;
        out(0);
        out(st);
        continue;
      }
      const a = firstFit(n);
      if (a < 0) { out(2); continue; }
      for (let i = 0; i < sz; i++) cells[a + i] = cells[st + i];
      for (let i = sz; i < n; i++) cells[a + i] = 0;
      start[s] = a;
      size[s] = n;
      out(0);
      out(a);
    } else if (op === 8) {
      const s = validSlot(args[0]);
      if (s < 0) { out(3); continue; }
      let sum = 0;
      for (let i = start[s]; i < start[s] + size[s]; i++) sum = (sum + cells[i]) >>> 0;
      out(0);
      out(sum);
    }
  }

  let count = 0;
  for (let s = 0; s < SLOTS; s++) if (live[s]) count++;
  out(count);
  out(usedCells());
}

main();
