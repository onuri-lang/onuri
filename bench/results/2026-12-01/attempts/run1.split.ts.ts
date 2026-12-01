declare const host: any;

function add_into(a: number[], dst: number, src: number, len: number): void {
  for (let i = 0; i < len; i++) a[dst + i] = (a[dst + i] + a[src + i]) >>> 0;
}

function main(): void {
  const n = host.input_len();
  const a: number[] = new Array(n);
  for (let i = 0; i < n; i++) a[i] = host.input(i);
  const h = n >>> 1;
  add_into(a, 0, h, h);
  for (let i = 0; i < n; i++) host.output(a[i]);
}

main();
