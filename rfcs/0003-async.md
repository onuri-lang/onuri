# RFC-0003: Async

- **Status:** Decided (ADR-0005, 2026-12-01) — candidate a2
- **Author:** server lane (stage 1, ADR-0004)
- **Reviewers:** core domains (embedded, server, Android, AI/GPU) with veto; advisory network domain with opinion (N2). Major decision (CONSTITUTION 6.3)
- **Decides:** how Onuri code waits for I/O and timers without one OS thread per wait, how waiting work is cancelled, and what the IR sees of it
- **Blocks:** server graduation criterion 2 of ADR-0004 (server L2 needs this RFC decided)

## 1. Summary

This RFC fixes the parts of async that every core domain already agrees on (section 4), and puts three candidates up for decision (section 5):

- **(a)** stackless futures (`async fn` / `await`), lowered by the frontend to state machines, with an executor in the standard library;
- **(b)** (a) plus structured concurrency: tasks exist only inside a lexical scope, and leaving the scope cancels them;
- **(c)** no language async: explicit state machines over a library poll loop.

It answers the open question of spec/ir-v0.md section 10: **`await` is lowered in the frontend, and IR v0 gets no async instruction** (section 4, decision 5). It also defines the server **L2 litmus** and the `host.net` additions needed to run it (section 6).

**After round 1 (section 8).** No domain vetoed any candidate. The finalists are **a2** and **b**; a1 and c are dropped. The conditions every reviewer accepts are now decisions 8–16 of section 4. The trade-off left for Lumina:

- **a2** spends no novelty budget and is the smallest language. It loses the local-buffer-across-`await` pattern (Embassy style): buffers come from a pool or a `BufView`, which costs static RAM on embedded.
- **b** gives S3 and A4 by structure (no task outlives its scope) and keeps the local-buffer pattern by borrowing from the parent. It spends the novelty budget and has open soundness items: `pool.take()` handing out `&mut` from `&self`, the behaviour when every slot is full, and `forget` of a stored future (section 9).

## 2. Motivation

- ADR-0004 makes server L2 (one `await`, a 2 s timeout, half the connections cancelled) a stage-1 graduation item. That item needs this RFC.
- ADR-0003 adopts memory candidate A provisionally. It names borrows across `await` (S2, S3) and views across `await` (N2) as the first places where A could fail. Its core-domain review asks this RFC for:
  - cleanup on cancel for in-flight borrows, one async model only, and `BufView` across `await` (server);
  - no heap futures, and no runtime executor forced onto the UI thread (Android: A2, A3, A6);
  - a clear story for interrupts and waiting (embedded: E1–E5, E8).
- An async model is hard to change later. A second model added beside the first is a red flag of the server domain ("two incompatible async ecosystems").

## 3. Requirements from core domains

| Requirement | Source constraints |
|---|---|
| 10,000 idle waits need far fewer than 10,000 OS threads | S2 |
| Every wait can be cancelled, and cancelling releases every resource | S3, S5 |
| A program with no async pays nothing; no executor starts before `entry` / `onCreate` | A6, E4 |
| Async state needs no heap; its size is known at compile time | E1, E2, E3, A2 |
| No runtime-inserted pauses or steps (no hidden scheduler work) | E5, A2, S6 |
| Can run inside a host-driven event loop, without its own scheduler on that thread | A3 |
| UI-thread-only calls stay type-checked when work moves between tasks | A7 |
| Interrupt-to-task signalling goes through checked shared state | E8 |
| One async model, with a bridge to sync code | server red flag and preference |
| Safe code stays free of use-after-free and data races across `await` | S1, RFC-0001 4.7 |

Advisory (no veto, recorded as dissent): a view into a receive buffer survives one `await` without a copy, or a standard pattern does the same (N2).

AI/GPU: `cap(gpu)` code cannot use async (no dynamic dispatch, no recursion). No G constraint is affected.

Project rules: the novelty budget (CONSTITUTION 3.2, 4.2) and AI-first authorship (4.4). Stage 0's novel feature, the capability check, has passed its litmus programs, so one new novel feature may enter now; it would be the second of the two allowed in 1.0.

## 4. Fixed decisions (not up for debate)

These hold for every candidate. Reviewers may challenge them only with a hard-constraint violation.

