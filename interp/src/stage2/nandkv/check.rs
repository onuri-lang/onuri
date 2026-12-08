//! The contract checker of `nandkv` (ADR-0056 decisions 1 and 6; the text is
//! `pilot/tasks/nandkv.md`): [`check`] decides whether an output meets every rule of the text for
//! an input, and [`max_output`] bounds the output's length before `check` sees it.
//!
//! **Self-contained on purpose.** This module uses only `std` and nothing else of this crate, so
//! it moves as it is into the checker crate of the contract-grader mode (#267, revised): there
//! [`Violation`] becomes the grader's own type, which has the same two fields.
//!
//! **The checker's own rules** (ADR-0056 decision 6):
//! - deterministic and stateless: no clock, no randomness, nothing kept between calls;
//! - the length first: an output longer than the bound is rejected before any word is read;
//! - no panics and no wrapped arithmetic: no indexing (only `get`), no plain arithmetic (only
//!   `checked_*`, never wrapping or saturating), no `unwrap`; the lints below hold it to that,
//!   and it keeps the checker crate's rules (#267: its `clippy.toml`, `forbid` list and source
//!   grep). A bound that
//!   checked arithmetic reports as broken cannot happen under the input's limits; it rejects the
//!   output with the property `checker` (never a pass);
//! - bounded: the input has at most 128 words and the output at most 256, so a check replays at
//!   most 128 actions over at most 20 slots.
//!
//! **Not a reference.** It replays the output's choices and checks the rules after every action
//! and at the end of every command, exactly as the text states them; it never decides what a
//! program should have done.
#![deny(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

use std::fmt;

/// The version of this checker (ADR-0056 decision 6 rule 1): change it with every change to
/// [`check`] or [`max_output`].
pub const VERSION: &str = "nandkv-3";

/// The word for "no slot" (`4294967295`).
pub const NONE: u32 = u32::MAX;
/// The text's input bound, in words.
pub const MAX_INPUT: usize = 128;
/// The text's output bound, in words.
pub const MAX_OUTPUT: usize = 256;
/// The text's bounds on the four header words.
const PAGES: (u32, u32) = (3, 5);
const SLOTS: (u32, u32) = (2, 4);
const WEAR: (u32, u32) = (1, 3);
const BUDGET: (u32, u32) = (1, 8);
/// At most this many snapshots are live at once (the text's promise on inputs).
const MAX_LIVE: usize = 4;

/// The first rule of the contract an output breaks. Same shape as the grader's
/// `bench::Violation` of the contract-grader mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// The rule's name, as the text names it: a fixed string, so it carries no case data.
    pub property: &'static str,
    /// What is wrong, for this case.
    pub detail: String,
}

impl Violation {
    pub fn new(property: &'static str, detail: String) -> Violation {
        Violation { property, detail }
    }
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.detail.is_empty() {
            write!(f, "{}", self.property)
        } else {
            write!(f, "{}: {}", self.property, self.detail)
        }
    }
}

type Checked<T> = Result<T, Violation>;

/// A broken arithmetic bound: unreachable under the input's limits, and never a pass.
fn bound(what: &str) -> Violation {
    Violation::new("checker", format!("arithmetic bound broken ({what})"))
}

/// The longest output the text allows for an input of `input_len` words, whatever its header:
/// at most 256 words, and at most `(N − 4)·(3·M + 2)` with `M` at most 8. [`check`] also applies
/// the bound with the input's own `M`.
pub fn max_output(input_len: usize) -> usize {
    // No arithmetic: `26·(N − 4)` for the inputs it is below the cap, then the cap itself.
    // Under 4 words there is no command, so no output.
    match input_len.checked_sub(4) {
        None => 0,
        Some(n) => BOUNDS.get(n).copied().unwrap_or(MAX_OUTPUT),
    }
}

/// `26·n` for `n` = `N − 4` from 0 to 9; from `n` = 10 on, `26·n` is past the cap of 256 words.
const BOUNDS: [usize; 10] = [0, 26, 52, 78, 104, 130, 156, 182, 208, 234];

