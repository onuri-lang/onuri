# RFC-0008: Modules and multiple files

- **Status:** Decided (ADR-0005, 2026-12-01)
- **Author:** core lane (drafted for Lumina)
- **Reviewers:** core domains (embedded, server; Android and AI/GPU when they reopen) with veto; network advisory; security (CONSTITUTION 6.6)
- **Depends on:** RFC-0001 (candidate A by ADR-0003), RFC-0004 (`E::V` paths), RFC-0005 (panic strategy, narrowed here to one per image), RFC-0007 (std-only generics), PR #28 (`#![cap(no_heap)]`)
- **Decides:** how files map to modules, imports and paths, visibility, the compilation unit, name resolution, and the minimum a package needs in stage 1

## 1. Summary

**One file is one module.** The directory tree under a package root is the module tree, with no declarations needed. Inline `mod m { … }` stays as a child module inside a file. Items are **private to their module by default**; `pub` makes them visible to the whole package. Every path is absolute: it starts at `pkg` (this package), `std`, or a dependency's name. `use` imports a named item or module; there are no globs and no relative paths. Imports between modules form a **DAG** (no cycles), so each module can be checked against its imports' interfaces only. Stage 1 still lowers the whole program to one IR module: modules are erased into mangled names before IR (CONSTITUTION 4.5). An item that a platform must find by name (a JNI or NativeActivity function, a GPU kernel) uses an **export form**, `#[export("sym")]`, which is never mangled and is unique across the program. A package is a directory with a root file, `std` is implicit, and there is no manifest until a second package exists.

## 2. Motivation

ADR-0004 item (5) of the core track is "modules and multiple files", and graduation criterion 3 needs a lexer written in Onuri. RFC-0002 §3 chose features by asking whether a compiler can be written in the language. A compiler is the clearest case for modules:

```
onuric/                      package root; the package is `pkg` inside itself
  main.onu                   #[entry]; drives the stages
  lexer.onu                  pub enum Tok, pub fn next(s: &mut Lexer) -> Option<Tok>
  ast.onu                    pub enum Expr, pub struct Node
  parser.onu                 use pkg::lexer::Tok; use pkg::ast;   (ast::Expr::Lit)
  ir.onu                     IR data types, printer
  backend/x64.onu            use pkg::ir;   module path pkg::backend::x64
  backend/thumb.onu          #![cap(no_heap)] encoder: the first part moved to Onuri (ADR-0004)
```

What it needs from modules, in order:
- separate namespaces (`lexer::next` and `parser::next` must not collide; today v0 item names are global);
- hidden helpers (the lexer's state machine is not the parser's business);
- the lexer litmus reused unchanged by the parser later;
- a check that `backend/thumb.onu` stays `no_heap` while `parser.onu` allocates;
- one-file edits that do not recheck everything (server preference "fast incremental compile", `domains/server/VALUES.md@e1ef940`).

## 3. Requirements

| Requirement | Source |
|---|---|
| Modules cost nothing at run time: no module initializers, no load-time code | E1, E5, A6 |
| Unused items, and unused std modules, are not in the image (L1 ≤ 4 KiB; grapheme tables only when used) | E1, ADR-0004 crit. 1, RFC-0006 (grapheme module) |
| Capabilities still checked across module boundaries, with errors that name the file to fix | RFC-0001 4.3, E1–E3, G1; pilot finding (RFC-0001 §10) |
| Modules erased before IR; backends unchanged | CONSTITUTION 4.5 |
| No build-time code execution (no build scripts, no macros run by the build) | CONSTITUTION 2.1, 6.6 |
| No third-party build tools or registries; the toolchain builds packages itself | CONSTITUTION 2.1 |
| One canonical form for every import and path | CONSTITUTION 4.3 |
| Deterministic output: same sources give byte-identical IR | ADR-0004 crit. 3 (lexer litmus is compared byte for byte) |
| Fast incremental compile | server preference (no veto) |
| Domain extensions attach through one formal mechanism | CONSTITUTION 4.6 |

## 4. Fixed decisions

These follow from section 3. Challenge only with a hard-constraint violation.

