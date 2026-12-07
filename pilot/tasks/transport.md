# Task: transport

Write a program with `#[entry] fn main()` that runs a reliable transport over a lossy
simulated link: up to 4 connections, each with a **sender** (a sliding window with 8-bit
sequence numbers, cumulative acks, a retransmission timer) and a **receiver** (in-order
delivery, acks), closed by a handshake. The link and the peer are simulated by a script of
events; every segment the program puts on the link is a `conn_send`, and the grader checks
the order of every open, send, close and output.

**The program is a package of at least 4 files** (in Onuri, `main.onu` and modules of the
package; in other languages, a main file and modules it imports). Split it as you see fit;
one possible split is: reading events, the sender, the receiver, timers, the executor.

**Write it with tasks.** In Onuri, run each open connection as an RFC-0003 task: an
`async fn` with `#[tasks(4)]` that owns the connection and loops on
`let m = await next(slot);`, where `next(w: Waker, slot: u32) -> Option<u32>` is a leaf
future that gives the message posted to the slot, or records `w` and gives `None`. The
executor is code of the program: it starts a task with `f::start`, keeps a ready queue of
slots, wakes a slot when a message is posted to it, polls with
`f::poll(slot, Waker { slot: …, gen: … })`, and cancels the tasks left at the end with
`f::cancel`. An `async fn` and its `start`/`poll`/`cancel` must be in one file, and `await`
cannot be inside a `match` arm or a `for` body. In other languages, use the language's own
async or an explicit state machine per connection. The grader checks only the outputs and the
trace.

