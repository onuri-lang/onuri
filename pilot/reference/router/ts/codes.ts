// Status codes and verdicts, as the task text numbers them, the router's limits, and the
// prefix arithmetic every module uses.
//
// Commands answer with a status word first. Codes 1-6 are command errors, 7 and 8 stop the
// program, and 10-16 are the verdicts of a packet that was received (0: forwarded).

export const OK = 0;

// Command errors.
export const BAD_IF = 1;
export const IF_DOWN = 2;
export const BAD_ARG = 3;
export const EXISTS = 4;
export const NOT_FOUND = 5;
export const FULL = 6;

// Errors that stop the program.
export const TRUNCATED = 7;
export const BAD_OPCODE = 8;

// Packet verdicts.
export const FORWARDED = 0;
export const LOCAL = 10;
export const BAD_CHECKSUM = 11;
export const TTL_EXCEEDED = 12;
export const NO_ROUTE = 13;
export const NO_NEIGHBOUR = 14;
export const TOO_BIG = 15;
export const DENIED = 16;

// Addresses and limits.
export const BROADCAST = 0xffffffff;
export const INTERFACES = 4;
export const MAX_ROUTES = 8;
export const MAX_RULES = 6;
export const MAX_NEIGHBOURS = 4;
export const NEIGHBOUR_LIFETIME = 30;
export const MAX_TICK = 1000;
export const MIN_MTU = 68;
export const MAX_MTU = 65535;
export const MAX_TTL = 255;
export const MAX_LEN = 65535;

/** A command failed with `code`; it changed nothing. */
export class CommandError extends Error {
  code: number;
  constructor(code: number) {
    super(`command error ${code}`);
    this.code = code;
  }
}

/** The input cannot be read any further (TRUNCATED or BAD_OPCODE). */
export class Stop extends Error {
  code: number;
  constructor(code: number) {
    super(`stop ${code}`);
    this.code = code;
  }
}

/** The netmask of a prefix of `length` bits (0 to 32), as an unsigned number. */
export function mask(length: number): number {
  if (length === 0) return 0;
  return (0xffffffff << (32 - length)) >>> 0;
}

/** Whether `prefix/length` is a prefix the router accepts: no bits outside the mask. */
export function validPrefix(prefix: number, length: number): boolean {
  if (length > 32) return false;
  return (prefix & ~mask(length)) >>> 0 === 0;
}

/** Whether `address` lies inside `prefix/length`. */
export function covers(prefix: number, length: number, address: number): boolean {
  return (address & mask(length)) >>> 0 === prefix;
}
