//! ADR-0045: the generated collection functions against the reference model
//! (`onuri_fuzz_borrow::model`), and the model against wrong generators.
//!
//! - `the_generated_collections_agree_with_the_model_and_their_mutants_do_not`: every driver,
//!   every state up to three elements; then a small fixed sample of the mutants
//!   `oir-fuzz-borrow mutate --model` makes of every family of drivers. A survivor that is
//!   not in `data/model/survivors.txt` fails the test.
//! - `the_generated_collections_agree_with_the_model_deep` (ignored; no workflow runs it):
//!   four elements, two-command cases, two-command re-entry scripts (`MODEL_SHARD=I/M`).
//! - `the_model_kills_the_holes_of_the_reviews`: the mutants the two reviews of #186 found
//!   the static rule accepting (`tests/data/holes`), each killed by a case.
//! - `the_model_kills_the_mutants_of_the_review_of_208`: the mutants on paths no driver reached
//!   before (`tests/data/holes208`), each killed by the drivers its script names.
//! - `the_map_seed_moves_the_table_and_nothing_a_program_sees`: the `Map` seed, with a mutant
//!   that drops it.
//! - `a_global_vec_of_resources_stays_illegal_until_it_is_driven`: ties the `unobservable`
//!   survivors of `Vec.truncate` to `global_holds_resource`.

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
    // `MODEL_SHARD=I/M`: the drivers whose index is I modulo M (the deep variant in parts).
    let shard = std::env::var("MODEL_SHARD").ok().and_then(|s| {
        let (i, m) = s.split_once('/')?;
        Some((i.parse::<usize>().ok()?, m.parse::<usize>().ok()?))
    });
    let configs: Vec<model::Config> = model::configs(n)
        .into_iter()
        .enumerate()
        .filter(|(k, _)| shard.is_none_or(|(i, m)| k % m == i))
        .map(|(_, c)| c)
        .collect();
    let results = each(&configs, |c| {
        let d = model::driver(c).unwrap_or_else(|e| panic!("{e}"));
        let suite = model::suite(c, n, deep);
        (
            c.name(),
            suite.cases.len() as u64,
            model::validate(&suite, &d.module, &d),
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

fn threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get())
}

/// The CI variant. Agreement: every driver of every family on its whole suite, under the debug
/// checks and the loan tracker. Teeth: 16 well-formed mutants a family, one of each kind
/// (`oir-fuzz-borrow mutate --model --n 3 --per 16 --seed 45000` is the same sample), each
/// run on every driver of every family that has the mutated function's text. The survivors
/// must be the ones listed in `data/model/survivors.txt` (by driver, mutation and the hash
/// of the function text), which says of each why no case can tell it from the generated
/// function.
#[test]
fn the_generated_collections_agree_with_the_model_and_their_mutants_do_not() {
    let n = 3;
    let families = model::families(n);
    let built = each(&families, |f| {
        model::family(f, n, false).unwrap_or_else(|| {
            // Which driver, and on which case.
            for c in f {
                let d = model::driver(c).unwrap_or_else(|e| panic!("{e}"));
                if let Some(m) = model::validate(&model::suite(c, n, false), &d.module, &d) {
                    panic!(
                        "{}: the generated code and the model disagree\n{}",
                        c.name(),
                        m.describe()
                    );
                }
            }
            unreachable!()
        })
    });
    let runs: u64 = built
        .iter()
        .flatten()
        .map(|(_, s)| s.cases.len() as u64)
        .sum();
    eprintln!(
        "model: n = {n}: {} families, {} drivers, {runs} runs agree",
        families.len(),
        built.iter().map(Vec::len).sum::<usize>()
    );
    let known: Vec<&str> = include_str!("data/model/survivors.txt")
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| l.split(" # ").next().unwrap().trim())
        .collect();
    // A listed survivor is not run again (its key pins the function text it was read on);
    // `MODEL_RERUN_KNOWN=1` runs it, and then a listed one that is killed fails the test.
    let rerun = std::env::var_os("MODEL_RERUN_KNOWN").is_some();
    let skip: std::collections::HashSet<String> = if rerun {
        Default::default()
    } else {
        known.iter().map(|k| k.to_string()).collect()
    };
    let st = mutate::mutate_model_known(&built, 45_000, 16, &mutate::Kind::ALL, threads(), &skip);
    eprintln!("mutants against the model: {}", st.to_json());
    assert!(runs >= 150_000, "{runs}");
    let lines: Vec<String> = st.survivors.iter().map(mutate::Survivor::key).collect();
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
        "survivors not listed:\n{}\nlisted and no longer drawn, or (with MODEL_RERUN_KNOWN) killed:\n{}",
        unknown
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        gone.iter().map(|s| **s).collect::<Vec<_>>().join("\n")
    );
    // Every draw is a well-formed mutant or counted as one that is not.
    assert!(
        st.mutants >= 300 && st.killed * 10 >= st.mutants * 8,
        "{}",
        st.to_json()
    );
}

