//! Chip actions and the output words of each command.

use crate::device::{Answer, Step};
use crate::host;

/// The answer word for "no slot".
pub const NONE: u32 = u32::MAX;

/// One chip action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Copy the record in slot `from` into slot `to`.
    Move { from: usize, to: usize },
    /// Empty every slot of the page.
    Erase { page: usize },
}

impl Action {
    fn words(self) -> Vec<u32> {
        match self {
            Action::Move { from, to } => vec![1, from as u32, to as u32],
            Action::Erase { page } => vec![2, page as u32],
        }
    }
}

/// The words of one command: the action count, the actions, then the result, if any.
fn step_words(step: &Step) -> Vec<u32> {
    let mut words = vec![step.actions.len() as u32];
    for action in &step.actions {
        words.extend(action.words());
    }
    match step.answer {
        Answer::Slot(address) => words.push(address as u32),
        Answer::Missing => words.push(NONE),
        Answer::Silent => {}
    }
    words
}

pub fn write_step(step: &Step) {
    for word in step_words(step) {
        host::output(word);
    }
}
