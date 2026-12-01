function sort(pairs: [number, number][]): void {
  // Insertion sort by key; equal keys keep their order.
  for (let i = 1; i < pairs.length; i++) {
    const p = pairs[i];
    let j = i;
    while (j > 0 && pairs[j - 1][0] > p[0]) {
      pairs[j] = pairs[j - 1];
      j--;
    }
    pairs[j] = p;
  }
}

function main(): void {
  const n = host.input(0);
  const pairs: [number, number][] = [];
  for (let i = 0; i < n; i++) pairs.push([host.input(1 + 2 * i), host.input(2 + 2 * i)]);
  sort(pairs);
  for (const p of pairs) host.output(p[1]);
  host.output(new Set(pairs.map((p) => p[0])).size);
}

main();
