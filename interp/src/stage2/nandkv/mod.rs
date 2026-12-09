//! Stage-2 build task `nandkv` (ADR-0056, shape B, contract-graded; the design is
//! `bench/stage2/shape-b/DESIGN.md`, its scale `nandkv-rescale.md`, and the authoring record
//! `bench/stage2/shape-b/nandkv/RECORD.md`): a key-value store with snapshots on a simulated
//! flash chip. A program chooses its own chip actions; any output that meets every rule of the
//! text passes, so there is no expected output. [`check`] decides it.
//!
//! **Contract-graded** (ADR-0056 decision 1; #267): [`TASK`]'s `contract` is the checker
//! `bench_check::nandkv::CONTRACT`, compiled in the `bench-check` crate under its rules (decision
//! 6 rule 4); `expected` gives only the visible examples the text shows. [`check`] re-exports the
//! checker module for tests. `nandkv` stays in [`super::SHAPE_B`] and is a candidate
//! ([`super::CANDIDATES`]) until its mini guard.

use crate::bench::Task;

use super::Mutation;

/// The checker, in `bench-check`.
pub use bench_check::nandkv as check;

pub static TASK: Task = Task {
    name: NAME,
    text: TEXT,
    cases,
    expected,
    trace: None,
    no_heap: false,
    contract: Some(&check::CONTRACT),
};

/// The example output the text shows for a visible case (`check_text` requires the checker to
/// accept it); never compared against, and empty for any other input.
fn expected(input: &[u32]) -> Vec<u32> {
    example(input).map(<[u32]>::to_vec).unwrap_or_default()
}

pub const NAME: &str = "nandkv";
pub const TEXT: &str = include_str!("../../../../pilot/tasks/nandkv.md");

/// The cases (`bench/stage2/shape-b/design/nandkv/nand_cases.py`, ADR-0056 amendment 2): the 3
/// visible cases (the text's examples), the 5 hand-written cases, 6 cases of the separating
/// family's profile and 12 of the general profile. Every generated case was admitted because
/// both prototype designs (G and O) solve it within 192 output words; no program's pass or
/// fail chose a case.
pub fn cases(hidden: bool) -> Vec<Vec<u32>> {
    let mut v: Vec<Vec<u32>> = VISIBLE.iter().map(|c| c.to_vec()).collect();
    if hidden {
        v.extend(HIDDEN.iter().map(|c| c.to_vec()));
    }
    v
}

/// The output the text shows for each visible case (one valid output among many): the role of
/// `Task::expected` for a contract task. `None` for any other input.
pub fn example(input: &[u32]) -> Option<&'static [u32]> {
    VISIBLE
        .iter()
        .position(|c| *c == input)
        .and_then(|i| EXAMPLES.get(i))
        .copied()
}

const EXAMPLES: [&[u32]; 3] = [
    &[0, 0, 0, 1, 0, 0, 0, 2, 2, 1, 1, 3, 2, 0, 2, 0, 4294967295],
    &[0, 0, 0, 0, 1, 0, 0, 0, 4294967295, 0, 0, 2],
    &[0, 0, 0, 1, 0, 2, 1, 2, 0, 3, 0, 4, 1, 2, 1, 5, 0, 5],
];

/// Whether `c` is within the text's input limits (header ranges, at most 128 words, well
/// formed, FREE and READ of live snapshots, at most 4 live).
pub fn within(c: &[u32]) -> bool {
    !matches!(check::check(c, &[]), Err(v) if v.property == "input")
}

const VISIBLE: [&[u32]; 3] = [
    &[3, 2, 1, 2, 1, 1, 10, 1, 2, 20, 3, 1, 1, 1, 11, 3, 1, 3, 3],
    &[3, 2, 2, 3, 1, 1, 5, 4, 2, 1, 6, 1, 1, 3, 1, 5, 1, 2, 1],
    &[
        3, 2, 2, 3, 1, 1, 1, 1, 1, 2, 1, 1, 3, 1, 1, 4, 1, 1, 5, 1, 1, 6, 3, 1,
    ],
];

