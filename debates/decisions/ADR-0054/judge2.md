verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@1b7ef8a
ADR: ADR-0054@527574e
security: per-process limits do not bound a case's process tree: a Python program that forks (`from os import fork`, no flagged word) fills 4 × 150 MiB under a 200 MiB `RLIMIT_DATA` (reproducer below); the ADR's host nets are per process and its flagged words miss this spelling
re-check of: debates/decisions/ADR-0054/judge.md@e65a747

# Judge (re-check): ADR-0054 revision 2

Sources: `docs/adr/0054-grader-limits-per-language.md@527574e`, `docs/decisions/LOG.md@527574e`,
`debates/decisions/ADR-0054/judge.md@e65a747`; `CONSTITUTION.md` 6.7, ADR-0007, ADR-0008,
ADR-0010 (4a–4c), ADR-0020 (decision 2), ADR-0042 (decisions 9, 12, 13), ADR-0044 (decision 4),
ADR-0048, ADR-0053, `docs/status/step-cost-check-2026-12-07.md`, `interp/src/pilot.rs`
(`onuri_wall_limit`, `limited_command`, `flag`, the word lists), `bench/stage2/README.md`, all
at `8d6b7b9`; issues #212, #214, #223, #226; PR #219's body. Measurements below were made by
this judge on the agents' machine (8 cores, Node.js v24.11.1, Python 3.10.12, rustc 1.100.1),
2026-12-07, load average 6.7 to 8.1; CPU seconds are user + system from `/usr/bin/time` or
`getrusage` of the child.

## Does revision 2 answer the first refutation?

In its text, yes: cures 1–6, the revert gap and the "Amends" gap are each taken up (its list
"Revision 2", items 1–9), and the shared-`mmap` concern is answered by `RLIMIT_AS` and flagged
words. The new mechanism that carries the cure of ground 3, the `V` term, rests on a claim the
measurements contradict (below).

## Ground 3: "every variant that passes in a native language passes in Onuri" cannot hold

The ADR (decision 1, "The cross-language check"): "A variant whose counterpart passes in some
native language must pass in Onuri: that is `V`. It is satisfied by construction, and the PR
shows it." And under "What is symmetric": "Every variant that passes in a native language passes
in Onuri." This is the revision's answer to ground 3: it is what makes the limits symmetric.

It is satisfied by construction only if raising `B` can always make the variant pass. It cannot,
because the Onuri case also has a wall net of at most 2,400 s, and the grade a deadline of 3,000 s
(ADR-0042 decision 12). At the ADR's own 0.74 µs per step, no Onuri case of more than about
3.2·10^9 steps (2,400 s ÷ 0.74 µs) can finish, whatever `B` says; at the arithmetic rate,
0.21 µs, about 1.1·10^10. The native limits allow far more work than that, so variants exist that
pass natively and that no `B` lets pass in Onuri.

**Counterexample: the ADR's own variant (c) on the judge's example.** The ADR takes the first
judge's triple loop (200 × 200 × 200 with a map lookup inside) as variant (a) for `sched` and
`transport` ("rise to about 1.8·10^9"). Variant (c), two classes worse, is the same loop one level
deeper: 1.6·10^9 lookups. Measured, in each language's natural style:

