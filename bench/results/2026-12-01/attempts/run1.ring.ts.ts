declare const host: any;

const CAP = 8;
const buf: number[] = new Array(CAP).fill(0);
let head = 0;
let len = 0;

function push(v: number): boolean {
  if (len === CAP) return false;
  buf[(head + len) % CAP] = v;
  len++;
  return true;
}

function pop(): number | undefined {
  if (len === 0) return undefined;
  const v = buf[head];
  head = (head + 1) % CAP;
  len--;
  return v;
}

function main(): void {
  const n = host.input_len();
  for (let i = 0; i < n; i++) {
    const v = host.input(i);
    if (v === 0) {
      const r = pop();
      host.output(r === undefined ? 4294967294 : r);
    } else if (!push(v)) {
      host.output(4294967295);
    }
  }
}

main();
