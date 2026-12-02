// Refunds: money paid back on an issued invoice.

import { AccountBook } from "./accounts.ts";
import { BAD_ARG, check, CLOSED, TOO_MUCH } from "./errors.ts";
import { Invoice, Ledger } from "./invoices.ts";

/** The checks of a refund of `amount` on `inv`, after the invoice lookup. */
export function checkRefund(inv: Invoice, amount: number): void {
  check(amount > 0, BAD_ARG);
  check(amount <= inv.refundable(), TOO_MUCH);
}

/**
 * Records the refund; the checks have passed. A refund that empties the invoice gives the
 * credit it used back to its account.
 */
export function applyRefund(inv: Invoice, amount: number, accounts: AccountBook): void {
  inv.refunded += amount;
  if (inv.refunded === inv.total) accounts.lookup(inv.account).credit += inv.creditUsed;
}

/** REFUND: pays `amount` back on invoice `i`; what is still refundable. */
export function refund(ledger: Ledger, accounts: AccountBook, i: number, amount: number): number {
  const inv = ledger.get(i);
  checkRefund(inv, amount);
  applyRefund(inv, amount, accounts);
  return inv.refundable();
}

/** CREDIT: refunds `amount` of invoice `i` as credit; the account's credit. */
export function credit(ledger: Ledger, accounts: AccountBook, i: number, amount: number): number {
  const inv = ledger.get(i);
  const acc = accounts.lookup(inv.account);
  check(acc.open, CLOSED);
  checkRefund(inv, amount);
  acc.credit += amount;
  applyRefund(inv, amount, accounts);
  return acc.credit;
}
