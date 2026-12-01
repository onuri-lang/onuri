# Task: asm

Write a program with `#[entry] fn main()` that assembles a small assembly language into 16-bit
machine words, or reports its errors.

- Input: the bytes of the source as ASCII codes (at most 250 bytes, each below 128; at most 16
  labels). The source is split into **lines** at every newline (byte 10); lines are numbered
  from 1. If the input ends with a newline, the empty line after it is a line too (it holds
  nothing).
- **Reading a line**, in this order:
  1. A `;` starts a comment: it and everything after it on the line is ignored.
  2. If the rest contains a `:`, the part before the first `:` is a **label definition**, and
     the part after it is the instruction part. Otherwise the whole rest is the instruction part.
  3. Spaces (byte 32) at the start and end of the label and of the instruction part are
     ignored. A label must be a **name**: 1 to 8 characters, the first one `a`–`z`, the others
     `a`–`z` or `0`–`9`.
  4. If the instruction part is empty, the line holds no instruction. Otherwise it holds exactly
     one instruction, and that instruction takes the next address, **even if the line has an
     error**. Addresses count from 0, one per instruction.
- **Labels.** A label's value is the address the next instruction takes (so a label on the
  last lines, with no instruction after it, is the number of instructions). A label may be used
  before the line that defines it. A label that is not a name is not defined; a second
  definition of the same name is an error and does not change the first.
- **Instructions.** The mnemonic is the instruction part up to its first space (all of it if
  there is no space). The rest, if it is not empty after removing spaces, is split at every `,`
  into operands, and each operand loses its spaces at the start and end. The operand count
  must match exactly. Operands:
  - a register `rN`: exactly `r` and one digit `0`–`7`;
  - an immediate `imm`: either only decimal digits (a digit string of any length, leading zeros
    allowed; its value is the decimal number it writes, even when that is far above what a `u32`
    holds), or a name, which means that label's value; the value must be at most 255, else
    error 3;
  - a label `lab`: a name.

  | Instruction | Word |
  |---|---|
  | `halt` | `0x0000` |
  | `nop` | `0x5000` |
  | `ldi rD, imm` | `0x1000 \| D << 8 \| imm` |
  | `add rD, rA, rB` | `0x2000 \| D << 8 \| A << 4 \| B` |
  | `sub rD, rA, rB` | `0x3000 \| D << 8 \| A << 4 \| B` |
  | `and rD, rA, rB` | `0x4000 \| D << 8 \| A << 4 \| B` |
  | `or rD, rA, rB` | `0x5000 \| D << 8 \| A << 4 \| B` |
  | `mov rD, rA` | the same word as `or rD, rA, rA` |
  | `jmp lab` | `0x6000 \| value of lab` |
  | `jz rA, lab` | `0x7000 \| A << 8 \| (offset & 31)` |

  The `jz` offset is the label's value minus (the address of the `jz` plus 1). It must be from
  -16 to 15; `offset & 31` is its 5-bit two's complement.
- **Errors** (codes):
  1. syntax: a label definition that is not a name, an unknown mnemonic (they are lowercase and
     case-sensitive), a wrong number of operands, an immediate that starts with a digit but is
     not all digits, or one that is neither digits nor a name (for example empty or `-1`), a
     label operand that is not a name;
  2. a register operand that is not `r0`–`r7`;
  3. an immediate above 255;
  4. a name used as an operand that no line defines;
  5. a label defined a second time (reported on the second definition's line);
  6. a `jz` offset outside -16 to 15.

  Report only the **first** error of each line, checking in this order: the label definition
  (1 or 5), the mnemonic (1), the operand count (1), then the operands from left to right (for
  each: its form, then whether its name is defined, then its range: 2, 1, 4, 3 or 6).
- **Output.** If no line has an error: `output` every instruction's word in address order,
  then the number of instructions. Otherwise: `output` 65536, then for each line with an error,
  in line order, its line number and its error code, then the number of lines with an error.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples. The first is the source below; the second is `x: add r1, r8, r2` newline `x: halt`
newline `jmp y ; z`.

```
ldi r2, 1
l: sub r1, r1, r2
jz r1, e
jmp l
e: halt
```

| input | output |
|---|---|
| 108 100 105 32 114 50 44 32 49 10 108 58 32 115 117 98 32 114 49 44 32 114 49 44 32 114 50 10 106 122 32 114 49 44 32 101 10 106 109 112 32 108 10 101 58 32 104 97 108 116 | 4609 12562 28929 24577 0 5 |
| 120 58 32 97 100 100 32 114 49 44 32 114 56 44 32 114 50 10 120 58 32 104 97 108 116 10 106 109 112 32 121 32 59 32 122 | 65536 1 2 2 5 3 4 3 |
