declare const host: any;

const MAXBAL = 1000000;
const LOGCAP = 16;

function main(): void {
  const n: number = host.input_len();
  const isOpen: boolean[] = new Array(8).fill(false);
  const bal: number[] = new Array(8).fill(0);
  const log: { a: number; open: boolean; bal: number }[] = [];
  const starts: number[] = [];

  const valid = (a: number): boolean => a < 8 && isOpen[a];
  const logging = (): boolean => starts.length > 0;
  const free = (): number => LOGCAP - log.length;
  const record = (a: number): void => {
    if (logging()) log.push({ a, open: isOpen[a], bal: bal[a] });
  };
  const rollbackOne = (): void => {
    const s = starts.pop() as number;
    while (log.length > s) {
      const e = log.pop()!;
      isOpen[e.a] = e.open;
      bal[e.a] = e.bal;
    }
  };
  const need = (k: number): boolean => !logging() || k <= free();

  const argc: { [k: number]: number } = { 1: 1, 2: 2, 3: 2, 4: 3, 5: 1, 6: 0, 7: 0, 8: 0, 9: 1, 10: 1, 11: 0 };

  let i = 0;
  while (i < n) {
    const op: number = host.input(i);
    const c = argc[op];
    if (c === undefined || i + 1 + c > n) {
      host.output(8);
      break;
    }
    const args: number[] = [];
    for (let j = 0; j < c; j++) args.push(host.input(i + 1 + j));
    i += 1 + c;

    switch (op) {
      case 1: {
        const a = args[0];
        if (!(a < 8 && !isOpen[a])) { host.output(1); break; }
        if (!need(1)) { host.output(5); break; }
        record(a);
        isOpen[a] = true;
        bal[a] = 0;
        host.output(0);
        break;
      }
      case 2: {
        const [a, x] = args;
        if (!valid(a)) { host.output(1); break; }
        if (bal[a] + x > MAXBAL) { host.output(3); break; }
        if (!need(1)) { host.output(5); break; }
        record(a);
        bal[a] += x;
        host.output(0);
        break;
      }
      case 3: {
        const [a, x] = args;
        if (!valid(a)) { host.output(1); break; }
        if (x > bal[a]) { host.output(2); break; }
        if (!need(1)) { host.output(5); break; }
        record(a);
        bal[a] -= x;
        host.output(0);
        break;
      }
      case 4: {
        const [a, b, x] = args;
        if (!valid(a)) { host.output(1); break; }
        if (!valid(b)) { host.output(1); break; }
        if (a === b) { host.output(7); break; }
        if (x > bal[a]) { host.output(2); break; }
        if (bal[b] + x > MAXBAL) { host.output(3); break; }
        if (!need(2)) { host.output(5); break; }
        record(a);
        record(b);
        bal[a] -= x;
        bal[b] += x;
        host.output(0);
        break;
      }
      case 5: {
        const a = args[0];
        if (!valid(a)) { host.output(1); break; }
        if (bal[a] !== 0) { host.output(6); break; }
        if (!need(1)) { host.output(5); break; }
        record(a);
        isOpen[a] = false;
        bal[a] = 0;
        host.output(0);
        break;
      }
      case 6: {
        if (starts.length >= 4) { host.output(4); break; }
        starts.push(log.length);
        host.output(0);
        break;
      }
      case 7: {
        if (starts.length === 0) { host.output(4); break; }
        starts.pop();
        if (starts.length === 0) log.length = 0;
        host.output(0);
        break;
      }
      case 8: {
        if (starts.length === 0) { host.output(4); break; }
        rollbackOne();
        host.output(0);
        break;
      }
      case 9: {
        const a = args[0];
        if (!valid(a)) { host.output(1); break; }
        host.output(0);
        host.output(bal[a]);
        break;
      }
      case 10: {
        const x = args[0];
        const charged: number[] = [];
        for (let a = 0; a < 8; a++) if (isOpen[a] && bal[a] >= x) charged.push(a);
        if (!need(charged.length)) { host.output(5); break; }
        for (const a of charged) {
          record(a);
          bal[a] -= x;
        }
        host.output(0);
        host.output(charged.length);
        break;
      }
      case 11: {
        let sum = 0;
        for (let a = 0; a < 8; a++) if (isOpen[a]) sum += bal[a];
        host.output(0);
        host.output(sum);
        host.output(starts.length);
        host.output(log.length);
        break;
      }
    }
  }

  while (starts.length > 0) rollbackOne();
  log.length = 0;

  let count = 0;
  for (let a = 0; a < 8; a++) {
    if (isOpen[a]) {
      host.output(a);
      host.output(bal[a]);
      count++;
    }
  }
  host.output(count);
}

main();
