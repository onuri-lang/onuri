#[derive(Clone, Copy)]
struct Slot {
    live: bool,
    start: usize,
    size: usize,
    gen: u32,
}

fn used_map(slots: &[Slot; 16], exclude: Option<usize>) -> [bool; 64] {
    let mut used = [false; 64];
    for s in 0..16 {
        if Some(s) == exclude {
            continue;
        }
        let b = slots[s];
        if b.live {
            for c in b.start..b.start + b.size {
                used[c] = true;
            }
        }
    }
    used
}

fn first_fit(used: &[bool; 64], n: usize) -> Option<usize> {
    if n == 0 || n > 64 {
        return None;
    }
    let mut a = 0usize;
    while a + n <= 64 {
        let mut ok = true;
        for c in a..a + n {
            if used[c] {
                ok = false;
                break;
            }
        }
        if ok {
            return Some(a);
        }
        a += 1;
    }
    None
}

fn valid(slots: &[Slot; 16], h: u32) -> Option<usize> {
    let s = (h % 16) as usize;
    if slots[s].live && slots[s].gen == h / 16 {
        Some(s)
    } else {
        None
    }
}

fn largest_run(used: &[bool; 64]) -> (u32, u32) {
    let mut runs = 0u32;
    let mut best = 0u32;
    let mut cur = 0u32;
    for c in 0..64 {
        if !used[c] {
            if cur == 0 {
                runs += 1;
            }
            cur += 1;
            if cur > best {
                best = cur;
            }
        } else {
            cur = 0;
        }
    }
    (runs, best)
}

fn main() {
    let len = host::input_len();
    let mut slots = [Slot { live: false, start: 0, size: 0, gen: 0 }; 16];
    let mut mem = [0u32; 64];
    let mut i: u32 = 0;
    while i < len {
        let op = host::input(i);
        i += 1;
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
        if len - i < nargs {
            host::output(9);
            return;
        }
        let base = i;
        let arg = |k: u32| host::input(base + k);
        i += nargs;
        match op {
            1 => {
                let n = arg(0);
                if n < 1 || n > 64 {
                    host::output(5);
                    continue;
                }
                let n = n as usize;
                let mut slot = None;
                for s in 0..16 {
                    if !slots[s].live {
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
                let used = used_map(&slots, None);
                let a = match first_fit(&used, n) {
                    Some(a) => a,
                    None => {
                        host::output(2);
                        continue;
                    }
                };
                for c in a..a + n {
                    mem[c] = 0;
                }
                slots[s].live = true;
                slots[s].start = a;
                slots[s].size = n;
                host::output(0);
                host::output(s as u32 + 16 * slots[s].gen);
            }
            2 => {
                match valid(&slots, arg(0)) {
                    Some(s) => {
                        slots[s].live = false;
                        slots[s].gen = slots[s].gen.wrapping_add(1);
                        host::output(0);
                    }
                    None => host::output(3),
                }
            }
            3 => {
                let s = match valid(&slots, arg(0)) {
                    Some(s) => s,
                    None => {
                        host::output(3);
                        continue;
                    }
                };
                let off = arg(1);
                if (off as u64) >= slots[s].size as u64 {
                    host::output(4);
                    continue;
                }
                mem[slots[s].start + off as usize] = arg(2);
                host::output(0);
            }
            4 => {
                let s = match valid(&slots, arg(0)) {
                    Some(s) => s,
                    None => {
                        host::output(3);
                        continue;
                    }
                };
                let off = arg(1);
                if (off as u64) >= slots[s].size as u64 {
                    host::output(4);
                    continue;
                }
                host::output(0);
                host::output(mem[slots[s].start + off as usize]);
            }
            5 => {
                let mut dest = 0usize;
                let mut prev: Option<usize> = None;
                loop {
                    let mut pick: Option<usize> = None;
                    for s in 0..16 {
                        let b = slots[s];
                        if !b.live {
                            continue;
                        }
                        if let Some(p) = prev {
                            if b.start <= p {
                                continue;
                            }
                        }
                        match pick {
                            Some(q) if slots[q].start <= b.start => {}
                            _ => pick = Some(s),
                        }
                    }
                    let s = match pick {
                        Some(s) => s,
                        None => break,
                    };
                    let old = slots[s].start;
                    prev = Some(old);
                    let sz = slots[s].size;
                    if old != dest {
                        mem.copy_within(old..old + sz, dest);
                    }
                    slots[s].start = dest;
                    dest += sz;
                }
                host::output(0);
                host::output(64 - dest as u32);
            }
            6 => {
                let used = used_map(&slots, None);
                let mut u = 0u32;
                for c in 0..64 {
                    if used[c] {
                        u += 1;
                    }
                }
                let (runs, best) = largest_run(&used);
                host::output(0);
                host::output(u);
                host::output(runs);
                host::output(best);
            }
            7 => {
                let s = match valid(&slots, arg(0)) {
                    Some(s) => s,
                    None => {
                        host::output(3);
                        continue;
                    }
                };
                let n = arg(1);
                if n < 1 || n > 64 {
                    host::output(5);
                    continue;
                }
                let n = n as usize;
                let start = slots[s].start;
                let size = slots[s].size;
                if n <= size {
                    slots[s].size = n;
                    host::output(0);
                    host::output(start as u32);
                    continue;
                }
                let others = used_map(&slots, Some(s));
                if start + n <= 64 {
                    let mut ok = true;
                    for c in start + size..start + n {
                        if others[c] {
                            ok = false;
                            break;
                        }
                    }
                    if ok {
                        for c in start + size..start + n {
                            mem[c] = 0;
                        }
                        slots[s].size = n;
                        host::output(0);
                        host::output(start as u32);
                        continue;
                    }
                }
                let all = used_map(&slots, None);
                let a = match first_fit(&all, n) {
                    Some(a) => a,
                    None => {
                        host::output(2);
                        continue;
                    }
                };
                for k in 0..n {
                    mem[a + k] = if k < size { mem[start + k] } else { 0 };
                }
                slots[s].start = a;
                slots[s].size = n;
                host::output(0);
                host::output(a as u32);
            }
            8 => {
                let s = match valid(&slots, arg(0)) {
                    Some(s) => s,
                    None => {
                        host::output(3);
                        continue;
                    }
                };
                let mut sum = 0u32;
                for c in slots[s].start..slots[s].start + slots[s].size {
                    sum = sum.wrapping_add(mem[c]);
                }
                host::output(0);
                host::output(sum);
            }
            _ => {}
        }
    }
    let mut live = 0u32;
    let mut used = 0u32;
    for s in 0..16 {
        if slots[s].live {
            live += 1;
            used += slots[s].size as u32;
        }
    }
    host::output(live);
    host::output(used);
}
