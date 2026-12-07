# Task: minidb

Write a program with `#[entry] fn main()` that runs a small in-memory database: tables of
`u32` rows, secondary indexes (some of them unique), range scans, joins and nested
transactions. Commands arrive as numbers; every command answers with numbers.

**The program is a package of at least 4 files** (in Onuri, `main.onu` and modules of the
package; in other languages, a main file and modules it imports). Split it as you see fit;
one possible split is: reading commands, table storage, indexes, transactions, queries.

**Limits per grade:** Onuri 1,600,000,000 interpreter steps for all the cases of a grade
together; Rust 2 s, Python 50 s and TypeScript 100 s of CPU time (user and system) per case. A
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

The input is a list of words (`u32`), at most 120 of them. It holds **commands**, one after
another: an opcode word, then the command's operands. Read the input with `input_len()` and
`input(i)`, write every result with `output(v)`.

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Every command outputs first its **status**: `0` if it succeeded, or an error code. A command
that succeeds then outputs its results (listed with each command below); a command that fails
outputs nothing more and **changes nothing**.

## The database

- There are 4 table numbers, `1` to `4`. A table exists from its `CREATE` until its `DROP`.
- A table has `n` columns (`n` from 1 to 4), numbered from 0. A row is `n` values. Column 0
  is the row's **key**: no two rows of one table have the same key.
- **Capacity:** a table holds at most 8 rows, and all tables together hold at most 20 rows.
- **Indexes.** A table may have an index on any of its columns 1 to `n - 1` (never on
  column 0). An index is either plain or **unique**. A unique index forbids two rows of the
  table with the same value in that column. Creating an index takes the rows already in the
  table into account, and every later change keeps it up to date.
- Row order inside a table is not observable: every result below that lists rows has its own
  order.

## Error codes

| Code | Name | Meaning |
|---|---|---|
| 1 | BAD_TABLE | a table number is not 1–4 |
| 2 | NO_TABLE | the table does not exist |
| 3 | EXISTS | `CREATE` of a table that exists |
| 4 | BAD_ARG | a column number, column count, value count or flag out of range |
| 5 | DUPLICATE | a key, or a value in a uniquely indexed column, would occur twice |
| 6 | NO_ROW | no row has that key |
| 7 | FULL | the table has 8 rows, or all tables together have 20 |
| 8 | INDEX | `SCAN` on a column without an index, `INDEX` on an indexed column, `UNINDEX` on one without |
| 9 | TXN | `BEGIN` with 3 transactions open, `COMMIT` or `ROLLBACK` with none open |
| 10 | TRUNCATED | the input ends before the command's last operand |
| 11 | BAD_OPCODE | an opcode that is not 1–15 |

Each command checks its errors **in the order listed for it** and reports the first one that
applies. Errors 10 and 11 **stop** the program: the command has no effect, no later word is
read, and the program goes on with "At the end" below.

## Commands

`t` is a table number, `k` a key, `c` a column number.

| Opcode | Command | Operands | Checks, in order | Results |
|---|---|---|---|---|
| 1 | CREATE | `t n` | 1; 3; 4 if `n` is not 1–4 | — |
| 2 | DROP | `t` | 1; 2 | — |
| 3 | INSERT | `t m v0 … v(m-1)` | 1; 2; 4 if `m` is not `n`; 5; 7 | — |
| 4 | DELETE | `t k` | 1; 2; 6 | — |
| 5 | GET | `t k` | 1; 2; 6 | the row's `n` values, column 0 first |
| 6 | SET | `t k c v` | 1; 2; 4 if `c` ≥ `n`; 6; 5 | — |
| 7 | INDEX | `t c u` | 1; 2; 4 if `c` is 0 or `c` ≥ `n` or `u` > 1; 8; 5 | — |
| 8 | UNINDEX | `t c` | 1; 2; 4 if `c` is 0 or `c` ≥ `n`; 8 | — |
| 9 | SCAN | `t c lo hi` | 1; 2; 4 if `c` ≥ `n`; 8 if `c` ≥ 1 and column `c` has no index | count, then up to 4 keys |
| 10 | SUM | `t c lo hi` | 1; 2; 4 if `c` ≥ `n` | the sum |
| 11 | JOIN | `t c s` | 1 and 2 for `t`; 1 and 2 for `s`; 4 if `c` ≥ `n` of `t` | count, then up to 3 pairs |
| 12 | COUNT | `t` | 1; 2 | the number of rows |
| 13 | BEGIN | — | 9 | — |
| 14 | COMMIT | — | 9 | — |
| 15 | ROLLBACK | — | 9 | — |

