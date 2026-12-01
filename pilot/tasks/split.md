# Task: split

Write a program with `#[entry] fn main()` that folds an array onto itself.

- Input: `n = input_len()` numbers (`n` even, at most 32, each below 1000).
- Add the second half of the array into its first half, element by element
  (`a[i] = a[i] + a[n/2 + i]`), **in place**. Then `output` all `n` numbers.
- Store the numbers once in one array. Write a function `add_into` that adds one sequence of
  numbers into another sequence of the same length, and use it for the step above. Do not use
  the heap.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples:

| input | output |
|---|---|
| 1 2 3 10 20 30 | 11 22 33 10 20 30 |
| 5 6 | 11 6 |