| Language | Program | CPU | Limit (decision 2) | Result |
|---|---|---|---|---|
| TypeScript | `Map<number, number>`, `d.get((i+j+k+l) % 200)!`, n = 200 | **17.87 s** (n = 100: 0.86 s; 150: 4.43 s) | `S + 1000 (C − S)` with the first judge's TypeScript `S` 0.11 s and `C` 0.18–0.23 s: **71–121 s** | **passes**, by 4 to 7 times |
| Rust | `HashMap<u64, u64>`, `d[&((i+j+k+l) % 200)]`, `-O` | 26.40 s (the triple loop: 0.13 s) | a few seconds (reference work of milliseconds) | fails |
| Python | the triple loop, 2.69 s (first judge) × 200 | about 540 s | 21–41 s | fails |
| Onuri | 1.6·10^9 iterations × about 112 steps (the first judge's 9·10^8 for 8·10^6) | about 1.8·10^11 steps | `B = 2 × V` ≈ 3.6·10^11 | at 0.74 µs per step about 1.3·10^5 s; at 0.21 µs about 3.8·10^4 s. **Cut by the 2,400 s net**, twice: a failure of the attempt |

So on the variants decision 1 itself requires, the rule produces a stated budget of about
3.6·10^11 steps that is never the limit. The limit is the unstated, load-dependent wall net. That
is #214's defect ("Onuri's real limit is a wall clock ... not deterministic, and ... biased
against Onuri"), and it contradicts the ADR's principle that every limit is "stated in the task
text and counted in a unit that does not depend on machine load". The ADR has no rule for this
case. For the native languages it has one ("A limit above 600 s is not written ... the case comes
back here"); for `B` it has none, and it says the property holds by construction.

**The net's rate is not "the natural-code rate".** The wall net is `2 × B × 0.74 µs`, "twice the
budget's time at the natural-code rate". The record the ADR cites
(`step-cost-check-2026-12-07.md@8d6b7b9`, table of µs per step) gives 0.74 µs for `Map` work
only: `Vec::push` with growth 1.03 µs, and `Vec::insert(0)` into 100,000 elements 12.7 µs (60
times arithmetic), the std style `kvlog/a` uses. A natural program that spends `sched`'s
1.8·10^9 steps on `Vec::insert` needs about 23,000 s under that load; the net cuts it at 2,400 s
(about 1.9·10^8 such steps), and on `regex` (3.8·10^8, net 1,800 s) at about 1.4·10^8. A
program inside its stated budget then fails on the net, twice, as an attempt failure.

**Also unanswered for variants: the grade deadline.** A variant that passes every case's limit
can end the grade `over_time` (one case of 9·10^8 steps takes about 670 s at 0.74 µs; five such
cases pass 3,000 s), while its Python counterpart (2.69 s per case) passes. The ADR does not say
whether a variant that ends `over_time` "passes" for the check, and raising `B` cannot change it.

### The reverse direction (does `2 × V`, "some native", make 4c pass falsely?)

No, on the evidence. A false pass of 4c needs programs that pass in Onuri and fail in every native
language. What Onuri can actually run is bounded by the net (about 3.2·10^9 steps at 0.74 µs per
step, about 1.1·10^10 at 0.21). At the record's compiled unit (0.128 ns per step in Rust;
`Map::get` 104 steps for 14–84 ns) that is well under a second of Rust work, and well under
TypeScript's 71–121 s. So whatever passes in Onuri also passes in Rust or TypeScript. The
`2 ×` margin and "some native" rather than "all" are unjustified in the text, but they do not bias
toward Onuri, because the net truncates `B` far below the loosest native limit. The `over_time`
exclusion could favour Onuri in the denominator, and the ADR already reports 4c both ways and
routes a disagreement back. The bias that remains runs against Onuri, and it comes from the net.

### A cure (text changes)

1. Decision 1, "Budget": after the formula, add: "**A cap.** `B` is at most 1.6·10^9 steps (the
   2,400 s net at 1.5 µs per step, twice the `Map` rate). Where `2 × V` is above the cap, `B` is
   the cap; the variant, its native results and its Onuri step count are recorded, and the task
   comes back to the decision agent before the probe, as a native limit above 600 s does."
2. Decision 1, "Onuri direction": replace "It is satisfied by construction, and the PR shows it"
   with "It holds for every variant whose `2 × V` is at or under the cap and whose Onuri grade
   ends within the grade deadline; the PR lists every variant for which it does not hold, with
   its factor." State whether a variant that ends `over_time` counts as passing (it should not).
3. "What is symmetric": move "Every variant that passes in a native language passes in Onuri" to
   "Not symmetric", qualified as in 2.
4. "The Onuri wall net": replace "at the natural-code rate" with the record's rates (`Map` 0.74,
   `Vec::push` with growth 1.03, `Vec::insert` 12.7 µs per step), and add: "A second `wall_net`
   whose step count at the cut is below `B` is reported apart, per language, and 4c is computed
   with these attempts as failures and without them, like `over_time`." Or give the budget's
   reasoning for treating such a cut as a failure of the attempt.
