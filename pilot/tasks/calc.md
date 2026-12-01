# Task: calc

Write a program with `#[entry] fn main()` that runs a small calculator language with variables
and reports errors with their exact position.

- Input: the bytes of a program as ASCII codes (at most 200 bytes, each below 128). Positions
  are 0-based indexes into the input.
- The program is split into **statements** by `;` and by newline (byte 10). A statement that
  is empty or holds only spaces is skipped: it produces no output and is not counted.
- **Tokens.** Spaces (byte 32) between tokens are ignored. The tokens are:
  - a number: one or more decimal digits (`0`–`9`), as long as the run of digits goes;
  - a variable: one lowercase letter `a`–`z` (so `ab` is two tokens);
  - the operators `|` `^` `&` `<<` `>>` `+` `-` `*` `/` `%` `~` `(` `)` `=`. A `<` or `>` must
    be directly followed by the same character to form `<<` or `>>`.
  - Any other character (a lone `<`, an uppercase letter, a tab, `?`, ...) is an error.
- **Grammar.** A statement is either an assignment `v = expr` (its first token is a variable
  and its second token is `=`) or an expression statement `expr`. Expressions, from the lowest
  precedence to the highest; all binary operators are left-associative:
  1. `|` (bitwise or)
  2. `^` (bitwise xor)
  3. `&` (bitwise and)
  4. `<<` `>>` (shifts)
  5. `+` `-`
  6. `*` `/` `%`
  7. prefix `-` (two's complement negation) and `~` (bitwise not); they can repeat (`--3`, `-~x`)
  8. a number, a variable, or `( expr )`
- **Values** are `u32`. `+ - *` and negation wrap around modulo 2^32. `/` and `%` are unsigned
  integer division and remainder. `a << b` and `a >> b` (a logical shift) give 0 when `b` is 32
  or more. Variables keep their values across statements; a variable has no value until it is
  assigned.
- **Errors.** A statement with an error has no effect (an assignment does not change its
  variable), and the program continues with the next statement. First the whole statement is
  read and checked against the grammar, from left to right; the first token that cannot be
  accepted gives the error, at that token's position:
  - code 1: an unexpected token, or a character that is not part of any token. When the
    statement ends too early (for example `1+` or `(1`), the position is that of the end of the
    statement: the index of the `;` or newline that ends it, or the input length.
  - code 2: a number above 4294967295 (at its first digit). This code is used whenever the
    first problem is at such a number, even where a number would be unexpected anyway.
  - Characters after the first error in the statement are not looked at.

  Only a statement that passes this check is evaluated. Evaluation goes left to right: the left
  operand of a binary operator is evaluated completely before the right one. The first problem
  stops it:
  - code 3: a variable without a value (at the variable);
  - code 4: `/` or `%` with a right operand of 0 (at the operator).
- **Output.** For every non-empty statement, in order:
  - an expression statement without error: `0`, then its value;
  - an assignment without error: nothing;
  - a statement with an error: `1`, the error code, the position.
  At the end, `output` the number of statements without error (assignments included).

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples (`x=5;x*2+1;y`, and `-1 >> 28` newline `7/(1-1)`):

| input | output |
|---|---|
| 120 61 53 59 120 42 50 43 49 59 121 | 0 11 1 3 10 2 |
| 45 49 32 62 62 32 50 56 10 55 47 40 49 45 49 41 | 0 15 1 4 10 1 |
