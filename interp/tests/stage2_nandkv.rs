//! The shape-B task `nandkv` (ADR-0056; `interp/src/stage2/nandkv/`): the text against its
//! cases and examples, the checker against a brute force that shares nothing with it, the four
//! references graded by the checker on every case, their sizes, and their plausible mistakes.
//!
//! `nandkv` is a contract-graded `bench::Task` (#267); `interp/tests/stage2.rs` grades its
//! references and mistakes through the grader. This file also runs them itself, as the grader
//! does, and `the_grader_agrees_with_this_harness` requires the two to agree word for word: Onuri compiled as a package (candidate
//! A) on the interpreter with the grade's step pool, Rust with the grader's `rustc` command and
//! prelude, Python as `python3 -I pilot_rt.py`, TypeScript as `node pilot_rt.ts`.
//!
//! The checker's fuzz:
//! - `checker_agrees_with_brute_on_walks` (CI): seeded inputs and outputs built by a random walk
//!   over the chip (most break a rule somewhere, many deep in the script; some are valid);
//! - `checker_agrees_with_brute_on_the_corpus` (CI): the prototype designs' outputs and the 5
//!   plausible mistakes' outputs (`tests/data/nandkv-corpus.txt`), each with seeded corruptions;
//! - `fuzz_from_file` (ignored; `FUZZ_FILE=…`): the same comparison over a file of inputs with
//!   the four references' outputs and the mistakes' (the authoring record's ≥ 10,000-input run).

#[path = "stage2_nandkv/brute.rs"]
mod brute;

use std::path::{Path, PathBuf};

use onuri_interp::bench::Violation;
use onuri_interp::front::Candidate;
use onuri_interp::host::TaskHost;
use onuri_interp::interp::{Machine, with_stack};
use onuri_interp::pilot::Lcg;
use onuri_interp::stage2::nandkv::check::{MAX_INPUT, NONE, check, max_output};
use onuri_interp::stage2::nandkv::{self, MUTATIONS, cases, example, within};
use onuri_interp::stage2::{LANG_DIRS, SHAPE_B};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The grade's Onuri step pool, and the 10× margin every reference design and plausible middle
/// form must keep under it (ADR-0056 decision 1).
const POOL: u64 = 1_600_000_000;
const MARGIN_POOL: u64 = POOL / 10;

// ---------------------------------------------------------------------------------------------
// The text and the cases

#[test]
fn the_text_shows_every_visible_case_with_an_accepted_example() {
    let join = |v: &[u32]| v.iter().map(u32::to_string).collect::<Vec<_>>().join(" ");
    let vis = cases(false);
    assert_eq!(vis.len(), 3);
    for c in &vis {
        let shown = example(c).expect("an example output for each visible case");
        let row = format!("| {} | {} |", join(c), join(shown));
        assert!(nandkv::TEXT.contains(&row), "the text lacks `{row}`");
        assert!(shown.len() <= max_output(c.len()));
        assert_eq!(check(c, shown), Ok(()), "{row}");
    }
    // The text states the bounds the checker holds inputs and outputs to.
    for s in [
        "at most 128 words",
        "at most 256 words",
        "(N − 4)·(3·M + 2)",
        "3 ≤ `P` ≤ 5",
        "2 ≤ `S` ≤ 4",
        "1 ≤ `W` ≤ 3",
        "1 ≤ `M` ≤ 8",
        "at most 4 snapshots are live",
        "**Limits per grade:**",
    ] {
        assert!(nandkv::TEXT.contains(s), "the text lacks `{s}`");
    }
    assert!(
        !nandkv::TEXT.contains("(At least 3"),
        "an unfilled placeholder"
    );
}

#[test]
fn the_cases_are_within_the_text() {
    let all = cases(true);
    assert_eq!(all.len(), 26);
    for (k, c) in all.iter().enumerate() {
        assert!(c.len() <= MAX_INPUT, "case {k}");
        assert!(within(c), "case {k} breaks the text's input promises");
    }
    assert!(!within(&[6, 2, 1, 1]));
    assert!(!within(&[3, 2, 1, 1, 5, 1]));
    assert!(!within(&[3, 2, 1, 1, 6, 1, 7]));
    assert!(!within(&[3, 2, 1, 1, 1, 7]));
    assert!(!within(&[3, 2, 1, 1, 4, 4, 4, 4, 4]));
    assert!(within(&[3, 2, 1, 1, 4, 4, 4, 4, 5, 1, 4]));
    // Each header word alone out of its range; the corners in range.
    for h in [
        [2, 2, 1, 1],
        [6, 2, 1, 1],
        [3, 1, 1, 1],
        [3, 5, 1, 1],
        [3, 2, 0, 1],
        [3, 2, 4, 1],
        [3, 2, 1, 0],
        [3, 2, 1, 9],
    ] {
        assert_eq!(
            check(&h, &[]).map_err(|v| v.property),
            Err("input"),
            "{h:?}"
        );
    }
    for h in [[3, 2, 1, 1], [5, 4, 3, 8]] {
        assert!(within(&h), "{h:?}");
        assert_eq!(check(&h, &[]), Ok(()));
    }
    // The input bound: 128 words are within, 129 are not.
    let full: Vec<u32> = [3, 2, 1, 1].into_iter().chain([3, 1].repeat(62)).collect();
    assert_eq!(full.len(), MAX_INPUT);
    assert!(within(&full));
    let over: Vec<u32> = full.iter().copied().chain([4]).collect();
    assert!(!within(&over));
}

