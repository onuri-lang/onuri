const MAXB: u64 = 1_000_000;
const LOGCAP: usize = 16;

struct Ledger {
    open: [bool; 8],
    bal: [u32; 8],
    log_acct: [usize; LOGCAP],
    log_open: [bool; LOGCAP],
    log_bal: [u32; LOGCAP],
    log_len: usize,
    tx_start: [usize; 4],
    depth: usize,
}

impl Ledger {
    fn valid(&self, a: u32) -> bool {
        a < 8 && self.open[a as usize]
    }
    fn free(&self) -> usize {
        LOGCAP - self.log_len
    }
    fn need(&self, n: usize) -> bool {
        self.depth == 0 || self.free() >= n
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
        self.depth -= 1;
        let start = self.tx_start[self.depth];
        while self.log_len > start {
            self.log_len -= 1;
            let i = self.log_len;
            let a = self.log_acct[i];
            self.open[a] = self.log_open[i];
            self.bal[a] = self.log_bal[i];
        }
    }
}

fn main() {
    let mut l = Ledger {
        open: [false; 8],
        bal: [0; 8],
        log_acct: [0; LOGCAP],
        log_open: [false; LOGCAP],
        log_bal: [0; LOGCAP],
        log_len: 0,
        tx_start: [0; 4],
        depth: 0,
    };
    let n = host::input_len();
    let mut pos: u32 = 0;
    while pos < n {
        let op = host::input(pos);
        pos += 1;
        let nargs: u32 = match op {
            1 | 5 | 9 | 10 => 1,
            2 | 3 => 2,
            4 => 3,
            6 | 7 | 8 | 11 => 0,
            _ => {
                host::output(8);
                break;
            }
        };
        if n - pos < nargs {
            host::output(8);
            break;
        }
        let mut args = [0u32; 3];
        for k in 0..nargs {
            args[k as usize] = host::input(pos + k);
        }
        pos += nargs;
        match op {
            1 => {
                let a = args[0];
                if a >= 8 || l.open[a as usize] {
                    host::output(1);
                } else if !l.need(1) {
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
                } else if !l.need(1) {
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
                } else if !l.need(1) {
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
                } else if !l.need(2) {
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
                } else if !l.need(1) {
                    host::output(5);
                } else {
                    let a = a as usize;
                    l.record(a);
                    l.open[a] = false;
                    host::output(0);
                }
            }
            6 => {
                if l.depth >= 4 {
                    host::output(4);
                } else {
                    l.tx_start[l.depth] = l.log_len;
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
                for i in 0..8 {
                    if l.open[i] && l.bal[i] >= x {
                        cnt += 1;
                    }
                }
                if !l.need(cnt) {
                    host::output(5);
                } else {
                    for i in 0..8 {
                        if l.open[i] && l.bal[i] >= x {
                            l.record(i);
                            l.bal[i] -= x;
                        }
                    }
                    host::output(0);
                    host::output(cnt as u32);
                }
            }
            11 => {
                let mut sum: u32 = 0;
                for i in 0..8 {
                    if l.open[i] {
                        sum += l.bal[i];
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
    let mut count = 0u32;
    for i in 0..8 {
        if l.open[i] {
            host::output(i as u32);
            host::output(l.bal[i]);
            count += 1;
        }
    }
    host::output(count);
}
