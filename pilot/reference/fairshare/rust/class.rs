//! A class: its line of waiting flows and the flow holding its turn, with its budget.

use std::collections::VecDeque;

use crate::flow::{FlowIx, FlowTable};
use crate::wide::Units;

/// The classes, served lowest number first.
pub const CLASSES: usize = 4;

/// A turn: the flow that holds it and the units it may still send in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turn {
    pub flow: FlowIx,
    pub budget: Units,
}

#[derive(Debug, Default)]
pub struct Class {
    line: VecDeque<FlowIx>,
    turn: Option<Turn>,
}

impl Class {
    /// Whether the class has a flow to serve.
    pub fn busy(&self) -> bool {
        self.turn.is_some() || !self.line.is_empty()
    }

    pub fn turn(&self) -> Option<Turn> {
        self.turn
    }

    pub fn set_turn(&mut self, turn: Option<Turn>) {
        self.turn = turn;
    }

    pub fn line(&self) -> impl Iterator<Item = FlowIx> + '_ {
        self.line.iter().copied()
    }

    /// A flow joins the back of the line.
    pub fn join(&mut self, flow: FlowIx) {
        self.line.push_back(flow);
    }

    /// The flow at the front of the line takes the turn, with its weight as budget.
    pub fn take_turn(&mut self, flows: &FlowTable) -> Turn {
        let flow = self.line.pop_front().expect("take_turn on an empty line");
        let turn = Turn {
            flow,
            budget: flows[flow].weight as Units,
        };
        self.turn = Some(turn);
        turn
    }

    /// The flow holding the turn gives it up and joins the back of the line.
    pub fn end_turn(&mut self) {
        if let Some(t) = self.turn.take() {
            self.line.push_back(t.flow);
        }
    }

    /// Takes `flow` out of the class, from the line or from holding the turn.
    pub fn remove(&mut self, flow: FlowIx) {
        if self.turn.is_some_and(|t| t.flow == flow) {
            self.turn = None;
        } else {
            self.line.retain(|&f| f != flow);
        }
    }
}
