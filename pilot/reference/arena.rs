const CELLS: usize = 64;
const SLOTS: usize = 16;

#[derive(Clone, Copy)]
enum Error {
    NoSlot = 1,
    NoSpace = 2,
    BadHandle = 3,
    BadOffset = 4,
    BadSize = 5,
}

/// The results of a successful operation (at most three numbers), without the heap.
struct Values {
    v: [u32; 3],
    n: usize,
}

impl Values {
    fn none() -> Self {
        Values { v: [0; 3], n: 0 }
    }
    fn one(a: u32) -> Self {
        Values { v: [a, 0, 0], n: 1 }
    }
    fn three(a: u32, b: u32, c: u32) -> Self {
        Values { v: [a, b, c], n: 3 }
    }
}

#[derive(Clone, Copy, Default)]
struct Slot {
    used: bool,
    start: usize,
    size: usize,
    generation: u32,
}

struct Arena {
    cells: [u32; CELLS],
    slots: [Slot; SLOTS],
}

impl Arena {
    fn new() -> Self {
        Arena {
            cells: [0; CELLS],
            slots: [Slot::default(); SLOTS],
        }
    }

    fn taken(&self) -> [bool; CELLS] {
        let mut t = [false; CELLS];
        for s in self.slots.iter().filter(|s| s.used) {
            for c in &mut t[s.start..s.start + s.size] {
                *c = true;
            }
        }
        t
    }

    fn first_fit(&self, n: usize) -> Result<usize, Error> {
        let t = self.taken();
        (0..=CELLS - n)
            .find(|&a| t[a..a + n].iter().all(|&x| !x))
            .ok_or(Error::NoSpace)
    }

    fn slot(&self, h: u32) -> Result<usize, Error> {
        let s = (h % SLOTS as u32) as usize;
        let slot = &self.slots[s];
        if slot.used && slot.generation == h / SLOTS as u32 {
            Ok(s)
        } else {
            Err(Error::BadHandle)
        }
    }

    fn check_size(n: u32) -> Result<usize, Error> {
        if (1..=CELLS as u32).contains(&n) {
            Ok(n as usize)
        } else {
            Err(Error::BadSize)
        }
    }

    fn cell(&self, h: u32, off: u32) -> Result<usize, Error> {
        let s = &self.slots[self.slot(h)?];
        if off as usize >= s.size {
            return Err(Error::BadOffset);
        }
        Ok(s.start + off as usize)
    }

    fn alloc(&mut self, n: u32) -> Result<Values, Error> {
        let n = Self::check_size(n)?;
        let s = self.slots.iter().position(|s| !s.used).ok_or(Error::NoSlot)?;
        let a = self.first_fit(n)?;
        self.cells[a..a + n].fill(0);
        let slot = &mut self.slots[s];
        slot.used = true;
        slot.start = a;
        slot.size = n;
        Ok(Values::one(s as u32 + SLOTS as u32 * slot.generation))
    }

    fn free(&mut self, h: u32) -> Result<Values, Error> {
        let s = self.slot(h)?;
        self.slots[s].used = false;
        self.slots[s].generation += 1;
        Ok(Values::none())
    }

    fn compact(&mut self) -> Result<Values, Error> {
        let mut next = 0;
        // Move blocks in order of their start addresses.
        loop {
            let lowest = (0..SLOTS)
                .filter(|&s| self.slots[s].used && self.slots[s].start >= next)
                .min_by_key(|&s| self.slots[s].start);
            let Some(s) = lowest else { break };
            let Slot { start, size, .. } = self.slots[s];
            self.cells.copy_within(start..start + size, next);
            self.slots[s].start = next;
            next += size;
        }
        Ok(Values::one(self.stats()[2]))
    }

    fn stats(&self) -> [u32; 3] {
        let (mut used, mut runs, mut best, mut cur) = (0, 0, 0, 0);
        for x in self.taken() {
            if x {
                used += 1;
                cur = 0;
            } else {
                if cur == 0 {
                    runs += 1;
                }
                cur += 1;
                best = best.max(cur);
            }
        }
        [used, runs, best]
    }

    fn resize(&mut self, h: u32, n: u32) -> Result<Values, Error> {
        let s = self.slot(h)?;
        let n = Self::check_size(n)?;
        let Slot { start: a, size: old, .. } = self.slots[s];
        if n <= old {
            self.slots[s].size = n;
            return Ok(Values::one(a as u32));
        }
        let t = self.taken();
        if a + n <= CELLS && t[a + old..a + n].iter().all(|&x| !x) {
            self.cells[a + old..a + n].fill(0);
            self.slots[s].size = n;
            return Ok(Values::one(a as u32));
        }
        let to = self.first_fit(n)?;
        self.cells.copy_within(a..a + old, to);
        self.cells[to + old..to + n].fill(0);
        self.slots[s].start = to;
        self.slots[s].size = n;
        Ok(Values::one(to as u32))
    }

    fn sum(&self, h: u32) -> Result<Values, Error> {
        let s = &self.slots[self.slot(h)?];
        let total = self.cells[s.start..s.start + s.size]
            .iter()
            .fold(0u32, |acc, &x| acc.wrapping_add(x));
        Ok(Values::one(total))
    }

    fn run(&mut self, op: u32, a: &[u32]) -> Result<Values, Error> {
        match op {
            1 => self.alloc(a[0]),
            2 => self.free(a[0]),
            3 => {
                let c = self.cell(a[0], a[1])?;
                self.cells[c] = a[2];
                Ok(Values::none())
            }
            4 => Ok(Values::one(self.cells[self.cell(a[0], a[1])?])),
            5 => self.compact(),
            6 => {
                let [u, r, b] = self.stats();
                Ok(Values::three(u, r, b))
            }
            7 => self.resize(a[0], a[1]),
            _ => self.sum(a[0]),
        }
    }
}

fn arity(op: u32) -> Option<u32> {
    match op {
        1 | 2 | 8 => Some(1),
        3 => Some(3),
        4 | 7 => Some(2),
        5 | 6 => Some(0),
        _ => None,
    }
}

fn main() {
    let len = host::input_len();
    let mut arena = Arena::new();
    let mut i = 0;
    while i < len {
        let op = host::input(i);
        let n = match arity(op) {
            Some(n) if i + n < len => n,
            _ => {
                host::output(9);
                return;
            }
        };
        let mut args = [0u32; 3];
        for k in 0..n {
            args[k as usize] = host::input(i + 1 + k);
        }
        i += 1 + n;
        match arena.run(op, &args) {
            Ok(values) => {
                host::output(0);
                for &v in &values.v[..values.n] {
                    host::output(v);
                }
            }
            Err(e) => host::output(e as u32),
        }
    }
    host::output(arena.slots.iter().filter(|s| s.used).count() as u32);
    host::output(arena.stats()[0]);
}
