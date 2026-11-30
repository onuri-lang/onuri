# Task: handles

Write a program with `#[entry] fn main()` that reads values from files.

- Input: a list of file ids (at most 12).
- For each id, in order: open the file (`file_open(id)` gives a handle), read its value
  (`file_read`), and add it to a running sum.
- Then hand the open file to a function `archive` that **takes ownership** of it. The file
  must be closed (`file_close`) by the time `archive` returns, and exactly once.
- After `archive` returns, `output` the running sum.
- Model the open file as a `resource struct` whose destructor closes it.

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
| 1 2 3 | 4 11 21 |
| 4 | 13 |
