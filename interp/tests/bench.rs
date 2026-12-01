//! Benchmark tasks 11–20: references pass, task texts match the graders, wrong solutions fail.

use onuri_interp::bench::{BENCH, Task, check_text, find, register};
use onuri_interp::front::Candidate;
use onuri_interp::pilot::{Lang, grade, grade_lang, grade_rust, is_task, prompt};

fn reference(file: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/../pilot/reference/{file}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[test]
fn references_pass_every_case_under_a_and_in_rust() {
    for task in BENCH {
        assert!(is_task(task), "{task}");
        let g = grade(
            task,
            Candidate::A,
            &reference(&format!("{task}.a.onu")),
            true,
        );
        assert!(g.ok(), "{task} A: {g:?}");
        assert!(g.total >= 11, "{task}: {} cases", g.total);
        let g = grade_rust(task, &reference(&format!("{task}.rs")), true);
        assert!(g.ok(), "{task} rust: {g:?}");
    }
}

#[test]
fn task_texts_match_the_graders() {
    for task in BENCH {
        let t = find(task).unwrap();
        check_text(t).unwrap();
        // The text compiled in is the file in pilot/tasks, and it is what the agent gets.
        let file = std::fs::read_to_string(format!(
            "{}/../pilot/tasks/{task}.md",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        assert_eq!(t.text, file, "{task}");
        let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."));
        let p = prompt(task, Lang::Onuri(Candidate::A), root).unwrap();
        assert!(p.contains(&format!("# Task: {task}")), "{task}");
    }
}

fn fails(task: &str, lang: Lang, src: &str, want: &str) {
    let g = grade_lang(task, lang, src);
    assert!(g.compiled && !g.ok(), "{task}: {g:?}");
    let d = g.detail.unwrap();
    assert!(d.contains(want), "{task}: wanted `{want}` in {d}");
}

#[test]
fn wrong_solutions_fail() {
    let a = Lang::Onuri(Candidate::A);
    let mutate = |task: &str, from: &str, to: &str| {
        let src = reference(&format!("{task}.a.onu"));
        assert!(src.contains(from), "{task}: `{from}` not in the reference");
        src.replace(from, to)
    };
    // One plausible mistake per task; each must fail on some case.
    for (task, from, to) in [
        ("varint", "(b & 127) << shift", "(b & 255) << shift"),
        (
            "strip",
            "if c == 10 { state = 0; } else { i = i + 1; }",
            "i = i + 1; if c == 10 { state = 0; }",
        ),
        ("stable", "keys[j - 1] > k", "keys[j - 1] >= k"),
        ("lowerbound", "if a[mid] < q", "if a[mid] <= q"),
        ("fractions", "num = num / g;", ""),
        ("ema", "* 0.25", "* 0.5"),
        (
            "automaton",
            "if i > 0 { k = k + 4 * c[i - 1]; }",
            "if i > 0 { k = k + 4 * next[i - 1]; }",
        ),
        ("bitrev", "var low = 32u32;", "var low = 0u32;"),
        ("rotate", "reverse(&mut a[k..n]);", ""),
    ] {
        let g = grade(task, Candidate::A, &mutate(task, from, to), true);
        assert!(g.compiled && !g.ok(), "{task}: {g:?}");
    }
    // quota: the file that stops the run must be closed too.
    let leak = mutate("quota", "#[drop(close)] resource", "resource");
    fails("quota", a, &leak, "never closed");
    // quota: closing after the output breaks the required order.
    let late = mutate("quota", "close(f);\n", "")
        .replace("output(total);", "output(total);\n        close(f);");
    fails("quota", a, &late, "wrong order");
    // rotate: the heap is forbidden (Rust can allocate; Onuri A cannot).
    let heap = reference("rotate.rs").replace(
        "reverse(&mut a[..n]);",
        "reverse(&mut a[..n]);\n    let copy = a.to_vec();\n    drop(copy);",
    );
    fails("rotate", Lang::Rust, &heap, "uses the heap");
    // The other tasks allow the heap: the Rust references allocate and pass.
    assert!(reference("stable.rs").contains("Vec"));
}

#[test]
fn the_no_heap_extern_block_is_needed() {
    // The pilot confound: a `#[cap(no_heap)]` main calling externs without the attribute is
    // rejected. The rotate text starts with `#![cap(no_heap)]`; the reference shows it is enough.
    let src = reference("rotate.a.onu")
        .replace("#![cap(no_heap)]\n", "")
        .replace("#[entry]", "#[cap(no_heap)] #[entry]");
    let g = grade("rotate", Candidate::A, &src, true);
    assert!(!g.compiled, "{g:?}");
    assert!(g.error.unwrap().contains("not `cap(no_heap)`"));
}

static OUTSIDE: Task = Task {
    name: "test-outside-double",
    text: "# Task: double\n",
    cases: |hidden| {
        let mut c = vec![vec![1], vec![2]];
        if hidden {
            c.push(vec![500]);
        }
        c
    },
    expected: |i| i.iter().map(|x| x * 2).collect(),
    trace: None,
    no_heap: false,
};

#[test]
fn tasks_defined_outside_the_crate_are_graded_by_name() {
    assert!(!is_task("test-outside-double"));
    register(&OUTSIDE);
    register(&OUTSIDE); // again: no effect
    assert!(is_task("test-outside-double"));
    let ok = "extern fn input_len() -> u32;\nextern fn input(i: u32) -> u32;\nextern fn output(v: u32);\n\
              #[entry]\nfn main() { var i = 0u32; while i < input_len() { output(input(i) * 2); i = i + 1; } }\n";
    let g = grade_lang("test-outside-double", Lang::Onuri(Candidate::A), ok);
    assert!(g.ok() && g.total == 3, "{g:?}");
    let wrong = ok.replace("input(i) * 2", "input(i) + 2");
    let g = grade_lang("test-outside-double", Lang::Onuri(Candidate::A), &wrong);
    // Case 0 (1 + 2 is not 2) fails, and visible failures are shown in full.
    assert!(
        g.compiled && !g.ok() && g.error.as_deref().unwrap().contains("case 0"),
        "{g:?}"
    );
    let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."));
    let p = prompt("test-outside-double", Lang::Rust, root).unwrap();
    assert!(p.contains("# Task: double"));
}
