declare const host: any;

function canonical(lens: number[]): number[] {
  let maxLen = 0;
  for (const l of lens) if (l > maxLen) maxLen = l;
  const bl: number[] = new Array(maxLen + 1).fill(0);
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
  let p = 0;
  const rd = (): number => {
    if (p < total) return host.input(p++);
    p++;
    return 0;
  };
  const n = rd();
  const lens: number[] = [];
  for (let i = 0; i < n; i++) lens.push(rd());
  const count = rd();
  const bytes: number[] = [];
  while (p < total) bytes.push(host.input(p++));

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
  const totalBits = bytes.length * 8;
  let pos = 0;
  const decoded: number[] = [];
  for (let k = 0; k < count; k++) {
    let cur = 0;
    let curLen = 0;
    let found = -1;
    while (found < 0) {
      if (pos >= totalBits) {
        host.output(3);
        return;
      }
      const bit = (bytes[pos >> 3] >> (7 - (pos & 7))) & 1;
      pos++;
      cur = cur * 2 + bit;
      curLen++;
      let prefix = false;
      for (let s = 0; s < n; s++) {
        const l = lens[s];
        if (l === 0) continue;
        if (l === curLen && codes[s] === cur) {
          found = s;
          break;
        }
        if (l > curLen && Math.floor(codes[s] / Math.pow(2, l - curLen)) === cur) prefix = true;
      }
      if (found < 0 && !prefix) {
        host.output(2);
        return;
      }
    }
    host.output(found);
    decoded.push(found);
  }
  host.output(0);
  host.output(totalBits - pos);

  // New code
  const freq: number[] = new Array(n).fill(0);
  for (const s of decoded) freq[s]++;
  const weight: number[] = [];
  const id: number[] = [];
  const parent: number[] = [];
  const alive: boolean[] = [];
  const leafIdx: number[] = new Array(n).fill(-1);
  for (let s = 0; s < n; s++) {
    if (freq[s] > 0) {
      leafIdx[s] = weight.length;
      weight.push(freq[s]);
      id.push(s);
      parent.push(-1);
      alive.push(true);
    }
  }
  let aliveCount = weight.length;
  let nextId = 16;
  const pickMin = (): number => {
    let best = -1;
    for (let i = 0; i < weight.length; i++) {
      if (!alive[i]) continue;
      if (best < 0 || weight[i] < weight[best] || (weight[i] === weight[best] && id[i] < id[best])) best = i;
    }
    return best;
  };
  while (aliveCount > 1) {
    const a = pickMin();
    alive[a] = false;
    const b = pickMin();
    alive[b] = false;
    const ni = weight.length;
    weight.push(weight[a] + weight[b]);
    id.push(nextId++);
    parent.push(-1);
    alive.push(true);
    parent[a] = ni;
    parent[b] = ni;
    aliveCount--;
  }
  const newLens: number[] = new Array(n).fill(0);
  const leafCount = leafIdx.filter((x) => x >= 0).length;
  for (let s = 0; s < n; s++) {
    if (leafIdx[s] < 0) continue;
    if (leafCount === 1) {
      newLens[s] = 1;
      continue;
    }
    let d = 0;
    let x = leafIdx[s];
    while (parent[x] >= 0) {
      d++;
      x = parent[x];
    }
    newLens[s] = d;
  }
  let bitsNeeded = 0;
  for (let s = 0; s < n; s++) {
    host.output(newLens[s]);
    bitsNeeded += freq[s] * newLens[s];
  }
  host.output(bitsNeeded);

  // Encoding
  const newCodes = canonical(newLens);
  const out: number[] = [];
  let acc = 0;
  let accBits = 0;
  for (const s of decoded) {
    const l = newLens[s];
    const c = newCodes[s];
    for (let i = l - 1; i >= 0; i--) {
      const bit = Math.floor(c / Math.pow(2, i)) & 1;
      acc = acc * 2 + bit;
      accBits++;
      if (accBits === 8) {
        out.push(acc);
        acc = 0;
        accBits = 0;
      }
    }
  }
  if (accBits > 0) {
    out.push(acc * Math.pow(2, 8 - accBits));
  }
  for (const b of out) host.output(b);
  host.output(out.length);
}

main();
