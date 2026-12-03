//! Loans of value scopes (RFC-0012 4.3, ADR-0007 principle 2): the value of a block, `if` or
//! `match` that gives a view borrows what any of its result-producing branches borrows, also
//! when it is iterated by `for`, passed through a call that returns a view, or lent to an outer
//! call. The borrow-checker fuzzer (PR #133) found `for e in { v.as_slice() }` and
//! `rd2v(idv(if c { G.as_slice() } else { G.as_slice() }), bumpr())` accepted while the same
//! programs without the value scope were rejected.
//!
//! `data/value_scope_loans/`: `a*` `for` iterables, `b*` call arguments, `c*` `let` bindings,
//! holder literals, references and returns (rejected before the fix too: regression guards),
//! `d*` an index that changes what the view it indexes borrows (d02 has no value scope: the
//! view `v.as_slice()` was made before the index cleared `v`, and its old length checked),
//! `e*` a range bound or the range of text `get` that changes what the sliced view borrows
//! (with and without a value scope: e01-e05, e10, e12 and e13 have none; all accepted on main,
//! the view's length was read before the bound ran; #143), `f*` a re-slice of a block value
//! viewing a global lent to a callee that changes the global (`&` and `&mut`; #145), `l*`
//! C-library re-entry (first line `// library:`), all rejected; `k*` and `m*` (library)
//! are accepted controls, and the `k*` ones run to the end (k10, k11 and k13: a branch's
//! own binding that its value does not lend from does not make the whole value scope lend;
//! a13-a15 are the must-reject side of that rule).

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_library, compile_with};
use onuri_interp::host::TaskHost;
use onuri_interp::interp::Machine;

fn dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/value_scope_loans")
}

const FOR_CHANGE: &str =
    "is borrowed by this `for` loop for the whole loop, so the body may not change it";
const INDEX: &str = "which the view it indexes borrows";
const RANGE: &str = "which the view it slices borrows";
const LENT_TO_F0: &str = "`G` is a `global var` lent to `f0`";
const LENT: &str = "is lent to an earlier argument and changed by a later one";

#[test]
fn value_scope_loans_are_tracked_like_plain_views() {
    let cases: &[(&str, Option<&str>)] = &[
        ("a01", Some(FOR_CHANGE)),
        ("a02", Some(FOR_CHANGE)),
        ("a03", Some(FOR_CHANGE)),
        ("a04", Some(FOR_CHANGE)),
        ("a05", Some(FOR_CHANGE)),
        ("a06", Some(FOR_CHANGE)),
        ("a07", Some("for_body_drop")),
        ("a08", Some(FOR_CHANGE)),
        ("a09", Some(FOR_CHANGE)),
        ("a10", Some("is borrowed with `&mut` by this `for` loop")),
        ("a11", Some(FOR_CHANGE)),
        ("a12", Some(FOR_CHANGE)),
        ("a13", Some("`G` is a `global var` viewed here")),
        ("a14", Some(FOR_CHANGE)),
        ("a15", Some(FOR_CHANGE)),
        ("b01", Some(LENT)),
        ("b02", Some(LENT)),
        ("b03", Some(LENT)),
        ("b04", Some("`G` is a `global var` lent to `rdb`")),
        ("b05", Some(LENT)),
        ("b06", Some(LENT)),
        ("c01", Some("`v` is changed while `s` borrows it")),
        ("c02", Some("`b` is changed while `s` borrows it")),
        ("c03", Some("`v` is changed while `h` borrows it")),
        ("c04", Some("`b` is changed while `r` borrows it")),
        ("c05", Some("`v` is borrowed by one part of `h`")),
        ("c06", Some("return a borrow of `x`")),
        ("c07", Some("`G` is changed while `s` borrows it")),
        ("d01", Some(INDEX)),
        ("d02", Some(INDEX)),
        ("d03", Some(INDEX)),
        ("e01", Some(RANGE)),
        ("e02", Some(RANGE)),
        ("e03", Some(RANGE)),
        ("e04", Some(RANGE)),
        ("e05", Some(RANGE)),
        ("e06", Some(RANGE)),
        ("e07", Some(RANGE)),
        ("e08", Some(RANGE)),
        ("e09", Some(RANGE)),
        ("e10", Some(RANGE)),
        ("e11", Some(RANGE)),
        ("e12", Some(RANGE)),
        ("e13", Some(RANGE)),
        ("f01", Some(LENT_TO_F0)),
        ("f02", Some(LENT_TO_F0)),
        ("f03", Some(LENT_TO_F0)),
        ("k01", None),
        ("k02", None),
        ("k03", None),
        ("k04", None),
        ("k05", None),
        ("k06", None),
        ("k07", None),
        ("k08", None),
        ("k09", None),
        ("k10", None),
        ("k11", None),
        ("k12", None),
        ("k13", None),
        ("l01", Some("`GF` is borrowed")),
        ("l02", Some("foreign_call_under_global_borrow")),
        ("m01", None),
    ];
    let mut names: Vec<String> = std::fs::read_dir(dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "onu"))
        .map(|p| p.file_stem().unwrap().to_string_lossy().to_string())
        .collect();
    names.sort();
    let listed: Vec<String> = cases.iter().map(|(n, _)| n.to_string()).collect();
    assert_eq!(names, listed, "every program has a verdict");
    for &(name, want) in cases {
        let src = std::fs::read_to_string(dir().join(format!("{name}.onu"))).unwrap();
        let lib = src.starts_with("// library:");
        // A library is checked both as a C library and as a program: an extern is
        // foreign-reaching in both (rule B, RFC-0012 §4.7.3).
        let mut runs = vec![compile_with(&src, Candidate::A)];
        if lib {
            runs.push(compile_library(&src, Candidate::A));
        }
        for r in runs {
            let m = match (r, want) {
                (Err(d), Some(w)) => {
                    assert!(d.to_json().contains(w), "{name}: {}", d.to_json());
                    continue;
                }
                (Err(d), None) => panic!("{name} is rejected: {}", d.to_json()),
                (Ok(_), Some(w)) => panic!("{name} is accepted, want `{w}`"),
                (Ok(m), None) => m,
            };
            check(&m).unwrap_or_else(|ds| panic!("{name}: {}", ds[0].to_json()));
            if lib {
                continue;
            }
            let r = std::thread::scope(|s| {
                std::thread::Builder::new()
                    .stack_size(onuri_interp::interp::STACK_BYTES)
                    .spawn_scoped(s, || {
                        let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
                        vm.run_entry().map(|_| ())
                    })
                    .unwrap()
                    .join()
                    .unwrap()
            });
            r.unwrap_or_else(|d| panic!("{name}: {}", d.to_json()));
        }
    }
}
