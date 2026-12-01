//! Stage-1 benchmark tasks (ADR-0004 graduation criterion 4; pilot/README.md, "Stage-1 tasks").
//!
//! The stage-0 benchmark hit a ceiling: every language solved about 100% of its 10–70 line
//! tasks. These tasks need programs of 150 lines or more (stateful protocols, parsers, resource
//! lifetimes, error propagation, fixed capacity without the heap, bit-level formats). Each one
//! is a [`Task`] in its own module, graded like every other benchmark task.

use crate::bench::Task;

pub mod arena;
pub mod asm;
pub mod bitpack;
pub mod calc;
pub mod conntrack;
pub mod hdlc;
pub mod huffman;
pub mod ledger;
pub mod slru;
pub mod stackvm;

pub const NAMES: [&str; 10] = [
    "stackvm",
    "huffman",
    "conntrack",
    "arena",
    "calc",
    "hdlc",
    "ledger",
    "slru",
    "bitpack",
    "asm",
];

pub static TASKS: [&Task; 10] = [
    &stackvm::TASK,
    &huffman::TASK,
    &conntrack::TASK,
    &arena::TASK,
    &calc::TASK,
    &hdlc::TASK,
    &ledger::TASK,
    &slru::TASK,
    &bitpack::TASK,
    &asm::TASK,
];

/// Whether `c` is within the limits stated in the text of task `name`.
pub fn within(name: &str, c: &[u32]) -> bool {
    match name {
        "stackvm" => stackvm::within(c),
        "huffman" => huffman::within(c),
        "conntrack" => conntrack::within(c),
        "arena" => arena::within(c),
        "calc" => calc::within(c),
        "hdlc" => hdlc::within(c),
        "ledger" => ledger::within(c),
        "slru" => slru::within(c),
        "bitpack" => bitpack::within(c),
        "asm" => asm::within(c),
        _ => panic!("`{name}` is not a stage-1 task"),
    }
}

/// Plausible mistakes in the Onuri reference of task `name`, as (`from`, `to`) replacements;
/// each one must make the reference fail.
pub fn mutations(name: &str) -> &'static [(&'static str, &'static str)] {
    match name {
        "stackvm" => stackvm::MUTATIONS,
        "huffman" => huffman::MUTATIONS,
        "conntrack" => conntrack::MUTATIONS,
        "arena" => arena::MUTATIONS,
        "calc" => calc::MUTATIONS,
        "hdlc" => hdlc::MUTATIONS,
        "ledger" => ledger::MUTATIONS,
        "slru" => slru::MUTATIONS,
        "bitpack" => bitpack::MUTATIONS,
        "asm" => asm::MUTATIONS,
        _ => panic!("`{name}` is not a stage-1 task"),
    }
}