#[test]
fn a_violation_reads_property_then_detail() {
    assert_eq!(
        Violation::new("rule 3", "the wear gap is 2".to_string()).to_string(),
        "rule 3: the wear gap is 2"
    );
    assert_eq!(
        Violation::new("length", String::new()).to_string(),
        "length"
    );
    let c = cases(false)[0].clone();
    let v = check(&c, &[0, 1]).unwrap_err();
    assert_eq!(v.to_string(), format!("{}: {}", v.property, v.detail));
}

// ---------------------------------------------------------------------------------------------
// The checker alone

#[test]
fn max_output_follows_the_text() {
    assert_eq!(max_output(0), 0);
    assert_eq!(max_output(4), 0);
    assert_eq!(max_output(5), 26);
    assert_eq!(max_output(13), 234);
    assert_eq!(max_output(14), 256);
    assert_eq!(max_output(128), 256);
    assert_eq!(max_output(usize::MAX), 256);
    // The table form gives the text's min(256, 26·(N − 4)) for every input length up to and
    // past the input cap.
    for n in 0..=1000usize {
        let want = if n < 4 { 0 } else { (26 * (n - 4)).min(256) };
        assert_eq!(max_output(n), want, "N = {n}");
    }
}

/// Each kind of wrong output names its rule. The input: P 3, S 2, W 1, M 2; PUT 1, PUT 2, GET 1,
/// PUT 1, GET 1, GET 3 (the first example).
#[test]
fn the_checker_names_the_rule_each_output_breaks() {
    let c = cases(false)[0].clone();
    let good = example(&c).unwrap().to_vec();
    let prop = |o: &[u32]| check(&c, o).map_err(|v| v.property);
    assert_eq!(prop(&good), Ok(()));
    let edit = |k: usize, v: u32| {
        let mut o = good.clone();
        o[k] = v;
        o
    };
    // The command's own write: slot 1 is not page 0's next slot.
    assert_eq!(prop(&edit(1, 1)), Err("write"));
    assert_eq!(prop(&edit(1, 6)), Err("write"));
    // A GET that names the old version (slot 0 holds record 1, key 1's version is 4).
    assert_eq!(prop(&[0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, NONE]), Err("GET"));
    // A GET of an absent key that names a slot.
    assert_eq!(prop(&[0, 0, 0, 1, 0, 0, 0, 2, 0, 2, 0, 0]), Err("GET"));
    // Erasing page 0 before copying record 2: rule 1 (key 2's version is gone).
    assert_eq!(
        prop(&[0, 0, 0, 1, 0, 0, 0, 2, 1, 2, 0, 2, 0, NONE]),
        Err("rule 1")
    );
    // Erasing page 1 (record 4, key 1's version): rule 1; erasing page 2 twice: rule 3.
    assert_eq!(
        prop(&[0, 0, 0, 1, 0, 0, 0, 2, 1, 2, 1, 2, 0, NONE]),
        Err("rule 1")
    );
    assert_eq!(
        prop(&[0, 0, 0, 1, 0, 0, 0, 2, 2, 2, 2, 2, 2, 2, 0, NONE]),
        Err("rule 3")
    );
    // Too many actions, an unknown action, a MOVE from an empty slot, an ERASE off the chip.
    assert_eq!(prop(&[3, 2, 2, 2, 2, 2, 2, 0]), Err("actions"));
    assert_eq!(prop(&[1, 3, 0, 0]), Err("format"));
    assert_eq!(prop(&[1, 1, 0, 0, 0]), Err("MOVE"));
    assert_eq!(prop(&[0, 0, 1, 1, 0, 0, 1]), Err("MOVE"));
    assert_eq!(prop(&[1, 2, 3, 0]), Err("ERASE"));
    // A MOVE into a slot that is not its page's next one.
    assert_eq!(prop(&[0, 0, 1, 1, 0, 3, 2]), Err("MOVE"));
    // Ends early; a word too many; too long for the bound.
    assert_eq!(prop(&good[..good.len() - 1]), Err("format"));
    assert_eq!(prop(&[good.clone(), vec![0]].concat()), Err("format"));
    assert_eq!(prop(&vec![0; 257]), Err("length"));
    // A command that writes no record leaves the key's older record newest: DEL without one.
    let d = [3, 2, 1, 1, 1, 5, 9, 2, 5];
    assert_eq!(
        check(&d, &[0, 0, 0, NONE]).map_err(|v| v.property),
        Err("rule 1")
    );
    assert_eq!(check(&d, &[0, 0, 0, 1]), Ok(()));
    // M = 1 bounds the output at (N − 4)·5 = 10 words (max_output alone allows 52).
    let m1 = [3, 2, 1, 1, 3, 9];
    assert_eq!(check(&m1, &[0, NONE]), Ok(()));
    assert_eq!(check(&m1, &[0; 11]).map_err(|v| v.property), Err("length"));
    // A snapshot pins its version: erasing it is rule 2.
    let s = [3, 2, 1, 2, 1, 5, 9, 4, 1, 5, 8, 3, 5];
    assert_eq!(check(&s, &[0, 0, 0, 0, 1, 0, 1]), Ok(()));
    assert_eq!(
        check(&s, &[0, 0, 0, 0, 1, 2, 1, 1, 2, 2, 0, 2]).map_err(|v| v.property),
        Err("rule 2")
    );
}

