verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@fa7333a
ADR: ADR-0054@26b8012
security: Python's `mmap.mmap(-1, n)` (a shared anonymous mapping) is not counted by RLIMIT_DATA: 1.5 GiB filled under a 1 GiB limit (reproducer below); the ADR does not list it among its accepted host-safety gaps
re-check of: none

# Judge: ADR-0054 (grader limits per language)

Sources: `docs/adr/0054-grader-limits-per-language.md@26b8012`, `docs/decisions/LOG.md@26b8012`;
`CONSTITUTION.md` 6.7, ADR-0007, ADR-0008, ADR-0010 (4a–4c), ADR-0020 (decisions 2, 6), ADR-0042
(decisions 9, 12, 13), ADR-0044, ADR-0048, ADR-0053, `docs/status/step-cost-check-2026-12-07.md`,
`interp/src/pilot.rs`, all at `8d6b7b9`; issues #212, #214, #223, #226; PR #219's body. Measurements
below were made by this judge on the agents' machine (8 cores, Node.js v24.11.1, Python 3.10.12),
2026-12-07, load average 2 to 16, with `pilot` built from `26b8012` (no code differs from `8d6b7b9`)
and `/usr/bin/time` wrappers around `python3` and `node` (per-case user + system CPU).

## Ground 3: the symmetry the decision rests on is not what the limits give

The ADR's goal (Context): "A limit that depends on the machine, its load or the speed of a runtime
measures those instead." Its claim (decision 2, "Symmetry"): "Each time limit is the same multiple
(1000×) of that language's own reference, so none tests a runtime's speed." Criterion 4c compares
exactly what this claim is about: whether a correct program that fails in Onuri would also fail in
the other languages. The evidence shows the opposite of the claim.

**1. Native `C` is mostly runtime start-up; Onuri's `R` has none.** Measured on the public active
references (largest case, CPU seconds; the `node --check` step excluded):

| | Start-up (empty program) | Largest case `C` | Limit `max(30 s, 1000 C)` | Limit ÷ the program's own work |
|---|---|---|---|---|
| Python | 0.01 s (`python3 -I -c pass`) | 0.03–0.05 s | 30–50 s | about 1,000–3,000 |
| TypeScript | 0.11 s (a one-line `.ts`) | 0.18–0.23 s | 180–230 s | about 2,000 |
| Rust | ~0 | a few ms (the whole regex grade, 107 cases, 0.87 s wall) | 30 s (floor) | thousands or more |
| Onuri | none (steps count no start-up) | `R` | `max(10^8, 1000 R)` | 1,000 on linker, regex, transport, sched; 2,700–4,700 on the 3 floor tasks |

So on four of the seven public tasks Onuri gets the smallest multiple of its own work of all four
languages, and Rust gets a 30 s floor that is thousands of times its reference. The ADR did not
measure `C` ("the builder's measurements") and still asserts the symmetry.

**2. The units also differ in what one unit of work costs.** A step charges a `Map::get` 104 (the
table models compiled cost, hashing included), while in CPython a dict lookup costs about what an
addition does. The same naive source therefore moves Onuri's count far more than Python's time.
Counterexample, a program one complexity class worse than needed (a triple loop over 200 items with
a map lookup inside, the kind of naive `sched` or `transport` solution an honest model writes):

- Onuri: 8·10^6 iterations × (104 + about 10) ≈ 9·10^8 steps. Budget for `sched` 1.3·10^8,
  `transport` 1.5·10^8: **timed out**, by about 6×.
- Python, the same loop with a `dict` (`d[(i+j+k)%200]`, 200^3 turns), measured: **2.69 s CPU** at
  load 13. Limit 30–40 s: **passes**, with over 10× to spare. Rust and TypeScript pass by more.

The asymmetry runs against Onuri, so it cannot make 4c pass falsely, but it can make 4c fail on a
property of the meter, not of the language, which is what the ADR says it removes. The record already
names the within-Onuri half of this (finding 4, "style asymmetry"); the ADR leaves it open only "for
shape A", while the counterexample is on the active set.

