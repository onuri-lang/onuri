# Task: bitrev

Write a program with `#[entry] fn main()` that inspects the bits of numbers.

- Input: up to 20 numbers (any `u32`).
- For each number `x`, in order, `output` three numbers:
  - how many bits of `x` are 1;
  - `x` with its 32 bits in reverse order (bit 0 becomes bit 31, bit 31 becomes bit 0);
  - the position of the lowest 1 bit of `x` (bit 0 is the lowest), or 32 if `x` is 0.
- Compute each of them with your own loop over the bits (write it yourself; do not use a library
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
| 1 6 | 1 2147483648 0 2 1610612736 1 |
| 0 | 0 0 32 |
