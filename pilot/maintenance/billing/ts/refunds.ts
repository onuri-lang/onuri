// Refunds: money paid back on an issued invoice.

import { BAD_ARG, check, TOO_MUCH } from "./errors.ts";
import { Invoice, Ledger } from "./invoices.ts";

/** The checks of a refund of `amount` on `inv`, after the invoice lookup. */
export function checkRefund(inv: Invoice, amount: number): void {
  check(amount > 0, BAD_ARG);
  check(amount <= inv.refundable(), TOO_MUCH);
}

/** Records the refund; the checks have passed. */
export function applyRefund(inv: Invoice, amount: number): void {
  inv.refunded += amount;
}

/** REFUND: pays `amount` back on invoice `i`; what is still refundable. */
export function refund(ledger: Ledger, i: number, amount: number): number {
  const inv = ledger.get(i);
  checkRefund(inv, amount);
  applyRefund(inv, amount);
  return inv.refundable();
}
