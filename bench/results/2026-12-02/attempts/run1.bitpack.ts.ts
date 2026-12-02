declare const host: any;

function main(): void {
  const n: number = host.input_len();
  let pos = 0;
  const f: number = host.input(pos++);
  const kinds: number[] = []; // 0 unsigned, 1 signed, 2 reserved
  const widths: number[] = [];
  let W = 0;
  for (let i = 0; i < f; i++) {
    const d: number = host.input(pos++);
    let k = 0;
    let w = 0;
    if (d >= 1 && d <= 32) { k = 0; w = d; }
    else if (d >= 65 && d <= 96) { k = 1; w = d - 64; }
    else { k = 2; w = d - 128; }
    kinds.push(k);
    widths.push(w);
    W += w;
  }
  const r: number = host.input(pos++);
  const bytes: number[] = [];
  while (pos < n) bytes.push(host.input(pos++));
  const totalBits = bytes.length * 8;
  if (totalBits < r * W) {
    host.output(4294967295);
    host.output(Math.floor(totalBits / W));
    return;
  }
  let bitPos = 0;
  const readBit = (): number => {
    const b = bytes[bitPos >> 3];
    const bit = (b >> (7 - (bitPos & 7))) & 1;
    bitPos++;
    return bit;
  };
  const vals: number[][] = [];
  for (let rec = 0; rec < r; rec++) {
    const row: number[] = [];
    for (let i = 0; i < f; i++) {
      let u = 0;
      for (let j = 0; j < widths[i]; j++) u = u * 2 + readBit();
      row.push(u);
    }
    vals.push(row);
  }
  for (let rec = 0; rec < r; rec++) {
    for (let i = 0; i < f; i++) {
      if (kinds[i] === 2 && vals[rec][i] !== 0) {
        host.output(4294967294);
        host.output(rec);
        host.output(i);
        return;
      }
    }
  }
  if (r > 0) {
    for (let i = 0; i < f; i++) {
      if (kinds[i] === 2) continue;
      const w = widths[i];
      const M = Math.pow(2, w);
      const half = Math.pow(2, w - 1);
      let mn = Infinity;
      let mx = -Infinity;
      for (let rec = 0; rec < r; rec++) {
        let v = vals[rec][i];
        if (kinds[i] === 1 && v >= half) v -= M;
        if (v < mn) mn = v;
        if (v > mx) mx = v;
      }
      if (kinds[i] === 1) {
        host.output(mn >>> 0);
        host.output(mx >>> 0);
      } else {
        host.output(mn);
        host.output(mx);
      }
    }
  }
  const out: number[] = [];
  let cur = 0;
  let nb = 0;
  const writeBit = (bit: number): void => {
    if (bit) cur |= 1 << nb;
    nb++;
    if (nb === 8) {
      out.push(cur);
      cur = 0;
      nb = 0;
    }
  };
  for (let rec = 0; rec < r; rec++) {
    for (let i = f - 1; i >= 0; i--) {
      if (kinds[i] === 2) continue;
      const w = widths[i];
      const M = Math.pow(2, w);
      const half = Math.pow(2, w - 1);
      const u = vals[rec][i];
      const prev = rec > 0 ? vals[rec - 1][i] : 0;
      const d = (((u - prev) % M) + M) % M;
      let z = d;
      if (kinds[i] === 1) {
        const dd = (d * 2) % M;
        z = d >= half ? (M - 1) - dd : dd;
      }
      for (let j = 0; j < w; j++) {
        writeBit(Math.floor(z / Math.pow(2, j)) % 2);
      }
    }
  }
  if (nb > 0) out.push(cur);
  for (const b of out) host.output(b);
  host.output(out.length);
}

main();
