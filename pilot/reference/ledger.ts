const ACCOUNTS = 8;
const CAP = 1_000_000;
const LOG_CAP = 16;
const MAX_DEPTH = 4;

const BAD_ACCOUNT = 1, FUNDS = 2, LIMIT = 3, NESTING = 4, LOG_FULL = 5, NOT_EMPTY = 6;
const SAME_ACCOUNT = 7;

const ARITY: Record<number, number> = {
  1: 1, 2: 2, 3: 2, 4: 3, 5: 1, 6: 0, 7: 0, 8: 0, 9: 1, 10: 1, 11: 0,
};

class Failed {
  code: number;
  constructor(code: number) {
    this.code = code;
  }
}

interface Entry {
  account: number;
  wasOpen: boolean;
  oldBalance: number;
}

class Bank {
  open: boolean[] = new Array(ACCOUNTS).fill(false);
  balance: number[] = new Array(ACCOUNTS).fill(0);
  log: Entry[] = [];
  marks: number[] = []; // log length at each open transaction's BEGIN

  account(a: number): number {
    if (a < ACCOUNTS && this.open[a]) return a;
    throw new Failed(BAD_ACCOUNT);
  }

  need(n: number): void {
    if (this.marks.length > 0 && this.log.length + n > LOG_CAP) throw new Failed(LOG_FULL);
  }

  set(a: number, open: boolean, balance: number): void {
    if (this.marks.length > 0) {
      this.log.push({ account: a, wasOpen: this.open[a], oldBalance: this.balance[a] });
    }
    this.open[a] = open;
    this.balance[a] = balance;
  }

  openAccount(a: number): void {
    if (a >= ACCOUNTS || this.open[a]) throw new Failed(BAD_ACCOUNT);
    this.need(1);
    this.set(a, true, 0);
  }

  deposit(a: number, x: number): void {
    a = this.account(a);
    if (this.balance[a] + x > CAP) throw new Failed(LIMIT);
    this.need(1);
    this.set(a, true, this.balance[a] + x);
  }

  withdraw(a: number, x: number): void {
    a = this.account(a);
    if (x > this.balance[a]) throw new Failed(FUNDS);
    this.need(1);
    this.set(a, true, this.balance[a] - x);
  }

  transfer(a: number, b: number, x: number): void {
    a = this.account(a);
    b = this.account(b);
    if (a === b) throw new Failed(SAME_ACCOUNT);
    if (x > this.balance[a]) throw new Failed(FUNDS);
    if (this.balance[b] + x > CAP) throw new Failed(LIMIT);
    this.need(2);
    this.set(a, true, this.balance[a] - x);
    this.set(b, true, this.balance[b] + x);
  }

  closeAccount(a: number): void {
    a = this.account(a);
    if (this.balance[a] !== 0) throw new Failed(NOT_EMPTY);
    this.need(1);
    this.set(a, false, 0);
  }

  begin(): void {
    if (this.marks.length === MAX_DEPTH) throw new Failed(NESTING);
    this.marks.push(this.log.length);
  }

  commit(): void {
    if (this.marks.length === 0) throw new Failed(NESTING);
    this.marks.pop();
    if (this.marks.length === 0) this.log = [];
  }

  rollback(): void {
    if (this.marks.length === 0) throw new Failed(NESTING);
    const mark = this.marks.pop() as number;
    while (this.log.length > mark) {
      const e = this.log.pop() as Entry;
      this.open[e.account] = e.wasOpen;
      this.balance[e.account] = e.oldBalance;
    }
  }

  fee(x: number): number {
    const charged: number[] = [];
    for (let a = 0; a < ACCOUNTS; a++) {
      if (this.open[a] && this.balance[a] >= x) charged.push(a);
    }
    this.need(charged.length);
    for (const a of charged) this.set(a, true, this.balance[a] - x);
    return charged.length;
  }

  total(): number {
    let s = 0;
    for (let a = 0; a < ACCOUNTS; a++) if (this.open[a]) s += this.balance[a];
    return s;
  }

  // Runs one operation; returns the values to output after the 0.
  apply(op: number, args: number[]): number[] {
    switch (op) {
      case 1: this.openAccount(args[0]); break;
      case 2: this.deposit(args[0], args[1]); break;
      case 3: this.withdraw(args[0], args[1]); break;
      case 4: this.transfer(args[0], args[1], args[2]); break;
      case 5: this.closeAccount(args[0]); break;
      case 6: this.begin(); break;
      case 7: this.commit(); break;
      case 8: this.rollback(); break;
      case 9: return [this.balance[this.account(args[0])]];
      case 10: return [this.fee(args[0])];
      default: return [this.total(), this.marks.length, this.log.length];
    }
    return [];
  }
}

function main(): void {
  const input: number[] = [];
  for (let i = 0; i < host.input_len(); i++) input.push(host.input(i));
  const bank = new Bank();
  let i = 0;
  while (i < input.length) {
    const op = input[i];
    const n = ARITY[op];
    if (n === undefined || i + n >= input.length) {
      host.output(8);
      break;
    }
    try {
      const extra = bank.apply(op, input.slice(i + 1, i + 1 + n));
      host.output(0);
      for (const v of extra) host.output(v);
    } catch (e) {
      if (!(e instanceof Failed)) throw e;
      host.output(e.code);
    }
    i += 1 + n;
  }
  while (bank.marks.length > 0) bank.rollback();
  let count = 0;
  for (let a = 0; a < ACCOUNTS; a++) {
    if (bank.open[a]) {
      host.output(a);
      host.output(bank.balance[a]);
      count++;
    }
  }
  host.output(count);
}

main();
