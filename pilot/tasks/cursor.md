# Task: cursor

Write a program with `#[entry] fn main()` that reads tokens from a message.

- Input: a message of `input_len()` numbers (at most 40). It is a sequence of tokens; each token
  is its length `n` followed by `n` numbers (each below 1000). The message is always well formed.
- `output` the sum of each token's numbers, in order, then the number of tokens.
- Store the message once in an array. Write a `Reader` that keeps the message and the current
  position, a function `next` that gives the next token (its numbers, **without copying** them)
  and moves past it, and a function `done` that tells whether the message is used up. `main`
  reads all tokens with these. Do not use the heap.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples:

| input | output |
|---|---|
| 2 3 4 1 5 0 3 1 1 1 | 7 5 0 3 4 |
| 1 9 | 9 1 |
