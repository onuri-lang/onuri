# Task: bitpack

Write a program with `#[entry] fn main()` that decodes records packed bit by bit, reports the
range of each field, and packs the records again in a different format.

- Input: `f` (1 to 8), then `f` field descriptors, then `r` (0 to 12, the number of records),
  then the stream: at most 160 bytes (each 0–255).
- A descriptor `d` gives a field's kind and width `w` (1 to 32 bits):
  - `d` from 1 to 32: an unsigned field, `w = d`;
  - `d` from 65 to 96: a signed field, `w = d - 64`, in two's complement (the top bit of the
    `w` bits has the weight `-2^(w-1)`);
  - `d` from 129 to 160: a reserved field, `w = d - 128`; its bits must all be 0.
- Let `W` be the sum of all `w` (reserved fields included). `r * W` is at most 1280.
- **Reading.** The stream is a sequence of bits: byte 0 first, and in each byte the highest bit
  (128) first. It holds `r` records one after another without gaps; a record holds its fields in
  descriptor order, and a field's `w` bits come highest bit first. Bits after the last record are
  ignored.
  - If the stream has fewer than `r * W` bits, `output` 4294967295, then the number of whole
    records it holds (its bit count divided by `W`, rounded down), and stop.
  - Otherwise, if a reserved field is not 0, `output` 4294967294, then the number of its record
    and the number of its field (both counted from 0) for the first such field in stream order,
    and stop.
- **Ranges.** If `r > 0`: for each field that is not reserved, in descriptor order, `output` the
  smallest and the largest value of that field over all records. Signed fields are compared as
  signed numbers and output as 32-bit two's complement (-2 is output as 4294967294).
- **Repacking.** Encode the records again, record by record, leaving out reserved fields:
  - Delta: in each field, take the field's `w` bits as an unsigned number `u` and the same
    field's `u` in the previous record (0 for the first record); `d = (u - previous) mod 2^w`.
  - Zigzag (signed fields only): if bit `w - 1` of `d` is 1, `z = ((d * 2) XOR (2^w - 1)) mod 2^w`,
    otherwise `z = (d * 2) mod 2^w`. (For -2 that gives 3, for 1 it gives 2.) Unsigned fields
    use `z = d`.
  - Write each record's fields in **reverse** descriptor order, each as `w` bits, **lowest bit
    first**, into bytes that are filled from their lowest bit (1) to their highest (128). The last
    byte is filled with 0 bits.
  - `output` each byte, then the number of bytes.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples. In the first, the fields are a 4-bit unsigned and a 3-bit signed field, and the two
records are (5, -2) and (3, 1): the stream is `0101 110 0011 001` and two bits of padding. The
repacked values are 5 and 3 (zigzag of -2), then 14 (3 - 5 mod 16) and 6 (zigzag of 1 - -2 = 3).
In the second, two 32-bit records need 64 bits, but there are only 40.

| input | output |
|---|---|
| 2 4 67 2 92 100 | 3 5 4294967294 1 43 59 2 |
| 1 32 2 1 2 3 4 5 | 4294967295 1 |
