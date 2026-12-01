declare const host: any;

function sort(keys: number[], vals: number[]): void {
  // insertion sort: stable
  for (let i = 1; i < keys.length; i++) {
    const k = keys[i];
    const v = vals[i];
    let j = i - 1;
    while (j >= 0 && keys[j] > k) {
      keys[j + 1] = keys[j];
      vals[j + 1] = vals[j];
      j--;
    }
    keys[j + 1] = k;
    vals[j + 1] = v;
  }
}

function main(): void {
  const len = host.input_len();
  const n = len > 0 ? host.input(0) : 0;
  const keys: number[] = [];
  const vals: number[] = [];
  for (let i = 0; i < n; i++) {
    keys.push(host.input(1 + 2 * i));
    vals.push(host.input(2 + 2 * i));
  }
  sort(keys, vals);
  let distinct = 0;
  for (let i = 0; i < n; i++) {
    host.output(vals[i]);
    if (i === 0 || keys[i] !== keys[i - 1]) distinct++;
  }
  host.output(distinct);
}

main();
