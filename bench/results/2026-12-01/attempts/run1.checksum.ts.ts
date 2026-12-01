declare const host: any;

function fletcher16(d: Uint8Array, start: number, end: number): number {
  let a = 0;
  let b = 0;
  for (let i = start; i < end; i++) {
    a = (a + d[i]) % 255;
    b = (b + a) % 255;
  }
  return b * 256 + a;
}

function main(): void {
  const n: number = host.input_len();
  const data = new Uint8Array(n);
  for (let i = 0; i < n; i++) data[i] = host.input(i);
  const half = Math.floor(n / 2);
  host.output(fletcher16(data, 0, n));
  host.output(fletcher16(data, 0, half));
  host.output(fletcher16(data, half, n));
}

main();
