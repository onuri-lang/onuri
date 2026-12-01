declare const host: any;

function step(rule: number, cells: number[]): number[] {
  const n = cells.length;
  const next: number[] = new Array(n);
  for (let i = 0; i < n; i++) {
    const l = i > 0 ? cells[i - 1] : 0;
    const r = i < n - 1 ? cells[i + 1] : 0;
    const k = 4 * l + 2 * cells[i] + r;
    next[i] = (rule >> k) & 1;
  }
  return next;
}

function main(): void {
  const len = host.input_len();
  if (len < 2) return;
  const rule = host.input(0);
  const steps = host.input(1);
  let cells: number[] = [];
  for (let i = 2; i < len; i++) cells.push(host.input(i) & 1);
  for (let s = 0; s < steps; s++) cells = step(rule, cells);
  let count = 0;
  for (const c of cells) {
    host.output(c);
    count += c;
  }
  host.output(count);
}

main();
