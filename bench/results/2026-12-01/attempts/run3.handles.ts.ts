declare const host: any;

class File {
  h: number;
  closed = false;
  constructor(h: number) {
    this.h = h;
  }
  read(): number {
    return host.file_read(this.h);
  }
  close(): void {
    if (this.closed) return;
    this.closed = true;
    host.file_close(this.h);
  }
}

function archive(f: File): void {
  f.close();
}

function main(): void {
  const n = host.input_len();
  let sum = 0;
  for (let i = 0; i < n; i++) {
    const f = new File(host.file_open(host.input(i)));
    sum = (sum + f.read()) >>> 0;
    archive(f);
    host.output(sum);
  }
}

main();
