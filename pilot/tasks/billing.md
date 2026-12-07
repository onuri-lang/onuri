# Task: billing

**Kind:** maintenance

The program in `solution/` runs metered billing: rate plans with usage tiers, customer
accounts, usage records, invoices and refunds. It works, and it is described below exactly as
it behaves today. Your job is the **change request** at the end: add mid-period plan changes
with proration, and credits carried to the next invoice. Everything the change request does
not mention must keep working exactly as it does now; the program is graded on cases of both
kinds.

The program is a package of several files (in Onuri, `main.onu` and modules of the package;
in other languages, a main file and the modules it imports). Keep it a package of at least 4
files; you may change any file.

**Limits per grade:** Onuri 1,600,000,000 interpreter steps for all the cases of a grade
together; Rust 2 s, Python 50 s and TypeScript 200 s of CPU time (user and system) per case. A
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

The input is a list of words (`u32`), at most 200 of them. It holds **commands**, one after
another: an opcode word, then the command's operands. The program reads the input with
`input_len()` and `input(i)` and writes every result with `output(v)`.

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Every command outputs first its **status**: `0` if it succeeded, or an error code. A command
that succeeds then outputs its results (listed with each command below); a command that fails
outputs nothing more and **changes nothing**.

## Money

All amounts are whole numbers. Fees and invoice amounts are in **cents**; usage prices are in
**milli-cents** (thousandths of a cent) per unit. To **round** an amount of `m` milli-cents
means to take `(m + 500) / 1000` cents, rounding down in the division (half a cent rounds up).
The limits below keep every amount, also in milli-cents, below 2^32.

## Plans

There are 4 plan numbers, `1` to `4`. A plan is defined by `PLAN` and may be defined again
later (replacing the old definition) while no open account is on it. A plan has:

- a **daily fee** `daily` in cents (at most 10000);
- two tier bounds `b1 ≤ b2` (units) and three prices `r1`, `r2`, `r3` in milli-cents per unit
  (each at most 10000). Of `u` units, the first `b1` are in tier 1, the units after them up to
  the `b2`-th in tier 2, and the rest in tier 3. In numbers: tier 1 has `min(u, b1)` units,
  tier 2 has `min(u, b2) - min(u, b1)`, tier 3 has `u - min(u, b2)`.

The **usage charge** of `u` units on a plan has one **line** per tier: the tier's units times
its price, in milli-cents, **rounded** to cents. The usage charge is the sum of the three
rounded lines.

## Accounts and periods

There are 8 account numbers, `1` to `8`. An account is opened on a plan by `OPEN` and is open
until `CLOSE`. A closed account keeps its number (it cannot be opened again) and its invoices.

An open account is always in a **billing period** of 30 days, day `0` to day `29`. The period
holds the account's **usage records**: each `USE` adds one record of a day and a number of
units. Records come in day order: a record's day is not before the last record's day. A period
holds at most 12 records. `BILL` ends the period: it issues an invoice for it, and a new period
starts, empty, on the same plan.

The **amount** of a period is the plan's daily fee times 30, plus the usage charge of all the
units recorded in the period.

## Invoices

Invoices are numbered `1`, `2`, … in the order `BILL` issues them, across all accounts; at
most 24 are issued. An invoice records its account, its **total** (the amount of the period it
bills) and how much of it has been **refunded** (0 at first). Its **refundable** amount is
total minus refunded. `REFUND` pays money back on an invoice, at most its refundable amount;
an invoice can be refunded several times, also after its account is closed.

## Error codes

| Code | Name | Meaning |
|---|---|---|
| 1 | BAD_PLAN | a plan number is not 1–4 |
| 2 | BAD_ACCOUNT | an account number is not 1–8 |
| 3 | EXISTS | `OPEN` of an account number that was opened before |
| 4 | NO_PLAN | the plan has not been defined |
| 5 | NO_ACCOUNT | the account has not been opened |
| 6 | CLOSED | the account is closed |
| 7 | BAD_ARG | an amount, price, fee, bound or unit count out of range |
| 8 | BAD_DAY | a day is 30 or more, or before the day of the period's last record |
| 9 | FULL | the period holds 12 records, or 24 invoices have been issued |
| 10 | IN_USE | `PLAN` for a plan an open account is on |
| 11 | PENDING | `CLOSE` of an account whose period holds records |
| 12 | NO_INVOICE | the invoice number has not been issued |
| 13 | TOO_MUCH | a refund larger than the invoice's refundable amount |
| 14 | TRUNCATED | the input ends before the command's last operand |
| 15 | BAD_OPCODE | an opcode that is not 1–11 |

