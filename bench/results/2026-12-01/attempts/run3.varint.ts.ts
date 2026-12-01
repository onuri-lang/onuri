declare const host: any;

function decode(pos: { i: number }): number {
  let value = 0;
  let scale = 1;
  for (;;) {
    const b = host.input(pos.i);
    pos.i++;
    value += (b & 127) * scale;
    scale *= 128;
    if ((b & 128) === 0) return value;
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
