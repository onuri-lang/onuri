//! router: reads commands, runs them, then reports the counters of every interface.
//!
//! The package:
//! - `codes`: status codes, verdicts, limits, prefix arithmetic;
//! - `reader`: splits the input words into commands;
//! - `router`: the router's state and the dispatch of every command;
//! - `interfaces`: interfaces, their counters, which addresses are the router's own;
//! - `routes`: the routing table and longest-prefix match;
//! - `neighbours`: the neighbour cache and its clock;
//! - `forwarding`: the path of a packet through the router;
//! - `acl`: the access list.

mod acl;
mod codes;
mod forwarding;
mod interfaces;
mod neighbours;
mod reader;
mod router;
mod routes;

use reader::Reader;
use router::Router;

fn main() {
    let mut router = Router::new();
    let mut reader = Reader::new();
    while !reader.done() {
        match reader.command() {
            Ok(cmd) => {
                for w in router.run(&cmd) {
                    host::output(w);
                }
            }
            Err(stop) => {
                // A cut-off command or an unknown opcode ends the run; the report follows.
                host::output(stop.code());
                break;
            }
        }
    }
    for w in router.report() {
        host::output(w);
    }
}
