function fletcher(d: Uint8Array): number {
  let a = 0;
  let b = 0;
  for (const x of d) {
    a = (a + x) % 255;
    b = (b + a) % 255;
  }
  return b * 256 + a;
}

function main(): void {
  const n = host.input_len();
  const buf = new Uint8Array(40);
  for (let i = 0; i < n; i++) buf[i] = host.input(i);
  const h = Math.floor(n / 2);
  host.output(fletcher(buf.subarray(0, n)));
  host.output(fletcher(buf.subarray(0, h)));
  host.output(fletcher(buf.subarray(h, n)));
}

main();
