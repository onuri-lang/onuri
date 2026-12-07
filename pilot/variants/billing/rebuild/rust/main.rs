//! billing: reads commands, runs them, then reports every account.
//!
//! The input is a list of `u32` words: commands, each an opcode and its operands (`reader`).
//! Every command outputs its status (0, or an error code from `error`) and, if it succeeded,
//! its results. A cut-off command or an unknown opcode stops the reading.
//!
//! Modules:
//! - `plans`: rate plans: daily fee, three usage tiers, the usage charge
//! - `accounts`: customer accounts and the plan each one is on
//! - `usage`: the usage records of an account's current billing period
//! - `invoices`: what a period costs, and the issued invoices
//! - `refunds`: money paid back on an invoice
//! - `commands`: one function per command, with its checks

mod accounts;
mod commands;
mod error;
mod invoices;
mod plans;
mod reader;
mod refunds;
mod usage;

use commands::Billing;
use reader::Reader;

/// The end of the output: the invoice count, then six words per account.
fn report(b: &Billing) {
    host::output(b.ledger.count());
    for a in b.accounts.numbers() {
        let acc = b.accounts.lookup(a);
        host::output(a);
        host::output(acc.open as u32);
        host::output(acc.plan);
        host::output(b.ledger.of_account(a).count() as u32);
        host::output(b.ledger.billed(a));
        host::output(b.ledger.refunded(a));
    }
}

fn main() {
    let mut b = Billing::new();
    let mut reader = Reader::new();
    while !reader.done() {
        let cmd = match reader.command() {
            Ok(cmd) => cmd,
            Err(stop) => {
                host::output(stop.code());
                break;
            }
        };
        let result = commands::run(&mut b, &cmd);
        b.ledger.rebuild();
        match result {
            Ok(results) => {
                host::output(0);
                for v in results {
                    host::output(v);
                }
            }
            Err(e) => host::output(e.code()),
        }
    }
    report(&b);
}
