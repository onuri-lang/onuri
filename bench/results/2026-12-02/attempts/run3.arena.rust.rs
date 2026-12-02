#[derive(Clone, Copy)]
struct Slot {
    live: bool,
    start: u32,
    size: u32,
    gen: u32,
}

struct Arena {
    cells: [u32; 64],
    slots: [Slot; 16],
}

impl Arena {
    fn is_free(&self, a: u32) -> bool {
        for s in self.slots.iter() {
            if s.live && a >= s.start && a < s.start + s.size {
                return false;
            }
        }
        true
    }

    fn first_fit(&self, n: u32) -> Option<u32> {
        if n == 0 || n > 64 {
            return None;
        }
        let mut a: u32 = 0;
        while a + n <= 64 {
            let mut ok = true;
            let mut i = a;
            while i < a + n {
                if !self.is_free(i) {
                    ok = false;
                    break;
                }
                i += 1;
            }
            if ok {
                return Some(a);
            }
            a += 1;
        }
        None
    }

    fn lookup(&self, h: u32) -> Option<usize> {
        let slot = (h % 16) as usize;
        let gen = h / 16;
        let s = &self.slots[slot];
        if s.live && s.gen == gen {
            Some(slot)
        } else {
            None
        }
    }

    fn stats(&self) -> (u32, u32, u32) {
        let mut used = 0u32;
        let mut runs = 0u32;
        let mut largest = 0u32;
        let mut cur = 0u32;
        let mut a = 0u32;
        while a < 64 {
            if self.is_free(a) {
                if cur == 0 {
                    runs += 1;
                }
                cur += 1;
                if cur > largest {
                    largest = cur;
                }
            } else {
                used += 1;
                cur = 0;
            }
            a += 1;
        }
        (used, runs, largest)
    }

    fn compact(&mut self) {
        let mut order = [0usize; 16];
        let mut cnt = 0usize;
        for i in 0..16 {
            if self.slots[i].live {
                order[cnt] = i;
                cnt += 1;
            }
        }
        // sort by start
        for i in 0..cnt {
            for j in (i + 1)..cnt {
                if self.slots[order[j]].start < self.slots[order[i]].start {
                    let t = order[i];
                    order[i] = order[j];
                    order[j] = t;
                }
            }
        }
        let mut next = 0u32;
        for k in 0..cnt {
            let idx = order[k];
            let st = self.slots[idx].start;
            let sz = self.slots[idx].size;
            if st != next {
                let mut i = 0u32;
                while i < sz {
                    self.cells[(next + i) as usize] = self.cells[(st + i) as usize];
                    i += 1;
                }
                self.slots[idx].start = next;
            }
            next += sz;
        }
    }
}

fn argc(op: u32) -> Option<u32> {
    match op {
        1 => Some(1),
        2 => Some(1),
        3 => Some(3),
        4 => Some(2),
        5 => Some(0),
        6 => Some(0),
        7 => Some(2),
        8 => Some(1),
        _ => None,
    }
}

