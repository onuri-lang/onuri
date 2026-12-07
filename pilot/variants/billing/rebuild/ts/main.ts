// billing: reads commands, runs them, then reports every account.
//
// The input is a list of u32 words: commands, each an opcode and its operands (reader.ts).
// Every command outputs its status (0, or an error code from errors.ts) and, if it succeeded,
// its results. A cut-off command or an unknown opcode stops the reading.
//
// Modules:
//   plans.ts     rate plans: daily fee, three usage tiers, the usage charge
//   accounts.ts  customer accounts and the plan each one is on
//   usage.ts     the usage records of an account's current billing period
//   invoices.ts  what a period costs, and the issued invoices
//   refunds.ts   money paid back on an invoice
//   commands.ts  one function per command, with its checks

import { Billing, run } from "./commands.ts";
import { BillingError, Stop } from "./errors.ts";
import { Reader } from "./reader.ts";

/** The end of the output: the invoice count, then six words per account. */
function report(b: Billing): void {
  host.output(b.ledger.count());
  for (const a of b.accounts.numbers()) {
    const acc = b.accounts.lookup(a);
    host.output(a);
    host.output(acc.open ? 1 : 0);
    host.output(acc.plan);
    host.output(b.ledger.ofAccount(a).length);
    host.output(b.ledger.billed(a));
    host.output(b.ledger.refunded(a));
  }
}

function main(): void {
  const b = new Billing();
  const rd = new Reader();
  while (!rd.done()) {
    let op: number;
    let args: number[];
    try {
      [op, args] = rd.command();
    } catch (e) {
      if (!(e instanceof Stop)) throw e;
      host.output(e.code);
      break;
    }
    let results: number[];
    try {
      results = run(b, op, args);
    } catch (e) {
      if (!(e instanceof BillingError)) throw e;
      b.ledger.rebuild();
      host.output(e.code);
      continue;
    }
    b.ledger.rebuild();
    host.output(0);
    for (const v of results) host.output(v);
  }
  report(b);
}

main();
