//! The six commands, each checked in the text's order of errors.

use crate::class::CLASSES;
use crate::error::Failure;
use crate::flow::{Flow, FlowIx, FlowTable, MAX_WEIGHT, State};
use crate::link::Link;
use crate::reader::{Command, Stamped};
use crate::wide::{self, MAX_SIZE_HI, Units};

/// The link and its flows, driven by the script.
#[derive(Default)]
pub struct Shaper {
    link: Link,
    flows: FlowTable,
    /// The tick of the last command that was not refused for its tick.
    last: u32,
}

fn check_weight(weight: u32) -> Result<(), Failure> {
    if weight == 0 || weight > MAX_WEIGHT {
        return Err(Failure::BadWeight);
    }
    Ok(())
}

impl Shaper {
    pub fn new() -> Shaper {
        Shaper::default()
    }

    pub fn flows(&self) -> &FlowTable {
        &self.flows
    }

    /// Runs one command: its results after status 0, or why it failed.
    pub fn run(&mut self, stamped: Stamped) -> Result<Vec<u32>, Failure> {
        if stamped.tick < self.last {
            return Err(Failure::EarlyTick);
        }
        self.last = stamped.tick;
        self.link.run_to(Some(stamped.tick as u64), &mut self.flows);
        match stamped.command {
            Command::Open {
                id,
                class,
                weight,
                size_hi,
                size,
            } => self.open(id, class, weight, size_hi, size),
            Command::Cancel { id } => self.cancel(id),
            Command::Weight { id, weight } => self.weight(id, weight),
            Command::Hold => self.hold(true),
            Command::Release => self.hold(false),
            Command::Query { id } => self.query(id),
        }
    }

    /// After the last command: the link runs on until nothing is left to send.
    pub fn run_out(&mut self) {
        self.link.run_to(None, &mut self.flows);
    }

    fn find(&self, id: u32) -> Result<FlowIx, Failure> {
        self.flows.find(id).ok_or(Failure::Unknown)
    }

    /// A flow that has neither finished nor been cancelled.
    fn find_active(&self, id: u32) -> Result<FlowIx, Failure> {
        let f = self.find(id)?;
        if !self.flows[f].active() {
            return Err(Failure::NotActive);
        }
        Ok(f)
    }

    fn open(
        &mut self,
        id: u32,
        class: u32,
        weight: u32,
        size_hi: u32,
        size: Units,
    ) -> Result<Vec<u32>, Failure> {
        if id == 0 || self.flows.find(id).is_some() {
            return Err(Failure::BadId);
        }
        if class as usize >= CLASSES {
            return Err(Failure::BadClass);
        }
        check_weight(weight)?;
        if size == 0 || size_hi > MAX_SIZE_HI {
            return Err(Failure::BadSize);
        }
        if self.flows.full() {
            return Err(Failure::TooMany);
        }
        let class = class as usize;
        let f = self.flows.add(id, Flow::new(class, weight, size));
        self.link.classes[class].join(f);
        Ok(Vec::new())
    }

    fn cancel(&mut self, id: u32) -> Result<Vec<u32>, Failure> {
        let f = self.find_active(id)?;
        let flow = &mut self.flows[f];
        self.link.classes[flow.class].remove(f);
        flow.state = State::Cancelled;
        Ok(wide::split(flow.sent).to_vec())
    }

    fn weight(&mut self, id: u32, weight: u32) -> Result<Vec<u32>, Failure> {
        let f = self.find_active(id)?;
        check_weight(weight)?;
        self.flows[f].weight = weight;
        Ok(Vec::new())
    }

    fn hold(&mut self, hold: bool) -> Result<Vec<u32>, Failure> {
        if self.link.held == hold {
            return Err(Failure::HoldState);
        }
        self.link.held = hold;
        Ok(Vec::new())
    }

    fn query(&self, id: u32) -> Result<Vec<u32>, Failure> {
        let flow = &self.flows[self.find(id)?];
        let mut out = vec![flow.state.code()];
        out.extend(wide::split(flow.sent));
        out.extend(wide::split(flow.state.finish()));
        Ok(out)
    }
}
