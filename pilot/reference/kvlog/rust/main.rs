//! kvlog: a log-structured key-value store on a simulated flash device.
//!
//! The program reads a script of commands, runs each against the store and writes the
//! words of every result.

mod batch;
mod commands;
mod compact;
mod crc;
mod device;
mod error;
mod gen;
mod ops;
mod reader;
mod record;
mod recover;
mod segment;
mod store;
mod superblock;

use commands::Machine;
use reader::Reader;

fn main() {
    let mut reader = Reader::new();
    let mut machine = Machine::new();
    loop {
        match reader.next_command() {
            Ok(None) => break,
            Ok(Some(cmd)) => {
                for word in machine.run(&cmd) {
                    host::output(word);
                }
            }
            Err(stop) => {
                host::output(stop.code());
                break;
            }
        }
    }
}
