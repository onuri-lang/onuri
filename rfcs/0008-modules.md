# RFC-0008: Modules and multiple files

- **Status:** Draft
- **Author:** core lane (drafted for Lumina)
- **Reviewers:** core domains (embedded, server; Android and AI/GPU when they reopen) with veto; network advisory; security (CONSTITUTION 6.6)
- **Depends on:** RFC-0001 (candidate A by ADR-0003), RFC-0004 (`E::V` paths), RFC-0005 (`panic` per module), RFC-0007 (std-only generics), PR #28 (`#![cap(no_heap)]`)
- **Decides:** how files map to modules, imports and paths, visibility, the compilation unit, name resolution, and the minimum a package needs in stage 1

## 1. Summary

**One file is one module.** The directory tree under a package root is the module tree, with no declarations needed. Inline `mod m { … }` stays as a child module inside a file. Items are **private to their module by default**; `pub` makes them visible to the whole package. Every path is absolute: it starts at `pkg` (this package), `std`, or a dependency's name. `use` imports a named item or module; there are no globs and no relative paths. Imports between modules form a **DAG** (no cycles), so each module can be checked against its imports' interfaces only. Stage 1 still lowers the whole program to one IR module: modules are erased into mangled names before IR (CONSTITUTION 4.5). A package is a directory with a root file, `std` is implicit, and there is no manifest until a second package exists.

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
2. **Modules are erased before IR.** An item lowers to an IR name derived from its module path (for example `@lexer.next`; the exact mangling must fit IR v0's name syntax). IR v0 is unchanged. *(4.5)*
3. **Externs are not namespaced.** `extern fn` names the host or platform symbol, which is global. Two declarations of the same extern anywhere in a program must have identical signatures and capabilities, or it is an error. *(E7, host model, IR v0 §6)*
4. **Program-wide uniqueness stays where the platform requires it:** exactly one `#[entry]`; one handler per `interrupt(N)` and per `event(name)`.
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

**Recommendation: U2 for semantics, U3 for code generation in stage 1.** A module's interface is: its `pub` items' signatures and capabilities, the layout of every type a `pub` item exposes (private fields included, since sizes leak), and its `pub` globals. A change that keeps the interface unchanged rechecks only that module. Code generation stays whole-program into one IR module, which also covers RFC-0007's std-only monomorphized generics. Separate code generation per module waits for a backend that needs it.

## 6. Interaction with existing rules

- **Inline `mod m { … }`** stays: it is a child module of its file (`pkg::file::m`). Single-file programs (litmus, pilot and benchmark tasks) need it. Its names stop being global: outside code writes `m::f` or `use pkg::file::m::f`. Two litmus files use `mod` today; both are candidate-C records (`#![memory(rc)]`), and the migration is mechanical. Candidate C's rule "a module (file) may start with `#![memory(rc)]`" now means exactly that, and inline `mod` keeps working.
- **`#![cap(no_heap)]` (PR #28)** keeps its meaning: it applies to every `fn` and `extern fn` in its file or inline module, nested inline modules included. It does **not** flow into other files (directory children); each file says its own, so one file is enough to read its rules. Calling an imported function from `no_heap` code checks the callee's capability from its module's interface. The error names the callee's file and the attribute to add, the fix the pilot failures needed (RFC-0001 §10). `#![cap(gpu)]` and `#![panic(..)]` are module attributes under the same rule.
- **Panic strategy.** RFC-0005 K1 allows `panic=halt|abort` per module. One image may mix them, but a call from a `halt` module into an `abort` module keeps the callee's strategy. *(Open question 3.)*
- **Domain extensions (CONSTITUTION 4.6).** An extension (queries, circuits, shells) is imported like a module (`use std::ext::sql`) and is active only in the module that imports it. It never applies package-wide, so a file shows every extension it uses. The extension mechanism itself is a later RFC; this RFC only reserves the attachment point and the per-module scope.

## 7. Name resolution and uniqueness

- **One namespace per module.** Types, functions, globals and child modules share it. Two items with the same name in one module are an error, and so is an import that collides with a local item. There is no shadowing between items.
- **Lookup of a bare name:** local bindings, then items of the current module, then `use` imports, then the prelude. A path `a::b::c` resolves `a` the same way, then walks down. `E::V` (RFC-0004) is a path into enum `E`.
- **Across modules, names repeat freely:** `lexer::next` and `parser::next` coexist. Uniqueness is now per module path, except for section 4 items 3–4.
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

## 9. How this RFC is decided

1. A round-1 debate of the core domains on sections 4–8. A veto must name a hard constraint (6.4).
2. Litmus before acceptance: the compiler layout of section 2, cut down to `main.onu`, `lexer.onu` and a `no_heap` module, runs on the interpreter with the same trace as the same program flattened into one file, plus negative tests:
   - an import cycle;
   - a private item used from another module;
   - an item-name collision;
   - an extern declared twice with different signatures;
   - a `no_heap` call into a module without `no_heap`.
3. Lumina decides. Implementation follows in the v0 frontend (candidate A only).

## 10. Domain requirements

| Domain | Needs from modules |
|---|---|
| Embedded (veto) | §4.1 no initializers; dead-item elimination for the 4 KiB L1; per-file `no_heap`; handler uniqueness per image |
| Server (veto) | incremental checking (U2); std split into modules (net, text, collections) that are compiled only when used |
| Android, AI/GPU (veto when reopened) | A6 no runtime init; host and `#![cap(gpu)]` kernel code in separate modules of one package |
| Network (advisory) | none beyond server's |
| Security (6.6) | no build-time code execution; dependencies by local path only |

## 11. Open questions

1. **Inline `mod` vs one way (4.3).** Two ways to make a module (file, inline). Keep both, or limit inline `mod` to single-file programs?
2. **"Third-party libraries" in 2.1.** Does an Onuri source package written by someone else count? This RFC assumes it is allowed when vendored as source and built by the Onuri toolchain. Lumina to confirm.
3. **Panic strategy per module vs per image** (RFC-0005 K1): must one image use a single strategy?
4. **Package-level capability.** Should an embedded package declare `no_heap` once, or does each file keep saying it?
5. **Mangling.** The IR name form for module paths (`@a.b.f`) and whether IR v0's name syntax already admits it.
6. **Re-exports and V2.** When std grows, does it need `pub use` and `pub(pkg)`?
7. **Tests.** Where test modules live and how they see private items, deferred until a test RFC.
8. **Interface files.** Whether U2 interfaces are ever written to disk (separate compilation), or stay in memory.

## 12. References

- ADR-0004@e1ef940 (core item 5, graduation criterion 3) · RFC-0002@e1ef940 §3 · ADR-0003@e1ef940
- CONSTITUTION@e1ef940 2.1, 4.3–4.6, 6.4, 6.6 · spec/syntax-v0.md@e1ef940 §3, §6 C · spec/ir-v0.md@e1ef940 §2
- RFC-0001@e1ef940 4.3, §10 · RFC-0004@e1ef940 · RFC-0005@e1ef940 K1 · RFC-0006@e1ef940 L2 · RFC-0007@e1ef940 G-b
- `domains/*/VALUES.md`@e1ef940 (E1, E3, E5, E9; S preferences; A6; G1)
- Prior art: Rust modules and crates (2018 path changes); Go packages (no import cycles, export data); Zig `@import`; OCaml `.mli` interfaces; Swift modules
