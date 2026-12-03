// The status codes of the task text, and the exceptions that carry them.

export const OK = 0;
export const BAD_OPCODE = 1;
export const TRUNCATED = 2;
export const BAD_ARG = 3;
export const NO_DEVICE = 4;
export const DOWN = 5;
export const NOT_FOUND = 6;
export const FULL = 7;
export const NOSPACE = 8;
export const CRASHED = 9;
export const CORRUPT = 10;
export const UP = 11;

/** A command failed a check: it outputs its code, then `words` (only BATCH has any). */
export class Failed extends Error {
  code: number;
  words: number[];
  constructor(code: number, words: number[] = []) {
    super(`status ${code}`);
    this.code = code;
    this.words = words;
  }
}

/** The input cannot be read on (1 or 2): the program ends after the status. */
export class Stop extends Error {
  code: number;
  constructor(code: number) {
    super(`stop ${code}`);
    this.code = code;
  }
}

/** A write or erase found the write budget spent. */
export class Crash extends Error {
  constructor() {
    super("crashed");
  }
}
