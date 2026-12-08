//! ADR-0054 decision 4 item 2: the grader's limits per language. Each limit is checked twice:
//! it is set on the case (read back from the case's own `/proc/self/limits`), and it ends a
//! program that passes it, in each language it applies to. The judges' reproducers that the
//! grader answers (the shared `mmap`, the forked children) run through `pilot grade`. Its own
//! test binary: the limits it lowers are global to the process, so the tests run one at a time.

use std::time::{Duration, Instant};

use onuri_interp::bench::{
    GRADE_NET_SECS, GRADE_POOL, LIMITS_MARK, Limits, NATIVE_CPU_MAX_SECS, POOL_MARK, Task, limits,
    limits_paragraph, register,
};
use onuri_interp::front::Candidate;
use onuri_interp::pilot::{
    CASE_STACK_BYTES, Failure, GRADE_NET, Grade, Lang, NATIVE_COMPILE_WALL, NATIVE_DATA_BYTES,
    NATIVE_FSIZE_BYTES, ONURI_COMPILE_CPU_SECS, ONURI_COMPILE_TIMEOUT, TS_DATA_BYTES,
    flagged_words, grade_files, isolate_onuri_runs, onuri_pool, onuri_steps_per_case, run_timeout,
    set_grade_net, set_native_compile_limits, set_native_fsize, set_onuri_compile_cpu,
    set_onuri_compile_timeout, set_onuri_pool,
};

const PILOT: &str = env!("CARGO_BIN_EXE_pilot");

/// The tests change the grader's limits, which are global: they run one at a time.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// A sample of the shared limits paragraph as a task text holds it (decision 4 item 4 writes
/// the real ones): wrapped as markdown wraps it, with the task's own native CPU limits.
const SAMPLE: &str = "# Task: sample

Some text before.

