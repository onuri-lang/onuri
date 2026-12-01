function reverse(v: Uint32Array): void {
  for (let i = 0, j = v.length - 1; i < j; i++, j--) {
    const t = v[i];
    v[i] = v[j];
    v[j] = t;
  }
}

function main(): void {
  const k = host.input(0);
  const n = host.input_len() - 1;
  const a = new Uint32Array(n);
  for (let i = 0; i < n; i++) a[i] = host.input(1 + i);
  reverse(a.subarray(0, k));
  reverse(a.subarray(k, n));
  reverse(a);
  for (const x of a) host.output(x);
}

main();
