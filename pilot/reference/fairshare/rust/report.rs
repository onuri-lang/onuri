//! The final report: each flow's finish tick, in opening order.

use crate::flow::{FlowTable, State};
use crate::wide::{self, NEVER};

pub fn finish_ticks(flows: &FlowTable) -> Vec<u32> {
    let mut out = Vec::new();
    for flow in flows.all() {
        match flow.state {
            State::Finished { at } => out.extend(wide::split(at)),
            State::Waiting | State::Cancelled => out.extend(NEVER),
        }
    }
    out
}
