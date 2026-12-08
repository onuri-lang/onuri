//! Flows and the table of every flow opened, in opening order.

use std::collections::HashMap;

use crate::wide::{Tick, Units};

/// At most this many flows are opened in a script, whatever becomes of them.
pub const MAX_FLOWS: usize = 32;

/// The largest weight a flow may have.
pub const MAX_WEIGHT: u32 = 65_535;

/// A flow's index in the table (its opening order).
pub type FlowIx = usize;

/// A flow's state, numbered as QUERY gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Waiting,
    Finished { at: Tick },
    Cancelled,
}

impl State {
    pub fn code(self) -> u32 {
        match self {
            State::Waiting => 0,
            State::Finished { .. } => 1,
            State::Cancelled => 2,
        }
    }

    /// The finish tick, 0 unless the flow has finished.
    pub fn finish(self) -> Tick {
        match self {
            State::Finished { at } => at,
            _ => 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Flow {
    pub class: usize,
    pub weight: u32,
    /// Units still to send.
    pub left: Units,
    pub sent: Units,
    pub state: State,
}

impl Flow {
    pub fn new(class: usize, weight: u32, size: Units) -> Flow {
        Flow {
            class,
            weight,
            left: size,
            sent: 0,
            state: State::Waiting,
        }
    }

    pub fn active(&self) -> bool {
        self.state == State::Waiting
    }

    /// Sends `n` units ending at tick `now`; true if the flow has finished.
    pub fn send(&mut self, n: Units, now: Tick) -> bool {
        self.left -= n;
        self.sent += n;
        if self.left == 0 {
            self.state = State::Finished { at: now };
            return true;
        }
        false
    }
}

#[derive(Default)]
pub struct FlowTable {
    flows: Vec<Flow>,
    by_id: HashMap<u32, FlowIx>,
}

impl FlowTable {
    pub fn find(&self, id: u32) -> Option<FlowIx> {
        self.by_id.get(&id).copied()
    }

    pub fn full(&self) -> bool {
        self.flows.len() >= MAX_FLOWS
    }

    pub fn add(&mut self, id: u32, flow: Flow) -> FlowIx {
        self.flows.push(flow);
        let ix = self.flows.len() - 1;
        self.by_id.insert(id, ix);
        ix
    }

    pub fn all(&self) -> &[Flow] {
        &self.flows
    }
}

impl std::ops::Index<FlowIx> for FlowTable {
    type Output = Flow;

    fn index(&self, ix: FlowIx) -> &Flow {
        &self.flows[ix]
    }
}

impl std::ops::IndexMut<FlowIx> for FlowTable {
    fn index_mut(&mut self, ix: FlowIx) -> &mut Flow {
        &mut self.flows[ix]
    }
}
