# selfhost: compiler components written in Onuri

The Rust compiler is the bootstrap. Its components move to Onuri one at a time (RFC-0002 §3.2). Each moved component must give output identical to the Rust one on the oracle suite (RFC-0010, core lane; ADR-0010 criterion 3b).

| Package | Mirrors | Checked by |
|---|---|---|
| `thumb2/` | `cg-thumb/src/inst.rs` (`try_encode`) and `cg-thumb/src/asm.rs` (`Asm::finish`) | `cg-thumb/tests/selfhost.rs` |

## The contract for a component

1. **It mirrors a named Rust module.** The package's `main.onu` names the Rust module it mirrors. Each file names the Rust file it follows. The Rust module stays the reference: when its behaviour changes, the Onuri package changes in the same PR, or the comparison test fails.
2. **Its comparison test sits beside that crate**, in the crate's `tests/`. The test:
   - runs the package on the interpreter and as a native executable (`cg-x64`);
   - runs on the crate's whole oracle suite, plus extra cases for every error path the oracle does not reach;
   - compares the output with the Rust module's output word for word.

   A mismatch or a failed run fails the test. No case is skipped. Long interpreter runs may be sampled in the default `cargo test`, but a CI job runs them in full and greps a fixed pass line.
3. **The wire format is documented on the Rust side.** The function that serializes the Rust component's input (for `thumb2`: `Asm::to_words` and `inst_to_words`) carries the format in its doc comment. The Onuri side refers to it and does not restate it.
4. **Packages are ordinary Onuri programs.** They use the language as it is: v0 syntax, candidate A, the stage-1 collections without views into `Vec`. Where the language falls short, the PR records the friction as a finding and does not hack around it.

## thumb2

- **Input:** the words of `Asm::to_words`, given through `input(i)`. The first word `0xFFFFFFFF` selects list mode, which encodes single instructions (`inst_to_words`) on their own.
- **Output:** the code bytes and every label offset, or the first error with `cg_thumb::Error`'s kind and value.
- **Not yet moved:** the ELF writer (`cg-thumb/src/elf.rs`: header, vector table, symbol table). The label offsets in the output are what the vector table needs.

```sh
cargo test -p cg-thumb --test selfhost                     # natively in full, interpreter sample
ONURI_SELFHOST_FULL=1 cargo test --release -p cg-thumb --test selfhost -- --nocapture
```