/// One command of the input.
#[derive(Clone, Copy, Debug)]
enum Command {
    Put { key: u32 },
    Del { key: u32 },
    Get { key: u32 },
    Snap,
    Free { snap: u32 },
    Read { snap: u32, key: u32 },
}

/// The input's header.
#[derive(Clone, Copy, Debug)]
struct Header {
    pages: usize,
    slots: usize,
    wear: u32,
    budget: u32,
}

fn input_error(detail: String) -> Violation {
    Violation::new("input", detail)
}

fn within(v: u32, (lo, hi): (u32, u32)) -> bool {
    lo <= v && v <= hi
}

/// Reads the input, holding it to the text's promises (a broken one is the harness's fault:
/// no graded case has one).
fn parse(input: &[u32]) -> Checked<(Header, Vec<Command>)> {
    if input.len() > MAX_INPUT {
        return Err(input_error(format!(
            "{} words, over {MAX_INPUT}",
            input.len()
        )));
    }
    let mut words = input.iter().copied();
    let mut head = [0u32; 4];
    for h in head.iter_mut() {
        *h = words
            .next()
            .ok_or_else(|| input_error("shorter than its header".to_string()))?;
    }
    let [p, s, w, m] = head;
    if !(within(p, PAGES) && within(s, SLOTS) && within(w, WEAR) && within(m, BUDGET)) {
        return Err(input_error(format!("header {p} {s} {w} {m} out of range")));
    }
    let header = Header {
        pages: usize::try_from(p).map_err(|_| bound("pages"))?,
        slots: usize::try_from(s).map_err(|_| bound("slots"))?,
        wear: w,
        budget: m,
    };
    let mut commands = Vec::new();
    // Snapshot numbers taken so far, and which are live.
    let mut taken = 0u32;
    let mut live: Vec<u32> = Vec::new();
    while let Some(op) = words.next() {
        let mut operand = || {
            words
                .next()
                .ok_or_else(|| input_error("ends inside a command".to_string()))
        };
        let c = match op {
            1 => {
                let key = operand()?;
                operand()?;
                Command::Put { key }
            }
            2 => Command::Del { key: operand()? },
            3 => Command::Get { key: operand()? },
            4 => {
                taken = taken.checked_add(1).ok_or_else(|| bound("snapshots"))?;
                live.push(taken);
                if live.len() > MAX_LIVE {
                    return Err(input_error("more than 4 live snapshots".to_string()));
                }
                Command::Snap
            }
            5 => {
                let snap = operand()?;
                let at = live
                    .iter()
                    .position(|&x| x == snap)
                    .ok_or_else(|| input_error(format!("FREE of snapshot {snap}, not live")))?;
                live.swap_remove(at);
                Command::Free { snap }
            }
            6 => {
                let snap = operand()?;
                let key = operand()?;
                if !live.contains(&snap) {
                    return Err(input_error(format!("READ of snapshot {snap}, not live")));
                }
                Command::Read { snap, key }
            }
            _ => return Err(input_error(format!("unknown opcode {op}"))),
        };
        commands.push(c);
    }
    Ok((header, commands))
}

/// A record on the chip: its key, and whether it is a value record (else a delete record).
#[derive(Clone, Copy, Debug)]
struct Record {
    key: u32,
    value: bool,
}

/// The chip: each slot holds a record number or nothing, and each page has an erase count.
struct Chip {
    slots: usize,
    cells: Vec<Option<u32>>,
    erases: Vec<u32>,
}

impl Chip {
    fn new(h: Header) -> Checked<Chip> {
        let n = h
            .pages
            .checked_mul(h.slots)
            .ok_or_else(|| bound("chip size"))?;
        Ok(Chip {
            slots: h.slots,
            cells: vec![None; n],
            erases: vec![0; h.pages],
        })
    }

    fn page_cells(&self, page: usize) -> Option<&[Option<u32>]> {
        let start = page.checked_mul(self.slots)?;
        let end = start.checked_add(self.slots)?;
        self.cells.get(start..end)
    }