1. **No module initialization code.** A module contains only items. Globals keep literal initializers (syntax-v0 §5). *(E1, E5, A6)*
2. **Modules are erased before IR.** An item lowers to an IR name derived from its module path (for example `@lexer.next`; the exact mangling must fit IR v0's name syntax). An exported item keeps its declared symbol instead (section 9.1). *(4.5)*
3. **Externs are not namespaced.** `extern fn` names the host or platform symbol, which is global. Two declarations of the same extern anywhere in a program must have identical signatures and capabilities, or it is an error. *(E7, host model, IR v0 §6)*
4. **Program-wide uniqueness stays where the platform requires it:** exactly one `#[entry]`; one handler per `interrupt(N)` and per `event(name)`; one item per exported symbol (section 9.1).
5. **Deterministic order.** Modules are lowered in path order and items in declaration order.
6. **No build-time execution and no network access** during a build.

## 5. Candidates

### 5.1 Files and the module tree

| | Rule | For | Against |
|---|---|---|---|
| **F1** | file = module; the directory tree is the module tree; no declarations (`backend/x64.onu` is `pkg::backend::x64`) | the path is visible from the file name; no orphan files; one rule | a stray file becomes a module; renaming a file changes paths |
| F2 | Rust: a parent declares `mod lexer;` to include `lexer.onu` | most training data; explicit tree | two places to edit; "forgot `mod x;`" is a common Rust error |
| F3 | Go: directory = module; all files in it share one namespace | large modules split freely | the file no longer says which module scope it shares; cross-file private access |

**Recommendation: F1.** A directory `backend/` with no `backend.onu` is just a path segment. A file and a directory of the same name (`backend.onu` and `backend/`) are allowed: the file is the parent module.

### 5.2 Imports and paths

| | Rule | For | Against |
|---|---|---|---|
| **I1** | absolute paths only (`pkg::…`, `std::…`, `<dep>::…`); `use` names one item or module, optional `as`; no globs, no `super`, no `self::` | one spelling per name; grep finds every user; nothing in scope that the file does not name | longer `use` lines than Rust |
| I2 | Rust: relative and absolute paths, `super::`, globs, `pub use` re-exports | familiar | many spellings of one name (against 4.3); globs hide where names come from |
| I3 | Go/Zig: import modules only, always qualify items (`lexer::Tok`) | no item-level imports at all | `ast::Expr::Lit` everywhere in a parser |

**Recommendation: I1.** Items may also be named by full path without `use` (`pkg::ast::Expr::Lit`). Built-ins (`Option`, `Result`, `Some`, …, `Atomic`, `Volatile`) and the std prelude are always in scope and cannot be redefined. `pub use` re-exports are deferred until std's layout needs them.

### 5.3 Visibility

| | Rule | For | Against |
|---|---|---|---|
| **V1** | private (module and its inline children) by default; `pub` = whole package and, for a library package, its users | two levels; agents rarely get it wrong | no "package-internal" level for a large library |
| V2 | three levels: private, `pub(pkg)`, `pub` | a library hides internals across its own modules | a choice at every item |
| V3 | Go capitalization | no keyword | conflicts with naming style; invisible in review |

**Recommendation: V1** for stage 1, where the only library package is `std`. Struct fields are private unless `pub`; enum variants are as visible as their enum. A `pub` function may not expose a private type in its signature (error names the type). V2 is reopened when a second library package exists.

### 5.4 Compilation unit

| | Rule | For | Against |
|---|---|---|---|
| U1 | package = unit (Rust crate): any module may import any other, cycles allowed | mutually recursive types across files | every change rechecks the package; resolution needs fixpoints |
| **U2** | module = unit of checking; imports form a DAG; a module is checked against its imports' **interfaces** only | incremental and parallel by construction; checking order is the import order; a compiler's stages are already a DAG | mutually recursive types must share a module |
| U3 | whole program = one unit, no interfaces | simplest to build today | does not scale; no incremental story |

**Recommendation: U2 for semantics, U3 for code generation in stage 1.** A module's interface is: its `pub` items' signatures and capabilities, the layout of every type a `pub` item exposes (private fields included, since sizes leak), and its `pub` globals, plus the round-1 additions in section 9.2. A change that keeps the interface unchanged rechecks only that module. Code generation stays whole-program into one IR module, which also covers RFC-0007's std-only monomorphized generics. Separate code generation per module waits for a backend that needs it.

## 6. Interaction with existing rules

- **Inline `mod m { … }`** stays: it is a child module of its file (`pkg::file::m`). Single-file programs (litmus, pilot and benchmark tasks) need it. Its names stop being global: outside code writes `m::f` or `use pkg::file::m::f`. Two litmus files use `mod` today; both are candidate-C records (`#![memory(rc)]`), and the migration is mechanical. Candidate C's rule "a module (file) may start with `#![memory(rc)]`" now means exactly that, and inline `mod` keeps working.
- **`#![cap(no_heap)]` (PR #28)** keeps its meaning: it applies to every `fn` and `extern fn` in its file or inline module, nested inline modules included. It does **not** flow into other files (directory children); each file says its own, so one file is enough to read its rules. Calling an imported function from `no_heap` code checks the callee's capability from its module's interface. The error names the callee's file and the attribute to add, the fix the pilot failures needed (RFC-0001 §10). `#![cap(gpu)]` is a module attribute under the same rule; `#![panic(..)]` is allowed only in the `#[entry]` module (section 9.4).
- **Panic strategy.** One strategy per image, set by the module that holds `#[entry]` (section 9.4).
- **Domain extensions (CONSTITUTION 4.6).** An extension (queries, circuits, shells) is imported like a module (`use std::ext::sql`) and is active only in the module that imports it. It never applies package-wide or to modules that import the importing module, so a file shows every extension it uses (S8; negative test in section 11). The extension mechanism itself is a later RFC; this RFC only reserves the attachment point and the per-module scope.

## 7. Name resolution and uniqueness

- **One namespace per module.** Types, functions, globals and child modules share it. Two items with the same name in one module are an error, and so is an import that collides with a local item. There is no shadowing between items.
- **Lookup of a bare name:** local bindings, then items of the current module, then `use` imports, then the prelude. A path `a::b::c` resolves `a` the same way, then walks down. `E::V` (RFC-0004) is a path into enum `E`.
- **Across modules, names repeat freely:** `lexer::next` and `parser::next` coexist. Uniqueness is now per module path, except for section 4 items 3–4 and exported symbols (section 9.1).
- **Structured errors (4.4):** an unresolved name reports the nearest candidates by path, and a private item reports its module and that it needs `pub`.

## 8. Packages and dependencies

| | Rule | For | Against |
|---|---|---|---|
| **P1** | no manifest in stage 1: a package is a directory whose root is `main.onu` (program) or `lib.onu` (library); `std` is implicit; other packages are given by path on the command line (`--dep name=path`) | nothing to specify until a second package exists | a build command carries the dependency list |
| P2 | a small manifest (`onuri.pkg`: name, root, deps by local path) parsed by the toolchain | the build is reproducible from the directory | a second file format to specify now |
| P3 | dependencies declared in the root file: `#![dep(name, "path")]` | one format; no separate file | build configuration mixed into source |

**Recommendation: P1 now, P2 when the first non-std library package exists.** Under any candidate, the zero-dependency vision (2.1) constrains the following:
- dependencies are Onuri source packages, referenced by local path (vendored);
- there is no registry, no network fetch, no version solving and no binary dependency;
- foreign code enters only through `extern fn` to platform interfaces;
- the dependency graph between packages is a DAG, like the module graph.

## 9. Decisions from round 1

Every reviewer accepted these conditions (section 10); they are part of the proposal.

### 9.1 Export form

Android (JNI, NativeActivity callbacks, A1) and GPU (kernel entry points) need functions that a platform finds by a fixed symbol name. Mangled module paths cannot serve, so there is one export form:

```
// pkg::android::glue
#[export("ANativeActivity_onCreate")]
pub fn on_create(activity: *u8, state: *u8, size: u32) { … }
```

- **Not mangled.** The IR name and the object-file symbol are exactly `sym`. It does not depend on the module path: moving the file does not change the symbol.
- **Unique across the whole program.** Two exports of one symbol, in any modules, are an error naming both files. A symbol may also not be both exported and declared as an `extern fn`, and may not collide with a mangled name.
- **Checked across modules.** Exports are part of the module interface (section 9.2), so a collision is found when the importing module is checked, not at link time.
- **Signature.** C-ABI types only (IR scalars and raw pointers). Panics cannot cross it, since nothing unwinds (RFC-0005 K1, A1).
- **GPU kernels.** A `#![cap(gpu)]` kernel entry uses the same form; its symbol is the name the host passes to the launch API.
- **Roots.** An exported item is never removed as unused (section 9.5).
- **IR.** A function attribute `export("sym")` (IR v0 section 5). That is an IR change through the core lane.

The spelling is provisional (`#[export("sym")]` or Rust-style `extern "C" fn`; section 13, item 1). The meaning above is fixed. Android notes that if this form is still missing when C-ABI callbacks arrive, that becomes an A1 veto.

### 9.2 What a module interface records

Section 5.4 lists signatures, capabilities, layouts and `pub` globals. Round 1 adds:

- **Capabilities and address spaces** are part of every `pub` function's interface (E1–E3, G1, G2). A pointer or view parameter carries its address space, and a mismatch across modules is a type error.
- **Fallibility.** Which `pub` functions return `Result`, so an ignored imported fallible call is `unused_result` (S4, RFC-0005 4.4).
- **Exports** (section 9.1).
- **Generics are checked after instantiation.** A standard-library generic (RFC-0007 G-b) is checked for capabilities once per instantiation, in the module that instantiates it, so `Vec<T>` used from `no_heap` code is rejected there with the caller's file named.
- **Capability errors across modules.** A call from `gpu` code into an imported non-`gpu` function gets the same error as `no_heap`: it names the callee's file and the attribute to add. Indirect allocation through a chain of modules (A→B→C) is reported with the whole chain, like the IR checker's `via` list.

Capabilities stay per file (section 6); there is no package-level `no_heap`.

### 9.3 `pub global var`

- **E8.** A `global var` that an interrupt handler touches needs `critical` in every module that accesses it, not only its own. Code generation is whole-program (U3), so the IR E8 check (IR v0 section 6) already sees every access; this RFC only requires that the frontend error names the accessing file.
- **S1.** Mutable shared state must not leak silently across modules. Two options remain (section 13, item 2): forbid `pub global var` (only `Atomic` and immutable `pub global` may be `pub`), or record in the interface which contexts touch each `pub` global. **Recommended: forbid**, since it needs no new interface data and a module can still offer `pub fn` accessors.

### 9.4 Panic strategy

One panic strategy per image. Only the module that holds `#[entry]` may carry `#![panic(halt|abort)]`; the attribute anywhere else is an error. This narrows RFC-0005 K1 ("per module"): a callee can no longer behave differently from its caller, and the message-free `panic=halt` mode (RFC-0005 4.8) applies to the whole image. On bare metal, `abort` is either an error or a synonym for `halt` (section 13, item 3).

### 9.5 Image size

- **Unused items are removed, guaranteed.** Every item not reachable from `#[entry]`, a handler or an export is absent from the image. A conformance test checks that embedded L1 stays at or under 4 KiB.
- **The standard library is split into modules** (`std::net`, `std::text`, `std::collections`, the grapheme tables) and only the modules a program uses are compiled. A litmus program that uses none of them checks this.

## 10. Debate record (round 1, 2026-12-01)

Paper reviews only: the v0 frontend has no multi-file modules yet, so no litmus program ran.

| Domain | Verdict | Recommendation | Main conditions |
|---|---|---|---|
| Server | no veto | agrees (F1, I1, V1, U2, P1) | S4: interface records fallible functions, negative test across modules; S1: no `pub global var`, or contexts recorded in the interface; S8: extensions per module; std split into modules, only used ones compiled |
| Embedded | no veto | agrees | capabilities in the interface; std generics checked after instantiation; A→B→C allocation test; one panic strategy per image set by `#[entry]`; E8 for `pub global var` across modules; guaranteed dead-item removal (L1 ≤ 4 KiB); capabilities per file |
| Android | no veto | agrees | unmangled export form, unique program-wide, independent of the module path, checked across modules; its absence when C-ABI callbacks arrive becomes an A1 veto |
| AI/GPU | no veto | agrees | address spaces in interface signatures (G2); unmangled kernel entry points (the same export rule); `gpu` → non-`gpu` import error like `no_heap` |

**Moderator summary.** No domain vetoes and all four accept the recommendation. The one condition two domains share is the export form: Android and GPU both need symbols that skip mangling, and it is now section 9.1. The other conditions add data to the module interface or tests to section 11 without contradicting each other; they are sections 9.2–9.5. Server's three open-question answers (one panic strategy per image, tests may reach private items, in-memory interfaces) match embedded's conditions where they overlap. What is left for Lumina is spelling and policy, none of which blocks accepting F1 + I1 + V1 + U2 + P1.

## 11. How this RFC is decided

1. A round-1 debate of the core domains on sections 4–8 (done; section 10). A veto must name a hard constraint (6.4).
2. Litmus before acceptance: the compiler layout of section 2, cut down to `main.onu`, `lexer.onu` and a `no_heap` module, runs on the interpreter with the same trace as the same program flattened into one file, plus negative tests:
   - an import cycle;
   - a private item used from another module;
   - an item-name collision;
   - an extern declared twice with different signatures;
   - a `no_heap` call into a module without `no_heap`, and indirect allocation through A→B→C;
   - a `gpu` call into an imported non-`gpu` function;
   - an address-space mismatch across a module boundary;
   - an ignored imported fallible call (S4);
   - two exports of one symbol in different modules;
   - an extension used in a module that does not import it;
   - `#![panic(..)]` outside the `#[entry]` module;
   - a handler-shared `global var` accessed outside `critical` from another module (E8).
3. Lumina decides. Implementation follows in the v0 frontend (candidate A only).

## 12. Domain requirements

| Domain | Needs from modules |
|---|---|
| Embedded (veto) | §4.1 no initializers; guaranteed dead-item elimination for the 4 KiB L1; per-file `no_heap`; handler uniqueness per image; one panic strategy per image; E8 across modules |
| Server (veto) | incremental checking (U2); std split into modules (net, text, collections) that are compiled only when used; S4 across modules; no silent shared `pub global var` (S1); extensions per module (S8) |
| Android (veto) | A6 no runtime init; unmangled exports for JNI and NativeActivity (A1) |
| AI/GPU (veto) | host and `#![cap(gpu)]` kernel code in separate modules of one package; unmangled kernel entry points; address spaces in interfaces (G2) |
| Network (advisory) | none beyond server's |
| Security (6.6) | no build-time code execution; dependencies by local path only |

## 13. Open for decision

1. **Export spelling.** `#[export("sym")]` on a `pub fn`, or Rust-style `extern "C" fn` with `#[no_mangle]`-like naming. The meaning is fixed (section 9.1).
2. **`pub global var` (S1).** Forbid it (recommended; section 9.3), or record in the interface which contexts touch each `pub` global.
3. **`abort` on bare metal.** An error, or a synonym for `halt` (section 9.4)?
4. **Inline `mod` vs one way (4.3).** Two ways to make a module (file, inline). Keep both, or limit inline `mod` to single-file programs?
5. **"Third-party libraries" in 2.1.** Does an Onuri source package written by someone else count? This RFC assumes it is allowed when vendored as source and built by the Onuri toolchain. Lumina to confirm.
6. **Mangling.** The IR name form for module paths (`@a.b.f`) and whether IR v0's name syntax already admits it.
7. **Re-exports and V2.** When std grows, does it need `pub use` and `pub(pkg)`?
8. **Tests.** Where test modules live and how they see private items. Server: tests may reach private items. Deferred until a test RFC.
9. **Interface files.** Whether U2 interfaces are ever written to disk (separate compilation). Server: in memory is fine for stage 1.

Answered in round 1: one panic strategy per image (section 9.4); capabilities stay per file, with no package-level `no_heap` (section 9.2).

## 14. References

- ADR-0004@e1ef940 (core item 5, graduation criterion 3) · RFC-0002@e1ef940 §3 · ADR-0003@e1ef940
- CONSTITUTION@e1ef940 2.1, 4.3–4.6, 6.4, 6.6 · spec/syntax-v0.md@e1ef940 §3, §6 C · spec/ir-v0.md@e1ef940 §2
- RFC-0001@e1ef940 4.3, §10 · RFC-0004@e1ef940 · RFC-0005@e1ef940 K1 · RFC-0006@e1ef940 L2 · RFC-0007@e1ef940 G-b
- `domains/*/VALUES.md`@e1ef940 (E1, E3, E5, E9; S preferences; A6; G1)
- Prior art: Rust modules and crates (2018 path changes); Go packages (no import cycles, export data); Zig `@import`; OCaml `.mli` interfaces; Swift modules

## 15. Implementation status (v0 frontend)

Implemented in `interp/src/front/modules.rs` (spec: syntax-v0 section 3, "Packages and modules"; IR: ir-v0 section 5, `export("sym")`). Tests: `interp/tests/modules.rs` with fixtures in `interp/tests/modules/`; `package_keeps_exported_symbols` and `package_matches_the_interpreter_natively` in `cg-x64/tests/oracle.rs`; `package_runs_on_the_simulator` in `cg-thumb/tests/qemu.rs`.

| Section | Status |
|---|---|
| 4.1 no module initializers | Holds: a module is items only; globals keep literal initializers. |
| 4.2 erased before IR | Done. Items of the root `pkg` keep their names, every other module's items become `pkg.a.b.name` (types too, so drop glue is `@drop.pkg.a.T`), and exports are `sym`. Backends are unchanged except for the export symbol table. |
| 4.3 externs | Done: never namespaced, never `pub` or imported (each calling file declares its own), and two declarations that differ are an error naming both files and the part that differs. Parameter names are not compared. Capabilities are, including one inherited from a file's `#![cap(no_heap)]`: an extern is one IR declaration whose `no_heap` the IR checker reads for every caller, so silently merging a `no_heap` and a plain declaration would either let `no_heap` code call an allocating host function or reject `no_heap` callers. The error says where the capability comes from and that `#[cap(no_heap)]` on the other declaration fixes it. An extern may not share its name with an item of the root module (whose IR names are unmangled) or an export. |
| 4.4 program-wide uniqueness | Done for `#[entry]`, `interrupt(N)` handlers and exported symbols. `event(name)` handlers are not in the v0 frontend. `#[entry]` is allowed only in `main.onu` ([ADR-0006](../docs/adr/0006-stage-1-decisions.md); see "Where `#[entry]` may live" below). |
| 4.5 deterministic order | Done: files sorted by path, modules lowered in path order, items in declaration order. |
| 4.6 no build-time execution | Holds: the build only reads regular `.onu` files under the package directory. `load_dir` never follows a symbolic link (a link could leave the directory or loop); a link that would be a module (a `.onu` file or a directory) is an error, any other link is ignored. |
| 5.1 F1 | Done: `main.onu` or `lib.onu` is `pkg`, `a/b.onu` is `pkg::a::b`, and a directory without a file of its name is a path segment. File and directory names must be identifiers. |
| 5.2 I1 | Done: `use pkg::a::b;`, `as`, and `use pkg::a::{x, y as z};` (a group is the same as one `use` per name; added for shorter import lists). Paths in code: `m::f(…)`, `m::E::V` (patterns too), `m::T`, `pkg::a::x`. No globs, `super`, `self::` or `pub use`. `pkg` is reserved: it cannot name an item, an inline module or an import (`use pkg::a as pkg;`). |
| 5.3 V1 | Done for items: private unless `pub`; enum variants follow their enum; a `pub` fn or global naming a private type is an error naming the type. **Deferred:** private struct fields (fields are still visible to every module that can name the type). |
| 5.4 U2 + U3 | Done in memory (item 9): modules are resolved and checked in import order against `Interface` records, then the whole tree is lowered into one IR module. A test changes a dependency's body (including into one that fails its own check) and shows the interface and the dependent's check result unchanged, and that a signature change does change it. Interfaces are not written to disk and nothing is cached between builds yet. |
| 6 inline `mod` | **Unchanged:** inline `mod` items still share their file's namespace, as in v0 (candidate C only). |
| 6 `#![cap(no_heap)]` | Done: per file, never flowing into other files. A `no_heap` or `gpu` function calling an imported function needs the capability in the callee's interface; the error names the callee's file and the attribute to add. A→B→C is reported at the first edge that breaks it. `#![cap(gpu)]` as a file attribute does not exist in the v0 parser (only `#[cap(gpu)]` on functions). |
| 6 extensions (S8) | Not applicable yet: no extension mechanism exists. |
| 7 resolution | Done: one namespace per module (items, imports, child modules); lookup locals → items → imports → built-ins; private access names the defining file and the fix. A module depends on what its paths name: the expanded `use` paths and code paths walked down the module tree, ending in a module or in an item of one, so `use pkg::{a, b};` depends on `a` and `b`, not on the root. A path that names neither is "no module `pkg::x`" with the nearest modules and `pub` items (by edit distance) as candidates, never a dependency. A bare name that another module offers gets "not in scope; import it" with the `use` line only when the module's own check fails on that name, so an unimported module's item never hides a built-in. A module's check sees every type of the modules it reaches (layouts) but only the functions and globals it names, so a root item or an export, whose IR names are bare, is not callable without an import. The root's names are bare in IR, so they may not be built-in names: a root function or an extern named like a built-in function (`lower::BUILTIN_FNS`) and a root type named like a built-in type a program may define (`lower::BUILTIN_TYPES`: `Waker`) are module errors; otherwise a module that does not import the root's `Waker` would be checked against the built-in and run with the root's type. A submodule's item may take either name (it is mangled), and a single file may define its own `Waker` (one namespace, so check and run agree). A path through an unimported name (`E::B` in a pattern) gets the same "import it" hint as the bare name. |
| 8 packages and dependencies | **Deferred (recorded, not decided):** only the package directory is compiled; there is no `--dep name=path`, no other package and no manifest. `use std::…` is an error: std is not split into modules, and its types stay built in. |
| 9.1 export form | Done with the spelling `#[export("sym")]` on a `pub fn` (item 1, as recommended): IR attribute `export("sym")` with IR name `@sym`, checked by the verifier; C-ABI signature (integers, floats, `bool`, raw pointers; the error prints the type as written); unique across the program (two exports of one symbol name both files and lines) and colliding with no extern, function or global name. Symbols the backends' runtimes define are reserved (`modules::RESERVED_SYMBOLS`: `_start`, `dec`, `prepend`, and the Thumb vector, host and 64-bit helper routines), and so are built-in function names (`lower::BUILTIN_FNS`), which a root function or an extern cannot take either: a call of one always lowers as the built-in. cg-x64 and cg-thumb put each export in the ELF `.symtab` (Thumb bit set on Thumb). GPU kernel entry points via exports are not exercised: the GPU backend does not exist yet. |
| 9.2 interface contents | Done: `pub` signatures with capabilities and pointer address spaces (an address-space mismatch across modules is a type error in the caller's file), `Result` returns (an ignored imported fallible call is `unused_result` in the caller's file), full type layouts with the private types and destructors they need, `pub` globals, exports, and the names of private items (for diagnostics). Built-in generics (`Atomic<T>`, `Volatile<T>`, `Option<T>`, `Result<T, E>`) are checked per instantiation in the instantiating module, as before. |
| 9.3 `pub global var` | Forbidden (item 2, as recommended). E8 across modules is checked by the IR checker on the whole program; `Package::check` names the file of each error's function. |
| 9.4 panic strategy | Done in the frontend: `#![panic(halt|abort)]` is accepted only in the file that holds `#[entry]` and recorded as `Package::panic`. Nothing lowers it yet (IR v0's module attribute is not implemented by the interpreter or backends). Item 3 (`abort` on bare metal) stays open. |
| 9.5 image size | **Deferred:** the frontend does not yet remove unreachable user items, and std is not split into modules. The IR `export` attribute marks the roots it will have to keep. |
| 11 litmus | `interp/tests/modules/calc` (root, `lexer`, `eval`, a `no_heap` `backend::enc`) gives the same outputs as `calc.flat.onu`, the same program in one file, on the interpreter, natively on x86-64 and on thumb-sim. Negative tests cover every case in section 11 except the extension case (no mechanism yet). |

Open items settled here toward the conservative option (ADR-0005): item 1 `#[export("sym")]`; item 2 forbid `pub global var`; item 6 mangling `pkg.a.b.f` with the root's items unmangled (IR v0 names already admit dots); item 9 interfaces in memory. Items 3, 4, 5, 7 and 8 are unchanged.

**Where `#[entry]` may live** (found in review of the implementation; decided by [ADR-0006](../docs/adr/0006-stage-1-decisions.md), option (a)): `#[entry]` is allowed only in `main.onu`, and a `lib.onu` package has none. Implemented: the frontend rejects an `#[entry]` in any other file, inline modules of other files included, with a `module` error at the function's line that names the file and carries a `fix` field. In a program the fix says to move the function to `main.onu`; in a library (root `lib.onu`) it says to remove the `#[entry]`, since a library has no entry. An `#[entry]` in an inline module of `main.onu` is accepted (candidate C). So `main.onu` is the one place to look for a program's entry and its panic strategy (9.4). Test: `entry_only_in_main_onu` in `interp/tests/modules.rs`. Before the decision, the frontend accepted an `#[entry]` in any one module; sections 2 and 8 (P1: "`main.onu` (program)") already suggested the root.
