# `nandkv`: the scale and case set before the re-gate (ADR-0056 amendment 2)

Builder's record for amendment 2 (#266; `judge.md`, `judge2.md`). Everything here is measured;
nothing was decided outside the amendment's rules. The re-gate has not run yet.

## 1. The Onuri port of the Opus gate program (item 1)

**What was ported.** [`gate-2/programs/nandkv-opus/`](gate-2/programs/nandkv-opus/) as Opus wrote
it, file for file: [`design/nandkv/onuri/opus-port/`](design/nandkv/onuri/opus-port/) (6 files,
`reader`, `store`, `chip`, `planner`, `writer`, `main`). As the judge asked (judge2,
recommendation 1), it is not a lighter "equivalent" search:
- the same schedule: beam widths 8, 25, 70, 200, 600, each with the same 8 weight triples, tried
  in order until a plan renders (40 runs at most);
- the same options per node: doing nothing; at depth 0 every page with 3 copy policies, a full
  clean (copies, then ERASE) or a partial copy within the budget; then up to 2 more full cleans of
  the cheapest pages; duplicates dropped by exact layout;
- the same candidates: every option times every distinct (fill, count) target page; one per
  layout up to page order (a map from the sorted layout to the cheapest candidate, insertion order
  kept); the same score (in `f64`); a stable sort; the best `beam` kept;
- **the same copies:** every option and every candidate is a full copy of the chip state (a
  96-word struct), as Python builds new tuples; every SNAP copies the store; every command's
  needed and deleted sets are frozen copies, as Python's `frozenset`s;
- the same final replay (`render`) with every rule checked after every action.

Translations that do not change the search: Python's sets become arrays marked with a
generation number (`Marks`); `_dest_order`'s sort, of which only the first page is used, is a
scan for the same minimum key; the best-candidate `dict` is a `Map` to an index into a `Vec`, so
a replaced candidate keeps its first position as in Python. Python's 40 s deadline is left out
(the interpreter has no clock); it never binds on these cases (Python's slowest case takes 1.4 s).

**Faithfulness check.** The port's output is word for word the Python program's on all 40
gate-2 cases (including the cases that needed schedule entries 3, 5, 8 and 11) and on all 26 new
cases.

**How it was measured.** `origin/main` at `76229d0`, release build. A scratch meter
([`design/nandkv/onuri/stepmeter.rs`](design/nandkv/onuri/stepmeter.rs)) compiles the package as
the grader does (candidate A, `front::modules::compile_dir`) and runs each case on
`interp::Machine` with `host::TaskHost` and `step_limit = Some(u64::MAX)`: the counting of
`pilot::onuri_steps_per_case`. Counts are deterministic: the cases common to the sets below gave the same counts in every run.

| Case set | Opus port, Onuri steps (whole grade) | Largest case | Design G port, Onuri steps | Opus port / G |
|---|---|---|---|---|
| **Before:** gate 2's 40 cases | **2,509,884,095** (1.57 × the whole 1.6·10^9 pool) | 493,040,880 (case 34) | 4,752,139 | 528 |
| **After:** the new 26 cases | **146,406,341** (bar: 1.6·10^8; 8.5 % under) | 13,723,663 (case 9) | 877,793 | 167 |

The Python screen agrees: the Opus program takes 0.27 s of CPU over the new set (bar 0.48 s).
The 40 old cases took 8.3 s on this machine under load (the gate record's 4.1 s was measured
idle). The interpreter took 116 s of wall time over the new set, about 0.8 µs per step.

Design G ([`design/nandkv/onuri/g-port/`](design/nandkv/onuri/g-port/), one file, a
measurement port only) also matches `nand_ref.run` word for word on all 66 cases.

## 2. Design O (ADR-0056 decision 6)

[`design/nandkv/nand_ref_o.py`](design/nandkv/nand_ref_o.py), materially different from G:
- **Offline.** It reads the whole script first and knows when each record stops being needed: a
  value record when its key is written again and every snapshot holding it is freed; a delete
  record at its key's next PUT.
- **Placement by expiry, several pages open.** A record goes to the open page whose records die
  closest to it, so pages tend to die whole. A fresh page is opened only when no open page is
  close and a spare empty page stays in reserve. G keeps one open page and writes in arrival order.
- **Cleaning by lookahead.** It cleans when the free slots would not cover the next 3 commands'
  writes plus a page. A page with nothing needed is erased first, with no copies. Otherwise the
  victim has the fewest needed records, ties going to the page whose needed records live longest.
  G cleans at a fixed threshold and ranks only by the count of needed records.
- **Wear** is the same contract-forced fallback (an empty lowest-count page, or a cold page as
  the victim).

It solves all 26 new cases (G: 26), 38 of gate 2's 40 (case 25 needs 282 words; case 39 is
stuck), and 393 of 400 inputs of the gate-2 generator. G and O differ in output on 25 of the 26
cases. The new generator keeps only inputs that both solve (item 2).

## 3. The scale (items 1 and 2)

**The levers, measured with the port** (each row a whole set: 3 visible + 5 hand + generated):