Each command checks its errors **in the order listed for it** and reports the first one that
applies. Where a command lists "account", the checks are 2, then 5, then 6, for its account.
Errors 14 and 15 **stop** the program: the command has no effect, no later word is read, and
the program goes on with "At the end" below.

## Commands

`p` is a plan number, `a` an account number, `i` an invoice number.

| Opcode | Command | Operands | Checks, in order | Results |
|---|---|---|---|---|
| 1 | PLAN | `p daily b1 b2 r1 r2 r3` | 1; 10; 7 if `daily` > 10000, `b1` > `b2`, or a price > 10000 | — |
| 2 | OPEN | `a p` | 2; 3; 1; 4 | — |
| 3 | CLOSE | `a` | account; 11 | — |
| 4 | USE | `a day units` | account; 7 if `units` is 0 or > 1000; 8; 9 if 12 records | the units recorded in the period |
| 5 | QUOTE | `a` | account | the amount of the period so far |
| 6 | BILL | `a` | account; 9 if 24 invoices | the invoice number, its total |
| 7 | REFUND | `i amount` | 12; 7 if `amount` is 0; 13 | the invoice's refundable amount |
| 8 | INVOICE | `i` | 12 | its account, total, refunded |
| 9 | ACCOUNT | `a` | account | plan, records, units in the period, invoices, sum of their totals |
| 10 | PRICE | `p units` | 1; 4; 7 if `units` > 12000 | the usage charge of `units` on plan `p` |
| 11 | STATEMENT | `a` | account | invoice count, then up to 3 pairs |

Details:

- **PLAN** `p daily b1 b2 r1 r2 r3` defines plan `p`. Error 10: an open account is on plan
  `p` (closed accounts do not count).
- **OPEN** `a p` opens account `a` on plan `p`, with an empty period.
- **CLOSE** `a` closes the account. Error 11: its period holds a record.
- **USE** `a day units` adds a record. Error 8: `day` ≥ 30, or `day` is before the day of the
  period's last record (the same day is fine). It outputs the sum of the units of all the
  records of the period.
- **QUOTE** `a` outputs the amount of the account's period as it is now: what `BILL` would
  charge. It changes nothing.
- **BILL** `a` issues the next invoice for the account, with the amount of its period as
  total, and starts a new period. It outputs the invoice's number and total.
- **REFUND** `i amount` adds `amount` to the refunded part of invoice `i` and outputs what is
  still refundable.
- **ACCOUNT** `a` outputs five words: the account's plan, the number of records in its period,
  the units recorded in the period, how many invoices were issued for it, and the sum of their
  totals.
- **PRICE** `p units` outputs the usage charge of `units` on plan `p` (the daily fee is not
  part of it).
- **STATEMENT** `a` outputs how many invoices were issued for the account, then, for its last
  3 invoices (or fewer), the most recent first, two words each: the invoice number and its
  refundable amount.

## At the end

After the last command, or after a command that stops the program, the program outputs:

1. the number of invoices issued;
2. for each account that was opened, in order of account number, six words: the account
   number, `1` if it is open or `0` if it is closed, its plan, how many invoices were issued
   for it, the sum of their totals, and the sum of their refunded parts.

## Change request

Customers want to change plans in the middle of a period, and support wants to give credit
instead of money back. Add two commands, change the rules below, and keep everything else exactly
as it is: input format, every other command, every error code and check order, the outputs.
Opcodes 12 and 13 are now valid commands; error 15 is now for an opcode that is not 1–13.

| Opcode | Command | Operands | Checks, in order | Results |
|---|---|---|---|---|
| 12 | CHANGE | `a p day` | account; 1; 4; 7 if the account is on plan `p`; 8; 9 if 12 records | — |
| 13 | CREDIT | `i amount` | 12; 6 if the invoice's account is closed; 7 if `amount` is 0; 13 | the account's credit |

**Plan changes and proration.**

