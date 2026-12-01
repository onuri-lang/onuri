# Task: rotate

Write a program with `#[entry] fn main()` that rotates an array in place.

- Input: `k`, then the array: 1 to 40 numbers, each below 1000. `k` is less than the length of
  the array.
- Rotate the array left by `k` (the number at position `k` moves to position 0, the first `k`
  numbers move to the end), then `output` it.
- Store the array once. Write a function `reverse` that reverses a part of an array in place
  (write it yourself; do not use a library function for this), and rotate by reversing the first
  `k` numbers, then the rest, then the whole array. Do not use a second array, and do not use
  the heap.

Start the program with these lines, exactly like this (`#![cap(no_heap)]` makes every function
and extern in the file `no_heap`):

```
#![cap(no_heap)]
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples:

| input | output |
|---|---|
| 2 1 2 3 4 5 | 3 4 5 1 2 |
| 0 7 | 7 |