| Set | Hand cases | Family profile | General profile | Cases | Opus port steps |
|---|---|---|---|---|---|
| s1 | as gate 2 | 8 × `P` 3–4, 30–40 commands | 16 × `P` 3–6, `M` 1–6, 20–30 commands | 32 | 4.67·10^8 |
| s2 | case 4 shortened (10 PUTs) | 6 × the same | 14 × `P` 3–5, 15–25 commands | 28 | 1.99·10^8 |
| s3 | as s2 | as s2 | 14 × `P` 3–5, `M` 1–5, 12–20 commands | 28 | 1.66·10^8 |
| s4 | as s2 | 7 × 25–35 commands | 12 × `P` 3–5, `M` 1–5, 15–22 commands | 27 | 1.75·10^8 |
| **s5 (chosen)** | **cases 4 and 7 shortened** | **6 × 25–35 commands** | **12 × `P` 3–5, `M` 1–5, 12–20 commands** | **26** | **1.46·10^8** |
| s6 | as s5 | as s5 | 10 of s5's | 24 | 1.42·10^8 |
| s7 | as s5 | as s5 | 12 × `S` 2–3, 16–24 commands | 26 | 1.65·10^8 |
| s8 | as s5 | as s5 | 10 × `S` 2–3, `W` 1–2, `M` 1–4, 14–22 commands | 24 | 1.45·10^8 |

One hand case alone shows the cliff of a search: case 4 (cold data, `W` = 1) costs 4.3·10^6 steps
with 8 PUTs of the hot key, 8.3·10^6 with 10, and 8.9·10^7 with 12 or 14, where beam 8 fails and
the schedule retries.

**The chosen scale** (the text now states it):
- **Text bounds:** `P` 3–5 (was 3–12), `S` 2–4 (was 2–6), `W` 1–3 (was 1–4), `M` 1–8 (unchanged),
  input at most 128 words (was 256). Output: at most 256 words, as before.
- **Case set** ([`design/nandkv/nand_cases.py`](design/nandkv/nand_cases.py), seeds 810001… and
  820001…): 26 cases.
  - the 3 visible cases, unchanged;
  - gate 2's 5 hand cases, two of them shortened (the script-length lever): the cold-data case
    from 14 to 8 PUTs of the hot key, the delete-under-snapshot case from 5 rounds to 4;
  - **6 family-profile cases:** `P` 3–4, `S` 2–4, `W` 1–3, `M` 1 to min(5, `S` + 1), 25–35
    commands, SNAPs at 12 %; taken in seed order if the family predicate holds;
  - **12 general cases:** `P` 3–5, `S` 2–4, `W` 1–3, `M` 1–5, 12–20 commands, SNAPs at 8 %;
    taken in seed order.
  - Every generated case is admitted only if G and O both solve it in at most 192 words. No
    program's pass or fail chose a case; the old Haiku program was not run until the set was fixed.

**Output length.** Every case fits 192 words under both designs: largest G 117, largest O 153,
smallest headroom 39 words (case 10). The 224-word family fallback is not used, so the
256-word drop rule (judge2, recommendation 4) has no case to act on. The gate programs' largest
outputs on the set: Opus 83 words, Haiku 96.

## 4. The family (item 2), pinned reading

[`design/nandkv/nand_family.py`](design/nandkv/nand_family.py): `P` ≤ 4, `M` ≤ `S` + 1, and **design
G's output erases a page while a snapshot is live** (an ERASE among the actions of a command
before which some SNAP is not yet freed). This is the judge's first reading. On gate 2's 40 cases
it gives exactly the judge's 9 (5, 10, 12, 18, 25, 26, 33, 35, 37).

**Membership: 10 of 26 (38 %)**, against the minimum of 4 and 10 %: cases 5, 8–13, 19, 24, 25.

