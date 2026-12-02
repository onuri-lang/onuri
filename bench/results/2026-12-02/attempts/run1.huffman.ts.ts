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
  const rd = (): number => host.input(pos++);
  const n = rd();
  const lens: number[] = [];
  for (let i = 0; i < n; i++) lens.push(rd());
  const count = rd();
  const stream: number[] = [];
  while (pos < total) stream.push(rd());

  let K = 0;
  let any = false;
  for (const l of lens) {
    if (l > 0) {
      K += 1 << (7 - l);
      any = true;
    }
  }
  if (K > 128) {
    host.output(1);
    return;
  }
  if (!any && count > 0) {
    host.output(4);
    return;
  }

  const codes = canonical(lens);
  const totalBits = stream.length * 8;
  let bitPos = 0;
  const decoded: number[] = [];
  for (let c = 0; c < count; c++) {
    let cur = 0;
    let L = 0;
    let found = -1;
    while (found < 0) {
      if (bitPos >= totalBits) {
        host.output(3);
        return;
      }
      const bit = (stream[bitPos >> 3] >> (7 - (bitPos & 7))) & 1;
      bitPos++;
      cur = cur * 2 + bit;
      L++;
      let prefix = false;
      for (let s = 0; s < n; s++) {
        const l = lens[s];
        if (l === L && codes[s] === cur) {
          found = s;
          break;
        }
        if (l > L && Math.floor(codes[s] / Math.pow(2, l - L)) === cur) prefix = true;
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
  host.output(totalBits - bitPos);

  // New code
  const freq: number[] = new Array(n).fill(0);
  for (const s of decoded) freq[s]++;
  const newLens: number[] = new Array(n).fill(0);
  type Node = { w: number; id: number; syms: number[] };
  let nodes: Node[] = [];
  for (let s = 0; s < n; s++) if (freq[s] > 0) nodes.push({ w: freq[s], id: s, syms: [s] });
  if (nodes.length === 1) {
    newLens[nodes[0].id] = 1;
  } else {
    let nextId = 16;
    const takeMin = (): Node => {
      let bi = 0;
      for (let i = 1; i < nodes.length; i++) {
        const a = nodes[i], b = nodes[bi];
        if (a.w < b.w || (a.w === b.w && a.id < b.id)) bi = i;
      }
      const r = nodes[bi];
      nodes.splice(bi, 1);
      return r;
    };
    while (nodes.length > 1) {
      const a = takeMin();
      const b = takeMin();
      for (const s of a.syms) newLens[s]++;
      for (const s of b.syms) newLens[s]++;
      nodes.push({ w: a.w + b.w, id: nextId++, syms: a.syms.concat(b.syms) });
    }
  }
  let totalNew = 0;
  for (let s = 0; s < n; s++) {
    host.output(newLens[s]);
    totalNew += freq[s] * newLens[s];
  }
  host.output(totalNew);

  // Encoding
  const newCodes = canonical(newLens);
  const bytes: number[] = [];
  let acc = 0;
  let nb = 0;
  for (const s of decoded) {
    const l = newLens[s];
    const code = newCodes[s];
    for (let i = l - 1; i >= 0; i--) {
      const bit = Math.floor(code / Math.pow(2, i)) % 2;
      acc = acc * 2 + bit;
      nb++;
      if (nb === 8) {
        bytes.push(acc);
        acc = 0;
        nb = 0;
      }
    }
  }
  if (nb > 0) {
    bytes.push(acc * Math.pow(2, 8 - nb));
  }
  for (const b of bytes) host.output(b);
  host.output(bytes.length);
}

main();
