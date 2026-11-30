# Task: checksum

Write a program with `#[entry] fn main()` that outputs Fletcher-16 checksums.

- Input: `n` = `input_len()` bytes (each `input(i)` is 0..255; `n` is at most 40).
- Output three numbers: the checksum of all bytes, of the first `n / 2` bytes, and of the
  remaining bytes.
- Fletcher-16 of bytes `d`: start with `a = 0`, `b = 0`; for each byte `x`:
  `a = (a + x) % 255`, then `b = (b + a) % 255`. The result is `b * 256 + a`.
- Store the bytes once in an array of `u8`. Write one checksum function and call it on the
  whole data and on each half **without copying** the bytes. Do not use the heap.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples:

| input | output |
|---|---|
| 1 2 3 4 | 5130 1027 2567 |
| 255 0 7 | 1799 0 1799 |