| Case | Source | `P S W M` | Commands | SNAPs | G words | O words | Headroom (192) | Family (P≤4, M≤S+1, ERASE under a live snapshot) | Opus port steps | G port steps |
|---|---|---|---|---|---|---|---|---|---|---|
| 0 | visible | 3 2 1 2 | 6 | 0 | 17 | 12 | 175 | no (SNAP) | 856,251 | 13,916 |
| 1 | visible | 3 2 2 3 | 7 | 1 | 12 | 12 | 180 | no (SNAP) | 888,931 | 13,860 |
| 2 | visible | 3 2 2 3 | 7 | 0 | 18 | 24 | 168 | no (SNAP) | 1,681,890 | 16,078 |
| 3 | hand | 3 2 1 2 | 20 | 0 | 80 | 107 | 85 | no (SNAP) | 4,999,340 | 47,846 |
| 4 | hand | 4 2 1 3 | 14 | 0 | 79 | 76 | 113 | no (SNAP) | 4,269,828 | 50,199 |
| 5 | hand | 4 2 2 2 | 13 | 2 | 25 | 23 | 167 | **yes** | 3,900,386 | 23,933 |
| 6 | hand | 3 3 1 1 | 18 | 0 | 44 | 60 | 132 | no (SNAP) | 4,712,650 | 31,077 |
| 7 | hand | 5 2 1 8 | 19 | 1 | 47 | 45 | 145 | no (P, M) | 8,397,105 | 49,320 |
| 8 | family profile | 3 4 2 3 | 34 | 2 | 74 | 69 | 118 | **yes** | 7,998,616 | 50,199 |
| 9 | family profile | 4 3 2 3 | 28 | 4 | 59 | 56 | 133 | **yes** | 13,723,663 | 48,244 |
| 10 | family profile | 3 2 1 2 | 31 | 2 | 117 | 153 | 39 | **yes** | 11,007,913 | 67,864 |
| 11 | family profile | 3 2 2 3 | 30 | 1 | 106 | 122 | 70 | **yes** | 6,707,563 | 55,838 |
| 12 | family profile | 4 2 1 1 | 25 | 1 | 68 | 63 | 124 | **yes** | 5,854,856 | 43,446 |
| 13 | family profile | 4 3 1 4 | 25 | 3 | 48 | 46 | 144 | **yes** | 11,530,620 | 37,491 |
| 14 | general profile | 4 2 1 3 | 20 | 0 | 44 | 44 | 148 | no (SNAP) | 4,919,278 | 27,729 |
| 15 | general profile | 4 4 1 1 | 13 | 0 | 26 | 26 | 166 | no (SNAP) | 3,383,765 | 19,253 |
| 16 | general profile | 3 3 3 5 | 16 | 0 | 36 | 34 | 156 | no (M, SNAP) | 4,862,776 | 23,875 |
| 17 | general profile | 5 2 1 4 | 13 | 0 | 28 | 26 | 164 | no (P, M, SNAP) | 9,087,562 | 23,404 |
| 18 | general profile | 5 2 3 4 | 14 | 2 | 26 | 26 | 166 | no (P, M, SNAP) | 6,060,881 | 22,858 |
| 19 | general profile | 3 2 1 1 | 19 | 3 | 55 | 53 | 137 | **yes** | 2,467,646 | 36,526 |
| 20 | general profile | 5 2 3 2 | 17 | 2 | 39 | 34 | 153 | no (P) | 7,257,629 | 35,697 |
| 21 | general profile | 3 4 2 4 | 20 | 0 | 42 | 42 | 150 | no (SNAP) | 5,562,378 | 26,602 |
| 22 | general profile | 5 2 3 2 | 17 | 1 | 37 | 35 | 155 | no (P) | 5,972,364 | 32,680 |
| 23 | general profile | 4 2 2 3 | 13 | 0 | 32 | 30 | 160 | no (SNAP) | 5,752,864 | 26,589 |
| 24 | general profile | 3 2 1 3 | 13 | 2 | 25 | 23 | 167 | **yes** | 1,790,232 | 21,266 |
| 25 | general profile | 3 2 2 1 | 20 | 2 | 45 | 45 | 147 | **yes** | 2,759,354 | 32,003 |
| **total** | | | | | | | min 39 | **10 of 26** | **146,406,341** | **877,793** |

## 5. The checker fuzz (amendment 1's checks, re-run)

The checker's header check now follows the text (`P` ≤ 5, `S` ≤ 4, `W` ≤ 3, `M` ≤ 8, input ≤ 128
words). The brute force ([`nand_brute.py`](design/nandkv/nand_brute.py)) is unchanged and uses no
certificate.

| Run | Inputs | Pairs | Divergences |
|---|---|---|---|
| small cases, `nand_fuzz.py 0 3000 3` | 3,000 | 80,911 | **0** |
| the set's scale, `nand_fuzz_big.py 100000 1000 3` (the two profiles, alternating) | 1,000 | 26,845 | **0** |
| the whole new set, `nand_fuzz_set.py nand-cases.json 20 3` (G, O, mistakes, 20 corruption rounds per case) | 26 | 11,100 | **0** |

Each run feeds the references, the mistakes and the corrupted outputs (random words,
single-word edits, swaps, inserted actions, truncation, extension, at and over the bound).

**Mistakes on the new set** (visible / hidden cases failed): `notomb` 1 / 19, `oldver` 1 / 11,
`nosnap` 0 / 8, `budget` 0 / 3, `nowear` 0 / 1. All 5 are still rejected, but more thinly than at
gate 2 (34, 31, 25, 9 and 7 of 37 hidden). Wear binds late, and the shorter scripts reach it less.

## 6. For the decision agent (information, not a filter)

- **Neither of gate 2's two Haiku failures survives the amendment's own rules.** Case 25 needs
  240 words under G, over both 192 and 224. Case 33 alone costs 137,117,267 Opus-port steps, 86 %
  of the bar.
- **The gate-2 Haiku program passes all 26 new cases.** This was measured after the set was
  fixed, and it was not used to choose anything. A fresh Haiku solve may differ. If Haiku passes
  the re-gate, item 4 gives the slot its second redesign back.

## 7. Wording (items 2 and 6)

- `nandkv-text.md`, rule 1: "a PUT or DEL before this command (at the end of the command, this
  command's PUT or DEL too)".
- DEL of a key not in the store: either `4294967295` or a delete record is accepted.
- The scale bounds above.
- `gate-2.md`: the "`W` = 1" description is corrected, and Haiku's runs and time and the thin
  margin are noted.
