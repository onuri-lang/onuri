class File {
  h: number;
  constructor(id: number) {
    this.h = host.file_open(id);
  }
  close(): void {
    host.file_close(this.h);
  }
}

function archive(f: File): void {
  f.close();
}

function main(): void {
  let sum = 0;
  for (let i = 0; i < host.input_len(); i++) {
    const f = new File(host.input(i));
    sum += host.file_read(f.h);
    archive(f);
    host.output(sum);
  }
}

main();
