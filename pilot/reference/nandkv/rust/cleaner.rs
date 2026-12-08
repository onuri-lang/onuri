//! Cleaning by lookahead, within each command's action budget.
//!
//! Cleaning starts when the free slots would not cover the writes of the next few commands plus
//! a page of reserve. A page whose records are all dead is erased first (no copies). Otherwise a
//! victim is chosen: the page with the fewest needed records, ties going to the page whose
//! needed records live longest. Its needed records are copied off one action at a time, across
//! commands if need be, and then it is erased. Wear is kept by erasing an empty page at the
//! lowest count, or by making a cold page the victim when nothing else may be erased.

use std::cmp::Reverse;

use crate::device::{Device, Stuck};
use crate::lifetimes::INF;
use crate::output::Action;

/// Commands whose writes are looked ahead when deciding to clean.
const LOOK: u32 = 3;
/// The most cleaning decisions made for one command.
const GUARD: u32 = 64;

/// The next cleaning decision when no page is being cleaned.
enum Choice {
    /// Erase this page now.
    Erase(usize),
    /// Start cleaning this page.
    Victim(usize),
    /// Nothing to do before this command.
    Done,
}

impl Device {
    /// The chip actions before command `number`.
    pub(crate) fn clean(&mut self, number: u32) -> Result<Vec<Action>, Stuck> {
        let mut actions = Vec::new();
        let mut guard = 0;
        while actions.len() < self.geometry.budget && guard < GUARD {
            guard += 1;
            match self.victim {
                None => match self.choose(number)? {
                    Choice::Erase(page) => actions.push(self.erase(page)),
                    Choice::Victim(page) => self.victim = Some(page),
                    Choice::Done => break,
                },
                Some(victim) => match self.clean_victim(victim)? {
                    Some(action) => actions.push(action),
                    None => break,
                },
            }
        }
        Ok(actions)
    }

    /// The free slots outside the victim.
    fn free_slots(&self) -> usize {
        (0..self.chip.pages())
            .filter(|&p| Some(p) != self.victim)
            .map(|p| self.chip.free_slots(p))
            .sum()
    }

    /// The page's records that must survive its erase.
    fn needed_records(&self, page: usize) -> Vec<u32> {
        self.chip
            .records(page)
            .filter(|&record| self.needed(record, page))
            .collect()
    }

    /// An empty page at the lowest erase count whose erase keeps the wear gap.
    fn spare_low_page(&self) -> Option<usize> {
        let lowest = self.chip.lowest_count();
        self.empty_pages(None)
            .into_iter()
            .find(|&p| self.chip.erase_count(p) == lowest && self.can_erase(p))
    }

    /// Decides what to do when no page is being cleaned.
    fn choose(&self, number: u32) -> Result<Choice, Stuck> {
        let wanted = self.chip.slots_per_page() + self.lifetimes.writes_from(number, LOOK);
        if self.free_slots() >= wanted {
            return Ok(Choice::Done);
        }
        let pages = 0..self.chip.pages();

        // A page with nothing needed costs one ERASE.
        let dead = pages
            .clone()
            .filter(|&p| !self.chip.is_empty(p) && self.needed_records(p).is_empty())
            .filter(|&p| self.can_erase(p))
            .min_by_key(|&p| (self.chip.erase_count(p), p));
        if let Some(page) = dead {
            return Ok(Choice::Erase(page));
        }

        // Wear ahead: at the largest gap, raise an empty page at the lowest count.
        if self.chip.gap() >= self.geometry.max_gap {
            if let Some(page) = self.spare_low_page() {
                return Ok(Choice::Erase(page));
            }
        }

        let victim = pages
            .clone()
            .filter(|&p| !self.chip.is_empty(p) && self.can_erase(p))
            .min_by_key(|&p| self.victim_rank(p));
        if let Some(page) = victim {
            return Ok(Choice::Victim(page));
        }

        // Nothing may be erased: raise the lowest count, by an empty page or a cold victim.
        if let Some(page) = self.spare_low_page() {
            return Ok(Choice::Erase(page));
        }
        let lowest = self.chip.lowest_count();
        pages
            .clone()
            .find(|&p| self.chip.erase_count(p) == lowest && !self.chip.is_empty(p))
            .map(Choice::Victim)
            .ok_or(Stuck)
    }

    /// Victims rank by fewest needed records, then by the longest-lived of them (copying those
    /// is not wasted), then by erase count and page.
    fn victim_rank(&self, page: usize) -> (usize, Reverse<u32>, u32, usize) {
        let live = self.needed_records(page);
        let soonest = live
            .iter()
            .map(|&record| self.lifetimes.death(record))
            .min()
            .unwrap_or(INF);
        (
            live.len(),
            Reverse(soonest),
            self.chip.erase_count(page),
            page,
        )
    }

    /// One step of cleaning the victim: copy off its longest-lived needed record, or erase it.
    /// `None` when the victim cannot be erased yet and is given up for now.
    fn clean_victim(&mut self, victim: usize) -> Result<Option<Action>, Stuck> {
        let longest = self
            .needed_records(victim)
            .into_iter()
            .min_by_key(|&record| Reverse((self.lifetimes.death(record), record)));
        if let Some(record) = longest {
            let from = self.chip.find_in(victim, record).ok_or(Stuck)?;
            let to = self.place(record, Some(victim))?;
            return Ok(Some(Action::Move { from, to }));
        }
        if !self.can_erase(victim) {
            if let Some(page) = self.spare_low_page() {
                return Ok(Some(self.erase(page)));
            }
            self.victim = None;
            return Ok(None);
        }
        self.victim = None;
        Ok(Some(self.erase(victim)))
    }
}
