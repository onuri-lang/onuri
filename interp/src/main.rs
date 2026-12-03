//! `oir` — check and run Onuri IR v0 files.
//!
//!   oir check <file.oir | file.onu | package-dir>
//!   oir run <file.oir | file.onu | package-dir> [--ticks N]     (host.embedded)
//!   oir dump <file.onu | package-dir> [--markers]
//!   oir borrowck <file.onu | package-dir> [--lib] [--dump]
//!
//! `dump` prints the IR the frontend gives; with `--markers`, each function lowered from
//! source is printed as the borrow check sees it, with RFC-0013's markers and side table.
//! `borrowck` runs RFC-0013's IR borrow check in shadow mode (M1) beside the frontend's own
//! verdict and prints both; it never changes what `check` or `run` accept.
//!
//! A `.onu` file or a package directory (RFC-0008: `main.onu` plus the module tree) goes
//! through the v0 frontend under candidate A first.

use std::process::ExitCode;

use onuri_interp::front::{Candidate, borrowck, compile_with, modules::compile_dir};
use onuri_interp::{
    check::check,
    host::EmbeddedHost,
    interp::{Machine, with_stack},
    parse::parse,
};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let (cmd, path) = match (args.get(1), args.get(2)) {
        (Some(c), Some(p)) => (c.as_str(), p),
        _ => {
            eprintln!(
                "usage: oir check|run|dump <file.oir|file.onu|package-dir> [--ticks N] [--markers]"
            );
            return ExitCode::from(2);
        }
    };
    let p = std::path::Path::new(path);
    if cmd == "dump" {
        return dump(p, args.iter().any(|a| a == "--markers"));
    }
    if cmd == "borrowck" {
        let sh = if p.is_dir() {
            borrowck::shadow_dir(p, Candidate::A)
        } else {
            let src = match std::fs::read_to_string(p) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::from(2);
                }
            };
            borrowck::shadow(&src, Candidate::A, args.iter().any(|a| a == "--lib"))
        };
        match &sh.old {
            Ok(()) => println!("frontend: accept"),
            Err(d) => println!("frontend: reject {}", d.to_json()),
        }
        if args.iter().any(|a| a == "--dump")
            && let Some(mk) = &sh.marked
        {
            for f in &mk.funcs {
                print!("{}", borrowck::dump(f));
            }
            for (f, s) in onuri_interp::front::loans::summaries_of(mk) {
                println!(
                    "summary {f}: reads {:?} writes {:?} stores_borrowed {:?} ties {:?}",
                    s.reads, s.writes, s.stores_borrowed, s.ties
                );
            }
        }
        match &sh.ir {
            None => println!(
                "ir check: (not lowered with the loan pass off: {})",
                sh.old_off
                    .as_ref()
                    .and_then(|r| r.as_ref().err())
                    .map_or(String::new(), |d| d.to_json())
            ),
            Some(e) if e.is_empty() => println!("ir check: accept"),
            Some(e) => {
                println!("ir check: reject");
                for d in e {
                    println!("  {}", d.to_json());
                }
            }
        }
        return ExitCode::SUCCESS;
    }
    // A package also names the file of each checker error.
    let (m, checked) = if p.is_dir() {
        match compile_dir(p, Candidate::A) {
            Ok(pkg) => {
                let r = pkg.check();
                (pkg.module, r)
            }
            Err(d) => {
                println!("{}", d.to_json());
                return ExitCode::FAILURE;
            }
        }
    } else {
        let src = match std::fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{path}: {e}");
                return ExitCode::from(2);
            }
        };
        let m = if path.ends_with(".onu") {
            compile_with(&src, Candidate::A)
        } else {
            parse(&src)
        };
        match m {
            Ok(m) => {
                let r = check(&m);
                (m, r)
            }
            Err(d) => {
                println!("{}", d.to_json());
                return ExitCode::FAILURE;
            }
        }
    };
    match checked {
        Ok(r) => {
            for (f, b) in &r.stack_bounds {
                println!("{{\"stack_bound\": \"{f}\", \"bytes\": {b}}}");
            }
        }
        Err(ds) => {
            for d in ds {
                println!("{}", d.to_json());
            }
            return ExitCode::FAILURE;
        }
    }
    if cmd == "check" {
        return ExitCode::SUCCESS;
    }
    let ticks = args
        .iter()
        .position(|a| a == "--ticks")
        .and_then(|i| args.get(i + 1))
        .and_then(|t| t.parse().ok())
        .unwrap_or(10);
    // A large stack, so unbounded recursion ends in the `stack overflow` trap.
    with_stack(|| {
        let mut vm = match Machine::new(&m, EmbeddedHost::new(ticks)) {
            Ok(vm) => vm,
            Err(d) => {
                println!("{}", d.to_json());
                return ExitCode::FAILURE;
            }
        };
        let out = vm.run_entry();
        for e in &vm.host.mmio_log {
            println!(
                "{{\"t_ms\": {}, \"mmio\": \"{}\", \"addr\": \"0x{:x}\", \"value\": {}}}",
                e.t_ms,
                if e.write { "write" } else { "read" },
                e.addr,
                e.value
            );
        }
        let s = &vm.stats;
        println!(
            "{{\"heap_ops\": {}, \"bounds_checks\": {}, \"byte_copies\": {}, \"max_call_depth\": {}, \"runtime_steps\": {}}}",
            s.heap_ops, s.bounds_checks, s.byte_copies, s.max_call_depth, s.runtime_steps
        );
        match out {
            Ok(o) => {
                println!("{{\"outcome\": \"{o:?}\"}}");
                ExitCode::SUCCESS
            }
            Err(d) => {
                println!("{}", d.to_json());
                ExitCode::FAILURE
            }
        }
    })
}

/// `oir dump`: the frontend's IR, or with `markers` the marked IR of each function lowered
/// from source (RFC-0013 §4.3, §12 stage 1).
fn dump(p: &std::path::Path, markers: bool) -> ExitCode {
    let (m, marked) = borrowck::with_marked(|| {
        if p.is_dir() {
            compile_dir(p, Candidate::A).map(|pkg| pkg.module)
        } else {
            match std::fs::read_to_string(p) {
                Ok(src) if p.extension().is_some_and(|e| e == "onu") => {
                    compile_with(&src, Candidate::A)
                }
                Ok(src) => parse(&src),
                Err(e) => Err(onuri_interp::Diag::new(
                    "io",
                    0,
                    format!("{}: {e}", p.display()),
                )),
            }
        }
    });
    let m = match m {
        Ok(m) => m,
        Err(d) => {
            println!("{}", d.to_json());
            return ExitCode::FAILURE;
        }
    };
    for f in &m.fns {
        match marked.iter().find(|g| g.func.name == f.name) {
            Some(g) if markers => print!("{}", borrowck::dump(g)),
            _ => print!("{}", onuri_interp::ir::print::func(f)),
        }
    }
    ExitCode::SUCCESS
}
