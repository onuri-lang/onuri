//! nandkv, the Haiku re-gate program (round 3) ported to Rust (main.py): an iterative-deepening
//! search over MOVE/ERASE actions, run only when no slot is writable.
mod chip;
mod planner;
mod reader;
mod store;
mod writer;

use chip::{Chip, Rec, DELETE, NONE_ADDR, VALUE};
use planner::make_room;
use reader::{parse_commands, read_header, read_words, DEL, FREE, GET, PUT, READ, SNAP};
use store::Store;
use writer::Writer;

fn main() {
    let words = read_words();
    let (p, s, w, m) = read_header(&words);
    let mut chip = Chip::new(p, s, w, m);
    let mut store = Store::new();
    let mut writer = Writer::new();
    for (num, op, a, b) in parse_commands(&words) {
        if op == PUT {
            let actions = make_room(&mut chip, &store);
            let addr = chip.pick_write_address().unwrap();
            writer.emit(&actions, Some(addr));
            chip.write(addr, Rec { kind: VALUE, key: a.unwrap(), value: b, num });
            store.put(a.unwrap(), b.unwrap(), num);
        } else if op == DEL {
            if store.current.contains_key(&a.unwrap()) {
                let actions = make_room(&mut chip, &store);
                let addr = chip.pick_write_address().unwrap();
                writer.emit(&actions, Some(addr));
                chip.write(addr, Rec { kind: DELETE, key: a.unwrap(), value: None, num });
            } else {
                writer.emit(&[], Some(NONE_ADDR));
            }
            store.delete(a.unwrap());
        } else if op == GET {
            let cur = store.current.get(&a.unwrap());
            let addr = match cur {
                None => NONE_ADDR,
                Some(c) => chip.find(VALUE, a.unwrap(), c.1),
            };
            writer.emit(&[], Some(addr));
        } else if op == SNAP {
            store.snapshot();
            writer.emit(&[], None);
        } else if op == FREE {
            store.free(a.unwrap());
            writer.emit(&[], None);
        } else if op == READ {
            // store.snaps[a] raises KeyError for a snapshot that is not there
            let entry = store.snaps.get(&a.unwrap()).expect("KeyError").get(&b.unwrap());
            let addr = match entry {
                None => NONE_ADDR,
                Some(e) => chip.find(VALUE, b.unwrap(), e.1),
            };
            writer.emit(&[], Some(addr));
        }
    }
    writer.flush();
}
