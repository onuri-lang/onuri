declare const host: any;

type Pair = { key: number; value: number };

// Insertion sort: stable, in place.
function sort(a: Pair[]): void {
  for (let i = 1; i < a.length; i++) {
    const cur = a[i];
    let j = i - 1;
    while (j >= 0 && a[j].key > cur.key) {
      a[j + 1] = a[j];
      j--;
    }
    a[j + 1] = cur;
  }
}

function main(): void {
  const len = host.input_len();
  if (len === 0) {
    host.output(0);
    return;
  }
  let n = host.input(0);
  const maxPairs = Math.floor((len - 1) / 2);
  if (n > maxPairs) n = maxPairs;
  const pairs: Pair[] = [];
  for (let i = 0; i < n; i++) {
    pairs.push({ key: host.input(1 + 2 * i), value: host.input(2 + 2 * i) });
  }
  sort(pairs);
  let distinct = 0;
  for (let i = 0; i < pairs.length; i++) {
    host.output(pairs[i].value);
    if (i === 0 || pairs[i].key !== pairs[i - 1].key) distinct++;
  }
  host.output(distinct);
}

main();
