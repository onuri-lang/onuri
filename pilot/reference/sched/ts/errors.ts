// The status codes of the task text, and the two errors that carry them.

export const BAD_TASK = 1;
export const LIVE = 2;
export const NOT_LIVE = 3;
export const BAD_ARG = 4;
export const IDLE = 5;
export const NO_SEM = 6;
export const SEM_EXISTS = 7;
export const RELOCK = 8;
export const NOT_OWNER = 9;
export const OVERFLOW = 10;
export const DEADLOCK = 11;
export const TRUNCATED = 12;
export const BAD_OPCODE = 13;

/** A command failed: it outputs its code, then `words` (only DEADLOCK has any). */
export class Failed extends Error {
  code: number;
  words: number[];
  constructor(code: number, words: number[] = []) {
    super(`status ${code}`);
    this.code = code;
    this.words = words;
  }
}

/** The input cannot be read on (12 or 13): the program goes to its end. */
export class Stop extends Error {
  code: number;
  constructor(code: number) {
    super(`stop ${code}`);
    this.code = code;
  }
}