fn main() {
    let len = host::input_len();
    let mut ar = Arena {
        cells: [0u32; 64],
        slots: [Slot { live: false, start: 0, size: 0, gen: 0 }; 16],
    };
    let mut i: u32 = 0;
    while i < len {
        let op = host::input(i);
        i += 1;
        let c = match argc(op) {
            Some(c) => c,
            None => {
                host::output(9);
                return;
            }
        };
        if (len - i) < c {
            host::output(9);
            return;
        }
        let mut args = [0u32; 3];
        let mut k = 0u32;
        while k < c {
            args[k as usize] = host::input(i + k);
            k += 1;
        }
        i += c;
        match op {
            1 => {
                let n = args[0];
                if n < 1 || n > 64 {
                    host::output(5);
                    continue;
                }
                let mut slot: Option<usize> = None;
                for s in 0..16 {
                    if !ar.slots[s].live {
                        slot = Some(s);
                        break;
                    }
                }
                let s = match slot {
                    Some(s) => s,
                    None => {
                        host::output(1);
                        continue;
                    }
                };
                let a = match ar.first_fit(n) {
                    Some(a) => a,
                    None => {
                        host::output(2);
                        continue;
                    }
                };
                let mut j = a;
                while j < a + n {
                    ar.cells[j as usize] = 0;
                    j += 1;
                }
                ar.slots[s].live = true;
                ar.slots[s].start = a;
                ar.slots[s].size = n;
                host::output(0);
                host::output(s as u32 + 16 * ar.slots[s].gen);
            }
            2 => match ar.lookup(args[0]) {
                Some(s) => {
                    ar.slots[s].live = false;
                    ar.slots[s].gen = ar.slots[s].gen.wrapping_add(1);
                    host::output(0);
                }
                None => host::output(3),
            },
            3 => match ar.lookup(args[0]) {
                Some(s) => {
                    let off = args[1];
                    if off >= ar.slots[s].size {
                        host::output(4);
                    } else {
                        ar.cells[(ar.slots[s].start + off) as usize] = args[2];
                        host::output(0);
                    }
                }
                None => host::output(3),
            },
            4 => match ar.lookup(args[0]) {
                Some(s) => {
                    let off = args[1];
                    if off >= ar.slots[s].size {
                        host::output(4);
                    } else {
                        let v = ar.cells[(ar.slots[s].start + off) as usize];
                        host::output(0);
                        host::output(v);
                    }
                }
                None => host::output(3),
            },
            5 => {
                ar.compact();
                let (_, _, largest) = ar.stats();
                host::output(0);
                host::output(largest);
            }
            6 => {
                let (used, runs, largest) = ar.stats();
                host::output(0);
                host::output(used);
                host::output(runs);
                host::output(largest);
            }
            7 => {
                let s = match ar.lookup(args[0]) {
                    Some(s) => s,
                    None => {
                        host::output(3);
                        continue;
                    }
                };
                let n = args[1];
                if n < 1 || n > 64 {
                    host::output(5);
                    continue;
                }
                let start = ar.slots[s].start;
                let size = ar.slots[s].size;
                if n <= size {
                    ar.slots[s].size = n;
                    host::output(0);
                    host::output(start);
                    continue;
                }
                // try grow in place
                let mut in_place = start + n <= 64;
                if in_place {
                    let mut j = start + size;
                    while j < start + n {
                        if !ar.is_free(j) {
                            in_place = false;
                            break;
                        }
                        j += 1;
                    }
                }
                if in_place {
                    let mut j = start + size;
                    while j < start + n {
                        ar.cells[j as usize] = 0;
                        j += 1;
                    }
                    ar.slots[s].size = n;
                    host::output(0);
                    host::output(start);
                    continue;
                }
                let a = match ar.first_fit(n) {
                    Some(a) => a,
                    None => {
                        host::output(2);
                        continue;
                    }
                };
                let mut j = 0u32;
                while j < size {
                    ar.cells[(a + j) as usize] = ar.cells[(start + j) as usize];
                    j += 1;
                }
                while j < n {
                    ar.cells[(a + j) as usize] = 0;
                    j += 1;
                }
                ar.slots[s].start = a;
                ar.slots[s].size = n;
                host::output(0);
                host::output(a);
            }
            8 => match ar.lookup(args[0]) {
                Some(s) => {
                    let mut sum = 0u32;
                    let mut j = 0u32;
                    while j < ar.slots[s].size {
                        sum = sum.wrapping_add(ar.cells[(ar.slots[s].start + j) as usize]);
                        j += 1;
                    }
                    host::output(0);
                    host::output(sum);
                }
                None => host::output(3),
            },
            _ => {
                host::output(9);
                return;
            }
        }
    }
    let mut live = 0u32;
    for s in ar.slots.iter() {
        if s.live {
            live += 1;
        }
    }
    let (used, _, _) = ar.stats();
    host::output(live);
    host::output(used);
}
