declare const host: any;

function reverse(a: number[], lo: number, hi: number): void {
  // reverses a[lo..hi) in place
  hi--;
  while (lo < hi) {
    const t = a[lo];
    a[lo] = a[hi];
    a[hi] = t;
    lo++;
    hi--;
  }
}

function main(): void {
  const len = host.input_len();
  const k = host.input(0);
  const n = len - 1;
  const a: number[] = [];
  for (let i = 0; i < n; i++) a.push(host.input(i + 1));
  reverse(a, 0, k);
  reverse(a, k, n);
  reverse(a, 0, n);
  for (let i = 0; i < n; i++) host.output(a[i]);
}

main();