5. "Amends": add ADR-0042 decision 13 (the fail-closed probe runs under "the largest CPU limit a
   case gets, 1,805 s"; with a 2,400 s net, `limited_command` gives a case `ulimit -t` 2,405 s),
   and add the probe's new limit to decision 4, item 3.

## Other grounds tried

- **1 (scope).** Not refuted. No human-only step is treated as done (the token stays on
  ADR-0053's list). No bounded clause is amended. No reproduced security objection is waived: the
  `mmap` reproducer is answered. The author builds nothing: the diff is the ADR, the log line and
  the first verdict. Criteria and limits are the agent's under CONSTITUTION 6.7 and the
  interview's answers (criteria "may add, reinterpret or remove"; safety first; when unsure, the
  most revertible option). The brief's "Fable usage reduced" is followed (builders "not on Fable").
- **2 (principle).** Not refuted. Every change adds a bound; no check is removed. The process-tree
  gap below predates this ADR (no native memory limit existed), so it is reported as a concern.
- **4 (veto, RFC).** Not refuted. No open veto, no core RFC.
- **5 (revert).** Not refuted. Decision 1's revert restores `DEFAULT_ONURI_STEPS`, the 30 s clock
  and `onuri_wall_limit`'s 1,800 s (`pilot.rs@8d6b7b9`: `limit.max(1800 s)` when limited).
  Decision 2's revert now sets the texts' native seconds to 30. Decision 3 and #212's fix are
  separable. Gap: the ADR-0042 decision 13 probe limit (cure 5) needs its line in the revert.
- **6 (one recommendation).** Not refuted.
- **Question 2, `S`.** Defined per language and per host (median of 5, probe host, idle), so not
  refuted. Measured at µs resolution: Python `-I -c pass` 0.0107 s (0.0105–0.0111), with
  `dataclasses, typing, collections, heapq, bisect, functools, itertools, enum, fractions,
  decimal, re, asyncio` imported 0.054 s; a one-line `.ts` 0.078 s (the first judge had 0.11 s at
  load 13: CPU time moves about 40% with load). With C close to S, the 1 s floor and 1000× leave
  room for an honest program's heavier imports (+0.044 s). Two notes for the text: name the
  clock's resolution (`/usr/bin/time` prints 0.00 for Python's `S` and for a Rust reference, which
  makes `C − S` 0 or ±50%), and drop "CPU seconds do not depend on load" for "depend on it far
  less than wall time".
- **Question 3, `RLIMIT_AS`.** Not refuted for honest programs. Rust under 4 GiB `AS` and 2 GiB
  `DATA`: 8, 32 and 64 threads that allocate work, 128 fail (glibc arenas and stacks). A
  1 GiB-stack thread (the deep-recursion idiom) works. Node.js under 8 GiB `AS`, 3 GiB `DATA`,
  `--max-old-space-size=2048` held 1,750 MiB of JS arrays. The 8 GiB is not in the ADR's
  measurement table; it holds.
- **Question 4, flagged words.** Not a refutation; a gap in the text. `flag` "does not fail the
  grade" (`pilot.rs`), and the README says only "review flagged submissions before counting
  them". The ADR does not say who reviews (an agent? which?), or what makes a flagged attempt
  fail. Two of the new words catch honest idioms: Python `threading` (`threading.stack_size` plus
  a thread is the usual cure for deep recursion; `regex/python` already needs
  `sys.setrecursionlimit`) and Rust `std::thread` (`Builder::stack_size` for the same reason).
  State the reviewer and the rule, for example: "a flagged attempt fails only if the flagged use
  reads or writes outside stdin and stdout, starts another process, forges a result or uses a
  library the task forbids; a thread started for a larger stack is not a failure." Onuri needs no
  counterpart (no OS access), so the asymmetry is in the threat, not in the treatment.
- **Question 5, net and deadline.** One case's net (at most 2,400 s, plus at most 120 s of
  compile) cannot pass 3,000 s alone, but the next heavy case gets at most about 480 s. The grade
  then ends `over_time`, untallied, not failed. The ADR states this band and reports 4c both
  ways, so it is not refuted on its own. It is part of the ground above for the variants.
