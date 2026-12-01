function main(): void {
  let s = host.input(0);
  let best = s;
  host.output(Math.floor(s));
  for (let i = 1; i < host.input_len(); i++) {
    s = s + (host.input(i) - s) * 0.25;
    best = Math.max(best, s);
    host.output(Math.floor(s));
  }
  host.output(Math.floor(best));
}

main();
