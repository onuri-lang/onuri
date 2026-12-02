declare const host: any;

const CLOSED = 0, SYN_RCVD = 1, ESTABLISHED = 2, CLOSE_WAIT = 3;

function main(): void {
  const n = host.input_len();
  const state: number[] = new Array(8).fill(CLOSED);
  const handle: number[] = new Array(8).fill(0);
  const total: number[] = new Array(8).fill(0);
  const idle: number[] = new Array(8).fill(0);
  const bad: number[] = new Array(8).fill(0);
  const openedAt: number[] = new Array(8).fill(0);
  let seq = 0;
  let opened = 0, timedOut = 0, evicted = 0, violations = 0;

  const closeConn = (id: number, sendTotal: boolean): void => {
    if (sendTotal) host.conn_send(handle[id], total[id] >>> 0);
    host.conn_close(handle[id]);
    state[id] = CLOSED;
  };
  const openCount = (): number => {
    let c = 0;
    for (let i = 0; i < 8; i++) if (state[i] !== CLOSED) c++;
    return c;
  };

  for (let p = 0; p + 2 < n; p += 3) {
    const kind = host.input(p);
    const id = host.input(p + 1);
    const arg = host.input(p + 2);
    let status = 0;

    if (kind === 7) {
      let closed = 0;
      for (let i = 0; i < 8; i++) {
        if (state[i] === CLOSED) continue;
        idle[i]++;
        const limit = state[i] === SYN_RCVD ? 2 : 3;
        if (idle[i] >= limit) {
          closeConn(i, state[i] === CLOSE_WAIT);
          timedOut++;
          closed++;
        }
      }
      status = closed;
    } else if (kind < 1 || kind > 7 || id >= 8) {
      status = 4;
    } else {
      const st = state[id];
      if (st !== CLOSED) idle[id] = 0;
      let valid = false;
      switch (kind) {
        case 1:
          if (st === CLOSED) {
            valid = true;
            if (openCount() >= 4) {
              let victim = -1;
              for (let i = 0; i < 8; i++) {
                if (state[i] === SYN_RCVD && (victim < 0 || openedAt[i] < openedAt[victim])) victim = i;
              }
              if (victim < 0) {
                status = 2;
                break;
              }
              closeConn(victim, false);
              evicted++;
            }
            handle[id] = host.conn_open(id);
            opened++;
            state[id] = SYN_RCVD;
            total[id] = 0;
            idle[id] = 0;
            bad[id] = 0;
            openedAt[id] = seq++;
            status = 0;
          }
          break;
        case 2:
          if (st === SYN_RCVD) { valid = true; state[id] = ESTABLISHED; }
          break;
        case 3:
          if (st === ESTABLISHED) {
            valid = true;
            host.conn_send(handle[id], arg);
            total[id] += arg;
          }
          break;
        case 4:
          if (st === ESTABLISHED) { valid = true; state[id] = CLOSE_WAIT; }
          break;
        case 5:
          if (st === CLOSE_WAIT) { valid = true; closeConn(id, true); }
          break;
        case 6:
          if (st !== CLOSED) { valid = true; closeConn(id, false); }
          break;
      }
      if (!valid) {
        status = 1;
        if (st !== CLOSED) {
          bad[id]++;
          if (bad[id] >= 3) {
            closeConn(id, false);
            violations++;
            status = 3;
          }
        }
      }
    }
    host.output(status);
  }

  for (let i = 0; i < 8; i++) {
    if (state[i] !== CLOSED) closeConn(i, state[i] === CLOSE_WAIT);
  }
  host.output(opened);
  host.output(timedOut);
  host.output(evicted);
  host.output(violations);
}

main();
