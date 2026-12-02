declare const host: any;

const MAXB = 1000000;
const LOGMAX = 16;

type Entry = { a: number; wasOpen: boolean; bal: number };

function main(): void {
  const isOpen: boolean[] = new Array(8).fill(false);
  const bal: number[] = new Array(8).fill(0);
  const log: Entry[] = [];
  const marks: number[] = [];

  const out = (v: number) => host.output(v >>> 0);
  const valid = (a: number) => a < 8 && isOpen[a];
  const canLog = (n: number) => marks.length === 0 || log.length + n <= LOGMAX;
  const record = (a: number) => {
    if (marks.length > 0) log.push({ a, wasOpen: isOpen[a], bal: bal[a] });
  };
  const rollbackOne = () => {
    const m = marks.pop() as number;
    while (log.length > m) {
      const e = log.pop() as Entry;
      isOpen[e.a] = e.wasOpen;
      bal[e.a] = e.bal;
    }
  };

  const argc = [-1, 1, 2, 2, 3, 1, 0, 0, 0, 1, 1, 0];
  const len = host.input_len() as number;
  let pos = 0;

  while (pos < len) {
    const op = host.input(pos) as number;
    pos++;
    if (op < 1 || op > 11) {
      out(8);
      break;
    }
    const n = argc[op];
    if (pos + n > len) {
      out(8);
      break;
    }
    const args: number[] = [];
    for (let i = 0; i < n; i++) args.push(host.input(pos + i) as number);
    pos += n;

    switch (op) {
      case 1: {
        const a = args[0];
        if (!(a < 8 && !isOpen[a])) { out(1); break; }
        if (!canLog(1)) { out(5); break; }
        record(a);
        isOpen[a] = true;
        bal[a] = 0;
        out(0);
        break;
      }
      case 2: {
        const a = args[0], x = args[1];
        if (!valid(a)) { out(1); break; }
        if (bal[a] + x > MAXB) { out(3); break; }
        if (!canLog(1)) { out(5); break; }
        record(a);
        bal[a] += x;
        out(0);
        break;
      }
      case 3: {
        const a = args[0], x = args[1];
        if (!valid(a)) { out(1); break; }
        if (x > bal[a]) { out(2); break; }
        if (!canLog(1)) { out(5); break; }
        record(a);
        bal[a] -= x;
        out(0);
        break;
      }
      case 4: {
        const a = args[0], b = args[1], x = args[2];
        if (!valid(a)) { out(1); break; }
        if (!valid(b)) { out(1); break; }
        if (a === b) { out(7); break; }
        if (x > bal[a]) { out(2); break; }
        if (bal[b] + x > MAXB) { out(3); break; }
        if (!canLog(2)) { out(5); break; }
        record(a);
        record(b);
        bal[a] -= x;
        bal[b] += x;
        out(0);
        break;
      }
      case 5: {
        const a = args[0];
        if (!valid(a)) { out(1); break; }
        if (bal[a] !== 0) { out(6); break; }
        if (!canLog(1)) { out(5); break; }
        record(a);
        isOpen[a] = false;
        bal[a] = 0;
        out(0);
        break;
      }
      case 6: {
        if (marks.length >= 4) { out(4); break; }
        marks.push(log.length);
        out(0);
        break;
      }
      case 7: {
        if (marks.length === 0) { out(4); break; }
        marks.pop();
        if (marks.length === 0) log.length = 0;
        out(0);
        break;
      }
      case 8: {
        if (marks.length === 0) { out(4); break; }
        rollbackOne();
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
        for (let i = 0; i < 8; i++) if (isOpen[i] && bal[i] >= x) charged.push(i);
        if (!canLog(charged.length)) { out(5); break; }
        for (const i of charged) {
          record(i);
          bal[i] -= x;
        }
        out(0);
        out(charged.length);
        break;
      }
      case 11: {
        let sum = 0;
        for (let i = 0; i < 8; i++) if (isOpen[i]) sum += bal[i];
        out(0);
        out(sum);
        out(marks.length);
        out(log.length);
        break;
      }
    }
  }

  while (marks.length > 0) rollbackOne();
  log.length = 0;

  let count = 0;
  for (let i = 0; i < 8; i++) {
    if (isOpen[i]) {
      out(i);
      out(bal[i]);
      count++;
    }
  }
  out(count);
}

main();
