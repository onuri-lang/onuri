//! Every module the corpus lowers passes `spirv-val --target-env vulkan1.2` (ADR-0025 5b).
//! The validator is an oracle, never a dependency (CONSTITUTION 2.5): the test runs it when
//! `ONURI_SPIRV_VAL` names it and prints a fixed line either way, so a CI job can grep for the
//! pass line and a skipped run cannot pass silently.

mod common;

use common::corpus::corpus;
use common::{lower_case, spirv_val};

#[test]
fn every_corpus_module_passes_spirv_val() {
    let mods: Vec<(String, Vec<u32>)> = corpus()
        .iter()
        .map(|c| (c.name.clone(), lower_case(c)))
        .collect();
    let mut valid = 0;
    let mut errs = Vec::new();
    for (name, words) in &mods {
        match spirv_val(name, words) {
            None => {
                println!("\ncg-spirv spirv-val: skipped (ONURI_SPIRV_VAL not set)");
                return;
            }
            Some(Ok(())) => valid += 1,
            Some(Err(e)) => errs.push(e),
        }
    }
    assert!(errs.is_empty(), "{}", errs.join("\n"));
    println!(
        "\ncg-spirv spirv-val: {} modules, {valid} valid",
        mods.len()
    );
}
