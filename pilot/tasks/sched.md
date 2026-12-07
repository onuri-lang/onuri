# Task: sched

Write a program with `#[entry] fn main()` that simulates a scheduler on one CPU: up to 8
tasks with priorities take turns on the CPU, sleep, take mutexes (with priority
inheritance), wait on counting semaphores and share the CPU in time slices. The program reads
a script of commands and logs every scheduling event as one word.

**The program is a package of at least 4 files** (in Onuri, `main.onu` and modules of the
package; in other languages, a main file and modules it imports). Split it as you see fit;
one possible split is: reading commands, the tasks and the ready line, mutexes and
semaphores, the log, the commands.

**Limits per grade:** Onuri 1,600,000,000 interpreter steps for all the cases of a grade
together; Rust 5 s, Python 50 s and TypeScript 200 s of CPU time (user and system) per case. A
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

The input is a list of words (`u32`), at most 150 of them. It holds **commands**, one after
another: an opcode word, then the command's operands. Read the input with `input_len()` and
`input(i)`, and write every result with `output(v)`:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Every command outputs first its **status**: `0` if it succeeded, or a code below. A command
that succeeds then outputs its **log**: the number of log words, then the words, in the order
the events happen (below). Then it outputs its results, if it has any (only `STAT`). A command
that fails changes nothing and outputs nothing more, except that `LOCK` with status 11
outputs the cycle (below) and counts in the totals.

## Tasks

There are 8 task numbers, `1` to `8`. A task is **free** until it is spawned (`SPAWN`) and
again after it exits (`EXIT`); a task that is not free is **live**. A live task is in one of
these states:

- **running**: it has the CPU. At most one task runs; when none does, the CPU is **idle**.
- **ready**: it waits for the CPU, in the **ready line** (below).
- **sleeping**: it waits for a tick (`SLEEP`).
- **waiting** for a mutex (`LOCK`) or for a semaphore (`DOWN`).

`YIELD`, `SLEEP`, `LOCK`, `UNLOCK`, `DOWN` and `EXIT` are done by the running task (status 5
if the CPU is idle). `SPAWN`, `TICK`, `SEM`, `UP`, `PRIO` and `STAT` come from outside and
work whatever runs.

Each task has a **base priority** from 0 to 7 (7 is the most urgent), given at `SPAWN` and
changed by `PRIO`. Its **effective priority** is the largest of its base priority and the
effective priorities of all the tasks that wait for a mutex it holds. Since it is the
waiters' *effective* priorities that count, priority passes along chains of waiting: a task
holding a mutex that a waiting task wants, whose own mutex an urgent task wants, runs at
least at the urgent task's priority, however long the chain. Effective priorities are computed afresh whenever the tasks' states
change, so they also go down again when a mutex is let go, one mutex at a time.

### The ready line

The ready tasks are ordered by effective priority (highest first), then by **place**. A task
that goes to the **back** of the line gets a place after every other ready task; one that goes
to the **front** gets a place before every other. A task keeps its place while it is ready,
even when its effective priority changes. Tasks go:

- to the **back**: when spawned, when woken (from sleep, a mutex or a semaphore), when they
  `YIELD`, and when their time slice ends (below);
- to the **front**: when they are **preempted** (below).

### Steps

Every command is one **step**, except `TICK k`, which is `k` steps (one per tick). A step
does its own work (the command, or the tick), then ends in this order:

1. **Priorities.** For each live task in order of task number whose effective priority is
   not the one last logged for it, log `400 + 10·t + p` (`t` the task, `p` its new effective
   priority). A task spawned with base priority `p` starts with `p` as its last logged one,
   without a log word.
2. **Dispatch.** Let `h` be the first task in the ready line.
   - If the CPU is idle and there is an `h`, `h` starts running.
   - If the CPU is idle and the line is empty, nothing runs; if a task was running when the
     step began, log `500`.
   - If task `r` runs and `h`'s effective priority is greater than `r`'s, `r` is
     **preempted**: it goes to the front of the line, and `h` starts running.
   - If task `r` runs, the step is a tick, `r` has used up its **time slice** (it has run at
     least 4 ticks since it last started running) and `h`'s effective priority equals `r`'s,
     `r` goes to the back of the line and `h` starts running.
   - Otherwise nothing changes.

