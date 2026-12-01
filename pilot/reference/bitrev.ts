function main(): void {
  for (let i = 0; i < host.input_len(); i++) {
    const x = host.input(i);
    let ones = 0, rev = 0, low = 32;
    for (let b = 0; b < 32; b++) {
      if ((x >>> b) & 1) {
        ones++;
        rev = (rev | (1 << (31 - b))) >>> 0; // `>>> 0` keeps it unsigned
        if (low === 32) low = b;
      }
    }
    host.output(ones);
    host.output(rev);
    host.output(low);
  }
}

main();
