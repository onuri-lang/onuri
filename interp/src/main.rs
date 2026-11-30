//! `oir` — check and run Onuri IR v0 files.
//!
//!   oir check <file.oir>
//!   oir run <file.oir> [--ticks N]     (host.embedded)

use std::process::ExitCode;

use onuri_interp::{check::check, host::EmbeddedHost, interp::Machine, parse::parse};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let (cmd, path) = match (args.get(1), args.get(2)) {
        (Some(c), Some(p)) => (c.as_str(), p),
        _ => {
            eprintln!("usage: oir check|run <file.oir> [--ticks N]");
            return ExitCode::from(2);
        }
    };
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{path}: {e}");
            return ExitCode::from(2);
        }
    };
    let m = match parse(&src) {
        Ok(m) => m,
        Err(d) => {
            println!("{}", d.to_json());
            return ExitCode::FAILURE;
        }
    };
    match check(&m) {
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
}