1. **One async model.** Exactly one way to write waiting code is standard. Sync code calls async code only through one library bridge (`block_on`), and async code calls blocking code only through one marked bridge. *(server red flag)*
2. **No implicit allocation.** A suspended computation is an ordinary sized value. Where it lives (stack, static slot, pool, explicit allocator) is chosen in source. No language construct boxes it. *(E1, E2, A2)*
3. **No mandatory runtime.** No executor or thread starts before `entry`. The executor is library code the program calls, and it can be driven one step at a time from a host event loop. *(E4, A3, A6)*
4. **Cancellation is destruction.** Cancelling a suspended computation destroys its live state: every owned value live at the suspension point is dropped once, latest first (RFC-0001 4.1), and every borrow it held ends. There are no async destructors in this RFC (section 8). *(S3, S5)*
5. **The frontend lowers async; IR v0 is unchanged.** Every suspension becomes a state of a frontend-generated struct plus a `switch` over the state in a resume function. The IR sees structs, `switch`, calls and `drop` only. Reasons:
   - the x86-64 and Thumb-2 backends (ADR-0004) need no coroutine support;
   - state sizes are plain struct sizes, so the stack/static bound (E3) and `cap(no_heap)` keep working on IR alone;
   - the interpreter stays the oracle with no new instructions.
6. **Interrupt handlers stay synchronous.** A handler never resumes a task. It signals one through `Atomic` or `critical` state (E8 check of spec/ir-v0.md section 6), and main-context code resumes the task.
7. **Thread-safety properties apply to tasks.** A task that holds a non-sendable value (for example the UI-thread token of A7) cannot be moved to another thread. Stage 1 executors are single-threaded. The frontend computes sendability for every generated state struct from the values live in it; Android L2 has a negative variant for it (section 6). *(A7)*

Decisions 8–16 were added after round 1 (section 8). Every reviewer accepted them; they hold for both finalists.

8. **Waker shape.** A waker is a function pointer, a slot index and a generation counter. Waking is an atomic store. A wake whose generation no longer matches the slot (the task ended and the slot was reused) is a no-op. *(server, embedded, GPU)*
9. **Bounded executor step.** The executor offers `run_one()`, `run_ready(max)` and `run_until(deadline)`. There is no unbounded `run_ready()`. *(A2)*
10. **Closed indirect calls.** Every `call_indirect` target set is closed and known at compile time; otherwise the call is rejected under `no_heap`. This keeps the `no_heap`, stack-bound and E8 analyses sound. Interrupt handlers do not reach any `call_indirect`. *(embedded; its announced veto if unresolved)*
11. **No recursion in `async fn`.** A recursive `async fn` is a compile error, since its state would have no fixed size. *(E1, E3)*
12. **No async under `gpu`.** The frontend rejects every async construct (`async fn`, `await`, scope, executor types) under `cap(gpu)` as a capability error. Host-side awaits on GPU work are library code. The cases are part of the `gpu` conformance suite shared with RFC-0005, 0006 and 0007. *(GPU)*
13. **`cap(nonblocking)`.** Async functions are checked under a `nonblocking` capability, an extension of the stage-0 capability check (no new novel feature). It rejects blocking calls (`net_recv`, `wfi`, `block_on`) inside async code and inside a cancellation path. *(server, embedded)*
14. **Cancel points and graceful cancel.** Every `await` is a cancel point. Cancellation is synchronous: it finishes before the call that requested it returns, so an Android surface is released before the callback returns (A4). Graceful cancel is library code in two phases: a signal, then a hard cancel at a deadline. *(server, Android)*
15. **`forget` cannot skip cleanup.** Safe code cannot `forget` or leak a `resource` (or, under b, a scope). The S5 negative variant of L2 is a compile error. *(S5)*
16. **`BufView` is defined here**, minimally: a pool slot index, the slot's generation and a byte range. It is not refcounted; the pool owns the bytes, and a view whose generation is stale is rejected when used. *(server, N2)*

## 5. Candidates

All three satisfy section 4. They differ in what the language offers and in how borrows and cancellation are expressed.

The same server L2 handler is sketched in each, in temporary syntax (spec/syntax-v0.md rules plus the new words). `Conn` is a `resource struct` whose destructor calls `net_close`.

### Candidate (a): stackless futures, explicit executor

