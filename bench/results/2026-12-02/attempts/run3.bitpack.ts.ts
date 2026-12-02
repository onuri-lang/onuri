declare const host: any;

function main(): void {
  const n: number = host.input_len();
  let pos = 0;
  const next = (): number => host.input(pos++);
  const f = next();
  const kinds: number[] = []; // 0 unsigned, 1 signed, 2 reserved
  const widths: number[] = [];
  for (let i = 0; i < f; i++) {
    const d = next();
    if (d >= 1 && d <= 32) { kinds.push(0); widths.push(d); }
    else if (d >= 65 && d <= 96) { kinds.push(1); widths.push(d - 64); }
    else { kinds.push(2); widths.push(d - 128); }
  }
  const r = next();
  const bytes: number[] = [];
  while (pos < n) bytes.push(next() & 255);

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
    const b = (bytes[bitPos >> 3] >> (7 - (bitPos & 7))) & 1;
    bitPos++;
    return b;
  };
  const vals: number[][] = [];
  for (let rec = 0; rec < r; rec++) {
    const row: number[] = [];
    for (let i = 0; i < f; i++) {
      let u = 0;
      for (let k = 0; k < widths[i]; k++) u = u * 2 + readBit();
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
      const m = Math.pow(2, w);
      let mn = Infinity, mx = -Infinity;
      for (let rec = 0; rec < r; rec++) {
        let v = vals[rec][i];
        if (kinds[i] === 1 && v >= m / 2) v = v - m;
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
  let curBits = 0;
  const writeBit = (b: number): void => {
    if (b) cur |= 1 << curBits;
    curBits++;
    if (curBits === 8) {
      out.push(cur);
      cur = 0;
      curBits = 0;
    }
  };
  for (let rec = 0; rec < r; rec++) {
    for (let i = f - 1; i >= 0; i--) {
      if (kinds[i] === 2) continue;
      const w = widths[i];
      const m = Math.pow(2, w);
      const u = vals[rec][i];
      const prev = rec > 0 ? vals[rec - 1][i] : 0;
      let d = ((u - prev) % m + m) % m;
      let z = d;
      if (kinds[i] === 1) {
        const top = d >= m / 2;
        const d2 = (d * 2) % m;
        z = top ? (m - 1) - d2 : d2;
      }
      let t = z;
      for (let k = 0; k < w; k++) {
        writeBit(t % 2);
        t = Math.floor(t / 2);
      }
    }
  }
  if (curBits > 0) out.push(cur);
  for (const b of out) host.output(b);
  host.output(out.length);
}

main();
