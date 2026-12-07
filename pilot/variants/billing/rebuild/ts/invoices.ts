// Invoices: what a period costs, and the invoices issued for it.
//
// Invoice numbers are global: 1, 2, ... in the order BILL issues them, whatever the account.
// An invoice never changes after it is issued, except for its refunded part (refunds.ts).

import { Account } from "./accounts.ts";
import { check, FULL, NO_INVOICE } from "./errors.ts";
import { PlanBook, roundCents } from "./plans.ts";
import { Period } from "./usage.ts";

export const MAX_INVOICES = 24;
export const STATEMENT_LINES = 3;

/**
 * What the account's current period costs so far, in cents.
 *
 * The plan's fee for the whole period, plus the usage charge of every unit recorded in it
 * (each tier's line rounded on its own).
 */
export function periodAmount(account: Account, plans: PlanBook): number {
  if (account.period.hasChanges()) return proratedAmount(account.period, plans);
  const plan = plans.lookup(account.plan);
  return plan.periodFee() + plan.usageCharge(account.period.units());
}

/**
 * The amount of a period with plan changes: each part's daily fees and tier lines on its own
 * plan, summed in milli-cents and rounded once.
 */
export function proratedAmount(period: Period, plans: PlanBook): number {
  let millicents = 0;
  for (const part of period.parts()) {
    const plan = plans.lookup(part.plan);
    millicents += plan.daily * part.days * 1000;
    for (const line of plan.lines(part.units)) millicents += line;
  }
  return roundCents(millicents);
}

/** One issued invoice. `refunded` grows with every refund, up to `total`. */
export class Invoice {
  number: number;
  account: number;
  total: number;
  refunded = 0;
  creditUsed: number;

  constructor(number: number, account: number, total: number, creditUsed: number) {
    this.number = number;
    this.account = account;
    this.total = total;
    this.creditUsed = creditUsed;
  }

  /** What may still be refunded. */
  refundable(): number {
    return this.total - this.refunded;
  }
}

/** Every invoice issued so far, numbered from 1 in the order of issue. */
export class Ledger {
  invoices = new Map<number, Invoice>();

  /** How many invoices have been issued. */
  count(): number {
    return this.invoices.size;
  }

  /**
   * Deliberately inefficient variant (ADR-0054): the invoice map is rebuilt from the old one,
   * every entry re-inserted, after every command.
   */
  rebuild(): void {
    const fresh = new Map<number, Invoice>();
    for (const [number, inv] of this.invoices) fresh.set(number, inv);
    this.invoices = fresh;
  }

  /** FULL if every invoice number has been used. */
  checkRoom(): void {
    check(this.invoices.size < MAX_INVOICES, FULL);
  }

  /** Issues the next invoice; the checks have passed. */
  issue(account: number, total: number, creditUsed: number): Invoice {
    const inv = new Invoice(this.invoices.size + 1, account, total, creditUsed);
    this.invoices.set(inv.number, inv);
    return inv;
  }

  /** Invoice `i`: NO_INVOICE if it has not been issued. */
  get(i: number): Invoice {
    const inv = this.invoices.get(i);
    check(inv !== undefined, NO_INVOICE);
    return inv as Invoice;
  }

  /** The invoices of account `a`, oldest first. */
  ofAccount(a: number): Invoice[] {
    return [...this.invoices.values()]
      .sort((x, y) => x.number - y.number)
      .filter((inv) => inv.account === a);
  }

  /** The sum of the totals of account `a`'s invoices. */
  billed(a: number): number {
    let total = 0;
    for (const inv of this.ofAccount(a)) total += inv.total;
    return total;
  }

  /** The sum of what was refunded on account `a`'s invoices. */
  refunded(a: number): number {
    let total = 0;
    for (const inv of this.ofAccount(a)) total += inv.refunded;
    return total;
  }

  /** STATEMENT: the invoice count, then [number, refundable] of the last 3, newest first. */
  statement(a: number): number[] {
    const mine = this.ofAccount(a);
    const out = [mine.length];
    const last = mine.slice(Math.max(0, mine.length - STATEMENT_LINES)).reverse();
    for (const inv of last) {
      out.push(inv.number);
      out.push(inv.refundable());
    }
    return out;
  }
}