- `async fn f(...) -> T` is a function whose call returns a value of an anonymous type `impl Future<T>`. `await e` suspends until `e` is ready.
- The frontend turns the body into a struct (one variant per `await`, holding the locals live there) and a `poll` function. Precedent: Rust `async`/`await`, and Embassy for `no_std`.
- The standard library provides `Future`, `Waker`, `block_on`, a single-threaded `Executor<N>` with N fixed task slots, timers, and `timeout(d, fut)` / `select`.

```
async fn serve(c: Conn, buf: &mut [u8; 256]) {
    match await timeout(2000ms, read_line(&c, buf)) {   // the one await
        Ok(n)  => send(&c, &buf[0..n]),
        Err(_) => {},                                    // timed out: fall through
    }
}                                                         // c dropped here: net_close
```

**Borrows across `await` under memory candidate A.** The future type carries the lifetimes of the borrows it holds (`serve` above holds `&'a mut [u8; 256]`, so its future is `Future + 'a`). A borrow of the future's *own* local across `await` makes the state self-referential. Two sub-options:

- **(a1) Pinning, as in Rust.** A future may be moved before its first poll and never after; the executor polls it in place. Proven, but `Pin` is a known source of errors for humans and agents.
- **(a2) No self-borrow across `await`.** A local that is borrowed must not be live across an `await` while borrowed. Buffers come from outside (a per-connection slot in a pool, as in the sketch) or travel as an owned `BufView` handle. No `Pin` exists. This is a restriction of (a1), not a new feature. A borrow of static read-only data (a view of a text literal, RFC-0006) borrows nothing of the future and may be live across `await`; the v0 frontend allows it when the view is provably of a literal (spec/syntax-v0.md, a2 rule) and rejects every view whose source it cannot prove.

**Cancellation (S3).** Dropping a future cancels it. The generated drop for the current state drops what is live there: in the sketch, `c` (so `net_close` runs) and the end of the borrow of `buf`. `timeout` drops the inner future when the deadline passes. Risk: any `await` is a cancel point, so code that leaves a half-updated invariant across an `await` is "cancel-unsafe" (a known Rust problem).

**`no_heap` (embedded).** Futures are sized values. `Executor<N>` stores N task slots in a `global` or on the stack; `cap(no_heap)` accepts it. Task types are erased by a function pointer per slot (`call_indirect`, allowed outside `gpu`, with a closed target set: decision 10). An interrupt handler sets an `Atomic` ready bit; `wfi` + one executor step is the main loop (how that step avoids lost wakeups is open, section 9). Example: an embedded L2 variant where `await uart.read_byte()` replaces the polling pop.

**Android.** No heap, and no executor thread: on each host event, `onCreate`/touch code calls `executor.run_ready(max)` on the UI thread, then returns to the host loop (A2, A3; decision 9). Background work posts a result through a channel whose UI end holds the non-sendable UI token (A7). The waker is a C-ABI function that calls `ALooper_wake`, with no thread and no heap. The UI channel and UI token belong to the Android domain extension (CONSTITUTION 4.6), not the standard library.

**IR.** Nothing new: structs or enums for states, `switch`, `call_indirect`, `drop`, atomics.

**Novelty.** None. Rust and Embassy are the precedent; agents have seen a lot of Rust async.

### Candidate (b): structured concurrency

Candidate (a), plus one rule: **tasks exist only inside a `scope` block.**

- `scope(cap) |s| { ... }` is a block. `s.spawn(fut)` starts a child in one of `cap` slots, which belong to the scope.
- The block does not end until every child has ended. Leaving the block early, by `return`, `break`, error, timeout or the parent's own cancellation, **cancels all children** (decision 4), latest first.
- There is no free-standing `spawn`. The executor is still library code, but only scopes may hand it tasks. Slot return to the pool on task end is omitted from the sketch, and so is what `pool.take()` does when every slot is taken; both are open soundness items (section 9).
- Precedent: Trio nurseries, Kotlin `coroutineScope`, Swift `TaskGroup`, Java `StructuredTaskScope`. The server domain lists this as a preference.

```
async fn main_loop(pool: &Pool<[u8; 256], 10000>) {   // arena-style: take(&self) hands out disjoint slots
    scope(10000) |s| {
        loop {
            let c = await accept();
            let buf = pool.take();             // &'p mut [u8; 256]: a free slot of the parent's pool
            s.spawn(serve(c, buf));            // allowed: no child outlives the scope, so none outlives `pool`
        }
    }                                                       // every connection task ended here
}
```

