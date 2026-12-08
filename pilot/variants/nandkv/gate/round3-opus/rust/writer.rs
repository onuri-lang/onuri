// writer.py
use crate::host;

pub const NONE: i64 = 4294967295;

// A word that is None or outside u32 panics, as the Python host's u32 check fails.
pub fn emit(per_cmd: &Vec<Vec<Option<i64>>>) {
    for words in per_cmd {
        for &w in words {
            let w = w.expect("output(None)");
            if w < 0 || w > 4294967295 {
                panic!("output out of range");
            }
            host::output(w as u32);
        }
    }
}