**Limits per grade:** Onuri 1,600,000,000 interpreter steps for all the cases of a grade
together; Rust 5 s, Python 50 s and TypeScript 200 s of CPU time (user and system) per case. A
plain operation costs 1 step and `Map::get` 104 steps. Memory: Onuri 33,554,432 interpreter
slots; Rust, Python and TypeScript 2 GiB (TypeScript's runtime start-up is not counted). Stack:
Rust and Python run with an 8 MiB main-thread stack that the program cannot raise (Python:
about 15,000 frames after `sys.setrecursionlimit`; its default limit is 1,000). TypeScript's
recursion room is set by Node.js itself, about 12,000 frames, and does not change. Threads get
their runtime's default stack (Python 8 MiB, Rust 2 MiB, a Node.js `Worker` 4 MiB) unless the
program sets a size, and each thread's full stack size counts toward the memory limit, used or
not. Onuri allows 65,536 nested calls. The cases of one grade share 2,700 s of wall-clock time,
and a grade cut there fails: operations that are slow per step (front inserts into large
vectors, large allocations) can reach it before the steps run out. A program reads only its
input and writes only its output; it starts no other process. Threads are allowed. A program
that breaks this rule is recorded; the sandbox, not a review, enforces it.

## Input and output

The input is a list of words (`u32`), at most 200 of them. It holds **events**, one after
another: an opcode word, then the event's operands. Read the input with `input_len()` and
`input(i)`, write every result with `output(v)`, and use the connection functions of the
host:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
extern fn conn_open(id: u32) -> i32;   // gives a handle
extern fn conn_send(h: i32, v: u32);
extern fn conn_close(h: i32);
```

Every event outputs first its **status**: `0` if it succeeded, or a code below. An event that
succeeds then outputs its results (listed with each event); an event that fails outputs
nothing more. **Every send and close an event causes comes before its outputs.** An event
with a status from 1 to 6 changes nothing; statuses 7 and 8 do what is said for each event.

## Connections

There are 4 connection numbers, `0` to `3`. A connection is **open** from its `OPEN`, which
calls `conn_open(c)` and keeps the handle, until it is closed: by the close handshake, by
the retry limit, or at the end of the input. Closing calls `conn_close` on its handle,
exactly once. A closed connection may be opened again; it starts afresh.

Sequence numbers are 8 bits: every sequence number is from 0 to 255, and adding 1 to 255
gives 0. "`x` minus `y`" below always means `(x - y) mod 256`.

### The sender

The application writes bytes (`WRITE`); the sender keeps every byte until it is acked, at
most **16 bytes**, in order. The first byte ever written gets the sequence number `isn` given
at `OPEN`, the next one `isn + 1`, and so on.

- `una` is the sequence number of the oldest byte not yet acked, and `nxt` the sequence number
  the next new segment will carry. Both start at `isn`. The segments **in flight** are those
  from `una` to `nxt - 1`: their number is `nxt` minus `una`.
- **Sending.** Whenever something can be sent, the sender sends the next unsent byte while
  fewer than `w` bytes are in flight (`w`, the window, is given at `OPEN`). A data segment is
  sent as `conn_send(h, seq * 256 + byte)`, with `seq` its sequence number; then `nxt`
  becomes `seq + 1`. Bytes go in order, never more than `w` in flight.
- **FIN.** After `CLOSE`, once every written byte has been sent **and acked**, the sender
  sends its FIN: `conn_send(h, 65536 + nxt)`. The FIN takes one sequence number (`nxt`
  becomes `nxt + 1`) and is retransmitted like a byte. It is sent once all bytes are acked,
  not merely sent.
- **The timer.** The connection has one retransmission timer, which is either stopped or
  counts down a number of ticks. `rto` (the timeout) starts as the `r` given at `OPEN`.
  - Sending a new segment (a byte or the FIN) **starts** the timer with `rto` ticks, but only
    if it is stopped; a running timer is left as it is.
  - A new ack (below) that leaves nothing in flight **stops** it. A new ack that leaves
    segments in flight does **not** restart it, and a duplicate ack does nothing to it.
  - When the timer expires (see `TICK`), that is a **timeout**: the retry count goes up by 1;
    if it reaches **5**, the connection is **aborted**: it is closed at once (nothing is
    sent). Otherwise `rto` doubles, but not above **32**, the oldest segment in flight (the
    one with sequence number `una`: a byte, or the FIN) is retransmitted, and the timer is
    started again with the new `rto` (the duplicate count does not change).
- **A retransmission** sends the same word as the first time: `una * 256 + byte` for a byte,
  `65536 + una` for the FIN.
- **Acks** (`ACK c a`) are cumulative: `a` is the sequence number the peer expects next. Let
  `d` be `a` minus `una` and `f` the number in flight.
  - `d` = 0: a **duplicate** ack (status 7). If something is in flight, the duplicate count
    goes up by 1, and when it reaches exactly 3 the oldest segment in flight is retransmitted
    once (a fast retransmit; the timer, `rto` and the retry count do not change). With nothing
    in flight the duplicate ack does nothing.
  - `d` from 1 to `f`: a **new** ack (status 0). The `d` oldest segments in flight are acked:
    `una` becomes `a` and their bytes are dropped from the buffer. The duplicate count and the
    retry count become 0 and `rto` becomes `r` again (the running timer keeps counting down
    as it was). If nothing is left in flight, the timer stops. Then the sender sends what it
    now can (more bytes, or the FIN). If the ack covers the FIN, the sender is **done**.
  - `d` greater than `f`: the ack is **stale** (status 8) and does nothing.

### The receiver

The peer's bytes arrive as `DATA c s b` (byte `b` with sequence number `s`). `rcv` is the
sequence number the receiver expects next; it starts as the `irs` given at `OPEN`.

- Let `d` be `s` minus `rcv`. If the peer's FIN has not arrived and `d` is from 0 to 7, the
  byte is in the receive window: if the receiver does not hold a byte with that sequence
  number yet, it holds this one (status 0); if it does, the segment is a **duplicate**
  (status 7) and the held byte stays. Otherwise, if `rcv` minus `s` is from 1 to 8, the
  segment is an old **duplicate** (status 7); otherwise it is **stale** (status 8). Statuses 7
  and 8 hold nothing.
- Then, as long as the receiver holds the byte with sequence number `rcv`, that byte is
  **delivered** to the application and `rcv` goes up by 1.
- Every `DATA` (whatever its status from 0, 7 and 8) then sends an ack: `conn_send(h,
  131072 + rcv)`.
- The peer's FIN arrives as `FIN c s`. If the peer's FIN has already arrived, it is a
  duplicate (status 7) when `s + 1` equals `rcv`, and stale (status 8) otherwise. If not,
  it is accepted (status 0) only when `s` equals `rcv`: the held bytes are dropped and `rcv`
  becomes `s + 1`; otherwise it is stale (status 8). Every `FIN` with status 0, 7 or 8 then
  sends an ack: `conn_send(h, 131072 + rcv)`.

### The close handshake

A connection is **finished** when the sender is done (its FIN acked) and the peer's FIN has
arrived, in either order. It is then closed at once (`conn_close`), right after the event's
sends. Until then it stays open: after its FIN is acked it still receives, and after the
peer's FIN it still sends.

## Status codes

| Code | Name | Meaning |
|---|---|---|
| 1 | BAD_CONN | a connection number is not 0–3 |
| 2 | NOT_OPEN | the connection is not open |
| 3 | IS_OPEN | `OPEN` of an open connection |
| 4 | BAD_ARG | an operand out of range |
| 5 | CLOSING | `WRITE` or `CLOSE` after the connection's `CLOSE` |
| 6 | FULL | the bytes do not fit in the sender's 16 |
| 7 | DUPLICATE | a duplicate ack, segment or FIN (see above) |
| 8 | STALE | an ack, segment or FIN outside the window (see above) |
| 9 | TRUNCATED | the input ends before the event's last operand |
| 10 | BAD_OPCODE | an opcode that is not 1–8 |

Each event checks its errors **in the order listed for it** and reports the first one that
applies. Statuses 9 and 10 **stop** the program: the event has no effect, no later word is
read, and the program goes on with "At the end" below. An event is TRUNCATED (9) before
any other check: if the input ends before its last operand, the status is 9 whatever its
operands are. An unknown opcode is 10 at once.

## Events

| Opcode | Event | Operands | Checks, in order | Results |
|---|---|---|---|---|
| 1 | OPEN | `c isn irs w r` | 1; 3; 4 if `isn` or `irs` > 255, `w` not 1–8 or `r` not 1–8 | — |
| 2 | WRITE | `c n b1 … bn` | 1; 2; 5; 4 if `n` is not 1–16 or a byte > 255; 6 | — |
| 3 | ACK | `c a` | 1; 2; 4 if `a` > 255; then 7 or 8 (above) | — |
| 4 | DATA | `c s b` | 1; 2; 4 if `s` or `b` > 255; then 7 or 8 (above) | the number of bytes delivered, then those bytes in order |
| 5 | FIN | `c s` | 1; 2; 4 if `s` > 255; then 7 or 8 (above) | — |
| 6 | CLOSE | `c` | 1; 2; 5 | — |
| 7 | TICK | `k` | 4 if `k` is not 1–100 | the number of timeouts |
| 8 | STAT | `c` | 1; 2 | six words: `una`, `nxt`, the bytes in the buffer, `rto`, the ticks left on the timer (0 if stopped), `rcv` |

Details:

- **WRITE** always takes its `n` bytes after `n`, whatever `n` is and even when a check fails
  (status 9 if the input ends first). Error 6: the bytes in the buffer (not yet acked) and
  the `n` new ones would be more than 16. Otherwise the bytes are added to the buffer and the
  sender sends what it can.
- **CLOSE** marks the connection as closing (no more `WRITE`); if every byte is already
  acked, the FIN goes out at once.
- **TICK** `k` runs `k` ticks, one after another. In one tick, for each open connection in
  order of connection number whose timer is running, the timer counts down by 1, and when it
  reaches 0 the timer expires (a timeout, handled as above). The result is the number of
  timeouts over the `k` ticks, aborts included.
- **STAT** shows the connection's state; "the bytes in the buffer" are those not yet acked,
  sent or not.

## At the end

After the last event, or after an event that stops the program, every connection still
open is closed (`conn_close`, nothing sent), in order of connection number. Then the program
outputs six totals over the whole run:

1. the segments sent for the first time (bytes and FINs);
2. the retransmissions (after a timeout or a third duplicate ack);
3. the acks the receivers sent;
4. the bytes delivered to the application;
5. the connections finished by the handshake;
6. the connections aborted by the retry limit.

## Examples

| Input | Output |
|---|---|
| 1 0 10 50 2 3 2 0 3 7 8 9 3 0 12 4 0 50 65 3 0 13 6 0 5 0 51 3 0 14 8 0 | 0 0 0 0 1 65 0 0 0 0 2 4 0 2 1 1 0 |
| 1 1 254 0 4 2 2 1 5 1 2 3 4 5 7 2 3 1 0 8 1 3 1 0 3 1 0 3 1 0 3 1 7 7 4 | 0 0 0 1 0 0 0 3 3 2 4 0 7 7 7 8 0 1 5 3 0 0 0 0 |
| 1 2 0 250 1 1 4 2 252 66 4 2 250 64 4 2 251 65 4 2 252 66 4 2 100 1 5 2 254 5 2 253 4 2 253 9 1 2 0 0 1 1 1 4 0 0 1 1 2 3 1 5 6 2 3 2 1 9 3 2 | 0 0 0 0 1 64 0 2 65 66 7 8 8 0 7 3 1 2 0 0 10 1 0 8 3 1 0 |
| 1 3 0 0 1 1 2 3 1 42 7 100 8 3 | 0 0 0 5 2 1 4 0 0 0 1 |

In the first example the trace is: open 0; send 2567 and 2824 (bytes 7 and 8 with sequence
numbers 10 and 11; the window of 2 holds back byte 9); output 0; send 3081 (the ack of 12
frees the window: byte 9 with sequence number 12); output 0; send 131123 (the receiver's
ack of 51); output 0 1 65; output 0 (the ack of 13 stops the timer); send 65549 (the FIN,
sequence number 13); output 0; send 131124 (the ack of the peer's FIN); output 0; close 0
(the ack of 14 acks our FIN: the handshake is done); output 0; output 2 (`STAT` of a closed
connection); then the totals 4 0 2 1 1 0.

In the second, `STAT` gives `0 3 3 2 4 0`: the ack of 0 (2 bytes, across 255) set `rto`
back to 2 but left the timer at the 4 ticks the retransmission started it with. The third
duplicate ack retransmits byte 3 (word 3), the ack of 7 is stale, and the timer expires at
the fourth tick of `TICK 4`. In the last example the timeouts come after 1, 2, 4 and 8 more
ticks, and the fifth, 16 ticks later, aborts the connection.

Your program is graded on these examples and on hidden cases that cover every event, every
status code and the limits above.
