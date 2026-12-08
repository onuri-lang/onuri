//! The simulated flash chip: pages, slots, erase counts and chip actions (chip.py).

pub const VALUE: u64 = 0;
pub const DELETE: u64 = 1;
pub const NO_SLOT: u64 = 4294967295;

/// A record (kind, key, num).
pub type Rec = (u64, u64, u64);

pub struct Chip {
    pub pages: u64,
    pub slots: u64,
    pub wear_gap: u64,
    pub max_actions: u64,
    pub records: Vec<Vec<Option<Rec>>>,
    pub fill: Vec<u64>,
    pub erases: Vec<u64>,
    /// (1, src, dst) or (2, page)
    pub actions: Vec<Vec<u64>>,
}

impl Chip {
    pub fn new(pages: u64, slots: u64, wear_gap: u64, max_actions: u64) -> Chip {
        let mut records = Vec::new();
        for _ in 0..pages {
            records.push(vec![None; slots as usize]);
        }
        Chip {
            pages,
            slots,
            wear_gap,
            max_actions,
            records,
            fill: vec![0; pages as usize],
            erases: vec![0; pages as usize],
            actions: Vec::new(),
        }
    }

    pub fn begin_command(&mut self) {
        self.actions = Vec::new();
    }

    /// A page whose next slot may be written; the fullest such page is preferred.
    pub fn writable_page(&self, exclude: Option<u64>) -> Option<u64> {
        let mut best: Option<u64> = None;
        for p in 0..self.pages {
            if Some(p) == exclude || self.fill[p as usize] >= self.slots {
                continue;
            }
            match best {
                None => best = Some(p),
                Some(b) => {
                    if self.fill[p as usize] > self.fill[b as usize] {
                        best = Some(p);
                    }
                }
            }
        }
        best
    }

    pub fn free_total(&self, exclude: Option<u64>) -> u64 {
        let mut s = 0;
        for p in 0..self.pages {
            if Some(p) != exclude {
                s += self.slots - self.fill[p as usize];
            }
        }
        s
    }

    /// Write a record into the next slot of a page (a write, not a chip action).
    pub fn place(&mut self, page: u64, record: Rec) -> u64 {
        let j = self.fill[page as usize];
        self.records[page as usize][j as usize] = Some(record);
        self.fill[page as usize] += 1;
        page * self.slots + j
    }

    pub fn move_rec(&mut self, src_addr: u64, dst_page: u64) -> u64 {
        let (src_page, src_j) = (src_addr / self.slots, src_addr % self.slots);
        let rec = self.records[src_page as usize][src_j as usize];
        // Python passes None on if the slot is empty; place stores it as is.
        let j = self.fill[dst_page as usize];
        self.records[dst_page as usize][j as usize] = rec;
        self.fill[dst_page as usize] += 1;
        let dst = dst_page * self.slots + j;
        self.actions.push(vec![1, src_addr, dst]);
        dst
    }

    pub fn erase(&mut self, page: u64) {
        self.records[page as usize] = vec![None; self.slots as usize];
        self.fill[page as usize] = 0;
        self.erases[page as usize] += 1;
        self.actions.push(vec![2, page]);
    }

    pub fn wear_gap_now(&self) -> u64 {
        // max() of an empty list raises in Python.
        self.erases.iter().max().unwrap() - self.erases.iter().min().unwrap()
    }

    pub fn wear_ok_after_erase(&self, page: u64) -> bool {
        let mut counts = self.erases.clone();
        counts[page as usize] += 1;
        counts.iter().max().unwrap() - counts.iter().min().unwrap() <= self.wear_gap
    }

    pub fn find(&self, record: Rec) -> Option<u64> {
        for p in 0..self.pages {
            for j in 0..self.fill[p as usize] {
                if self.records[p as usize][j as usize] == Some(record) {
                    return Some(p * self.slots + j);
                }
            }
        }
        None
    }
}
