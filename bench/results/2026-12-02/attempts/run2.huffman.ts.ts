declare const host: any;

function canonical(lens: number[]): number[] {
  let maxLen = 0;
  for (const l of lens) if (l > maxLen) maxLen = l;
  const bl: number[] = new Array(maxLen + 2).fill(0);
  for (const l of lens) if (l > 0) bl[l]++;
  bl[0] = 0;
  const next: number[] = new Array(maxLen + 2).fill(0);
  let code = 0;
  for (let l = 1; l <= maxLen; l++) {
    code = (code + bl[l - 1]) * 2;
    next[l] = code;
  }
  const codes: number[] = new Array(lens.length).fill(0);
  for (let s = 0; s < lens.length; s++) {
    const l = lens[s];
    if (l > 0) {
      codes[s] = next[l];
      next[l]++;
    }
  }
  return codes;
}

function main(): void {
  const total = host.input_len();
  let pos = 0;
  const rd = (): number => (pos < total ? host.input(pos++) : 0);
  const n = rd();
  const lens: number[] = [];
  for (let i = 0; i < n; i++) lens.push(rd());
  const count = rd();
  const stream: number[] = [];
  while (pos < total) stream.push(host.input(pos++));

  let K = 0;
  let anyCode = false;
  for (const l of lens) {
    if (l > 0) {
      K += 1 << (7 - l);
      anyCode = true;
    }
  }
  if (K > 128) {
    host.output(1);
    return;
  }
  if (!anyCode && count > 0) {
    host.output(4);
    return;
  }

  const codes = canonical(lens);
  const totalBits = stream.length * 8;
  let bitPos = 0;
  const decoded: number[] = [];

  for (let c = 0; c < count; c++) {
    let val = 0;
    let len = 0;
    let found = -1;
    while (found < 0) {
      if (bitPos >= totalBits) {
        host.output(3);
        return;
      }
      const byte = stream[bitPos >> 3];
      const bit = (byte >> (7 - (bitPos & 7))) & 1;
      bitPos++;
      val = val * 2 + bit;
      len++;
      let prefix = false;
      for (let s = 0; s < n; s++) {
        const l = lens[s];
        if (l === 0) continue;
        if (l === len && codes[s] === val) {
          found = s;
          break;
        }
        if (l > len && Math.floor(codes[s] / Math.pow(2, l - len)) === val) {
          prefix = true;
        }
      }
      if (found >= 0) break;
      if (!prefix) {
        host.output(2);
        return;
      }
    }
    host.output(found);
    decoded.push(found);
  }

  host.output(0);
  host.output(totalBits - bitPos);

  // New code
  const freq: number[] = new Array(n).fill(0);
  for (const s of decoded) freq[s]++;

  type Node = { w: number; id: number; parent: number };
  const all: Node[] = [];
  const active: number[] = [];
  const leafIndex: number[] = new Array(n).fill(-1);
  for (let s = 0; s < n; s++) {
    if (freq[s] > 0) {
      leafIndex[s] = all.length;
      active.push(all.length);
      all.push({ w: freq[s], id: s, parent: -1 });
    }
  }
  let nextId = 16;
  const takeMin = (): number => {
    let bi = 0;
    for (let i = 1; i < active.length; i++) {
      const a = all[active[i]];
      const b = all[active[bi]];
      if (a.w < b.w || (a.w === b.w && a.id < b.id)) bi = i;
    }
    const idx = active[bi];
    active.splice(bi, 1);
    return idx;
  };
  while (active.length > 1) {
    const x = takeMin();
    const y = takeMin();
    const ni = all.length;
    all.push({ w: all[x].w + all[y].w, id: nextId++, parent: -1 });
    all[x].parent = ni;
    all[y].parent = ni;
    active.push(ni);
  }
  const newLens: number[] = new Array(n).fill(0);
  let distinct = 0;
  for (let s = 0; s < n; s++) if (freq[s] > 0) distinct++;
  for (let s = 0; s < n; s++) {
    if (freq[s] === 0) continue;
    if (distinct === 1) {
      newLens[s] = 1;
      continue;
    }
    let d = 0;
    let p = all[leafIndex[s]].parent;
    while (p >= 0) {
      d++;
      p = all[p].parent;
    }
    newLens[s] = d;
  }
  let sumBits = 0;
  for (let s = 0; s < n; s++) {
    host.output(newLens[s]);
    sumBits += freq[s] * newLens[s];
  }
  host.output(sumBits);

  // Encoding
  const newCodes = canonical(newLens);
  const bits: number[] = [];
  for (const s of decoded) {
    const l = newLens[s];
    const c = newCodes[s];
    for (let i = l - 1; i >= 0; i--) {
      bits.push(Math.floor(c / Math.pow(2, i)) % 2);
    }
  }
  let nBytes = 0;
  for (let i = 0; i < bits.length; i += 8) {
    let b = 0;
    for (let j = 0; j < 8; j++) {
      b = b * 2 + (i + j < bits.length ? bits[i + j] : 0);
    }
    host.output(b);
    nBytes++;
  }
  host.output(nBytes);
}

main();
