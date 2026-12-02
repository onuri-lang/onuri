declare const host: any;

const CELLS = 64;
const SLOTS = 16;

const cells: number[] = new Array(CELLS).fill(0);
const live: boolean[] = new Array(SLOTS).fill(false);
const starts: number[] = new Array(SLOTS).fill(0);
const sizes: number[] = new Array(SLOTS).fill(0);
const gens: number[] = new Array(SLOTS).fill(0);

function cellFree(a: number, exclude: number): boolean {
  for (let s = 0; s < SLOTS; s++) {
    if (!live[s] || s === exclude) continue;
    if (a >= starts[s] && a < starts[s] + sizes[s]) return false;
  }
  return true;
}

// exclude = -1 means none excluded; own cells count as taken when exclude = -1
function firstFit(n: number): number {
  for (let a = 0; a + n <= CELLS; a++) {
    let ok = true;
    for (let i = a; i < a + n; i++) {
      if (!cellFree(i, -1)) { ok = false; break; }
    }
    if (ok) return a;
  }
  return -1;
}

function validSlot(h: number): number {
  const s = h % SLOTS;
  const g = Math.floor(h / SLOTS);
  if (live[s] && gens[s] === g) return s;
  return -1;
}

function freeStats(): [number, number, number] {
  let used = 0, runs = 0, largest = 0, cur = 0;
  for (let a = 0; a < CELLS; a++) {
    if (cellFree(a, -1)) {
      if (cur === 0) runs++;
      cur++;
      if (cur > largest) largest = cur;
    } else {
      used++;
      cur = 0;
    }
  }
  return [used, runs, largest];
}

function main(): void {
  const len = host.input_len();
  let pos = 0;
  const out = (v: number) => host.output(v >>> 0);
  while (pos < len) {
    const op = host.input(pos);
    let argc = -1;
    if (op === 1 || op === 2 || op === 8) argc = 1;
    else if (op === 3) argc = 3;
    else if (op === 4 || op === 7) argc = 2;
    else if (op === 5 || op === 6) argc = 0;
    if (argc < 0 || pos + 1 + argc > len) {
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
      starts[slot] = a;
      sizes[slot] = n;
      for (let i = a; i < a + n; i++) cells[i] = 0;
      out(0);
      out(slot + SLOTS * gens[slot]);
    } else if (op === 2) {
      const s = validSlot(args[0]);
      if (s < 0) { out(3); continue; }
      live[s] = false;
      gens[s]++;
      out(0);
    } else if (op === 3) {
      const s = validSlot(args[0]);
      if (s < 0) { out(3); continue; }
      if (args[1] >= sizes[s]) { out(4); continue; }
      cells[starts[s] + args[1]] = args[2] >>> 0;
      out(0);
    } else if (op === 4) {
      const s = validSlot(args[0]);
      if (s < 0) { out(3); continue; }
      if (args[1] >= sizes[s]) { out(4); continue; }
      out(0);
      out(cells[starts[s] + args[1]]);
    } else if (op === 5) {
      const order: number[] = [];
      for (let s = 0; s < SLOTS; s++) if (live[s]) order.push(s);
      order.sort((x, y) => starts[x] - starts[y]);
      let next = 0;
      for (const s of order) {
        const st = starts[s];
        if (st !== next) {
          for (let i = 0; i < sizes[s]; i++) cells[next + i] = cells[st + i];
          starts[s] = next;
        }
        next += sizes[s];
      }
      const [, , largest] = freeStats();
      out(0);
      out(largest);
    } else if (op === 6) {
      const [used, runs, largest] = freeStats();
      out(0);
      out(used);
      out(runs);
      out(largest);
    } else if (op === 7) {
      const s = validSlot(args[0]);
      if (s < 0) { out(3); continue; }
      const n = args[1];
      if (n < 1 || n > CELLS) { out(5); continue; }
      const st = starts[s];
      const sz = sizes[s];
      if (n <= sz) {
        sizes[s] = n;
        out(0);
        out(st);
        continue;
      }
      let inPlace = st + n <= CELLS;
      if (inPlace) {
        for (let i = st + sz; i < st + n; i++) {
          if (!cellFree(i, s)) { inPlace = false; break; }
        }
      }
      if (inPlace) {
        for (let i = st + sz; i < st + n; i++) cells[i] = 0;
        sizes[s] = n;
        out(0);
        out(st);
        continue;
      }
      const a = firstFit(n);
      if (a < 0) { out(2); continue; }
      const tmp: number[] = [];
      for (let i = 0; i < sz; i++) tmp.push(cells[st + i]);
      for (let i = 0; i < n; i++) cells[a + i] = i < sz ? tmp[i] : 0;
      starts[s] = a;
      sizes[s] = n;
      out(0);
      out(a);
    } else if (op === 8) {
      const s = validSlot(args[0]);
      if (s < 0) { out(3); continue; }
      let sum = 0;
      for (let i = 0; i < sizes[s]; i++) sum = (sum + cells[starts[s] + i]) % 4294967296;
      out(0);
      out(sum);
    }
  }
  let count = 0, used = 0;
  for (let s = 0; s < SLOTS; s++) if (live[s]) { count++; used += sizes[s]; }
  out(count);
  out(used);
}

main();
