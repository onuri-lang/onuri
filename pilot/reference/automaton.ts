function step(c: number[], rule: number): void {
  const old = c.slice();
  for (let i = 0; i < c.length; i++) {
    const left = i > 0 ? old[i - 1] : 0;
    const right = i + 1 < c.length ? old[i + 1] : 0;
    c[i] = (rule >> (4 * left + 2 * old[i] + right)) & 1;
  }
}

function main(): void {
  const rule = host.input(0), steps = host.input(1);
  const c: number[] = [];
  for (let i = 2; i < host.input_len(); i++) c.push(host.input(i));
  for (let s = 0; s < steps; s++) step(c, rule);
  for (const x of c) host.output(x);
  host.output(c.reduce((a, b) => a + b, 0));
}

main();
