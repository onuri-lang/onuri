# Task: fractions

Write a program with `#[entry] fn main()` that adds fractions exactly.

- Input: pairs `num den` (at most 10 pairs; `num` below 100, `den` from 1 to 12). Each pair is
  the fraction `num / den`.
- `output` the sum of all the fractions in lowest terms: its numerator, then its denominator.
  Zero (also the sum of no fractions) is `0 1`.
- Write a function `gcd` for the greatest common divisor (write it yourself; do not use a
  library function for this). Keep the running sum in lowest terms, or use `u64`: the product of
  all denominators can overflow `u32`.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples:

| input | output |
|---|---|
| 1 2 1 3 | 5 6 |
| 3 4 1 4 2 8 | 5 4 |