**3. #212's bound is mis-derived.** "A factor of about 0.26 × len … at most about 67" divides the
record's whole-program ratio (insert 2,000 keys, then remove all, mean length about 1,000,
denominator including the inserts) by the peak length. Per call at 250 entries a `Map::remove` costs
about 104 + 96·250 + table/4 ≈ 24,300 steps, against about 186 steps for a hand-written insert *and*
remove pair (record: 372,910 for 2,000 pairs): about 130×, over the ADR's 100. What bounds the harm
on the active set is the number of removes, not the map size: with removes driven by at most 250
input words, the extra is at most about 6·10^6 steps, harmless. A program that rebuilds a map each
command (250 commands × about 125 removes and re-inserts at mean length 125) pays about
31,250 × 12,100 ≈ 3.8·10^8 steps: over every active budget but regex's, while Python's dicts do the
same in milliseconds. That is an O(n²)-operations program that #212 makes O(n³) in Onuri only.

**4. "So no task's Onuri limit becomes tighter than it is now" is false for arithmetic-bound code.**
At the record's 0.21 µs per step (load 15–21), 30 s allowed 1.43·10^8 steps; the floor is 10^8, and
the session itself will run idle (decision 3), where the old clock allowed more. The floor is looser
than the clock only for std-heavy code.

**5. The grade deadline becomes the real limit for the loosest languages, unstated.** With
TypeScript at about 230 s CPU per case and regex at 107 cases (mean case 0.175 s, of which 0.11 s is
start-up), a TypeScript program more than about 430 times its reference's work passes 3,000 s in all
and ends `over_time`, untallied (ADR-0042 decision 12), long before its per-case limit (about 1,900×)
would fail it; an Onuri program 1,000 times its reference fails cleanly on its step budget (Python's
per-case limit comes first, so Python is not affected). The ADR's risk bullet describes this with "107 cases ×
30 s … as it is today", which understates it: the band of slow programs that are removed from the
denominator instead of failed is now wide for TypeScript and absent for Onuri, and that
again moves 4c against Onuri.

### A cure (text changes)

1. Decision 2, "Time", replace the formula bullet with: "For each active task and language:
   `S + 1000 × (C − S)`, rounded up to whole seconds and at least 1 s, where `C` is that language's
   reference's largest per-case CPU time and `S` the CPU time of the same runtime on a submission
   that only returns (start-up and the grader's prelude), each the median of 5 runs on the probe
   host. Steps count no start-up; subtracting `S` makes 1000 the same multiple of the program's own
   work in every language." Drop "The floor is today's 30 s."
2. Decision 4, item 3, add: "**Cross-language check.** For each public active task, one naive
   variant per language of the same algorithm one complexity class worse than the reference (for
   example a nested scan with a map lookup inside), written in that language's natural style, is
   graded in all four languages under the new limits. Where a variant passes in a native language
   and fails in Onuri, that task's Onuri budget is raised until it passes, and the PR records the
   factor. The harness PR applies the same check to the hidden active tasks." With the floor:
   keep `max(10^8, …)` only if this check passes; state the result.
3. Replace "Each time limit is the same multiple (1000×) of that language's own reference, so none
   tests a runtime's speed" with what the measurements give after 1 and 2, and add to "Risks this
   decision accepts": "Operation costs differ between languages (a `Map::get` is 104 steps; a Python
   dict lookup costs about an addition), so the same naive source moves the limits differently. The
   direction is against Onuri. The cross-language check bounds it on the active set."
4. #212: replace "So the factor is at most about 67, inside the 100 of k" with: "Per call at 250
   entries a `Map::remove` costs about 130 times a hand-written insert-and-remove pair. What bounds
   it here is the number of removes: driven by at most 250 input words, they add at most about
   6·10^6 steps. A program that removes O(n²) times (a map rebuilt per command) can pass 3·10^8
   steps; the cross-language check includes such a variant for every active task with a map, and
   one that fails only in Onuri makes #212 a blocker of the probe." Change the condition's "about
   380 entries" accordingly (it was derived from the same factor).
5. Floor: replace "So no task's Onuri limit becomes tighter than it is now" with "At the arithmetic
   rate the old clock allowed 1.4·10^8 steps under load and more idle, so for arithmetic-bound code
   the floor is up to about 1.4× tighter; for std-heavy code it is looser", or raise the floor to
   1.5·10^8.
6. "Risks", the grade-deadline bullet: state the band per language (for regex: TypeScript programs
   between about 430× and 1,900× their reference's work end `over_time`; Onuri programs fail on
   the budget), and require the run's record to report `over_time` per language
   next to final success.

## Other grounds tried

- **1 (scope).** Not refuted. No human-only step is treated as done (the token stays on ADR-0053's
  list); no constitution clause is amended; no reproduced security objection is waived; the author
  builds nothing and the PR changes only the ADR and the log. The decision is inside 6.7 and the
  interview's answers (criteria and limits are the decision agent's).
