# Task: conntrack

Write a program with `#[entry] fn main()` that tracks the state of up to 8 network connections
and opens, uses and closes them as events arrive.

- Input: events, each three numbers `kind id arg` (at most 60 events; every number below 10,
  except `arg`, which is below 1000). The input length is a multiple of 3.
- A connection is named by its `id` (0 to 7). Each connection is in one of the states CLOSED,
  SYN_RCVD, ESTABLISHED or CLOSE_WAIT; all start CLOSED. A connection that is not CLOSED is
  **open**: it holds a handle from `conn_open(id)`, and it must be closed (`conn_close`) exactly
  once, when it becomes CLOSED again. For each open connection keep its **total** (the sum of
  its data values), its **idle** count, its **bad** count, and when it was opened.
- Handle the events in order. Every event outputs exactly one number, its **status**, after
  everything the event does on the connections.
  - `kind` 7 (TICK; `id` and `arg` are ignored): for each open connection in increasing id
    order, add 1 to its idle count; a connection in SYN_RCVD whose idle count reaches 2, or a
    connection in another state whose idle count reaches 3, **times out**: close it (a
    CLOSE_WAIT connection first sends its total, see below). The status is the number of
    connections this TICK closed.
  - `kind` other than 1 to 7, or (for kinds 1 to 6) `id` 8 or more: status 4, nothing else
    happens.
  - Otherwise, if connection `id` is open, its idle count becomes 0 (for every event that names
    it, also an invalid one). Then:

| kind | event | valid in state | what happens |
|---|---|---|---|
| 1 | SYN | CLOSED | open the connection (see the limit below): `conn_open(id)`, state SYN_RCVD, total, idle and bad counts 0 |
| 2 | ACK | SYN_RCVD | state ESTABLISHED |
| 3 | DATA | ESTABLISHED | `conn_send(h, arg)`; add `arg` to the total |
| 4 | FIN | ESTABLISHED | state CLOSE_WAIT |
| 5 | CLOSE | CLOSE_WAIT | `conn_send(h, total)`, then `conn_close(h)`; state CLOSED |
| 6 | RST | SYN_RCVD, ESTABLISHED or CLOSE_WAIT | `conn_close(h)` (nothing is sent); state CLOSED |

  - A valid event has status 0. An event in a state not listed for it is **invalid**: nothing
    happens and the status is 1, except that an invalid event on an **open** connection adds 1
    to its bad count, and when the bad count reaches 3 the connection is closed at once (nothing
    is sent; a **violation**) and the status is 3. Invalid events on a CLOSED connection count
    nowhere.
  - **Limit:** at most 4 connections are open at a time. A SYN when 4 are open first **evicts**
    the SYN_RCVD connection that was opened earliest (close it; nothing is sent) and then opens
    the new one (status 0). If no open connection is in SYN_RCVD, the SYN is **refused**:
    status 2, nothing else happens.
- When a CLOSE_WAIT connection times out, or is still open at the end, it sends its total
  (`conn_send`) right before it is closed. Connections closed in other ways (RST, eviction,
  violation) send nothing.
- At the end of the input, close every connection that is still open, in increasing id order.
  Then `output` four numbers: how many connections were opened, how many timed out, how many
  were evicted, and how many were closed for a violation.
- The grader checks the order of every open, send, close and output.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
extern fn conn_open(id: u32) -> i32;   // gives a handle
extern fn conn_send(h: i32, v: u32);
extern fn conn_close(h: i32);
```

Examples (the first is SYN, ACK, DATA 5, DATA 7, FIN, CLOSE on connection 1, which sends 5, 7
and then 12; in the second, connection 2 times out after two TICKs):

| input | output |
|---|---|
| 1 1 0 2 1 0 3 1 5 3 1 7 4 1 0 5 1 0 | 0 0 0 0 0 0 1 0 0 0 |
| 1 2 0 3 2 9 7 0 0 7 0 0 6 2 0 9 0 0 | 0 1 0 1 1 4 1 1 0 0 |
