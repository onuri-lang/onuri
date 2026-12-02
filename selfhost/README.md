# selfhost: compiler components written in Onuri

The Rust compiler is the bootstrap. Its components move to Onuri one at a time (RFC-0002 §3.2). Each moved component must give output identical to the Rust one on the oracle suite (RFC-0010, core lane; ADR-0010 criterion 3b).

| Package | Mirrors | Checked by |
|---|---|---|
| `thumb2/` | `cg-thumb/src/inst.rs` (`try_encode`), `cg-thumb/src/asm.rs` (`Asm::finish`) and `cg-thumb/src/elf.rs` (`write_with_labels`) | `cg-thumb/tests/selfhost.rs` |

## The contract for a component

1. **It mirrors a named Rust module.** The package's `main.onu` names the Rust module it mirrors. Each file names the Rust file it follows. The Rust module stays the reference: when its behaviour changes, the Onuri package changes in the same PR, or the comparison test fails.
2. **Its comparison test sits beside that crate**, in the crate's `tests/`. The test:
   - runs the package on the interpreter and as a native executable (`cg-x64`);
   - runs on the crate's whole oracle suite, plus extra cases for every error path the oracle does not reach;
   - compares the output with the Rust module's output word for word.

   A mismatch or a failed run fails the test. No case is skipped. Long interpreter runs may be sampled in the default `cargo test`, but a CI job runs them in full and greps a fixed pass line.
3. **The wire format is documented on the Rust side.** The function that serializes the Rust component's input (for `thumb2`: `Asm::to_words`, `inst_to_words` and `elf::to_words`) carries the format in its doc comment. The Onuri side refers to it and does not restate it.
4. **Packages are ordinary Onuri programs.** They use the language as it is: v0 syntax, candidate A, the stage-1 collections without views into `Vec`. Where the language falls short, the PR records the friction as a finding and does not hack around it.

## thumb2

The whole `cg-thumb` back end after lowering: assembler, encoder and ELF writer (header, vector table, symbol table). Words come in through `input(i)`; the first one picks the mode.

| Mode | Input | Output | Compared with |
|---|---|---|---|
| image | `0xFFFFFFFE`, `elf::to_words`, `Asm::to_words` | `0 <byte count> <byte>*`: the ELF file | `lower::Image::elf` (`elf::write_with_labels` of `Asm::finish`'s code) |
| code | `Asm::to_words` | the code bytes and every label offset | `Asm::finish` |
| list | `0xFFFFFFFF <count>`, `inst_to_words` each | each instruction's bytes | `try_encode` |

Every mode gives the first error as `1 <kind> <value>`, with `cg_thumb::Error`'s variant number (1 to 7) as the kind. Kind 8 is not a `cg_thumb::Error` variant: it reports input the Rust serializers cannot produce (see `encode.onu`); the test reaches it with a symbol name that runs past the input. `lower::lower_traced` returns the two streams of the image mode (`AsmTrace`).

The test runs every oracle image, the embedded litmus images (L1 from IR and from Onuri, L2) and the `calc` package (an exported symbol) in image mode, and reports a mismatch with its byte offset in the file. Image cases built in the test cover the ELF writer's other bases, table sizes, symbol tables and errors; assembler cases and an instruction sweep cover the other two modes.

```sh
cargo test -p cg-thumb --test selfhost                     # natively in full, interpreter sample
ONURI_SELFHOST_FULL=1 cargo test --release -p cg-thumb --test selfhost -- --nocapture
```
