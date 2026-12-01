const CLOSED = 0, SYN_RCVD = 1, ESTABLISHED = 2, CLOSE_WAIT = 3;

class Conn {
  state = CLOSED;
  handle = 0;
  total = 0;
  idle = 0;
  bad = 0;
  born = 0;

  isOpen(): boolean {
    return this.state !== CLOSED;
  }
}

class Tracker {
  conns: Conn[] = [];
  stamp = 0;
  opened = 0;
  timeouts = 0;
  evicted = 0;
  violations = 0;

  constructor() {
    for (let i = 0; i < 8; i++) this.conns.push(new Conn());
  }

  openCount(): number {
    return this.conns.filter((c) => c.isOpen()).length;
  }

  close(i: number, sendTotal: boolean): void {
    const c = this.conns[i];
    if (sendTotal && c.state === CLOSE_WAIT) host.conn_send(c.handle, c.total);
    host.conn_close(c.handle);
    c.state = CLOSED;
  }

  open(i: number): void {
    const c = this.conns[i];
    c.handle = host.conn_open(i);
    c.state = SYN_RCVD;
    c.total = 0;
    c.idle = 0;
    c.bad = 0;
    c.born = this.stamp++;
    this.opened++;
  }

  tick(): number {
    let closed = 0;
    this.conns.forEach((c, i) => {
      if (!c.isOpen()) return;
      c.idle++;
      const limit = c.state === SYN_RCVD ? 2 : 3;
      if (c.idle >= limit) {
        this.close(i, true);
        this.timeouts++;
        closed++;
      }
    });
    return closed;
  }

  syn(i: number): number {
    if (this.openCount() === 4) {
      let victim = -1;
      this.conns.forEach((c, j) => {
        if (c.state === SYN_RCVD && (victim < 0 || c.born < this.conns[victim].born)) victim = j;
      });
      if (victim < 0) return 2;
      this.close(victim, false);
      this.evicted++;
    }
    this.open(i);
    return 0;
  }

  event(kind: number, i: number, arg: number): number {
    const c = this.conns[i];
    if (c.isOpen()) c.idle = 0;
    if (kind === 1 && c.state === CLOSED) return this.syn(i);
    if (kind === 2 && c.state === SYN_RCVD) {
      c.state = ESTABLISHED;
      return 0;
    }
    if (kind === 3 && c.state === ESTABLISHED) {
      host.conn_send(c.handle, arg);
      c.total = (c.total + arg) >>> 0;
      return 0;
    }
    if (kind === 4 && c.state === ESTABLISHED) {
      c.state = CLOSE_WAIT;
      return 0;
    }
    if (kind === 5 && c.state === CLOSE_WAIT) {
      this.close(i, true);
      return 0;
    }
    if (kind === 6 && c.isOpen()) {
      this.close(i, false);
      return 0;
    }
    if (!c.isOpen()) return 1;
    c.bad++;
    if (c.bad === 3) {
      this.close(i, false);
      this.violations++;
      return 3;
    }
    return 1;
  }
}

function main(): void {
  const t = new Tracker();
  const events = Math.floor(host.input_len() / 3);
  for (let e = 0; e < events; e++) {
    const kind = host.input(3 * e), i = host.input(3 * e + 1), arg = host.input(3 * e + 2);
    if (kind === 7) host.output(t.tick());
    else if (kind < 1 || kind > 6 || i >= 8) host.output(4);
    else host.output(t.event(kind, i, arg));
  }
  t.conns.forEach((c, i) => {
    if (c.isOpen()) t.close(i, true);
  });
  for (const v of [t.opened, t.timeouts, t.evicted, t.violations]) host.output(v);
}

main();
