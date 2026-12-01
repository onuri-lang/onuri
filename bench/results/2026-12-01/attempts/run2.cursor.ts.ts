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
    let s = 0;
    for (let i = 0; i < tok.length; i++) s += tok[i];
    host.output(s);
    count++;
  }
  host.output(count);
}

main();