- **CHANGE** `a p day` moves the account to plan `p` from day `day` of its current period.
  It is a record of the period: it counts toward the 12 records (error 9), toward the records
  `ACCOUNT` outputs, and toward `CLOSE`'s error 11; its day is a record's day for error 8
  (`day` ≥ 30 or before the last record's day; the same day is fine), so a later `USE` may not
  be before it. It adds no units. A period may have several changes, also on the same day; a
  change on day 0 is allowed.
- The changes cut the period into **parts**: the first part is on the plan the period started
  on, from day 0 to the day of the first change; each change starts a part on its plan, which
  lasts until the next change's day, or to day 30 for the last part. A part may have 0 days.
  A usage record belongs to the part that is current when it is recorded.
- The **amount of a period with at least one change** is computed in milli-cents and
  **rounded once, at the end**: the sum, over the parts, of the part's plan's daily fee
  × 1000 × its number of days, plus the milli-cents of each of its tiers (each part's units
  go through **its own plan's** tiers, counted from the part's first unit, as if the part were
  a whole period). No line is rounded on its own. A period **without** a change is computed
  exactly as before, line by line; `PRICE` is unchanged too.
- After `BILL`, the new period starts on the plan the account is on at the end of the old one.
- A plan is **in use** (error 10 of `PLAN`) while an open account is on it **or one of the
  parts of an open account's current period is on it**.

**Credits.**

- Every account has a **credit** in cents, 0 when it is opened.
- **CREDIT** `i amount` is a refund paid as credit instead of money: it has the checks of
  `REFUND` plus error 6, adds `amount` to the refunded part of invoice `i` like `REFUND`
  does, and adds `amount` to the credit of the invoice's account. It outputs that account's
  credit after any give-back below (when the `CREDIT` empties the invoice, the output already
  includes the credit `BILL` took for it).
- **BILL** uses credit: with `T` the amount of the period, it takes `c = min(credit, T)` from
  the account's credit, and the invoice's **total is `T - c`**. Credit left over is carried to
  the account's next invoices. Wherever the text above says "total" (`INVOICE`, `ACCOUNT`,
  `STATEMENT`, the refundable amount, the end), it is this total after credit. **QUOTE**
  outputs what `BILL` would charge now: the amount minus `min(credit, amount)`.
- When a `REFUND` or `CREDIT` makes an invoice's refunded part equal to its total (the invoice
  is **emptied**), the credit that `BILL` took for that invoice goes back to the account's
  credit, to be used by its next invoices. A refund that does not empty the invoice gives
  nothing back.
- Closing an account forfeits its credit. Credit is never paid out and never moves to another
  account. The credit itself is output only by `CREDIT`.

## Examples

| Input | Output |
|---|---|
| 1 1 100 50 1000 1250 750 125 1 2 50 200 2000 900 450 225 2 1 1 4 1 3 150 12 1 2 10 4 1 12 210 5 1 6 1 9 1 | 0 0 0 0 150 0 0 360 0 2322 0 1 2322 0 2 0 0 1 2322 1 1 1 2 1 2322 0 |
| 1 1 100 50 1000 1250 750 125 1 2 50 200 2000 900 450 225 2 2 1 4 2 0 101 4 2 5 3 5 2 6 2 7 1 500 4 2 2 7 6 2 11 2 10 1 1010 | 0 0 0 0 101 0 104 0 3104 0 1 3104 0 2604 0 7 0 2 3009 0 2 2 3009 1 2604 0 777 2 2 1 1 2 6113 500 |
| 1 1 10 0 0 0 0 0 2 1 1 6 1 13 1 200 6 1 8 2 7 2 100 5 1 6 1 8 2 | 0 0 0 1 300 0 200 0 2 100 0 1 100 0 0 0 0 100 0 3 100 0 1 100 100 3 1 1 1 3 500 300 |
| 1 1 100 50 1000 1250 750 125 1 2 50 200 2000 900 450 225 2 9 1 2 1 3 2 1 1 2 2 5 1 1 0 0 0 0 0 0 4 1 30 5 4 1 3 0 4 1 3 5 4 1 2 5 3 1 7 1 5 99 9 1 | 0 0 2 4 0 1 10 8 7 0 5 8 11 12 15 0 1 1 1 0 0 0 |

The first example defines plan 1 (daily fee 100; tiers up to 50 and 1000 units at 1250, 750
and 125 milli-cents) and plan 2, opens account 1 on plan 1, records 150 units on day 3, changes
to plan 2 on day 10 and records 210 units on day 12. The period has two parts: 10 days on
plan 1 (100 × 10 cents, and 50 × 1250 + 100 × 750 = 137500 milli-cents for its 150 units) and
20 days on plan 2 (50 × 20 cents, and 200 × 900 + 10 × 450 = 184500 milli-cents). That is
2322000 milli-cents, so `QUOTE` and `BILL` give 2322; rounding each line on its own would give
2323. `ACCOUNT` then shows the new period on plan 2.

The second example has no change and is billed as before: 104 units on plan 1 are 50 units at
1250 (62.5 cents, rounded to 63) and 54 at 750 (40.5, rounded to 41), so the first invoice is
3000 + 63 + 41 = 3104. `PRICE 1 1010` is 63 + 713 + 1 = 777.

In the third example plan 1 costs 300 cents a period. Invoice 1 gets a credit of 200 on it,
which invoice 2 uses (total 100). Refunding those 100 empties invoice 2, so its 200 of credit
come back: `QUOTE` then shows 100, and invoice 3 is 100.

Your program is graded on these examples and on hidden cases that cover every command, every
error code and the limits above, with and without the new commands.
