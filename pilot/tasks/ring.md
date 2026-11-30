# Task: ring

Write a program with `#[entry] fn main()` that processes commands from the input.

- Input: a sequence of numbers (`input_len()`, `input(i)`).
- Keep a first-in-first-out queue with room for **8** numbers. Do not use the heap.
- For each input number `v`, in order:
  - if `v` is 0: remove the oldest number from the queue and `output` it; if the queue is
    empty, `output(4294967294)` instead.
  - otherwise: add `v` to the queue; if the queue already holds 8 numbers, do not add it
    and `output(4294967295)` instead.
- Put the queue operations in helper functions (`push`, `pop`) that change the queue's state.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples:

| input | output |
|---|---|
| 5 6 0 0 0 | 5 6 4294967294 |
| 1 2 3 4 5 6 7 8 9 0 | 4294967295 1 |
