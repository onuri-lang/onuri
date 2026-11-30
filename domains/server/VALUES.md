# Server — VALUES

**Scope:** Linux network services (HTTP APIs, workers), direct syscalls, no libc.
**Baseline language:** Go.

## What we optimize (ranked)

1. Safety under untrusted input: no memory corruption, no injection
2. Concurrency: many connections, simple to write correctly
3. Predictable latency (p99), not only throughput
4. Developer speed: fast compile, readable errors, easy deploy (one static binary)

## Hard constraints (veto basis)

| ID | Constraint | Check |
|---|---|---|
| S1 | Memory safety by default. Safe code cannot cause use-after-free, out-of-bounds access, or data races. | Fuzzed L1 parser shows no out-of-bounds or race in interpreter checks; data race in safe code is a compile error |
| S2 | Scalable concurrency. 10,000 concurrent idle connections must not need 10,000 OS threads. | L2 runs 10,000 simulated connections; interpreter reports task count ≫ thread count |
| S3 | Cancellation and timeouts are first-class. Every blocking or async operation can be cancelled and resources are released. | L2 variant cancels half the connections mid-request; no leaked handles |
| S4 | Errors cannot be silently ignored. A fallible I/O call whose error is unused is a compile error. | Conformance test: ignored error fails to compile |
| S5 | Deterministic cleanup of resources (sockets, files) independent of GC timing. | Interpreter trace: handle closed at scope exit in L1/L2 |
| S6 | Bounded pauses. If any memory management pauses exist, their upper bound is documented and measurable. | Pause histogram in L2 benchmark (stage 1+) |
| S7 | Bytes and UTF-8 text are distinct types; invalid UTF-8 cannot become text without a check. | Conformance tests |
| S8 | Typed boundaries for queries and markup. String-built SQL or HTML from untrusted input must not type-check without an explicit escape/parameter step. | Litmus L1 variant with injected input fails to compile |

## Preferences (no veto)

- One standard async model, not several
- Structured concurrency (child tasks cannot outlive parent scope)
- JSON and HTTP in the standard library
- Fast incremental compile

## Litmus programs

### L1 — HTTP/1.1 request handler
Parse a request from a byte stream, route `GET /user/{id}`, return a JSON body; reject malformed requests with 400.

| Stage | Pass criteria |
|---|---|
| 0 | Correct responses on a fixed corpus of 200 valid and malformed requests; S1, S4, S5 checks pass. Responses are reported as (status, id) through the host; JSON bodies and S7/S8 wait for text types (spec/syntax-v0.md section 8) |
| 1+ | Same on Linux x86-64/ARM64 via raw syscalls; throughput and p99 vs Go baseline recorded |

### L2 — Concurrent connections with timeouts
Accept connections, each with a 2-second read timeout, echo one line, close.

| Stage | Pass criteria |
|---|---|
| 0 | 10,000 simulated connections in the interpreter scheduler; S2, S3 pass |
| 1+ | Real sockets; memory per idle connection vs Go recorded |

## Red flags

- Two incompatible async ecosystems (colored-function split with no bridge)
- Error handling that encourages `ignore` by default
- A runtime that must be tuned per deployment to avoid latency spikes