A task that **starts running** leaves the ready line and logs `100 + t`. Its time slice
starts afresh: from then on, every tick that begins with it running counts as one tick run.

The other log words: `200 + t` when task `t` is **woken** (it goes to the back of the line),
and `300 + 10·t + x` when the running task `t` starts to **wait**: `x` is the mutex `m` (1–4)
or `4 + s` for semaphore `s` (so 5–8). A task that waits, sleeps, yields or exits leaves the
CPU at once; the dispatch of the same step picks the next one.

## Mutexes and semaphores

There are 4 mutexes, `1` to `4`, all free at the start. A mutex is free or held by one task,
its **owner**.

- **LOCK m** by the running task `r`: if `m` is free, `r` holds it and goes on running. If
  task `o` holds it, `r` waits for it, unless that would close a cycle: start from `o`; while
  the task reached waits for a mutex, go on to that mutex's owner. If this reaches `r`, the
  lock is a **deadlock** and is refused: the status is 11, followed by the length of the cycle
  and its tasks, `r` first, then `o`, then the owners in the order they were reached. `r`
  keeps running and nothing else changes.
- **UNLOCK m**: the owner lets `m` go. If tasks wait for `m`, the one with the highest
  effective priority (among equals, the one that started waiting first) becomes its owner and
  is woken; otherwise `m` is free.
- **EXIT**: the running task becomes free. It lets go of every mutex it holds, in order of
  mutex number, each as `UNLOCK` does.

There are 4 semaphores, `1` to `4`. A semaphore exists once `SEM` has created it, with a
count from 0 to 15.

- **DOWN s** by the running task: if the count is above 0, it goes down by 1 and the task goes
  on running; otherwise the task waits for `s`.
- **UP s**: if tasks wait for `s`, the one with the highest effective priority (among equals,
  the one that started waiting first) is woken and takes the unit (the count does not
  change); otherwise the count goes up by 1.

A task that waits for a semaphore still inherits priority through the mutexes it holds.
Semaphores themselves pass on no priority.

## Status codes

| Code | Name | Meaning |
|---|---|---|
| 1 | BAD_TASK | a task number is not 1–8 |
| 2 | LIVE | `SPAWN` of a live task |
| 3 | NOT_LIVE | `PRIO` of a free task |
| 4 | BAD_ARG | an operand out of range |
| 5 | IDLE | the command needs a running task and the CPU is idle |
| 6 | NO_SEM | the semaphore does not exist |
| 7 | SEM_EXISTS | `SEM` of a semaphore that exists |
| 8 | RELOCK | `LOCK` of a mutex the running task holds |
| 9 | NOT_OWNER | `UNLOCK` of a mutex the running task does not hold |
| 10 | OVERFLOW | `UP` of a semaphore at 15 that no task waits for |
| 11 | DEADLOCK | `LOCK` that would close a cycle (see above) |
| 12 | TRUNCATED | the input ends before the command's last operand |
| 13 | BAD_OPCODE | an opcode that is not 1–12 |

Each command checks its errors **in the order listed for it** and reports the first one that
applies. Statuses 12 and 13 **stop** the program: no later word is read, and the program goes
on with "At the end" below. A command is read whole before it is checked: an unknown opcode
is 13, and a command whose operands do not all fit in the input is 12, before any check in
its row.

## Commands

