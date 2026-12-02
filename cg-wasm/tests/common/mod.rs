//! Running Node.js from tests (ADR-0010 decision 7: Node.js is not on the
//! non-interactive `PATH` of the agents' machine, so it is looked up).
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

/// Node.js: `$ONURI_NODE`, then `node` on `PATH`, then the newest
/// `~/.nvm/versions/node/*/bin/node`.
pub fn node() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("ONURI_NODE") {
        return Some(p.into());
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let c = dir.join("node");
            if c.is_file() {
                return Some(c);
            }
        }
    }
    let home = std::env::var_os("HOME")?;
    let base = Path::new(&home).join(".nvm/versions/node");
    let mut found: Vec<(Vec<u32>, PathBuf)> = std::fs::read_dir(base)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let ver = name
                .trim_start_matches('v')
                .split('.')
                .map(|s| s.parse().ok())
                .collect::<Option<Vec<u32>>>()?;
            let bin = e.path().join("bin/node");
            bin.is_file().then_some((ver, bin))
        })
        .collect();
    found.sort();
    found.pop().map(|(_, p)| p)
}

/// A fresh directory for one test's files.
pub fn work_dir(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cg-wasm")
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Runs `script` (an ES module in `dir`) with Node.js and returns its
/// stdout. Panics with stdout and stderr if Node exits with an error.
/// `None` if Node.js is not installed: the caller prints a skip line.
pub fn run(dir: &Path, script: &str) -> Option<String> {
    let node = node()?;
    let out = Command::new(&node)
        .arg(dir.join(script))
        .current_dir(dir)
        .output()
        .unwrap_or_else(|e| panic!("running {}: {e}", node.display()));
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "node {script} failed ({})\nstdout:\n{stdout}\nstderr:\n{stderr}",
        out.status
    );
    Some(stdout)
}

pub fn skip(what: &str) {
    eprintln!(
        "skipped: {what}: Node.js not found (set ONURI_NODE, put `node` on PATH, or install it under ~/.nvm); \
         the Wasm checks did not run"
    );
}
