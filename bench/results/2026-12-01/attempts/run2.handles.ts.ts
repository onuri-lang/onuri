declare const host: any;

class OpenFile {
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

function archive(f: OpenFile): void {
  f.close();
}

function main(): void {
  const n = Math.min(host.input_len(), 12);
  let sum = 0;
  for (let i = 0; i < n; i++) {
    const f = new OpenFile(host.file_open(host.input(i)));
    sum = (sum + f.read()) >>> 0;
    archive(f);
    host.output(sum);
  }
}

main();
