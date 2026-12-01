# Task: automaton

Write a program with `#[entry] fn main()` that runs a one-dimensional cellular automaton.

- Input: `rule` (0–255), `steps` (at most 20), then the cells: 1 to 32 numbers, each 0 or 1.
- In each step, all cells change at once. A cell's new value depends on its left neighbor, itself
  and its right neighbor (cells outside the row count as 0): with
  `k = 4 * left + 2 * self + right`, the new value is bit `k` of `rule`, that is
  `(rule >> k) & 1`.
- After all the steps, `output` the cells in order, then how many cells are 1.
- Write a function `step` that computes one step.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples:

| input | output |
|---|---|
| 90 1 0 0 1 0 0 | 0 1 0 1 0 2 |
| 30 2 0 0 0 1 0 0 0 | 0 1 1 0 0 1 0 3 |
