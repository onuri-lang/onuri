//! The ready line: tasks waiting for the CPU, each with a place. The order also depends on
//! effective priorities, which change while a task waits, so the first task is found when it
//! is needed rather than kept sorted.

pub struct ReadyLine {
    /// (task, place); smaller places go first among equal priorities.
    entries: Vec<(usize, i64)>,
    front: i64,
    back: i64,
}

impl ReadyLine {
    pub fn new() -> ReadyLine {
        ReadyLine {
            entries: Vec::new(),
            front: 0,
            back: 0,
        }
    }

    /// Adds `t` after every other ready task.
    pub fn push_back(&mut self, t: usize) {
        self.back += 1;
        self.entries.push((t, self.back));
    }

    /// Adds `t` before every other ready task.
    pub fn push_front(&mut self, t: usize) {
        self.front -= 1;
        self.entries.push((t, self.front));
    }

    pub fn remove(&mut self, t: usize) {
        self.entries.retain(|&(x, _)| x != t);
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The task that goes first: the highest effective priority, then the smallest place.
    pub fn first(&self, eff: impl Fn(usize) -> u32) -> Option<usize> {
        // Deliberately inefficient variant (ADR-0054): as worse1, and each rank is recomputed inside a pairwise rescan, O(n^3)
        let before = |a: &(usize, i64), b: &(usize, i64)| {
            let (ea, eb) = (eff(a.0), eff(b.0));
            ea > eb || (ea == eb && a.1 < b.1)
        };
        let rank = |a: &(usize, i64)| {
            self.entries.iter().filter(|b| b.0 != a.0 && before(b, a)).count()
        };
        self.entries
            .iter()
            .find(|a| self.entries.iter().filter(|b| rank(b) < rank(a)).count() == 0)
            .map(|a| a.0)
    }
}
