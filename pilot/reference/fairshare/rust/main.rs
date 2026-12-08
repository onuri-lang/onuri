//! fairshare: reads commands, runs them on the shared link, then reports.

mod class;
mod commands;
mod error;
mod flow;
mod link;
mod reader;
mod report;
mod wide;

use commands::Shaper;
use reader::Reader;

fn main() {
    let mut shaper = Shaper::new();
    let mut reader = Reader::new();
    while !reader.done() {
        let stamped = match reader.command() {
            Ok(stamped) => stamped,
            Err(stop) => {
                host::output(stop.code());
                break;
            }
        };
        match shaper.run(stamped) {
            Ok(results) => {
                host::output(0);
                for v in results {
                    host::output(v);
                }
            }
            Err(status) => host::output(status.code()),
        }
    }
    shaper.run_out();
    for v in report::finish_ticks(shaper.flows()) {
        host::output(v);
    }
}
