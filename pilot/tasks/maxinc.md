# Task: maxinc

Write a program with `#[entry] fn main()` that repeatedly increments the largest element.

- Input: `len`, then `len` numbers, then `k` (`len` at most 16).
- Repeat `k` times: find the largest number (the first one if there are ties) and add 1 to
  it **in place** in the array.
- Then `output` the `len` numbers in order.
- Put the "find the largest" step in a helper function. Do not use the heap.

Examples:

| input | output |
|---|---|
| 3 4 9 9 2 | 4 11 9 |
| 1 0 5 | 5 |
