function addInto(dst: Uint32Array, src: Uint32Array): void {
  for (let i = 0; i < dst.length; i++) dst[i] += src[i];
}

function main(): void {
  const n = host.input_len();
  const a = new Uint32Array(n);
  for (let i = 0; i < n; i++) a[i] = host.input(i);
  addInto(a.subarray(0, n / 2), a.subarray(n / 2));
  for (const x of a) host.output(x);
}

main();
