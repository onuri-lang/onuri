# Task: merge

Write a program with `#[entry] fn main()` that merges two sorted lists.

- Input: `na`, then `na` numbers in ascending order, then `nb`, then `nb` numbers in
  ascending order (`na`, `nb` at most 30).
- Output all `na + nb` numbers in ascending order.
- Write a function `merge` that reads the two lists and writes the result into a separate
  output array. Do not use the heap.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples:

| input | output |
|---|---|
| 2 1 4 3 2 3 9 | 1 2 3 4 9 |
| 0 1 5 | 5 |
