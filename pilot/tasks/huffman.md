# Task: huffman

Write a program with `#[entry] fn main()` that decodes a stream of Huffman codes, then builds a
new Huffman code from what it decoded and encodes the symbols again.

- Input: `n` (1 to 16), then `n` code lengths (one per symbol `0` to `n - 1`, each 0 to 7; 0
  means the symbol has no code), then `count` (0 to 40), then the stream: at most 40 bytes
  (each 0–255).
- **Checks.** Let `K` be the sum of `2^(7 - len)` over the lengths that are not 0.
  - If `K > 128` (the lengths are over-subscribed), `output` 1 and stop.
  - Otherwise, if no symbol has a code and `count > 0`, `output` 4 and stop.
  - A code where `K < 128` (incomplete) is allowed.
- **Canonical code** (as in DEFLATE). Codes are given in order of length, then symbol number:
  - `bl[l]` is the number of symbols with length `l`, and `bl[0] = 0`.
  - `code = 0`; then for `l = 1, 2, …`: `code = (code + bl[l - 1]) * 2`, and `next[l] = code`.
  - Going through the symbols `0, 1, …, n - 1`, a symbol with length `l > 0` gets the code
    `next[l]` (written in `l` bits), and `next[l]` grows by 1.
- **Decoding.** The stream is a sequence of bits: byte 0 first, and in each byte the highest bit
  (128) first. Decode `count` symbols, one after another. For each symbol, read bits one at a time
  and add each to the code read so far:
  - when the bits read so far are the code of a symbol, `output` that symbol (its number); the
    next symbol starts at the next bit;
  - when the bits read so far are not the start of any code, `output` 2 and stop;
  - when a bit is needed and the stream has no more bits, `output` 3 and stop.
- After `count` symbols, `output` 0, then the number of bits of the stream not read (bits after
  the last symbol, including all of any extra bytes).
- **New code.** Count how often each symbol was decoded (its frequency) and build Huffman code
  lengths:
  - Every symbol with frequency above 0 is a leaf node with weight = its frequency and id = its
    symbol number.
  - While more than one node is left: take the node with the smallest `(weight, id)` (smallest
    weight; on equal weights, smallest id), then again the smallest of the rest, and replace both
    by a new node with weight = the sum of both weights. New nodes get the ids 16, 17, 18, … in
    the order they are made.
  - A symbol's new length is the number of merges above its leaf (its depth). If exactly one
    symbol was decoded, its length is 1. Symbols not decoded get length 0.
  - `output` the `n` new lengths, then the total number of bits needed: the sum of frequency ×
    new length.
- **Encoding.** Build the canonical code (same rule as above) for the new lengths (they may be
  longer than 7), and write the decoded symbols in order with it, packing the bits into bytes in
  the same order as the input (highest bit first). The last byte is filled with 0 bits. `output`
  each byte, then the number of bytes.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples. In the first, the codes are `0` (symbol 0), `10` (symbol 1), `11` (symbol 2) and the
stream is `0 10 11 0 0` and one bit of padding. In the second, the codes are `00`, `01`, `10`;
after `00` and `10` the bits `11` start no code.

| input | output |
|---|---|
| 3 1 2 2 5 88 | 0 1 2 0 0 0 1 1 2 2 7 88 1 |
| 4 2 2 2 0 4 44 | 0 2 2 |
