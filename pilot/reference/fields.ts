function field(rec: Uint32Array, k: number): Uint32Array | null {
  let start = 0;
  for (let i = 0; i <= rec.length; i++) {
    if (i === rec.length || rec[i] === 0) {
      if (k === 0) return rec.subarray(start, i);
      k -= 1;
      start = i + 1;
    }
  }
  return null;
}

function main(): void {
  const n = host.input_len() - 1;
  const rec = new Uint32Array(n);
  for (let i = 0; i < n; i++) rec[i] = host.input(i);
  const f = field(rec, host.input(n));
  host.output(f ? f.length : 0);
  host.output(f ? f.reduce((s, x) => s + x, 0) : 0);
}

main();
