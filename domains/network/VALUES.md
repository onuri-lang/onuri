# Network — VALUES

**Scope:** protocol implementation and packet processing: TCP/UDP framing, TLS, QUIC, DNS, binary protocol parsers, buffer management, zero-copy I/O. Applies on servers, embedded network stacks, and mobile clients.
**Baseline languages:** C (for packet paths), Rust (for protocol libraries), Go (for services).

## What we optimize (ranked)

1. Correct parsing of hostile input: no overreads, no ambiguity, no crash on malformed packets
2. Zero-copy and few copies: data stays in the buffer it arrived in
3. Buffer reuse: steady-state I/O does not allocate
4. Exact wire formats: byte order, bit fields, packed headers

## Strong requirements (no veto — recorded as dissent if unmet)

Advisory domains cannot veto (CONSTITUTION 6.3). If a decision fails one of these, the dissent goes into the ADR, and repeated failures trigger review for promotion to core.

| ID | Requirement | Check |
|---|---|---|
| N1 | Zero-copy views. A parsed message can refer to bytes inside the receive buffer without copying, for at least the lifetime of the handler that processes it. | L1: interpreter reports zero byte copies between receive and handler |
| N2 | Views across async steps. A view into a buffer can survive an `await` (or equivalent) within one connection handler, or the language offers a standard pattern that does the same without copying. | L1 variant with one `await` between parse and use |
| N3 | Buffer pools. Steady-state send/receive can run with zero allocations using reusable buffers. | L2: zero heap operations after warm-up |
| N4 | Bounds-checked parsing that compiles to few checks. Reading a header field is checked, and a sequence of reads from a length-checked region needs no repeated checks. | Interpreter counts bounds checks in L1 |
| N5 | Explicit byte order and wire layout. Big/little-endian integer types and packed header structs. | Conformance: header round-trip byte-for-byte |
| N6 | Constant-time primitives available for crypto (no secret-dependent branches or memory access). | Library-level, tracked for TLS work |

## Preferences

- Parser combinators or a declarative wire-format DSL as a domain extension (CONSTITUTION 4.6)
- One buffer type shared by server, embedded and Android stacks

## Litmus programs

### L1 — Length-prefixed frame parser
Read a TCP byte stream of frames `[u16 BE length][u8 type][payload]`; dispatch by type; handler reads payload fields without copying. Frames may be split across reads.

| Stage | Pass criteria |
|---|---|
| 0 | Corpus of 500 frames including split, truncated and oversized; correct dispatch; malformed frames rejected; N1, N4, N5 checks |
| 1+ | Linux raw syscalls; throughput vs Rust baseline |

### L2 — UDP echo with a buffer pool
Receive datagrams into pooled buffers, echo back, return buffers to the pool.

| Stage | Pass criteria |
|---|---|
| 0 | 100,000 simulated datagrams; zero allocations after warm-up (N3) |
| 1+ | Real sockets; packets/s vs C baseline |

## Red flags

- A memory model where any view into a buffer must be copied out to be kept
- Standard I/O APIs that return newly allocated buffers by default
- Byte order left to host endianness
