function argmax(a: number[], len: number): number {
  let best = 0;
  for (let i = 1; i < len; i++) if (a[i] > a[best]) best = i;
  return best;
}

function main(): void {
  const len = host.input(0);
  const a: number[] = [];
  for (let i = 0; i < len; i++) a.push(host.input(1 + i));
  const k = host.input(1 + len);
  if (len > 0 && k > 0) {
    // The first max, once incremented, stays the strict unique max, so all k steps hit it.
    const m = argmax(a, len);
    a[m] = (a[m] + k) % 4294967296;
  }
  for (let i = 0; i < len; i++) host.output(a[i]);
}

main();
