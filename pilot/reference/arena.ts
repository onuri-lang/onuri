const CELLS = 64;
const SLOTS = 16;
const ARITY: Record<number, number> = { 1: 1, 2: 1, 3: 3, 4: 2, 5: 0, 6: 0, 7: 2, 8: 1 };

class ArenaError extends Error {
  code: number;
  constructor(code: number) {
    super(`arena error ${code}`);
    this.code = code;
  }
}

class Arena {
  cells: number[] = new Array(CELLS).fill(0);
  used: boolean[] = new Array(SLOTS).fill(false);
  start: number[] = new Array(SLOTS).fill(0);
  size: number[] = new Array(SLOTS).fill(0);
  gen: number[] = new Array(SLOTS).fill(0);

  taken(): boolean[] {
    const t: boolean[] = new Array(CELLS).fill(false);
    for (let s = 0; s < SLOTS; s++) {
      if (!this.used[s]) continue;
      for (let a = this.start[s]; a < this.start[s] + this.size[s]; a++) t[a] = true;
    }
    return t;
  }

  firstFit(n: number): number {
    const t = this.taken();
    for (let a = 0; a + n <= CELLS; a++) {
      let ok = true;
      for (let k = a; k < a + n; k++) {
        if (t[k]) {
          ok = false;
          break;
        }
      }
      if (ok) return a;
    }
    throw new ArenaError(2);
  }

  slot(h: number): number {
    const s = h % SLOTS;
    if (!this.used[s] || this.gen[s] !== Math.floor(h / SLOTS)) throw new ArenaError(3);
    return s;
  }

  checkSize(n: number): void {
    if (n < 1 || n > CELLS) throw new ArenaError(5);
  }

  alloc(n: number): number[] {
    this.checkSize(n);
    const s = this.used.indexOf(false);
    if (s < 0) throw new ArenaError(1);
    const a = this.firstFit(n);
    this.cells.fill(0, a, a + n);
    this.used[s] = true;
    this.start[s] = a;
    this.size[s] = n;
    return [s + SLOTS * this.gen[s]];
  }

  free(h: number): number[] {
    const s = this.slot(h);
    this.used[s] = false;
    this.gen[s]++;
    return [];
  }

  cell(h: number, off: number): number {
    const s = this.slot(h);
    if (off >= this.size[s]) throw new ArenaError(4);
    return this.start[s] + off;
  }

  compact(): number[] {
    const live: number[] = [];
    for (let s = 0; s < SLOTS; s++) if (this.used[s]) live.push(s);
    live.sort((x, y) => this.start[x] - this.start[y]);
    let next = 0;
    for (const s of live) {
      const block = this.cells.slice(this.start[s], this.start[s] + this.size[s]);
      for (let k = 0; k < block.length; k++) this.cells[next + k] = block[k];
      this.start[s] = next;
      next += this.size[s];
    }
    return [this.stats()[2]];
  }

  stats(): number[] {
    const t = this.taken();
    let used = 0, runs = 0, best = 0, cur = 0;
    for (const x of t) {
      if (x) {
        used++;
        cur = 0;
      } else {
        if (cur === 0) runs++;
        cur++;
        best = Math.max(best, cur);
      }
    }
    return [used, runs, best];
  }

  resize(h: number, n: number): number[] {
    const s = this.slot(h);
    this.checkSize(n);
    const a = this.start[s];
    const old = this.size[s];
    if (n <= old) {
      this.size[s] = n;
      return [a];
    }
    const t = this.taken();
    let inPlace = a + n <= CELLS;
    for (let k = a + old; inPlace && k < a + n; k++) if (t[k]) inPlace = false;
    if (inPlace) {
      this.cells.fill(0, a + old, a + n);
      this.size[s] = n;
      return [a];
    }
    const to = this.firstFit(n);
    const data = this.cells.slice(a, a + old);
    for (let k = 0; k < n; k++) this.cells[to + k] = k < old ? data[k] : 0;
    this.start[s] = to;
    this.size[s] = n;
    return [to];
  }

  sum(h: number): number[] {
    const s = this.slot(h);
    let total = 0;
    for (let k = 0; k < this.size[s]; k++) total = (total + this.cells[this.start[s] + k]) % 2 ** 32;
    return [total];
  }

  run(op: number, args: number[]): number[] {
    switch (op) {
      case 1:
        return this.alloc(args[0]);
      case 2:
        return this.free(args[0]);
      case 3:
        this.cells[this.cell(args[0], args[1])] = args[2];
        return [];
      case 4:
        return [this.cells[this.cell(args[0], args[1])]];
      case 5:
        return this.compact();
      case 6:
        return this.stats();
      case 7:
        return this.resize(args[0], args[1]);
      default:
        return this.sum(args[0]);
    }
  }
}

function main(): void {
  const len = host.input_len();
  const data: number[] = [];
  for (let i = 0; i < len; i++) data.push(host.input(i));
  const arena = new Arena();
  let i = 0;
  while (i < data.length) {
    const op = data[i];
    const n = ARITY[op];
    if (n === undefined || i + n >= data.length) {
      host.output(9);
      return;
    }
    const args = data.slice(i + 1, i + 1 + n);
    i += 1 + n;
    let results: number[];
    try {
      results = arena.run(op, args);
    } catch (e) {
      if (e instanceof ArenaError) {
        host.output(e.code);
        continue;
      }
      throw e;
    }
    host.output(0);
    for (const v of results) host.output(v);
  }
  host.output(arena.used.filter((u) => u).length);
  host.output(arena.stats()[0]);
}

main();
