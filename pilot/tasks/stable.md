# Task: stable

Write a program with `#[entry] fn main()` that sorts records by key.

- Input: `n`, then `n` pairs `key value` (`n` at most 20; all numbers below 1000).
- `output` the values ordered by key, smallest key first. Pairs with equal keys keep their input
  order. Then `output` the number of different keys.
- Write a function `sort` that sorts the pairs in place (write it yourself; do not use a library
  function for this).

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples:

| input | output |
|---|---|
| 3 5 1 2 2 5 3 | 2 1 3 2 |
| 0 | 0 |
