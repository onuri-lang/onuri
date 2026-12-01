class Conn {
  h: number;
  constructor(h: number) {
    this.h = h;
  }
  close(): void {
    host.conn_close(this.h);
  }
}

class Session {
  sent = 0;
  conn: Conn;
  constructor(conn: Conn) {
    this.conn = conn;
  }
}

function connect(id: number): Conn {
  return new Conn(host.conn_open(id));
}

function serve(s: Session, count: number): void {
  for (let v = 1; v <= count; v++) {
    host.conn_send(s.conn.h, v);
    s.sent += 1;
  }
}

function finish(s: Session): number {
  s.conn.close();
  return s.sent;
}

function main(): void {
  for (let i = 0; i + 1 < host.input_len(); i += 2) {
    const s = new Session(connect(host.input(i)));
    serve(s, host.input(i + 1));
    host.output(finish(s));
  }
}

main();
