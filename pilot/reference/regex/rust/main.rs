//! regex: parses the pattern, compiles it to a backtracking program, then searches each
//! subject with the step budget.

mod ast;
mod compile;
mod error;
mod input;
mod parser;
mod vm;

use vm::Outcome;

/// The word that marks an unset group.
const UNSET: u32 = u32::MAX;

fn main() {
    let input = input::Input::read();
    let (tree, groups) = match parser::parse(&input.pattern) {
        Ok(parsed) => parsed,
        Err(e) => {
            host::output(e.code());
            host::output(e.pos);
            return;
        }
    };
    let program = compile::compile(&tree, groups);
    host::output(0);
    host::output(groups as u32);
    for subject in &input.subjects {
        match vm::search(&program, subject, input.budget) {
            Outcome::NoMatch => host::output(0),
            Outcome::OutOfSteps => host::output(2),
            Outcome::Match { start, end, caps } => {
                host::output(1);
                host::output(start as u32);
                host::output(end as u32);
                for cap in caps {
                    match cap {
                        Some((a, b)) => {
                            host::output(a as u32);
                            host::output(b as u32);
                        }
                        None => {
                            host::output(UNSET);
                            host::output(UNSET);
                        }
                    }
                }
            }
        }
    }
}
