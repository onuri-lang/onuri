//! Deliberately inefficient variant (ADR-0054): turn by turn up to each command's tick; whole passes only in the final run-on after the last command.
//!
//! The link: runs the classes tick by tick as the text states, but applies every whole pass
//! through the serving line in which no flow finishes at once.

use crate::class::{CLASSES, Class};
use crate::flow::FlowTable;
use crate::wide::{Tick, Units};

#[derive(Debug, Default)]
pub struct Link {
    /// The first tick not yet run.
    pub now: Tick,
    pub held: bool,
    pub classes: [Class; CLASSES],
}

impl Link {
    /// The lowest-numbered class with a flow to serve.
    fn serving(&self) -> Option<usize> {
        (0..CLASSES).find(|&c| self.classes[c].busy())
    }

    /// Runs every tick below `until`, or with `None` until nothing is left to send.
    pub fn run_to(&mut self, until: Option<Tick>, flows: &mut FlowTable) {
        let end = until.unwrap_or(Tick::MAX);
        while self.now < end && !self.held {
            let Some(c) = self.serving() else {
                break;
            };
            let turn = match self.classes[c].turn() {
                Some(turn) => turn,
                None => {
                    // Deliberately inefficient variant (ADR-0054): whole passes only after the
                    // last command.
                    if until.is_none() {
                        self.whole_passes(c, until, flows);
                    }
                    if self.now >= end {
                        return;
                    }
                    self.classes[c].take_turn(flows)
                }
            };
            let flow = &mut flows[turn.flow];
            let n = turn.budget.min(flow.left).min(end - self.now);
            self.now += n;
            let class = &mut self.classes[c];
            if flow.send(n, self.now) {
                class.set_turn(None);
            } else if n == turn.budget {
                class.end_turn();
            } else {
                class.set_turn(Some(crate::class::Turn {
                    flow: turn.flow,
                    budget: turn.budget - n,
                }));
            }
        }
        if let Some(t) = until {
            self.now = self.now.max(t);
        }
    }

    /// At a turn boundary of class `c`: every flow of its line takes a whole turn `k` times
    /// over, as long as none finishes in it and the last ends by `until`. The line is in the
    /// same order afterwards.
    fn whole_passes(&mut self, c: usize, until: Option<Tick>, flows: &mut FlowTable) {
        let line: Vec<usize> = self.classes[c].line().collect();
        let total: Units = line.iter().map(|&f| flows[f].weight as Units).sum();
        let mut k = line
            .iter()
            .map(|&f| (flows[f].left - 1) / flows[f].weight as Units)
            .min()
            .unwrap_or(0);
        if let Some(t) = until {
            k = k.min((t - self.now) / total);
        }
        if k == 0 {
            return;
        }
        for &f in &line {
            let n = k * flows[f].weight as Units;
            flows[f].left -= n;
            flows[f].sent += n;
        }
        self.now += k * total;
    }
}
