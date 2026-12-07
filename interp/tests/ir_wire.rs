//! `ir::wire`, the binary form in which the grader's compile child hands the checked module to
//! the case children (ADR-0042 decision 9): it holds the whole module, unlike the IR text form
//! (`struct_defs`, `std_colls`, `c_library`), and reading untrusted bytes is an error, never a
//! panic, a hang or an allocation the bytes do not pay for.

use onuri_interp::front::{Candidate, compile_with, modules::compile_dir};
use onuri_interp::interp::with_stack;
use onuri_interp::ir::{Module, wire};

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn files_under(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut es: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    es.sort();
    for p in es {
        if p.is_dir() {
            files_under(&p, out);
        } else {
            out.push(p);
        }
    }
}

fn cand_of(name: &str) -> Candidate {
    if name.ends_with(".b.onu") {
        Candidate::B
    } else if name.ends_with(".c.onu") {
        Candidate::C
    } else {
        Candidate::A
    }
}

/// Every module the repository's programs compile to: the pilot and stage-2 references (single
/// files and packages), and every `.onu` and `.oir` under `tests/adversarial`, `interp/tests`
/// and `cg-x64/tests` that compiles or parses.
fn modules() -> Vec<(String, Module)> {
    let r = root();
    let mut out = Vec::new();
    let refs = r.join("pilot/reference");
    let mut dirs: Vec<_> = std::fs::read_dir(&refs)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    for task in dirs {
        for e in std::fs::read_dir(&task).unwrap().flatten() {
            let p = e.path();
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            if p.is_dir() && (name == "a" || name.starts_with("a-")) {
                let m = compile_dir(&p, Candidate::A).unwrap().module;
                out.push((p.display().to_string(), m));
            }
        }
    }
    let mut files = Vec::new();
    files_under(&refs, &mut files);
    for sub in ["tests/adversarial", "interp/tests", "cg-x64/tests"] {
        files_under(&r.join(sub), &mut files);
    }
    for p in files {
        let name = p.to_string_lossy().into_owned();
        let Ok(src) = std::fs::read_to_string(&p) else {
            continue;
        };
        // A reference package's modules are compiled with their package above.
        let in_package = p.starts_with(&refs) && p.parent() != Some(refs.as_path());
        let m = if name.ends_with(".onu") && !in_package {
            with_stack(|| compile_with(&src, cand_of(&name)).ok())
        } else if name.ends_with(".oir") {
            onuri_interp::parse::parse(&src).ok()
        } else {
            None
        };
        if let Some(m) = m {
            out.push((name, m));
        }
    }
    out
}

#[test]
fn every_module_comes_back_whole() {
    let ms = modules();
    assert!(ms.len() > 800, "only {} modules", ms.len());
    let (mut defs, mut colls) = (0, 0);
    for (name, m) in &ms {
        let b = wire::encode(m);
        let back = with_stack(|| wire::decode(&b)).unwrap_or_else(|e| panic!("{name}: {e}"));
        // `==`, or for a module with a NaN literal (never equal to itself) the same fields
        // printed; and the same bytes again, which compares every float bit for bit.
        assert!(
            back == *m || format!("{back:?}") == format!("{m:?}"),
            "{name}: the decoded module differs"
        );
        assert_eq!(wire::encode(&back), b, "{name}");
        defs += !m.struct_defs.is_empty() as usize;
        colls += m.std_colls as usize;
    }
    // The parts the text form leaves out are among them.
    assert!(defs > 0 && colls > 0, "{defs} {colls}");
    // And the one the frontend sets only for a C library.
    let mut m = ms[0].1.clone();
    m.c_library = true;
    assert!(wire::decode(&wire::encode(&m)).unwrap().c_library);
}

fn conntrack() -> Module {
    let src = std::fs::read_to_string(root().join("pilot/reference/conntrack.a.onu")).unwrap();
    compile_with(&src, Candidate::A).unwrap()
}

#[test]
fn every_truncation_and_trailing_byte_is_an_error() {
    let b = wire::encode(&conntrack());
    for n in 0..b.len() {
        assert!(
            wire::decode(&b[..n]).is_err(),
            "a prefix of {n} bytes decoded"
        );
    }
    let mut long = b.clone();
    long.push(0);
    assert!(wire::decode(&long).unwrap_err().contains("after the end"));
    assert!(wire::decode(b"").is_err());
    assert!(
        wire::decode(b"ONURI-IR\0\0\0\x02").is_err(),
        "another version"
    );
}

#[test]
fn a_corrupted_module_is_an_error_or_a_module_never_a_panic() {
    let b = wire::encode(&conntrack());
    let mut decoded = 0;
    for i in 0..b.len() {
        for x in [0x01u8, 0x80, 0xff] {
            let mut c = b.clone();
            c[i] ^= x;
            // Changed text or numbers can still be a module: `verify` decides about it. (One
            // flipped byte cannot nest a type deeper than the module's own: no large stack.)
            decoded += wire::decode(&c).is_ok() as usize;
        }
    }
    assert!(decoded < 3 * b.len());
}

#[test]
fn forged_lengths_and_nesting_are_errors() {
    // A sequence length far past the bytes: refused before anything is allocated.
    let mut b = b"ONURI-IR\0\0\0\x01".to_vec();
    b.extend_from_slice(&u64::MAX.to_le_bytes());
    assert!(wire::decode(&b).unwrap_err().contains("past the end"));
    // One extern whose parameter is an array of an array of … 100,000 deep.
    let mut b = b"ONURI-IR\0\0\0\x01".to_vec();
    b.extend_from_slice(&1u64.to_le_bytes());
    b.extend_from_slice(&1u64.to_le_bytes());
    b.push(b'f');
    b.extend_from_slice(&1u64.to_le_bytes());
    b.extend(std::iter::repeat_n(4u8, 100_000));
    let e = with_stack(|| wire::decode(&b)).unwrap_err();
    assert!(e.contains("nests deeper"), "{e}");
    // A bool that is neither 0 nor 1, and text that is not UTF-8.
    let m = conntrack();
    let good = wire::encode(&m);
    let mut bad = good.clone();
    let at = good.len() - 9; // `std_colls`, before the empty `struct_defs`
    assert!(m.struct_defs.is_empty() && good[at] <= 1);
    bad[at] = 2;
    assert!(wire::decode(&bad).unwrap_err().contains("bool"));
    let name = m.externs[0].name.as_bytes();
    let pos = good.windows(name.len()).position(|w| w == name).unwrap();
    let mut bad = good;
    bad[pos] = 0xff;
    assert!(wire::decode(&bad).unwrap_err().contains("text"));
}
