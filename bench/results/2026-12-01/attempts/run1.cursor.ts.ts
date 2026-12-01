declare const host: any;

class Reader {
  msg: Uint32Array;
  pos: number;
  constructor(msg: Uint32Array) {
    this.msg = msg;
    this.pos = 0;
  }
  done(): boolean {
    return this.pos >= this.msg.length;
  }
  // Returns a view into msg (subarray shares the buffer, no copy).
  next(): Uint32Array {
    const n = this.msg[this.pos];
    const tok = this.msg.subarray(this.pos + 1, this.pos + 1 + n);
    this.pos += 1 + n;
    return tok;
  }
}

function main(): void {
  const len = host.input_len();
  const msg = new Uint32Array(len);
  for (let i = 0; i < len; i++) msg[i] = host.input(i);
  const r = new Reader(msg);
  let count = 0;
  while (!r.done()) {
    const tok = r.next();
    let sum = 0;
    for (let i = 0; i < tok.length; i++) sum += tok[i];
    host.output(sum >>> 0);
    count++;
  }
  host.output(count);
}

main();