**Borrows across `await` under memory candidate A.** Children may borrow from the parent's frame, because the scope is a block and cannot be leaked or forgotten. This is the case Rust cannot make sound for async (`mem::forget` on a scope future; the "scoped task trilemma"). Onuri can, because a scope is not a value. Otherwise the rules are the same as in (a); sub-options a1/a2 apply unchanged.

**Cancellation (S3).** It is part of the structure: a timeout is a scope with a deadline, and cancelling a parent cancels its whole subtree. No task can outlive the connection it serves, so a leaked handle needs a leaked scope, and that cannot be written.

**`no_heap`.** `cap` is a compile-time constant. Child slots live in the scope's own state, so the stack/static bound covers them (E3). A server with 10,000 slots puts the scope in a `global` or an allocated region, which is explicit (decision 2).

**Android.** Same as (a). Lifecycle maps naturally: an `Activity` scope ends at `destroy`, cancelling its work (A4).

**IR.** Nothing beyond (a). The scope lowers to a slot array plus a loop that drives children and drops them on exit.

**Novelty.** **Probably one unit.** Structured concurrency is proven, but only with a GC or heap tasks. Borrow-checked scoped async tasks with fixed slots and no heap have no shipping precedent. If chosen, this is the novel feature of stage 1 under CONSTITUTION 3.2, and the second of the two allowed in 1.0 (4.2). It must then pass its own litmus programs and AI measurement before any other novel feature.

### Candidate (c): no language async

- No `async`/`await` words. The library provides a poll loop: `net_wait` readiness, timers, and the `Future`/`poll` protocol of (a) as an ordinary trait (later: interface, per the core track).
- Each connection is a hand-written `resource struct ConnTask { conn: Conn, state: State, got: u32, deadline: u64 }` with a `poll(&mut self, now) -> Poll` function. The program keeps tasks in a fixed array or a pool.
- Precedent: C event loops (epoll + state structs), Rust before `async`/`await` (futures 0.1 combinators and hand-written `poll`), Embassy's lowest layer.

**Borrows across `await` under memory candidate A.** There is no `await`, so there are no suspended borrows. State that survives a wait is owned by the task struct. A view into the receive buffer becomes an owned `(buffer slot, range)` handle (`BufView`). N2 is met by the handle pattern, not by a surviving borrow.

**Cancellation (S3).** Drop the `ConnTask`: the destructor of `conn` runs. The same as (a), but every state is written by hand, so cancel-safety is visible.

**`no_heap`.** Trivial: a fixed array of task structs.

**Android, embedded.** Natural fit for A3 (host loop calls `poll`) and E4. This is how C and Embassy-less Rust firmware is written today.

**IR.** Nothing.

**Novelty.** None.

**Main risk.** Writing state machines by hand is slow and error-prone, which goes against the server domain's ranked value 2 ("simple to write correctly") and likely against agent first-try success. If language async is added later, it must lower to exactly this `poll` protocol (decision 1). Otherwise there would be two models. Choosing (c) therefore means "(a) without the sugar, for now", with the syntax decided later by a new RFC.

### Author's expectations (to be confirmed by litmus results, not by argument)

| | (a) futures | (b) structured | (c) state machines |
|---|---|---|---|
| Hard constraints | expected pass | expected pass | expected pass |
| Borrow across `await` (S1, ADR-0003 reopen trigger) | a1: needs `Pin`; a2: needs pool/`BufView` | as (a), plus parent borrows | not applicable: owned state |
| Cancellation cleanup (S3) | drop; cancel-unsafe code possible | by scope; leak not writable | drop; every state explicit |
| `no_heap` (E1–E3) | `Executor<N>` slots | scope slots, bounded by E3 | fixed task array |
| N2 zero-copy across `await` | borrow (a1) or `BufView` | same | `BufView` only |
| Server L2 source size | small | small | about 3× larger (estimate) |
| Novelty budget | 0 | likely 1 | 0 |
| Agent first-try success | unknown: measure | unknown: measure | unknown: measure (expected lowest) |

## 6. Server L2 litmus, concretely

domains/server/VALUES.md: "Accept connections, each with a 2-second read timeout, echo one line, close", with S2 and S3 checked. ADR-0004: one `await`, a 2 s timeout, half the connections cancelled. Round 1 added slot reuse, a shutdown cancel, S4 on `send`, a stale-waker check and bytes per task (server review).

