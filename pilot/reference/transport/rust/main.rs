//! transport: runs the event script with one async task per open connection, then closes
//! what is open and reports the totals.

mod conn;
mod error;
mod exec;
mod link;
mod mailbox;
mod net;
mod reader;
mod receiver;
mod sender;
mod seq;
mod timer;

use net::Net;
use reader::Reader;

fn main() {
    let mut net = Net::new();
    let mut reader = Reader::new();
    while !reader.done() {
        let ev = match reader.event() {
            Ok(ev) => ev,
            Err(stop) => {
                host::output(stop.code());
                break;
            }
        };
        match net.run(ev) {
            Ok(results) => {
                host::output(0);
                for v in results {
                    host::output(v);
                }
            }
            Err(e) => host::output(e.code()),
        }
    }
    for v in net.finish() {
        host::output(v);
    }
}
