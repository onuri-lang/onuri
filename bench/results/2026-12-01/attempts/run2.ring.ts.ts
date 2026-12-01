declare const host: any;

const CAP = 8;

class Ring {
  buf: number[] = new Array(CAP).fill(0);
  head = 0;
  len = 0;
}

function push(q: Ring, v: number): boolean {
  if (q.len === CAP) return false;
  q.buf[(q.head + q.len) % CAP] = v;
  q.len++;
  return true;
}

function pop(q: Ring): number | null {
  if (q.len === 0) return null;
  const v = q.buf[q.head];
  q.head = (q.head + 1) % CAP;
  q.len--;
  return v;
}

function main(): void {
  const q = new Ring();
  const n = host.input_len();
  for (let i = 0; i < n; i++) {
    const v = host.input(i);
    if (v === 0) {
      const r = pop(q);
      host.output(r === null ? 4294967294 : r);
    } else if (!push(q, v)) {
      host.output(4294967295);
    }
  }
}

main();
