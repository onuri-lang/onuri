declare const host: any;

const cells: number[] = new Array(64).fill(0);
const owner: number[] = new Array(64).fill(-1);
const sLive: boolean[] = new Array(16).fill(false);
const sStart: number[] = new Array(16).fill(0);
const sSize: number[] = new Array(16).fill(0);
const sGen: number[] = new Array(16).fill(0);

function out(v: number): void {
  host.output(v >>> 0);
}

function validSlot(h: number): number {
  const slot = h % 16;
  const gen = Math.floor(h / 16);
  if (sLive[slot] && sGen[slot] === gen) return slot;
  return -1;
}

function firstFit(n: number): number {
  for (let a = 0; a + n <= 64; a++) {
    let ok = true;
    for (let i = a; i < a + n; i++) {
      if (owner[i] !== -1) { ok = false; break; }
    }
    if (ok) return a;
  }
  return -1;
}

function largestRun(): number {
  let best = 0, cur = 0;
  for (let i = 0; i < 64; i++) {
    if (owner[i] === -1) { cur++; if (cur > best) best = cur; } else cur = 0;
  }
  return best;
}

function main(): void {
  const len = host.input_len();
  let pos = 0;
  const need = (k: number): boolean => pos + k <= len;
  const rd = (): number => host.input(pos++);

  while (pos < len) {
    const op = rd();
    if (op === 1) {
      if (!need(1)) { out(9); return; }
      const n = rd();
      if (n < 1 || n > 64) { out(5); continue; }
      let slot = -1;
      for (let s = 0; s < 16; s++) if (!sLive[s]) { slot = s; break; }
      if (slot < 0) { out(1); continue; }
      const a = firstFit(n);
      if (a < 0) { out(2); continue; }
      sLive[slot] = true; sStart[slot] = a; sSize[slot] = n;
      for (let i = a; i < a + n; i++) { owner[i] = slot; cells[i] = 0; }
      out(0); out(slot + 16 * sGen[slot]);
    } else if (op === 2) {
      if (!need(1)) { out(9); return; }
      const h = rd();
      const s = validSlot(h);
      if (s < 0) { out(3); continue; }
      for (let i = sStart[s]; i < sStart[s] + sSize[s]; i++) owner[i] = -1;
      sLive[s] = false; sGen[s]++;
      out(0);
    } else if (op === 3) {
      if (!need(3)) { out(9); return; }
      const h = rd(); const off = rd(); const v = rd();
      const s = validSlot(h);
      if (s < 0) { out(3); continue; }
      if (off >= sSize[s]) { out(4); continue; }
      cells[sStart[s] + off] = v >>> 0;
      out(0);
    } else if (op === 4) {
      if (!need(2)) { out(9); return; }
      const h = rd(); const off = rd();
      const s = validSlot(h);
      if (s < 0) { out(3); continue; }
      if (off >= sSize[s]) { out(4); continue; }
      out(0); out(cells[sStart[s] + off]);
    } else if (op === 5) {
      const order: number[] = [];
      for (let s = 0; s < 16; s++) if (sLive[s]) order.push(s);
      order.sort((x, y) => sStart[x] - sStart[y]);
      let next = 0;
      for (const s of order) {
        const st = sStart[s];
        for (let i = 0; i < sSize[s]; i++) cells[next + i] = cells[st + i];
        sStart[s] = next;
        next += sSize[s];
      }
      for (let i = 0; i < 64; i++) owner[i] = -1;
      for (const s of order) for (let i = sStart[s]; i < sStart[s] + sSize[s]; i++) owner[i] = s;
      out(0); out(largestRun());
    } else if (op === 6) {
      let used = 0, runs = 0;
      for (let i = 0; i < 64; i++) {
        if (owner[i] !== -1) used++;
        else if (i === 0 || owner[i - 1] !== -1) runs++;
      }
      out(0); out(used); out(runs); out(largestRun());
    } else if (op === 7) {
      if (!need(2)) { out(9); return; }
      const h = rd(); const n = rd();
      const s = validSlot(h);
      if (s < 0) { out(3); continue; }
      if (n < 1 || n > 64) { out(5); continue; }
      const st = sStart[s], sz = sSize[s];
      if (n <= sz) {
        for (let i = st + n; i < st + sz; i++) owner[i] = -1;
        sSize[s] = n;
        out(0); out(st);
        continue;
      }
      let inPlace = st + n <= 64;
      if (inPlace) {
        for (let i = st + sz; i < st + n; i++) if (owner[i] !== -1) { inPlace = false; break; }
      }
      if (inPlace) {
        for (let i = st + sz; i < st + n; i++) { owner[i] = s; cells[i] = 0; }
        sSize[s] = n;
        out(0); out(st);
        continue;
      }
      const a = firstFit(n);
      if (a < 0) { out(2); continue; }
      const tmp: number[] = [];
      for (let i = 0; i < sz; i++) tmp.push(cells[st + i]);
      for (let i = st; i < st + sz; i++) owner[i] = -1;
      for (let i = 0; i < n; i++) {
        owner[a + i] = s;
        cells[a + i] = i < sz ? tmp[i] : 0;
      }
      sStart[s] = a; sSize[s] = n;
      out(0); out(a);
    } else if (op === 8) {
      if (!need(1)) { out(9); return; }
      const h = rd();
      const s = validSlot(h);
      if (s < 0) { out(3); continue; }
      let sum = 0;
      for (let i = sStart[s]; i < sStart[s] + sSize[s]; i++) sum = (sum + cells[i]) >>> 0;
      out(0); out(sum);
    } else {
      out(9); return;
    }
  }
  let live = 0, used = 0;
  for (let s = 0; s < 16; s++) if (sLive[s]) { live++; used += sSize[s]; }
  out(live); out(used);
}

main();
