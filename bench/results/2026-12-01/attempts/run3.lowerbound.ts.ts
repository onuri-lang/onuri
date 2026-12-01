declare const host: any;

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
  const len: number = host.input_len();
  if (len === 0) return;
  const n: number = host.input(0);
  const a: number[] = [];
  for (let i = 0; i < n && 1 + i < len; i++) a.push(host.input(1 + i));
  for (let i = 1 + n; i < len; i++) {
    const q: number = host.input(i);
    const p = lower_bound(a, q);
    host.output(p);
    host.output(lower_bound(a, q + 1) - p);
  }
}

main();
