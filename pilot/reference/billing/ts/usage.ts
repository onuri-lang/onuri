// Usage records: what an account used during its current billing period.

import { BAD_ARG, BAD_DAY, check, FULL } from "./errors.ts";
import { DAYS_PER_PERIOD } from "./plans.ts";

export const MAX_RECORDS = 12; // records per period
export const MAX_UNITS = 1000; // units per record

/** Units used on one day of the period. */
export class UsageRecord {
  day: number;
  units: number;

  constructor(day: number, units: number) {
    this.day = day;
    this.units = units;
  }
}

/** A move to another plan from `day` on. It is a record of the period, without units. */
export class PlanChange {
  day: number;
  plan: number;
  units = 0;

  constructor(day: number, plan: number) {
    this.day = day;
    this.plan = plan;
  }
}

/** A stretch of the period on one plan: its number of days and the units used in it. */
export class Part {
  plan: number;
  start: number;
  days = 0;
  units = 0;

  constructor(plan: number, start: number) {
    this.plan = plan;
    this.start = start;
  }
}

/**
 * The current billing period of one account: its records, in day order.
 *
 * `startPlan` is the plan the period started on; plan changes are records too.
 */
export class Period {
  startPlan: number;
  records: (UsageRecord | PlanChange)[] = [];

  constructor(startPlan: number) {
    this.startPlan = startPlan;
  }

  /** The day of the last record, or 0 for an empty period. */
  lastDay(): number {
    if (this.records.length === 0) return 0;
    return this.records[this.records.length - 1].day;
  }

  /** How many records the period holds (ACCOUNT outputs it). */
  recordCount(): number {
    return this.records.length;
  }

  /** Whether the period holds no record (CLOSE needs an empty one). */
  isEmpty(): boolean {
    return this.records.length === 0;
  }

  /** The units of every record of the period. */
  units(): number {
    let total = 0;
    for (const r of this.records) total += r.units;
    return total;
  }

  /** BAD_DAY unless a record may be made on `day`. */
  checkDay(day: number): void {
    check(day < DAYS_PER_PERIOD, BAD_DAY);
    check(day >= this.lastDay(), BAD_DAY);
  }

  /** FULL if the period holds as many records as it may. */
  checkRoom(): void {
    check(this.records.length < MAX_RECORDS, FULL);
  }

  /** The checks of USE, in order: the unit count, the day, the room. */
  checkUse(day: number, units: number): void {
    check(units >= 1 && units <= MAX_UNITS, BAD_ARG);
    this.checkDay(day);
    this.checkRoom();
  }

  /** Records `units` on `day`; the checks have passed. */
  add(day: number, units: number): void {
    this.records.push(new UsageRecord(day, units));
  }

  /** Records a move to `plan` from `day` on; the checks have passed. */
  addChange(day: number, plan: number): void {
    this.records.push(new PlanChange(day, plan));
  }

  /** Whether the plan changed during the period. */
  hasChanges(): boolean {
    return this.records.some((r) => r instanceof PlanChange);
  }

  /** The period cut at each plan change, with the units recorded in each part. */
  parts(): Part[] {
    const parts = [new Part(this.startPlan, 0)];
    for (const r of this.records) {
      if (r instanceof PlanChange) parts.push(new Part(r.plan, r.day));
      else parts[parts.length - 1].units += r.units;
    }
    for (let k = 0; k < parts.length; k++) {
      const end = k + 1 < parts.length ? parts[k + 1].start : DAYS_PER_PERIOD;
      parts[k].days = end - parts[k].start;
    }
    return parts;
  }
}