const HIDDEN: [&[u32]; 23] = [
    &[
        3, 2, 1, 2, 1, 1, 0, 1, 8, 0, 2, 8, 1, 1, 0, 1, 8, 0, 2, 8, 1, 1, 0, 1, 8, 0, 2, 8, 1, 1,
        0, 1, 8, 0, 2, 8, 1, 1, 0, 1, 8, 0, 2, 8, 1, 1, 0, 1, 8, 0, 2, 8, 3, 1, 3, 8,
    ],
    &[
        4, 2, 1, 3, 1, 1, 1, 1, 2, 2, 1, 3, 3, 1, 4, 9, 1, 4, 9, 1, 4, 9, 1, 4, 9, 1, 4, 9, 1, 4,
        9, 1, 4, 9, 1, 4, 9, 3, 1, 3, 2, 3, 3,
    ],
    &[
        4, 2, 2, 2, 1, 1, 1, 4, 1, 1, 2, 4, 1, 1, 3, 2, 1, 6, 1, 1, 6, 2, 1, 5, 1, 1, 1, 4, 1, 1,
        5, 6, 2, 1, 3, 1,
    ],
    &[
        3, 3, 1, 1, 1, 1, 0, 1, 2, 0, 1, 1, 0, 1, 2, 0, 1, 1, 0, 1, 2, 0, 1, 1, 0, 1, 2, 0, 1, 1,
        0, 1, 2, 0, 1, 1, 0, 1, 2, 0, 1, 1, 0, 1, 2, 0, 1, 1, 0, 1, 2, 0, 3, 1, 3, 2,
    ],
    &[
        5, 2, 1, 8, 4, 1, 1, 1, 1, 2, 2, 2, 1, 2, 2, 1, 1, 1, 1, 2, 2, 2, 1, 2, 2, 1, 1, 1, 1, 2,
        2, 2, 1, 2, 2, 1, 1, 1, 1, 2, 2, 2, 1, 2, 2, 6, 1, 1, 3, 1,
    ],
    &[
        3, 4, 2, 3, 3, 1, 3, 1, 3, 1, 3, 8, 3, 8, 3, 1, 1, 1, 597, 1, 8, 565, 2, 8, 3, 1, 1, 8,
        907, 3, 8, 2, 8, 2, 1, 2, 15, 1, 8, 24, 1, 1, 90, 3, 1, 1, 8, 947, 4, 2, 15, 3, 1, 3, 8, 5,
        1, 1, 1, 46, 2, 8, 4, 2, 8, 1, 8, 920, 6, 2, 15, 2, 15, 1, 8, 147, 1, 8, 970, 1, 1, 114,
    ],
    &[
        4, 3, 2, 3, 3, 8, 1, 1, 803, 1, 1, 349, 4, 2, 1, 1, 1, 961, 3, 8, 6, 1, 8, 6, 1, 8, 2, 1,
        3, 8, 3, 1, 6, 1, 8, 1, 1, 184, 3, 1, 1, 1, 989, 2, 8, 6, 1, 8, 1, 1, 969, 4, 6, 1, 8, 1,
        1, 65, 1, 1, 423, 1, 1, 343, 4, 4, 1, 1, 21, 1, 1, 905,
    ],
    &[
        3, 2, 1, 2, 3, 1, 1, 1, 868, 1, 1, 435, 1, 1, 870, 1, 1, 819, 2, 1, 1, 1, 7, 1, 1, 688, 3,
        1, 1, 1, 339, 1, 1, 811, 1, 1, 416, 2, 1, 1, 1, 486, 1, 1, 685, 4, 4, 2, 1, 1, 1, 573, 1,
        1, 108, 1, 1, 662, 1, 1, 284, 1, 1, 60, 2, 1, 1, 1, 649, 6, 2, 1, 1, 1, 634, 2, 8, 1, 1,
        414, 3, 1, 2, 1,
    ],
    &[
        3, 2, 2, 3, 3, 1, 1, 1, 727, 1, 1, 395, 3, 1, 2, 8, 3, 1, 2, 8, 1, 1, 981, 3, 1, 3, 1, 2,
        8, 3, 1, 2, 8, 3, 1, 3, 8, 4, 1, 1, 20, 6, 1, 1, 3, 1, 1, 1, 582, 1, 1, 711, 1, 1, 664, 1,
        1, 512, 1, 1, 295, 1, 1, 235, 1, 1, 702, 1, 1, 132, 1, 1, 428, 3, 1, 1, 1, 232,
    ],
    &[
        4, 2, 1, 1, 3, 8, 3, 1, 1, 1, 303, 2, 8, 2, 8, 4, 2, 1, 3, 8, 2, 15, 2, 15, 3, 8, 2, 8, 1,
        8, 152, 1, 1, 306, 3, 8, 1, 8, 601, 3, 15, 3, 15, 1, 8, 795, 1, 1, 448, 2, 15, 1, 8, 859,
        2, 8, 1, 1, 611, 1, 1, 78,
    ],
    &[
        4, 3, 1, 4, 1, 8, 492, 4, 1, 1, 775, 1, 1, 870, 1, 8, 808, 3, 1, 3, 8, 2, 15, 6, 1, 15, 4,
        6, 2, 8, 6, 2, 8, 6, 1, 15, 3, 1, 3, 1, 1, 1, 894, 6, 2, 8, 1, 8, 662, 2, 15, 5, 2, 1, 8,
        928, 1, 1, 530, 1, 8, 729, 6, 1, 1, 4,
    ],
    &[
        4, 2, 1, 3, 3, 15, 3, 15, 3, 8, 2, 1, 1, 1, 918, 1, 1, 417, 2, 15, 3, 8, 1, 1, 199, 3, 8,
        3, 8, 1, 8, 400, 3, 8, 1, 1, 877, 1, 8, 6, 3, 15, 2, 1, 3, 1, 2, 15, 1, 1, 971,
    ],
    &[
        4, 4, 1, 1, 1, 1, 569, 1, 15, 825, 1, 15, 15, 3, 8, 3, 8, 3, 8, 2, 1, 2, 1, 3, 22, 1, 8,
        240, 2, 1, 3, 22, 1, 8, 37,
    ],
    &[
        3, 3, 3, 5, 3, 1, 3, 1, 3, 1, 1, 1, 846, 1, 1, 329, 1, 1, 703, 1, 1, 379, 1, 1, 365, 2, 1,
        3, 8, 3, 1, 1, 1, 591, 1, 1, 415, 1, 1, 189, 3, 8, 3, 1,
    ],
    &[
        5, 2, 1, 4, 1, 15, 499, 1, 8, 884, 1, 22, 150, 3, 1, 3, 22, 1, 8, 348, 3, 15, 1, 22, 386,
        3, 1, 2, 15, 3, 22, 1, 22, 925, 3, 22,
    ],
    &[
        5, 2, 3, 4, 3, 8, 3, 15, 1, 1, 551, 1, 8, 329, 1, 1, 558, 3, 15, 2, 15, 2, 8, 3, 1, 3, 8,
        4, 4, 1, 1, 208, 3, 15,
    ],
    &[
        3, 2, 1, 1, 4, 3, 1, 3, 1, 4, 5, 1, 1, 1, 497, 4, 1, 1, 608, 1, 1, 147, 6, 3, 8, 1, 1, 845,
        1, 1, 9, 2, 8, 3, 1, 1, 1, 949, 2, 1, 5, 3, 2, 8, 1, 1, 658,
    ],
    &[
        5, 2, 3, 2, 3, 1, 3, 8, 1, 1, 775, 2, 8, 2, 1, 1, 1, 324, 1, 1, 927, 1, 8, 658, 1, 8, 186,
        4, 4, 1, 8, 333, 6, 1, 1, 1, 1, 711, 1, 8, 487, 3, 1, 1, 8, 685,
    ],
    &[
        3, 4, 2, 4, 3, 1, 1, 1, 547, 1, 1, 321, 1, 1, 403, 1, 1, 883, 1, 1, 660, 3, 1, 3, 1, 2, 8,
        1, 1, 347, 2, 8, 3, 8, 3, 1, 2, 8, 2, 1, 3, 1, 1, 1, 303, 3, 1, 1, 1, 926, 3, 8,
    ],
    &[
        5, 2, 3, 2, 1, 1, 749, 3, 1, 1, 1, 425, 1, 1, 366, 3, 8, 2, 1, 4, 6, 1, 8, 1, 1, 731, 1, 1,
        312, 6, 1, 8, 1, 1, 636, 3, 8, 1, 1, 522, 1, 1, 423, 2, 8, 1, 1, 916,
    ],
    &[
        4, 2, 2, 3, 1, 8, 364, 2, 8, 1, 8, 439, 1, 8, 103, 3, 1, 3, 8, 1, 1, 396, 1, 8, 291, 1, 8,
        870, 1, 8, 40, 1, 8, 332, 1, 8, 130, 3, 8,
    ],
    &[
        3, 2, 1, 3, 1, 1, 478, 3, 1, 2, 1, 4, 2, 8, 3, 8, 1, 1, 927, 6, 1, 8, 3, 8, 6, 1, 8, 5, 1,
        3, 1, 4,
    ],
    &[
        3, 2, 2, 1, 4, 6, 1, 8, 2, 1, 1, 1, 115, 2, 1, 4, 2, 8, 1, 1, 913, 2, 1, 3, 8, 1, 1, 654,
        3, 8, 1, 1, 336, 2, 1, 5, 1, 2, 1, 3, 8, 1, 1, 52, 1, 1, 635, 1, 1, 138,
    ],
];
/// The plausible mistakes of each reference (ADR-0008 decision 1; `super::Mutation`): each must
/// make the reference fail the checker on at least 2 cases, in every language.
pub static MUTATIONS: &[Mutation] = &[
    Mutation {
        lang: "python",
        file: "commands.py",
        from: "if any(self.store.key_of(n) == key for _, n in self.chip.records()):",
        to: "if False:",
        why: "notomb: a DEL never writes a delete record, so an older value record of the key \
              shows it again",
    },
    Mutation {
        lang: "python",
        file: "commands.py",
        from: "return [self.locate(self.store.version(a[0]))]",
        to: "return [NONE if self.store.version(a[0]) is None else next(addr for addr, n in \
             self.chip.records() if self.store.records[n].is_value and self.store.key_of(n) == \
             a[0])]",
        why: "oldver: a GET names the first slot holding any value record of the key",
    },
    Mutation {
        lang: "python",
        file: "keep.py",
        from: "store.version(k) == n or store.pinned_by_snapshot(k, n)",
        to: "store.version(k) == n",
        why: "nosnap: cleaning keeps only the store's current versions, not the snapshots'",
    },
    Mutation {
        lang: "ts",
        file: "commands.ts",
        from: "if (!onChip) return NONE;",
        to: "return NONE;",
        why: "notomb: a DEL never writes a delete record, so an older value record of the key \
              shows it again",
    },
    Mutation {
        lang: "ts",
        file: "commands.ts",
        from: "return [this.locate(this.book.store.get(a))];",
        to: "return [this.book.store.has(a) ? this.chip.slots.findIndex((x) => x !== null && \
             this.book.records.get(x)!.isValue && this.book.keyOf(x) === a) : NONE];",
        why: "oldver: a GET names the first slot holding any value record of the key",
    },
    Mutation {
        lang: "ts",
        file: "needed.ts",
        from: "return book.store.get(key) === rec || book.pinned(key, rec);",
        to: "return book.store.get(key) === rec;",
        why: "nosnap: cleaning keeps only the store's current versions, not the snapshots'",
    },
    Mutation {
        lang: "A",
        file: "main.onu",
        from: "if !chip::has_key(c, r, cmd.key) {",
        to: "if true {",
        why: "notomb: a DEL never writes a delete record, so an older value record of the key \
              shows it again",
    },
    Mutation {
        lang: "A",
        file: "main.onu",
        from: "return Some(locate(c, store::version(st, cmd.key)));",
        to: "if !store::has(st, cmd.key) {
            return Some(NONE);
        }
        for a in 0..c.p * c.s {
            let x = c.slot[a];
            if x != 0 && records::is_value(r, x) && records::key(r, x) == cmd.key {
                return Some(a);
            }
        }
        return Some(NONE);",
        why: "oldver: a GET names the first slot holding any value record of the key",
    },
    Mutation {
        lang: "A",
        file: "needed.onu",
        from: "return store::pins(st, k, n);",
        to: "return store::version(st, k) == n;",
        why: "nosnap: cleaning keeps only the store's current versions, not the snapshots'",
    },
    Mutation {
        lang: "rust",
        file: "device.rs",
        from: "self.write_record(number, key, Kind::Delete)?",
        to: "Answer::Missing",
        why: "notomb: a DEL never writes a delete record, so an older value record of the key \
              shows it again",
    },
    Mutation {
        lang: "rust",
        file: "device.rs",
        from: "self.locate(self.store.current(key))?",
        to: "self.locate(self.store.current(key).and_then(|_| self.chip.occupied().map(|(_, r)| \
             r).find(|&r| self.records.get(r) == Record { key, kind: Kind::Value })))?",
        why: "oldver: a GET names the first slot holding any value record of the key",
    },
    Mutation {
        lang: "rust",
        file: "needed.rs",
        from: "Kind::Value => self.store.holds(record.key, number),",
        to: "Kind::Value => self.store.current(record.key) == Some(number),",
        why: "nosnap: cleaning keeps only the store's current versions, not the snapshots'",
    },
];
