verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@a535a51
ADR: ADR-0054 amendment 1@259e90e
security: none
re-check of: none

# Judge: ADR-0054 amendment 1 (TypeScript's `RLIMIT_AS`; idle re-measure)

This is the first verdict on amendment 1, a new decision record. It does not re-check ADR-0054's
main text.

Sources: `docs/adr/0054-grader-limits-per-language.md@259e90e` (section "Amendment 1" and host net
4), `docs/decisions/LOG.md@259e90e`; `docs/adr/0054-grader-limits-per-language.md@b420d51`;
`debates/decisions/ADR-0054/judge.md`, `judge2.md`, `judge3.md`, all `@b420d51`; PR #233's body.

Measurements were made by this judge on the agents' machine (8 cores, Node.js v24.11.1) on
2026-12-07 at a 1-minute load of about 1.2. Every run uses `prlimit --data=3GiB` and
`--max-old-space-size=2048`, which are the grader's TypeScript limits under decision 2. The
programs are a few lines each.

## Ground 3: "the failure is the program's" is contradicted, so is the scope of "Not covered"

The amendment's reason for acting is this: a harness net that fails every `.ts` case is "a failure
made by the harness and charged to the language". Its "Not covered" line then says that under
16 GiB the only casualty is "a TypeScript program that instantiates WebAssembly itself ... No task
needs it, and the failure is the program's."

That is not the only casualty. Node.js reserves about 10 GiB for each WebAssembly instance it uses
to strip types, and it does this once per isolate that loads a `.ts` file. ADR-0054 decision 2
allows threads ("Threads are allowed and not flagged"), and the shared limits paragraph states the
same to every agent. TypeScript's threads are `worker_threads`. The usual single-file idiom,
`new Worker(new URL(import.meta.url))`, loads the `.ts` file again inside the worker.

**Reproducer** (`selfw.ts`, about 8 lines). The main thread starts `k` workers on its own file. Each
worker posts back its `workerData`. The program contains no WebAssembly and none of the flagged
words.

| Limits | k | Result |
|---|---|---|
| `RLIMIT_DATA` 3 GiB, no `RLIMIT_AS` | 4 | all workers ok |
| `RLIMIT_DATA` 3 GiB, `RLIMIT_AS` 16 GiB | 1, 2, 4 | every worker fails: `RangeError: WebAssembly.Instance(): Out of memory: Cannot allocate Wasm memory for new instance` |
| `RLIMIT_AS` 16 GiB, workers started from an eval string (no `.ts` load) | 8 | ok |

So the amended limit fails an allowed program that stays within every stated limit. It fails for
the very reason the amendment gives for raising the net: a reservation that Node.js makes for
itself. No constant fixes this, because each `.ts` worker needs about 9.35 + 10k GiB.

It also matters for 4c. In Rust (64 threads, measured in ADR-0054) and in Python, threads work
under their nets. In TypeScript, the file-based worker fails. 4c compares Onuri with the worst
native language, so a failure made by the harness in TypeScript moves 4c toward a pass for Onuri.

**The net catches nothing that the other limits miss.** The amendment keeps the net for "safety
first" and adds that "dropping it would make TypeScript the only language without that net". The
measurements show that, for TypeScript, the net bounds no real memory that `RLIMIT_DATA` and the
cgroup leave open:

- `SharedArrayBuffer` is counted by `RLIMIT_DATA` with no `RLIMIT_AS` at all. Two buffers of 1 GiB
  are allowed under 3 GiB; the third is refused ("Array buffer allocation failed"). A 4 GiB
  `ArrayBuffer` or `SharedArrayBuffer` is refused too.
- The shared-mapping escape that motivated host net 4 (Python's `mmap`) has no Node.js
  counterpart: Node.js has no `mmap` API, `/dev/shm` is read-only, and `fs` is flagged.
- Arithmetic: a type-stripped process holds 9.35 GiB of address space. Add at most 3 GiB of
  writable private memory under `RLIMIT_DATA` and you get about 12.4 GiB, which is under 16 GiB. So
  `RLIMIT_AS` 16 GiB can bind only on reservations that are not writable memory, which in practice
  means WebAssembly, the amendment's own case or the worker case above.

So "raise" is in effect "drop" as a memory net. The one thing it still does is fail programs.

**Cure (one option).**
- Drop TypeScript's `RLIMIT_AS`. Say why: measured, `RLIMIT_DATA` 3 GiB counts `ArrayBuffer` and
  `SharedArrayBuffer`, Node.js has no shared-mapping path, and the 7 GiB cgroup bounds the rest.
- Rewrite "Not covered" to match. A program that reserves address space (WebAssembly, `.ts`
  workers) is no longer cut by a net it was not told about.
- Keep the grader-limits PR's test, and add this reproducer to it: a `.ts` program that starts a
  worker on its own file passes under the grader's exact TypeScript limits.
- **To revert:** restore `RLIMIT_AS` 8 GiB for TypeScript, which is the state before the amendment.
  Say plainly that every `.ts` case fails under it (measured: 8 and 9 GiB fail, 10 GiB runs; this
  judge reproduced both).

## Ground 3 again: the 25% re-measure threshold is narrower than the cited load effect

The amendment cites `judge2.md` for CPU time moving "about 40% on `S`" with load, then chooses to
re-measure only "every variant whose result lies within 25% of its limit in either direction". Its
own evidence shows that this threshold is too narrow. #231 measured at load 1.2–6.7, which is the range
where `judge2.md` saw that movement. Errors can enter two ways:

- **A variant measured as failing under load.** Load inflates CPU time, so a variant measured at
  1.25–1.4 times its limit can pass on an idle host. The threshold leaves it out.
- **`L` measured under load.** `L = S + 1000 (C − S)` scales with `C`. If `C` was inflated by up to
  40%, the idle re-measure lowers `L` by up to about 40%. A variant that passed by 25–40% under the
  old `L` can then fail under the new one. It too lies outside the threshold, because "its limit" is
  ambiguous between the old `L` and the new one.

Re-measuring costs CPU time and no tokens, by the amendment's own account.

**Cure.** Re-measure every variant whose result lies within 50% of its limit, or simply every
variant. Compare each one with the re-measured `L`. Record the load of every run.

## Grounds tried that do not hold

- **1 (scope).** It needs no human step. It does not touch 6.6, 6.7, 7.3, 7.4 or Article 9. It
  waives no shown security objection. Its author built, merged and approved nothing of its own.
- **2 (principles).** The worker failure is visible: a crash with a `RangeError`, not a silent
  result. It is a harness-made failure charged to TypeScript, and it is argued above under
  ground 3. Raising the net opens no memory hole, because `RLIMIT_DATA` and the cgroup bind first
  (measured above). `security: none`.
- **4 (veto, RFC).** No open veto and no core change.
- **5 (revert).** The text is defective but not unusable. Its first sentence (8 GiB) restores the
  earlier state, and its second ("should drop ... instead") is advice. Fold that advice into the
  cure above. The re-measure's revert ("accept the measurements of PR #231 as taken") is right.
- **6 (one recommendation).** It is one recommendation, apart from the revert sentence just noted.

The amendment's measured facts hold: 8 and 9 GiB fail, 10 and 16 GiB run a plain `.ts` program, and
a user's own `WebAssembly.Memory` fails under 16 GiB. What is refuted is the claim that 16 GiB
fails only programs that bring their own WebAssembly, and the 25% threshold.

## Routing

This is the first refutation, on ground 3. The decision agent revises the amendment once and a
fresh judge re-checks it. Until then, PR #233 should not merge as written.
