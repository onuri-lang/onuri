// Error codes of the task text, and the two errors that carry them.

export const BAD_TABLE = 1;
export const NO_TABLE = 2;
export const EXISTS = 3;
export const BAD_ARG = 4;
export const DUPLICATE = 5;
export const NO_ROW = 6;
export const FULL = 7;
export const INDEX = 8;
export const TXN = 9;
export const TRUNCATED = 10;
export const BAD_OPCODE = 11;

/** A command failed: it outputs only this code and changes nothing. */
export class DbError extends Error {
  code: number;
  constructor(code: number) {
    super(`error ${code}`);
    this.code = code;
  }
}

/** The input cannot be read on (error 10 or 11): the program goes to its end. */
export class Stop extends Error {
  code: number;
  constructor(code: number) {
    super(`stop ${code}`);
    this.code = code;
  }
}
