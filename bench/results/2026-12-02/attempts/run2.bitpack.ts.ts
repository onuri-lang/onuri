declare const host: any;

function main(): void {
  const n: number = host.input_len();
  let pos = 0;
  const next = (): number => host.input(pos++);
  const f = next();
  const kinds: number[] = [];
  const widths: number[] = [];
  for (let i = 0; i < f; i++) {
    const d = next();
    if (d >= 1 && d <= 32) { kinds.push(0); widths.push(d); }
    else if (d >= 65 && d <= 96) { kinds.push(1); widths.push(d - 64); }
    else { kinds.push(2); widths.push(d - 128); }
  }
  const r = next();
  const bytes: number[] = [];
  while (pos < n) bytes.push(next());
  let W = 0;
  for (const w of widths) W += w;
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
  const recs: number[][] = [];
  for (let i = 0; i < r; i++) {
    const rec: number[] = [];
    for (let j = 0; j < f; j++) {
      let u = 0;
      for (let k = 0; k < widths[j]; k++) u = u * 2 + readBit();
      if (kinds[j] === 2 && u !== 0) {
        host.output(4294967294);
        host.output(i);
        host.output(j);
        return;
      }
      rec.push(u);
    }
    recs.push(rec);
  }
  const toU32 = (v: number): number => (v < 0 ? v + 4294967296 : v);
  if (r > 0) {
    for (let j = 0; j < f; j++) {
      if (kinds[j] === 2) continue;
      const w = widths[j];
      let mn = Infinity;
      let mx = -Infinity;
      for (let i = 0; i < r; i++) {
        let v = recs[i][j];
        if (kinds[j] === 1 && v >= Math.pow(2, w - 1)) v -= Math.pow(2, w);
        if (v < mn) mn = v;
        if (v > mx) mx = v;
      }
      host.output(toU32(mn));
      host.output(toU32(mx));
    }
  }
  const out: number[] = [];
  let cur = 0;
  let nbits = 0;
  const writeBit = (b: number): void => {
    if (b) cur |= 1 << nbits;
    nbits++;
    if (nbits === 8) { out.push(cur); cur = 0; nbits = 0; }
  };
  for (let i = 0; i < r; i++) {
    for (let j = f - 1; j >= 0; j--) {
      if (kinds[j] === 2) continue;
      const w = widths[j];
      const M = Math.pow(2, w);
      const u = recs[i][j];
      const prev = i > 0 ? recs[i - 1][j] : 0;
      const d = (((u - prev) % M) + M) % M;
      let z: number;
      if (kinds[j] === 1) {
        const dd = (d * 2) % M;
        z = d >= M / 2 ? (M - 1) - dd : dd;
      } else {
        z = d;
      }
      let t = z;
      for (let k = 0; k < w; k++) {
        writeBit(t % 2);
        t = Math.floor(t / 2);
      }
    }
  }
  if (nbits > 0) { out.push(cur); cur = 0; nbits = 0; }
  for (const b of out) host.output(b);
  host.output(out.length);
}

main();
