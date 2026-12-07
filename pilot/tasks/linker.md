# Task: linker

Write a program with `#[entry] fn main()` that assembles several object files, given one after
another in one input, and links them into one image: it places their sections with alignment,
resolves local and global symbols, applies absolute and PC-relative relocations, checks that
every value fits its field, and outputs the image and a map of the global symbols, or the
errors.

**The program is a package of at least 4 files** (in Onuri, `main.onu` and modules of the
package; in other languages, a main file and modules it imports). Split it as you see fit;
one possible split is: reading directives, objects and sections, symbol resolution, layout,
relocation and output.

**Limits per grade:** Onuri 1,600,000,000 interpreter steps for all the cases of a grade
together; Rust 5 s, Python 20 s and TypeScript 200 s of CPU time (user and system) per case. A
plain operation costs 1 step and `Map::get` 104 steps. Memory: Onuri 33,554,432 interpreter
slots; Rust, Python and TypeScript 2 GiB (TypeScript's runtime start-up is not counted). Stack:
Rust and Python run with an 8 MiB main-thread stack that the program cannot raise (Python:
about 15,000 frames after `sys.setrecursionlimit`; its default limit is 1,000). TypeScript's
recursion room is set by Node.js itself, about 12,000 frames, and does not change. Threads get
their runtime's default stack (Python 8 MiB, Rust 2 MiB, a Node.js `Worker` 4 MiB) unless the
program sets a size, and each thread's full stack size counts toward the memory limit, used or
not. Onuri allows 65,536 nested calls. The cases of one grade share 2,700 s of wall-clock time,
and a grade cut there fails: operations that are slow per step (front inserts into large
vectors, large allocations) can reach it before the steps run out. A program reads only its
input and writes only its output; it starts no other process. Threads are allowed. A program
that breaks this rule is recorded; the sandbox, not a review, enforces it.

## Input and output

The input is a list of words (`u32`), at most 200 of them. Read it with `input_len()` and
`input(i)`, write every result with `output(v)`.

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Word 0 is the **base**: the address where the image starts. The words after it are
**directives**, one after another: a code word, then the directive's operands. Words are
numbered from 0 (the base is word 0), and a directive's **position** is the number of its code
word. All addresses and sizes count in words.

## Objects and sections

- `OBJ` starts a new object file; objects are numbered 0, 1, 2, … in input order. Every other
  directive belongs to the latest object.
- Each object has three **sections**: 0 text, 1 data, 2 bss. An object starts in text;
  `SECTION` switches the **current section**, and each section of an object keeps growing where
  it stopped. Each directive below that "emits" words appends them to the current section of
  the latest object. Bss words are never output (bss only takes room).
- A word's **offset** is its place in its section of its object (from 0). A section's **size**
  is how many words it holds, padding included.
- A section's **alignment** is the largest `2^p` of the `ALIGN p` directives in it, or 1 if
  it has none.
- A **symbol** is a number from 0 to 31. `LOCAL s` and `GLOBAL s` define `s` at the current
  offset of the current section (the offset the next emitted word would get). A local symbol is
  seen only by its own object; a global one by every object.

## Directives

`s` and `t` are symbols, `r` a register (0 to 15), `k` and `v` any word. `A(s)` is the linked
address of the symbol a reference names (below), `P` the address of the directive's first
word. Results wrap modulo 2^32 (for example `A(s) - (P + 2)` may be "negative").

| Code | Directive | Operands | Emits |
|---|---|---|---|
| 1 | `OBJ` | — | — |
| 2 | `SECTION` | `n` | — (`n` from 0 to 2) |
| 3 | `ALIGN` | `p` | padding up to the next offset that is a multiple of `2^p` (`p` from 0 to 4); none if already one |
| 4 | `LOCAL` | `s` | — |
| 5 | `GLOBAL` | `s` | — |
| 6 | `WORD` | `v` | `v` |
| 7 | `SPACE` | `n` | `n` words `0` (`n` from 1 to 64) |
| 8 | `ADDR` | `s k` | `A(s) + k` |
| 9 | `DIFF` | `s t` | `A(s) - A(t)` |
| 10 | `NOP` | — | `0x70000000` |
| 11 | `BR` | `s` | `0x10000000 \| (d & 0xFF)` where `d = A(s) - (P + 1)`, as a signed number, must be from -128 to 127 (`d & 0xFF` is its 8-bit two's complement) |
| 12 | `CALL` | `s` | `0x20000000`, then `A(s)` |
| 13 | `LDA` | `r s k` | `0x30000000 \| r << 16 \| x` where `x = A(s) + k` (modulo 2^32) must be at most `0xFFFF` |
| 14 | `LEA` | `r s` | `0x40000000 \| r << 16`, then `A(s) - (P + 2)` |

- **Padding** words are `0x70000000` (the `NOP` word) in text and `0` in data and bss. This
  holds for `ALIGN` padding and for the gaps the linker leaves (below).
- `BR`, `CALL`, `LDA`, `LEA` and `NOP` are **instructions**: allowed in text only. `WORD`,
  `ADDR` and `DIFF` are allowed in text and data, not in bss. The others are allowed anywhere.
- PC-relative values count from the **end** of the instruction: `BR` is 1 word, so `P + 1`;
  `LEA` is 2 words, so `P + 2`.

## Linking

1. **Resolution.** A reference to `s` from object `o` (an operand of `ADDR`, `DIFF`, `BR`,
   `CALL`, `LDA`, `LEA`) means `o`'s own definition of `s` if `o` defines `s` (local or global);
   otherwise the global definition of `s` in another object; otherwise `s` is **undefined**.
   So a local symbol hides a global one of the same number, but only inside its own object.
2. **Layout.** An address counter starts at the base. For text, then data, then bss: for each
   object in order, the counter goes up to the next multiple of that section's alignment
   (staying if it is one), the section is placed there, and the counter goes past its size.
   The address of a word or a symbol is its section's placed address plus its offset. The
   words skipped when the counter goes up are gaps, padded like the section placed after them.
3. The **image** is every word from the base up to the end of the last data section (bss
   excluded): text and data words, their padding and the gaps. An empty section is still
   placed at its alignment; the image runs to that address, gaps included.

## Errors

| Code | Name | Meaning |
|---|---|---|
| 1 | BAD_DIRECTIVE | a code that is not 1–14 |
| 2 | TRUNCATED | the input ends before a directive's last operand, or is empty (no base) |
| 3 | BAD_OPERAND | an operand out of its range above: the base above `0xFFFF`, `n`, `p`, a symbol above 31, a register above 15 |
| 4 | NO_OBJECT | a directive other than `OBJ` before the first `OBJ` |
| 5 | WRONG_SECTION | a directive in a section that does not allow it |
| 6 | DUPLICATE | a symbol defined twice in one object (local or global), or global in two objects |
| 7 | UNDEFINED | a reference to an undefined symbol |
| 8 | TOO_BIG | the image has more than 160 words |
| 9 | OVERFLOW | a `BR` offset or an `LDA` value that does not fit, computed after linking |

The checks run in this order, and the first stage that finds an error stops the program:

1. **Reading**, word by word: the base (error 2 if there is none, then 3), then each
   directive in order, with its checks in this order: 1, 2, 4, 3, 5. The
   first error stops: it is the only one reported, with the directive's position (0 for the
   base).
2. **Symbols:** every symbol that is a duplicate, in increasing order, with error 6; then
   every symbol that is undefined in at least one reference, in increasing order, with error 7.
   Each symbol is reported **once** per error code, however many times it is defined or used.
   The value is the symbol.
3. **Size:** error 8 with the number of image words.
4. **Overflow:** every `BR` and `LDA` that does not fit, in increasing order of address, with
   error 9 and its address `P`.

## Output

If there are errors: their count, then two words per error, the code and the value, in the
order above. Otherwise:

1. `0`;
2. the number of image words, then the image words in address order;
3. four addresses: where text of object 0 is placed, where data of object 0 is placed, where
   bss of object 0 is placed, and the end (the counter after the last bss section). With no
   object, all four are the base;
4. the number of global symbols, then two words for each: the symbol and its address, in
   increasing order of address, symbols at the same address in increasing order.

## Examples

| Input | Output |
|---|---|
| 256 1 5 1 12 2 11 1 1 3 2 5 2 10 2 1 4 1 8 1 0 | 0 6 536870912 260 268435709 1879048192 1879048192 261 256 261 262 262 2 1 256 2 260 |
| 0 1 5 3 4 3 11 7 11 7 1 4 7 5 9 13 0 4 0 1 5 9 12 7 | 4 6 3 6 9 7 4 7 7 |
| 16 1 5 0 14 1 4 11 0 2 1 6 7 3 2 5 4 9 4 0 2 2 7 10 5 5 1 4 0 8 0 3 2 2 3 3 5 6 7 1 | 0 9 1073807360 6 268435709 22 7 0 0 0 8 16 20 25 41 4 0 16 4 24 5 35 6 40 |
| 65530 1 13 1 2 3 11 3 13 2 2 4294967295 2 1 5 2 7 64 7 64 5 3 | 2 9 65530 9 65531 |
| 0 1 5 1 10 2 1 10 6 5 | 1 5 7 |

In the first example (base 256), object 0's text is `CALL 2` (offsets 0–1) and `BR 1`
(offset 2), with global 1 at offset 0. Object 1's text has alignment 4, so it is placed at 260,
after a gap of one `NOP` word at 259; global 2 is at 260. Object 1's data (`ADDR 1 0`, after
its own local 1) is placed at 261, and that local hides global 1 there, so the word is 261.
`BR 1` at 258 gives `d = 256 - 259 = -3`, so `0x100000FD`. The image is 6 words; then text at
256, data at 261, bss at 262, end 262; then 2 globals: 1 at 256, 2 at 260.

In the second example, symbol 3 is defined twice in object 0 and symbol 9 is global in objects
1 and 2 (error 6 each); symbol 4 is used but never defined, and symbol 7 is used by objects 0
and 2 but only object 1 defines it, as a local (error 7 each, once).

In the third example, `LEA 1 4` at 16 gives `0x40010000` and `24 - 18 = 6`. Object 0's data
holds `7`, three padding zeros, then `DIFF 4 0` at offset 4 (`24 - 16 = 8`); it is placed at
20. Object 1's text, `ADDR 0 3` at 19, uses its own local 0 (19), so `22`. Object 1's bss has
alignment 8, so after object 0's 10 bss words (25–34) it is placed at 40, and the end is 41.

In the fourth example, `LDA 1 2 3` at 65530 gives `65533 + 3`, which does not fit, and `BR 3`
at 65531 jumps 129 words ahead; `LDA 2 2 4294967295` gives `65532` and fits. In the last
example, the `NOP` at position 7 is in data.

Your program is graded on these examples and on hidden cases that cover every directive, every
error code and the limits above.
