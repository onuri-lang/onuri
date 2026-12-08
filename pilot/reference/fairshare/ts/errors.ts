// The status codes of the task text, in the order the checks run.

export const OK = 0;
export const STOP = 1;
export const EARLY_TICK = 2;
export const BAD_ID = 3;
export const BAD_CLASS = 4;
export const BAD_WEIGHT = 5;
export const BAD_SIZE = 6;
export const TOO_MANY = 7;
export const UNKNOWN = 8;
export const NOT_ACTIVE = 9;
export const HOLD_STATE = 10;

/** A command failed with `code`: it outputs only that and changes nothing. */
export class Failed extends Error {
  code: number;
  constructor(code: number) {
    super(`status ${code}`);
    this.code = code;
  }
}
