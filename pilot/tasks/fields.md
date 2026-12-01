# Task: fields

Write a program with `#[entry] fn main()` that reports one field of a record.

- Input: a record of `n = input_len() - 1` numbers (`n` at most 40, each from 0 to 255), then `k`.
- The record is split into fields at every 0; the zeros belong to no field. A record with `m`
  zeros has `m + 1` fields, numbered from 0. Fields may be empty.
- Output two numbers: the length of field `k` and the sum of its numbers. If there is no field
  `k`, output `0 0`.
- Store the record once in an array. Write a function `field` that finds field `k`, and compute
  the length and the sum from what `field` gives back, **without copying** the field's numbers.
  Do not use the heap.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples:

| input | output |
|---|---|
| 1 2 0 5 6 7 1 | 3 18 |
| 4 0 0 9 2 | 1 9 |
