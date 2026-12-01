# RFC-0002: Stage 1 scope

- **Status:** Decided (ADR-0004, 2026-12-01)
- **Author:** coordinator (drafted for Lumina)
- **Decides:** the scope of stage 1, a constitution amendment (3.1), and an amendment to ADR-0002 (self-hosting)

## 1. Summary

Stage 0 met all four graduation criteria (README, "Graduation criteria status"). This RFC proposes the following for stage 1:

1. **Two domains in parallel: embedded and server.** This needs an amendment to CONSTITUTION 3.1.
2. **Backends written in Rust that generate machine code directly:** Cortex-M Thumb-2 and x86-64 Linux. No LLVM, no C.
3. **A core-language track in stage 1**, whose goal is a language a compiler can be written in.
4. **Self-hosting starts earlier than ADR-0002 says.** Parts of the backend move to Onuri from stage 2.

## 2. Motivation

- **Two domains.** Stage 0 showed that the memory model and the capability check hold for all four core domains. Embedded is the readiest domain: its L1 and L2 already run under candidate A. Server is the domain the most users need. With independent lanes of agents, two domains cost about as much wall-clock time as one.
- **Direct code generation** keeps the zero-dependency vision (CONSTITUTION 1, 2.6). It also gives full control over the semantics the IR fixes: trap or wrap overflow, volatile, atomics with scopes, no hidden work. LLVM would be a large dependency, and a C backend would have to fight C's undefined behaviour.
- **Core track.** A backend needs more than v0 has: structs, enums, error handling, text, collections, modules. Writing a compiler in Onuri needs the same features. Choosing features by "can a compiler be written in it" puts them in a useful order.
- **Earlier self-hosting.** An agent writing an Onuri compiler in Onuri is the hardest realistic benchmark of the AI-first hypothesis. The stage-0 benchmark showed a ceiling effect (`bench/results/2026-12-01/`) and needs exactly that kind of harder task.

## 3. Proposal

### 3.1 Constitution 3.1, amended

> 3.1 **At most two domains at a time.** A domain starts implementation only when the stage that opens it says so. Each open domain has its own graduation criteria, and a third domain opens only after one of the open domains has met its criteria.

The version moves from v0.1 to v0.2.

### 3.2 ADR-0002, amended

- **Decision 2 becomes progressive self-hosting.** The Rust compiler stays the bootstrap. From stage 2, components move to Onuri, one at a time. Each moved component must produce output identical to the Rust one on the oracle suite. The full self-hosting procedure (stage1/stage2 identical output) stays as written. Its target moves from "after 1.0" to "when every component has moved", with no fixed version.
- Decisions 1, 3, 4 and 5 are unchanged. The IR interpreter stays in Rust as the independent oracle.

### 3.3 Stage 1 plan

The stage-1 plan is in ADR-0004: tracks, budget, graduation criteria and stop lines.

## 4. Alternatives considered

- **Embedded only.** This keeps 3.1 as written but takes about twice the wall-clock time.
- **All four core domains at once.** The GPU backend (SPIR-V/PTX) and Android (NDK, ARM64) are large, so this carries the highest design risk.
- **A C backend or LLVM.** It would be faster to build but conflicts with the zero-dependency vision.
- **Core language first ("stage 0.5"),** and the backend written in Onuri from the start. This means no native execution for a long time.
- **Self-hosting after 1.0.** That was the plan before; it loses the hardest benchmark.
