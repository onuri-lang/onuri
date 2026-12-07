verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@a535a51
ADR: docs/adr/0054-grader-limits-per-language.md (Amendment 5)@3b82882
security: none
re-check of: none

## Ground 3 (holds): the regex-literal hit is not on honest code

Amendment 5's "Why" puts two hits on the honest TypeScript `regex` reference: `.match(` and the regex-literal heuristic. It then treats the heuristic as a false alarm to be "fixed so the TypeScript reference does not trip it, or dropped" (item 2). The first hit is a false alarm. The second is not.

**Counterexample.** `pilot/reference/regex/ts/nodes.ts@0fe0c15`, line 42, the escape-class check, builds a JavaScript regular expression from a literal (`/[dwsDWS]/`) and calls `.test(` on it. `pilot/tasks/regex.md@ec28088` (lines 13–14) forbids "a regular-expression library (… JavaScript `RegExp` …)". By the amendment's own premise, "a JavaScript regular expression exists only through `RegExp` … or a regex literal". So the heuristic is reporting a real use of the forbidden library, not a false alarm. The three TypeScript variants on #231 (`pilot/variants/regex/{rebuild,worse1,worse2}/ts/`@65a9679) contain only `matcher.ts`, so they get this line from the reference.

**Why it decides the case.** The amendment rests on "honest code flags 0", and here the dishonest line is in the reference. The leftover choice in item 2 cannot be met as written:
- No heuristic can stop flagging this line and still flag a regex literal, because the line is a regex literal.
- So the build would drop the heuristic. In TypeScript, `RegExp` alone then flags only the constructor or type. The common form, `/…/.exec(s)` and the like, would pass unflagged.
- Python keeps `import re` / `from re` / `re.`, so the regex task becomes asymmetric between the two languages.

"Helps only the native language, so it is safe for 4c" is true. But amendment 4 item 4 (`ADR-0054@ec28088`) says that argument does not cover the probe's verdict or 4b. `flag_sensitive` exists to cover those two. An unflagged TypeScript regex-literal pass on `regex` counts as a pass in both of the guard's verdicts, so the probe and 4b would never see it. That is a needless loss, because a cure exists that keeps the heuristic:

**Scan (my own, the same rule as `flag` and `has_regex_literal` in `interp/src/pilot.rs@079b251`, over `pilot/` at #231's head 65a9679: reference, maintenance, variants).**
- Amendment 5's `regex` TypeScript word `RegExp`: 0 files.
- Python's `import re`, `from re`, `re.`: 0 files.
- The literal heuristic: one file, `reference/regex/ts/nodes.ts:42`, the line above. No variant's own file trips it.
- So if that one line is rewritten without a regex (for example a membership test on the string `"dwsDWS"`), the heuristic flags 0 honest files and can stay.
- With the heuristic kept, dropping `.match(`/`.exec(` loses nothing: such calls act on a regex object, and a regex object needs `RegExp` or a literal, both of which stay flagged.

## The other grounds and the attack points

1. **Scope (ground 1): not refuted.** There is no human step, no constitutional article, no waived reproducer, and the author does not build or merge.
   - Where the code lives (attack 1): the forbidden-library words (`task_flags`), the literal heuristic (`has_regex_literal`), the shared lists and `flag` are all in `interp/src/pilot.rs`. On `main`@ec28088 that file still has `.match(` and `.exec(`.
   - #232 (`bench/grader-limits`@079b251) is the PR that edits that file and its word lists. #231 (`bench/stage2-texts-limits`@65a9679) does not touch `pilot.rs`; it carries the variants, texts, README and `interp/tests/stage2_limits.rs`.
   - So item 3, "What PR #231 must do: apply items 1 and 2", sends the code change to the wrong PR.
   - The zero-flag test needs both: the words from #232 and the variants from #231. It belongs in whichever of the two merges second.
   - #232's lists are also still the pre-amendment-4 ones. `Command`, `open(` and `spawn` hit many honest files in my scan (the Rust readers and commands, the billing and conntrack Python, sched in Python and TypeScript). So the test fails until #232 applies amendment 4's list. That is a text cure, not a refutation.
2. **Principle (ground 2): not refuted on its own.** Dropping the heuristic is a record-only loss, and no host safety depends on the words.
3. **Attack 3 (`re.`): no hit.** `flag` does not match a word that starts with an identifier character when that character follows one (`src[..i]` must not end in an identifier character). So `score.` and `are.` do not match `re.`. The scan found 0 Python files.
4. **Attack 4 (the pre-ADR words): 0 is achievable.**
   - Amendment 4's single list across references, maintenance programs and variant programs flags 0 files, with Python's `sys.setrecursionlimit(` exemption applied as in `grade_python`. That list is the words from before ADR-0054, including `sys.`, `os.`, `process.` and `fs`, plus the qualified additions.
   - The only hits under `pilot/variants` are in `pilot/variants/measure.py` (`os.`, `sys.`, `subprocess`). That file is the builder's measuring tool, not a graded program.
   - So the test must scan graded programs only, not tools such as `measure.py`, `spawn.c` or the README. Otherwise it fails for a reason unrelated to the words.
5. **Revert (ground 5): incomplete.** "To revert" restores `.match(` and `.exec(` and drops the test. If item 2 drops the heuristic, the revert does not bring it back. With the cure below, nothing is dropped and the note is complete.
6. **One recommendation (ground 6): not refuted.** "Fixed or dropped" is conditional on a test, but ground 3 already covers it.

## Cure (for the revision)

- **"Why" and item 2.** State that the literal-heuristic hit is a true use of a regex literal, at `pilot/reference/regex/ts/nodes.ts` line 42, in the escape-class check. Rewrite that line in the reference without a regex. Keep the heuristic. With that line fixed, it flags 0 honest files. Remove the "or dropped" branch and the accepted literal evasion.
- **Item 1.** Keep: `regex`'s TypeScript words are `RegExp` alone, plus the heuristic. Python's words stay.
- **Item 3 (who builds).** #232 changes `task_flags` in `interp/src/pilot.rs` and applies amendment 4's single list there. The zero-flag test goes into whichever of #231 or #232 merges second, because it needs #231's variants. The reference fix may go in either. #231's README records the scan's result.
- **Item 2's scope.** The test scans graded programs (`pilot/reference`, `pilot/maintenance`, the variant programs under `pilot/variants/<task>/<kind>/<lang>/`), each variant assembled over its reference. It excludes builder tools such as `pilot/variants/measure.py` and `spawn.c`.
- **To revert.** Also restore the reference line (if wanted). The heuristic is no longer dropped, so nothing else needs restoring.

## Security

None. No guard depends on the words (amendment 4), and the change is record-only.