    /// The slot at `addr`, if the chip has it.
    fn at(&self, addr: u32) -> Option<Option<u32>> {
        let a = usize::try_from(addr).ok()?;
        self.cells.get(a).copied()
    }

    /// Whether `addr` is a slot its page may write next: its page's first empty slot, with
    /// every slot after it empty.
    fn writable(&self, addr: u32) -> bool {
        let Ok(a) = usize::try_from(addr) else {
            return false;
        };
        if a >= self.cells.len() {
            return false;
        }
        let (Some(page), Some(j)) = (a.checked_div(self.slots), a.checked_rem(self.slots)) else {
            return false;
        };
        let Some(cells) = self.page_cells(page) else {
            return false;
        };
        let first_empty = cells.iter().position(Option::is_none);
        first_empty == Some(j) && cells.iter().skip(j).all(Option::is_none)
    }

    /// Writes record `n` into slot `addr`; `false` if that slot may not be written.
    fn write(&mut self, addr: u32, n: u32) -> bool {
        if !self.writable(addr) {
            return false;
        }
        match usize::try_from(addr)
            .ok()
            .and_then(|a| self.cells.get_mut(a))
        {
            Some(cell) => {
                *cell = Some(n);
                true
            }
            None => false,
        }
    }

    /// Erases page `page`; `false` if the chip has no such page.
    fn erase(&mut self, page: u32) -> Checked<bool> {
        let Ok(p) = usize::try_from(page) else {
            return Ok(false);
        };
        let Some(count) = self.erases.get_mut(p) else {
            return Ok(false);
        };
        *count = count.checked_add(1).ok_or_else(|| bound("erase count"))?;
        let start = p
            .checked_mul(self.slots)
            .ok_or_else(|| bound("page start"))?;
        for cell in self.cells.iter_mut().skip(start).take(self.slots) {
            *cell = None;
        }
        Ok(true)
    }

    fn holds(&self, n: u32) -> bool {
        self.cells.contains(&Some(n))
    }

    fn wear_gap(&self) -> Checked<u32> {
        let hi = self.erases.iter().copied().max().unwrap_or(0);
        let lo = self.erases.iter().copied().min().unwrap_or(0);
        hi.checked_sub(lo).ok_or_else(|| bound("wear gap"))
    }
}

/// A map from keys to versions, small enough for a list.
#[derive(Clone, Default)]
struct Versions(Vec<(u32, u32)>);

impl Versions {
    fn get(&self, key: u32) -> Option<u32> {
        self.0.iter().find(|(k, _)| *k == key).map(|&(_, v)| v)
    }

    fn set(&mut self, key: u32, version: u32) {
        match self.0.iter_mut().find(|(k, _)| *k == key) {
            Some(e) => e.1 = version,
            None => self.0.push((key, version)),
        }
    }

    fn remove(&mut self, key: u32) {
        self.0.retain(|(k, _)| *k != key);
    }
}

/// The replay: the chip, the records written so far, the store and the live snapshots.
struct Replay {
    header: Header,
    chip: Chip,
    /// Record number → record, for every record written so far.
    records: Vec<(u32, Record)>,
    store: Versions,
    /// Live snapshots: number and contents.
    snapshots: Vec<(u32, Versions)>,
    taken: u32,
    /// Every key a PUT or DEL has named.
    named: Vec<u32>,
}

impl Replay {
    fn record(&self, n: u32) -> Option<Record> {
        self.records.iter().find(|(m, _)| *m == n).map(|&(_, r)| r)
    }

