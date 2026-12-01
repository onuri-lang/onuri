declare const host: any;

function main(): void {
  const n: number = host.input_len();
  for (let i = 0; i < n; i++) {
    const x: number = host.input(i) >>> 0;
    let count = 0;
    let rev = 0;
    let low = 32;
    for (let b = 0; b < 32; b++) {
      const bit = (x >>> b) & 1;
      if (bit) {
        count++;
        if (low === 32) low = b;
      }
      rev = ((rev << 1) | bit) >>> 0;
    }
    host.output(count);
    host.output(rev >>> 0);
    host.output(low);
  }
}

main();
