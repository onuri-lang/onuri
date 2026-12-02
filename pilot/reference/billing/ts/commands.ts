// One function per command: the checks in the documented order, then the change or the query.
// Each returns the words to output after the status 0. A failed check throws BillingError
// before anything has changed, so a failed command never leaves a half-made change behind.
//
// "The account's checks" are BAD_ACCOUNT, NO_ACCOUNT and CLOSED, in that order
// (AccountBook.get).

import { AccountBook } from "./accounts.ts";
import { BAD_ARG, check, IN_USE } from "./errors.ts";
import { Ledger, periodAmount } from "./invoices.ts";
import { MAX_PRICED_UNITS, PlanBook } from "./plans.ts";
import * as reader from "./reader.ts";
import * as refunds from "./refunds.ts";

/** Everything the commands work on. */
export class Billing {
  plans = new PlanBook();
  accounts = new AccountBook();
  ledger = new Ledger();
}

/**
 * PLAN p daily b1 b2 r1 r2 r3: defines or redefines plan `p`.
 *
 * Checks, in order: BAD_PLAN, IN_USE (an open account is on the plan), BAD_ARG.
 */
function plan(b: Billing, x: number[]): number[] {
  const [p, daily, b1, b2, r1, r2, r3] = x;
  PlanBook.checkNumber(p);
  check(!b.accounts.planInUse(p), IN_USE);
  const rates = [r1, r2, r3];
  PlanBook.validate(daily, b1, b2, rates);
  b.plans.define(p, daily, b1, b2, rates);
  return [];
}

/**
 * OPEN a p: opens account `a` on plan `p`, with an empty period.
 *
 * Checks, in order: BAD_ACCOUNT, EXISTS, BAD_PLAN, NO_PLAN.
 */
function openAccount(b: Billing, x: number[]): number[] {
  const [a, p] = x;
  b.accounts.checkFree(a);
  b.plans.get(p);
  b.accounts.open(a, p);
  return [];
}

/**
 * CLOSE a: the account keeps its number and its invoices.
 *
 * Checks, in order: BAD_ACCOUNT, NO_ACCOUNT, CLOSED, PENDING.
 */
function close(b: Billing, x: number[]): number[] {
  b.accounts.close(x[0]);
  return [];
}

/**
 * USE a day units: one usage record; outputs the units of the period.
 *
 * Checks, in order: the account's, BAD_ARG (units), BAD_DAY, FULL.
 */
function use(b: Billing, x: number[]): number[] {
  const [a, day, units] = x;
  const acc = b.accounts.get(a);
  acc.period.checkUse(day, units);
  acc.period.add(day, units);
  return [acc.period.units()];
}

/**
 * QUOTE a: what BILL would charge now. Changes nothing.
 *
 * Checks: the account's.
 */
function quote(b: Billing, x: number[]): number[] {
  const acc = b.accounts.get(x[0]);
  const amount = periodAmount(acc, b.plans);
  return [amount - Math.min(acc.credit, amount)];
}

/**
 * BILL a: issues the invoice for the period and starts a new one on the same plan.
 *
 * Checks, in order: the account's, FULL (no invoice number left).
 * Outputs the invoice number and its total.
 */
function bill(b: Billing, x: number[]): number[] {
  const a = x[0];
  const acc = b.accounts.get(a);
  b.ledger.checkRoom();
  const amount = periodAmount(acc, b.plans);
  const used = Math.min(acc.credit, amount);
  acc.credit -= used;
  const inv = b.ledger.issue(a, amount - used, used);
  acc.startPeriod();
  return [inv.number, inv.total];
}

/**
 * REFUND i amount: pays money back on invoice `i`.
 *
 * Checks, in order: NO_INVOICE, BAD_ARG (amount 0), TOO_MUCH.
 * Outputs what is still refundable.
 */
function refund(b: Billing, x: number[]): number[] {
  return [refunds.refund(b.ledger, b.accounts, x[0], x[1])];
}

/**
 * INVOICE i: its account, total and refunded part.
 *
 * Checks: NO_INVOICE.
 */
function invoice(b: Billing, x: number[]): number[] {
  const inv = b.ledger.get(x[0]);
  return [inv.account, inv.total, inv.refunded];
}

/**
 * ACCOUNT a: plan, records, units, invoice count, sum of totals.
 *
 * Checks: the account's.
 */
function account(b: Billing, x: number[]): number[] {
  const a = x[0];
  const acc = b.accounts.get(a);
  return [
    acc.plan,
    acc.period.recordCount(),
    acc.period.units(),
    b.ledger.ofAccount(a).length,
    b.ledger.billed(a),
  ];
}

/**
 * PRICE p units: the usage charge alone, without the daily fee.
 *
 * Checks, in order: BAD_PLAN, NO_PLAN, BAD_ARG (more units than PRICE accepts).
 */
function price(b: Billing, x: number[]): number[] {
  const [p, units] = x;
  const pl = b.plans.get(p);
  check(units <= MAX_PRICED_UNITS, BAD_ARG);
  return [pl.usageCharge(units)];
}

/**
 * STATEMENT a: the account's invoice count and its last invoices.
 *
 * Checks: the account's.
 */
function statement(b: Billing, x: number[]): number[] {
  b.accounts.get(x[0]);
  return b.ledger.statement(x[0]);
}

/**
 * CHANGE a p day: moves the account to plan `p` from `day` of its period.
 *
 * Checks, in order: the account's, BAD_PLAN, NO_PLAN, BAD_ARG (already on the plan),
 * BAD_DAY, FULL.
 */
function change(b: Billing, x: number[]): number[] {
  const [a, p, day] = x;
  const acc = b.accounts.get(a);
  b.plans.get(p);
  check(acc.plan !== p, BAD_ARG);
  acc.period.checkDay(day);
  acc.period.checkRoom();
  acc.changePlan(day, p);
  return [];
}

/**
 * CREDIT i amount: a refund paid as credit to the invoice's account.
 *
 * Checks, in order: NO_INVOICE, CLOSED, BAD_ARG (amount 0), TOO_MUCH.
 */
function credit(b: Billing, x: number[]): number[] {
  return [refunds.credit(b.ledger, b.accounts, x[0], x[1])];
}

type Handler = (b: Billing, x: number[]) => number[];

const HANDLERS = new Map<number, Handler>([
  [reader.PLAN, plan],
  [reader.OPEN, openAccount],
  [reader.CLOSE, close],
  [reader.USE, use],
  [reader.QUOTE, quote],
  [reader.BILL, bill],
  [reader.REFUND, refund],
  [reader.INVOICE, invoice],
  [reader.ACCOUNT, account],
  [reader.PRICE, price],
  [reader.STATEMENT, statement],
  [reader.CHANGE, change],
  [reader.CREDIT, credit],
]);

/** Runs one command; throws BillingError if a check fails. */
export function run(b: Billing, op: number, args: number[]): number[] {
  return HANDLERS.get(op)!(b, args);
}
