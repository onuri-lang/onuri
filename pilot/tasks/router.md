# Task: router

**Kind:** maintenance

You maintain a small packet router. Its program is in `solution/`: a package of several files
(in Onuri, `main.onu` and modules of the package; in other languages, a main file and modules
it imports) with a routing table, header checks, a neighbour cache and per-interface
counters. Below is what the router does; then comes a **change request**: a bug report and a
small feature. Change the program so that it does what this text says, including the change
request. **Keep the package** (at least 4 files), and keep every other behaviour exactly as
it is: the hidden cases include many that the change does not touch.

**Limits per grade:** Onuri 1,600,000,000 interpreter steps for all the cases of a grade
together; Rust 5 s, Python 100 s and TypeScript 500 s of CPU time (user and system) per case. A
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
another: an opcode word, then the command's operands. Read the input with `input_len()` and
`input(i)`, write every result with `output(v)`.

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
```

Every command outputs first its **status**: `0` if it succeeded, or a code. A command that
succeeds then outputs its results (listed with each command below); a command that fails
outputs nothing more and **changes nothing**.

An address is a `u32` (`a.b.c.d` is `a·2^24 + b·2^16 + c·2^8 + d`). A **prefix** `p/l` (`l`
from 0 to 32) covers the addresses whose first `l` bits equal those of `p`; its **mask** has
the first `l` bits set (the mask of `/0` is 0, of `/32` is `4294967295`). A prefix is
**valid** if `l` ≤ 32 and `p` has no bit set outside its mask. `4294967295`
(255.255.255.255) is the **broadcast** address.

## The router

- **Interfaces** `1` to `4`. An interface is configured by `IFUP` with an address and an
  MTU, and is then **up**; `IFDOWN` takes it **down** (it keeps its address, MTU and
  counters; `IFUP` brings it up again). No two interfaces have the same address. An
  interface is **configured** once an `IFUP` of it has succeeded.
- **Routes**: at most 8, each a valid prefix `p/l`, an interface and a gateway (`0` means the
  destination is directly attached). No two routes have the same `p` and `l`. The **route
  for** an address is the route with the longest `l` that covers it, among the routes whose
  interface is up (routes via an interface that is down, or not configured, are ignored
  while it is). There may be none.
- **Neighbours**: a cache that maps an address to a link address (a non-zero word, the
  "MAC"). A clock starts at 0 and only `TICK` moves it. An entry learned at time `t` is
  **alive** while the clock is below `t + 30`; an entry that is not alive is gone. At most 4
  entries are alive at once.
- **Counters** per interface, all starting at 0: `rx` (packets received on it), `tx`
  (packets forwarded out of it), `local` (packets received on it and delivered to the router
  itself), `bad` (packets received on it with a wrong checksum), `dropped` (packets received
  on it and dropped for any other reason).
- **Packets** have a source and a destination address, a TTL (0–255), a length (0–65535)
  and a checksum. The **checksum** of a header is
  `NOT (src + dst + (ttl·65536 + len))`: the sum modulo 2^32, then every bit inverted.

## Status codes

| Code | Name | Meaning |
|---|---|---|
| 0 | OK | the command succeeded (for `PACKET`: the packet was forwarded) |
| 1 | BAD_IF | an interface number is not 1–4 |
| 2 | IF_DOWN | the interface is down (or was never configured) |
| 3 | BAD_ARG | an operand out of range, or an invalid prefix |
| 4 | EXISTS | the address or the route is already taken |
| 5 | NOT_FOUND | no such route |
| 6 | FULL | 8 routes already |
| 7 | TRUNCATED | the input ends before the command's last operand |
| 8 | BAD_OPCODE | an opcode that is not 1–11 |
| 10 | LOCAL | the packet was delivered to the router itself |
| 11 | BAD_CHECKSUM | the packet's checksum is wrong |
| 12 | TTL_EXCEEDED | the packet's TTL is 0 or 1 |
| 13 | NO_ROUTE | there is no route for the destination |
| 14 | NO_NEIGHBOUR | the next hop has no live neighbour entry |
| 15 | TOO_BIG | the packet is longer than the MTU of the outgoing interface |

Each command checks in **the order listed for it** and reports the first code that applies.
Codes 7 and 8 **stop** the program: the command has no effect, no later word is read, and
the program goes on with "At the end".

## Commands

`i` is an interface number.

| Opcode | Command | Operands | Checks, in order | Results |
|---|---|---|---|---|
| 1 | IFUP | `i addr mtu` | 1; 3 if `addr` is 0 or broadcast, or `mtu` is not 68–65535; 4 if another interface has `addr` | — |
| 2 | IFDOWN | `i` | 1; 2 if `i` is not up | — |
| 3 | ROUTE | `p l i gw` | 3 if `p/l` is not valid; 1; 4 if a route has `p` and `l`; 6 if there are 8 routes | — |
| 4 | UNROUTE | `p l` | 3 if `l` > 32; 5 if no route has `p` and `l` | — |
| 5 | NEIGH | `addr mac` | 3 if `addr` or `mac` is 0 | — |
| 6 | TICK | `n` | 3 if `n` > 1000 | — |
| 7 | PACKET | `i src dst ttl len chk` | see below | see below |
| 8 | STATS | `i` | 1 | `rx tx local bad dropped` of `i` |
| 9 | LOOKUP | `addr` | 13 if there is no route for `addr` | the route's interface and gateway |
| 10 | ROUTES | — | — | the number of routes, then 4 words per route |
| 11 | NEIGHBOURS | — | — | the number of live entries, then 3 words per entry |

Details:

- **IFUP** of an interface that is already configured changes its address and MTU and brings
  it up; its counters and its routes stay.
- **ROUTE** may name an interface that is down or not configured; the route is then ignored
  until the interface is up. **UNROUTE** removes the route with that `p` and `l`.
- **NEIGH** `addr mac` learns `addr` at the current time: an alive entry for `addr` is
  replaced. If 4 other entries are alive, the one that would die first goes (the one with
  the smallest address among those learned at the same time).
- **TICK** `n` moves the clock forward by `n`.
- **ROUTES** lists the routes in order of `l` (longest first), then of `p` (smallest first):
  `p l i gw` for each. **NEIGHBOURS** lists the live entries in order of address: `addr mac
  left`, where `left` is how long the entry still lives (from 1 to 30).

### PACKET

`PACKET i src dst ttl len chk`: a packet with that header arrives on interface `i`. It
checks, in order:

1. 1 if `i` is not 1–4; 2 if `i` is down or not configured; 3 if `ttl` > 255 or
   `len` > 65535. In these three cases no counter changes.
2. From here on the packet counts in `rx` of `i`, and its status is a **verdict**: 0 if it is
   forwarded, else a code from 10 to 15, after which the packet is gone. Every verdict but
   0, 10 and 11 counts in `dropped` of `i`.
3. 11 if `chk` is not the checksum of `src dst ttl len` (counts in `bad`).
4. 10 if `dst` is one of the router's own addresses (see the bug report) or the broadcast
   address (counts in `local`). The packet is delivered whatever its TTL.
5. 12 if `ttl` is 0 or 1.
6. 13 if there is no route for `dst`.
7. 15 if `len` is greater than the MTU of the route's interface.
8. The **next hop** is the route's gateway, or `dst` if the gateway is 0. 14 if the next hop
   has no live neighbour entry.
9. Otherwise the packet is forwarded out of the route's interface (it counts in `tx` of that
   interface). `PACKET` outputs `0`, the interface, the next hop's MAC, the new TTL
   (`ttl - 1`) and the checksum of the new header (`src dst ttl-1 len`).

## At the end

After the last command, or after a command that stops the program, the program outputs, for
each interface that is configured, in order of number, six words: the interface number,
`rx`, `tx`, `local`, `bad` and `dropped`.

## Change request

**1. Bug report.** "Packets addressed to the router are routed when they arrive on another
interface than the one that has the address. With interfaces 1 (10.0.1.1) and 2 (10.0.2.1),
a default route out of interface 1 and its gateway in the cache, a packet from 10.0.1.5 to
10.0.2.1 that arrives on interface 1 is forwarded back out of interface 1 to the gateway
with its TTL decremented; with TTL 1 it is dropped as TTL_EXCEEDED. Both should be delivered
(10)." The router's own addresses are the addresses of **all** its interfaces that are up.
The failing case is the first example below: the program outputs
`0 0 0 0 0 1 77 63 3955293333 12 10 1 3 1 1 0 1 2 0 0 0 0 0`.

**2. Feature: an access list.** A new command:

| Opcode | Command | Operands | Checks, in order | Results |
|---|---|---|---|---|
| 12 | ACL | `action sp sl dp dl` | 3 if `action` > 1 or `sp/sl` or `dp/dl` is not valid; 6 if there are 6 rules | — |

It appends a rule to an ordered list (at most 6 rules): `action` 1 permits, 0 denies; the
rule **matches** a packet whose `src` is covered by `sp/sl` and whose `dst` by `dp/dl`. Every
packet is checked against the list right **after the checksum check** (between steps 3 and 4
of `PACKET`): the **first** rule that matches decides; if no rule matches, the packet is
permitted. A denied packet gets the new verdict **16 DENIED** and counts in `dropped`. The
BAD_OPCODE code 8 now means an opcode that is not 1–12.

Everything else stays as it is.

## Examples

| Input | Output |
|---|---|
| 1 1 167772417 1500 1 2 167772673 1500 3 0 0 1 167772670 5 167772670 77 7 1 167772421 167772673 64 100 3955227797 7 1 167772421 167772673 1 100 3959356565 7 1 167772421 167772417 1 100 3959356821 | 0 0 0 0 10 10 10 1 3 0 3 0 0 2 0 0 0 0 0 |
| 1 1 167772417 1500 1 2 167772673 1500 3 167772672 24 2 0 5 167772679 42 12 0 167772416 24 167772673 32 12 1 167772421 32 0 0 12 0 0 0 167772672 24 7 1 167772421 167772679 9 60 3958832311 7 1 167772422 167772679 9 60 3958832310 7 1 167772422 167772673 9 60 3958832316 7 1 167772421 167772679 9 60 0 | 0 0 0 0 0 0 0 0 2 42 8 3958897847 16 16 11 1 4 0 0 1 2 2 0 1 0 0 0 |
| 1 1 167772417 1500 1 2 167772673 1500 1 3 167772929 576 3 167772416 24 1 0 3 167772672 24 2 0 3 167772928 24 3 0 3 0 0 1 167772670 3 167773056 25 2 0 5 167772937 33 5 167773128 44 9 167772937 9 167773128 7 1 167772421 167772937 20 500 3958110717 7 1 167772421 167772937 20 600 3958110617 7 1 167772421 167773128 20 1000 3958110026 6 30 7 1 167772421 167773128 20 1000 3958110026 8 3 7 1 167772421 | 0 0 0 0 0 0 0 0 0 0 0 3 0 0 2 0 0 3 33 19 3958176253 15 0 2 44 19 3958175562 0 14 0 0 1 0 0 0 7 1 4 0 0 0 2 2 0 1 0 0 0 3 0 1 0 0 0 |

The first example is the bug report: 10.0.1.1 is 167772417, 10.0.2.1 is 167772673, the
gateway 10.0.1.254 is 167772670 with MAC 77. All three packets are delivered (the third one
is for interface 1's own address, which already worked). In the second, interface 2 is
10.0.2.0/24 with the host 10.0.2.7 (MAC 42); the rules deny 10.0.1.0/24 to 10.0.2.1, permit
10.0.1.5 to anything, and deny anything to 10.0.2.0/24. The first packet (from 10.0.1.5) is
forwarded, the next two (from 10.0.1.6) are denied, the last has a wrong checksum. The third
example is not touched by the change: the /25 route beats the /24 one, the 600-byte packet is
too big for interface 3 (MTU 576), the neighbour 10.0.3.200 dies after 30 ticks, and the last
`PACKET` is cut off (7).

Your program is graded on these examples and on hidden cases that cover every command, every
code and the limits above.
