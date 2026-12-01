declare const host: any;

const CODE = 0, SLASH = 1, LINE = 2, BLOCK = 3, BLOCK_STAR = 4;

function main(): void {
  const n: number = host.input_len();
  let state = CODE;
  let count = 0;
  const emit = (v: number) => { host.output(v); count++; };
  for (let i = 0; i < n; i++) {
    const c: number = host.input(i);
    switch (state) {
      case CODE:
        if (c === 47) state = SLASH;
        else emit(c);
        break;
      case SLASH:
        if (c === 47) state = LINE;
        else if (c === 42) state = BLOCK;
        else { emit(47); emit(c); state = CODE; }
        break;
      case LINE:
        if (c === 10) { emit(c); state = CODE; }
        break;
      case BLOCK:
        if (c === 42) state = BLOCK_STAR;
        break;
      case BLOCK_STAR:
        if (c === 47) state = CODE;
        else if (c !== 42) state = BLOCK;
        break;
    }
  }
  if (state === SLASH) emit(47);
  host.output(count);
}

main();
