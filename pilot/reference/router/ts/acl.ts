// The access list: an ordered list of rules, checked on every packet after its checksum.
//
// A rule matches a packet whose source lies in `src/srcLen` and whose destination lies in
// `dst/dstLen`. The first rule that matches decides; a packet no rule matches is permitted.

import { BAD_ARG, CommandError, covers, FULL, MAX_RULES, validPrefix } from "./codes.ts";

export const PERMIT = 1;
export const DENY = 0;

export class Rule {
  action: number;
  src: number;
  srcLen: number;
  dst: number;
  dstLen: number;

  constructor(action: number, src: number, srcLen: number, dst: number, dstLen: number) {
    this.action = action;
    this.src = src;
    this.srcLen = srcLen;
    this.dst = dst;
    this.dstLen = dstLen;
  }

  matches(src: number, dst: number): boolean {
    return covers(this.src, this.srcLen, src) && covers(this.dst, this.dstLen, dst);
  }
}

export class AccessList {
  rules: Rule[] = [];

  /** ACL: checks in the order of the text, then appends the rule. */
  add(action: number, src: number, srcLen: number, dst: number, dstLen: number): void {
    if (action > PERMIT) throw new CommandError(BAD_ARG);
    if (!validPrefix(src, srcLen) || !validPrefix(dst, dstLen)) {
      throw new CommandError(BAD_ARG);
    }
    if (this.rules.length === MAX_RULES) throw new CommandError(FULL);
    this.rules.push(new Rule(action, src, srcLen, dst, dstLen));
  }

  /** Whether a packet from `src` to `dst` may pass: the first matching rule decides. */
  permits(src: number, dst: number): boolean {
    const rule = this.rules.find((r) => r.matches(src, dst));
    return rule === undefined || rule.action === PERMIT;
  }
}
