declare const host: any;

function argmax(a: number[]): number {
  let best = 0;
  for (let i = 1; i < a.length; i++) if (a[i] > a[best]) best = i;
  return best;
}

function main(): void {
  const len = host.input(0);
  const a: number[] = [];
  for (let i = 0; i < len; i++) a.push(host.input(1 + i));
  const k = host.input(1 + len);
  if (len > 0) {
    for (let j = 0; j < k; j++) {
      const m = argmax(a);
      a[m] = (a[m] + 1) >>> 0;
    }
  }
  for (let i = 0; i < len; i++) host.output(a[i]);
}

main();
