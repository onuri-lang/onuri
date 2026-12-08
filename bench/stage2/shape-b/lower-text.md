# Task: lower

Write a program with `#[entry] fn main()` that translates a small program written with
**values** into code for a machine with a few **registers**. The input is the program and the
machine's size; the output is the machine code. Any machine code that meets every rule below is
accepted: the rules say what the code must do, not how to produce it.

**The program is a package of at least 6 files** (in Onuri, `main.onu` and modules of the
package; in other languages, a main file and modules it imports). Split it as you see fit; one
possible split is: reading the input, facts about the program, choosing registers, ordering
register moves, writing the output.

**Limits per grade:** (the shared ADR-0054 paragraph, with this task's measured native limits.)

## Input and output

The input is a list of words (`u32`), at most 256 of them, and so is the output. Read the input
with `input_len()` and `input(i)`, and write every output word with `output(v)`:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

## The input: a program with values

The input starts with three words:

- `k`: the machine has registers `r0` to `r(k-1)`, 2 ≤ `k` ≤ 15;
- `c`: a call overwrites registers `r0` to `r(c-1)`, 1 ≤ `c` ≤ `k`;
- `B`: the number of **blocks**, 1 ≤ `B` ≤ 32.

Then come blocks 0 to `B` − 1, in order. Each block is: `P`, its number of **parameters**;
`n`, its number of **instructions**; its `n` instructions; and one **ending**.

Each parameter and each instruction defines one **value**. Values are numbered from 0 in input
order: block 0's parameters, then block 0's instructions, then block 1's parameters, then block
1's instructions, and so on. There are at most 200 values.

**Instructions:**

| Words | Instruction | The value it defines |
|---|---|---|
| `1 a b` | OP | the result of an operation on values `a` and `b`, in that order (`a` may equal `b`) |
| `2 x` | CONST | the constant `x` (any `u32`) |
| `3 m a1 … am` | CALL | the result of a call with the `m` arguments `a1` … `am`, in that order (0 ≤ `m` ≤ `c`) |

**Endings:**

| Words | Ending |
|---|---|
| `4 t m a1 … am` | JUMP to block `t`, passing `a1` … `am` as its parameters |
| `5 v t1 m1 a1 … am1 t2 m2 b1 … bm2` | BRANCH on value `v`: either to block `t1` with arguments `a…`, or to block `t2` with arguments `b…` |
| `6 m a1 … am` | RETURN the values `a1` … `am` (0 ≤ `m` ≤ `k`) |

A JUMP or BRANCH passes exactly as many arguments as the target block has parameters. `t1` and
`t2` may be the same block.

**Every input is well formed,** and the program does not need to check it:
- every block can be reached from block 0, and no JUMP or BRANCH goes to block 0;
- block 0 has at most `k` parameters;
- every use of a value (as an operand, an argument, a branch value or a returned value) is
  reached only after the value is defined: every path from the start of block 0 to the use
  passes the definition, and in the block that defines it, the use comes after the definition
  (a use in the block's ending comes after all of its instructions);
- **every input has at least one valid output.**

## The output: machine code

For each block, in order 0 to `B` − 1, the output gives:

1. for every block except block 0: `P` words, the registers that receive its parameters
   (parameter 1 first). They must be `P` different registers;
2. `L`, the number of machine instructions in the block's **body**, then those `L` words;
3. for its ending:
   - JUMP: `M`, then `M` **move** words, run on the way to the target;
   - BRANCH: the register that holds `v`; then `M1` and `M1` move words, run on the way to
     `t1`; then `M2` and `M2` move words, run on the way to `t2`;
   - RETURN: nothing.

The output is exactly these words, and at most `2·N + 32` words, where `N` is the input's length.

A **machine instruction** is one word `16777216·kind + 65536·x + 256·y + z` (each of `x`, `y`, `z`
below 256):

| `kind` | Instruction | `x` | `y` | `z` |
|---|---|---|---|---|
| 1 | COMPUTE | an OP or CONST value of this block | the destination register `rd` | OP: `16·ra + rb`, the registers read for `a` and `b`; CONST: 0 |
| 2 | COPY | 0 | `rd` | `rs` |
| 3 | SWAP | 0 | a register | a register |
| 4 | CALL | a CALL value of this block | 0 | 0 |

Move words are COPY or SWAP only. Every register named is below `k`. A body may compute a value
more than once, or not at all, and in any order, as long as the rules below hold.

## What the registers hold

At every moment each register holds one value, or nothing. The machine runs the blocks along a
**path**: it starts with block 0, and after each block goes on as its ending says; at a BRANCH it
may take either way. **Your code is valid if every rule below holds on every path.**

- **Start.** At the start of block 0, `r(j-1)` holds block 0's parameter `j`, and every other
  register holds nothing.
- **COMPUTE** of an OP value `x` = (`a`, `b`): `ra` must hold `a` and `rb` must hold `b`. Then
  every register that holds `x` stops holding it, and `rd` holds `x`.
- **COMPUTE** of a CONST value `x`: every register that holds `x` stops holding it, and `rd` holds
  `x`.
- **COPY**: `rd` then holds what `rs` holds (nothing, if `rs` holds nothing). **SWAP** exchanges
  what its two registers hold.
- **CALL** of value `x` with arguments `a1` … `am`: `r(j-1)` must hold `aj` for every `j`. Then
  registers `r0` to `r(c-1)` hold nothing, every register that holds `x` stops holding it, and
  `r0` holds `x`.
- **BRANCH**: at the end of the body, the register the output names must hold `v`.
- **Going to a block** `t` (JUMP, or either way of a BRANCH) with arguments `a1` … `am`: after
  that way's moves, the register given for `t`'s parameter `j` must hold `aj`, for every `j`.
  Then, as `t` starts, every register that holds a parameter of `t` or a value of `t`'s
  instructions stops holding it, and then the register given for parameter `j` holds parameter
  `j`.
- **RETURN** of `a1` … `am`: `r(j-1)` must hold `aj`, for every `j`.

## Examples

(At least 3, from `print_visible`, all small; written by the reference authors.)
