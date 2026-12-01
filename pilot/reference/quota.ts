class File {
  h: number;
  constructor(id: number) {
    this.h = host.file_open(id);
  }
  close(): void {
    host.file_close(this.h);
  }
}

function main(): void {
  const n = host.input_len() - 1;
  const limit = host.input(n);
  let total = 0, added = 0;
  for (let i = 0; i < n; i++) {
    const f = new File(host.input(i));
    const v = host.file_read(f.h);
    f.close();
    if (total + v > limit) break;
    total += v;
    added++;
    host.output(total);
  }
  host.output(added);
}

main();