### Program

- Accept every connection. For each one, read bytes until the first `\n`, with a **deadline of 2000 ms after accept** (virtual clock).
- If the line is complete before the deadline, send it back byte for byte, including `\n`, then close. `send` returns a `Result` (RFC-0005); the handler must use it (S4).
- If the deadline passes first, cancel the read and close without sending.
- The program has **10,000 task slots**. When all are taken it stops accepting until a slot frees; it never drops a pending connection.
- On **shutdown** (section "What `host.net` must add"), the program stops accepting and cancels every live task at once.
- The handler source has **exactly one `await`** (the read with timeout). It may run more than once when a line arrives in several chunks.
- At the cancel point the handler holds its partial line in a buffer: a pool slot or a `BufView` (a2), or a borrow of the parent's buffer (b). So cancellation runs while a view of in-flight data is live, which is what ADR-0003 asks to test.
- `Conn` is a `resource` whose destructor calls `net_close` (ADR-0003 server condition, S5). No explicit `net_close` call appears in the handler.

### Scenario (fixed, seeded)

- **20,000 connections in two waves, at most 10,000 live.** Ids 0–9999 arrive in 0–500 ms. Ids 10000–19999 arrive in 2600–3100 ms, after every first-wave connection has closed, so every slot is reused at least once.
- **Even ids complete:** a line of 1–200 bytes, split into 1–4 chunks, the last chunk arriving 0–1500 ms after accept.
- **Odd ids are cancelled by the timeout:** they send 1–3 chunks of a line with no `\n`, then stall. Some stall at 0 bytes, so a cancelled task may hold an empty buffer.
- **Shutdown at 4000 ms.** Every connection still open then (second-wave odd ids, and second-wave even ids whose line is not yet complete) is cancelled by the shutdown, not by its timeout.
- A send never blocks in L2 (the host accepts every byte), so the only wait is the read.

### Pass criteria (stage 1, interpreter)

1. **Echo.** Each connection whose line completes before both its deadline and shutdown receives exactly its line, then is closed.
2. **Timeout and shutdown (S3).** Every other connection gets no bytes and is closed at exactly min(accept + 2000 ms, 4000 ms) on the virtual clock. A close after that time counts as a failure, and so does a close before it.
3. **No leaks (S3, S5).** Every accepted handle is closed exactly once. At the end, 0 handles are open and 0 tasks are live. An operation on a closed handle is a host protocol error.
4. **Scale and slot reuse (S2).** The interpreter reports peak live tasks ≥ 9,000 and ≤ 10,000 with one OS thread, all 20,000 connections served through the 10,000 slots, and the bytes of state per suspended task.
5. **Stale wakers (decision 8).** After the second wave reuses the slots, the program fires every saved first-wave waker once. Each is a no-op: no second-wave task is polled because of it, and the program reports the count of stale wakes (10,000).
6. **No hidden work (E5, S6).** Runtime-inserted steps = 0: the executor is program code and is counted as such. Heap operations are reported; they are not a pass criterion for the server.
7. **Negative variants (must fail):**
   - a handler that keeps a `&mut` borrow of a shared buffer across the `await` while another task uses the buffer → compile error (S1);
   - a variant that `forget`s or leaks a `Conn` → compile error (S5, decision 15);
   - a handler that ignores `send`'s result → compile error `unused_result` (S4, RFC-0005);
   - a handler that calls blocking `net_recv` inside the async function → capability error (decision 13);
   - a variant whose deadline is 2001 ms → criterion 2 fails;
   - under (b), a spawn outside a scope → compile error.

Stage 1, native (ADR-0004): the same program on x86-64 Linux, against a client that replays the scenario over loopback in real time. Criteria 1–3 must pass; criterion 2 allows the timer resolution of the native clock (±10 ms). The program raises its file limit with `setrlimit`; if the runner refuses, the native run uses at least 1,000 connections with the same ratios (two waves, half live cap). Peak tasks and bytes per suspended task are recorded against Go (goroutine per connection).

### What `host.net` must add (spec/ir-v0.md section 7)

Today `host.net` has no time, no "would block" and no cancellation. L2 needs:

