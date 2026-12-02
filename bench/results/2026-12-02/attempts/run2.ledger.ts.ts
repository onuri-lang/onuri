declare const host: any;

const MAXBAL = 1000000;
const LOGCAP = 16;
const MAXTX = 4;

function main(): void {
  const open: boolean[] = new Array(8).fill(false);
  const bal: number[] = new Array(8).fill(0);
  const logA: number[] = [];
  const logOpen: boolean[] = [];
  const logBal: number[] = [];
  const marks: number[] = [];

  const out = (v: number) => host.output(v >>> 0);
  const valid = (a: number) => a < 8 && open[a];
  const free = () => LOGCAP - logA.length;
  const record = (a: number) => {
    if (marks.length > 0) {
      logA.push(a);
      logOpen.push(open[a]);
      logBal.push(bal[a]);
    }
  };
  const needOk = (n: number) => marks.length === 0 || n <= free();
  const rollback = () => {
    const m = marks.pop() as number;
    while (logA.length > m) {
      const a = logA.pop() as number;
      open[a] = logOpen.pop() as boolean;
      bal[a] = logBal.pop() as number;
    }
  };

  const argc = [-1, 1, 2, 2, 3, 1, 0, 0, 0, 1, 1, 0];
  const len = host.input_len() >>> 0;
  let i = 0;
  while (i < len) {
    const op = host.input(i) >>> 0;
    if (op < 1 || op > 11) {
      out(8);
      break;
    }
    const n = argc[op];
    if (i + 1 + n > len) {
      out(8);
      break;
    }
    const args: number[] = [];
    for (let k = 0; k < n; k++) args.push(host.input(i + 1 + k) >>> 0);
    i += 1 + n;

    switch (op) {
      case 1: {
        const a = args[0];
        if (!(a < 8 && !open[a])) { out(1); break; }
        if (!needOk(1)) { out(5); break; }
        record(a);
        open[a] = true;
        bal[a] = 0;
        out(0);
        break;
      }
      case 2: {
        const [a, x] = args;
        if (!valid(a)) { out(1); break; }
        if (bal[a] + x > MAXBAL) { out(3); break; }
        if (!needOk(1)) { out(5); break; }
        record(a);
        bal[a] += x;
        out(0);
        break;
      }
      case 3: {
        const [a, x] = args;
        if (!valid(a)) { out(1); break; }
        if (x > bal[a]) { out(2); break; }
        if (!needOk(1)) { out(5); break; }
        record(a);
        bal[a] -= x;
        out(0);
        break;
      }
      case 4: {
        const [a, b, x] = args;
        if (!valid(a)) { out(1); break; }
        if (!valid(b)) { out(1); break; }
        if (a === b) { out(7); break; }
        if (x > bal[a]) { out(2); break; }
        if (bal[b] + x > MAXBAL) { out(3); break; }
        if (!needOk(2)) { out(5); break; }
        record(a);
        bal[a] -= x;
        record(b);
        bal[b] += x;
        out(0);
        break;
      }
      case 5: {
        const a = args[0];
        if (!valid(a)) { out(1); break; }
        if (bal[a] !== 0) { out(6); break; }
        if (!needOk(1)) { out(5); break; }
        record(a);
        open[a] = false;
        out(0);
        break;
      }
      case 6: {
        if (marks.length >= MAXTX) { out(4); break; }
        marks.push(logA.length);
        out(0);
        break;
      }
      case 7: {
        if (marks.length === 0) { out(4); break; }
        marks.pop();
        if (marks.length === 0) {
          logA.length = 0;
          logOpen.length = 0;
          logBal.length = 0;
        }
        out(0);
        break;
      }
      case 8: {
        if (marks.length === 0) { out(4); break; }
        rollback();
        out(0);
        break;
      }
      case 9: {
        const a = args[0];
        if (!valid(a)) { out(1); break; }
        out(0);
        out(bal[a]);
        break;
      }
      case 10: {
        const x = args[0];
        const charged: number[] = [];
        for (let a = 0; a < 8; a++) if (open[a] && bal[a] >= x) charged.push(a);
        if (!needOk(charged.length)) { out(5); break; }
        for (const a of charged) {
          record(a);
          bal[a] -= x;
        }
        out(0);
        out(charged.length);
        break;
      }
      case 11: {
        let sum = 0;
        for (let a = 0; a < 8; a++) if (open[a]) sum += bal[a];
        out(0);
        out(sum);
        out(marks.length);
        out(logA.length);
        break;
      }
    }
  }

  while (marks.length > 0) rollback();
  let cnt = 0;
  for (let a = 0; a < 8; a++) {
    if (open[a]) {
      out(a);
      out(bal[a]);
      cnt++;
    }
  }
  out(cnt);
}

main();
