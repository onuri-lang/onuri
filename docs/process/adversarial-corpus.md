# Adversarial corpus

`tests/adversarial/` holds the attack programs reviewers wrote against the frontend's borrow,
drop and context rules (global loans, global state and rule S/B, value scopes, temporaries,
global drops, scope-end drops, loan aliasing, IR text), together with the verdict main gives
each one today. It is a regression suite: any change in a verdict, a rule id, an output or
in whether a backend agrees with the interpreter fails it.

The first 1,240 programs come from the review passes of 2026-12-02/03, deduplicated, each
with a header naming the scratch folder it came from:

| Topic | Attacks | From |
|---|---|---|
| `global_loans` | views of globals across calls, block view escapes | #100 |
| `global_state` | global `Vec`/`Map` state, contexts, rule S and rule B | #109 |
| `value_scope` | value scopes that give a view and drop a resource | #113 |
| `temporaries` | borrowed temporaries and their scopes | #118 |
| `global_drops` | re-entrant drops inside a global, whole-global moves; assignment over a global that owns resources while their destructor uses it (`att187_*`) | #121, #187 |
| `scope_drops` | scope-end drops that change a global a live view borrows | #122 |
| `loan_alias` | `&mut` loans moved while a derived loan lives, holder overlap | RFC-0013, #125 |
| `ir` | IR text the verifier must refuse, Wasm-subset probes; `ty_*`: ill-typed IR that every implementation ran differently before the verifier's type rules | verifier, #129, ADR-0038 |
| `borrowck_stage3` | generated `swap` and `Map` code on every backend, views across `await`, views of a handler-shared global around `critical` | RFC-0013 stage 3 |
| `length_loans` | a view or an index bounded by a length that a callee, a destructor or a shrink changed; the shrink after the view's last use | RFC-0013 §5.9, #174, ADR-0045 |
| `jni_export` | `#[export(jni = …)]`: forged `Env`/`JavaVM`/handles, generated names, two targets, float natives | #171 |
| `import_c` | `#[import(c = "lib.so")]`: a call or an address in safe code (also from a JNI native and through a helper), a dropped result, a path or two names as the library, the attribute on a function or an export or written twice, two files binding one symbol to two libraries, an import under the runtime's name across a global borrow, the `Map` seed as an import, an import under `cap(gpu)`; `ir/import_*.oir` for the IR attribute | ADR-0043 |
| `meter` | programs that do not end, under a step budget (`// steps:`): cycles of blocks without instructions (`^l: br ^l`, the source `loop { }`, two and three blocks through `cond_br` and `switch`, block parameters swapped for ever), empty call chains; a loop of empty `if`s (many branches that are not steps), a function of IR text named like a std collection method (metered like any other), a loop that allocates and frees; and a cycle without instructions that does end, on every backend | #191 (ADR-0042) |
| `fnptr_views` | iterating, indexing and slicing an array field of a struct that also holds a function pointer (`for x in &s.arr`, `&s.arr[k..3]`, a `#[layout(c)]` table with an `Option<unsafe fn>` field, a `FixedVec` field next to a callback, a method over `&self.buf[0..n]`, a constant index past the array under the frontend's `bounds.check`); `fn_array_field_for.onu` iterates an array of function pointers that is a field (`known-bug`, #228) | review of #225 (#221) |
| `jni_host` | `host.jni`: raw JNI a JVM leaves undefined (stale and forged references, a call with an exception pending, 17 locals in a frame of 16, a cached `JNIEnv` on another thread, unpaired frames, bad names and buffers); copies of the `JNIEnv`; generated names in every position; a copy past a buffer that is a struct field, an array row or the rest of an array (`buffer_bounds.onu`); the JNI specification's edge cases, `GetEnv` versions (`spec_edges.onu`); safe code on `std::jni` against the same host: no call with an exception pending, counts that never pass a buffer, names and classes checked before `ThrowNew`, local frames, owned global references, `#[jni_on_load]` (`std_jni.onu`, which has no `unsafe`); the error paths of `std::jni`: run-time exception messages of any length and content, every throwing path inside a local frame of capacity 0, a native that fills its own frame (`std_errors.onu`); a `Global<T>` kept in a `global var` (`global_in_global.onu`, rejected) | RFC-0011 core steps 4 and 5 (ADR-0034, ADR-0037, ADR-0041), #177, review of #180, review of #188 (#185) |

Programs that no longer parse on main (syntax the language does not have) and one incomplete
package were left out. `loan_alias/reborrow_used_after_parent.onu` is a control written for
the implicit-reborrow rule (spec/syntax-v0.md section 5).

## For authors: run it before you open a PR

```sh
cargo test -p onuri-adversarial
```

It runs the whole corpus (about 1,240 programs) in parallel on all cores, in seconds once
built (about 20 s on a loaded 8-core machine); CI runs it as part of `cargo test`. A failure
prints the program, what `expect.txt` says and what it does now, and every run ends with one
`ADVERSARIAL SUMMARY:` line. The x64 runs are only compared on Linux x86-64 hosts and the wasm
runs only where Node.js is found; elsewhere the column still checks that the program lowers
(`lowered`) or does not (`n/a`). Under `CI` (or with `ADV_REQUIRE_NODE` set) a missing Node.js
fails the suite.

- A change you meant (a program your PR now rejects, a clearer rule id, a backend that now
  lowers it): regenerate with `ADV_BLESS=1 cargo test -p onuri-adversarial`, read the diff of
  `tests/adversarial/expect.txt` line by line, and say in the PR why each change is right. A
  bless always ends in a failing test on purpose, so it never passes for a green run; run
  again without `ADV_BLESS`. Only a Linux x86-64 host with Node.js may bless, and never CI.
- A change you did not mean: that is a regression. Fix the code, not the expectation.
- Never bless a program that should be rejected into `accept`, or a backend into `DIFF`.

## For reviewers: add your attack programs here

Every program you write while reviewing goes in, whether it found a hole or not: the ones that
are rejected keep the rule from being weakened later, the ones that run keep the backends
honest.

1. Put it in the topic directory it attacks (`tests/adversarial/<topic>/`), or start a new
   topic. A `.onu` file is a source program, a `.oir` file IR text, a directory with a
   `main.onu` a package.
2. Start it with a header comment: where it came from (PR, review pass) and what it attacks
   (`;` comments after the `onuri.ir 0` line in IR text).
   Markers the runner reads:
   - `// cases: 1 2 | 3` runs the program once per input group (`input(i)`).
   - `// steps: N` is for a program that may not end: it runs on the interpreter only, under
     a budget of `N` steps (ADR-0042), and the observation gives the steps it counted
     (`steps=1001 of 1000` after `timed out: step budget …`). The backends have no budget,
     so they are only lowered (`lowered` or `n/a`), not run.
   - `// lib` compiles it in C-library mode (`compile_library`).
   - `// candidate: c` compiles it with memory candidate C (`#![memory(rc)]` classes); every
     other program is candidate A.
   - `// reenter: @fn [k]`, `// host re-enters on `output``: the interpreter host re-enters
     the program the way foreign code would (also used for any program with an `ext_call`
     extern).
   - `// export: sym 0 1`: call the export `sym` with these arguments instead of the entry
     (a library has no entry). Its `host_*` externs return zero and are logged as
     `calls=[…]`.
   - A `// lib` program with `#[export(jni = …)]` natives runs on the interpreter's JVM
     (`host.jni`): the generated `JNI_OnLoad` against a HotSpot model that declares each
     native, then one Java call per `// jni: method args…` line, in order on one machine.
     Arguments follow the descriptor: an integer, a float, `true`/`false` (or a raw
     `jboolean` byte such as `2`), `null`, `s:text` (a `String` without spaces),
     `u:d800,41` (a `String` of these UTF-16 units), `obj:java/lang/Integer` (an instance
     of that class), `ref:0x77000010` (a raw reference value). `// jni: @thread` continues
     on a new Java thread.
3. See what main does with it:
   `ADV_ONLY=$PWD/tests/adversarial/<topic>/x.onu cargo test -p onuri-adversarial -- --ignored --nocapture inspect`.
4. `ADV_BLESS=1 cargo test -p onuri-adversarial` and commit the program with its
   `expect.txt` entry.

If main accepts a program that should be rejected, or a backend disagrees with the
interpreter (`DIFF`), that is a live bug: add the program anyway, add a line
`known-bug: <issue or PR, one-line description>` under its `== topic/file` header in
`expect.txt`, and open an issue. The suite then fails when that behaviour changes, which is how
the fix gets noticed (re-bless and remove the mark). Programs whose right verdict nobody can
state yet do not go in.

Programs that take long (more than a few seconds) get a `slow` line under their header: they
run only in the ignored test, `cargo test -p onuri-adversarial -- --ignored`.

## What an observation says

```
== scope_drops/att122_c01.onu
reject type rule=foreign_call_under_global_borrow line=8

== global_state/att109_a01.onu
accept
[]: interp [9, 50, 8] ok live=56 held=56 | x64 same | a64 same | thumb n/a | wasm n/a
```

`reject` (frontend), `verify-reject` (IR verifier) and `check-reject` (IR checker) give the
diagnostic kind, the rule id and the line; a diagnostic without a rule id gives its message
instead. An accepted program has one line per input case: the interpreter's outputs and end
(`ok`, `trap`, `error`; heap slots still live and held by globals when not zero), then each
backend: `same` (same outputs and end as the interpreter), `n/a` (it does not lower this
program, for example Thumb has no heap) or `DIFF` with what it did. The x86-64 column runs
the executable natively and needs a Linux x86-64 host; AArch64 runs on `a64-sim`, Thumb-2 on
`thumb-sim`, Wasm on Node.js (`$ONURI_NODE`, `node` on `PATH` or `~/.nvm`; without Node.js
the column says only `lowered` or `n/a`). An entry's return value, which the backends do not print, is
shown on the interpreter as `(ret=N)`.

Re-entrant and library programs have a single `host:` line instead: the interpreter run with
the re-entering host and, for a library, whether `cg-a64` builds the shared object.
A JNI library has `host: jni load=…` (the result of `JNI_OnLoad`, the natives bound, the
global references live, whether `cg-a64` builds the `.so`) and one `jni …` line per call: the
result, or `error …` (the host stopped the call: what a JVM would leave undefined) or `trap …`,
then the exception left pending (cleared before the next call) and the references still live.

## What the suite does not catch

- **Dangling stack views.** The interpreter does not free a stack frame's objects when the
  frame returns, so a view of a callee's stack that outlives the call reads the old values
  instead of failing; such a program would be recorded as accepted with plausible outputs.
  The #133 fuzzer's scope-end check covers this class.
- **Re-entry on the backends.** Re-entrant and library programs run only on the interpreter
  (with the re-entering host); x64, a64, Thumb and Wasm never see a host re-enter them. For a
  library, only whether `cg-a64` builds the `.so` is recorded. JNI libraries run only on
  the interpreter's `host.jni`; `cg-a64/tests/jni_roundtrip.rs` compares the 1c library's
  native run with it.
- **Programs the interpreter's test host cannot run.** A program that needs an extern the test
  host lacks (an embedded timer, say) has no reference run: a backend that runs it is recorded
  as `ran …` and checked only against itself.
