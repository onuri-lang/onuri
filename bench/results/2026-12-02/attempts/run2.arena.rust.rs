struct Arena {
    cells: [u32; 64],
    live: [bool; 16],
    start: [u32; 16],
    size: [u32; 16],
    gen: [u32; 16],
}

impl Arena {
    fn owner_free(&self, addr: u32, exclude: usize) -> bool {
        for s in 0..16 {
            if self.live[s] && s != exclude {
                if addr >= self.start[s] && addr < self.start[s] + self.size[s] {
                    return false;
                }
            }
        }
        true
    }

    fn first_fit(&self, n: u32, exclude: usize) -> Option<u32> {
        if n == 0 || n > 64 {
            return None;
        }
        let mut a: u32 = 0;
        while a + n <= 64 {
            let mut ok = true;
            let mut c = a;
            while c < a + n {
                if !self.owner_free(c, exclude) {
                    ok = false;
                    break;
                }
                c += 1;
            }
            if ok {
                return Some(a);
            }
            a += 1;
        }
        None
    }

    fn valid(&self, h: u32) -> Option<usize> {
        let s = (h % 16) as usize;
        if self.live[s] && self.gen[s] == h / 16 {
            Some(s)
        } else {
            None
        }
    }

    // returns (used, runs, largest)
    fn stats(&self) -> (u32, u32, u32) {
        let mut used = 0u32;
        let mut runs = 0u32;
        let mut largest = 0u32;
        let mut cur = 0u32;
        for a in 0..64u32 {
            if self.owner_free(a, 16) {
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
        }
        (used, runs, largest)
    }
}

fn main() {
    let len = host::input_len();
    let mut ar = Arena {
        cells: [0; 64],
        live: [false; 16],
        start: [0; 16],
        size: [0; 16],
        gen: [0; 16],
    };
    let mut i: u32 = 0;
    while i < len {
        let op = host::input(i);
        let nargs: u32 = match op {
            1 => 1,
            2 => 1,
            3 => 3,
            4 => 2,
            5 => 0,
            6 => 0,
            7 => 2,
            8 => 1,
            _ => {
                host::output(9);
                return;
            }
        };
        if i + 1 + nargs > len {
            host::output(9);
            return;
        }
        let a0 = if nargs >= 1 { host::input(i + 1) } else { 0 };
        let a1 = if nargs >= 2 { host::input(i + 2) } else { 0 };
        let a2 = if nargs >= 3 { host::input(i + 3) } else { 0 };
        i += 1 + nargs;
        match op {
            1 => {
                let n = a0;
                if n < 1 || n > 64 {
                    host::output(5);
                    continue;
                }
                let mut slot = 16usize;
                for s in 0..16 {
                    if !ar.live[s] {
                        slot = s;
                        break;
                    }
                }
                if slot == 16 {
                    host::output(1);
                    continue;
                }
                match ar.first_fit(n, 16) {
                    None => host::output(2),
                    Some(a) => {
                        ar.live[slot] = true;
                        ar.start[slot] = a;
                        ar.size[slot] = n;
                        for c in a..a + n {
                            ar.cells[c as usize] = 0;
                        }
                        host::output(0);
                        host::output(slot as u32 + 16 * ar.gen[slot]);
                    }
                }
            }
            2 => match ar.valid(a0) {
                None => host::output(3),
                Some(s) => {
                    ar.live[s] = false;
                    ar.gen[s] = ar.gen[s].wrapping_add(1);
                    host::output(0);
                }
            },
            3 => match ar.valid(a0) {
                None => host::output(3),
                Some(s) => {
                    if a1 >= ar.size[s] {
                        host::output(4);
                    } else {
                        ar.cells[(ar.start[s] + a1) as usize] = a2;
                        host::output(0);
                    }
                }
            },
            4 => match ar.valid(a0) {
                None => host::output(3),
                Some(s) => {
                    if a1 >= ar.size[s] {
                        host::output(4);
                    } else {
                        host::output(0);
                        host::output(ar.cells[(ar.start[s] + a1) as usize]);
                    }
                }
            },
            5 => {
                let mut done = [false; 16];
                let mut next: u32 = 0;
                loop {
                    let mut best = 16usize;
                    for s in 0..16 {
                        if ar.live[s] && !done[s] {
                            if best == 16 || ar.start[s] < ar.start[best] {
                                best = s;
                            }
                        }
                    }
                    if best == 16 {
                        break;
                    }
                    done[best] = true;
                    let src = ar.start[best];
                    let sz = ar.size[best];
                    if src != next {
                        for k in 0..sz {
                            ar.cells[(next + k) as usize] = ar.cells[(src + k) as usize];
                        }
                        ar.start[best] = next;
                    }
                    next += sz;
                }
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
            7 => match ar.valid(a0) {
                None => host::output(3),
                Some(s) => {
                    let n = a1;
                    if n < 1 || n > 64 {
                        host::output(5);
                        continue;
                    }
                    let st = ar.start[s];
                    let sz = ar.size[s];
                    if n <= sz {
                        ar.size[s] = n;
                        host::output(0);
                        host::output(st);
                        continue;
                    }
                    // grow in place?
                    let mut in_place = st + n <= 64;
                    if in_place {
                        for c in st + sz..st + n {
                            if !ar.owner_free(c, s) {
                                in_place = false;
                                break;
                            }
                        }
                    }
                    if in_place {
                        for c in st + sz..st + n {
                            ar.cells[c as usize] = 0;
                        }
                        ar.size[s] = n;
                        host::output(0);
                        host::output(st);
                        continue;
                    }
                    // move: own cells count as taken
                    match ar.first_fit(n, 16) {
                        None => host::output(2),
                        Some(a) => {
                            // new place does not overlap old cells
                            for k in 0..sz {
                                ar.cells[(a + k) as usize] = ar.cells[(st + k) as usize];
                            }
                            for k in sz..n {
                                ar.cells[(a + k) as usize] = 0;
                            }
                            ar.start[s] = a;
                            ar.size[s] = n;
                            host::output(0);
                            host::output(a);
                        }
                    }
                }
            },
            8 => match ar.valid(a0) {
                None => host::output(3),
                Some(s) => {
                    let mut sum: u32 = 0;
                    for k in 0..ar.size[s] {
                        sum = sum.wrapping_add(ar.cells[(ar.start[s] + k) as usize]);
                    }
                    host::output(0);
                    host::output(sum);
                }
            },
            _ => {}
        }
    }
    let mut live = 0u32;
    for s in 0..16 {
        if ar.live[s] {
            live += 1;
        }
    }
    let (used, _, _) = ar.stats();
    host::output(live);
    host::output(used);
}
