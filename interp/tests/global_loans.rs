//! PR #100 adversarial review: the programs of `data/global_loans/` (views and loans of a
//! `global var` across calls that may change it, views copied into holders) and what stage 1
//! must do with each. A program the checker accepts must run without a stale read: it either
//! finishes or traps on a bounds check against the current length.

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::TaskHost;
use onuri_interp::interp::Machine;

enum Run {
    /// Accepted and runs to the end.
    Ok,
    /// Accepted, and traps on a bounds check (an index past the current length).
    Trap,
    /// Rejected with a message that contains this.
    Err(&'static str),
}

fn dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/global_loans")
}

#[test]
fn global_loan_programs_are_rejected_or_run_safely() {
    let cases: &[(&str, Run)] = &[
        ("a01", Run::Err("`G` is changed while `s` borrows it")),
        ("a02", Run::Err("`G` is a `global var` viewed here, and a")),
        ("a03", Run::Err("`G` is lent to an earlier argument and c")),
        ("a04", Run::Err("`G` is changed while `s` borrows it")),
        ("a05", Run::Err("`G` is changed while `h` borrows it")),
        ("a06", Run::Err("`G` is a `global var` lent to `f`, which")),
        ("a07", Run::Err("`G` is changed while `s` borrows it")),
        ("a08", Run::Err("`G` is a `global var` lent to `f`, which")),
        ("a09", Run::Ok),
        ("a10", Run::Err("expected a place (a name or `a[i]`)")),
        ("a11", Run::Err("a resource or class literal can only ini")),
        ("a12", Run::Err("`G` is changed while `r` borrows it")),
        ("a13", Run::Ok),
        ("a14", Run::Err("`G` is changed while `s` borrows it")),
        ("a15", Run::Err("`G` is a `global var` lent to `f`, which")),
        ("a16", Run::Err("`G` is a `global var` lent to `rec`, whi")),
        ("a17", Run::Err("`G` is changed while `s` borrows it")),
        ("b01", Run::Err("`G` is changed while `s` borrows it")),
        ("b02", Run::Err("`G` is changed while `s` borrows it")),
        ("b03", Run::Err("`G` is changed while `s` borrows it")),
        ("b04", Run::Err("`G` is changed while `s` borrows it")),
        ("b05", Run::Err("`G` is changed while `s` borrows it")),
        ("b06", Run::Err("`G` is changed while `s` borrows it")),
        ("b07", Run::Err("`G` is changed while `s` borrows it")),
        ("b08", Run::Err("`G` is changed while `s` borrows it")),
        ("b09", Run::Err("`G` is changed while `s` borrows it")),
        ("b10", Run::Err("`G` is changed while `s` borrows it")),
        ("b11", Run::Err("`G` is changed while `s` borrows it")),
        ("c01", Run::Err("`G` is changed while `s` borrows it")),
        ("d01", Run::Err("`G` is borrowed by one part of `h` and u")),
        ("d02", Run::Err("`G` is a `global var` viewed here, and a")),
        ("d03", Run::Err("`G` is lent to an earlier argument and c")),
        ("d04", Run::Err("`G` is lent to an earlier argument and c")),
        ("d05", Run::Err("`G` is a `global var` viewed here, and a")),
        ("d06", Run::Err("`G` is borrowed for this whole access")),
        ("d07", Run::Err("`G` is borrowed for this whole access")),
        ("d08", Run::Err("`G` is a `global var` viewed here, and a")),
        ("d09", Run::Err("`G` is a `global var` viewed here, and a")),
        ("d10", Run::Err("`G` is a `global var` viewed here, and a")),
        ("d11", Run::Trap),
        ("d12", Run::Ok),
        ("d13", Run::Ok),
        ("d14", Run::Err("`G` is a `global var` lent to `f`, which")),
        ("d15", Run::Err("`G` is changed while `h` borrows it")),
        ("e01", Run::Err("`G` is a `global var` lent to `f`, which")),
        ("e02", Run::Err("`G` is a `global var` lent to `f`, which")),
        ("e03", Run::Err("a global needs a literal initializer of ")),
        ("e04", Run::Err("`G` is lent to an earlier argument and c")),
        // A view-holding temporary (RFC-0012 4.5, pass 3 F2).
        ("e05", Run::Err("which holds a view or reference: `&` of")),
        ("e06", Run::Ok),
        ("e07", Run::Err("`G` is a `global var` lent to `f`, which")),
        ("e08", Run::Ok),
        ("e09", Run::Ok),
        ("e10", Run::Err("`G` is a `global var` viewed here, and a")),
        ("f01", Run::Err("`S` is a `global var` viewed here, and a")),
        ("f02", Run::Err("`G` is a `global var` viewed here, and a")),
        ("f03", Run::Err("`S` is a `global var` viewed here, and a")),
        ("f04", Run::Err("`S` is changed while `t` borrows it")),
        ("f05", Run::Err("`G` is a `global var` viewed here, and a")),
        ("f06", Run::Err("`G` is a `global var` viewed here, and a")),
        ("f07", Run::Err("`S` is a `global var` viewed here, and a")),
        ("f08", Run::Err("`S` is a `global var` viewed here, and a")),
        ("f09", Run::Err("`S` is a `global var` viewed here, and a")),
        ("g01", Run::Err("`R` is changed while `r` borrows it")),
        ("g02", Run::Err("cannot index Ring<u32, 4>; use `get(&k)`")),
        ("g03", Run::Err("expected a name, found Punct(\"(\")")),
        ("g04", Run::Err("expected a name, found Punct(\"(\")")),
        ("g05", Run::Err("not_iterable: `for` iterates a range (`a")),
        ("g06", Run::Err("not_iterable: `for` iterates a range (`a")),
        ("g07", Run::Err("cannot index Ring<u32, 4>; use `get(&k)`")),
        ("h01", Run::Err("`G` is changed while `s` borrows it")),
        ("h02", Run::Err("`G` is changed while `s` borrows it")),
        ("h03", Run::Err("`G` is changed while `s` borrows it")),
        ("h04", Run::Err("`G` is changed while `s` borrows it")),
        ("h05", Run::Err("`G` is a `global var` lent to `g`, which")),
        // Second review round (i, r, s, w, y). Outside `critical` an interrupt handler may
        // change a global at any time (E8). Inside it, a view passed to a call is still an E8
        // error of the IR checker: the shared global's address escapes into the call (the
        // known false positive of spec/ir-v0.md section 6).
        ("i01", Run::Err("is shared between interrupt and main code")),
        ("i02", Run::Err("is shared between interrupt and main code")),
        // Principle 3: a callee that only reads `G`, or a destructor nothing here can run.
        ("o01", Run::Ok),
        ("o02", Run::Ok),
        ("o03", Run::Ok),
        ("o04", Run::Ok),
        // Destructors reached through a call result, a global's element, a nested payload, a
        // moved argument or a matched temporary; `&mut` loans and callees that read.
        ("r01", Run::Err("`G` is a `global var` lent to `ro`, whic")),
        ("r02", Run::Err("`G` is a `global var` lent to `ro`, whic")),
        ("r03", Run::Err("`G` is a `global var` lent to `ro`, whic")),
        ("r04", Run::Err("this parameter is `&mut`, and this view ")),
        ("r05", Run::Err("`G` is a `global var` lent to `f`, which")),
        ("r06", Run::Err("`G` is a `global var` lent to `ro`, whic")),
        ("r07", Run::Err("`G` is a `global var` lent to `ro`, whic")),
        ("r08", Run::Ok),
        ("r09", Run::Err("`G` is a `global var` lent to `ro`, whic")),
        ("r10", Run::Err("`G` is a `global var` lent to `ro`, whic")),
        // Same-expression loans whose view comes through a call that returns one (s03, s04,
        // s20, s21 and s22 were accepted before attempt 3; s20 handed out a non-UTF-8 `&str`).
        ("s01", Run::Err("`G` is a `global var` viewed here, and a")),
        ("s02", Run::Err("`G` is a `global var` viewed here, and a")),
        ("s03", Run::Err("`G` is a `global var` viewed here, and a")),
        ("s04", Run::Err("`G` is a `global var` viewed here, and a")),
        ("s05", Run::Err("`G` is changed while `r` borrows it")),
        ("s06", Run::Err("`G` is a `global var` lent to `f`, which")),
        ("s07", Run::Err("`G` is a `global var` viewed here, and a")),
        ("s08", Run::Err("`G` is a `global var` viewed here, and a")),
        ("s09", Run::Err("`G` is a `global var` viewed here, and a")),
        ("s10", Run::Err("`G` is a `global var` viewed here, and a")),
        ("s11", Run::Err("`G` is a `global var` viewed here, and a")),
        // Parsed since list literals (RFC-0012 4.2). Since temporaries (4.5), `&[bumpr()]` is
        // made before `sw` is called, so the view `sel(&G)` is held across `bumpr`.
        ("s12", Run::Err("`G` is changed while `sel(…)` borrows it")),
        ("s13", Run::Trap),
        ("s14", Run::Ok),
        ("s15", Run::Err("`G` is borrowed by this `for` loop")),
        ("s16", Run::Err("`G` is a `global var` viewed here, and a")),
        ("s20", Run::Err("`S` is a `global var` viewed here, and a")),
        ("s21", Run::Err("`G` is a `global var` viewed here, and a")),
        ("s22", Run::Err("`S` is a `global var` viewed here, and a")),
        ("v01", Run::Err("references are only parameter types in t")),
        ("v02", Run::Err("field `opt`: a resource that holds a vie")),
        // Parsed since list literals (RFC-0012 4.2): an array of views is `const_of_views`.
        ("v03", Run::Err("an array of references (`[&str; N]`) is")),
        ("v04", Run::Err("field `s`: a resource that holds a view ")),
        ("v05", Run::Ok),
        ("v06", Run::Err("`inout` is a reserved keyword")),
        // A caller's shared view copied into a holder this frame owns outlives the holder.
        ("v07", Run::Ok),
        ("v08", Run::Err("references are only parameter types in t")),
        (
            "v09",
            Run::Err("expected a resource of type Struct(\"&[]\""),
        ),
        ("v10", Run::Err("expected a resource of type Struct(\"&str")),
        // A parameter shadowed by a local (also inside an `unsafe { … }` value block) is not
        // the caller's view; w03 copies the unshadowed one.
        ("w01", Run::Err("v0 assigns a stored view only from anoth")),
        ("w02", Run::Err("v0 assigns a stored view only from anoth")),
        ("w03", Run::Ok),
        ("w04", Run::Err("cannot assign over this &mut[]: its type")),
        // Tasks: no borrow across `await`, no borrowed task state.
        ("y01", Run::Err("`s` borrows the `global var` `G` and is")),
        ("y02", Run::Err("async fn `t`: parameter `s` must be a pl")),
        ("y03", Run::Err("async fn `t`: a pointer or a view would ")),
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
    for (name, want) in cases {
        let src = std::fs::read_to_string(dir().join(format!("{name}.onu"))).unwrap();
        // RFC-0012 §4.7.3: whether a handler shares a global is decided on the whole program,
        // so an E8 violation is the IR checker's error, not the frontend's.
        let compiled = compile_with(&src, Candidate::A).and_then(|m| match check(&m) {
            Err(e) if e[0].msg.contains("(E8)") => Err(e[0].clone()),
            _ => Ok(m),
        });
        let m = match (compiled, want) {
            (Err(d), Run::Err(w)) => {
                assert!(d.msg.contains(w), "{name}: {}", d.to_json());
                continue;
            }
            (Err(d), _) => panic!("{name} is rejected: {}", d.to_json()),
            (Ok(_), Run::Err(w)) => panic!("{name} is accepted, want `{w}`"),
            (Ok(m), _) => m,
        };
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
        match (r, want) {
            (Ok(()), Run::Ok) => {}
            (Err(d), Run::Trap) if d.msg.contains("out of bounds") => {}
            (r, _) => panic!("{name}: {r:?}"),
        }
    }
}

/// Across modules (RFC-0008): a mutable global is never `pub` (S1) and imports form a DAG
/// (U2), so a function of an imported module can reach neither the importer's globals nor a
/// callback into it; lending it a view of a global is fine, whatever globals of its own it
/// changes.
#[test]
fn global_loans_across_modules() {
    use onuri_interp::front::modules::compile_dir;
    for pk in ["pk1", "pk2", "pk3"] {
        let d = compile_dir(&dir().join(pk), Candidate::A).err().unwrap();
        assert!(
            d.msg.contains("mutable globals cannot be `pub`"),
            "{pk}: {}",
            d.to_json()
        );
    }
    for pk in ["pk4", "pk5"] {
        let p = compile_dir(&dir().join(pk), Candidate::A)
            .unwrap_or_else(|d| panic!("{pk}: {}", d.to_json()));
        let mut vm = Machine::new(&p.module, TaskHost::new(vec![])).unwrap();
        vm.run_entry()
            .unwrap_or_else(|d| panic!("{pk}: {}", d.to_json()));
        assert_eq!(vm.host.output, vec![4], "{pk}");
    }
}
