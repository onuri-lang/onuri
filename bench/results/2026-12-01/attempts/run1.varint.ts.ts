declare const host: any;

function decode(pos: { i: number }): number {
  let v = 0;
  let mul = 1;
  for (;;) {
    const b = host.input(pos.i);
    pos.i++;
    v += (b & 127) * mul;
    mul *= 128;
    if ((b & 128) === 0) return v;
  }
}

function main(): void {
  const n = host.input_len();
  const pos = { i: 0 };
  let count = 0;
  while (pos.i < n) {
    host.output(decode(pos));
    count++;
  }
  host.output(count);
}

main();
