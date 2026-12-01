declare const host: {
  input_len(): number;
  input(i: number): number;
  output(v: number): void;
};

function lower_bound(a: number[], q: number): number {
  let lo = 0;
  let hi = a.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (a[mid] < q) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

function main(): void {
  const len = host.input_len();
  if (len === 0) return;
  const n = host.input(0);
  const a: number[] = [];
  for (let i = 0; i < n; i++) a.push(host.input(1 + i));
  for (let i = 1 + n; i < len; i++) {
    const q = host.input(i);
    const first = lower_bound(a, q);
    host.output(first);
    host.output(lower_bound(a, q + 1) - first);
  }
}

main();
