# Task: kvlog

Write a program with `#[entry] fn main()` that runs a log-structured key-value store on a
simulated flash device. Every change is a record with an exact byte layout and a CRC-32,
appended to a segment of the device; compaction copies the records still needed and erases
old segments; and the store can crash part-way through any write and rebuild itself from the
device's bytes alone. The program reads a script of commands and outputs their results.

**The program is a package of at least 6 files** (in Onuri, `main.onu` and modules of the
package; in other languages, a main file and modules it imports). Split it as you see fit;
one possible split is: reading commands, CRC-32 and byte encoding, the device (bytes, write
budget), segments and records, the index, compaction, recovery, the commands.

**Time limit per case:** Onuri 600,000,000 interpreter steps; Rust 1 s; Python 4 s;
TypeScript 3 s. The largest cases run 10,000 generated commands (`GEN`).

## Input and output

The input is a list of words (`u32`), at most 250 of them. It holds **commands**, one after
another: an opcode word, then the command's operands. Read the input with `input_len()` and
`input(i)`, and write every result with `output(v)`:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Every command outputs first its **status**: `0` if it succeeded, or a code below. A command
that succeeds then outputs its results, if it has any. A command that fails outputs nothing
more, except a failed `BATCH` (below).

## The device

`FORMAT n cap` makes a new device of `n` **segments** of 512 bytes, numbered `0` to `n - 1`
(byte `a` of the device is byte `a mod 512` of segment `a / 512`), with every byte `0xFF`.
Segment 0 holds the superblock; segments 1 to `n - 1` are **log segments**.

All numbers are stored **little-endian** (`u16`: 2 bytes, `u32`: 4 bytes, low byte first).
**CRC-32** is the common one (zlib, PNG): reflected polynomial `0xEDB88320`, initial value
`0xFFFFFFFF`, result XORed with `0xFFFFFFFF`; the CRC-32 of the 9 ASCII bytes `123456789` is
`0xCBF43926`.

The store changes the device only by **writing** bytes and **erasing** a segment (setting its
512 bytes to `0xFF`). A write of several bytes writes them one at a time, in increasing
address order. Creating the device in `FORMAT` is not a write.

### The superblock

Segment 0 has two superblock **slots** of 16 bytes, at bytes 0 and 256:

| Bytes | Field |
|---|---|
| 0–3 | `0x4B 0x56 0x4C 0x47` (`KVLG`) |
| 4 | the format version, `2` |
| 5 | `n`, the number of segments |
| 6–7 | `u16` the capacity |
| 8–11 | `u32` the generation |
| 12–15 | `u32` the CRC-32 of bytes 0–11 |