/// The larger variant: four elements, two-command cases and two-command re-entry scripts
/// (the second command from `model::followups`). `cargo test -p onuri-fuzz-borrow --release
/// --test model -- --ignored`; `MODEL_SHARD=I/M` runs one part of it.
#[test]
#[ignore = "the deep variant of the model validation (ADR-0045): run by hand or in shards"]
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

/// The mutants the review of #208 found on paths no driver reached (issue #174, items 2 to 4),
/// as edit scripts that name the drivers that reach them (`# on`): `Map.rebuild` zeroing the
/// table size before its `try` allocation (a heap limit that admits the entries and refuses
/// the table, in both growth modes), `grow` zeroing the capacity before it allocates (the
/// `max_cap` texts under a heap limit), `need > maxc` made `>=` (the `max_cap` text at its
/// boundary), and the index table sized for `need` instead of `2 * need` (the fill scope).
#[test]
fn the_model_kills_the_mutants_of_the_review_of_208() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/holes208");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "ed"))
        .collect();
    files.sort();
    assert!(files.len() >= 7, "{}", files.len());
    let survivors: Vec<String> = each(&files, |f| {
        let name = f.file_name().unwrap().to_string_lossy().into_owned();
        let script = std::fs::read_to_string(f).unwrap();
        // The drivers as generated are validated by the test above.
        match model::kills_script_with(&script, 3, false, false) {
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

/// Issue #201 items 2 and 3 and the `elem.addr` gap reported there by #222's review (ADR-0049
/// entry condition 4): the survivors of the mutation campaigns that were read as equivalent or
/// equivalent in effect only because the debug checks could not see what they do. Each script
/// of `tests/data/tracker201/model` is such a mutant (drop glue that zeroes the length of the
/// value it drops; `grow` copying the old capacity; a copy or shift one slot past an array into
/// the field after it), and the model's drivers now kill each one. Without the `copy.bytes`
/// check the two `grow` scripts survive, and without the glue watch the glue script does. The
/// two `elem.addr` scripts are killed by either check: on a state that is not full, the extra
/// slot is past the length and never written (the `copy.bytes` check); on a full one, it is the
/// `len` field (the array bound, which `tracker201/elemaddr_remove_past_array` tests alone).
#[test]
fn the_model_kills_the_blind_spot_mutants_of_201() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tracker201/model");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "ed"))
        .collect();
    files.sort();
    assert_eq!(files.len(), 5);
    let survivors: Vec<String> = each(&files, |f| {
        let name = f.file_name().unwrap().to_string_lossy().into_owned();
        let script = std::fs::read_to_string(f).unwrap();
        // `# n N`: the state size the survivor was found at (a `cap 4` driver needs 4).
        let n = script
            .lines()
            .find_map(|l| l.strip_prefix("# n ")?.trim().parse().ok())
            .unwrap_or(3);
        match model::kills_script_with(&script, n, false, false) {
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

/// Issue #251 (#245's review, minor): `remove` and `swap_remove` of every collection move the
/// element out before they store the new length, so they are not exempt from the rule that a
/// method's own store of a lower length kills the slots it uncovers at once (only `pop` and
/// `truncate` are, `interp::dbg::moves_out`). Each script of `tests/data/tracker251/model`
/// stores the length first and then reads the uncovered slot; the program's behaviour does not
/// change, and each survived while the exemption covered `remove` and `swap_remove`.
#[test]
fn the_model_kills_length_stores_hoisted_in_remove_251() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tracker251/model");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "ed"))
        .collect();
    files.sort();
    assert_eq!(files.len(), 4);
    let survivors: Vec<String> = each(&files, |f| {
        let name = f.file_name().unwrap().to_string_lossy().into_owned();
        let script = std::fs::read_to_string(f).unwrap();
        let n = script
            .lines()
            .find_map(|l| l.strip_prefix("# n ")?.trim().parse().ok())
            .unwrap_or(3);
        match model::kills_script_with(&script, n, false, false) {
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

/// The `Map` seed (ADR-0030; issue #174 item 5). The cases with the most entries of the two
/// `Map<Res>` drivers without limits run with two host seeds (`model::validate` runs a smaller
/// probe of the same kind on every `Map` driver): the output is the model's with either (the seed changes nothing a program can
/// see), and the instructions run differ on some case of a seeded map (the probe sequences
/// moved, so the seed reached the hash) and on no case of a map built by
/// `Map::new_unseeded` or `Map::with_capacity_unseeded` (they hash with seed 0 and never read
/// the host's). The same check on a mutant that deletes the store of the seed in
/// `Map.rebuild` (every map then hashes with seed 0, which no output shows) must fail.
#[test]
fn the_map_seed_moves_the_table_and_nothing_a_program_sees() {
    use model::{CTOR_TRY_OR_UNSEEDED, CTOR_WITH_CAPACITY_UNSEEDED, Kind, Opts};
    let n = 2;
    let configs: Vec<model::Config> = model::configs(n)
        .into_iter()
        .filter(|c| {
            c.kind == Kind::Map && c.elem == model::Elem::Res && c.heap == 0 && c.max_cap == 0
        })
        .collect();
    // Plain and tight growth (`model::validate` runs a smaller probe on every `Map` driver).
    assert_eq!(configs.len(), 2);
    // (cases whose instruction counts differ, unseeded cases whose counts differ)
    let check = |m: &onuri_interp::ir::Module, d: &model::Driver, s: &model::Suite| {
        let (mut moved, mut unseeded_moved) = (0, 0);
        for (case, want) in &s.cases {
            // The cases with the most entries (the fill scope, the largest states).
            if case.tape.len() < 16 || case.tape.last() == Some(&model::LEAVE) {
                continue;
            }
            let run = |seed| {
                model::observed_opts(
                    m,
                    &d.checks,
                    case,
                    &Opts {
                        seed: Some(seed),
                        ..Opts::default()
                    },
                )
            };
            let (a, ia) = run(0x5eed_0001);
            let (b, ib) = run(0x9e37_79b9_7f4a_7c15);
            assert_eq!(&a, want, "{}: seed 1\n{:?}", d.cfg.name(), case);
            assert_eq!(&b, want, "{}: seed 2\n{:?}", d.cfg.name(), case);
            let unseeded = matches!(
                case.tape.first(),
                Some(&CTOR_TRY_OR_UNSEEDED | &CTOR_WITH_CAPACITY_UNSEEDED)
            );
            if ia != ib {
                if unseeded {
                    unseeded_moved += 1;
                } else {
                    moved += 1;
                }
            }
        }
        (moved, unseeded_moved)
    };
    let results = each(&configs, |c| {
        let d = model::driver(c).unwrap_or_else(|e| panic!("{e}"));
        let s = model::suite(c, n, false);
        let real = check(&d.module, &d, &s);
        let mut m = d.module.clone();
        let f = format!("@Map<u32, {}>.rebuild", model::elem_name(c));
        // Block 10 of `rebuild`: `%s = call_extern @rand_seed()`, the seed field's address, and
        // its store, which the mutant deletes.
        mutate::apply_script(&mut m, &format!("fn {f}\ndel 10 2 1\n")).unwrap();
        onuri_interp::check::check(&m).unwrap();
        let mutant = check(&m, &d, &s);
        (c.name(), real, mutant)
    });
    for (name, (moved, unseeded_moved), (m_moved, _)) in results {
        assert!(moved > 0, "{name}: no case shows the seed");
        assert_eq!(unseeded_moved, 0, "{name}: an unseeded map read the seed");
        assert_eq!(
            m_moved, 0,
            "{name}: the mutant without the seed store is not caught"
        );
    }
}

/// `Vec.truncate` and the drop glue of a `Vec` or `Map` run destructors with the length
/// lowered before each one runs, but only a `FixedVec`'s and a `FixedMap`'s are driven with
/// destructors that re-enter by name: a `Vec` or `Map` of resources cannot be a global
/// (`global_holds_resource`, RFC-0012 §4.7.1), and a local cannot be reached by name from a
/// destructor. The survivors of `Vec.truncate` that move the length store behind the
/// destructor call are listed as unobservable for that reason. If such a global becomes
/// legal, this test fails until the model has global `Vec` (and `Map`) drivers whose
/// destructors re-enter.
#[test]
fn a_global_vec_of_resources_stays_illegal_until_it_is_driven() {
    let rule = |d: &onuri_interp::Diag| {
        d.extra
            .iter()
            .find(|(k, _)| *k == "rule")
            .map(|(_, v)| v.clone())
    };
    for (ty, kind) in [
        ("Vec<Conn>", model::Kind::Vec),
        ("Map<u32, Conn>", model::Kind::Map),
    ] {
        let src = format!(
            "#[drop(close)] resource struct Conn {{ id: u32 }}\nfn close(c: Conn) {{ let _ = c.id; }}\nglobal var G: {ty} = {}::new();\n#[entry] fn main() {{ }}\n",
            &ty[..3]
        );
        let driven = model::configs(3)
            .iter()
            .any(|c| c.kind == kind && c.global && c.drops());
        match onuri_interp::front::compile_with(&src, onuri_interp::front::Candidate::A) {
            Err(d) => assert_eq!(
                rule(&d).as_deref(),
                Some("global_holds_resource"),
                "{ty}: {}",
                d.to_json()
            ),
            Ok(_) => assert!(
                driven,
                "a global {ty} of resources is legal now: add global {kind:?} drivers whose destructors re-enter (model::configs), and read the `unobservable` survivors of `Vec.truncate` again"
            ),
        }
    }
    // A `Vec` of resources inside a fixed global is kept out by another rule: a fixed global
    // needs integer elements (`all_ints` in the lowering; no rule name). Stage 4 may relax it
    // (`FixedVec<Conn, 8>` globals are expected); then this fails until the model drives a
    // fixed global of `Vec`s whose destructors re-enter.
    for ty in ["FixedVec<Vec<Conn>, 2>", "FixedMap<u32, Vec<Conn>, 2>"] {
        let src = format!(
            "#[drop(close)] resource struct Conn {{ id: u32 }}\nfn close(c: Conn) {{ let _ = c.id; }}\nglobal var G: {ty} = {}::new();\n#[entry] fn main() {{ }}\n",
            &ty[..ty.find('<').unwrap()]
        );
        match onuri_interp::front::compile_with(&src, onuri_interp::front::Candidate::A) {
            Err(d) => assert!(
                d.msg.contains("needs integer elements"),
                "{ty}: {}",
                d.to_json()
            ),
            Ok(_) => panic!(
                "a global {ty} is legal now: a destructor can reach a `Vec` of resources by name; add drivers for it (model::configs) and read the `unobservable` survivors of `Vec.truncate` again"
            ),
        }
    }
}
