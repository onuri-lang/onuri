# Task: stackvm

Write a program with `#[entry] fn main()` that runs a program for a small stack machine and
reports how it ended.

## Input

- The first number is `L` (at most 200), the length of the program. The next `L` numbers are the
  program's words (word addresses 0 to `L - 1`). The numbers after them (at most 40) are the
  program's input data, read in order by `IN`.

## The machine

- A data stack of at most 16 values, a call stack of at most 8 return addresses, a memory of 16
  cells (addresses 0 to 15, all 0 at the start), and a program counter `pc` that starts at 0.
- All values are `u32`. `ADD`, `SUB` and `MUL` wrap around modulo 2^32.
- Instructions (opcode, and for some an operand in the next word; the instruction then takes two
  words). "Pops `b` then `a`" means `b` is the top value and `a` the one below it.

| opcode | name | operand | effect |
|---|---|---|---|
| 0 | `HALT` | | stops the machine |
| 1 | `PUSH` | `x` | pushes `x` |
| 2 | `POP` | | pops a value and drops it |
| 3, 4, 5 | `ADD`, `SUB`, `MUL` | | pops `b` then `a`, pushes `a + b`, `a - b`, `a * b` |
| 6, 7 | `DIV`, `MOD` | | pops `b` then `a`, pushes `a / b`, `a % b` (unsigned); `b = 0` is an error |
| 8 | `DUP` | | pushes a copy of the top value |
| 9 | `SWAP` | | swaps the top two values |
| 10 | `OVER` | | pushes a copy of the value below the top |
| 11 | `ROT` | | `a b c` (c on top) becomes `b c a` (a on top) |
| 12 | `JMP` | `t` | `pc = t` |
| 13 | `JZ` | `t` | pops a value; if it is 0, `pc = t` |
| 14 | `JNZ` | `t` | pops a value; if it is not 0, `pc = t` |
| 15 | `LOAD` | `a` | pushes memory cell `a` |
| 16 | `STORE` | `a` | pops a value into memory cell `a` |
| 17 | `CALL` | `t` | pushes `pc + 2` on the call stack, then `pc = t` |
| 18 | `RET` | | pops an address from the call stack, `pc` = that address |
| 19 | `OUT` | | pops a value and outputs it |
| 20 | `IN` | | pushes the next input data number |
| 21, 22 | `LT`, `EQ` | | pops `b` then `a`, pushes 1 if `a < b` (resp. `a == b`), else 0 |
| 23, 24, 25 | `AND`, `OR`, `XOR` | | pops `b` then `a`, pushes `a & b`, `a \| b`, `a ^ b` |
| 26, 27 | `SHL`, `SHR` | | pops `b` then `a`, pushes `a << b`, `a >> b` (logical); 0 when `b >= 32` |
| 28 | `PICK` | `n` | pushes a copy of the value `n` places below the top (`PICK 0` is `DUP`) |
| 29 | `LOADI` | | pops an address `a`, pushes memory cell `a` |
| 30 | `STOREI` | | pops an address `a`, then a value `v`; memory cell `a` = `v` |

Every instruction that does not jump, call or return moves `pc` to the next instruction
(`pc + 1`, or `pc + 2` with an operand).

## Errors

Before each instruction the machine checks, in this order, and stops at the first error:

1. `pc` is at most `L - 1`, else error 5 (pc out of range; this is how a jump to a bad target or
   running off the end fails).
2. Fewer than 1000 instructions have been executed so far, else error 9 (step limit).
3. The opcode is at most 30, else error 6 (bad opcode).
4. If the instruction has an operand, the operand word exists (`pc + 1 <= L - 1`), else error 5.
5. The stack holds enough values for what the instruction pops or reads (`DUP`, `POP`, jumps
   with a condition, `STORE`, `OUT`, `LOADI`: 1; `SWAP`, `OVER`, two-operand arithmetic,
   comparisons, `STOREI`: 2; `ROT`: 3; `PICK n`: `n + 1`), else error 1 (stack underflow).
6. If the instruction makes the stack grow (`PUSH`, `DUP`, `OVER`, `LOAD`, `IN`, `PICK`), the stack
   is not full (16 values), else error 2 (stack overflow).
7. Then the instruction's own error: `DIV`/`MOD` by 0: error 3; a memory address above 15
   (`LOAD`, `STORE`, `LOADI`, `STOREI`): error 4; `CALL` with 8 return addresses already on the
   call stack: error 7; `RET` with an empty call stack: error 8; `IN` with no input data left:
   error 10; `OUT` when 64 values have already been output: error 11.

A failing instruction changes nothing and is not counted as executed.

## Output

- Every value `OUT` outputs, when it runs.
- Then, if the machine halted: `0`, the number of values on the stack, the number of
  instructions executed (`HALT` included).
- If it stopped with an error: the error code, the `pc` of the failing instruction, the number of
  instructions executed before it.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples (the first runs `PUSH 2, PUSH 3, ADD, OUT, HALT`; the second runs `IN, IN, DIV, OUT,
HALT` on the data `7 0`):

| input | output |
|---|---|
| 7 1 2 1 3 3 19 0 | 5 0 0 5 |
| 5 20 20 6 19 0 7 0 | 3 2 2 |
