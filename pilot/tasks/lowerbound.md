# Task: lowerbound

Write a program with `#[entry] fn main()` that answers queries on a sorted list.

- Input: `n`, then `n` numbers in ascending order (repeats allowed), then the queries: all the
  remaining numbers. `n` is at most 30, there are at most 10 queries, and all numbers are below
  1000.
- For each query `q`, in order, `output` two numbers: the position of the first number that is
  at least `q` (`n` if there is none; positions start at 0), and how many numbers equal `q`.
- Write a function `lower_bound` that finds the first position with binary search (write it
  yourself; do not use a library function for this), and use it for both answers.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples:

| input | output |
|---|---|
| 5 1 3 3 3 8 3 0 9 | 1 3 0 0 5 0 |
| 0 7 | 0 0 |
