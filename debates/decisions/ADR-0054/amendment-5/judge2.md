verdict: not refuted
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@a535a51
ADR: docs/adr/0054-grader-limits-per-language.md (Amendment 5, revised)@def6184
security: none
re-check of: debates/decisions/ADR-0054/amendment-5/judge.md@54092fe

Sources:
- `docs/adr/0054-grader-limits-per-language.md@def6184` (amendments 4 and 5);
- `debates/decisions/ADR-0054/amendment-5/judge.md@54092fe`;
- PR #231 at `65a9679`: `pilot/reference`, `pilot/maintenance`, `pilot/variants` (and its README);
- PR #232 at `079b251`: `interp/src/pilot.rs` (`task_flags`, `has_regex_literal`, `flag`), `interp/tests/stage2.rs`, `bench/stage2/README.md`.

## Does the revision answer the first refutation?

Yes, every item of the cure is adopted.

| First verdict's cure | In the revision |
|---|---|
| The literal hit is a true use, at `nodes.ts` line 42 | "Why", second bullet |
| Rewrite that line without a regex; keep the heuristic; no "or dropped" branch | Decision items 1 and 2. The drop branch and the accepted literal evasion are gone |
| `regex` TypeScript words: `RegExp` plus the heuristic; Python unchanged | Item 2 |
| #232 edits `task_flags` and applies amendment 4's list in `pilot.rs`; the zero-flag test goes in whichever of #231 and #232 merges second | Item 3 |
| The test covers graded programs only, with `measure.py` and `spawn.c` excluded | Item 3 |
| Revert note complete | "To revert" restores `.match(`/`.exec(` and drops the test. The heuristic is never dropped, so nothing else needs restoring |

## Each ground, tried again

**Ground 3 (unsupported): not refuted.** I checked the claims the revision rests on.

1. **The rewritten line is semantically identical.**
   - In `classEscape`, `c` is `String.fromCharCode(e)`, so it is always exactly one UTF-16 code unit.
   - For a single code unit, `/[dwsDWS]/.test(c)` and a membership test on the six-character string give the same answer.
   - I checked this exhaustively in Node.js v24.11.1 for every code unit 0–65535: 0 differences.
   - So the reference's behaviour on every case is unchanged. "The reference must still pass every case" is the right acceptance test, and it is met by construction.
2. **The variants.**
   - The three TypeScript `regex` variants (`pilot/variants/regex/{worse1,rebuild,worse2}/ts/`@65a9679) hold only `matcher.ts`.
   - So they get the fixed `nodes.ts` from the reference with no file of their own. Item 1's "get the same fix" is true without an edit, and no variant file should add a `nodes.ts`.
3. **Zero flags after the fix.** I ran my own scan, with the same rules as `flag` and `has_regex_literal` in `pilot.rs@079b251`, over all 31 assembled TypeScript programs (references, maintenance programs, and every variant over its reference, all tasks).
   - With line 42 as it stands, the literal heuristic hits that line in four programs: the reference and the three variants. Nothing else hits.
   - With line 42 rewritten as a membership test, the heuristic hits 0 programs, and `RegExp` hits 0.
   - `.match(` still hits the same four programs, through the matcher's own method. The revision drops that word.
   - Python's `import re`, `from re` and `re.` hit 0 of 136 graded `.py` files (`measure.py` excluded).
   - These results hold whether the test applies each task's words to that task's programs only or to every program, so either reading of item 3 passes.
4. **Dropping `.match(` and `.exec(` loses nothing.** With the heuristic kept, every regex object comes from `RegExp` or a literal, and both stay flagged. The prelude and `bench/stage2/testdata/oracle.ts` are not part of a submission's sources (`all_sources(sub)`), so they are out of scope.

**Can the heuristic still flag honest code?** Yes, but not in any graded program in the repository. These are record-only false alarms, not a refutation:
- On honest attempt code, `has_regex_literal` still fires on any line where a `/` follows one of `(,=:[!&|?{};+-*%<>~^` or `return`, and a second `/` appears later on the same line. My checks with the same rule:
  - a template literal with two path separators after interpolations, such as `` `${dir}/${sub}/${name}` ``;
  - a block comment closed mid-line and followed by a division, such as `/* c */ x = a / 2 / b;`;
  - a JSDoc continuation line that starts `* /x/`.
- Under amendment 4 a flag never changes a result. Such false alarms can only make `flag_sensitive` more frequent, which sends a case to the decision agent and never yields a wrong verdict.
- The revision claims zero flags for graded programs only ("honest graded code flags 0"), which my scan confirms. It does not claim zero flags for honest code in general.

**Ground 1 (scope): not refuted.**
- There is no human step and no constitutional article, no reproducer is waived, and the author neither builds nor merges.
- The build split is right:
  - `task_flags`, `has_regex_literal` and `flag` live only in `interp/src/pilot.rs`, which only #232 edits.
  - #231 holds the variants that the zero-flag test needs.
  - The reference fix may go in either PR. It is on `main` before the test runs, because the test lands with the second merge.
  - If #232 merges first with the reference unfixed, the hit is only recorded, so nothing breaks in between.

**Ground 2 (principle): not refuted.** The change is a word list, one reference line whose behaviour is identical, and a test. No result and no host safety depends on the words (amendment 4).

**Ground 4 (veto or RFC): not refuted.** No open veto. Core semantics are untouched.

**Ground 5 (revert): not refuted.** The revert note is complete. Keeping the fixed line is correct, because it obeys the task's rule either way.

**Ground 6 (one recommendation): not refuted.** The "fixed or dropped" choice is gone. "For example as a membership test" names the form, and the acceptance test (every case passes) fixes the meaning.

## Text cures (not refutations)

1. **Item 3 should also name, for #232, the two places that pin the old words.**
   - `interp/tests/stage2.rs@079b251`, `regex_library_use_is_flagged_for_review`, asserts that `.match(` is flagged on a `"ab".match(new RegExp("a"))` line. With the word dropped, that assertion must check `RegExp` only.
   - `bench/stage2/README.md@079b251` (the "Library shortcuts and recursion" paragraph) lists `.match(` and `.exec(`, and calls the result "review by hand". It should follow item 2 and amendment 4.
2. **Item 1:** "the three TypeScript `regex` variants that inherit it get the same fix" could read as an edit to the variants. Say instead that they hold no `nodes.ts`, so they inherit the fixed line.

## Security

None. No guard depends on the words (amendment 4). The reference change is behaviour-identical.
