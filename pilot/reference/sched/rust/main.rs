//! sched: reads commands, runs them on the simulated scheduler, then reports.

mod commands;
mod error;
mod log;
mod mutex;
mod reader;
mod ready;
mod sched;
mod semaphore;
mod task;

use reader::Reader;
use sched::Scheduler;

fn main() {
    let mut s = Scheduler::new();
    let mut reader = Reader::new();
    while !reader.done() {
        let cmd = match reader.command() {
            Ok(cmd) => cmd,
            Err(stop) => {
                host::output(stop.code());
                break;
            }
        };
        match commands::run(&mut s, cmd) {
            Ok(results) => {
                host::output(0);
                host::output(s.log.words().len() as u32);
                for &v in s.log.words() {
                    host::output(v);
                }
                for v in results {
                    host::output(v);
                }
            }
            Err(f) => {
                host::output(f.code());
                for v in f.words() {
                    host::output(v);
                }
            }
        }
    }
    for v in s.totals() {
        host::output(v);
    }
}
