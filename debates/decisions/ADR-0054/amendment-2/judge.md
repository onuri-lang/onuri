verdict: not refuted
ground:
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@a535a51
ADR: ADR-0054 amendment 2@11e2242
security: none
re-check of: none

# Judge: ADR-0054 amendment 2 (a fixed 8 MiB stack limit for every case)

This is the first verdict on amendment 2, a new decision record. It does not re-check ADR-0054's
main text or amendment 1.

Sources: `docs/adr/0054-grader-limits-per-language.md@11e2242` (section "Amendment 2"),
`docs/decisions/LOG.md@11e2242`; `docs/adr/0054-grader-limits-per-language.md@2316f2f` (main,
amendment 1 included); `interp/src/interp.rs@2316f2f` (`with_stack`, `STACK_BYTES`,
`MIN_STACK_BYTES`, `CALL_DEPTH_LIMIT`); `interp/src/pilot.rs@2316f2f` (`limited_command`);
`pilot/variants/README.md@c8ee4a1` (PR #231: input sizes of the active set);
`debates/decisions/ADR-0054/**@2316f2f`.

## Measurements by the judge

This host (Pop!_OS 22.04, i7-6700, kernel 7.1.1), 2026-12-07 21:47–21:49, load 1.1–1.6, one
thread at a time. The shell's default is soft `RLIMIT_STACK` 8 MiB, hard unlimited.

| Check | Result |
|---|---|
| Python 3.10.12, `sys.setrecursionlimit(10**7)`, soft and hard `RLIMIT_STACK` 8 MiB | 15,000 frames run; 20,000 end in `SIGSEGV` (exit 139). Confirms the amendment's figure. |
| Python, default recursion limit, same limits | `RecursionError` at 1,000 (a clean exception) |
| Node.js v24.11.1, `--max-old-space-size=2048`, plain recursion, `.js` and `.ts` | 12,545 frames, then `RangeError`, **the same at soft `RLIMIT_STACK` 2, 8 and 64 MiB** |
| Node.js `Worker` (default `resourceLimits`), hard and soft 8 MiB | 49,669 frames, then `RangeError` |
| C, `pthread_attr_setstacksize` 512 MiB, soft and hard `RLIMIT_STACK` 8 MiB | recursed 300,000 frames of 1 KiB (about 300 MiB) and exited 0 |

## Grounds tried

**1. Out of scope.** Not met. No human step, no constitutional article, no waived security
objection; the author wrote the record and has not merged it.

**2. Against a principle.** Not met.
- A deep recursion past the stated room ends visibly: Python with `RecursionError` at its
  default of 1,000, or with `SIGSEGV` (a `crashed` failure) after the program itself raised the
  recursion limit; Rust with its stack-overflow abort; TypeScript with `RangeError`. None is a
  silently wrong result, and each is the program's failure under a limit the text states, not a
  harness fault.
- The hard limit makes `resource.setrlimit(RLIMIT_STACK, ...)` raise in Python. That is a cliff
  for a program that uses the common "raise the stack" idiom even when it needs no depth, but the
  text says the limit cannot be raised, and the thread idiom is stated and works. Not a trade of
  the ideal.

**3. Unsupported.** Not met on a claim the decision depends on; one supporting claim is false
(see "Cure" below).
- The decision rests on the Python finding (`RLIMIT_DATA` counts thread stacks, sized from the
  inherited soft `RLIMIT_STACK`). The builder's and the decision agent's figures support it, and
  the fix (a fixed 8 MiB) removes the host dependence.
- **Thread stacks are not bounded by `RLIMIT_STACK`.** Confirmed: a 512 MiB `pthread` stack under
  a hard 8 MiB limit holds about 300 MiB of frames. `RLIMIT_STACK` governs only the main thread's
  growing stack mapping; a thread stack is an `mmap` of the size requested. So Onuri's
  interpreter thread (`with_stack`, 512 MiB, falling back by halves only if the spawn fails) is
  unaffected by this rule. Its spawn can fail only under the `ulimit -v` it already has, which
  this amendment does not change; the promised test (no fallback, `CALL_DEPTH_LIMIT` reaches its
  error) covers it.
- **Symmetry of recursion room.** Onuri 65,536 calls; Python about 15,000 frames (1,000 by
  default); TypeScript 12,545; Rust's main thread 8 MiB. Raw depth favours Onuri, so in principle
  a native program that needs more than ~12,000–15,000 nested calls on the main thread would fail
  where Onuri passes, which moves 4c toward Onuri. It is not shown to bite:
  - on the grading host the soft limit was already 8 MiB, so the amendment changes only the hard
    limit there, not the room an honest program had;
  - the active inputs are at most 150–250 words (`pilot/variants/README.md@c8ee4a1`), far below
    any of these depths;
  - Python and Rust have the stated thread idiom, and TypeScript has `Worker` with
    `resourceLimits.stackSizeMb`.
- **"Threads count toward memory" is stated** ("thread stacks count toward the memory limit"). It
  is clear enough to plan with, though it does not say that a thread's whole stack size counts
  whether or not it is used (see the cure).

**4. Bypasses a veto or an RFC.** Not met. Grader configuration and task text; no core change.

**5. No usable revert.** Not met. Dropping `ulimit -s` and the sentence restores the state before,
and the note says what returns (CI's `MemoryError`).

**6. Not one recommendation.** Not met. Option (a) is chosen; (b) and (c) are rejected with reasons.

## Cure (text; not a refutation)

The "Why" says the main thread's recursion room "depends on the same inherited limit, in every
native language". For TypeScript that is false: V8 sets its own stack limit, and the measured
depth is 12,545 frames at 2, 8 and 64 MiB alike. The decision does not depend on it (TypeScript is
unaffected either way), but the proposed text would let an agent believe a TypeScript program has
8 MiB of recursion room. Suggested wording for the shared paragraph:

> "Stack: Rust and Python run with an 8 MiB main-thread stack that the program cannot raise
> (Python: about 15,000 frames after `sys.setrecursionlimit`; its default limit is 1,000).
> TypeScript's recursion room is set by Node.js itself, about 12,000 frames, and does not change.
> Threads get their runtime's default stack (Python 8 MiB, Rust 2 MiB, a Node.js `Worker` 4 MiB)
> unless the program sets a size, and each thread's full stack size counts toward the memory
> limit, used or not. Onuri allows 65,536 nested calls."

## Security

None. The amendment only tightens a per-process limit; thread stacks stay bounded by
`RLIMIT_DATA` and the 7 GiB cgroup.
