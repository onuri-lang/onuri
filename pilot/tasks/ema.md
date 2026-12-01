# Task: ema

Write a program with `#[entry] fn main()` that smooths a series of samples.

- Input: 1 to 20 samples, each below 1000.
- Keep a smoothed value `s` as an `f64`. It starts at the first sample. For each later sample
  `x`, `s = s + (x - s) * 0.25`.
- After each sample (the first one too), `output` `s` rounded down to a whole number. At the
  end, `output` the largest smoothed value seen, rounded down.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples:

| input | output |
|---|---|
| 8 0 0 16 | 8 6 4 7 8 |
| 3 | 3 3 |
