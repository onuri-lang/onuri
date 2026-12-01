class Reader {
  pos = 0;
  msg: Uint32Array;
  constructor(msg: Uint32Array) {
    this.msg = msg;
  }
  done(): boolean {
    return this.pos >= this.msg.length;
  }
  next(): Uint32Array {
    const n = this.msg[this.pos];
    const start = this.pos + 1;
    this.pos = start + n;
    return this.msg.subarray(start, start + n);
  }
}

function main(): void {
  const msg = new Uint32Array(host.input_len());
  for (let i = 0; i < msg.length; i++) msg[i] = host.input(i);
  const r = new Reader(msg);
  let count = 0;
  while (!r.done()) {
    host.output(r.next().reduce((s, x) => s + x, 0));
    count += 1;
  }
  host.output(count);
}

main();