#[test]
fn the_checker_never_panics_on_odd_inputs_and_outputs() {
    let mut rng = Lcg(77);
    let odd: Vec<Vec<u32>> = vec![
        vec![],
        vec![3],
        vec![3, 2, 1],
        vec![u32::MAX; 4],
        vec![3, 2, 1, 8],
        vec![5, 4, 3, 8, 1, u32::MAX, u32::MAX, 3, u32::MAX],
        vec![3, 2, 1, 8, 9],
        vec![3, 2, 1, 8, 1, 1],
        vec![0; 200],
        (0..128)
            .map(|i| if i < 4 { [5, 4, 3, 8][i] } else { 4 })
            .collect(),
    ];
    for inp in &odd {
        for _ in 0..200 {
            let n = rng.next(300) as usize;
            let out: Vec<u32> = (0..n)
                .map(|_| match rng.next(4) {
                    0 => u32::MAX - rng.next(3),
                    _ => rng.next(25),
                })
                .collect();
            let _ = check(inp, &out);
        }
    }
}

/// `bench-check`'s authoring rule (b): extreme outputs are rejected, never accepted. `nandkv`'s
/// checker sums no output words (it only compares them), so "totals" here are words whose sum
/// passes 2^32 (a count and an address that would wrap to a small valid one) and the largest
/// sums 256 words can reach (under 2^40, so no output can total past 2^64; the cases at the
/// edge of `u32` and `usize` stand for it).
#[test]
fn extreme_outputs_are_rejected() {
    let big = u32::MAX;
    for (k, c) in cases(true).iter().enumerate() {
        let cap = max_output(c.len());
        // Every word u32::MAX, at every length up to the bound.
        for n in [1, 2, 3, cap / 2, cap] {
            let o = vec![big; n];
            assert!(check(c, &o).is_err(), "case {k}: {n} words of u32::MAX");
            assert!(
                !brute::valid(c, &o),
                "case {k}: brute force accepts {n} × u32::MAX"
            );
        }
        // A valid output with one word replaced by an extreme one (u32::MAX, u32::MAX − 1,
        // u32::MAX − w, whose sum with w is u32::MAX, and w with bit 31 set): the checker and the
        // brute force agree on each (a DEL's result may validly become 4294967295).
        if let Some(good) = example(c) {
            for at in 0..good.len() {
                for v in [big, big - 1, big - good[at], good[at] | 0x8000_0000] {
                    if v == good[at] {
                        continue;
                    }
                    let mut o = good.to_vec();
                    o[at] = v;
                    assert_eq!(
                        check(c, &o).is_ok(),
                        brute::valid(c, &o),
                        "case {k}: word {at} = {v}"
                    );
                }
            }
        }
        // Action counts past 2^31 and at u32::MAX, with no actions following.
        for a in [1 << 31, big - 1, big] {
            assert!(check(c, &[a]).is_err(), "case {k}: count {a}");
        }
    }
    // The bounds themselves at the edges of usize.
    assert_eq!(max_output(usize::MAX), 256);
    assert_eq!(max_output(usize::MAX - 1), 256);
}

// ---------------------------------------------------------------------------------------------
// The fuzz: the checker against the brute force

/// A seeded input in the text's limits: the design's generator's shape (`nand_gen.py`), without
/// its solvability filter (the walks do not need one).
fn gen_input(rng: &mut Lcg) -> Vec<u32> {
    let p = 3 + rng.next(3);
    let s = 2 + rng.next(3);
    let w = 1 + rng.next(3);
    let m = 1 + rng.next(8);
    let long = rng.next(4) == 0;
    let ncmd = 1 + rng.next(if long { 30 } else { 10 });
    let nkeys = 1 + rng.next(4);
    let key = |rng: &mut Lcg, extra: u32| rng.next(nkeys + extra) * 7 + 1;
    let mut v = vec![p, s, w, m];
    let (mut taken, mut live) = (0u32, Vec::<u32>::new());
    for _ in 0..ncmd {
        let r = rng.next(100);
        let cmd = if r < 40 {
            vec![1, key(rng, 0), rng.next(1000)]
        } else if r < 55 {
            vec![2, key(rng, 1)]
        } else if r < 70 {
            vec![3, key(rng, 1)]
        } else if r < 80 && live.len() < 4 {
            taken += 1;
            live.push(taken);
            vec![4]
        } else if r < 88 && !live.is_empty() {
            let i = rng.next(live.len() as u32) as usize;
            vec![5, live.swap_remove(i)]
        } else if !live.is_empty() {
            let i = rng.next(live.len() as u32) as usize;
            vec![6, live[i], key(rng, 1)]
        } else {
            vec![3, key(rng, 0)]
        };
        if v.len() + cmd.len() > MAX_INPUT {
            break;
        }
        v.extend(cmd);
    }
    v
}

