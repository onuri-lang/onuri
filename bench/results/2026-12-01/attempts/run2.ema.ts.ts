declare const host: any;

function main(): void {
  const n: number = host.input_len();
  let s = 0;
  let max = 0;
  for (let i = 0; i < n; i++) {
    const x: number = host.input(i);
    s = i === 0 ? x : s + (x - s) * 0.25;
    if (i === 0 || s > max) max = s;
    host.output(Math.floor(s));
  }
  if (n > 0) host.output(Math.floor(max));
}

main();