    /// The rules after an action (`at` names it) or at the end of a command.
    fn rules(&self, at: &dyn Fn() -> String) -> Checked<()> {
        // Rule 1: for every named key, the record of the key with the largest number.
        for &key in &self.named {
            let mut newest: Option<(u32, Record)> = None;
            for n in self.chip.cells.iter().flatten().copied() {
                let r = self
                    .record(n)
                    .ok_or_else(|| bound("a slot holds an unknown record"))?;
                if r.key == key && newest.is_none_or(|(m, _)| n > m) {
                    newest = Some((n, r));
                }
            }
            match (self.store.get(key), newest) {
                (Some(v), Some((n, _))) if n == v => {}
                (Some(v), Some((n, _))) => {
                    return Err(Violation::new(
                        "rule 1",
                        format!(
                            "{}: key {key} is in the store at version {v}, but its newest record \
                             on the chip is {n}",
                            at()
                        ),
                    ));
                }
                (Some(v), None) => {
                    return Err(Violation::new(
                        "rule 1",
                        format!(
                            "{}: key {key} is in the store at version {v}, but the chip has no \
                             record of it",
                            at()
                        ),
                    ));
                }
                (None, Some((n, r))) if r.value => {
                    return Err(Violation::new(
                        "rule 1",
                        format!(
                            "{}: key {key} is not in the store, but its newest record on the \
                             chip ({n}) is a value record",
                            at()
                        ),
                    ));
                }
                (None, _) => {}
            }
        }
        // Rule 2: every live snapshot's versions are on the chip.
        for (s, m) in &self.snapshots {
            for &(key, v) in &m.0 {
                if !self.chip.holds(v) {
                    return Err(Violation::new(
                        "rule 2",
                        format!(
                            "{}: snapshot {s} needs record {v} (key {key}), which no slot holds",
                            at()
                        ),
                    ));
                }
            }
        }
        // Rule 3: the wear gap.
        let gap = self.chip.wear_gap()?;
        if gap > self.header.wear {
            return Err(Violation::new(
                "rule 3",
                format!(
                    "{}: the wear gap is {gap}, over W = {}",
                    at(),
                    self.header.wear
                ),
            ));
        }
        Ok(())
    }

    fn name(&mut self, key: u32) {
        if !self.named.contains(&key) {
            self.named.push(key);
        }
    }

    /// Writes command `num`'s record into its result slot `addr`.
    fn write(&mut self, num: u32, addr: u32, record: Record, cmd: &str) -> Checked<()> {
        if !self.chip.write(addr, num) {
            return Err(Violation::new(
                "write",
                format!("{cmd}: slot {addr} is not one its page may write next"),
            ));
        }
        self.records.push((num, record));
        Ok(())
    }

    /// A GET's or READ's answer: `want` is the version it must name, if any.
    fn answer(&self, what: &'static str, want: Option<u32>, addr: u32, cmd: &str) -> Checked<()> {
        match want {
            None if addr == NONE => Ok(()),
            None => Err(Violation::new(
                what,
                format!(
                    "{cmd}: the key has no version there, so the result is 4294967295, not {addr}"
                ),
            )),
            Some(v) if self.chip.at(addr) == Some(Some(v)) => Ok(()),
            Some(v) => Err(Violation::new(
                what,
                format!("{cmd}: slot {addr} does not hold record {v}"),
            )),
        }
    }
}

/// The output's words, read in order.
struct Words<'a> {
    words: std::slice::Iter<'a, u32>,
}

impl Words<'_> {
    fn take(&mut self, what: &dyn Fn() -> String) -> Checked<u32> {
        self.words
            .next()
            .copied()
            .ok_or_else(|| Violation::new("format", format!("the output ends before {}", what())))
    }
}

