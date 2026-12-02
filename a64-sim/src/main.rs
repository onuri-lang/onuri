//! `a64-sim run [--max-steps N] <prog.elf> [args...]`
//!
//! Runs a static AArch64 Linux executable with stdin, stdout and stderr
//! passed through. The exit status is the program's; a fatal signal gives
//! 128 + its number, as a shell reports it (`BRK` is SIGTRAP). An encoding
//! or syscall the simulator does not support, or the step limit, prints a
//! message on stderr and gives status 125.

use a64_sim::{Config, Machine, Signal, Stop};
use std::process::ExitCode;

const USAGE: &str = "usage: a64-sim run [--max-steps N] <prog.elf> [args...]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("run") {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let mut rest = &args[1..];
    let mut limit = u64::MAX;
    if rest.first().map(String::as_str) == Some("--max-steps") {
        match rest.get(1).and_then(|s| s.parse().ok()) {
            Some(n) => limit = n,
            None => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
        rest = &rest[2..];
    }
    let Some(path) = rest.first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let image = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("a64-sim: {path}: {e}");
            return ExitCode::from(2);
        }
    };
    let argv: Vec<&[u8]> = rest.iter().map(|s| s.as_bytes()).collect();
    let cfg = Config {
        passthrough: true,
        ..Config::default()
    };
    let mut m = match Machine::spawn(cfg, &image, &argv, &[]) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("a64-sim: {path}: {e}");
            return ExitCode::from(2);
        }
    };
    let stop = m.run(limit);
    match stop {
        Stop::Exit(c) => ExitCode::from(c),
        Stop::Signal { sig, .. } => {
            eprintln!("a64-sim: {stop}");
            ExitCode::from(128 + sig as u8)
        }
        Stop::Breakpoint { .. } => {
            eprintln!("a64-sim: {stop}");
            ExitCode::from(128 + Signal::Trap as u8)
        }
        _ => {
            eprintln!("a64-sim: {stop}");
            ExitCode::from(125)
        }
    }
}