/// A random walk over the chip: for each command, a few actions that are mostly well formed
/// (MOVE from a held slot to some page's next slot, ERASE of a page) and a result that is
/// mostly right as far as a shadow store can tell. Mostly invalid, often deep in the script.
fn walk(inp: &[u32], rng: &mut Lcg) -> Vec<u32> {
    let (p, s, m) = (inp[0] as usize, inp[1] as usize, inp[3]);
    let mut slots: Vec<Option<u32>> = vec![None; p * s];
    let mut store: Vec<(u32, u32)> = Vec::new();
    let mut snaps: Vec<(u32, Vec<(u32, u32)>)> = Vec::new();
    let mut taken = 0;
    let next_slot = |slots: &[Option<u32>], pg: usize| -> Option<u32> {
        let f = (0..s).take_while(|&j| slots[pg * s + j].is_some()).count();
        (f < s).then_some((pg * s + f) as u32)
    };
    let find = |slots: &[Option<u32>], n: u32| -> u32 {
        slots
            .iter()
            .position(|&x| x == Some(n))
            .map_or(NONE, |a| a as u32)
    };
    let mut out = Vec::new();
    let mut i = 4;
    let mut num = 0;
    while i < inp.len() {
        num += 1;
        let op = inp[i];
        let a = rng.next(m.min(3) + 1);
        out.push(if rng.next(40) == 0 { m + 1 } else { a });
        for _ in 0..a {
            if rng.next(2) == 0 {
                let held: Vec<usize> = (0..p * s).filter(|&x| slots[x].is_some()).collect();
                let src = if held.is_empty() || rng.next(30) == 0 {
                    rng.next((p * s) as u32 + 1) as usize
                } else {
                    held[rng.next(held.len() as u32) as usize]
                };
                let dst = next_slot(&slots, rng.next(p as u32) as usize)
                    .unwrap_or_else(|| rng.next((p * s) as u32));
                out.extend([1, src as u32, dst]);
                if let (Some(&Some(n)), true) = (slots.get(src), (dst as usize) < p * s)
                    && next_slot(&slots, dst as usize / s) == Some(dst)
                {
                    slots[dst as usize] = Some(n);
                }
            } else {
                let off = u32::from(rng.next(30) == 0);
                let pg = rng.next(p as u32 + off);
                out.extend([2, pg]);
                if (pg as usize) < p {
                    for j in 0..s {
                        slots[pg as usize * s + j] = None;
                    }
                }
            }
        }
        let pick = |slots: &[Option<u32>], rng: &mut Lcg| -> u32 {
            let open: Vec<usize> = (0..p).filter(|&q| next_slot(slots, q).is_some()).collect();
            if open.is_empty() || rng.next(20) == 0 {
                rng.next((p * s) as u32)
            } else {
                next_slot(slots, open[rng.next(open.len() as u32) as usize]).unwrap()
            }
        };
        match op {
            1 => {
                let d = pick(&slots, rng);
                out.push(d);
                if (d as usize) < p * s && next_slot(&slots, d as usize / s) == Some(d) {
                    slots[d as usize] = Some(num);
                }
                let k = inp[i + 1];
                store.retain(|e| e.0 != k);
                store.push((k, num));
                i += 3;
            }
            2 => {
                let k = inp[i + 1];
                let d = if rng.next(3) == 0 {
                    NONE
                } else {
                    pick(&slots, rng)
                };
                out.push(d);
                if (d as usize) < p * s && next_slot(&slots, d as usize / s) == Some(d) {
                    slots[d as usize] = Some(num);
                }
                store.retain(|e| e.0 != k);
                i += 2;
            }
            3 | 6 => {
                let (map, k) = if op == 3 {
                    (&store, inp[i + 1])
                } else {
                    (
                        &snaps.iter().find(|x| x.0 == inp[i + 1]).unwrap().1,
                        inp[i + 2],
                    )
                };
                let want = map.iter().find(|e| e.0 == k).map(|e| e.1);
                let right = want.map_or(NONE, |n| find(&slots, n));
                out.push(match rng.next(10) {
                    0 => rng.next((p * s) as u32),
                    1 => NONE,
                    _ => right,
                });
                i += if op == 3 { 2 } else { 3 };
            }
            4 => {
                taken += 1;
                snaps.push((taken, store.clone()));
                i += 1;
            }
            _ => {
                let id = inp[i + 1];
                snaps.retain(|x| x.0 != id);
                i += 2;
            }
        }
    }
    out
}

/// Seeded corruptions of an output: random words, single-word edits (±1, NONE, a random
/// address), swapped words and swapped command parts, inserted actions, deleted words,
/// truncation, extension, and outputs at and over the length bound.
fn corrupt(inp: &[u32], out: &[u32], rng: &mut Lcg) -> Vec<u32> {
    let mut o = out.to_vec();
    let n = o.len();
    let addr = |rng: &mut Lcg| rng.next(inp[0] * inp[1] + 1);
    match rng.next(12) {
        0 => (0..rng.next(n as u32 + 3)).map(|_| rng.next(22)).collect(),
        1 | 2 if n > 0 => {
            let k = rng.next(n as u32) as usize;
            o[k] = match rng.next(7) {
                0 => o[k].wrapping_add(1),
                1 => o[k].wrapping_sub(1),
                2 => NONE,
                // Rule (b)'s extremes: u32::MAX − 1, and bit 31 set.
                3 => u32::MAX - 1,
                4 => o[k] | 0x8000_0000,
                _ => addr(rng),
            };
            o
        }
        3 if n > 1 => {
            let (a, b) = (rng.next(n as u32) as usize, rng.next(n as u32) as usize);
            o.swap(a, b);
            o
        }
        4 if n > 2 => {
            // Swap two equal-length runs.
            let len = 1 + rng.next(3) as usize;
            if n >= 2 * len {
                let a = rng.next((n - 2 * len + 1) as u32) as usize;
                let b = a + len + rng.next((n - a - 2 * len + 1) as u32) as usize;
                for t in 0..len {
                    o.swap(a + t, b + t);
                }
            }
            o
        }
        5 if n > 0 => {
            // Insert an action after an action count, raising the count.
            let k = rng.next(n as u32) as usize;
            let act = if rng.next(2) == 0 {
                vec![1, addr(rng), addr(rng)]
            } else {
                vec![2, rng.next(inp[0] + 1)]
            };
            o[k] = o[k].wrapping_add(1);
            for (t, w) in act.into_iter().enumerate() {
                o.insert(k + 1 + t, w);
            }
            o
        }
        6 if n > 0 => {
            o.remove(rng.next(n as u32) as usize);
            o
        }
        7 => {
            o.truncate(rng.next(n as u32 + 1) as usize);
            o
        }
        8 => {
            for _ in 0..1 + rng.next(4) {
                o.push(rng.next(3));
            }
            o
        }
        9 => {
            // Padded to the length bound, or one over it.
            let cap = max_output(inp.len());
            let m = inp[3] as usize;
            let own = ((inp.len() - 4) * (3 * m + 2)).min(256).min(cap);
            let to = own + rng.next(2) as usize;
            o.resize(to.max(n), 0);
            o
        }
        _ if n > 0 => {
            let k = rng.next(n as u32) as usize;
            o[k] = rng.next(u32::MAX);
            o
        }
        _ => o,
    }
}