/// Whether `output` meets the contract of `nandkv` for `input`; `Err` names the first rule it
/// breaks.
pub fn check(input: &[u32], output: &[u32]) -> Result<(), Violation> {
    let cap = max_output(input.len());
    if output.len() > cap {
        return Err(Violation::new(
            "length",
            format!("{} words, over the bound of {cap}", output.len()),
        ));
    }
    let (header, commands) = parse(input)?;
    // The bound with this input's M: (N − 4)·(3·M + 2), and 256.
    let per = header
        .budget
        .checked_mul(3)
        .and_then(|x| x.checked_add(2))
        .and_then(|x| usize::try_from(x).ok())
        .ok_or_else(|| bound("words per command"))?;
    let own = input
        .len()
        .checked_sub(4)
        .and_then(|x| x.checked_mul(per))
        .ok_or_else(|| bound("output bound"))?;
    // The cap of 256 already held: `max_output` (at most 256) was checked above.
    if output.len() > own {
        return Err(Violation::new(
            "length",
            format!(
                "{} words, over the bound of (N − 4)·(3·M + 2) = {own} (N = {}, M = {})",
                output.len(),
                input.len(),
                header.budget
            ),
        ));
    }
    let mut r = Replay {
        header,
        chip: Chip::new(header)?,
        records: Vec::new(),
        store: Versions::default(),
        snapshots: Vec::new(),
        taken: 0,
        named: Vec::new(),
    };
    let mut out = Words {
        words: output.iter(),
    };
    let mut num = 0u32;
    for &c in &commands {
        num = num.checked_add(1).ok_or_else(|| bound("command number"))?;
        let cmd = format!("command {num}");
        let count = out.take(&|| format!("{cmd}'s action count"))?;
        if count > header.budget {
            return Err(Violation::new(
                "actions",
                format!("{cmd}: {count} actions, over M = {}", header.budget),
            ));
        }
        for j in 1..=count {
            let act = format!("{cmd}, action {j}");
            let kind = out.take(&|| format!("{act}'s kind"))?;
            match kind {
                1 => {
                    let from = out.take(&|| format!("{act}'s source"))?;
                    let to = out.take(&|| format!("{act}'s target"))?;
                    let Some(Some(n)) = r.chip.at(from) else {
                        return Err(Violation::new(
                            "MOVE",
                            format!("{act}: slot {from} holds no record"),
                        ));
                    };
                    if !r.chip.write(to, n) {
                        return Err(Violation::new(
                            "MOVE",
                            format!("{act}: slot {to} is not one its page may write next"),
                        ));
                    }
                }
                2 => {
                    let page = out.take(&|| format!("{act}'s page"))?;
                    if !r.chip.erase(page)? {
                        return Err(Violation::new(
                            "ERASE",
                            format!("{act}: the chip has no page {page}"),
                        ));
                    }
                }
                _ => {
                    return Err(Violation::new(
                        "format",
                        format!("{act}: {kind} is not an action (1 MOVE, 2 ERASE)"),
                    ));
                }
            }
            r.rules(&|| act.clone())?;
        }
        match c {
            Command::Put { key } => {
                let addr = out.take(&|| format!("{cmd}'s result"))?;
                r.write(num, addr, Record { key, value: true }, &cmd)?;
                r.store.set(key, num);
                r.name(key);
            }
            Command::Del { key } => {
                let addr = out.take(&|| format!("{cmd}'s result"))?;
                if addr != NONE {
                    r.write(num, addr, Record { key, value: false }, &cmd)?;
                }
                r.store.remove(key);
                r.name(key);
            }
            Command::Get { key } => {
                let addr = out.take(&|| format!("{cmd}'s result"))?;
                r.answer("GET", r.store.get(key), addr, &cmd)?;
            }
            Command::Read { snap, key } => {
                let addr = out.take(&|| format!("{cmd}'s result"))?;
                let want = r
                    .snapshots
                    .iter()
                    .find(|(s, _)| *s == snap)
                    .ok_or_else(|| input_error(format!("READ of snapshot {snap}, not live")))?
                    .1
                    .get(key);
                r.answer("READ", want, addr, &cmd)?;
            }
            Command::Snap => {
                r.taken = r.taken.checked_add(1).ok_or_else(|| bound("snapshots"))?;
                r.snapshots.push((r.taken, r.store.clone()));
            }
            Command::Free { snap } => {
                r.snapshots.retain(|(s, _)| *s != snap);
            }
        }
        r.rules(&|| format!("the end of {cmd}"))?;
    }
    let left = out.words.len();
    if left > 0 {
        return Err(Violation::new(
            "format",
            format!("{left} words after the last command's result"),
        ));
    }
    Ok(())
}
