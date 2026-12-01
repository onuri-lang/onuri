const ACCOUNTS: usize = 8;
const CAP: u32 = 1_000_000;
const LOG_CAP: usize = 16;
const MAX_DEPTH: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Error {
    BadAccount = 1,
    Funds = 2,
    Cap = 3,
    Nesting = 4,
    LogFull = 5,
    NotEmpty = 6,
    SameAccount = 7,
}

#[derive(Clone, Copy)]
struct Entry {
    account: usize,
    was_open: bool,
    old_balance: u32,
}

struct Bank {
    open: [bool; ACCOUNTS],
    balance: [u32; ACCOUNTS],
    log: Vec<Entry>,
    /// Log length at the BEGIN of each open transaction.
    marks: Vec<usize>,
}

impl Bank {
    fn new() -> Self {
        Bank {
            open: [false; ACCOUNTS],
            balance: [0; ACCOUNTS],
            log: Vec::new(),
            marks: Vec::new(),
        }
    }

    fn account(&self, a: u32) -> Result<usize, Error> {
        let a = a as usize;
        if a < ACCOUNTS && self.open[a] {
            Ok(a)
        } else {
            Err(Error::BadAccount)
        }
    }

    fn need(&self, n: usize) -> Result<(), Error> {
        if !self.marks.is_empty() && self.log.len() + n > LOG_CAP {
            Err(Error::LogFull)
        } else {
            Ok(())
        }
    }

    fn set(&mut self, a: usize, open: bool, balance: u32) {
        if !self.marks.is_empty() {
            self.log.push(Entry {
                account: a,
                was_open: self.open[a],
                old_balance: self.balance[a],
            });
        }
        self.open[a] = open;
        self.balance[a] = balance;
    }

    fn open_account(&mut self, a: u32) -> Result<(), Error> {
        let a = a as usize;
        if a >= ACCOUNTS || self.open[a] {
            return Err(Error::BadAccount);
        }
        self.need(1)?;
        self.set(a, true, 0);
        Ok(())
    }

    fn deposit(&mut self, a: u32, x: u32) -> Result<(), Error> {
        let a = self.account(a)?;
        if x > CAP - self.balance[a] {
            return Err(Error::Cap);
        }
        self.need(1)?;
        self.set(a, true, self.balance[a] + x);
        Ok(())
    }

    fn withdraw(&mut self, a: u32, x: u32) -> Result<(), Error> {
        let a = self.account(a)?;
        if x > self.balance[a] {
            return Err(Error::Funds);
        }
        self.need(1)?;
        self.set(a, true, self.balance[a] - x);
        Ok(())
    }

    fn transfer(&mut self, a: u32, b: u32, x: u32) -> Result<(), Error> {
        let a = self.account(a)?;
        let b = self.account(b)?;
        if a == b {
            return Err(Error::SameAccount);
        }
        if x > self.balance[a] {
            return Err(Error::Funds);
        }
        if x > CAP - self.balance[b] {
            return Err(Error::Cap);
        }
        self.need(2)?;
        self.set(a, true, self.balance[a] - x);
        self.set(b, true, self.balance[b] + x);
        Ok(())
    }

    fn close_account(&mut self, a: u32) -> Result<(), Error> {
        let a = self.account(a)?;
        if self.balance[a] != 0 {
            return Err(Error::NotEmpty);
        }
        self.need(1)?;
        self.set(a, false, 0);
        Ok(())
    }

    fn begin(&mut self) -> Result<(), Error> {
        if self.marks.len() == MAX_DEPTH {
            return Err(Error::Nesting);
        }
        self.marks.push(self.log.len());
        Ok(())
    }

    fn commit(&mut self) -> Result<(), Error> {
        self.marks.pop().ok_or(Error::Nesting)?;
        if self.marks.is_empty() {
            self.log.clear();
        }
        Ok(())
    }

    fn rollback(&mut self) -> Result<(), Error> {
        let mark = self.marks.pop().ok_or(Error::Nesting)?;
        while self.log.len() > mark {
            let e = self.log.pop().unwrap();
            self.open[e.account] = e.was_open;
            self.balance[e.account] = e.old_balance;
        }
        Ok(())
    }

    fn fee(&mut self, x: u32) -> Result<u32, Error> {
        let charged: Vec<usize> = (0..ACCOUNTS)
            .filter(|&a| self.open[a] && self.balance[a] >= x)
            .collect();
        self.need(charged.len())?;
        for &a in &charged {
            self.set(a, true, self.balance[a] - x);
        }
        Ok(charged.len() as u32)
    }

    fn total(&self) -> u32 {
        (0..ACCOUNTS)
            .filter(|&a| self.open[a])
            .map(|a| self.balance[a])
            .sum()
    }

    /// Runs one operation; gives the values to output after the `0`.
    fn apply(&mut self, op: u32, x: &[u32]) -> Result<Vec<u32>, Error> {
        match op {
            1 => self.open_account(x[0])?,
            2 => self.deposit(x[0], x[1])?,
            3 => self.withdraw(x[0], x[1])?,
            4 => self.transfer(x[0], x[1], x[2])?,
            5 => self.close_account(x[0])?,
            6 => self.begin()?,
            7 => self.commit()?,
            8 => self.rollback()?,
            9 => return Ok(vec![self.balance[self.account(x[0])?]]),
            10 => return Ok(vec![self.fee(x[0])?]),
            _ => {
                return Ok(vec![
                    self.total(),
                    self.marks.len() as u32,
                    self.log.len() as u32,
                ])
            }
        }
        Ok(Vec::new())
    }
}

fn arity(op: u32) -> Option<usize> {
    match op {
        1 | 5 | 9 | 10 => Some(1),
        2 | 3 => Some(2),
        4 => Some(3),
        6 | 7 | 8 | 11 => Some(0),
        _ => None,
    }
}

fn main() {
    let input: Vec<u32> = (0..host::input_len()).map(host::input).collect();
    let mut bank = Bank::new();
    let mut i = 0;
    while i < input.len() {
        let op = input[i];
        let n = match arity(op) {
            Some(n) if i + n < input.len() => n,
            _ => {
                host::output(8);
                break;
            }
        };
        match bank.apply(op, &input[i + 1..i + 1 + n]) {
            Ok(extra) => {
                host::output(0);
                extra.into_iter().for_each(host::output);
            }
            Err(e) => host::output(e as u32),
        }
        i += 1 + n;
    }
    while bank.rollback().is_ok() {}
    let mut count = 0;
    for a in 0..ACCOUNTS {
        if bank.open[a] {
            host::output(a as u32);
            host::output(bank.balance[a]);
            count += 1;
        }
    }
    host::output(count);
}
