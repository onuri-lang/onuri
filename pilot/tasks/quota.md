# Task: quota

Write a program with `#[entry] fn main()` that reads files until a limit is reached.

- Input: file ids (at most 12, each below 100), then the limit `L` (below 1000) as the last
  number. The input always has `L`.
- Go through the ids in order, with a running total that starts at 0. For each id: open the
  file (`file_open(id)` gives a handle) and read its value (`file_read`).
  - If the total plus the value is at most `L`, add the value to the total, close the file,
    then `output` the new total.
  - Otherwise close the file and stop: the remaining ids are not opened.
- At the end, `output` how many files were added to the total.
- Every opened file must be closed (`file_close`) exactly once, before the next `output`. The
  grader checks the order of closes and outputs. Model the open file as a `resource struct`
  whose destructor closes it.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
extern fn file_open(id: u32) -> i32;  // gives a handle
extern fn file_read(h: i32) -> u32;   // the file's value: id * 3 + 1
extern fn file_close(h: i32);
```

Examples (a file's value is `id * 3 + 1`):

| input | output |
|---|---|
| 1 2 10 | 4 1 |
| 5 0 20 | 16 17 2 |
