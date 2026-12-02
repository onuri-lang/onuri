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
        let mut best: Option<(usize, u32, i64)> = None;
        for &(t, place) in &self.entries {
            let p = eff(t);
            let better = match best {
                None => true,
                Some((_, bp, bplace)) => p > bp || (p == bp && place < bplace),
            };
            if better {
                best = Some((t, p, place));
            }
        }
        best.map(|(t, _, _)| t)
    }
}
