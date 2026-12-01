# Task: slru

Write a program with `#[entry] fn main()` that keeps open files in a segmented LRU cache.

- Input: `P` and `Q` (each 1 to 4), then at most 70 requests. The cache has two segments,
  **probation** (holds at most `P` files) and **protected** (at most `Q` files). Each segment is
  ordered from its least recently used (LRU) file to its most recently used (MRU) file. A
  cached file is open: it holds the handle that `file_open(id)` gave it. Both segments start
  empty.
- Handle the requests in order:
  - `r` below 100: **get** file `r`.
    - If `r` is in protected: move it to the MRU end of protected (a hit).
    - If `r` is in probation: take it out of probation; if protected is full, first **demote**
      the LRU file of protected (see below); then put `r` at the MRU end of protected (a hit).
    - Otherwise (a miss): if probation is full, **evict** its LRU file; then open file `r`
      (`file_open(r)`) and put it at the MRU end of probation.
    - Then `output` the file's value, read from its handle with `file_read` (it is `r * 3 + 1`).
  - `r` from 100 to 199: **invalidate** file `r - 100`: if it is cached (in either segment),
    take it out, close it, and `output` 1; otherwise `output` 0.
  - `r` = 200: **flush**: close every cached file, first probation from LRU to MRU, then
    protected from LRU to MRU, and `output` how many files were closed. Both segments are then
    empty.
  - `r` = 201: `output` the number of files in probation, then the number in protected.
  - `r` = 300 + `k` (`k` from 1 to 4): set `P` to `k`; while probation holds more than `P`
    files, evict its LRU file. `output` how many files were evicted.
  - `r` = 400 + `k` (`k` from 1 to 4): set `Q` to `k`; while protected holds more than `Q`
    files, demote its LRU file. `output` how many files were evicted by these demotions.
- To **demote** a file, take it out of protected and put it at the MRU end of probation; if
  probation now holds more than `P` files, evict its LRU file.
- To **evict** a file, take it out of probation and close it. Only evictions count as
  evictions; closes by invalidate, flush and the end of the input do not.
- Every file must be closed (`file_close`) exactly once, right when it leaves the cache. At the
  end of the input, close the remaining files in the same order as a flush, then `output` the
  number of hits, the number of misses, and the number of evictions. The grader checks the
  order of the closes and outputs.
- The cache has a fixed size: do not use the heap.

Start the program with these lines, exactly like this (`#![cap(no_heap)]` makes every function
and extern in the file `no_heap`):

```
#![cap(no_heap)]
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
extern fn file_open(id: u32) -> i32;  // gives a handle
extern fn file_read(h: i32) -> u32;   // the file's value: id * 3 + 1
extern fn file_close(h: i32);
```

Examples (in the first, the second get of file 5 promotes it to protected; the last get of
file 7 promotes 7 and demotes 5):

| input | output |
|---|---|
| 1 1 5 5 7 5 7 | 16 16 22 16 22 3 2 0 |
| 2 1 1 2 3 201 102 200 4 | 4 7 10 2 0 1 1 13 0 4 1 |
