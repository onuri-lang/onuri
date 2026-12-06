//! ADR-0045: the generated collection functions against the reference model
//! (`onuri_fuzz_borrow::model`), and the model against wrong generators.
//!
//! - `the_generated_collections_agree_with_the_model_and_their_mutants_do_not`: every driver,
//!   every state up to three elements; then a small fixed sample of the mutants
//!   `oir-fuzz-borrow mutate --model` makes of every family of drivers. A survivor that is
//!   not in `data/model/survivors.txt` fails the test.
//! - `the_generated_collections_agree_with_the_model_deep` (ignored; the nightly variant):
//!   four elements, two-command cases, two-command re-entry scripts.
//! - `the_model_kills_the_holes_of_the_reviews`: the mutants the two reviews of #186 found
//!   the static rule accepting (`tests/data/holes`), each killed by a case.

use onuri_fuzz_borrow::{model, mutate};

/// Run `work` on every item, on as many threads as the machine has.
fn each<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out = std::sync::Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..threads {
            std::thread::Builder::new()
                .stack_size(256 << 20)
                .spawn_scoped(s, || {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(item) = items.get(i) else { break };
                        let r = work(item);
                        out.lock().unwrap().push((i, r));
                    }
                })
                .unwrap();
        }
    });
    let mut v = out.into_inner().unwrap();
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|x| x.1).collect()
}

/// Every driver against the model up to `n` elements; the number of runs.
fn agree(n: u32, deep: bool) -> u64 {
    let configs = model::configs(n);
    let results = each(&configs, |c| {
        let d = model::driver(c).unwrap_or_else(|e| panic!("{e}"));
        let suite = model::suite(c, n, deep);
        (
            c.name(),
            suite.cases.len() as u64,
            model::validate(&suite, &d.module, &d.checks),
        )
    });
    let mut runs = 0;
    for (name, cases, bad) in results {
        assert!(cases > 0, "{name}: no case");
        if let Some(m) = bad {
            panic!(
                "{name}: the generated code and the model disagree\n{}",
                m.describe()
            );
        }
        runs += cases;
    }
    eprintln!(
        "model: n = {n}, deep = {deep}: {} drivers, {runs} runs agree",
        configs.len()
    );
    runs
}

/// The CI variant. Agreement: every driver of every family on its whole suite. Teeth: 16
/// mutants a family, one of each kind (`oir-fuzz-borrow mutate --model --n 3 --per 16 --seed 45000` is the same
/// sample), each run on every driver that has the mutated function. The survivors must be
/// the ones listed in `data/model/survivors.txt`, which says of each why no case can tell it
/// from the generated function, or that it is not explained yet.
#[test]
fn the_generated_collections_agree_with_the_model_and_their_mutants_do_not() {
    let n = 3;
    let families = model::families(n);
    let all = each(&families, |f| {
        let family = model::family(f, n, false).unwrap_or_else(|| {
            // Which driver, and on which case.
            for c in f {
                let d = model::driver(c).unwrap_or_else(|e| panic!("{e}"));
                if let Some(m) = model::validate(&model::suite(c, n, false), &d.module, &d.checks) {
                    panic!(
                        "{}: the generated code and the model disagree\n{}",
                        c.name(),
                        m.describe()
                    );
                }
            }
            unreachable!()
        });
        let runs: u64 = family.iter().map(|(_, s)| s.cases.len() as u64).sum();
        let i = families.iter().position(|x| x[0] == f[0]).unwrap() as u64;
        (
            runs,
            mutate::mutate_model(&family, 45_000 + i, 16, &mutate::Kind::ALL),
        )
    });
    let mut st = mutate::ModelStats::default();
    let mut runs = 0;
    for (r, s) in all {
        runs += r;
        st.add(s);
    }
    eprintln!(
        "model: n = {n}: {} families, {runs} runs agree",
        families.len()
    );
    eprintln!("mutants against the model: {}", st.to_json());
    assert!(runs >= 60_000, "{runs}");
    let known: Vec<&str> = include_str!("data/model/survivors.txt")
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| l.split(" # ").next().unwrap().trim())
        .collect();
    let lines: Vec<String> = st
        .survivors
        .iter()
        .map(|(drivers, site, _)| {
            format!(
                "{} | {}",
                drivers.split(", ").next().unwrap(),
                site.describe()
            )
        })
        .collect();
    let unknown: Vec<&String> = lines
        .iter()
        .filter(|l| !known.contains(&l.as_str()))
        .collect();
    let gone: Vec<&&str> = known
        .iter()
        .filter(|k| !lines.iter().any(|l| l == **k))
        .collect();
    assert!(
        unknown.is_empty() && gone.is_empty(),
        "survivors not listed:\n{}\nlisted and now killed:\n{}",
        unknown
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        gone.iter().map(|s| **s).collect::<Vec<_>>().join("\n")
    );
    assert!(
        st.mutants >= 180 && st.killed * 10 >= st.mutants * 7,
        "{}",
        st.to_json()
    );
}

/// The larger variant: four elements, two-command cases, two-command re-entry scripts.
/// `cargo test -p onuri-fuzz-borrow --release --test model -- --ignored`.
#[test]
#[ignore = "an hour or more: the nightly variant of the model validation (ADR-0045)"]
fn the_generated_collections_agree_with_the_model_deep() {
    agree(4, true);
}

fn hole_scripts() -> Vec<(String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/holes");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "ed"))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|f| {
            (
                f.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read_to_string(&f).unwrap(),
            )
        })
        .collect()
}

/// The eight holes of review round 2 of #186 and the two of round 1: mutants of a generated
/// method that the static rule of the withdrawn §5.9.1 accepted, or was patched to reject.
/// The model kills each of them with at most two elements.
#[test]
fn the_model_kills_the_holes_of_the_reviews() {
    let scripts = hole_scripts();
    assert!(scripts.len() >= 17, "{}", scripts.len());
    let survivors: Vec<String> = each(&scripts, |(name, script)| {
        match model::kills_script(script, 2, false) {
            Ok(Some(_)) => None,
            Ok(None) => Some(format!("{name}: survives")),
            Err(e) => Some(format!("{name}: {e}")),
        }
    })
    .into_iter()
    .flatten()
    .collect();
    assert!(survivors.is_empty(), "{}", survivors.join("\n"));
}