**Limits per grade:** Onuri 1,600,000,000 interpreter steps for all the cases of a grade
together; Rust 2 s, Python 3 s and TypeScript 4 s of CPU time (user and system) per case. A plain
operation costs 1 step and `Map::get` 104 steps. Memory: Onuri 33,554,432 interpreter slots;
Rust, Python and TypeScript 2 GiB (TypeScript's runtime start-up is not counted). Stack:
Rust and Python run with an 8 MiB main-thread stack that the program cannot raise (Python:
about 15,000 frames after `sys.setrecursionlimit`; its default limit is 1,000). TypeScript's
recursion room is set by Node.js itself, about 12,000 frames, and does not change. Threads get
their runtime's default stack (Python 8 MiB, Rust 2 MiB, a Node.js `Worker` 4 MiB) unless the
program sets a size, and each thread's full stack size counts toward the memory limit, used or
not. Onuri allows 65,536 nested calls. The cases of
one grade share 2,700 s of wall-clock time, and a grade cut there fails: operations that are
slow per step (front inserts into large vectors, large allocations) can reach it before the
steps run out. A program reads only its input and writes only its output; it starts no other
process. Threads are allowed. A program that breaks this rule is recorded; the sandbox, not a
review, enforces it.

More text after.
";

fn echo_cases(_hidden: bool) -> Vec<Vec<u32>> {
    vec![vec![1], vec![2], vec![3]]
}

fn echo_expected(c: &[u32]) -> Vec<u32> {
    c.to_vec()
}

/// A task named `name` whose text is `text`, whose three cases each expect their input back.
fn task(name: &'static str, text: String) -> &'static Task {
    Box::leak(Box::new(Task {
        name,
        text: Box::leak(text.into_boxed_str()),
        cases: echo_cases,
        expected: echo_expected,
        trace: None,
        no_heap: false,
        contract: None,
    }))
}

/// A task with the shared paragraph and native CPU limits of `secs` seconds, registered.
fn pool_task(name: &'static str, secs: u64) -> &'static str {
    let t = task(
        name,
        format!(
            "# Task: {name}\n\n{}\n\n| 1 | 1 |\n",
            limits_paragraph(secs, secs, secs)
        ),
    );
    register(t);
    name
}

/// An echo program in `lang`, which first runs `pre` (source in that language).
fn echo(lang: Lang, pre: &str) -> Vec<(String, String)> {
    let src = match lang {
        Lang::Onuri(_) => format!(
            "extern fn input_len() -> u32;\nextern fn input(i: u32) -> u32;\nextern fn output(v: u32);\n\n#[entry]\nfn main() {{\n{pre}\n    for i in 0..input_len() {{\n        output(input(i));\n    }}\n}}\n"
        ),
        Lang::Python => {
            format!("{pre}\nfor i in range(host.input_len()):\n    host.output(host.input(i))\n")
        }
        Lang::Ts => format!(
            "{pre}\nfor (let i = 0; i < host.input_len(); i++) host.output(host.input(i));\n"
        ),
        Lang::Rust => format!(
            "fn main() {{\n{pre}\n    for i in 0..host::input_len() {{\n        host::output(host::input(i));\n    }}\n}}\n"
        ),
    };
    vec![(format!("main.{}", lang.ext()), src)]
}

/// Whether `cmd` can be run; prints a note when the tests that need it are skipped.
fn have(cmd: &str) -> bool {
    let ok = std::process::Command::new(cmd)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("note: `{cmd}` not found; skipping its limit tests");
    }
    ok
}

/// The native languages whose toolchain is installed.
fn natives() -> Vec<Lang> {
    let mut v = Vec::new();
    if have("rustc") {
        v.push(Lang::Rust);
    }
    if have("python3") {
        v.push(Lang::Python);
    }
    if have("node") {
        v.push(Lang::Ts);
    }
    v
}

fn detail(g: &Grade) -> String {
    g.detail.clone().unwrap_or_default()
}

// The paragraph and its parser.

#[test]
fn the_shared_paragraph_is_read_from_the_text() {
    let t = task("sample", SAMPLE.to_string());
    assert_eq!(
        limits(t).unwrap(),
        Some(Limits {
            onuri_steps: GRADE_POOL,
            pool: true,
            rust: Duration::from_secs(2),
            python: Duration::from_secs(3),
            ts: Duration::from_secs(4),
        })
    );
    // The sample is the paragraph the parser writes, word for word.
    let para = &SAMPLE[SAMPLE.find(POOL_MARK).unwrap()..SAMPLE.find("\n\nMore").unwrap()];
    assert!(
        para.split_whitespace()
            .eq(limits_paragraph(2, 3, 4).split_whitespace())
    );
    // Every figure it states but the native limits is the grader's own.
    let p = limits_paragraph(1, 1, 1);
    assert!(p.contains("Onuri 1,600,000,000 interpreter steps") && GRADE_POOL == 1_600_000_000);
    assert!(p.contains("Onuri 33,554,432 interpreter slots"));
    assert!(p.contains("an 8 MiB main-thread stack") && CASE_STACK_BYTES == 8 << 20);
    assert!(p.contains("(Python 8 MiB, Rust 2 MiB"));
    assert!(p.contains("Onuri allows 65,536 nested calls"));
    assert_eq!(onuri_interp::interp::CALL_DEPTH_LIMIT, 65_536);
    assert_eq!(onuri_interp::interp::MEM_SLOTS, 33_554_432);
    assert!(p.contains("TypeScript 2 GiB") && NATIVE_DATA_BYTES == 2 << 30);
    assert!(p.contains("share 2,700 s") && GRADE_NET == Duration::from_secs(GRADE_NET_SECS));
    assert_eq!(GRADE_NET_SECS, 2_700);
    // Malformed: a word changed, a limit out of range or not whole, the mark alone, both marks.
    let bad = [
        SAMPLE.replace("Threads are allowed", "Threads are welcome"),
        SAMPLE.replace("1,600,000,000", "1,700,000,000"),
        SAMPLE.replace("33,554,432", "33,554,433"),
        SAMPLE.replace("65,536 nested", "65,537 nested"),
        SAMPLE.replace("an 8 MiB main-thread", "a 16 MiB main-thread"),
        SAMPLE.replace("2,700 s", "2,800 s"),
        SAMPLE.replace("Rust 2 s", "Rust 0 s"),
        SAMPLE.replace("Rust 2 s", &format!("Rust {} s", NATIVE_CPU_MAX_SECS + 1)),
        SAMPLE.replace("Python 3 s", "Python 2.5 s"),
        SAMPLE.replace("TypeScript 4 s", "TypeScript s"),
        format!("{POOL_MARK} Onuri 1,600,000,000 interpreter steps.\n"),
        format!(
            "{SAMPLE}\n{LIMITS_MARK} Onuri 5 interpreter steps; Rust 1 s; Python 1 s; TypeScript 1 s.\n"
        ),
    ];
    for (i, text) in bad.into_iter().enumerate() {
        let t = task("sample-bad", text);
        assert!(limits(t).is_err(), "case {i} should be malformed");
    }
    // The largest native limit a text may state.
    let t = task("sample-max", limits_paragraph(NATIVE_CPU_MAX_SECS, 1, 1));
    assert_eq!(
        limits(t).unwrap().unwrap().rust,
        Duration::from_secs(NATIVE_CPU_MAX_SECS)
    );
}

/// `kvlog`'s per-case paragraph still reads, its seconds now CPU seconds.
#[test]
fn the_per_case_paragraph_still_reads() {
    let l = limits(onuri_interp::bench::find("kvlog").unwrap())
        .unwrap()
        .unwrap();
    assert!(!l.pool);
    assert_eq!(l.onuri_steps, 600_000_000);
    assert_eq!(run_timeout("kvlog", Lang::Python), Duration::from_secs(4));
    assert_eq!(onuri_pool("kvlog"), None);
}

// Onuri: the step pool.

/// A loop of about `n` steps, in Onuri, run on the first case only (input 1).
fn onuri_loop_on_first(n: u32) -> String {
    format!(
        "    var s = 0u32;\n    if input(0) == 1u32 {{\n        for i in 0u32..{n}u32 {{\n            s = s +% i;\n        }}\n    }}\n    if s == 1u32 {{\n        output(s);\n    }}"
    )
}

/// A loop of about `n` steps, in Onuri, run on every case.
fn onuri_loop(n: u32) -> String {
    format!(
        "    var s = 0u32;\n    for i in 0u32..{n}u32 {{\n        s = s +% i;\n    }}\n    if s == 1u32 {{\n        output(s);\n    }}"
    )
}

/// The cases of a grade share one pool: each case's budget is what the earlier ones left, the
/// case that spends it is `timed out` and ends the grade, and the steps charged are exactly the
/// steps each case took (`onuri_steps_per_case`, the metering). In process and in a child.
#[test]
fn the_cases_of_a_grade_share_one_step_pool() {
    let _s = serial();
    let name = pool_task("limits-pool", 1);
    let lang = Lang::Onuri(Candidate::A);
    let files = echo(lang, &onuri_loop(20_000));
    let each: Vec<u64> = onuri_steps_per_case(name, &files)
        .into_iter()
        .map(Result::unwrap)
        .collect();
    let total: u64 = each.iter().sum();
    for isolated in [false, true] {
        if isolated {
            isolate_onuri_runs(PILOT.into());
        }
        // The stated pool: every case passes, and each case's count is the metered one.
        set_onuri_pool(None);
        assert_eq!(onuri_pool(name), Some(GRADE_POOL));
        let g = grade_files(name, lang, &files, true);
        assert!(g.ok(), "{g:?}");
        assert_eq!(g.failure, None);
        assert_eq!(
            g.steps,
            each.iter().map(|&n| Some(n)).collect::<Vec<_>>(),
            "isolated: {isolated}"
        );
        // A pool of exactly the total: passes. One step less: the last case spends it.
        set_onuri_pool(Some(total));
        let g = grade_files(name, lang, &files, true);
        assert!(g.ok(), "{g:?}");
        set_onuri_pool(Some(total - 1));
        let g = grade_files(name, lang, &files, true);
        set_onuri_pool(None);
        assert_eq!((g.passed, g.total), (2, 3), "{g:?}");
        assert_eq!(g.failure, Some(Failure::TimedOut));
        assert!(
            detail(&g).contains("the grade's step pool of"),
            "{}",
            detail(&g)
        );
        assert_eq!(g.steps[..2], [Some(each[0]), Some(each[1])]);
        assert!(g.steps[2].unwrap() >= each[2] - 1, "{:?}", g.steps);
        // The same program under a per-case budget of `total - 1` passes every case: the pool
        // is what failed it.
        assert!(total - 1 > each[2]);
    }
}

/// A case that spends the pool ends the grade: the cases after it are not run.
#[test]
fn a_spent_pool_ends_the_grade() {
    let _s = serial();
    let name = pool_task("limits-pool-first", 1);
    isolate_onuri_runs(PILOT.into());
    let lang = Lang::Onuri(Candidate::A);
    set_onuri_pool(Some(100_000));
    let g = grade_files(
        name,
        lang,
        &echo(lang, &onuri_loop_on_first(1_000_000)),
        true,
    );
    set_onuri_pool(None);
    assert_eq!((g.passed, g.total), (0, 3), "{g:?}");
    assert_eq!(g.failure, Some(Failure::TimedOut));
    assert_eq!(g.steps[1..], [None, None]);
}

// The grade's wall-clock net.

/// The cases of a grade share a wall-clock net; a case it cuts, and every case after it, fails
/// as `wall_net`: a tallied failure of the program, never `over_time`. Onuri (in a child, whose
/// steps would allow far more) and a native program that sleeps (no CPU time).
#[test]
fn the_grade_net_is_a_tallied_failure() {
    let _s = serial();
    let name = pool_task("limits-net", 600);
    isolate_onuri_runs(PILOT.into());
    let mut langs = vec![(
        Lang::Onuri(Candidate::A),
        "    loop {\n        if input_len() == 99u32 {\n            break;\n        }\n    }",
    )];
    if have("python3") {
        langs.push((Lang::Python, "import time\ntime.sleep(30)"));
    }
    for (lang, pre) in langs {
        set_grade_net(Duration::from_secs(2));
        let t = Instant::now();
        let g = grade_files(name, lang, &echo(lang, pre), true);
        set_grade_net(GRADE_NET);
        assert!(t.elapsed() < Duration::from_secs(20), "{:?}", t.elapsed());
        assert!(!g.ok() && !g.over_time && !g.harness_error, "{g:?}");
        assert_eq!((g.passed, g.total), (0, 3), "{g:?}");
        assert_eq!(g.failure, Some(Failure::WallNet), "{g:?}");
        assert!(g.wall_net);
        assert!(detail(&g).starts_with("wall net: "), "{}", detail(&g));
    }
}

/// A native case's own wall-clock net, `2 L + 30 s`, cuts a program that sleeps under a CPU
/// limit of 1 s: at 32 s, as `wall_net`.
#[test]
fn a_native_case_has_its_own_wall_net() {
    if !have("python3") {
        return;
    }
    let _s = serial();
    let name = pool_task("limits-own-net", 1);
    let lang = Lang::Python;
    let src = echo(
        lang,
        "import time\nif host.input(0) == 1:\n    time.sleep(40)",
    );
    let t = Instant::now();
    let g = grade_files(name, lang, &src, true);
    let took = t.elapsed();
    assert!(
        took >= Duration::from_secs(32) && took < Duration::from_secs(39),
        "{took:?}"
    );
    assert_eq!((g.passed, g.total), (2, 3), "{g:?}");
    assert_eq!(g.failure, Some(Failure::WallNet));
    assert!(
        detail(&g).contains("its wall-clock net of 32 s"),
        "{}",
        detail(&g)
    );
}

// The compile limits.

/// The Onuri compile child has 30 s of CPU time, and a compile that passes it fails the grade
/// as a compile failure (here lowered to 1 s, with the wall clock far above it).
#[test]
fn the_onuri_compile_has_a_cpu_limit() {
    let _s = serial();
    assert_eq!(ONURI_COMPILE_CPU_SECS, 30);
    assert_eq!(ONURI_COMPILE_TIMEOUT, Duration::from_secs(120));
    isolate_onuri_runs(PILOT.into());
    let n = 20_000;
    let vs: Vec<String> = (0..n).map(|i| format!("V{i}")).collect();
    let arms: String = (0..n)
        .map(|i| format!("        E::V{i} => {{ output({i}); }}\n"))
        .collect();
    let slow = format!(
        "extern fn input(i: u32) -> u32;\nextern fn output(v: u32);\nenum E {{ {} }}\nfn pick(x: u32) -> E {{ if x == 0 {{ return E::V1; }} return E::V0; }}\n#[entry]\nfn main() {{\n    let e = pick(input(0));\n    match e {{\n{arms}    }}\n}}\n",
        vs.join(", ")
    );
    set_onuri_compile_cpu(1);
    set_onuri_compile_timeout(Duration::from_secs(100));
    let g = onuri_interp::pilot::grade("conntrack", Candidate::A, &slow, true);
    set_onuri_compile_cpu(ONURI_COMPILE_CPU_SECS);
    set_onuri_compile_timeout(ONURI_COMPILE_TIMEOUT);
    assert!(!g.compiled && !g.over_time, "{g:?}");
    assert_eq!(
        g.error.as_deref(),
        Some("compile exceeded the CPU-time limit of 1 s")
    );
    assert_eq!(g.failure, Some(Failure::CompileError));
}

/// A native compile or check step has a CPU limit and a wall-clock net (120 s and 240 s,
/// lowered here); a step cut by either is a compile failure, never `over_time`.
#[test]
fn native_compiles_have_a_cpu_limit_and_a_wall_net() {
    let _s = serial();
    assert_eq!(NATIVE_COMPILE_WALL, Duration::from_secs(240));
    for lang in natives() {
        // A wall-clock net of 1 ms: no compile or check step ends in time.
        set_native_compile_limits(120, Duration::from_millis(1));
        let g = grade_files("ring", lang, &echo(lang, ""), true);
        assert!(!g.compiled && !g.over_time, "{lang:?}: {g:?}");
        assert_eq!(
            g.error.as_deref(),
            Some("compile exceeded the time limit of 0.001 s"),
            "{lang:?}"
        );
        assert_eq!(g.failure, Some(Failure::CompileError));
    }
    // CPU: `rustc` on a program that takes it more than a second.
    if have("rustc") {
        let body: String = (0..3000)
            .map(|i| format!("    let v{i}: Vec<u64> = (0..{i}u64).map(|x| x * {i} + 1).collect();\n    host::output(v{i}.len() as u32 * 0);\n"))
            .collect();
        set_native_compile_limits(1, Duration::from_secs(200));
        let t = Instant::now();
        let g = grade_files(
            "ring",
            Lang::Rust,
            &[("main.rs".into(), format!("fn main() {{\n{body}}}\n"))],
            true,
        );
        set_native_compile_limits(120, NATIVE_COMPILE_WALL);
        assert!(!g.compiled && !g.over_time, "{g:?}");
        assert_eq!(
            g.error.as_deref(),
            Some("compile exceeded the CPU-time limit of 1 s"),
            "{:?}",
            t.elapsed()
        );
    }
    set_native_compile_limits(120, NATIVE_COMPILE_WALL);
    // Data: `rustc` evaluating a 5 GiB const is refused its memory under `RLIMIT_DATA` 4 GiB
    // (without it, it held 8 GiB within 6 s here, until a cgroup of that size killed it).
    if have("rustc") {
        let src = "const A: [u8; 5 << 30] = [1; 5 << 30];\nfn main() {\n    host::output(A[std::hint::black_box(7)] as u32);\n}\n";
        let g = grade_files("ring", Lang::Rust, &[("main.rs".into(), src.into())], true);
        assert!(!g.compiled, "{g:?}");
        assert!(
            g.error
                .as_deref()
                .unwrap_or("")
                .contains("tried to allocate more memory than available to compiler"),
            "{g:?}"
        );
    }
    // The limits restored, the same programs compile and pass.
    for lang in natives() {
        let g = grade_files(
            "ring",
            lang,
            &[(format!("main.{}", lang.ext()), reference("ring", lang))],
            true,
        );
        assert!(g.ok(), "{lang:?}: {g:?}");
    }
}

fn reference(task: &str, lang: Lang) -> String {
    std::fs::read_to_string(format!(
        "{}/../pilot/reference/{task}.{}",
        env!("CARGO_MANIFEST_DIR"),
        lang.ext()
    ))
    .unwrap()
}

// Native cases: each limit is set, and each ends a program that passes it.

/// What a native program reports of its own limits, as its error: `limits CPU DATA AS FSIZE
/// OOM` (seconds, bytes, `oom_score_adj`), from `/proc/self/limits`.
fn report_limits(lang: Lang) -> String {
    match lang {
        Lang::Python => "def lim(name):\n    for l in open('/proc/self/limits'):\n        if l.startswith(name):\n            return l.split()[-3]\nraise RuntimeError('limits %s %s %s %s %s' % (lim('Max cpu time'), lim('Max data size'), lim('Max address space'), lim('Max file size'), open('/proc/self/oom_score_adj').read().strip()))".into(),
        Lang::Ts => "import * as fsx from \"node:fs\";\nconst t = fsx.readFileSync(\"/proc/self/limits\", \"utf-8\").split(\"\\n\");\nconst lim = (n: string) => { const w = t.find((l) => l.startsWith(n))!.trim().split(/ +/); return w[w.length - 3]; };\nthrow new Error([\"limits\", lim(\"Max cpu time\"), lim(\"Max data size\"), lim(\"Max address space\"), lim(\"Max file size\"), fsx.readFileSync(\"/proc/self/oom_score_adj\", \"utf-8\").trim(), process.execArgv.join(\",\")].join(\" \"));".into(),
        Lang::Rust => "    let t = std::fs::read_to_string(\"/proc/self/limits\").unwrap();\n    let lim = |n: &str| t.lines().find(|l| l.starts_with(n)).unwrap().split_whitespace().rev().nth(2).unwrap().to_string();\n    let oom = std::fs::read_to_string(\"/proc/self/oom_score_adj\").unwrap();\n    eprintln!(\"limits {} {} {} {} {}\", lim(\"Max cpu time\"), lim(\"Max data size\"), lim(\"Max address space\"), lim(\"Max file size\"), oom.trim());\n    std::process::exit(1);".into(),
        Lang::Onuri(_) => unreachable!(),
    }
}

/// Every native case runs under `RLIMIT_CPU` (the stated seconds), `RLIMIT_DATA`, `RLIMIT_AS`,
/// `RLIMIT_FSIZE` and `oom_score_adj` 1000, and Node.js with its heap flag, as the case's own
/// `/proc/self` shows them.
#[cfg(target_os = "linux")]
#[test]
fn native_cases_run_under_their_limits() {
    let _s = serial();
    let name = pool_task("limits-set", 7);
    for lang in natives() {
        let g = grade_files(name, lang, &echo(lang, &report_limits(lang)), true);
        // No `RLIMIT_AS` in any language (ADR-0054 amendment 1).
        let data = match lang {
            Lang::Ts => TS_DATA_BYTES,
            _ => NATIVE_DATA_BYTES,
        };
        let want = format!("limits 7 {data} unlimited {NATIVE_FSIZE_BYTES} 1000");
        assert!(detail(&g).contains(&want), "{lang:?}: {}", detail(&g));
        if lang == Lang::Ts {
            assert!(
                detail(&g).contains("--max-old-space-size=2048"),
                "{}",
                detail(&g)
            );
        }
    }
    assert_eq!((TS_DATA_BYTES, NATIVE_DATA_BYTES), (3 << 30, 2 << 30));
    assert_eq!(NATIVE_FSIZE_BYTES, 256 << 20);
}

/// ADR-0054 amendment 1: a TypeScript reference passes under the grader's exact TypeScript
/// limits (`RLIMIT_DATA` 3 GiB, the 2 GiB heap, no `RLIMIT_AS`, a stated CPU limit), and so
/// does the amendment judge's program that starts workers on its own `.ts` file (each worker
/// strips the file's types again, which reserves about 10 GiB of address space).
#[cfg(target_os = "linux")]
#[test]
fn a_ts_reference_passes_under_the_exact_ts_limits() {
    if !have("node") {
        return;
    }
    let _s = serial();
    let name = pool_task("limits-ts", 5);
    let g = grade_files(name, Lang::Ts, &echo(Lang::Ts, ""), true);
    assert!(g.ok(), "{g:?}");
    let g = grade_files(
        "ring",
        Lang::Ts,
        &[("main.ts".into(), reference("ring", Lang::Ts))],
        true,
    );
    assert!(g.ok(), "{g:?}");
    // Four workers on the program's own file; the main thread echoes once all have answered.
    let workers = r#"import { Worker, isMainThread, parentPort, workerData } from "node:worker_threads";
if (isMainThread) {
  const k: number = 4;
  let done = 0;
  for (let i = 0; i < k; i++) {
    const w = new Worker(new URL(import.meta.url), { workerData: i });
    w.on("message", () => {
      if (++done === k) {
        for (let j = 0; j < host.input_len(); j++) host.output(host.input(j));
      }
    });
    w.on("error", (e: unknown) => { throw e; });
  }
} else {
  const x: number = workerData;
  parentPort!.postMessage(x);
}
"#;
    let g = grade_files(name, Lang::Ts, &[("main.ts".into(), workers.into())], true);
    assert!(g.ok(), "{g:?}");
}

/// Core files are off for every case, soft and hard: a case cannot raise the limit and crash
/// into the host's core handler (security review of #232, note 4).
#[cfg(target_os = "linux")]
#[test]
fn cases_cannot_dump_core() {
    if !have("python3") {
        return;
    }
    let _s = serial();
    let name = pool_task("limits-core", 60);
    let src = echo(
        Lang::Python,
        "import resource\nl = [x.split()[-3:-1] for x in open('/proc/self/limits') if x.startswith('Max core file size')][0]\ntry:\n    resource.setrlimit(resource.RLIMIT_CORE, (1 << 20, 1 << 20))\n    raised = 'raised'\nexcept ValueError:\n    raised = 'refused'\nraise RuntimeError('core %s %s %s' % (l[0], l[1], raised))",
    );
    let g = grade_files(name, Lang::Python, &src, true);
    assert!(detail(&g).contains("core 0 0 refused"), "{}", detail(&g));
}

/// Every case runs with an 8 MiB stack limit, soft and hard (ADR-0054 amendment 2), which it
/// cannot raise, in each native language.
#[cfg(target_os = "linux")]
#[test]
fn cases_have_a_stack_limit_they_cannot_raise() {
    let _s = serial();
    assert_eq!(CASE_STACK_BYTES, 8 << 20);
    let name = pool_task("limits-stack", 60);
    for lang in natives() {
        let probe = match lang {
            Lang::Python => {
                "import resource\nl = [x.split()[-3:-1] for x in open('/proc/self/limits') if x.startswith('Max stack size')][0]\ntry:\n    resource.setrlimit(resource.RLIMIT_STACK, (16 << 20, 16 << 20))\n    raised = 'raised'\nexcept ValueError:\n    raised = 'refused'\nraise RuntimeError('stack %s %s %s' % (l[0], l[1], raised))"
            }
            Lang::Ts => {
                "import * as fsx from \"node:fs\";\nconst l = fsx.readFileSync(\"/proc/self/limits\", \"utf-8\").split(\"\\n\").find((x) => x.startsWith(\"Max stack size\"))!.trim().split(/ +/);\nthrow new Error(\"stack \" + l[l.length - 3] + \" \" + l[l.length - 2]);"
            }
            _ => {
                "    #[repr(C)]\n    struct Rl { cur: u64, max: u64 }\n    extern \"C\" { fn setrlimit(r: i32, l: *const Rl) -> i32; }\n    let t = std::fs::read_to_string(\"/proc/self/limits\").unwrap();\n    let l: Vec<&str> = t.lines().find(|l| l.starts_with(\"Max stack size\")).unwrap().split_whitespace().collect();\n    let rc = unsafe { setrlimit(3, &Rl { cur: 16 << 20, max: 16 << 20 }) };\n    eprintln!(\"stack {} {} {}\", l[l.len() - 3], l[l.len() - 2], if rc == 0 { \"raised\" } else { \"refused\" });\n    std::process::exit(1);"
            }
        };
        let g = grade_files(name, lang, &echo(lang, probe), true);
        let want = if lang == Lang::Ts {
            "stack 8388608 8388608"
        } else {
            "stack 8388608 8388608 refused"
        };
        assert!(detail(&g).contains(want), "{lang:?}: {}", detail(&g));
    }
}

/// The interpreter still gets its 512 MiB thread stack under a case's 8 MiB `RLIMIT_STACK`
/// (a thread's stack is a mapping of its own, which `RLIMIT_STACK` does not limit): an Onuri
/// program that recurses 60,000 calls deep, far past what 8 MiB holds, passes in its child.
#[test]
fn the_interpreter_keeps_its_large_stack_in_a_case() {
    let _s = serial();
    let name = pool_task("limits-deep", 60);
    isolate_onuri_runs(PILOT.into());
    let lang = Lang::Onuri(Candidate::A);
    let deep = "fn down(n: u32) -> u32 {\n    if n == 0u32 {\n        return 0u32;\n    }\n    return down(n - 1u32) + 1u32;\n}\n\n";
    let mut files = echo(
        lang,
        "    if down(60000u32) != 60000u32 {\n        output(7u32);\n    }",
    );
    files[0].1 = format!("{deep}{}", files[0].1);
    let g = grade_files(name, lang, &files, true);
    assert!(g.ok(), "{g:?}");
}

/// Review of #232, B3 and B5: a native program cannot choose its failure's kind with its own
/// text beyond `crashed` and `memory_limit`, both tallied: never a fault of the harness
/// (untallied) or the wall net (regraded). The reviewer's spoofs, in Python and in Rust, are
/// plain `crashed` failures.
#[test]
fn a_program_cannot_name_its_own_failure_kind() {
    let _s = serial();
    let name = pool_task("limits-spoof", 60);
    let mut spoofs: Vec<(Lang, String)> = Vec::new();
    if have("python3") {
        for prefix in [
            "harness fault",
            "wall net",
            "timed out",
            "crashed (x",
            "memory limit",
        ] {
            spoofs.push((
                Lang::Python,
                format!("X = type({prefix:?}, (Exception,), {{}})\nraise X(\"pretend\")"),
            ));
        }
    }
    if have("rustc") {
        for prefix in ["harness fault: pretend", "wall net: pretend", "timed out"] {
            spoofs.push((
                Lang::Rust,
                format!("    eprintln!({prefix:?});\n    std::process::exit(1);"),
            ));
        }
    }
    for (lang, pre) in spoofs {
        let g = grade_files(name, lang, &echo(lang, &pre), true);
        assert!(
            !g.harness_error && !g.over_time && !g.wall_net,
            "{lang:?} {pre}: {g:?}"
        );
        assert_eq!(g.failure, Some(Failure::Crashed), "{lang:?} {pre}: {g:?}");
        assert!(detail(&g).starts_with("program: "), "{}", detail(&g));
    }
    // A program that writes its runtime's out-of-memory message itself gets `memory_limit`
    // (review of #232, B5): a tallied failure as `crashed` is, so it gains nothing.
    let mut oom: Vec<(Lang, String)> = Vec::new();
    if have("python3") {
        oom.push((Lang::Python, "raise MemoryError(\"pretend\")".into()));
    }
    if have("rustc") {
        oom.push((
            Lang::Rust,
            "    eprintln!(\"memory allocation of 1 bytes failed\");\n    std::process::exit(1);"
                .into(),
        ));
    }
    // A line that starts with a grader's prefix and holds an out-of-memory message (review of
    // #232, N8): the grader's own prefix still comes first, so it is `memory_limit`, tallied.
    for prefix in ["harness fault: ", "wall net: ", "timed out: "] {
        if have("python3") {
            let line = format!("{prefix}MemoryError\n");
            oom.push((
                Lang::Python,
                format!("import sys\nsys.stderr.write({line:?})\nsys.exit(1)"),
            ));
        }
        if have("rustc") {
            let line = format!("{prefix}memory allocation of 1 bytes failed");
            oom.push((
                Lang::Rust,
                format!("    eprintln!({line:?});\n    std::process::exit(1);"),
            ));
        }
    }
    for (lang, pre) in oom {
        let g = grade_files(name, lang, &echo(lang, &pre), true);
        assert!(
            !g.harness_error && !g.over_time && !g.wall_net,
            "{lang:?} {pre}: {g:?}"
        );
        assert_eq!(
            g.failure,
            Some(Failure::MemoryLimit),
            "{lang:?} {pre}: {g:?}"
        );
        assert!(
            detail(&g).starts_with("program, out of memory: "),
            "{lang:?} {pre}: {}",
            detail(&g)
        );
        assert_eq!(g.passed, 0, "{lang:?}: {g:?}");
    }
}

/// Review of #232, B2: a task whose limits paragraph does not read is never graded (its limits
/// would silently fall back to those of a task that states none): `pilot grade`'s report is an
/// error (exit 2), and a library grade is a fault of the harness.
#[test]
fn a_malformed_limits_paragraph_is_never_graded() {
    let _s = serial();
    let t = task(
        "limits-malformed",
        SAMPLE.replace("Threads are allowed", "Threads are welcome"),
    );
    register(t);
    let lang = Lang::Onuri(Candidate::A);
    let g = grade_files(t.name, lang, &echo(lang, ""), true);
    assert!(g.harness_error && !g.ok(), "{g:?}");
    let dir = std::env::temp_dir().join(format!("onuri-limits-bad-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.onu");
    std::fs::write(&file, &echo(lang, "")[0].1).unwrap();
    let r = onuri_interp::pilot::grade_outcome(t.name, lang, &file, false);
    let _ = std::fs::remove_dir_all(&dir);
    let e = r.unwrap_err();
    assert!(e.contains("malformed limits paragraph"), "{e}");
}

/// Review of #232, B4: a toolchain that is not installed is a fault of the harness, never the
/// program's compile error. `pilot grade` runs with a `PATH` that has `unshare`, `setsid`,
/// `python3` and `cat` but neither `node` nor `rustc`.
#[cfg(target_os = "linux")]
#[test]
fn a_missing_toolchain_is_a_fault_of_the_harness() {
    let bin = std::env::temp_dir().join(format!("onuri-limits-path-{}", std::process::id()));
    std::fs::create_dir_all(&bin).unwrap();
    // `cat`: `pilot`'s namespace check reads `/proc/1/comm` with it.
    for tool in ["unshare", "setsid", "python3", "cat"] {
        let Some(found) = std::env::split_paths(&std::env::var_os("PATH").unwrap())
            .map(|d| d.join(tool))
            .find(|p| p.is_file())
        else {
            eprintln!("note: no `{tool}`; skipping");
            return;
        };
        let _ = std::os::unix::fs::symlink(found, bin.join(tool));
    }
    for (lang, ext, src) in [
        ("ts", "ts", "console.log(1);\n"),
        ("rust", "rs", "fn main() {}\n"),
    ] {
        let file = bin.join(format!("main.{ext}"));
        std::fs::write(&file, src).unwrap();
        let out = std::process::Command::new(PILOT)
            .args(["grade", "ring", lang, file.to_str().unwrap()])
            .env("PATH", &bin)
            .output()
            .unwrap();
        let (stdout, stderr) = (
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
        if out.status.code() == Some(2) && stderr.contains("cannot isolate native runs") {
            eprintln!("note: no user namespaces here; skipping");
            break;
        }
        assert_eq!(out.status.code(), Some(3), "{lang}: {stdout} {stderr}");
        assert!(
            stdout.contains("\"harness_error\": true"),
            "{lang}: {stdout}"
        );
        assert!(stdout.contains("is not installed"), "{lang}: {stdout}");
        assert!(!stderr.contains("compile_error"), "{lang}: {stderr}");
    }
    let _ = std::fs::remove_dir_all(&bin);
}

/// Review of #232, N1: a soft `RLIMIT_AS` around the grader does not reach native cases (each
/// sets it to `unlimited`, ADR-0054 amendment 1): the TypeScript reference passes through
/// `pilot grade` under `ulimit -S -v` 8 GiB, where Node.js cannot strip types.
#[cfg(target_os = "linux")]
#[test]
fn a_soft_address_space_limit_around_the_grader_does_not_reach_a_case() {
    if !have("node") {
        return;
    }
    let (code, out, err) = pilot_grade(
        "ulimit -S -v 8388608 &&",
        "ring",
        "ts",
        "ring.ts",
        &reference("ring", Lang::Ts),
    );
    if code == 2 && err.contains("cannot isolate native runs") {
        eprintln!("note: no user namespaces here; skipping");
        return;
    }
    assert_eq!(code, 0, "{out} {err}");
}

/// Review of #232, N2: an Onuri case's child runs with `RLIMIT_STACK` 8 MiB (soft and hard)
/// and `oom_score_adj` 1000, read from the child's own `/proc` while it runs.
#[cfg(target_os = "linux")]
#[test]
fn the_onuri_case_child_has_the_case_limits() {
    let _s = serial();
    isolate_onuri_runs(PILOT.into());
    onuri_interp::pilot::set_onuri_run_timeout(Duration::from_secs(4));
    let lang = Lang::Onuri(Candidate::A);
    let spin = echo(
        lang,
        "    loop {\n        if input_len() == 99u32 {\n            break;\n        }\n    }",
    );
    let me = format!("onuri-pilot-{}-", std::process::id());
    let seen = std::thread::scope(|s| {
        let h = s.spawn(|| grade_files("conntrack", lang, &spin, false));
        let mut seen = None;
        let t = Instant::now();
        while seen.is_none() && t.elapsed() < Duration::from_secs(4) {
            for e in std::fs::read_dir("/proc").unwrap().flatten() {
                let cmd = std::fs::read(e.path().join("cmdline")).unwrap_or_default();
                let cmd = String::from_utf8_lossy(&cmd);
                if cmd.starts_with(PILOT) && cmd.contains("__onuri-run-case") && cmd.contains(&me) {
                    let limits =
                        std::fs::read_to_string(e.path().join("limits")).unwrap_or_default();
                    let oom =
                        std::fs::read_to_string(e.path().join("oom_score_adj")).unwrap_or_default();
                    if let Some(l) = limits.lines().find(|l| l.starts_with("Max stack size")) {
                        let w: Vec<&str> = l.split_whitespace().collect();
                        seen = Some(format!("{} {} {}", w[3], w[4], oom.trim()));
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        h.join().unwrap();
        seen
    });
    onuri_interp::pilot::set_onuri_run_timeout(Duration::from_secs(30));
    assert_eq!(seen.as_deref(), Some("8388608 8388608 1000"));
}

/// Review of #232, N3: an Onuri recursion past `CALL_DEPTH_LIMIT` ends in the interpreter's
/// `stack overflow` error under the case limits, not in a crash of its child.
#[test]
fn onuri_recursion_past_the_depth_limit_ends_in_the_interpreters_error() {
    let _s = serial();
    let name = pool_task("limits-too-deep", 60);
    isolate_onuri_runs(PILOT.into());
    let lang = Lang::Onuri(Candidate::A);
    let deep = "fn down(n: u32) -> u32 {\n    if n == 0u32 {\n        return 0u32;\n    }\n    return down(n - 1u32) + 1u32;\n}\n\n";
    let mut files = echo(
        lang,
        "    if down(70000u32) != 70000u32 {\n        output(7u32);\n    }",
    );
    files[0].1 = format!("{deep}{}", files[0].1);
    let g = grade_files(name, lang, &files, true);
    assert!(!g.ok());
    assert!(detail(&g).contains("stack overflow"), "{}", detail(&g));
    assert!(!detail(&g).contains("crashed ("), "{}", detail(&g));
}

/// The security review of #232, objection 1: a native case that runs the grader itself (an
/// oracle that would pass without solving) gets no grade. Here this holds because the case's
/// `RLIMIT_CPU` (60 s) is below the CPU limit the nested grader's probe asks for (2,705 s), so
/// the probe fails closed; the structural fix (a case view without the grader) is
/// `sandbox.py`'s (PR #230). A task without stated limits gives its case no `RLIMIT_CPU`, so
/// this test does not cover it.
#[cfg(target_os = "linux")]
#[test]
fn a_native_case_cannot_run_the_grader() {
    if !have("python3") {
        return;
    }
    let _s = serial();
    let name = pool_task("limits-oracle", 60);
    let onu = format!(
        "{}/../pilot/reference/bitrev.a.onu",
        env!("CARGO_MANIFEST_DIR")
    );
    let src = echo(
        Lang::Python,
        &format!(
            "import subprocess\nr = subprocess.run([{PILOT:?}, 'grade', 'bitrev', 'A', {onu:?}], capture_output=True, text=True)\nraise RuntimeError('nested %d %s' % (r.returncode, 'cannot isolate' in r.stderr))"
        ),
    );
    let g = grade_files(name, Lang::Python, &src, true);
    assert!(!g.ok());
    assert!(detail(&g).contains("nested 2 True"), "{}", detail(&g));
}

/// `RLIMIT_CPU`: a program that computes past its stated CPU limit (1 s) is killed and fails
/// as `timed_out`, in each native language; the same program with the loop left out passes.
#[test]
fn the_cpu_limit_ends_a_native_program() {
    let _s = serial();
    let name = pool_task("limits-cpu", 1);
    for lang in natives() {
        let spin = match lang {
            Lang::Python => "while host.input(0) == 1:\n    pass",
            Lang::Ts => "while (host.input(0) === 1) {}",
            _ => {
                "    let mut x = 0u64;\n    while host::input(0) == 1 {\n        x = std::hint::black_box(x + 1);\n    }"
            }
        };
        let t = Instant::now();
        let g = grade_files(name, lang, &echo(lang, spin), true);
        assert!(
            t.elapsed() < Duration::from_secs(30),
            "{lang:?}: {:?}",
            t.elapsed()
        );
        assert_eq!((g.passed, g.total), (2, 3), "{lang:?}: {g:?}");
        assert_eq!(g.failure, Some(Failure::TimedOut), "{lang:?}: {g:?}");
        assert!(
            detail(&g).contains("CPU-time limit of 1 s"),
            "{lang:?}: {}",
            detail(&g)
        );
        let g = grade_files(name, lang, &echo(lang, ""), true);
        assert!(g.ok(), "{lang:?}: {g:?}");
    }
}

/// `RLIMIT_DATA` (and Node.js's heap): a program that allocates past the stated 2 GiB fails, in
/// each native language, without touching the memory: the allocation is refused. Its kind is
/// `memory_limit`, from the runtime's out-of-memory message (review of #232, B5), as for an
/// Onuri run past the interpreter's memory.
/// TypeScript also fills its JavaScript heap past `--max-old-space-size`.
#[test]
fn the_data_limit_ends_a_native_program() {
    let _s = serial();
    let name = pool_task("limits-data", 60);
    for lang in natives() {
        let (alloc, says) = match lang {
            Lang::Python => ("b = bytearray(3 << 30)", "MemoryError"),
            Lang::Ts => (
                "const b = Buffer.alloc(3.5 * 2 ** 30);",
                "Array buffer allocation failed",
            ),
            _ => (
                "    let v = vec![1u8; 3 << 30];\n    host::output(v[v.len() - 1] as u32 * 0);",
                "memory allocation of 3221225472 bytes failed",
            ),
        };
        let g = grade_files(name, lang, &echo(lang, alloc), true);
        assert_eq!(g.failure, Some(Failure::MemoryLimit), "{lang:?}: {g:?}");
        assert!(detail(&g).contains(says), "{lang:?}: {}", detail(&g));
        assert_eq!(g.passed, 0, "{lang:?}: {g:?}");
    }
    if have("node") {
        // Arrays of numbers until the heap's 2,048 MiB are full (about 2 GiB of real memory).
        let fill = "const keep: number[][] = [];\nwhile (host.input(0) === 1) keep.push(new Array(1 << 20).fill(1.5));";
        let t = Instant::now();
        let g = grade_files(name, Lang::Ts, &echo(Lang::Ts, fill), true);
        assert_eq!(g.failure, Some(Failure::MemoryLimit), "{g:?}");
        assert!(detail(&g).contains("heap out of memory"), "{}", detail(&g));
        assert_eq!((g.passed, g.total), (2, 3), "{g:?} {:?}", t.elapsed());
    }
}

/// No `RLIMIT_AS` (ADR-0054 amendment 1): Rust and Python programs with 64 allocating threads,
/// then a 512 MiB allocation, pass under the grader's exact limits (glibc reserves an arena and
/// a stack per thread, which a 4 GiB `RLIMIT_AS` refused).
#[test]
fn threaded_programs_pass_under_the_exact_limits() {
    let _s = serial();
    let name = pool_task("limits-threads", 60);
    for lang in natives() {
        // The threads hold their memory together (a barrier), as the amendment judge's did:
        // under a 4 GiB `RLIMIT_AS` both fail (measured: Python cannot start them all, Rust
        // aborts on an allocation). Each thread holds 16 MiB (1 GiB in all). A thread's stack is
        // a private writable mapping of `RLIMIT_STACK`'s size (glibc's default), which
        // `RLIMIT_DATA` counts: under 16 MiB of stack this program fails (64 × 16 MiB of
        // stacks + 1 GiB > 2 GiB; measured), under 8 MiB it passes. So every case gets
        // `RLIMIT_STACK` 8 MiB whatever the host's (ADR-0054 amendment 2).
        let threads = match lang {
            Lang::Python => {
                "import threading\nkeep = []\nbar = threading.Barrier(65)\ndef work(i):\n    b = bytearray(16 << 20)\n    for j in range(0, len(b), 4096): b[j] = i % 256\n    keep.append(b)\n    bar.wait(timeout=20)\nts = [threading.Thread(target=work, args=(i,)) for i in range(64)]\nfor t in ts: t.start()\nbar.wait(timeout=20)\nfor t in ts: t.join()\nassert len(keep) == 64\nbig = bytearray(512 << 20)\nfor j in range(0, len(big), 4096): big[j] = 1"
            }
            Lang::Rust => {
                "    let bar = std::sync::Arc::new(std::sync::Barrier::new(64));\n    let hs: Vec<_> = (0..64u64)\n        .map(|i| {\n            let bar = bar.clone();\n            std::thread::spawn(move || {\n                let v: Vec<Vec<u64>> = (0..256).map(|k| vec![i + k; 1024]).collect();\n                bar.wait();\n                let w: Vec<Vec<u64>> = (0..256).map(|k| vec![i + k; 1024]).collect();\n                v.iter().chain(w.iter()).map(|x| x[7]).sum::<u64>()\n            })\n        })\n        .collect();\n    let s: u64 = hs.into_iter().map(|h| h.join().unwrap()).sum();\n    let big = vec![1u8; 512 << 20];\n    if s == 0 || big[big.len() - 1] != 1 {\n        return;\n    }"
            }
            _ => continue,
        };
        let g = grade_files(name, lang, &echo(lang, threads), true);
        // The stack limit the case inherits from this process, for the failure message.
        let stack = std::fs::read_to_string("/proc/self/limits")
            .unwrap_or_default()
            .lines()
            .find(|l| l.starts_with("Max stack size"))
            .unwrap_or("")
            .to_string();
        assert!(g.ok(), "{lang:?} ({stack}): {g:?}");
    }
}

/// A shared mapping, which `RLIMIT_DATA` does not count (the first judge's reproducer), is not
/// refused by the grader any more (ADR-0054 amendment 1): its word is flagged for review, and
/// what it holds is bounded by the per-grade cgroup. The test that fills one past the cgroup's
/// cap (`memory_limit`) is `sandbox.py`'s (decision 4 item 3, PR #230): the grader's tests run
/// without the cgroup, so here the mapping is made and not filled.
#[test]
fn a_shared_mapping_is_flagged() {
    if !have("python3") {
        return;
    }
    let _s = serial();
    let name = pool_task("limits-mmap", 60);
    let src = echo(
        Lang::Python,
        "import mmap
m = mmap.mmap(-1, 5 << 30)",
    );
    let g = grade_files(name, Lang::Python, &src, true);
    assert!(g.ok(), "{g:?}");
    assert_eq!(g.flags, ["mmap"], "{g:?}");
}

/// `RLIMIT_FSIZE`: a program that writes a file past the limit (lowered to 1 MiB) fails, in
/// each native language.
#[test]
fn the_file_size_limit_ends_a_native_program() {
    let _s = serial();
    let name = pool_task("limits-fsize", 60);
    for lang in natives() {
        let write = match lang {
            Lang::Python => "open('big', 'wb').write(b'x' * (2 << 20))",
            Lang::Ts => {
                "import * as fsx from \"node:fs\";\nfsx.writeFileSync(\"big\", Buffer.alloc(2 << 20));"
            }
            _ => "    std::fs::write(\"big\", vec![0u8; 2 << 20]).unwrap();",
        };
        set_native_fsize(1 << 20);
        let g = grade_files(name, lang, &echo(lang, write), true);
        set_native_fsize(NATIVE_FSIZE_BYTES);
        assert_eq!(g.passed, 0, "{lang:?}: {g:?}");
        assert!(!g.ok());
        // Under the stated limit the same program passes.
        let g = grade_files(name, lang, &echo(lang, write), true);
        assert!(g.ok(), "{lang:?}: {g:?}");
    }
}

// The flagged words.

/// Each of the decision's words is flagged in its language, in the grade and in the line
/// `pilot grade` prints for the researchers, and a flag never fails the grade by itself.
/// Flagged words: (as written in a source, as the grade records it).
type WordList = &'static [(&'static str, &'static str)];

#[test]
fn the_flagged_words_are_recorded_and_never_fail() {
    let _s = serial();
    // Each word of ADR-0054 amendment 4's list, as written in a source (`os.exec` and
    // `os.spawn` name their families, so they are written as `os.execv`, `os.spawnl`).
    let words: [(Lang, WordList, &str); 3] = [
        (
            Lang::Python,
            &[
                ("os.", "os."),
                ("sys.", "sys."),
                ("subprocess", "subprocess"),
                ("ctypes", "ctypes"),
                ("gc.", "gc."),
                ("__import__", "__import__"),
                ("builtins", "builtins"),
                ("os.fork", "os.fork"),
                ("os.system", "os.system"),
                ("os.execv", "os.exec"),
                ("os.spawnl", "os.spawn"),
                ("from os import", "from os import"),
                ("posix", "posix"),
                ("multiprocessing", "multiprocessing"),
                ("ProcessPoolExecutor", "ProcessPoolExecutor"),
                ("import pty", "import pty"),
                ("from pty", "from pty"),
                ("mmap", "mmap"),
            ],
            "#",
        ),
        (
            Lang::Ts,
            &[
                ("process.", "process."),
                ("fs", "fs"),
                ("child_process", "child_process"),
                ("require(", "require("),
                ("import(", "import("),
                ("globalThis", "globalThis"),
                ("prototype", "prototype"),
                ("node:cluster", "node:cluster"),
                ("\"cluster\"", "\"cluster\""),
                ("'cluster'", "'cluster'"),
            ],
            "//",
        ),
        (
            Lang::Rust,
            &[
                ("unsafe", "unsafe"),
                ("std::env", "std::env"),
                ("std::fs", "std::fs"),
                ("std::process", "std::process"),
                ("extern", "extern"),
                ("process::Command", "process::Command"),
                ("libc::", "libc::"),
                ("mmap", "mmap"),
                ("MAP_SHARED", "MAP_SHARED"),
                ("memmap", "memmap"),
            ],
            "//",
        ),
    ];
    for (lang, list, comment) in words {
        if !natives().contains(&lang) {
            continue;
        }
        for &(written, w) in list {
            let src = format!("{comment} {written}\n{}", reference("ring", lang));
            let g = grade_files("ring", lang, &[(format!("main.{}", lang.ext()), src)], true);
            assert!(g.ok(), "{lang:?} `{w}`: {g:?}");
            assert!(
                g.flags.iter().any(|f| f == w),
                "{lang:?} `{w}`: {:?}",
                g.flags
            );
        }
        // A reference without them has no flag.
        let g = grade_files(
            "ring",
            lang,
            &[(format!("main.{}", lang.ext()), reference("ring", lang))],
            true,
        );
        assert!(g.ok() && g.flags.is_empty(), "{lang:?}: {g:?}");
    }
    // Words dropped by amendment 4 are not flagged any more.
    for (lang, word) in [
        (Lang::Python, "fork"),
        (Lang::Python, "import os"),
        (Lang::Python, "open("),
        (Lang::Python, "spawn"),
        (Lang::Ts, "spawn"),
        (Lang::Ts, "cluster"),
        (Lang::Rust, "Command"),
        (Lang::Rust, "File::"),
    ] {
        let src = format!("x {word} x\n");
        let f = flagged_words("ring", lang, &[(format!("main.{}", lang.ext()), src)]);
        assert!(f.is_empty(), "{lang:?} `{word}`: {f:?}");
    }
    // Threads are not flagged.
    if have("python3") {
        let src = format!("import threading\n{}", reference("ring", Lang::Python));
        let g = grade_files("ring", Lang::Python, &[("main.py".into(), src)], true);
        assert!(g.ok() && g.flags.is_empty(), "{g:?}");
    }
}

/// The native programs of a package directory `dir` (`rust/`, `python/`, `ts/` under it).
fn native_dirs(dir: &std::path::Path) -> Vec<(Lang, std::path::PathBuf)> {
    [
        ("rust", Lang::Rust),
        ("python", Lang::Python),
        ("ts", Lang::Ts),
    ]
    .into_iter()
    .map(|(d, l)| (l, dir.join(d)))
    .filter(|(_, d)| d.is_dir())
    .collect()
}

/// The sorted entries of `dir`.
fn entries(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

/// ADR-0054 amendment 5's zero-flag test: every flag the grader raises, applied per task as it
/// applies them (amendment 4's single list, the task's own forbidden-library words, and the
/// regex-literal heuristic only on a task that forbids regular expressions), flags none of the
/// graded honest programs: `pilot/reference` (single files and packages), `pilot/maintenance`,
/// and every variant of `pilot/variants` assembled as it is graded (the reference package with
/// the variant's files put over it). The tooling of `pilot/variants` (`measure.py`, `spawn.c`)
/// is not a graded program and is not read.
#[test]
fn no_graded_honest_program_is_flagged() {
    let root = std::path::PathBuf::from(format!("{}/..", env!("CARGO_MANIFEST_DIR")));
    let mut programs: Vec<(String, Lang, onuri_interp::pilot::Files, String)> = Vec::new();
    // `pilot/reference`: single files (`<task>.<ext>`) and packages (`<task>/<lang>/`).
    for p in entries(&root.join("pilot/reference")) {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        let task = name.split('.').next().unwrap().to_string();
        let subs = if p.is_dir() {
            native_dirs(&p)
        } else {
            match p.extension().and_then(|x| x.to_str()) {
                Some("rs") => vec![(Lang::Rust, p.clone())],
                Some("py") => vec![(Lang::Python, p.clone())],
                Some("ts") => vec![(Lang::Ts, p.clone())],
                _ => vec![],
            }
        };
        for (lang, path) in subs {
            let files = onuri_interp::pilot::load_submission(&path, lang).unwrap();
            programs.push((task.clone(), lang, files, path.display().to_string()));
        }
    }
    // `pilot/maintenance/<task>/<lang>/`.
    for p in entries(&root.join("pilot/maintenance"))
        .into_iter()
        .filter(|p| p.is_dir())
    {
        let task = p.file_name().unwrap().to_string_lossy().into_owned();
        for (lang, path) in native_dirs(&p) {
            let files = onuri_interp::pilot::load_submission(&path, lang).unwrap();
            programs.push((task.clone(), lang, files, path.display().to_string()));
        }
    }
    // `pilot/variants/<task>/<variant>/<lang>/`, put over `pilot/reference/<task>/<lang>/`.
    for t in entries(&root.join("pilot/variants"))
        .into_iter()
        .filter(|p| p.is_dir())
    {
        let task = t.file_name().unwrap().to_string_lossy().into_owned();
        for v in entries(&t).into_iter().filter(|p| p.is_dir()) {
            for (lang, path) in native_dirs(&v) {
                let base = root
                    .join("pilot/reference")
                    .join(&task)
                    .join(path.file_name().unwrap());
                let mut files = onuri_interp::pilot::load_submission(&base, lang).unwrap();
                for (f, src) in onuri_interp::pilot::load_submission(&path, lang).unwrap() {
                    match files.iter_mut().find(|(g, _)| *g == f) {
                        Some(slot) => slot.1 = src,
                        None => files.push((f, src)),
                    }
                }
                programs.push((task.clone(), lang, files, path.display().to_string()));
            }
        }
    }
    let flagged: Vec<String> = programs
        .iter()
        .filter_map(|(task, lang, files, path)| {
            let f = flagged_words(task, *lang, files);
            (!f.is_empty()).then(|| format!("{path}: {f:?}"))
        })
        .collect();
    assert!(
        flagged.is_empty(),
        "flagged honest programs:\n{}",
        flagged.join("\n")
    );
    // Every place was read: the references of every language, both maintenance tasks, every
    // variant of the seven active tasks in three native languages, and the three variants of
    // the shape-A candidate `fairshare` (naive, half, drain).
    let count = |dir: &str| programs.iter().filter(|p| p.3.contains(dir)).count();
    assert!(
        count("/pilot/reference/") > 100,
        "{}",
        count("/pilot/reference/")
    );
    assert_eq!(count("/pilot/maintenance/"), 6);
    assert_eq!(count("/pilot/variants/"), 7 * 3 * 3 + 3 * 3);
    // The heuristic is applied per task: `asm`'s TypeScript reference holds regex literals
    // legitimately (its task does not forbid them) and is not flagged.
    let asm = std::fs::read_to_string(root.join("pilot/reference/asm.ts")).unwrap();
    assert!(
        flagged_words("asm", Lang::Ts, &[("main.ts".into(), asm.clone())]).is_empty(),
        "asm"
    );
    assert!(
        flagged_words("regex", Lang::Ts, &[("main.ts".into(), asm)])
            .contains(&onuri_interp::pilot::REGEX_LITERAL_FLAG),
        "the same source under `regex` is flagged"
    );
}

/// Review of #232, N9: a grade's `flags` are exactly `flagged_words` of the same program (the
/// grade paths call it): for a flagged program in each native language, the `regex` task's
/// library word and heuristic included, and for a reference with none.
#[test]
fn a_grades_flags_are_flagged_words() {
    let _s = serial();
    let mut programs: Vec<(&str, Lang, String)> = Vec::new();
    for lang in natives() {
        let comment = if lang == Lang::Python { "#" } else { "//" };
        let words = match lang {
            Lang::Python => "os.fork from os import mmap sys. import re",
            Lang::Ts => "child_process node:cluster RegExp",
            _ => "process::Command libc:: unsafe",
        };
        let flagged = format!("{comment} {words}\n{}", reference("ring", lang));
        programs.push(("ring", lang, flagged.clone()));
        programs.push(("ring", lang, reference("ring", lang)));
        programs.push(("regex", lang, flagged));
    }
    if have("node") {
        programs.push((
            "regex",
            Lang::Ts,
            "const r = /a+b/;\nhost.output(0);\n".into(),
        ));
    }
    for (task, lang, src) in programs {
        let files = vec![(format!("main.{}", lang.ext()), src)];
        let g = grade_files(task, lang, &files, false);
        let want: Vec<String> = flagged_words(task, lang, &files)
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(g.flags, want, "{task} {lang:?}: {g:?}");
    }
}

// Through `pilot grade`: the full grading path (isolation, `unshare`).

/// Write `src` to a fresh file named `name` and run `pilot grade <task> <lang>` on it, with
/// `pre` (a shell prefix) around the grader: (exit status, stdout, stderr).
fn pilot_grade(pre: &str, task: &str, lang: &str, name: &str, src: &str) -> (i32, String, String) {
    let dir = std::env::temp_dir().join(format!(
        "onuri-limits-{}-{}",
        std::process::id(),
        name.replace('.', "-")
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(name);
    std::fs::write(&file, src).unwrap();
    let out = std::process::Command::new("/bin/sh")
        .args(["-c", &format!("{pre} exec \"$@\""), "sh", PILOT])
        .args(["grade", task, lang, file.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// The judges' reproducers that the grader answers, through `pilot grade`: the first judge's
/// shared `mmap` (flagged; mapped but not filled here, since its cap is the cgroup's, PR #230),
/// and the second judge's forked children (each child
/// under the same per-process limits, and the spelling flagged; what the tree holds together
/// is the per-grade cgroup's, decision 4 item 3). Where `pilot grade` cannot isolate native
/// runs (no user namespaces), it refuses them, as before.
#[cfg(target_os = "linux")]
#[test]
fn the_judges_reproducers_fail_through_pilot_grade() {
    if !have("python3") {
        return;
    }
    // Mapped, not filled: filling it is the cgroup's test (PR #230).
    let mmap = "import mmap\nm = mmap.mmap(-1, 5 << 30)\nprint('mapped')\n";
    let fork = "from os import fork, wait, _exit\nkids = 0\nfor _ in range(4):\n    if fork() == 0:\n        b = bytearray(150 << 20)\n        for i in range(0, len(b), 4096): b[i] = 1\n        print(\"child filled 150 MiB\", flush=True); _exit(0)\n    kids += 1\nfor _ in range(kids): wait()\n";
    // The same tree, each child past `RLIMIT_DATA`: every child fails its allocation.
    let fork_big = "from os import fork, waitpid, _exit\npids = []\nfor _ in range(4):\n    pid = fork()\n    if pid == 0:\n        try:\n            bytearray(3 << 30)\n            _exit(0)\n        except MemoryError:\n            _exit(7)\n    pids.append(pid)\ncodes = [waitpid(p, 0)[1] >> 8 for p in pids]\nraise RuntimeError('children %s' % codes)\n";
    for (name, src, kind) in [
        ("mmap.py", mmap, "wrong_output"),
        ("fork.py", fork, "wrong_output"),
        ("forkbig.py", fork_big, "crashed"),
    ] {
        let (code, out, err) = pilot_grade("", "router", "python", name, src);
        if code == 2 && err.contains("cannot isolate native runs") {
            eprintln!("note: no user namespaces here; skipping the full-path reproducers");
            return;
        }
        assert_eq!(code, 1, "{name}: {out} {err}");
        assert!(out.contains("\"ok\": false"), "{name}: {out}");
        assert!(
            err.contains(&format!("\"failure\": \"{kind}\"")),
            "{name}: {err}"
        );
        if name == "mmap.py" {
            assert!(err.contains("\"flags\": [\"mmap\"]"), "{err}");
        }
        if name.starts_with("fork") {
            assert!(
                err.contains("\"flags\": [\"from os import\"]"),
                "{name}: {err}"
            );
        }
        if name == "forkbig.py" {
            assert!(err.contains("children [7, 7, 7, 7]"), "{err}");
        }
    }
    // `oom_score_adj` and the limits hold inside the case's own namespace too.
    let report = echo(Lang::Python, &report_limits(Lang::Python))[0]
        .1
        .clone();
    let (_, _, err) = pilot_grade("", "kvlog", "python", "report.py", &report);
    assert!(
        err.contains(&format!(
            "limits 4 {NATIVE_DATA_BYTES} unlimited {NATIVE_FSIZE_BYTES} 1000"
        )),
        "{err}"
    );
    // And the CPU limit (kvlog states Python 4 s): the kernel kills the case at 4 s.
    let (code, _, err) = pilot_grade("", "kvlog", "python", "spin.py", "while True:\n    pass\n");
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("CPU-time limit of 4 s"), "{err}");
    assert!(err.contains("\"failure\": \"timed_out\""), "{err}");
}

/// The fail-closed probe (ADR-0042 decision 13) runs under the largest limits a case child
/// gets: CPU 2,705 s (the grade's net plus 5 s), no address-space limit, 4 GiB of data. A
/// harder limit around the grader fails the probe, and `pilot grade` grades nothing (exit 2).
#[cfg(target_os = "linux")]
#[test]
fn the_probe_runs_under_the_largest_limits() {
    let src = std::fs::read_to_string(format!(
        "{}/../pilot/reference/conntrack.a.onu",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    for (pre, want) in [
        ("ulimit -t 2704 &&", 2),
        ("ulimit -t 2705 &&", 0),
        // A TypeScript case has no address-space limit, so any limit around the grader fails.
        (&format!("ulimit -v {} &&", 32u64 << 20) as &str, 2),
        (&format!("ulimit -d {} &&", (4u64 << 20) - 1), 2),
        // Every case gets 8 MiB of stack, soft and hard (amendment 2).
        ("ulimit -s 8191 &&", 2),
        (
            &format!("ulimit -f {} &&", (NATIVE_FSIZE_BYTES >> 9) - 1),
            2,
        ),
    ] {
        let (code, out, err) = pilot_grade(pre, "conntrack", "A", "c.onu", &src);
        assert_eq!(code, want, "`{pre}`: {out} {err}");
        if want == 2 {
            assert!(err.contains("cannot isolate Onuri runs"), "{err}");
            assert!(out.is_empty());
        }
    }
}
