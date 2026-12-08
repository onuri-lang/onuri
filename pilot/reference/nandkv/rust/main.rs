//! nandkv: keeps a key-value store with snapshots on a simulated flash chip.
//!
//! The program reads the whole script first, works out how long every record stays needed,
//! and then runs the commands one by one: before each command it may clean the chip (copy the
//! needed records off a page and erase it), then it writes the command's record, if any, on the
//! page whose records expire closest to it, and reports the actions and the result.

mod chip;
mod cleaner;
mod command;
mod device;
mod lifetimes;
mod needed;
mod output;
mod placement;
mod store;

use device::Device;

fn main() {
    let words = command::read_input();
    let script = command::parse(&words);
    let mut device = Device::new(script.geometry, &script.commands);
    for (index, &command) in script.commands.iter().enumerate() {
        let number = index as u32 + 1;
        match device.step(number, command) {
            Ok(step) => output::write_step(&step),
            // This design found no valid next step: stop reporting.
            Err(_) => return,
        }
    }
}