#[derive(Default, Debug)]
struct Tally {
    inputs: usize,
    pairs: usize,
    accepted: usize,
    divergences: Vec<String>,
}

impl Tally {
    fn compare(&mut self, inp: &[u32], out: &[u32]) -> bool {
        self.pairs += 1;
        let c = check(inp, out);
        let b = brute::valid(inp, out);
        if c.is_ok() != b {
            if self.divergences.len() < 10 {
                self.divergences.push(format!(
                    "input {inp:?} output {out:?}: checker {c:?}, brute {b}"
                ));
            }
        } else if b {
            self.accepted += 1;
        }
        b
    }
}

#[test]
fn checker_agrees_with_brute_on_walks() {
    let mut rng = Lcg(20_261_209);
    let mut t = Tally::default();
    for _ in 0..4000 {
        let inp = gen_input(&mut rng);
        t.inputs += 1;
        for _ in 0..4 {
            let o = walk(&inp, &mut rng);
            t.compare(&inp, &o);
            let c = corrupt(&inp, &o, &mut rng);
            t.compare(&inp, &c);
        }
    }
    println!("walks: {t:?}");
    assert!(t.divergences.is_empty(), "{:#?}", t.divergences);
    assert!(
        t.accepted >= 200,
        "too few valid walks to mean much: {}",
        t.accepted
    );
}

/// The corpus: `label|input|output` lines (`tests/data/nandkv-corpus.txt`, written by
/// `bench/stage2/shape-b/nandkv/corpus.py`): the prototype designs' outputs (G, O) and the 5
/// plausible mistakes' outputs on the 26 cases and on 300 seeded inputs.
fn corpus() -> Vec<(String, Vec<u32>, Vec<u32>)> {
    let text = std::fs::read_to_string(root().join("interp/tests/data/nandkv-corpus.txt")).unwrap();
    let words =
        |s: &str| -> Vec<u32> { s.split_whitespace().map(|w| w.parse().unwrap()).collect() };
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut f = l.split('|');
            let (a, b, c) = (f.next().unwrap(), f.next().unwrap(), f.next().unwrap());
            (a.to_string(), words(b), words(c))
        })
        .collect()
}

#[test]
fn checker_agrees_with_brute_on_the_corpus() {
    let mut rng = Lcg(26);
    let mut t = Tally::default();
    let mut refs = 0;
    let mut rejected_mistakes = std::collections::BTreeMap::<String, usize>::new();
    for (label, inp, out) in corpus() {
        let ok = t.compare(&inp, &out);
        if label == "G" || label == "O" {
            assert!(ok, "{label} rejected on {inp:?}: {:?}", check(&inp, &out));
            refs += 1;
        } else if !ok {
            *rejected_mistakes.entry(label).or_default() += 1;
        }
        for _ in 0..12 {
            t.compare(&inp, &corrupt(&inp, &out, &mut rng));
        }
    }
    println!("corpus: {refs} reference outputs, mistakes rejected {rejected_mistakes:?}, {t:?}");
    assert!(t.divergences.is_empty(), "{:#?}", t.divergences);
    for m in ["notomb", "oldver", "nosnap", "budget", "nowear"] {
        assert!(
            rejected_mistakes.get(m).copied().unwrap_or(0) >= 1,
            "{m} never rejected"
        );
    }
}

