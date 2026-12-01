const CODE = 0, LINE = 1, BLOCK = 2;

function main(): void {
  const n = host.input_len();
  const at = (i: number): number => (i < n ? host.input(i) : 0);
  const SLASH = 47, STAR = 42;
  let state = CODE, kept = 0, i = 0;
  while (i < n) {
    const c = at(i);
    if (state === CODE) {
      if (c === SLASH && at(i + 1) === SLASH) {
        state = LINE;
        i += 2;
      } else if (c === SLASH && at(i + 1) === STAR) {
        state = BLOCK;
        i += 2;
      } else {
        host.output(c);
        kept++;
        i++;
      }
    } else if (state === LINE) {
      if (c === 10) state = CODE;
      else i++;
    } else if (c === STAR && at(i + 1) === SLASH) {
      state = CODE;
      i += 2;
    } else {
      i++;
    }
  }
  host.output(kept);
}

main();
