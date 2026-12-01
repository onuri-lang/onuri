declare const host: any;

// Returns [start, end) of field k in rec[0..n), or null if no such field.
function field(rec: number[], n: number, k: number): [number, number] | null {
  let idx = 0;
  let start = 0;
  for (let i = 0; i <= n; i++) {
    if (i === n || rec[i] === 0) {
      if (idx === k) return [start, i];
      idx++;
      start = i + 1;
    }
  }
  return null;
}

function main(): void {
  const len = host.input_len();
  if (len === 0) {
    host.output(0);
    host.output(0);
    return;
  }
  const n = len - 1;
  const rec: number[] = [];
  for (let i = 0; i < n; i++) rec.push(host.input(i));
  const k = host.input(n);
  const f = field(rec, n, k);
  let count = 0;
  let sum = 0;
  if (f) {
    count = f[1] - f[0];
    for (let i = f[0]; i < f[1]; i++) sum += rec[i];
  }
  host.output(count);
  host.output(sum);
}

main();
