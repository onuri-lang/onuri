// Rate plans: a daily fee and three usage tiers with prices in milli-cents per unit.
//
// Example: a plan with b1 = 50, b2 = 1000 and prices 1250, 750, 125. Of 104 units, 50 are in
// tier 1 (62500 milli-cents, a line of 63 cents) and 54 in tier 2 (40500 milli-cents, a line
// of 41 cents): the usage charge is 104 cents. Fees and charges are in cents; only the lines
// are computed in milli-cents, and each line is rounded to cents on its own.
//
// The limits (fee, prices, units) keep every amount, also in milli-cents, below 2**32.

import { BAD_ARG, BAD_PLAN, check, NO_PLAN } from "./errors.ts";

export const PLAN_COUNT = 4;
export const DAYS_PER_PERIOD = 30;
export const MAX_DAILY_FEE = 10000; // cents
export const MAX_PRICE = 10000; // milli-cents per unit
export const MAX_PRICED_UNITS = 12000; // the most units PRICE accepts
export const TIERS = 3;

/** Milli-cents to cents, half a cent rounding up. */
export function roundCents(millicents: number): number {
  return Math.floor((millicents + 500) / 1000);
}

/**
 * One rate plan.
 *
 * Of `u` units, the first `b1` are in tier 1, the units after them up to the `b2`-th in
 * tier 2, and the rest in tier 3. Each tier has its own price.
 */
export class Plan {
  daily: number;
  b1: number;
  b2: number;
  rates: number[];

  constructor(daily: number, b1: number, b2: number, rates: number[]) {
    this.daily = daily;
    this.b1 = b1;
    this.b2 = b2;
    this.rates = rates.slice();
  }

  /** The fixed part of a period's amount, in cents. */
  periodFee(): number {
    return this.daily * DAYS_PER_PERIOD;
  }

  /** How many of `units` fall in each tier. */
  tierUnits(units: number): number[] {
    const first = Math.min(units, this.b1);
    const second = Math.min(units, this.b2) - first;
    const third = units - Math.min(units, this.b2);
    return [first, second, third];
  }

  /** The usage charge of `units`, one line per tier, in milli-cents. */
  lines(units: number): number[] {
    const split = this.tierUnits(units);
    const out: number[] = [];
    for (let t = 0; t < TIERS; t++) out.push(split[t] * this.rates[t]);
    return out;
  }

  /** The usage charge of `units` in cents: each tier's line rounded on its own. */
  usageCharge(units: number): number {
    let total = 0;
    for (const line of this.lines(units)) total += roundCents(line);
    return total;
  }
}

/** The plans defined so far, by number. */
export class PlanBook {
  plans = new Map<number, Plan>();

  /** BAD_PLAN unless `p` is a plan number. */
  static checkNumber(p: number): void {
    check(p >= 1 && p <= PLAN_COUNT, BAD_PLAN);
  }

  /** Plan `p`: BAD_PLAN or NO_PLAN if there is none. */
  get(p: number): Plan {
    PlanBook.checkNumber(p);
    const plan = this.plans.get(p);
    check(plan !== undefined, NO_PLAN);
    return plan!;
  }

  /** Plan `p`, which must exist (an account is on it). */
  lookup(p: number): Plan {
    return this.plans.get(p)!;
  }

  /** BAD_ARG unless the fee, the bounds and the prices are within the limits. */
  static validate(daily: number, b1: number, b2: number, rates: number[]): void {
    check(daily <= MAX_DAILY_FEE, BAD_ARG);
    check(b1 <= b2, BAD_ARG);
    for (const r of rates) check(r <= MAX_PRICE, BAD_ARG);
  }

  /** Defines plan `p`, replacing an older definition. */
  define(p: number, daily: number, b1: number, b2: number, rates: number[]): void {
    this.plans.set(p, new Plan(daily, b1, b2, rates));
  }
}
