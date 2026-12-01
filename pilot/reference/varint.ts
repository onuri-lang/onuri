function decode(msg: number[], at: { pos: number }): number {
  let v = 0;
  let scale = 1;
  for (;;) {
    const b = msg[at.pos++];
    v += (b & 127) * scale; // not `<<`: JavaScript shifts are signed 32-bit
    if (b < 128) return v;
    scale *= 128;
  }
}

function main(): void {
  const msg: number[] = [];
  for (let i = 0; i < host.input_len(); i++) msg.push(host.input(i));
  const at = { pos: 0 };
  let count = 0;
  while (at.pos < msg.length) {
    host.output(decode(msg, at));
    count++;
  }
  host.output(count);
}

main();
