declare const host: any;

const CLOSED = 0, SYN_RCVD = 1, ESTABLISHED = 2, CLOSE_WAIT = 3;

function main(): void {
  const state: number[] = [0, 0, 0, 0, 0, 0, 0, 0];
  const handle: number[] = [0, 0, 0, 0, 0, 0, 0, 0];
  const total: number[] = [0, 0, 0, 0, 0, 0, 0, 0];
  const idle: number[] = [0, 0, 0, 0, 0, 0, 0, 0];
  const bad: number[] = [0, 0, 0, 0, 0, 0, 0, 0];
  const openedAt: number[] = [0, 0, 0, 0, 0, 0, 0, 0];
  let seq = 0;
  let nOpened = 0, nTimeout = 0, nEvicted = 0, nViolation = 0;

  const openCount = (): number => {
    let c = 0;
    for (let i = 0; i < 8; i++) if (state[i] !== CLOSED) c++;
    return c;
  };
  const closeConn = (id: number, sendTotal: boolean): void => {
    if (sendTotal) host.conn_send(handle[id], total[id]);
    host.conn_close(handle[id]);
    state[id] = CLOSED;
  };
  const openConn = (id: number): void => {
    handle[id] = host.conn_open(id);
    state[id] = SYN_RCVD;
    total[id] = 0;
    idle[id] = 0;
    bad[id] = 0;
    openedAt[id] = seq++;
    nOpened++;
  };

  const n = host.input_len();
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
          nTimeout++;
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
      if (kind === 1) {
        if (st === CLOSED) {
          valid = true;
          if (openCount() >= 4) {
            let best = -1;
            for (let i = 0; i < 8; i++) {
              if (state[i] === SYN_RCVD && (best < 0 || openedAt[i] < openedAt[best])) best = i;
            }
            if (best < 0) {
              status = 2;
            } else {
              closeConn(best, false);
              nEvicted++;
              openConn(id);
              status = 0;
            }
          } else {
            openConn(id);
            status = 0;
          }
        }
      } else if (kind === 2) {
        if (st === SYN_RCVD) { valid = true; state[id] = ESTABLISHED; }
      } else if (kind === 3) {
        if (st === ESTABLISHED) {
          valid = true;
          host.conn_send(handle[id], arg);
          total[id] += arg;
        }
      } else if (kind === 4) {
        if (st === ESTABLISHED) { valid = true; state[id] = CLOSE_WAIT; }
      } else if (kind === 5) {
        if (st === CLOSE_WAIT) { valid = true; closeConn(id, true); }
      } else if (kind === 6) {
        if (st !== CLOSED) { valid = true; closeConn(id, false); }
      }
      if (!valid) {
        status = 1;
        if (st !== CLOSED) {
          bad[id]++;
          if (bad[id] >= 3) {
            closeConn(id, false);
            nViolation++;
            status = 3;
          }
        }
      } else if (kind !== 1) {
        status = 0;
      }
    }
    host.output(status);
  }

  for (let i = 0; i < 8; i++) {
    if (state[i] !== CLOSED) closeConn(i, state[i] === CLOSE_WAIT);
  }
  host.output(nOpened);
  host.output(nTimeout);
  host.output(nEvicted);
  host.output(nViolation);
}

main();
