# Task: relay

Write a program with `#[entry] fn main()` that serves connections.

- Input: pairs `id count` (at most 8 pairs, `id` below 100, `count` at most 10).
- For each pair, in order:
  1. A function `connect` opens the connection `id` (`conn_open`) and gives it to its caller.
  2. Put the connection into a `Session` together with a counter of the values sent.
  3. A function `serve` gets the session and `count`. It sends the values 1, 2, ..., `count` on the
     connection (`conn_send`) and updates the counter.
  4. Hand the session to a function `finish` that **takes ownership** of it and returns the
     counter. The connection must be closed (`conn_close`) exactly once, by the time `finish`
     returns.
  5. `output` the number that `finish` returned.
- Model the connection as a `resource struct` whose destructor closes it, and the session as a
  `resource struct` that holds the connection. Do not use the heap.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
extern fn conn_open(id: u32) -> i32;   // gives a handle
extern fn conn_send(h: i32, v: u32);
extern fn conn_close(h: i32);
```

Examples:

| input | output |
|---|---|
| 5 2 7 0 | 2 0 |
| 1 3 | 3 |
