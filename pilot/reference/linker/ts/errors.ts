// The error codes of the task text.

export const BAD_DIRECTIVE = 1;
export const TRUNCATED = 2;
export const BAD_OPERAND = 3;
export const NO_OBJECT = 4;
export const WRONG_SECTION = 5;
export const DUPLICATE = 6;
export const UNDEFINED = 7;
export const TOO_BIG = 8;
export const OVERFLOW = 9;

export type LinkError = [number, number];

/** A reading error: the only error reported, with the directive's position. */
export class Stop extends Error {
  code: number;
  pos: number;
  constructor(code: number, pos: number) {
    super(`stop ${code} at ${pos}`);
    this.code = code;
    this.pos = pos;
  }
}
