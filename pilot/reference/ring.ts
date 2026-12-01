interface Ring {
  buf: number[];
  head: number;
  count: number;
}

function push(q: Ring, v: number): boolean {
  if (q.count === 8) return false;
  q.buf[(q.head + q.count) % 8] = v;
  q.count += 1;
  return true;
}

function pop(q: Ring): number | undefined {
  if (q.count === 0) return undefined;
  const v = q.buf[q.head];
  q.head = (q.head + 1) % 8;
  q.count -= 1;
  return v;
}

function main(): void {
  const q: Ring = { buf: new Array(8).fill(0), head: 0, count: 0 };
  for (let i = 0; i < host.input_len(); i++) {
    const v = host.input(i);
    if (v === 0) {
      host.output(pop(q) ?? 4294967294);
    } else if (!push(q, v)) {
      host.output(4294967295);
    }
  }
}

main();
