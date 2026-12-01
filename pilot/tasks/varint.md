# Task: varint

Write a program with `#[entry] fn main()` that decodes variable-length numbers.

- Input: a message of `input_len()` bytes (each 0–255, at most 40). It is a sequence of
  numbers in LEB128 form: a number is split into groups of 7 bits, lowest group first, and each
  group is one byte. The low 7 bits of the byte hold the group; the high bit (128) is set on every
  byte of the number except its last. Every number fits in `u32` (at most 5 bytes), and the
  message is always well formed.
- `output` each decoded number in order, then the number of numbers.
- Write a function `decode` that decodes the number that starts at a given position and moves
  the position past it.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples:

| input | output |
|---|---|
| 5 172 2 0 | 5 300 0 3 |
| 255 255 255 255 15 | 4294967295 1 |