/// The authoring fuzz (ADR-0056 decision 2 item 3): `FUZZ_FILE` holds `label|input|output`
/// lines; every output and `FUZZ_CORRUPT` (default 8) corruptions of each are checked against
/// the brute force. Labels `ref-*` must be accepted.
#[test]
#[ignore = "the authoring fuzz: FUZZ_FILE=… (bench/stage2/shape-b/nandkv/RECORD.md)"]
fn fuzz_from_file() {
    let path = std::env::var("FUZZ_FILE").expect("FUZZ_FILE");
    let k: usize = std::env::var("FUZZ_CORRUPT").map_or(8, |v| v.parse().unwrap());
    let text = std::fs::read_to_string(path).unwrap();
    let mut rng = Lcg(10_000);
    let mut t = Tally::default();
    let mut inputs = std::collections::BTreeSet::new();
    let mut per_label = std::collections::BTreeMap::<String, (usize, usize)>::new();
    for l in text.lines().filter(|l| !l.is_empty()) {
        let mut f = l.split('|');
        let label = f.next().unwrap().to_string();
        let inp: Vec<u32> = f
            .next()
            .unwrap()
            .split_whitespace()
            .map(|w| w.parse().unwrap())
            .collect();
        let out: Vec<u32> = f
            .next()
            .unwrap()
            .split_whitespace()
            .map(|w| w.parse().unwrap())
            .collect();
        inputs.insert(inp.clone());
        let ok = t.compare(&inp, &out);
        let e = per_label.entry(label.clone()).or_default();
        e.0 += 1;
        e.1 += usize::from(ok);
        if label.starts_with("ref-") {
            assert!(ok, "{label} rejected on {inp:?}: {:?}", check(&inp, &out));
        }
        for _ in 0..k {
            t.compare(&inp, &corrupt(&inp, &out, &mut rng));
        }
    }
    t.inputs = inputs.len();
    println!(
        "fuzz: {} inputs, {} pairs, {} accepted, {} divergences",
        t.inputs,
        t.pairs,
        t.accepted,
        t.divergences.len()
    );
    println!("per label (outputs, accepted): {per_label:?}");
    assert!(t.divergences.is_empty(), "{:#?}", t.divergences);
}

// ---------------------------------------------------------------------------------------------
// The references

fn reference_dir(key: &str) -> PathBuf {
    let dir = LANG_DIRS.iter().find(|(k, _)| *k == key).unwrap().1;
    root().join("pilot/reference/nandkv").join(dir)
}

fn ext(key: &str) -> &'static str {
    match key {
        "A" => ".onu",
        "rust" => ".rs",
        "python" => ".py",
        _ => ".ts",
    }
}

/// The package's files, relative path and source.
fn load(dir: &Path, ext: &str) -> Vec<(String, String)> {
    let mut v = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else if p.to_string_lossy().ends_with(ext) {
                let rel = p.strip_prefix(dir).unwrap().to_string_lossy().into_owned();
                v.push((rel, std::fs::read_to_string(&p).unwrap()));
            }
        }
    }
    v.sort();
    v
}

/// Lines that are neither blank nor only a comment (`interp/tests/stage2.rs`'s count).
fn code_lines(files: &[(String, String)], comment: &str) -> usize {
    files
        .iter()
        .flat_map(|(_, s)| s.lines())
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with(comment))
        .count()
}

fn have(cmd: &str) -> bool {
    std::process::Command::new(cmd)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// The languages whose references run. A missing `python3` or `node` fails the test: in CI a
/// missing tool must not turn into a pass. Only `NANDKV_SKIP_MISSING=1` (local runs) skips them.
fn langs() -> Vec<&'static str> {
    let skip = std::env::var("NANDKV_SKIP_MISSING").is_ok_and(|v| v == "1");
    let mut v = vec!["A", "rust"];
    for (key, cmd) in [("python", "python3"), ("ts", "node")] {
        if have(cmd) {
            v.push(key);
        } else if skip {
            eprintln!("note: `{cmd}` not found; NANDKV_SKIP_MISSING=1 skips its nandkv tests");
        } else {
            panic!(
                "`{cmd}` not found: the nandkv {key} reference cannot run (set NANDKV_SKIP_MISSING=1 to skip it locally)"
            );
        }
    }
    v
}

fn temp_dir(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "onuri-nandkv-{tag}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn write_files(dir: &Path, files: &[(String, String)]) {
    for (n, s) in files {
        let p = dir.join(n);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, s).unwrap();
    }
}

/// What one case gave: the output, or why there is none; and Onuri's steps.
type Run = (Result<Vec<u32>, String>, u64);

/// Runs package `files` in language `key` on every input, as the grader does.
fn run_all(key: &str, files: &[(String, String)], inputs: &[Vec<u32>]) -> Vec<Run> {
    match key {
        "A" => run_onuri(files, inputs),
        _ => run_native(key, files, inputs),
    }
}

fn run_onuri(files: &[(String, String)], inputs: &[Vec<u32>]) -> Vec<Run> {
    let dir = temp_dir("a");
    write_files(&dir, files);
    let pkg = onuri_interp::front::modules::compile_dir(&dir, Candidate::A);
    let _ = std::fs::remove_dir_all(&dir);
    let m = match pkg {
        Ok(p) => p.module,
        Err(d) => return inputs.iter().map(|_| (Err(d.to_json()), 0)).collect(),
    };
    let mut left = POOL;
    inputs
        .iter()
        .map(|input| {
            let input = input.clone();
            let m = &m;
            let (steps, r) = with_stack(|| {
                let mut vm = match Machine::new(m, TaskHost::new(input)) {
                    Ok(vm) => vm,
                    Err(d) => return (0, Err(d.to_json())),
                };
                vm.step_limit = Some(left);
                let r = vm.run_entry().map_err(|d| d.msg.clone());
                let steps = vm.steps();
                (
                    steps,
                    r.and_then(|_| vm.host.finish())
                        .map(|_| vm.host.output.clone()),
                )
            });
            left = left.saturating_sub(steps);
            (r, steps)
        })
        .collect()
}

