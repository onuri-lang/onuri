# ADR-0003: Memory model: candidate A (provisional)

- **Status:** Accepted (provisional)
- **Date:** 2026-12-01
- **Decided by:** Lumina (ADR-0001 debate stop line: "Lumina decides directly")
- **Decides:** RFC-0001 (memory model)

## Context

RFC-0001 put three ownership candidates up for decision: A, references with lifetimes (the Rust model); B, parameter modes and second-class views; C, B plus reference counting per module. Its section 7 decision order needs vetoes (rule 1), agent first-try success (rule 2), litmus expressibility (rule 3) and the novelty budget (rule 4).

Two AI pilots (RFC-0001 section 10, `pilot/results/`) did not separate the candidates:
- 0 ownership errors in 30 first attempts;
- every failure (8 of 8) came from the shared capability annotation, not from any ownership rule.

The Rust baseline, which is close to full candidate A including lifetime annotations, succeeded 10 of 10 on the first try. That includes a reader that stores a view with an explicit lifetime, which is A's main stated risk.

## Decision

Candidate **A** (ownership with borrowing and lifetimes) is the memory model, provisionally. The fixed decisions of RFC-0001 section 4 stay as written.

Reasons:
- Agents did as well under A as under B and C.
- A spends no novelty budget. CONSTITUTION 3.2 allows one novel feature at a time, and stage 0's is the capability check.
- A is the most proven model at scale and is the closest to what agents have seen in training.

## Conditions

- **Provisional until IR v1.** It is reopened if L2 litmus programs (stage-0 tracking, stage-1 work) show a hard-constraint failure under A. The first places to look are borrows across `await` (S2, S3) and zero-copy views across `await` (N2).
- **Async.** The async RFC must handle borrows across `await`. A handle-based buffer view (`BufView`, RFC-0001 section 8) may come in as a standard-library type without reopening this ADR.
- **Rule 1 (vetoes).** Core-domain reviews of candidate A are recorded below. An unresolved veto would block graduation criterion 1 of ADR-0001.
- **Frontend.** The v0 frontend keeps B and C as recorded experiments. New language work targets A only.

## Consequences

- RFC-0001 status: Decided (A, provisional).
- `spec/syntax-v0.md` section 6 keeps all three candidates for the record; new examples and litmus programs are written for A.
- Next stage-0 work: the capability annotation usability (the cause of every pilot failure), the remaining graduation criteria (capability rejections per domain, the benchmark), and L2 litmus programs under A.

## Core-domain review

Rule-1 veto check of candidate A (2026-12-01): one review per core domain against its `VALUES.md`, by the domain expert agents (`onuri-lang/harness`, `agents/expert-*`). **No veto from any core domain.** Graduation criterion 1 of ADR-0001 is met.

- **Android: no veto.**
  - A1–A6 met or not affected. `android_l1` passes under A, with no runtime steps and each surface released exactly once.
  - A7 (compile-time UI-thread check) is possible with a non-sendable token. No evidence yet; it needs L2.
  - Conditions:
    - async borrows on the UI thread must not force heap futures or a runtime executor (A2, A3, A6);
    - port the lifecycle leak tests from the B program to the A program;
    - write L2 under A with a failing UI call from a background task;
    - callback contexts that hold borrows need a clear `unsafe`/`'static` story;
    - (preference) deferred or batched drop for long `Rc`/`Arc` chains.
- **Server: no veto.**
  - S1, S5 and S6 are met, and S4, S7 and S8 are not affected. Server L1 passes under A with no heap use and no copies.
  - S2 and S3 are not made impossible: Rust/tokio is the precedent. They are not measured until L2 exists.
  - Conditions:
    - write the S2/S3 L2 litmus under A before graduation (this is the reopen trigger);
    - the async RFC must cover cleanup on cancel for in-flight borrows, avoid two async models, and allow `BufView` across `await`;
    - make connections in server L1/L2 a `resource`, so that S5 is tested;
    - add an S4 conformance test once there are error types.
  - Dissent: lifetime friction is A's real cost for servers once async exists; B is expected to be easier for L2. This is a preference.
- **AI/GPU: no veto.**
  - G1 and G3–G7 are met or not affected; they come from the fixed decisions in RFC section 4.
  - G2 is met in principle. Address spaces are not yet written on A references in the v0 source, and the interpreter does not enforce them yet.
  - `gpu_l1` passes under A, including 257×129.
  - Conditions:
    - **Kernel aliasing.** A needs an explicit rule for kernel parameters and shared memory, because every invocation holds `&mut` to the same buffer. That means a per-grid view type, or `unsafe` plus a race check between barrier phases. Otherwise "data-race freedom in safe code" (4.7) does not hold on the GPU.
    - **Address-space syntax.** Spec the syntax on references (for example `&'a shared [f32]`), forbid conversions between spaces, and add the G2 conformance test.
    - **Host memory in kernel launches.** Passing a borrow of host memory into a kernel launch must not compile without an explicit transfer.
    - **L2.** Write the L2 parallel reduction under A.
- **Embedded: no veto.**
  - E1–E10 are met. `l1-blink` compiles and passes `check` under A.
  - Under A, borrowing a handler-shared `global var` is rejected today, but only because of a frontend limit.
  - Conditions:
    - when references to globals arrive, `&`/`&mut` of a handler-shared global must be a compile error unless the access goes through `Atomic`, `critical` or `unsafe`; add a regression test then;
    - the provisional status depends on the embedded L2 (interrupt/main ring buffer) passing E8 under A;
    - the stack-bound report (E3) is still owed (this holds for every candidate).

**Shared condition.** Every domain points to L2 under A: embedded interrupt ring buffer (E8), server `await` + timeout + cancellation (S2, S3), Android UI-thread check (A7), GPU parallel reduction (G7). They are the reopen evidence named in "Conditions" above. The advisory network domain was not asked; its N1/N2 concerns are the `BufView` condition.


## References

- RFC-0001 sections 4, 5, 7, 10
- `pilot/results/2026-12-01/`, `pilot/results/2026-12-01-pilot2/`
- ADR-0001 graduation criterion 1 and stop lines
