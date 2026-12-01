// #![cap(no_heap)] -- omitted for TypeScript
// extern fns input_len, input, output are provided by the global `host` object.
declare const host: any;

function reverse(a: number[], lo: number, hi: number): void {
  // reverses a[lo..hi) in place
  let i = lo;
  let j = hi - 1;
  while (i < j) {
    const t = a[i];
    a[i] = a[j];
    a[j] = t;
    i++;
    j--;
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
