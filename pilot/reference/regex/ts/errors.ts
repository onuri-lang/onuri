// Syntax error codes of the task text, and the error that carries one with its position.

export const UNMATCHED_PAREN = 1;
export const UNCLOSED_GROUP = 2;
export const NOTHING_TO_REPEAT = 3;
export const BAD_REPEAT = 4;
export const REPEAT_ORDER = 5;
export const UNCLOSED_CLASS = 6;
export const BAD_RANGE = 7;
export const BAD_ESCAPE = 8;
export const BAD_BACKREF = 9;
export const TOO_MANY_GROUPS = 10;
export const BAD_GROUP = 11;

/** A syntax error: its code and the pattern position the text gives for it. */
export class RegexError extends Error {
  code: number;
  pos: number;
  constructor(code: number, pos: number) {
    super(`error ${code} at ${pos}`);
    this.code = code;
    this.pos = pos;
  }
}
