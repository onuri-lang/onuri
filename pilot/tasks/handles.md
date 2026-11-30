# Task: handles

Write a program with `#[entry] fn main()` that reads values from files.

- Input: a list of file ids.
- For each id: open the file (`file_open(id)` gives a handle), read its value (`file_read`),
  and add it to a running sum.
- If the value is even, hand the open file to a function `archive` that takes ownership of
  it; otherwise close it right away. Every file must be closed **exactly once**
  (`file_close`), whichever way it went.
- Model the open file as a `resource struct` whose destructor closes it.
- At the end, `output` the sum.

Examples (a file's value is `id * 3 + 1`):

| input | output |
|---|---|
| 1 2 3 | 21 |
| 4 | 13 |
