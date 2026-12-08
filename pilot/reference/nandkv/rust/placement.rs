//! Placement by expiry: a record goes to the open page whose records die closest to it, so
//! that pages tend to die whole. A fresh page is opened only when no open page is close and a
//! spare empty page stays in reserve.

use crate::device::{Device, Stuck};
use crate::lifetimes::INF;

/// An expiry distance (in commands) under which a record joins an open page.
const NEAR: i64 = 8;
/// Expiries are compared capped here, so "needed to the end" stays a finite distance.
const CAP: u32 = 1_000_000;

impl Device {
    /// When all of the page's records are dead: the latest death among them. Asked only of
    /// pages that hold a record.
    fn expiry(&self, page: usize) -> u32 {
        self.chip
            .records(page)
            .map(|record| self.lifetimes.death(record))
            .max()
            .unwrap_or(INF)
    }

    /// How far apart the page's expiry and a death after command `death` are.
    fn distance(&self, page: usize, death: u32) -> i64 {
        (i64::from(self.expiry(page).min(CAP)) - i64::from(death.min(CAP))).abs()
    }

    /// The empty pages, apart from `excluded` and the victim.
    pub(crate) fn empty_pages(&self, excluded: Option<usize>) -> Vec<usize> {
        (0..self.chip.pages())
            .filter(|&p| self.chip.is_empty(p) && Some(p) != excluded && Some(p) != self.victim)
            .collect()
    }

    /// The page for a record that dies after command `death`, never `excluded` or the victim.
    fn destination(&self, death: u32, excluded: Option<usize>) -> Result<usize, Stuck> {
        let open: Vec<usize> = (0..self.chip.pages())
            .filter(|&p| self.chip.is_open(p) && Some(p) != excluded && Some(p) != self.victim)
            .collect();
        let empty = self.empty_pages(excluded);
        let closest = open.iter().copied().min_by_key(|&p| {
            let fill = self.chip.fill(p) as i64;
            (self.distance(p, death), -fill, p)
        });
        if let Some(best) = closest {
            if self.distance(best, death) <= NEAR || empty.len() < 2 {
                return Ok(best);
            }
        }
        let fresh = empty
            .iter()
            .copied()
            .min_by_key(|&p| (self.chip.erase_count(p), p));
        fresh.or(closest).ok_or(Stuck)
    }

    /// Writes record `number` where its expiry puts it (never on `excluded`); returns the
    /// address.
    pub(crate) fn place(&mut self, number: u32, excluded: Option<usize>) -> Result<usize, Stuck> {
        let page = self.destination(self.lifetimes.death(number), excluded)?;
        Ok(self.chip.write(page, number))
    }
}
