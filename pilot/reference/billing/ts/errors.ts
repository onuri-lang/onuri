// Error codes of the billing program, and the two errors that carry them.
//
// A command that fails throws BillingError: it outputs only the code and changes nothing.
// Stop ends the reading of the input (a cut-off command or an unknown opcode).

export const BAD_PLAN = 1; // a plan number is not 1-4
export const BAD_ACCOUNT = 2; // an account number is not 1-8
export const EXISTS = 3; // OPEN of an account number that was opened before
export const NO_PLAN = 4; // the plan has not been defined
export const NO_ACCOUNT = 5; // the account has not been opened
export const CLOSED = 6; // the account is closed
export const BAD_ARG = 7; // an amount, price, fee, bound or unit count out of range
export const BAD_DAY = 8; // a day past the period, or before the last record's day
export const FULL = 9; // the period is full, or no invoice number is left
export const IN_USE = 10; // PLAN for a plan an open account is on
export const PENDING = 11; // CLOSE of an account whose period holds records
export const NO_INVOICE = 12; // the invoice number has not been issued
export const TOO_MUCH = 13; // a refund larger than what is refundable
export const TRUNCATED = 14; // the input ends inside a command
export const BAD_OPCODE = 15; // an opcode the program does not know

/** A command failed: it outputs only this code and changes nothing. */
export class BillingError extends Error {
  code: number;
  constructor(code: number) {
    super(`error ${code}`);
    this.code = code;
  }
}

/** The input cannot be read on (TRUNCATED or BAD_OPCODE): the program goes to its end. */
export class Stop extends Error {
  code: number;
  constructor(code: number) {
    super(`stop ${code}`);
    this.code = code;
  }
}

/** Throws BillingError(code) unless `condition` holds. */
export function check(condition: boolean, code: number): void {
  if (!condition) throw new BillingError(code);
}
