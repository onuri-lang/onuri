# Task: regex

Write a program with `#[entry] fn main()` that implements a regular-expression engine over
bytes: a parser that reports syntax errors at their position, and a backtracking matcher with
leftmost-first priority, capture groups and a step budget. The input gives one pattern and
several subjects; the program outputs, for each subject, whether and where the pattern
matches.

**The program is a package of at least 4 files** (in Onuri, `main.onu` and modules of the
package; in other languages, a main file and modules it imports). Split it as you see fit;
one possible split is: reading the input, the parser, byte classes, the matcher, captures.

**Write the engine yourself.** Using a regular-expression library (Python `re`, JavaScript
`RegExp`, a Rust crate, or any other) is not allowed. The rules below also differ from every
such library in many details (captures in repeats, empty iterations, backreferences to unset
groups, `$`, `.`, `]` in classes, `{,n}`, the step budget), so one would give wrong answers.

**Limits per grade:** Onuri 1,600,000,000 interpreter steps for all the cases of a grade
together; Rust 2 s, Python 50 s and TypeScript 500 s of CPU time (user and system) per case. A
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

Read the input with `input_len()` and `input(i)`, write every result with `output(v)`.

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

The input is a list of words (`u32`), at most 200 of them:

```
P  p0 … p(P-1)  B  N  L1 s… L2 s… … LN s…
```

- `P` is the pattern's length (0 to 40), then its `P` bytes.
- `B` is the **step budget** (1 to 1000) of each search (see "Steps" below).
- `N` is the number of subjects (1 to 8). Each subject is its length `L` (0 to 32), then its
  `L` bytes.
- Every byte is a word from 0 to 255. The input is always well formed and within these limits.

The output is:

- If the pattern has a syntax error: two words, the **error code** and the **position** (the
  index of a byte in the pattern, from 0) given below for that error. Nothing else; the
  subjects are not searched.
- Otherwise: `0`, then `G`, the number of capture groups of the pattern, then for each
  subject in order its result:
  - `0` if the pattern does not match the subject;
  - `1 start end`, then two words for each group 1 to `G`: its capture `start end`, or
    `4294967295 4294967295` if the group is **unset**. Spans are byte offsets into the
    subject, `start` included, `end` excluded (`start = end` for an empty match);
  - `2` if the search ran out of steps (exceeded its budget) before it found a match or
    finished.

## The pattern

