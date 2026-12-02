// Customer accounts: which plan each one is on, and its current period.

import { BAD_ACCOUNT, check, CLOSED, EXISTS, NO_ACCOUNT, PENDING } from "./errors.ts";
import { Period } from "./usage.ts";

export const ACCOUNT_COUNT = 8;

/** One customer account. A closed account keeps its number and its invoices. */
export class Account {
  number: number;
  plan: number;
  open = true;
  credit = 0;
  period: Period;

  constructor(number: number, plan: number) {
    this.number = number;
    this.plan = plan;
    this.period = new Period(plan);
  }

  /** Starts a new, empty period on the same plan (after BILL). */
  startPeriod(): void {
    this.period = new Period(this.plan);
  }

  /** Moves the account to plan `p` from `day` on; the checks have passed. */
  changePlan(day: number, p: number): void {
    this.period.addChange(day, p);
    this.plan = p;
  }

  /**
   * Whether this account keeps plan `p` from being defined again: it is on it, or a part of
   * its current period is.
   */
  usesPlan(p: number): boolean {
    if (!this.open) return false;
    return this.plan === p || this.period.parts().some((part) => part.plan === p);
  }
}

/** Every account that was ever opened, by number. */
export class AccountBook {
  accounts = new Map<number, Account>();

  /** BAD_ACCOUNT unless `a` is an account number. */
  static checkNumber(a: number): void {
    check(a >= 1 && a <= ACCOUNT_COUNT, BAD_ACCOUNT);
  }

  /** The checks of OPEN for its account: a number never used before. */
  checkFree(a: number): void {
    AccountBook.checkNumber(a);
    check(!this.accounts.has(a), EXISTS);
  }

  /** The open account `a`: BAD_ACCOUNT, NO_ACCOUNT or CLOSED otherwise. */
  get(a: number): Account {
    AccountBook.checkNumber(a);
    const acc = this.accounts.get(a);
    check(acc !== undefined, NO_ACCOUNT);
    check(acc!.open, CLOSED);
    return acc!;
  }

  /** Account `a`, open or closed, which must exist. */
  lookup(a: number): Account {
    return this.accounts.get(a)!;
  }

  /** Opens account `a` on `plan`; the checks have passed. */
  open(a: number, plan: number): void {
    this.accounts.set(a, new Account(a, plan));
  }

  /** Closes account `a`: PENDING if its period holds records. */
  close(a: number): void {
    const acc = this.get(a);
    check(acc.period.isEmpty(), PENDING);
    acc.open = false;
  }

  /** Whether an open account keeps plan `p` from being defined again. */
  planInUse(p: number): boolean {
    for (const acc of this.accounts.values()) {
      if (acc.usesPlan(p)) return true;
    }
    return false;
  }

  /** The numbers of every account ever opened, in order. */
  numbers(): number[] {
    return [...this.accounts.keys()].sort((x, y) => x - y);
  }
}
