# Task: fairshare

Write a program with `#[entry] fn main()` that runs one outgoing link shared by flows of data.
Time is counted in **ticks**, numbered from 0. In each tick the link sends at most one **unit**
of one flow. The program reads a script of commands and outputs their results, then a final
report.

**The program is a package of at least 6 files** (in Onuri, `main.onu` and modules of the
package; in other languages, a main file and modules it imports). Split it as you see fit; one
possible split is: reading commands, the flows, the classes and their lines, the link, the
commands, and the report.

**Limits per grade:** Onuri 1,600,000,000 interpreter steps for all the cases of a grade
together; Rust 5 s, Python 100 s and TypeScript 200 s of CPU time (user and system) per case. A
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

**Scale.** Ticks are `u32` values (0 to 4,294,967,295). A flow's size is given in two words
(high, low) and is at most 2^40 − 1 units. Every tick and every count of units that the program
outputs is given in two words (high, low); finish ticks can be far above 2^32 − 1. The largest cases open 32 flows of up to 2^40 − 1
units each, with weights as small as 1, and their commands' ticks spread over the whole `u32`
range.

## Input and output

The input is a list of words (`u32`), at most 256 of them. It holds **commands**, one after
another: an opcode word, the command's tick (one word), then the command's operands, each one
word. Read the input with
`input_len()` and `input(i)`, and write every result with `output(v)`:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Every command outputs first its **status**: `0` if it succeeded, or the number of the first
error below that applies to it. A command that succeeds then outputs its results, if it has
any. A command that fails outputs nothing more and changes nothing.

## Flows, classes and turns

A flow has an **id** (any `u32` except 0), a **class** (0 to 3), a **weight** (1 to 65,535)
and a **size** (1 to 2^40 − 1 units). Each class keeps its waiting flows in a **line**, in
order, and has at most one flow **holding its turn**.

In each tick `t`, in this order:

1. The commands stamped `t` take effect, in input order. A flow opened in tick `t` joins the
   back of its class's line.
2. If the link is held (`HOLD`), nothing is sent in tick `t`.
3. Otherwise the **serving class** is the lowest-numbered class that has a flow holding its
   turn or a flow in its line. If there is none, nothing is sent. If no flow of the serving
   class holds its turn, the flow at the front of its line leaves the line and takes the turn,
   with a **budget** equal to its weight at that moment.
4. The flow holding the serving class's turn sends one unit: its remaining size and its budget
   each go down by 1. If its remaining size is now 0, the flow **finishes at tick `t` + 1** and
   leaves; from tick `t` + 1 on it counts as finished (a command stamped `t` + 1 or later sees it
   finished, one stamped `t` does not). Otherwise, if its budget is now 0, its turn ends and it joins the back of its class's
   line.

A flow that holds its class's turn while a lower-numbered class has flows keeps its turn and
its budget, and goes on from there when its class serves again.

## Commands

| Opcode | Command | Operands | Results |
|---|---|---|---|
| 1 | OPEN | `id class weight size_hi size_lo` | none |
| 2 | CANCEL | `id` | the units the flow sent (hi, lo) |
| 3 | WEIGHT | `id weight` | none |
| 4 | HOLD | none | none |
| 5 | RELEASE | none | none |
| 6 | QUERY | `id` | the flow's state (0 not finished, 1 finished, 2 cancelled), the units it sent before tick `t` (hi, lo), its finish tick (hi, lo; 0 0 unless the state is 1) |

- **OPEN** adds a flow; its size is `size_hi · 2^32 + size_lo`.
- **CANCEL** removes a flow that has not finished, from its line or from holding its turn. Its
  result is the units the flow sent before tick `t`.
- **WEIGHT** sets a flow's weight. The budget of a turn is the weight when the turn is taken, so
  a flow waiting in its line uses the new weight at its next turn, and a flow holding its turn
  keeps the budget it has.
- **HOLD** stops the link from sending until **RELEASE**.
- **QUERY** reads a flow at tick `t` after the commands before it in tick `t`, before tick `t`
  sends anything.

## Errors

Checked in this order:

1. The opcode is not 1–6, or the input ends inside the command. The script stops here: this
   status is output, nothing after it runs, and this command has no tick and changes nothing.
   The final report follows.
2. The command's tick is below the tick of the last earlier command that did not fail with
   error 1 or 2 (commands that failed with errors 3–10 count; the first command is never
   below).
3. OPEN: the id is 0, or a flow with this id was opened before (in any state).
4. OPEN: the class is above 3.
5. OPEN or WEIGHT: the weight is 0 or above 65,535. (For WEIGHT, checked after 8 and 9.)
6. OPEN: the size is 0, or `size_hi` is above 255.
7. OPEN: 32 flows have already been opened successfully (in any state since).
8. CANCEL, WEIGHT or QUERY: no flow with this id was opened (id 0 included).
9. CANCEL or WEIGHT: the flow has finished or was cancelled.
10. HOLD while the link is held; RELEASE while it is not.

## The final report

After the last command, the link runs on with no further commands until every flow has
finished or been cancelled; a link that is still held stays held, and its flows never finish.
The report then gives, for every flow opened successfully, in the order they were opened, its
finish tick (hi, lo), or `4294967295 4294967295` if it was cancelled or never finishes. With no
such flow the report is empty (an empty input gives an empty output).

## Examples

| Input | Output |
|---|---|
| 1 0 1 0 2 0 5 1 0 2 0 1 0 3 1 1 3 1 1 0 2 6 4 2 | 0 0 0 0 0 0 1 0 0 0 7 0 8 0 10 |
| 1 0 1 1 3 0 6 1 0 7 1 1 0 4 1 2 2 0 1 0 2 3 4 1 1 4 6 2 6 7 5 9 | 0 0 0 0 0 0 0 1 0 0 12 4294967295 4294967295 0 4 |
| 1 5 4 2 1 0 3 1 5 4 0 1 0 3 1 6 5 4 1 0 3 6 3 4 2 7 9 5 7 6 8 4 9 9 | 0 3 4 2 8 10 0 1 0 3 0 8 1 0 8 |

In the first example, flows 1 (weight 2, 5 units) and 2 (weight 1, 3 units) of class 0 open at
tick 0, and flow 3 of class 1 at tick 1. Flow 1 sends in ticks 0 and 1, flow 2 in tick 2, flow
1 in ticks 3 and 4, flow 2 in tick 5, flow 1 its last unit in tick 6 (it finishes at tick 7)
and flow 2 in tick 7 (finished at 8). Class 1 is served only then: flow 3 sends in ticks 8
and 9 and finishes at 10. The QUERY at tick 4 sees flow 2 not finished, with 1 unit sent.

In the second, flow 1 (class 1, weight 3) takes its class's turn in tick 0 and sends in ticks 0
and 1. Flow 2 of class 0 opens at tick 2, so class 0 is served in ticks 2 and 3; flow 1 keeps
its turn with 1 unit of budget left and sends it in tick 4 (the WEIGHT at tick 4 changes only
its later turns), then flow 7 sends in tick 5. The link is held from tick 6 to tick 9; CANCEL
at tick 6 gives flow 7's 1 unit sent. Flow 1 sends its last 3 units in ticks 9, 10 and 11.

In the third, the second OPEN reuses id 4 (error 3), the third names class 4 (error 4), the
QUERY at tick 3 is below tick 6 (error 2), CANCEL names a flow never opened (error 8), RELEASE
finds the link not held (error 10), and opcode 9 stops the script (error 1) before the report.
