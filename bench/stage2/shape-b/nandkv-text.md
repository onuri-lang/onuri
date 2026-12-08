# Task: nandkv

Write a program with `#[entry] fn main()` that keeps a key-value store on a simulated flash
chip. The input is a script of commands; for each command the program decides what to do on
the chip and reports it. Any report that meets every rule below is accepted: the rules say
what must hold, not how to achieve it.

**The program is a package of at least 6 files** (in Onuri, `main.onu` and modules of the
package; in other languages, a main file and modules it imports). Split it as you see fit; one
possible split is: reading commands, the store's contents, the chip, choosing what to do on the
chip, writing the output.

**Limits per grade:** (the shared ADR-0054 paragraph, with this task's measured native limits.)

## Input and output

The input is a list of at most 128 words (`u32`), and the output a list of at most 256 words.
Read the input with `input_len()` and `input(i)`, and write every output word with `output(v)`:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

## The chip

The input starts with four words:

- `P`: the chip has **pages** 0 to `P` − 1, 3 ≤ `P` ≤ 5;
- `S`: each page has **slots** 0 to `S` − 1, 2 ≤ `S` ≤ 4. Slot `j` of page `p` has the
  **address** `p·S + j`;
- `W`: the largest allowed **wear gap**, 1 ≤ `W` ≤ 3;
- `M`: the most **chip actions** one command may use, 1 ≤ `M` ≤ 8.

A slot is **empty** or holds one **record**. At the start every slot is empty and every page's
**erase count** is 0. A page is written in order: the only slot of a page that may be written is
its first empty slot, and only if every slot after it is empty too (so a page fills from slot 0
up). There are two chip actions:

- **MOVE** `a b`: copies the record in slot `a` into slot `b`. Slot `a` must hold a record, and
  `b` must be the slot its page may write next. Slot `a` keeps its record.
- **ERASE** `p`: makes every slot of page `p` empty and adds 1 to its erase count.

The **wear gap** is the largest erase count minus the smallest, over all pages.

## The store

The rest of the input is commands, one after another: an opcode word and its operands. Command
`i` (counting from 1) has the **number** `i`.

| Opcode | Command | Operands |
|---|---|---|
| 1 | PUT | `key value` |
| 2 | DEL | `key` |
| 3 | GET | `key` |
| 4 | SNAP | none |
| 5 | FREE | `s` |
| 6 | READ | `s key` |

The store maps keys to values (any `u32`). PUT sets a key's value; DEL removes the key (a DEL of
a key that is not in the store changes nothing). SNAP takes a **snapshot**: a copy of the store as
it is now. Snapshots are numbered 1, 2, … in the order of the SNAP commands. FREE releases
snapshot `s`. A snapshot is **live** from its SNAP until its FREE.

**Records.** A PUT's record is a **value record**: its key, its value and the PUT's number. A
DEL's record is a **delete record**: its key and the DEL's number. A record's number tells it
apart from every other record; its copies have the same number. The **version** of a key in the
store, or in a snapshot, is the number of the PUT that set its value there.

**Every input is well formed:** FREE and READ name a live snapshot, at most 4 snapshots are live
at once, and the input ends after a whole command. **Every input has at least one valid output.**

## The output

For every command, in order, the program outputs:

1. `A`, the number of chip actions it does first (0 ≤ `A` ≤ `M`), then those actions: a MOVE is
   the three words `1 a b`, an ERASE the two words `2 p`;
2. the command's result:
   - PUT: the address of the slot where its value record is written;
   - DEL: the address of the slot where its delete record is written, or `4294967295` if it
     writes none. For a DEL of a key that is not in the store, either is accepted: `4294967295`,
     or a delete record written like any other;
   - GET: the address of a slot holding the key's current version, or `4294967295` if the key is
     not in the store;
   - SNAP, FREE: nothing;
   - READ: the address of a slot holding the key's version in snapshot `s`, or `4294967295` if the
     key is not in that snapshot.

A PUT or DEL writes its record into its result slot after the command's actions; that slot must
be one its page may write next. The output has at most 256 words, and at most `(N − 4)·(3·M + 2)`
words, where `N` is the input's length.

## The rules that must always hold

After **every chip action**, and again at the end of every command (after its write, if any),
all of these hold, where "the store" and "the snapshots" refer to their state before the command
during its actions, and after it at its end:

1. **The chip shows the store.** For every key that a PUT or DEL before this command has named
   (at the end of the command, this command's PUT or DEL too), look at the records of that key on
   the chip, and take the one with the largest number:
   - if the key is in the store, that record exists and is the value record of its version;
   - if the key is not in the store, there is no record of the key on the chip, or that record is
     a delete record.
2. **The chip keeps the snapshots.** For every live snapshot and every key in it, some slot holds
   the value record of the key's version in that snapshot.
3. **Wear.** The wear gap is at most `W`.

A GET or READ answers from the chip as it is after the command's actions.

## Examples

(At least 3, from `print_visible`, all small; written by the reference authors.)