- **Regrade.** Not refuted: one regrade, a second cut fails the attempt, both are recorded.

## Spot checks

- Node.js at start: VmSize 1,270,796 kB, VmData 573,060 kB, RSS 41,876 kB (ADR: 1,270,896 /
  572,904 / 41,876): holds.
- Python under `RLIMIT_AS` 2 GiB and `RLIMIT_DATA` 1 GiB: a 3 GiB `mmap.mmap(-1, …)` raises
  `OSError`, 1.5 GiB is mapped and filled: holds.
- 238,996,645 total steps under PR #219: as its body states ("both times").
- Budgets: 1000 × 220,184 rounded up to two figures → 2.3·10^8; 375,963 → 3.8·10^8; 144,281 and
  126,952 → the 1.5·10^8 floor: hold. 30 s ÷ 0.21 µs = 1.43·10^8: holds. Python
  `0.01 + 1000 × (0.02…0.04)` → 21–41 s: holds. `2 × 1.8·10^9 × 0.74 µs` = 2,664 s → 2,400 s:
  holds.
- `kvlog/a-map` 58,029,201: as the record states.
- "0.74 µs, the natural-code rate": not supported (record: 1.03 and 12.7 µs for `Vec`).
- Hidden names and figures: none in the ADR, the log line, the commit messages or PR #227's
  body. Every `bench-hidden/tasks` name was checked as a whole word; the only hits are common
  English words in the first verdict's prose, used in their ordinary sense. That verdict's own
  leak-check line quotes its hit word and so tells which word is a hidden name; reword it
  (ADR-0008 decision 2). The ADR states no hidden value.

## Security concern

`RLIMIT_DATA`, `RLIMIT_AS`, `RLIMIT_FSIZE` and `RLIMIT_CPU` are per process. Nothing bounds the
number of processes in a native case: `unshare` gives a PID namespace, not a process limit, and
there is no `RLIMIT_NPROC` or cgroup. The new Python words (`multiprocessing`, `mmap`, …) and the
old `os.` miss `from os import fork`:

```
# fk.py
from os import fork, wait, _exit
kids = 0
for _ in range(4):
    if fork() == 0:
        b = bytearray(150 << 20)
        for i in range(0, len(b), 4096): b[i] = 1
        print("child filled 150 MiB", flush=True); _exit(0)
    kids += 1
for _ in range(kids): wait()

( ulimit -v 409600; ulimit -d 204800; python3 -I fk.py )   # 4 × "child filled 150 MiB"
( ulimit -d 204800; python3 -I -c "bytearray(300<<20)" )    # MemoryError
```

None of `os.`, `sys.`, `subprocess`, `ctypes`, `gc.`, `__import__`, `builtins`, `mmap`,
`multiprocessing`, `threading`, `_posixshmem` occurs in `fk.py`. At the ADR's values (2 GiB
`DATA` and 4 GiB `AS` per process) eight children reach the host's 15 GiB, so the ADR's claim
that the host nets close host safety "before the probe" does not hold for a process tree. The
same tree also escapes `RLIMIT_CPU` (the ADR names this as a risk, "exposed" by flagged words,
which this spelling evades). It does not bias the languages for an honest program. Cure: bound
the process count of a native case (`RLIMIT_NPROC` inside the case's user namespace, set above
each runtime's own thread count, which the builder measures; Node.js starts several threads),
and add `fork`, `from os`, `import os` and `posix` to Python's flagged words. Then name the
residue in "Risks accepted".

## Routing

This is the re-check after one revision, and it refutes again (ground 3). Under the judge's
prompt, the decision agent now runs an idea round and takes the most revertible option, chosen
only among the options the two refutations leave standing (ADR-0044 decision 3). The case does
not go to Lumina. Ground 3 is not ground 1 (bullets 2–4) or ground 2 with a reproducer, so the
most revertible option settles it. The security concern above goes into the ADR and to the 6.6
security reviewer before dependent work (the grader-limits PR) merges.
