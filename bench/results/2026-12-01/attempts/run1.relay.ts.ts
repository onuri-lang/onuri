declare const host: any;

class Conn {
  h: number;
  open = true;
  constructor(h: number) {
    this.h = h;
  }
  send(v: number): void {
    host.conn_send(this.h, v >>> 0);
  }
  close(): void {
    if (this.open) {
      this.open = false;
      host.conn_close(this.h);
    }
  }
}

class Session {
  conn: Conn;
  sent = 0;
  constructor(conn: Conn) {
    this.conn = conn;
  }
  close(): void {
    this.conn.close();
  }
}

function connect(id: number): Conn {
  return new Conn(host.conn_open(id));
}

function serve(s: Session, count: number): void {
  for (let v = 1; v <= count; v++) {
    s.conn.send(v);
    s.sent++;
  }
}

function finish(s: Session): number {
  const n = s.sent;
  s.close();
  return n;
}

function main(): void {
  const len = host.input_len();
  for (let i = 0; i + 1 < len; i += 2) {
    const id = host.input(i);
    const count = host.input(i + 1);
    const s = new Session(connect(id));
    try {
      serve(s, count);
    } catch (e) {
      s.close();
      throw e;
    }
    host.output(finish(s) >>> 0);
  }
}

main();
