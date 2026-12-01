# Task: ledger

Write a program with `#[entry] fn main()` that runs a list of bank operations with nested
transactions and reports the result of each one.

## Accounts

There are 8 accounts, numbered 0 to 7. At the start every account is closed. An open account has
a balance (a whole number, at least 0 and at most 1000000). An account number is **valid** when
it is below 8 and the account is open.

## Input

A list of operations, at most 120 numbers in total. Each operation is an opcode followed by its
arguments:

| opcode | operation | arguments |
|---|---|---|
| 1 | `OPEN` | `a` |
| 2 | `DEPOSIT` | `a x` |
| 3 | `WITHDRAW` | `a x` |
| 4 | `TRANSFER` | `a b x` (from `a` to `b`) |
| 5 | `CLOSE` | `a` |
| 6 | `BEGIN` | |
| 7 | `COMMIT` | |
| 8 | `ROLLBACK` | |
| 9 | `BALANCE` | `a` |
| 10 | `FEE` | `x` |
| 11 | `AUDIT` | |

If the opcode is not one of these, or the input ends before all of the operation's arguments,
`output` 8 and stop reading (then finish as described under "End of input").

## Operations

Each operation outputs `0` when it succeeds, or one error code and changes nothing. The checks are
made in the order listed; the first failing one gives the error.

An amount `x` can be any `u32`, from 0 up to 4294967295. A new balance is the exact sum, without
wrapping around: for example a `DEPOSIT` of 4294967295 into any account fails with error 3.

- `OPEN a`: `a` below 8 and the account closed, else 1. Opens it with balance 0.
- `DEPOSIT a x`: `a` valid, else 1; the new balance at most 1000000, else 3. Adds `x`.
- `WITHDRAW a x`: `a` valid, else 1; `x` at most the balance, else 2. Subtracts `x`.
- `TRANSFER a b x`: `a` valid, else 1; `b` valid, else 1; `a` and `b` different, else 7; `x` at
  most `a`'s balance, else 2; `b`'s new balance at most 1000000, else 3. Moves `x` from `a` to `b`.
- `CLOSE a`: `a` valid, else 1; balance 0, else 6. Closes the account.
- `BEGIN`: fewer than 4 transactions open, else 4. Opens a transaction inside the current one.
- `COMMIT`: a transaction is open, else 4. Ends the innermost transaction, keeping its changes
  (they now belong to the enclosing transaction, if there is one).
- `ROLLBACK`: a transaction is open, else 4. Ends the innermost transaction and undoes every
  change made since its `BEGIN` (including changes of transactions committed inside it).
- `BALANCE a`: `a` valid, else 1. Outputs `0` and then the balance.
- `FEE x`: withdraws `x` from every open account whose balance is at least `x` (other accounts
  are not charged). Outputs `0` and then the number of accounts charged.
- `AUDIT`: outputs `0`, the sum of the balances of all open accounts, the number of open
  transactions, and the number of undo log entries in use.

## The undo log

Undoing works through an undo log of at most 16 entries, shared by all open transactions.

- While at least one transaction is open, every change of one account (opened, closed, balance
  changed) adds one entry to the log before it happens: the account, whether it was open, and its
  old balance. A transfer changes 2 accounts; a fee changes each account charged. This holds
  also when the amount is 0: an operation that succeeds counts as a change of every account it
  names or charges.
- An operation that would need more entries than the log has free fails with error 5. This check
  comes after all the other checks of that operation. Without an open transaction nothing is
  logged and error 5 cannot happen.
- `ROLLBACK` restores the entries of the innermost transaction, newest first, and removes them.
  `COMMIT` keeps them for the enclosing transaction; when the outermost transaction commits, the
  log becomes empty.

## End of input

Roll back every transaction that is still open (innermost first, no output). Then output, for
each open account in increasing number, the account number and its balance, and finally the
number of open accounts.

Declare the host functions you use exactly like this:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Examples:

| input | output |
|---|---|
| 1 0 2 0 100 9 0 | 0 0 0 100 0 100 1 |
| 1 1 6 2 1 50 8 9 1 3 1 5 | 0 0 0 0 0 0 2 1 0 1 |
