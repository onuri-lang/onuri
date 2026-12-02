const MAXB: u64 = 1_000_000;

struct Ledger {
    open: [bool; 8],
    bal: [u32; 8],
    log_acct: [usize; 16],
    log_open: [bool; 16],
    log_bal: [u32; 16],
    log_len: usize,
    starts: [usize; 4],
    depth: usize,
}

impl Ledger {
    fn valid(&self, a: u32) -> bool {
        a < 8 && self.open[a as usize]
    }

    fn room(&self, k: usize) -> bool {
        self.depth == 0 || self.log_len + k <= 16
    }

    fn record(&mut self, a: usize) {
        if self.depth > 0 {
            let i = self.log_len;
            self.log_acct[i] = a;
            self.log_open[i] = self.open[a];
            self.log_bal[i] = self.bal[a];
            self.log_len += 1;
        }
    }

    fn rollback(&mut self) {
        let start = self.starts[self.depth - 1];
        while self.log_len > start {
            self.log_len -= 1;
            let i = self.log_len;
            let a = self.log_acct[i];
            self.open[a] = self.log_open[i];
            self.bal[a] = self.log_bal[i];
        }
        self.depth -= 1;
    }
}

fn nargs(op: u32) -> Option<u32> {
    match op {
        1 => Some(1),
        2 => Some(2),
        3 => Some(2),
        4 => Some(3),
        5 => Some(1),
        6 | 7 | 8 => Some(0),
        9 => Some(1),
        10 => Some(1),
        11 => Some(0),
        _ => None,
    }
}

fn main() {
    let mut l = Ledger {
        open: [false; 8],
        bal: [0; 8],
        log_acct: [0; 16],
        log_open: [false; 16],
        log_bal: [0; 16],
        log_len: 0,
        starts: [0; 4],
        depth: 0,
    };
    let n = host::input_len();
    let mut i: u32 = 0;
    while i < n {
        let op = host::input(i);
        i += 1;
        let k = match nargs(op) {
            Some(k) => k,
            None => {
                host::output(8);
                break;
            }
        };
        if n - i < k {
            host::output(8);
            break;
        }
        let mut args = [0u32; 3];
        for j in 0..k {
            args[j as usize] = host::input(i + j);
        }
        i += k;
        match op {
            1 => {
                let a = args[0];
                if !(a < 8 && !l.open[a as usize]) {
                    host::output(1);
                } else if !l.room(1) {
                    host::output(5);
                } else {
                    let a = a as usize;
                    l.record(a);
                    l.open[a] = true;
                    l.bal[a] = 0;
                    host::output(0);
                }
            }
            2 => {
                let (a, x) = (args[0], args[1]);
                if !l.valid(a) {
                    host::output(1);
                } else if l.bal[a as usize] as u64 + x as u64 > MAXB {
                    host::output(3);
                } else if !l.room(1) {
                    host::output(5);
                } else {
                    let a = a as usize;
                    l.record(a);
                    l.bal[a] += x;
                    host::output(0);
                }
            }
            3 => {
                let (a, x) = (args[0], args[1]);
                if !l.valid(a) {
                    host::output(1);
                } else if x > l.bal[a as usize] {
                    host::output(2);
                } else if !l.room(1) {
                    host::output(5);
                } else {
                    let a = a as usize;
                    l.record(a);
                    l.bal[a] -= x;
                    host::output(0);
                }
            }
            4 => {
                let (a, b, x) = (args[0], args[1], args[2]);
                if !l.valid(a) || !l.valid(b) {
                    host::output(1);
                } else if a == b {
                    host::output(7);
                } else if x > l.bal[a as usize] {
                    host::output(2);
                } else if l.bal[b as usize] as u64 + x as u64 > MAXB {
                    host::output(3);
                } else if !l.room(2) {
                    host::output(5);
                } else {
                    let (a, b) = (a as usize, b as usize);
                    l.record(a);
                    l.record(b);
                    l.bal[a] -= x;
                    l.bal[b] += x;
                    host::output(0);
                }
            }
            5 => {
                let a = args[0];
                if !l.valid(a) {
                    host::output(1);
                } else if l.bal[a as usize] != 0 {
                    host::output(6);
                } else if !l.room(1) {
                    host::output(5);
                } else {
                    let a = a as usize;
                    l.record(a);
                    l.open[a] = false;
                    l.bal[a] = 0;
                    host::output(0);
                }
            }
            6 => {
                if l.depth >= 4 {
                    host::output(4);
                } else {
                    l.starts[l.depth] = l.log_len;
                    l.depth += 1;
                    host::output(0);
                }
            }
            7 => {
                if l.depth == 0 {
                    host::output(4);
                } else {
                    l.depth -= 1;
                    if l.depth == 0 {
                        l.log_len = 0;
                    }
                    host::output(0);
                }
            }
            8 => {
                if l.depth == 0 {
                    host::output(4);
                } else {
                    l.rollback();
                    host::output(0);
                }
            }
            9 => {
                let a = args[0];
                if !l.valid(a) {
                    host::output(1);
                } else {
                    host::output(0);
                    host::output(l.bal[a as usize]);
                }
            }
            10 => {
                let x = args[0];
                let mut cnt = 0usize;
                for a in 0..8 {
                    if l.open[a] && l.bal[a] >= x {
                        cnt += 1;
                    }
                }
                if !l.room(cnt) {
                    host::output(5);
                } else {
                    for a in 0..8 {
                        if l.open[a] && l.bal[a] >= x {
                            l.record(a);
                            l.bal[a] -= x;
                        }
                    }
                    host::output(0);
                    host::output(cnt as u32);
                }
            }
            11 => {
                let mut sum: u32 = 0;
                for a in 0..8 {
                    if l.open[a] {
                        sum += l.bal[a];
                    }
                }
                host::output(0);
                host::output(sum);
                host::output(l.depth as u32);
                host::output(l.log_len as u32);
            }
            _ => {}
        }
    }
    while l.depth > 0 {
        l.rollback();
    }
    let mut count: u32 = 0;
    for a in 0..8 {
        if l.open[a] {
            host::output(a as u32);
            host::output(l.bal[a]);
            count += 1;
        }
    }
    host::output(count);
}
