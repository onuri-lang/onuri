declare const host: any;

function main(): void {
  const n = host.input_len();
  for (let i = 0; i < n; i++) {
    const x = host.input(i) >>> 0;
    let count = 0;
    let rev = 0;
    let low = 32;
    for (let b = 0; b < 32; b++) {
      const bit = (x >>> b) & 1;
      count += bit;
      rev = (rev | (bit << (31 - b))) >>> 0;
      if (bit && low === 32) low = b;
    }
    host.output(count);
    host.output(rev >>> 0);
    host.output(low);
  }
}

main();
