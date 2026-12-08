//! The device: the chip together with the store, the records and the plan, running one
//! command at a time.

use crate::chip::Chip;
use crate::command::{Command, Geometry};
use crate::lifetimes::Lifetimes;
use crate::output::Action;
use crate::store::{Kind, Record, Records, Store};

/// This design found no valid next step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stuck;

/// A command's result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// The address of a slot: the written record, or the record that answers a GET or READ.
    Slot(usize),
    /// No record written, or the key is not there.
    Missing,
    /// SNAP and FREE answer nothing.
    Silent,
}

/// What one command did: its chip actions, then its result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub actions: Vec<Action>,
    pub answer: Answer,
}

#[derive(Debug, Clone)]
pub struct Device {
    pub(crate) geometry: Geometry,
    pub(crate) chip: Chip,
    pub(crate) records: Records,
    pub(crate) store: Store,
    pub(crate) lifetimes: Lifetimes,
    /// The page being cleaned, across commands until it is erased (or given up).
    pub(crate) victim: Option<usize>,
}

impl Device {
    pub fn new(geometry: Geometry, commands: &[Command]) -> Self {
        Device {
            geometry,
            chip: Chip::new(geometry.pages, geometry.slots),
            records: Records::new(commands.len()),
            store: Store::default(),
            lifetimes: Lifetimes::new(commands),
            victim: None,
        }
    }

    /// Runs command `number`: cleaning first, then the command itself.
    pub fn step(&mut self, number: u32, command: Command) -> Result<Step, Stuck> {
        let actions = self.clean(number)?;
        let answer = match command {
            Command::Put { key } => self.write_record(number, key, Kind::Value)?,
            Command::Del { key } => {
                if self.key_on_chip(key) {
                    self.write_record(number, key, Kind::Delete)?
                } else {
                    Answer::Missing
                }
            }
            Command::Get { key } => self.locate(self.store.current(key))?,
            Command::Read { snap, key } => self.locate(self.store.in_snapshot(snap, key))?,
            Command::Snap | Command::Free { .. } => Answer::Silent,
        };
        self.store.apply(number, command);
        Ok(Step { actions, answer })
    }

    /// Writes the command's own record where its expiry puts it.
    fn write_record(&mut self, number: u32, key: u32, kind: Kind) -> Result<Answer, Stuck> {
        self.records.add(number, Record { key, kind });
        let address = self.place(number, None)?;
        Ok(Answer::Slot(address))
    }

    /// Does any record of the key lie on the chip?
    fn key_on_chip(&self, key: u32) -> bool {
        self.chip
            .occupied()
            .any(|(_, record)| self.records.key(record) == key)
    }

    /// The slot holding the wanted version, if there is one.
    fn locate(&self, wanted: Option<u32>) -> Result<Answer, Stuck> {
        match wanted {
            None => Ok(Answer::Missing),
            Some(version) => self.chip.find(version).map(Answer::Slot).ok_or(Stuck),
        }
    }

    pub(crate) fn erase(&mut self, page: usize) -> Action {
        self.chip.erase(page);
        Action::Erase { page }
    }

    pub(crate) fn can_erase(&self, page: usize) -> bool {
        self.chip.can_erase(page, self.geometry.max_gap)
    }
}
