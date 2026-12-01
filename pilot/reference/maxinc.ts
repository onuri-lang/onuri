function maxIndex(a: number[]): number {
  let m = 0;
  for (let i = 1; i < a.length; i++) if (a[i] > a[m]) m = i;
  return m;
}

function main(): void {
  const n = host.input(0);
  const a: number[] = [];
  for (let i = 0; i < n; i++) a.push(host.input(1 + i));
  for (let k = host.input(1 + n); k > 0; k--) a[maxIndex(a)] += 1;
  for (const v of a) host.output(v);
}

main();