| Extern | Meaning | Native mapping |
|---|---|---|
| `@clock_now_ms() -> u64` | Virtual monotonic clock, in ms. It starts at 0 and moves only inside `@net_wait`. | `clock_gettime(CLOCK_MONOTONIC)` |
| `@net_wait(ptr<i32> ready, u32 cap, u64 until_ms) -> u32` | Moves the clock to the earliest of `until_ms` and the next host event. Writes up to `cap` ids that are ready (readable, `-1` for "accept pending", or `-2` for "shutdown requested") and returns their count, which is 0 when `until_ms` was reached. `-1` is edge-triggered: **on `-1`, accept until `net_accept` returns -1** (see "Implementation decisions" below). This is the executor's only blocking call. | `epoll_wait` with a timeout |
| `@net_accept() -> i32` | Changed: `-1` means no connection pending now, `-2` means no more connections ever (always so after shutdown). | `accept4(..., SOCK_NONBLOCK)` |
| `@net_try_recv(i32, ptr<u8>, u32 cap) -> i32` | `n > 0` bytes, `0` at end of stream, `-1` would block. `cap` 0 is a protocol error | `recv` with `EAGAIN` |
| `@net_send(i32, ptr<u8>, u32 len) -> u32` | Bytes sent. In L2 it always sends all of them. | `send` |
| `@net_close(i32)` | Unchanged. A second close, or any use after close, is a protocol error. | `close` |

The host also has to provide:
- **Scenario input:** per connection, the arrival time and a list of `(time, bytes)` chunks, plus the shutdown time. A seed fixes the scenario of the previous subsection. Native: shutdown is `SIGTERM`, seen through a `signalfd` in the same `epoll` set.
- **Trace:** per connection, accept time, bytes received, bytes sent and close time. The open-handle count at end of run.
- **Counters:** in addition to section 7's: peak live tasks, bytes per suspended task and stale wakes, reported by the program through `@net_emit(-1, kind, n)` (kinds 1, 2, 3), since tasks are program values that the host cannot see; OS threads used (always 1 in the interpreter); and the final virtual time.
- **No cancellation extern.** Cancellation is program-side (decision 4). The host only observes its effect, the close and its time. A host-side "peer reset" is not part of L2.

Existing L1 programs keep working: `net_recv` stays, as a blocking read that never sees the clock.