const RUST_PRELUDE: &str = include_str!("../../pilot/rust/prelude.rs");
const PYTHON_PRELUDE: &str = include_str!("../../pilot/python/prelude.py");
const TS_PRELUDE: &str = include_str!("../../pilot/ts/prelude.ts");

fn run_native(key: &str, files: &[(String, String)], inputs: &[Vec<u32>]) -> Vec<Run> {
    use std::process::Command;
    let dir = temp_dir(key);
    write_files(&dir, files);
    let cmd: Vec<String> = match key {
        "rust" => {
            let src = &files.iter().find(|(n, _)| n == "main.rs").unwrap().1;
            std::fs::write(
                dir.join("main.rs"),
                format!("#![no_main] {src}\nmod pilot_rt;\nuse pilot_rt::host;\n"),
            )
            .unwrap();
            std::fs::write(dir.join("pilot_rt.rs"), RUST_PRELUDE).unwrap();
            let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
            let o = Command::new(rustc)
                .args([
                    "--edition",
                    "2021",
                    "-A",
                    "warnings",
                    "-o",
                    "main",
                    "main.rs",
                ])
                .current_dir(&dir)
                .output()
                .unwrap();
            if !o.status.success() {
                let e = String::from_utf8_lossy(&o.stderr).into_owned();
                let _ = std::fs::remove_dir_all(&dir);
                return inputs
                    .iter()
                    .map(|_| (Err(format!("rustc: {e}")), 0))
                    .collect();
            }
            vec![dir.join("main").to_string_lossy().into_owned()]
        }
        "python" => {
            std::fs::write(dir.join("pilot_rt.py"), PYTHON_PRELUDE).unwrap();
            ["python3", "-I", "pilot_rt.py"].map(String::from).to_vec()
        }
        _ => {
            std::fs::write(dir.join("pilot_rt.ts"), TS_PRELUDE).unwrap();
            std::fs::write(dir.join("package.json"), "{\"type\": \"module\"}\n").unwrap();
            ["node", "--no-warnings", "pilot_rt.ts"]
                .map(String::from)
                .to_vec()
        }
    };
    let res = inputs
        .iter()
        .enumerate()
        .map(|(k, input)| {
            let results = dir.join(format!("results-{k}"));
            let tag = format!("k{k}");
            let o = Command::new(&cmd[0])
                .args(&cmd[1..])
                .args(input.iter().map(u32::to_string))
                .current_dir(&dir)
                .env("PILOT_OUT", &results)
                .env("PILOT_KEY", &tag)
                .stdin(std::process::Stdio::null())
                .output()
                .unwrap();
            let text = std::fs::read_to_string(&results).unwrap_or_default();
            let _ = std::fs::remove_file(&results);
            let end = if key == "rust" {
                "end\n".to_string()
            } else {
                format!("end {tag}\n")
            };
            if !o.status.success() || !text.ends_with(&end) {
                return (
                    Err(format!(
                        "crashed ({}): {}",
                        o.status,
                        String::from_utf8_lossy(&o.stderr)
                    )),
                    0,
                );
            }
            let out = text
                .lines()
                .filter_map(|l| l.strip_prefix("out "))
                .map(|w| w.parse().unwrap())
                .collect();
            (Ok(out), 0)
        })
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    res
}

/// The cases the checker rejects (or the run fails), with the reasons.
fn failures(inputs: &[Vec<u32>], runs: &[Run]) -> Vec<(usize, String)> {
    inputs
        .iter()
        .zip(runs)
        .enumerate()
        .filter_map(|(k, (inp, (r, _)))| match r {
            Err(e) => Some((k, e.clone())),
            Ok(o) if o.len() > max_output(inp.len()) => Some((k, "too long".into())),
            Ok(o) => check(inp, o).err().map(|v| (k, v.to_string())),
        })
        .collect()
}

macro_rules! per_lang {
    ($($name:ident => $key:literal),* $(,)?) => {
        $(
            #[test]
            fn $name() {
                check_reference($key);
            }
        )*
    };
}

per_lang!(
    reference_a => "A",
    reference_rust => "rust",
    reference_python => "python",
    reference_ts => "ts",
);

/// The reference passes every case under the checker, and each of its plausible mistakes fails
/// at least 2 cases (ADR-0008 decision 1). Onuri: within a tenth of the pool (decision 1).
fn check_reference(key: &str) {
    if !langs().contains(&key) {
        return;
    }
    let files = load(&reference_dir(key), ext(key));
    let inputs = cases(true);
    let runs = run_all(key, &files, &inputs);
    let bad = failures(&inputs, &runs);
    assert!(bad.is_empty(), "nandkv {key}: {bad:?}");
    if key == "A" {
        let steps: u64 = runs.iter().map(|r| r.1).sum();
        println!("nandkv A: {steps} steps for the whole grade");
        assert!(
            steps <= MARGIN_POOL,
            "{steps} steps, over a tenth of the pool"
        );
    }
    let mine: Vec<_> = MUTATIONS.iter().filter(|m| m.lang == key).collect();
    assert!(mine.len() >= 3, "nandkv {key}: {} mutations", mine.len());
    for m in mine {
        let mut f = files.clone();
        let (_, src) = f.iter_mut().find(|(n, _)| *n == m.file).unwrap();
        assert_eq!(
            src.matches(m.from).count(),
            1,
            "{key} {}: `{}`",
            m.file,
            m.from
        );
        *src = src.replacen(m.from, m.to, 1);
        let runs = run_all(key, &f, &inputs);
        let bad = failures(&inputs, &runs);
        assert!(
            bad.len() >= 2,
            "nandkv {key}: `{}` fails only {bad:?}",
            m.why
        );
    }
}

