declare const host: {
  input_len(): number;
  input(i: number): number;
  output(v: number): void;
};

function merge(a: number[], b: number[], out: number[]): void {
  let i = 0, j = 0, k = 0;
  while (i < a.length && j < b.length) out[k++] = a[i] <= b[j] ? a[i++] : b[j++];
  while (i < a.length) out[k++] = a[i++];
  while (j < b.length) out[k++] = b[j++];
}

function main(): void {
  const len = host.input_len();
  let p = 0;
  const read = (): number => (p < len ? host.input(p++) : 0);
  const na = read();
  const a: number[] = [];
  for (let i = 0; i < na; i++) a.push(read());
  const nb = read();
  const b: number[] = [];
  for (let i = 0; i < nb; i++) b.push(read());
  const out: number[] = new Array(na + nb);
  merge(a, b, out);
  for (const v of out) host.output(v);
}

main();
