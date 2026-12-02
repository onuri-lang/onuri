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

/** The current billing period of one account: its records, in day order. */
export class Period {
  records: UsageRecord[] = [];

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
}
