# Task: arena

Write a program with `#[entry] fn main()` that runs a memory allocator over a fixed arena of 64
cells and 16 block slots, with handles that detect use after free. Do not use the heap.

**Input:** a list of operations, each an opcode followed by its arguments. At most 40
operations and at most 160 numbers.

## The arena

- The arena has 64 cells (addresses 0–63), each holding a `u32`. A block is a run of
  consecutive cells. Live blocks never overlap; a cell that belongs to no live block is free.
- There are 16 slots (0–15). A live block occupies one slot, which records its start address,
  its size, and the slot's generation. Every generation starts at 0, and a slot's generation goes
  up by 1 each time a block in it is freed.
- A block's handle is `slot + 16 * generation`. A handle `h` is valid when slot `h % 16` holds a
  live block and that slot's generation is `h / 16`. Any other number is an invalid handle.
- "First fit for `n` cells" is the lowest address `a` such that cells `a` to `a + n - 1` are all
  free (and `a + n <= 64`).

## Operations

Every operation outputs `0` and its results when it succeeds, or only an error code when it
fails; a failed operation changes nothing. Error codes: `1` no free slot, `2` no space,
`3` invalid handle, `4` offset out of range, `5` bad size. Checks happen in the order listed.

| opcode | operation | checks | success output |
|---|---|---|---|
| `1 n` | ALLOC `n` cells | size `n` from 1 to 64 (`5`); a free slot (`1`); first fit (`2`) | `0`, handle |
| `2 h` | FREE | handle (`3`) | `0` |
| `3 h off v` | WRITE `v` to cell `off` of the block | handle (`3`); `off` below the size (`4`) | `0` |
| `4 h off` | READ cell `off` of the block | handle (`3`); `off` below the size (`4`) | `0`, value |
| `5` | COMPACT | — | `0`, largest free run |
| `6` | STATS | — | `0`, used cells, free runs, largest free run |
| `7 h n` | RESIZE the block to `n` cells | handle (`3`); size `n` from 1 to 64 (`5`); space (`2`) | `0`, new start address |
| `8 h` | SUM of the block's cells | handle (`3`) | `0`, sum (wrapping modulo 2^32) |

- ALLOC uses the lowest-numbered free slot and the first fit for `n` cells, and sets the
  block's cells to 0.
- FREE ends the block (its cells become free) and adds 1 to its slot's generation.
- COMPACT moves the live blocks, in order of their start addresses, to the lowest addresses:
  the first starts at 0, each next one right after the previous one. Their contents move with
  them, and their handles stay the same.
- STATS: used cells are the cells in live blocks; a free run is a maximal run of consecutive
  free cells; the largest free run is the length of the longest one (0 if there is none).
- RESIZE keeps the handle. If `n` is at most the current size, the block shrinks in place
  (the cells it no longer covers become free). Otherwise, if the cells from the block's end up
  to `start + n - 1` exist and are free, it grows in place and the new cells are set to 0.
  Otherwise it moves to the first fit for `n` cells, where the block's own cells count as
  taken: the old contents are copied to the start of the new place, the remaining cells are set
  to 0, and the old cells become free. If there is no such fit, the error is `2`.
- An unknown opcode, or an operation whose arguments are cut off by the end of the input:
  output `9` and stop (nothing else is output).

At the end (when the input ran out without a `9`), output the number of live blocks, then the
number of used cells.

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
| 1 3 1 2 3 0 1 7 2 0 6 1 1 4 16 0 4 0 1 | 0 0 0 1 0 0 0 2 2 59 0 16 0 0 3 2 3 |
| 1 4 3 0 3 9 7 0 6 8 0 4 0 5 | 0 0 0 0 0 0 9 0 0 1 6 |