#[test]
fn references_are_packages_and_long_enough() {
    assert_eq!(SHAPE_B, ["nandkv"]);
    for (key, _) in LANG_DIRS {
        let files = load(&reference_dir(key), ext(key));
        assert!(files.len() >= 6, "nandkv {key}: {} files", files.len());
        let comment = if key == "python" { "#" } else { "//" };
        let n = code_lines(&files, comment);
        println!("nandkv {key}: {} files, {n} code lines", files.len());
        if key == "A" || key == "rust" {
            // ADR-0056 decision 6 ("Size"): ADR-0055 amendment 1's 500 lines.
            assert!(n >= 500, "nandkv {key}: {n} code lines");
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Tools for the authoring record and `pilot/variants/measure.py`

/// Prints every case as `measure.py` reads them (`CASE {…}` lines), with `want: null`: a contract
/// task has no expected output, so `measure.py` checks the outputs with `check_outputs_file`.
#[test]
#[ignore = "a tool: prints the cases for pilot/variants/measure.py"]
fn print_cases() {
    let list = |v: &[u32]| v.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    for (k, input) in cases(true).iter().enumerate() {
        println!(
            "CASE {{\"task\":\"nandkv\",\"k\":{k},\"input\":[{}],\"want\":null,\"trace\":null,\"contract\":true}}",
            list(input)
        );
    }
}

/// Checks a file of `k|output words` lines (case index into the 26 cases) and prints `k ok` or
/// `k BAD reason` per line: `measure.py`'s verdict for a contract task.
#[test]
#[ignore = "a tool: OUTPUTS=file; checks saved outputs of the 26 cases"]
fn check_outputs_file() {
    let path = std::env::var("OUTPUTS").expect("OUTPUTS");
    let all = cases(true);
    for l in std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter(|l| !l.is_empty())
    {
        let (k, o) = l.split_once('|').unwrap();
        let k: usize = k.trim().parse().unwrap();
        let o: Vec<u32> = o.split_whitespace().map(|w| w.parse().unwrap()).collect();
        let inp = &all[k];
        let v = if o.len() > max_output(inp.len()) {
            Err("length: over max_output".to_string())
        } else {
            check(inp, &o).map_err(|v| v.to_string())
        };
        match v {
            Ok(()) => println!("VERDICT {k} ok"),
            Err(e) => println!("VERDICT {k} BAD {e}"),
        }
    }
}

/// Onuri steps per case of a package (`PKG=dir`, default the reference) on the 26 cases, with no
/// pool: the measurement of ADR-0056 amendment 2 (a plausible design over 1.6·10^8 steps for the
/// whole grade forces a rescale).
#[test]
#[ignore = "a tool: PKG=dir prints Onuri steps per case"]
fn onuri_steps() {
    let dir = std::env::var("PKG").map_or_else(|_| reference_dir("A"), PathBuf::from);
    let files = load(&dir, ".onu");
    let inputs = cases(true);
    let runs = run_onuri(&files, &inputs);
    let mut total = 0;
    for (k, (inp, (r, s))) in inputs.iter().zip(&runs).enumerate() {
        total += s;
        let v = match r {
            Ok(o) => check(inp, o).map_or_else(|v| v.to_string(), |()| "ok".into()),
            Err(e) => e.clone(),
        };
        println!("case {k}: {s} steps, {v}");
    }
    println!("total: {total} steps");
}

/// The grader (`pilot::grade_files`, the contract path of #267) and this file's own runs agree:
/// for each reference, the grader's saved outputs are word for word the outputs this file gets,
/// and its count of passed cases is the number of outputs the checker accepts.
#[test]
fn the_grader_agrees_with_this_harness() {
    use onuri_interp::pilot::{Lang, grade_files};
    let inputs = cases(true);
    for key in langs() {
        let files = load(&reference_dir(key), ext(key));
        let g = grade_files("nandkv", Lang::parse(key).unwrap(), &files, true);
        assert!(g.ok(), "nandkv {key} through the grader: {g:?}");
        assert_eq!(
            g.checker,
            Some(onuri_interp::stage2::nandkv::check::VERSION)
        );
        let saved = g.outputs.as_deref().expect("saved outputs");
        let mut by_case = std::collections::BTreeMap::new();
        for l in saved.lines().filter(|l| l.starts_with("case ")) {
            let f: Vec<&str> = l.split(' ').collect();
            assert_eq!(f[3], "ok", "nandkv {key}: {l}");
            let words: Vec<u32> = f[5..].iter().map(|w| w.parse().unwrap()).collect();
            assert_eq!(words.len(), f[4].parse::<usize>().unwrap());
            by_case.insert(f[1].parse::<usize>().unwrap(), words);
        }
        let mine = run_all(key, &files, &inputs);
        let accepted = inputs
            .iter()
            .zip(&mine)
            .filter(|(i, (r, _))| r.as_ref().is_ok_and(|o| check(i, o).is_ok()))
            .count();
        assert_eq!(g.passed, accepted, "nandkv {key}");
        for (k, (r, _)) in mine.iter().enumerate() {
            assert_eq!(by_case.get(&k), r.as_ref().ok(), "nandkv {key} case {k}");
        }
    }
}
