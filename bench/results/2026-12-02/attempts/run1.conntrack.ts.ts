declare const host: any;

const CLOSED = 0, SYN_RCVD = 1, ESTABLISHED = 2, CLOSE_WAIT = 3;

class Conn {
  state: number = CLOSED;
  h: number = -1;
  total: number = 0;
  idle: number = 0;
  bad: number = 0;
  openedAt: number = 0;
  close(sendTotal: boolean): void {
    if (this.state === CLOSED) return;
    if (sendTotal) host.conn_send(this.h, this.total >>> 0);
    host.conn_close(this.h);
    this.state = CLOSED;
    this.h = -1;
  }
}

function main(): void {
  const n = host.input_len();
  const conns: Conn[] = [];
  for (let i = 0; i < 8; i++) conns.push(new Conn());
  let opened = 0, timedOut = 0, evicted = 0, violations = 0;
  let seq = 0;

  const openCount = (): number => {
    let c = 0;
    for (const x of conns) if (x.state !== CLOSED) c++;
    return c;
  };

  for (let i = 0; i + 2 < n; i += 3) {
    const kind = host.input(i);
    const id = host.input(i + 1);
    const arg = host.input(i + 2);
    let status = 0;

    if (kind === 7) {
      let closed = 0;
      for (let k = 0; k < 8; k++) {
        const c = conns[k];
        if (c.state === CLOSED) continue;
        c.idle++;
        const limit = c.state === SYN_RCVD ? 2 : 3;
        if (c.idle >= limit) {
          c.close(c.state === CLOSE_WAIT);
          closed++;
          timedOut++;
        }
      }
      status = closed;
    } else if (kind < 1 || kind > 7 || id >= 8) {
      status = 4;
    } else {
      const c = conns[id];
      const isOpen = c.state !== CLOSED;
      if (isOpen) c.idle = 0;
      let valid = false;
      switch (kind) {
        case 1:
          if (c.state === CLOSED) {
            valid = true;
            if (openCount() >= 4) {
              let victim: Conn | null = null;
              for (const x of conns) {
                if (x.state === SYN_RCVD && (victim === null || x.openedAt < victim.openedAt)) victim = x;
              }
              if (victim === null) {
                status = 2;
                break;
              }
              victim.close(false);
              evicted++;
            }
            c.h = host.conn_open(id);
            c.state = SYN_RCVD;
            c.total = 0;
            c.idle = 0;
            c.bad = 0;
            c.openedAt = seq++;
            opened++;
            status = 0;
          }
          break;
        case 2:
          if (c.state === SYN_RCVD) { valid = true; c.state = ESTABLISHED; }
          break;
        case 3:
          if (c.state === ESTABLISHED) {
            valid = true;
            host.conn_send(c.h, arg);
            c.total += arg;
          }
          break;
        case 4:
          if (c.state === ESTABLISHED) { valid = true; c.state = CLOSE_WAIT; }
          break;
        case 5:
          if (c.state === CLOSE_WAIT) { valid = true; c.close(true); }
          break;
        case 6:
          if (c.state !== CLOSED) { valid = true; c.close(false); }
          break;
      }
      if (!valid) {
        status = 1;
        if (isOpen) {
          c.bad++;
          if (c.bad >= 3) {
            c.close(false);
            violations++;
            status = 3;
          }
        }
      }
    }
    host.output(status >>> 0);
  }

  for (let k = 0; k < 8; k++) {
    const c = conns[k];
    if (c.state !== CLOSED) c.close(c.state === CLOSE_WAIT);
  }
  host.output(opened >>> 0);
  host.output(timedOut >>> 0);
  host.output(evicted >>> 0);
  host.output(violations >>> 0);
}

main();