A superblock of generation `g` is written to slot `(g - 1) mod 2` (generation 1 to slot 0,
2 to slot 1, 3 to slot 0, …). A slot is **valid** if its magic bytes, version `2`, `n` (equal
to the device's), capacity (1–4096) and CRC are right.

### Log segments

A log segment starts with a 12-byte **header**; it is **in use** if the header is valid and
**free** otherwise:

| Bytes | Field |
|---|---|
| 0–1 | `0x53 0x47` (`SG`) |
| 2–3 | `u16` the segment's own number |
| 4–7 | `u32` the **segment sequence** |
| 8–11 | `u32` the CRC-32 of bytes 0–7 |

A header is valid if the magic bytes, the number (equal to the segment's) and the CRC are
right. Records follow the header, from byte 12 on, one after another with no gaps.

At most one segment in use is **active**: new records are appended there, at its **write
pointer** (a byte offset in the segment). The others in use are **sealed**. To **open** a
segment, the store takes the free segment with the lowest number, writes its header with the
next segment sequence (then adds 1 to it), and makes it active with write pointer 12; the
segment that was active, if any, is sealed (the rest of it stays erased).

### Records

| Bytes | Field |
|---|---|
| 0 | the type: `1` PUT, `2` DEL, `3` COMMIT |
| 1 | `L`, the value length: 0–32 for PUT, 0 for DEL and COMMIT |
| 2–3 | `u16` the batch number: 0 for a record outside a batch |
| 4–7 | `u32` the key (for COMMIT: the number of records in its batch) |
| 8–11 | `u32` the **record sequence** |
| 12 … | the `L` value bytes, then zero bytes up to a multiple of 4 |
| last 4 | `u32` the CRC-32 of every byte of the record before it |

So a record takes `12 + 4·ceil(L/4) + 4` bytes. The value of `PUT key L w` is `L` bytes:
byte `i` is byte `i mod 4` of `w` (the low byte is byte 0); for `L = 6` and
`w = 0x11223344` they are `44 33 22 11 44 33`.

To **append** a record, the store writes it at the active segment's write pointer and moves
the pointer past it. If there is no active segment, or the record does not fit before the
segment's end (byte 512), the store first opens a segment.

Every new record gets the next record sequence (then 1 is added). Copies made by compaction
keep their sequence.

## The store

The store keeps, for every key it knows, an **entry**: the key's latest record (where it is
and its sequence). A key whose entry is a PUT is **live**; a key whose entry is a DEL has a
**tombstone**. A write may not make the live keys more than the **capacity** (in the
superblock). They can already be more after a `RECOVER` that read an older superblock (the
newer slot damaged); then no new key can be added until they are fewer than the capacity.

The store is **up** after a `FORMAT` or `RECOVER` that succeeded, and **down** after a
command that crashed and after a `RECOVER` that failed. Its counters: the next record
sequence, the next segment sequence and the next batch number (each starts at 1 after
`FORMAT`), the generation, and the number of compactions (0 after `FORMAT` and `RECOVER`).

### Writing

`PUT`, `DEL` and `BATCH`, once they have passed their other checks, first **compact**: while
fewer than 2 log segments are free and there is a **victim** (below), the store compacts it.
Then the command's records **fit** if they fit in the active segment after its write pointer,
or if at least 2 log segments are free; otherwise the status is NOSPACE (8) and nothing more
is written. (So user records never take the last free segment; compaction may.)

`PUT` appends one PUT record, `DEL` one DEL record; the key's entry becomes the new record.

**Batches.** `BATCH` writes all of its records and then a COMMIT record **in one segment**: if
they do not all fit in the active segment, the store opens a segment first. Every record of
the batch, and the COMMIT, carries the batch number (then 1 is added to it; after 65535 comes
1); the COMMIT's key field is the number of records in the batch. The sub-operations apply in
order: a later one on the same key wins.

### Compaction

A record in a sealed segment is **live** if it is the entry of its key and either it is a PUT,
or it is a DEL and some **other** segment in use holds a counted PUT or DEL record of the same
key (see "Recovery" for counted; every record written while the store is up is counted). Every
other record (a COMMIT, an overwritten record, a DEL nothing older needs, a record recovery
did not count) is dead.

A **candidate** is a sealed segment with at least one dead record. Candidates are ordered by
their **live bytes** (the sizes of their live records added up), fewest first, then by
segment sequence, lowest first. The **victim** is the first candidate that the store can
compact: it has no live bytes (so nothing to copy: it can always be compacted, even with no
active segment and no free one), its live bytes fit in the active segment after the write
pointer, or a log segment is free.

To compact a victim, the store appends a copy of each of its live records, in their order in
the victim: the same bytes, but with the batch number set to 0 and so a new CRC. The key's
entry becomes the copy. Then it erases the victim; for each DEL record of the victim that was
its key's entry but dead, it removes that entry (the key is no longer known at all); and it
counts one compaction.

## Crashes

`CRASH b` gives the device a **write budget** of `b` units: each byte written and each segment
erased spends one unit. A write or erase that finds the budget spent does not happen: the
command that tried it **crashes**. It stops at once with status CRASHED (9), keeping what it
already wrote; the store goes down, forgets everything it held in memory, and the budget is
gone. A later `CRASH` replaces a budget that has not run out. Commands that do not write never
crash.

## Recovery

`RECOVER` rebuilds the store from the device, whether the store is up or down:

1. **Superblock.** Of the valid slots, the one with the higher generation (slot 0 if they are
   equal). If neither is valid, the status is CORRUPT (10) and the store is down. The
   capacity and the generation come from it.
2. **Erase.** Every log segment, in order of number, whose header is not valid but which has a
   byte that is not `0xFF`, is erased (these erases can crash).
3. **Scan.** In each segment in use, records are read from byte 12. At each position: if every
   byte from there to the segment's end is `0xFF`, the segment's log **ends cleanly** there.
   Otherwise the record there is **valid** if its type is 1–3, its `L` is 0–32 (0 unless a
   PUT), it fits before the segment's end, and its CRC is right; the scan goes on after it. At
   the first record that is not valid, the segment's log **ends torn**: nothing after it is
   read.
4. **Batches.** A valid PUT or DEL record with batch number 0 is **counted**. One with batch
   number `b` is counted only if a valid COMMIT record with batch number `b` follows it in the
   same segment, whose key field equals the number of valid PUT and DEL records with batch
   number `b` that come before that COMMIT in the segment. Valid PUT and DEL records that are
   not counted are **dropped**.
5. **Entries.** For each key, its entry is the counted record of that key with the highest
   record sequence; if two have the same sequence (a copy made by a compaction that crashed
   before erasing), the one in the segment with the higher segment sequence.
6. **Counters.** The next record sequence is 1 more than the highest sequence of any valid
   record (of any type, counted or not), or 1 if there is none. The next segment sequence is 1
   more than the highest segment sequence of a segment in use, or 1. The next batch number is
   1 more than the highest batch number of any valid record, or 1 (after 65535 comes 1).
7. **Active segment.** The segment in use with the highest segment sequence is active, with
   its write pointer where its log ended, if its log ended cleanly; otherwise (or with no
   segment in use) no segment is active, and the next append opens one.

`RECOVER` outputs four words: the number of segments in use, the number of counted records,
the number of dropped records, and the number of segments erased in step 2.

## Status codes

| Code | Name | Meaning |
|---|---|---|
| 1 | BAD_OPCODE | an opcode that is not 1–14 |
| 2 | TRUNCATED | the input ends before the command's last word |
| 3 | BAD_ARG | an operand out of range |
| 4 | NO_DEVICE | no `FORMAT` has run yet |
| 5 | DOWN | the store is down |
| 6 | NOT_FOUND | the key is not live |
| 7 | FULL | a new live key while the live keys are the capacity or more |
| 8 | NOSPACE | the records do not fit (see "Writing") |
| 9 | CRASHED | the write budget ran out during this command |
| 10 | CORRUPT | `RECOVER` found no valid superblock |
| 11 | UP | `POKE` while the store is up |

Statuses 1 and 2 **stop** the program: no later word is read. A command is read whole before
it is checked: an unknown opcode is 1, and a command whose words do not all fit in the input
is 2, before any check in its row. Each command checks its errors **in the order listed for
it** and reports the first one that applies; a command that fails a check changes nothing.

## Commands

| Opcode | Command | Operands | Checks, in order | Results |
|---|---|---|---|---|
| 1 | FORMAT | `n cap` | 3 if `n` is not 4–64 or `cap` not 1–4096 | — |
| 2 | PUT | `key L w` | 3 if `L` > 32; 4; 5; 7 if `key` is not live and the live keys are `cap` or more; 8 | — |
| 3 | DEL | `key` | 4; 5; 6; 8 | — |
| 4 | GET | `key` | 4; 5; 6 | `L`, then the value in `ceil(L/4)` words |
| 5 | BATCH | `m`, then `m` sub-operations | see below | — |
| 6 | SCAN | `lo hi` | 3 if `lo` > `hi`; 4; 5 | the count, then up to 8 pairs |
| 7 | COMPACT | — | 4; 5 | the victim's number, or 0 |
| 8 | CONFIG | `cap` | 3 if `cap` is not 1–4096; 4; 5; 7 if `cap` is below the live keys | — |
| 9 | CRASH | `b` | 3 if `b` is 0; 4 | — |
| 10 | RECOVER | — | 4; 10 | four words (above) |
| 11 | POKE | `a v` | 4; 3 if `v` > 255 or `a` is not a byte of the device; 11 | — |
| 12 | DUMP | `a k` | 4; 3 if `a` is not a multiple of 4, `k` is not 1–16, or the `k` words do not all lie on the device | `k` words |
| 13 | STAT | — | 4; 5 | ten words |
| 14 | GEN | `seed count keys` | 3 if `count` is not 1–5000 or `keys` not 1–65536; 4; 5 | two words |

Any of FORMAT, PUT, DEL, BATCH, COMPACT, CONFIG, RECOVER and GEN may crash (status 9, nothing
more), at the point where its write finds the budget spent.

Details:

- **FORMAT** works in any state. It makes the new device (a budget set by `CRASH` stays), the
  store's counters start afresh, it writes the superblock of generation 1 with capacity
  `cap`, and opens segment 1 (segment sequence 1). If it crashes, the store is down.
- **GET** outputs the value's bytes four to a word, the first byte lowest, the last word
  padded with zero bytes: `L = 6`, `w = 0x11223344` gives `6 287454020 13124`.
- **BATCH** reads `m`. If `m` is not 1–8, the command ends there with status 3. Otherwise it
  reads `m` sub-operations, one at a time: `2 key L w` (a PUT) or `3 key` (a DEL); a
  sub-operation whose first word is neither ends the command at that word. Its checks: 3 for
  the first sub-operation that is not 2 or 3 or has `L` > 32; 4; 5; then the sub-operations in
  order, as if each ran alone after the ones before it: 6 for a DEL of a key that is not live,
  7 for a PUT of a key that is not live while the live keys are `cap` or more; then 8. A BATCH
  that fails with 3, 6 or 7 outputs the status and then the number (from 1) of the
  sub-operation at fault, `0` when `m` is out of range. A BATCH that fails otherwise outputs
  only its status.
- **SCAN** outputs how many live keys `k` have `lo ≤ k ≤ hi`, then, for the smallest 8 of
  them (all of them if fewer), in increasing order, `k` and its value length `L`.
- **COMPACT** compacts the victim, if there is one (whatever the number of free segments), and
  outputs its segment number; with no victim it outputs 0 and writes nothing.
- **CONFIG** writes the superblock of the next generation with the new capacity.
- **POKE** sets byte `a` of the device to `v` (not a write: it spends no budget). It
  simulates damage to the device while the store is down.
- **DUMP** outputs the `k` words of the device from byte `a` (each word: 4 bytes,
  little-endian). It works whether the store is up or down.
- **STAT** outputs: the live keys; the tombstones; the free log segments; the active segment's
  number and its write pointer (0 and 0 if none); the next record sequence; the next segment
  sequence; the generation; the compactions; the CRC-32 of the whole device.
- **GEN** runs `count` generated commands. Let `x` be `seed` (1 if `seed` is 0); each draw
  does `x ^= x << 13; x ^= x >> 17; x ^= x << 5` on 32 bits and gives the new `x`. For each
  command: draw `r`, then draw `k` and take `key = k mod keys`; then by `r mod 16`:
  0–6: draw `a` and `b`, `PUT key (a mod 33) b`; 7–8: `DEL key`; 9–14: `GET key`; 15: draw
  `s`, `SCAN key (key + (s mod 256))`. Each runs exactly as that command would, and its words
  (its status, then its results) are hashed: `h` starts at 2166136261 and for each word `v`
  becomes `(h XOR v) · 16777619 mod 2^32`. GEN outputs the number of generated commands with
  status 0, then `h`. If a generated command crashes, GEN outputs only 9.

## Examples

| Input | Output |
|---|---|
| 1 4 8 2 7 6 287454020 4 7 2 9 1 171 3 9 4 9 12 0 4 12 512 16 13 | 0 0 0 6 287454020 13124 0 0 6 0 1196185163 525314 1 1994362224 0 83795 1 1288164475 1537 7 1 287454020 13124 2161238710 257 9 2 171 3201213124 2 9 0 1 1 2 1 72 4 2 1 0 3358910973 |
| 1 4 8 2 1 4 5 9 10 2 2 8 9 4 1 10 4 1 4 2 12 532 6 13 2 3 4 6 13 | 0 0 0 9 5 0 1 1 0 0 0 4 5 6 0 1 5 2826830692 2049 2 4294901762 0 1 0 2 0 0 2 2 1 0 3744712583 0 0 2 0 1 2 32 3 3 1 0 277291581 |
| 1 4 3 2 1 32 0 2 1 32 1 2 1 32 2 2 1 32 3 2 1 32 4 2 1 32 5 2 1 32 6 2 1 32 7 2 1 32 8 2 1 32 9 2 1 32 10 2 2 4 7 3 2 13 5 2 2 3 32 9 2 4 32 9 2 5 0 0 2 1 32 100 2 1 32 101 2 1 32 102 2 1 32 103 2 1 32 104 2 1 32 105 2 1 32 106 2 1 32 107 2 1 32 108 2 1 32 109 13 4 4 6 0 9 | 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 1 1 2 2 96 14 3 1 1 2116143000 0 7 0 0 0 0 0 0 0 0 0 0 0 3 0 2 1 300 27 4 1 2 2426443711 0 32 9 9 9 9 9 9 9 9 0 3 1 32 3 32 4 32 |

In the first example, `DUMP 0 4` shows the superblock (`KVLG`, version 2, 4 segments,
capacity 8, generation 1, its CRC) and `DUMP 512 16` the start of segment 1: its header, the
PUT of key 7 (type 1, `L = 6`, sequence 1, the value, zero padding, the CRC), the PUT of key 9
and the DEL of key 9. In the second, the second PUT crashes after 10 of its 24 bytes; recovery
counts the first record only, and since segment 1's log ends torn, no segment is active until
the next PUT opens segment 2. In the third, overwrites of key 1 fill segment 1 and open segment
2; the next PUT finds one free segment, so it first compacts segment 1, which holds nothing
live; capacity 3 refuses key 5; later overwrites fill segment 2 and compact it in turn.

Your program is graded on these examples and on hidden cases that cover every command, every
status code and the limits above.
