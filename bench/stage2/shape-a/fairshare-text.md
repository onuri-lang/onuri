# Task: fairshare

Write a program with `#[entry] fn main()` that runs one outgoing link shared by flows of data.
Time is counted in **ticks**, numbered from 0. In each tick the link sends at most one **unit**
of one flow. The program reads a script of commands and outputs their results, then a final
report.

**The program is a package of at least 4 files** (in Onuri, `main.onu` and modules of the
package; in other languages, a main file and modules it imports). Split it as you see fit; one
possible split is: reading commands, flows and classes, the link, the commands and the report.

**Limits per grade:** (the shared ADR-0054 paragraph, with this task's measured native limits.)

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

(At least 3, from `print_visible`, all small; written by the reference authors.)
