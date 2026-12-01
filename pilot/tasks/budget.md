# Task: budget

Write a program with `#[entry] fn main()` where three clients share one budget.

- Input: `B`, then pairs `client cost` (`client` is 0, 1 or 2; at most 20 pairs; all numbers
  below 1000).
- All clients draw from one shared budget that starts at `B`. For each request in order: if
  `cost` is at most the remaining budget, grant it (subtract `cost` from the budget, add 1 to that
  client's granted count) and `output` 1; otherwise `output` 0.
- At the end, `output` the granted counts of clients 0, 1 and 2, then the remaining budget.
- Each client is its own value that keeps its own granted count. A function `request` handles one
  request of one client. The heap may be used.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples:

| input | output |
|---|---|
| 10 0 4 1 5 2 3 0 1 | 1 1 0 1 2 1 0 0 |
| 0 1 0 | 1 0 1 0 0 |