| Opcode | Command | Operands | Checks, in order | Results |
|---|---|---|---|---|
| 1 | SPAWN | `t p` | 1; 4 if `p` > 7; 2 | — |
| 2 | YIELD | — | 5 | — |
| 3 | SLEEP | `k` | 5; 4 if `k` is not 1–50 | — |
| 4 | TICK | `k` | 4 if `k` is not 1–50 | — |
| 5 | LOCK | `m` | 5; 4 if `m` is not 1–4; 8; 11 | — |
| 6 | UNLOCK | `m` | 5; 4 if `m` is not 1–4; 9 | — |
| 7 | SEM | `s n` | 4 if `s` is not 1–4 or `n` > 15; 7 | — |
| 8 | DOWN | `s` | 5; 4 if `s` is not 1–4; 6 | — |
| 9 | UP | `s` | 4 if `s` is not 1–4; 6; 10 | — |
| 10 | EXIT | — | 5 | — |
| 11 | PRIO | `t p` | 1; 4 if `p` > 7; 3 | — |
| 12 | STAT | `t` | 1 | four words: the state, the base priority, the effective priority, the mutexes held |

Details:

- **SPAWN** `t p` makes task `t` live with base priority `p`, at the back of the line.
- **YIELD**: the running task goes to the back of the line (and may start running again at
  once, logging `100 + t`, if it is still first).
- **SLEEP** `k`: the running task sleeps until the clock reaches the current time plus `k`.
- **TICK** `k` runs `k` ticks. The clock starts at 0. In one tick: the clock goes up by 1; if a
  task is running, it has run one more tick; then every sleeping task whose time has come is
  woken, in order of task number; then the step ends as above.
- **PRIO** `t p` sets the base priority of a live task `t` to `p`.
- **STAT** `t` gives the state of task `t` (0 free, 1 ready, 2 running, 3 sleeping, 4 waiting
  for a mutex, 5 waiting for a semaphore), its base and effective priorities, and the mutexes
  it holds as a bit set (bit `m - 1` for mutex `m`). For a free task all four are 0. Its log
  is always empty.

## At the end

After the last command, or after a command that stops the program, the program outputs eight
words:

1. the number of times a task started running (`100 + t` words logged);
2. the number of effective priority changes logged (`400 + …` words);
3. the number of deadlocks refused;
4. the clock;
5. to 8. the owner of each mutex 1 to 4 (0 if free).

## Examples

| Input | Output |
|---|---|
| 1 1 1 5 1 1 2 4 1 3 6 5 1 12 1 6 1 12 3 6 1 10 10 10 | 0 1 101 0 0 0 1 102 0 1 103 0 3 331 416 101 0 0 2 1 6 1 0 3 203 411 103 0 0 2 6 6 1 0 0 0 1 102 0 1 101 0 1 500 7 2 0 0 0 0 0 0 |
| 1 1 2 1 2 2 1 3 2 1 4 5 3 4 2 4 9 10 4 8 | 0 1 101 0 0 0 0 0 1 104 0 1 101 0 1 102 0 2 204 104 0 1 102 0 2 103 101 8 0 0 17 0 0 0 0 |
| 7 1 0 1 1 3 5 1 1 2 4 5 2 5 1 5 2 6 1 8 1 1 3 4 8 1 9 1 12 3 99 | 0 0 0 1 101 0 0 0 1 102 0 0 0 3 321 414 101 11 2 1 2 0 3 202 413 102 0 2 325 101 0 1 103 0 2 335 101 0 2 202 102 0 0 5 4 4 0 13 8 2 1 0 2 2 0 0 |

In the first example, task 1 (priority 1) holds mutex 1 when task 3 (priority 6) asks for
it: 3 waits (`331`), 1 now runs at 6 (`416`), ahead of task 2 (priority 4). When 1 lets the
mutex go, 3 is woken and takes it (`203`), 1 is back at 1 (`411`) and is preempted by 3
(`103`). In the second, task 1 is preempted by 4 and goes to the front, so it runs again
before 2 and 3 when 4 sleeps; it then yields to the back. At the end, 2 and 3 each run 4
ticks before the slice passes the CPU on. In the third, task 1 may not wait for mutex 2:
2 holds it and waits for mutex 1, which 1 holds (`11 2 1 2`).

Your program is graded on these examples and on hidden cases that cover every command, every
status code and the limits above.
