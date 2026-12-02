// Status codes of the task text, and the two errors that carry them.

export const BAD_CONN = 1;
export const NOT_OPEN = 2;
export const IS_OPEN = 3;
export const BAD_ARG = 4;
export const CLOSING = 5;
export const FULL = 6;
export const DUPLICATE = 7;
export const STALE = 8;
export const TRUNCATED = 9;
export const BAD_OPCODE = 10;

/** An event failed: it outputs only this code. */
export class EventError extends Error {
  code: number;
  constructor(code: number) {
    super(`status ${code}`);
    this.code = code;
  }
}

/** The input cannot be read further: TRUNCATED or BAD_OPCODE. */
export class Stop extends Error {
  code: number;
  constructor(code: number) {
    super(`stop ${code}`);
    this.code = code;
  }
}
