declare const host: any;

function merge(a: number[], na: number, b: number[], nb: number, out: number[]): number {
  let i = 0, j = 0, k = 0;
  while (i < na && j < nb) {
    if (a[i] <= b[j]) out[k++] = a[i++];
    else out[k++] = b[j++];
  }
  while (i < na) out[k++] = a[i++];
  while (j < nb) out[k++] = b[j++];
  return k;
}

function main(): void {
  const len = host.input_len();
  let p = 0;
  const next = (): number => (p < len ? host.input(p++) : 0);
  const a: number[] = new Array(30).fill(0);
  const b: number[] = new Array(30).fill(0);
  const out: number[] = new Array(60).fill(0);
  const na = Math.min(next(), 30);
  for (let i = 0; i < na; i++) a[i] = next();
  const nb = Math.min(next(), 30);
  for (let i = 0; i < nb; i++) b[i] = next();
  const n = merge(a, na, b, nb, out);
  for (let i = 0; i < n; i++) host.output(out[i] >>> 0);
}

main();