Details:

- **INSERT** always takes `m` values after `m`, whatever `m` is and even when a check fails
  (error 10 if the input ends first). The new row is `v0 … v(m-1)`. Error 5: a row with key
  `v0` exists, or a column with a unique index already holds the new row's value in it.
  Error 7: the table has 8 rows, or all tables together hold 20.
- **DROP** removes the table with its rows and indexes; its rows stop counting toward the 20.
- **SET** sets column `c` of the row with key `k` to `v`. With `c` = 0 it changes the row's
  key. Error 5: `c` = 0 and another row has key `v`; or column `c` has a unique index and
  another row has `v` in it. Setting a value to what it already is succeeds.
- **INDEX** `t c u` creates an index on column `c`: plain if `u` = 0, unique if `u` = 1.
  Error 5 (unique only): two rows of the table have the same value in column `c`.
- **SCAN** `t c lo hi` selects the rows with `lo ≤ value in column c ≤ hi` (none if
  `lo > hi`). It outputs how many there are, then the keys of the first 4 of them in order
  of (value in column `c`, key), both ascending. Column 0 needs no index.
- **SUM** `t c lo hi` outputs the sum of column `c` over the rows whose **key** is from `lo`
  to `hi`, modulo 2^32 (it wraps around; it is 0 if no row qualifies).
- **JOIN** `t c s` pairs each row `r` of `t` with the row of `s` whose key equals the value in
  column `c` of `r`, if there is one. It outputs the number of pairs, then, for the first 3
  pairs in order of the key of `r`, two words each: the key of `r` and the key of the row of
  `s`. `t` and `s` may be the same table.
- **Transactions** nest up to 3 deep. `BEGIN` opens one. `ROLLBACK` puts the whole database
  (tables, rows, indexes) back exactly as it was at the matching `BEGIN` and closes the
  transaction. `COMMIT` closes the innermost transaction and keeps its changes; they become
  part of the enclosing transaction, so a later `ROLLBACK` of that one undoes them too.

## At the end

After the last command, or after a command that stops the program, every transaction still
open is rolled back, innermost first. Then the program outputs:

1. the number of transactions rolled back here;
2. for each table that exists, in order of table number, four words: the table number, its
   number of rows, its number of indexes, and the sum of all values of all its rows modulo
   2^32.

## Examples

| Input | Output |
|---|---|
| 1 1 3 3 1 3 7 70 5 3 1 3 2 20 6 3 1 3 9 20 1 7 1 1 0 9 1 1 10 70 12 1 | 0 0 0 0 0 0 3 2 9 7 0 3 0 1 3 1 140 |
| 1 2 2 13 3 2 2 5 50 3 2 2 6 60 15 7 2 1 1 3 2 2 5 60 3 2 2 7 60 13 14 1 2 1 2 6 2 4 9 0 | 0 0 0 0 0 0 0 5 0 0 3 1 2 10 0 2 1 1 65 |
| 1 1 2 1 2 1 3 1 2 4 2 3 1 2 5 2 3 1 2 6 4294967295 3 2 1 2 11 1 1 2 10 1 1 4 9 10 1 0 5 5 6 1 6 0 2 3 2 2 9 4 | 0 0 0 0 0 0 0 2 4 2 5 2 0 3 0 5 0 4 0 1 3 0 14 2 1 0 2 |
| 13 13 13 13 1 1 1 3 1 1 7 99 | 0 0 0 9 0 0 11 3 |

In the first example, `SCAN 1 1 10 70` finds the rows with values 70, 20 and 20 in column 1
and outputs `0 3 2 9 7`: the status, the count, then the keys in order of (value, key). The end outputs `0` (no open
transaction), then table 1: 3 rows, 1 index, and 7+70+5+2+20+6+9+20+1 = 140. In the last
example the fourth `BEGIN` fails, opcode 99 stops the program, and the 3 open transactions
are rolled back, which also undoes the `CREATE`: no table is left.

Your program is graded on these examples and on hidden cases that cover every command, every
error code and the limits above.
