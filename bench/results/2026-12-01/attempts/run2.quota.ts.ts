declare const host: any;

class OpenFile {
  h: number;
  closed = false;
  constructor(id: number) {
    this.h = host.file_open(id);
  }
  read(): number {
    return host.file_read(this.h);
  }
  close(): void {
    if (!this.closed) {
      this.closed = true;
      host.file_close(this.h);
    }
  }
}

function main(): void {
  const n = host.input_len();
  const limit = host.input(n - 1);
  let total = 0;
  let count = 0;
  for (let i = 0; i < n - 1; i++) {
    const f = new OpenFile(host.input(i));
    let v: number;
    try {
      v = f.read();
    } finally {
      f.close();
    }
    if (total + v > limit) break;
    total += v;
    count++;
    host.output(total >>> 0);
  }
  host.output(count >>> 0);
}

main();