- **2 (principle).** Not refuted on its own: the limits add bounds; none removes a check. The
  shared-mapping gap below pre-exists (there was no native memory limit at all).
- **4 (veto, RFC).** Not refuted: no open veto concerns the grader limits; no core RFC changes.
- **5 (revert).** Not refuted, with one gap to fix: reverting decision 2 alone leaves the active
  texts with native seconds of 30–230 that `run_case` would then use as wall clocks, which is not
  the earlier 30 s. Add to "Decision 2": "and set the native seconds of the active texts to 30."
- **6 (one recommendation).** Not refuted.
- **Wall-net regrade (decision 3).** Not refuted. One regrade only ("the second grade is its
  result"), and a sleeping native program gains nothing: it fails on the second net. A program
  cannot loop the regrade. Say explicitly that a `wall_net` on the second grade is a failure of the
  attempt, not a harness failure.
- **Amends without saying so.** The ADR changes ADR-0053 decision 1 (40 → 48 new attempts, the
  2026-12-03 Python records not reused) and decision 5 (four new blockers of the probe), ADR-0020
  decision 2's multiple (about 10× and at least 0.5 s → 1000× and at least 30 s, for the active
  tasks) and ADR-0042 decision 12's `ulimit -t` rule for the compile child, but its "Amends" line
  names none of these. Add them.

## Spot checks

- Budget table: 1000 × 220,184 → 2.3·10^8, 375,963 → 3.8·10^8, 144,281 → 1.5·10^8, 126,952 →
  1.3·10^8, the other three at the floor: correct against the record's head-room table.
- 84×: 420,422,300 / 5,009,050 = 83.9: correct.
- 0.4–1.4·10^8 steps per 30 s: 30 s / 0.74 µs = 4.1·10^7, / 0.21 µs = 1.43·10^8: correct (the
  conclusion drawn from it is not, point 4).
- 238,996,645 total steps unchanged under PR #219: as PR #219's body states.
- Node.js: VmSize 1,270,796 kB, VmData 572,804 kB, RSS 41,908 kB at start; does not start under
  `ulimit -d` 512 MiB, starts at 1 and 2 GiB; under 3 GiB with `--max-old-space-size=2048` it held
  1,850 MiB of JS heap: the ADR's figures and its TypeScript allowance hold.
- #212's 67× at 250 entries: not supported (point 3).
- Hidden names and figures: none in the ADR, the log line, the commit message or the PR body (all
  `bench-hidden/tasks` names checked; one false hit, an ordinary English word in a public task description).

## Security concern

`RLIMIT_DATA` counts private writable mappings only. A shared anonymous mapping (shmem) is not
counted, and Python reaches one without any flagged word:

```
ulimit -d 1048576; python3 -I -c "
import mmap
m = mmap.mmap(-1, 1536<<20)
for i in range(0, 1536<<20, 4096): m[i] = 1
print('filled')"
# filled; maxrss 1544 MiB. A 1,536 MiB bytearray under the same limit: MemoryError.
```

Node.js's `SharedArrayBuffer` is counted (it failed at the limit). So the ADR's "what a program can
actually fill" is not true for Python, and a Python case can still exhaust the host, as with #226's
files. It does not bias a language for an honest program. Cure: name it beside #226 in "Risks" and
"Left open", and either flag `mmap` (and `multiprocessing`) in the Python grade's word list or bound
it by the same tmpfs or cgroup fix #226 tracks.
