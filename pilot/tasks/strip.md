# Task: strip

Write a program with `#[entry] fn main()` that removes comments from source code.

- Input: the bytes of a piece of source code as ASCII codes (at most 40 bytes).
- Read the bytes from left to right:
  - `//` starts a line comment. It runs up to the next newline (byte 10), which is kept, or to
    the end of the input.
  - `/*` starts a block comment. It ends after the first `*/` that follows the `/*` (so
    `/*/` does not end it), or at the end of the input if there is none.
  - Inside a comment, `//` and `/*` have no meaning. There are no strings.
- `output` the bytes that are not in a comment, in order, then their number.
- Write it as a state machine: one pass over the bytes, with the current state (code, line
  comment, block comment, ...) in a variable.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples (`a/*x*/b//c` newline `d`, and `1/2/*`):

| input | output |
|---|---|
| 97 47 42 120 42 47 98 47 47 99 10 100 | 97 98 10 100 4 |
| 49 47 50 47 42 | 49 47 50 3 |