**Implementation decisions** (ADR-0005 rule for open items: settled in the implementing PR, server lane, PR #60):
- **Accept readiness is edge-triggered.** `-1` is reported once per batch of new connections. The program must accept until `net_accept` returns -1. A level-triggered `-1` would wake a program at its task limit again and again; in the interpreter that freezes the virtual clock. The native runtime keeps the backlog pending after EMFILE/ENFILE/ENOMEM/ENOBUFS (it reports `-1` again within 10 ms until accept drains the backlog), so no connection is stranded. `-2` and readable ids stay level-triggered.
- **Tie rule.** The deadline is exclusive: a line that completes at the instant of its deadline, or of shutdown, is cancelled, not echoed. A loop expires deadlines before it reads.
- **`net_send`** returns `len` natively too: on a full socket buffer the runtime waits for writability and goes on. A smaller count means the peer is gone and must be handled as a failed send.
- **`net_close` with unread input** sends RST natively (the kernel does so), so that peer sees a reset rather than end of stream. The interpreter records only the close.

**Frontend implementation (stage 1 slice for server L2; spec/syntax-v0.md "Async")**, choices recorded under the ADR-0005 rule:
- **The executor is program code**, not generated: slot generations, the ready queue, `wake`, the bounded `run_ready(max)` and cancel are written in Onuri in litmus/server/l2-async.a.onu. v0 cannot store structs in global arrays and has no function pointers, so the frontend generates only what needs them: the task pool `@f.tasks: [f.state; N]` and `f::start` / `f::poll` / `f::cancel` / `f::state_bytes`. There is no unbounded step to reject (decision 9); the bounded step is library code.
- **Waker and closed indirect calls (decisions 8, 10).** A `Waker` is `{ slot, gen }`. Each pool belongs to one task type, so the function-pointer part is that type and no `call_indirect` exists: the target set is closed by construction.
- **Leaf futures** are plain functions `fn f(w: Waker, …) -> Option<T>`; `await` re-polls them. `timeout(d, fut)` and `select` are not in the slice: the L2 read takes its deadline as an argument and is ready with -1 once it passes.
- **`cap(nonblocking)`** is an IR capability on the generated poll and cancel functions, checked through every call they reach, destructors included (the cancellation path). Blocking externs: `net_recv`, `net_wait` (the executor's wait, so it stays in sync code), `wfi`, `ui_next_event`.
- **Re-entrancy.** While a task is polled or cancelled its slot has a running tag; a task operation on that slot from inside the poll, or from a destructor run by the cancel, traps.
- **Stale wakes (criterion 5)** are counted as follows: whenever a slot is reused, the program fires the previous task's waker once. That counts every reuse (20,000 minus the peak at full scale, so at least 10,000), not exactly the first wave.
- **Scope cuts:** one `await` form (statement, leaf future only), no `await` of an `async fn` (so no recursion is possible, decision 11), no `await` in `match` arms, `for` bodies, `critical` or `unsafe`; a task returns nothing; no sendability (decision 7), `forget` (decision 15), `BufView` type (decision 16: L2 uses a pool slot index), two-phase graceful cancel (L2 needs only the hard cancel), `block_on`, or embedded/Android variants. Every local takes its own state field (no sharing between states).

### Embedded L2-async and Android L2 (round 1 requirements)

These are litmus programs of section 7, step 2. They are not graduation programs, but a finalist that fails one has failed a domain's hard constraint.

**Embedded L2-async.** The main loop awaits the UART byte that the interrupt handler signals.
- Heap operations = 0 and runtime-inserted steps = 0.
- The checker reports the stack bound, including every task slot (E3).
- The handler wakes the task with one atomic store and reaches no `call_indirect` (decisions 8, 10).
- The idle step loses no wakeup: a byte that arrives between the ready check and `wfi` is still handled (mechanism open, section 9).
- Negative variants: the handler touches task state without `Atomic` or `critical` → E8 error; an indirect call with an open target set → rejected under `no_heap`; a recursive `async fn` → compile error; `wfi` or `block_on` inside async code → capability error.

**Android L2.** A background task computes a result and posts it to the UI thread.
- The UI thread drives the executor only through bounded steps (`run_ready(max)`, `run_until(deadline)`), and the waker calls `ALooper_wake` through the C ABI, with no thread and no heap.
- Lifecycle tests: `onDestroy` (and surface loss) with tasks still pending cancels them synchronously; every resource, including the surface, is released before the callback returns (A4).
- Negative variants: a direct UI call from the background task → compile error (A7); moving a task whose state struct holds the UI token to another thread → compile error (decision 7).
- Under b: a scope whose stored future is forgotten stays sound (section 9).

## 7. How this RFC is decided

Same procedure as RFC-0001 section 7, scaled to stage 1:

1. The server lane adds the `host.net` externs of section 6 to the interpreter (all candidates need them). The core lane implements frontend lowering for (a) and (b) in branches `rfc-0003/a` and `rfc-0003/b`. (c) needs no frontend work.
2. Experts write litmus programs per candidate:
   - **server L2** (section 6);
   - an **N2 variant** of network L1, with one `await` between parse and use;
   - **Android L2** (section 6, "Embedded L2-async and Android L2");
   - **embedded L2-async** (same subsection). This checks only that async is not forced on embedded and is usable there; the polling L2 stays the graduation program.
3. Pilot: 5 async tasks per candidate (for example a timeout around a read, fan-out with a join, cancel on the first error, a pipeline of two stages, graceful shutdown), with Rust + Embassy/tokio as the reference. Record first-try compile success and test pass rate. Lesson of RFC-0001 section 10: remove confounds that belong to other features (the `no_heap` annotation on externs) from the task texts first.
4. Independent opinions → one rebuttal round → moderator summary → Lumina decides (ADR-0001: within 3 rounds, or Lumina decides directly).

**Decision order:**
1. Any candidate with an unresolved hard-constraint veto is out.
2. Among the rest: higher agent first-try success wins, unless the gap is under 10 points.
3. Then: fewer litmus programs that are not expressible.
4. Then: smaller novelty-budget spend. Between (a) and (b) with equal results, (a) wins under this rule. Under rule 3, (b) can still win if scoped borrows make a litmus program expressible that (a2) cannot express.

Sub-options a1/a2 are decided by the same pilot. If they tie, a2 is chosen, because it is the smaller language.

After round 1 only a2 and b remain, so step 1 builds `rfc-0003/a2` and `rfc-0003/b`. Round 1 was a paper review: step 2 had not run. Lumina may decide between the finalists now (ADR-0001) or after the pilot.

## 8. Debate record (round 1, 2026-12-01)

All four reviews are paper reviews; no litmus program could run (section 7, step 2 not done).

| Domain | Verdict | Ranking | Main conditions |
|---|---|---|---|
| Server | no veto | b (with a2) > a2 > a1 > c | `forget` of a resource must be a compile error (S5); cancel at every `await`; two-phase graceful cancel in the library; `cap(nonblocking)`; minimal `BufView` here; generation on wakers; decide thread migration now; L2 additions (section 6) |
| Embedded | no veto yet; will veto if open indirect calls remain | a2 > b > a1 > c | closed `call_indirect` target sets; handlers reach no `call_indirect`, wake = atomic store; waker = fn pointer + slot; idle step free of lost wakeups; no recursive `async fn`; cancellation path rejects `wfi`/`block_on`; L2-async with heap 0, runtime 0, E8 negative variant, stack bound |
| Android | no veto; unbounded `run_ready()` (A2) or unchecked sendability (A7) could become one | b (a2 sub-option) > a2 > a1 > c | bounded executor step; C-ABI waker on `ALooper_wake`; sendability of state structs; synchronous cancel (A4); lifecycle tests; under b, sound when a stored future is forgotten; UI channel and token in the Android extension |
| AI/GPU | no veto | a2 > c > b > a1 | frontend rejects async under `gpu`; waker = fn pointer + slot; host awaits are library code |

**Moderator summary.** No candidate is vetoed, and no domain puts a1 or c first, so the finalists are a2 and b. Server and Android lean to b, embedded and GPU to a2 (GPU puts c between them, but GPU code cannot use async at all, decision 12). The conditions do not conflict with each other and hold for both finalists, so they are now decisions 8–16 and the L2 definitions of section 6. What is left is a value choice, not a constraint violation: b buys S3/A4 by structure and the local-buffer pattern with the second novelty unit and three soundness items still open; a2 costs nothing in novelty and gives up that pattern. Under CONSTITUTION 3.2 this choice is Lumina's.

## 9. Open for decision

- **Finalist: a2 or b** (sections 1 and 8). Lumina decides.
- **b soundness items.** Must be closed before b can be accepted:
  - `pool.take()` hands out `&mut` from `&self`: what proves the slots disjoint (a generation-checked slot handle, or a scope-owned free list)?
  - Every slot full: does `take` (and `spawn`) wait, return `Err(Full)`, or trap?
  - `forget`: decision 15 forbids it for resources and scopes; does a future stored inside a struct keep the scope sound when the struct is forgotten (Android)?
- **Lost-wakeup-free idle step (embedded).** Either allow `wfi` inside `critical` with Cortex-M PRIMASK semantics (a pending interrupt wakes the core even while masked), or add `wfe`/`sev`. Either way the interpreter must match; today it rejects `wfi` in `critical`.
- **Thread migration.** The server asks to decide now whether tasks can ever move between threads. Stage 1 executors are single-threaded (decision 7); the question is whether 1.0 promises that tasks never migrate, or only that sendability (decision 7) is computed so that migration can be added.

## 10. References

- docs/adr/0003-memory-model.md (Conditions; Core-domain review) · docs/adr/0004-stage-1-plan.md (server lane, graduation criterion 2)
- rfcs/0001-memory-model.md sections 4, 5, 7, 8, 10 · spec/ir-v0.md sections 6, 7, 10 · spec/syntax-v0.md section 6
- `domains/server/VALUES.md` S1–S6 and L2 · `domains/android/VALUES.md` A2, A3, A6, A7 · `domains/embedded/VALUES.md` E1–E5, E8 · `domains/network/VALUES.md` N2
- CONSTITUTION 3.2, 4.2, 4.4, 6.3
- Prior art: Rust `async`/`await` and `Pin` (RFC 2394, RFC 2349); Embassy executor; tokio `select!`/`timeout` and cancel-safety notes; Trio nurseries and "Notes on structured concurrency" (N. J. Smith); Kotlin coroutines `coroutineScope`; Swift `TaskGroup`; Java `StructuredTaskScope` (JEP 453); the scoped-task trilemma (tmandry, 2023); epoll