Bytes `( ) | * + ? { [ . ^ $ \` are special outside a class; every other byte (including `]`,
`}`, `-` and bytes 128–255) matches itself.

| Syntax | Meaning |
|---|---|
| `x` | a byte that is not special: matches that byte |
| `.` | any byte (all 256, newline included) |
| `[…]`, `[^…]` | a class: one byte that is in the set (`[^…]`: that is not in it) |
| `\d \w \s` | a digit `0-9`; a word byte `A-Z a-z 0-9 _`; a space byte (9 to 13, and 32) |
| `\D \W \S` | any byte not in the set above |
| `\n \t \r` | bytes 10, 9, 13 |
| `\` + a byte that is not a letter or digit (A-Z a-z 0-9; bytes 128–255 are never letters) | that byte itself (`\.`, `\\`, `\[`, `\(`, …) |
| `^` | the start of the subject (position 0 only) |
| `$` | the end of the subject (position `L` only; never before a final newline) |
| `\b` / `\B` | a word boundary / not one: whether the bytes before and after the position differ in being word bytes (outside the subject counts as not a word byte) |
| `\1` … `\9` | a backreference: the bytes the group last captured, again |
| `(…)` | a capture group; groups are numbered 1, 2, … by the order of their `(` |
| `(?:…)` | a group that does not capture |
| `x*` `x+` `x?` | 0 or more, 1 or more, 0 or 1 of `x` |
| `x{m}` `x{m,}` `x{m,n}` | exactly `m`; at least `m`; `m` to `n` of `x` |
| a quantifier + `?` | the same, lazy (`x*?`, `x{2,5}?`, …) |

Details:

- **Alternation** `a|b` tries `a` first, then `b`. An alternative may be empty (`a|`,
  `(|b)`). `|` binds loosest: `ab|cd` is `ab` or `cd`.
- A **quantifier** (`* + ? {…}`) applies to the item just before it: a byte, `.`, a class, a
  class escape, a backreference or a group. It cannot follow an assertion (`^ $ \b \B`),
  another quantifier, or nothing (the start of the pattern, `(`, `(?:` or `|`). One `?`
  directly after a quantifier makes it lazy; anything after that is a new item.
- `{` always starts a quantifier, written exactly `{m}`, `{m,}` or `{m,n}` where `m` and `n`
  are 1 to 3 decimal digits with a value from 0 to 255 (no spaces, no `{,n}`).
- **Classes.** After `[` and an optional `^`, a `]` is a literal if it comes first; the next
  `]` closes the class. Inside a class only `\` and `]` are special. An item is a byte, `\`
  plus a byte that is not a letter or digit (that byte), `\n \t \r`, or a class escape
  `\d \D \w \W \s \S` (adds its set). A **range** `x-y` is formed when an item that is a
  single byte is followed by `-` and then by a byte other than `]`: the item after the `-` is
  read and must be a single byte `y` with `x ≤ y`. A `-` that does not form a range is a
  literal (`[-a]`, `[a-]`, and `[a-c-e]` holds `a b c - e`).
- A **backreference** `\k` must come after the `)` of group `k`.
- At most 9 capture groups.

## Syntax errors

The parser reads the pattern once, left to right, and reports the **first** error it meets.

| Code | Name | When | Position |
|---|---|---|---|
| 1 | UNMATCHED_PAREN | a `)` with no open group | the `)` |
| 2 | UNCLOSED_GROUP | the pattern ends inside a group | the `(` of the innermost open group |
| 3 | NOTHING_TO_REPEAT | a quantifier byte (`* + ? {`) where no quantifier may stand (see above) | that byte |
| 4 | BAD_REPEAT | `{` not followed by `m}`, `m,}` or `m,n}` as above, or a number above 255 | the `{` |
| 5 | REPEAT_ORDER | `{m,n}` with `m > n` | the `{` |
| 6 | UNCLOSED_CLASS | the pattern ends inside a class | the `[` |
| 7 | BAD_RANGE | a range whose end is not a single byte (`[a-\d]`), or `x > y` | the range's first item |
| 8 | BAD_ESCAPE | `\` as the last byte, or `\` + a letter or digit (A-Z a-z 0-9; bytes 128–255 are never letters) not listed above (in a class, the listed ones are only `d D w W s S n t r`) | the `\` |
| 9 | BAD_BACKREF | `\k` before the `)` of group `k` | the `\` |
| 10 | TOO_MANY_GROUPS | a 10th capture group | its `(` |
| 11 | BAD_GROUP | `(?` not followed by `:` | the `(` |

A quantifier's errors are found in this order: 3 (when its first byte is met), then 4, then
5. A class is read to its closing `]`, so errors inside it come before error 6, and the
second item of a range is read before the range is checked (`[a-\q]` is error 8). Error 2 is
found when the pattern ends, error 1 when the `)` is met. If the pattern ends inside a class,
an escape or a quantifier, that error (6, 8 or 4) is reported, not 2.

## Matching

The search for one subject tries the start positions `0, 1, …, L` in order. At each start it
explores the ways the pattern can match there, **in priority order**, one at a time, and
stops at the first way that reaches the end of the pattern: that is the match (leftmost
first, not longest). If no way works at any start, there is no match. Priority order:

- A sequence matches its items left to right; on failure it backtracks into earlier items.
- An alternation tries its alternatives left to right.
- A greedy quantifier tries one more iteration before stopping; a lazy one tries stopping
  first. Before `x` has matched `m` times (the minimum: `*` and `?` have 0, `+` has 1) there
  is no choice; after `n` times (`?` has 1; `*`, `+` and `{m,}` have no maximum) there is no
  further iteration.
- **Empty iterations.** An iteration of `x` beyond the first `m` that ends where it began
  (matched no byte) fails, and the search backtracks into it as for any failure. Iterations
  up to the minimum may be empty. So `(a*)*` never loops.
- A backreference matches the exact bytes of the group's capture (an empty capture matches
  empty). A backreference to an unset group **fails**.

**Captures.** When a group finishes matching, its capture becomes the span it matched (for a
group in a repeat, the span of that iteration). Backtracking undoes captures made on the
abandoned path. **Each time an iteration of a quantified item begins, every capture group
inside that item becomes unset.** So a group in a repeat shows its last iteration only, and
is unset when the last iteration did not go through it: `(?:(a)|b)+` on `ab` leaves group 1
unset. A group that never took part in the match is unset.

## Steps

The search of one subject counts **steps**, over all its start positions together. One step
is each of:

- an attempt to match one byte item (a byte, `.`, a class, a class escape) at a position,
  whether it succeeds or not, also at the end of the subject;
- an attempt to match an assertion (`^ $ \b \B`) or a backreference, whether it succeeds or
  not;
- the beginning of an iteration of a quantified item (when a quantifier goes into `x` once
  more, the iterations up to the minimum included), whether or not the iteration then
  matches. A quantifier that has reached its maximum begins no iteration.

Nothing else is a step: groups, alternation, stopping a quantifier, and moving to the next
start position cost nothing. The search makes at most `B` steps; when it is about to make
step `B + 1` it stops, and the result for the subject is `2`. The search must explore
exactly as described: no shortcut that skips an attempt (such as giving up early because the
rest of the subject is too short, or memoizing failures), since that changes the count.
One path of the search can be up to `B` steps long, so a recursive matcher may nest about
that deep.

For example, `a*b` on `aaab` takes 9 steps: 4 iterations begin, 4 attempts of `a` (the last
fails at position 3), then 1 attempt of `b`. With `B = 9` the result is `1 0 4`; with `B = 8`
it is `2`.

## Examples

Every row shows the input words, then the expected output.

| Input | Output |
|---|---|
| 4 97 124 97 98 100 3 2 97 98 3 120 97 98 1 98 | 0 0 1 0 1 1 1 2 0 |
| 10 40 63 58 40 97 41 124 98 41 43 100 2 2 97 98 2 98 97 | 0 1 1 0 2 4294967295 4294967295 1 0 2 1 2 |
| 6 40 97 42 41 42 98 1000 2 3 97 97 98 1 99 | 0 1 1 0 3 0 2 0 |
| 6 120 123 51 44 50 125 50 1 3 120 120 120 | 5 1 |
| 6 40 97 43 41 43 36 40 1 8 97 97 97 97 97 97 97 98 | 0 1 2 |

1. Pattern `a|ab`, subjects `ab`, `xab`, `b`: `a` is tried first and matches, so the match is
   `0 1`, not the longer `0 2`; in `xab` the first start that matches is 1; `b` has no match.
2. Pattern `(?:(a)|b)+`, subjects `ab` and `ba`: on `ab` the last iteration matched `b`, so
   group 1 is unset; on `ba` it is `1 2`.
3. Pattern `(a*)*b`, subjects `aab` and `c`: on `aab` the second iteration of `(a*)` would
   be empty, so it fails and group 1 keeps `0 2` from the first; `c` has no match.
4. Pattern `x{3,2}`: error 5 (REPEAT_ORDER) at position 1, the `{`.
5. Pattern `(a+)+$` with budget 40 on `aaaaaaab`: the search runs out of steps.

Your program is graded on these examples and on hidden cases that cover every syntax rule,
every error code, the matching rules, the step count and the limits above.
