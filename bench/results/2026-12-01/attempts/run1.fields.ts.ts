declare const host: any;

// Returns [start, end) of field k within rec, or null if there is no field k.
function field(rec: number[], k: number): [number, number] | null {
  let idx = 0;
  let start = 0;
  for (let i = 0; i <= rec.length; i++) {
    if (i === rec.length || rec[i] === 0) {
      if (idx === k) return [start, i];
      idx++;
      start = i + 1;
    }
  }
  return null;
}

function main(): void {
  const total = host.input_len();
  if (total === 0) {
    host.output(0);
    host.output(0);
    return;
  }
  const n = total - 1;
  const rec: number[] = [];
  for (let i = 0; i < n; i++) rec.push(host.input(i));
  const k = host.input(n);
  const f = field(rec, k);
  let len = 0;
  let sum = 0;
  if (f) {
    len = f[1] - f[0];
    for (let i = f[0]; i < f[1]; i++) sum += rec[i];
  }
  host.output(len);
  host.output(sum);
}

main();
