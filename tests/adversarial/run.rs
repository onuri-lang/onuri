//! Runs the adversarial corpus (`docs/process/adversarial-corpus.md`) and compares every
//! program's observation with `expect.txt`. Any change fails: a verdict, a rule id, an output
//! or a backend that stops agreeing with the interpreter.
//!
//! - `ADV_BLESS=1 cargo test -p onuri-adversarial` rewrites `expect.txt` from the current
//!   observations (keeping `known-bug:` and `slow` marks) and then fails on purpose, so a bless
//!   never passes as a green run. Review the diff and run again without it. Refused under `CI`.
//! - `ADV_ONLY=path/to/prog.onu cargo test -p onuri-adversarial -- --ignored --nocapture inspect`
//!   prints the observation of programs anywhere on disk (comma-separated) and checks nothing:
//!   use it to see what a new attack program does before adding it. `corpus` refuses to run
//!   with `ADV_ONLY` set, so it cannot pass by checking nothing.
//! - Under `CI` (or `ADV_REQUIRE_NODE`), a missing Node.js is a failure, not a skipped column.
//!
//! An entry marked `known-bug: <note>` records a live bug: its observation is the current
//! (wrong) behaviour, so a fix shows up as a failure telling you to re-bless and drop the mark.
//! Entries marked `slow` run only in the ignored `corpus_slow` test.
//!
//! Every run prints one line starting `ADVERSARIAL SUMMARY:` (programs, failures, known bugs,
//! whether the x64 and wasm runs were compared).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use onuri_adversarial::{NATIVE_X64, Prog, discover, observe, observe_module};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn env_set(k: &str) -> bool {
    std::env::var_os(k).is_some_and(|v| !v.is_empty())
}

#[derive(Default, Clone)]
struct Expect {
    known_bug: Option<String>,
    slow: bool,
    obs: String,
}

/// `== topic/file` starts an entry; `known-bug: …` and `slow` lines mark it; the rest is the
/// observation. Lines before the first entry are comments. A program named twice, or a mark
/// given twice, is an error.
fn parse_expect(text: &str) -> BTreeMap<String, Expect> {
    let mut out: BTreeMap<String, Expect> = BTreeMap::new();
    let mut cur: Option<(String, Expect, Vec<&str>)> = None;
    let flush = |c: Option<(String, Expect, Vec<&str>)>, out: &mut BTreeMap<String, Expect>| {
        if let Some((k, mut e, lines)) = c {
            e.obs = lines.join("\n");
            assert!(
                out.insert(k.clone(), e).is_none(),
                "expect.txt: `{k}` is listed twice"
            );
        }
    };
    for l in text.lines() {
        if let Some(k) = l.strip_prefix("== ") {
            flush(cur.take(), &mut out);
            cur = Some((k.trim().to_string(), Expect::default(), Vec::new()));
        } else if let Some((k, e, lines)) = cur.as_mut() {
            if let Some(n) = l.strip_prefix("known-bug: ") {
                assert!(
                    e.known_bug.is_none(),
                    "expect.txt: `{k}` has two known-bug marks"
                );
                e.known_bug = Some(n.to_string());
            } else if l == "slow" {
                assert!(!e.slow, "expect.txt: `{k}` is marked slow twice");
                e.slow = true;
            } else if !l.is_empty() {
                lines.push(l);
            }
        }
    }
    flush(cur, &mut out);
    out
}

const HEADER: &str = "\
# Expected observations of the adversarial corpus (tests/adversarial/run.rs).
# Regenerate with ADV_BLESS=1 and review the diff: never bless away a regression.
# `known-bug:` marks a live bug (the observation is today's wrong behaviour).
";

fn render(entries: &BTreeMap<String, Expect>) -> String {
    let mut s = HEADER.to_string();
    for (k, e) in entries {
        s += &format!("\n== {k}\n");
        if let Some(n) = &e.known_bug {
            s += &format!("known-bug: {n}\n");
        }
        if e.slow {
            s += "slow\n";
        }
        s += &e.obs;
        s += "\n";
    }
    s
}

/// The expected observation as this host can check it. Off Linux x86-64 the `x64` column and
/// without Node.js the `wasm` column hold only `lowered` or `n/a`: an expected run result
/// (`same`, `DIFF …`, `ran …`) becomes `lowered`, so whether the program lowers is still
/// compared.
fn mask(obs: &str, node: bool) -> String {
    if NATIVE_X64 && node {
        return obs.to_string();
    }
    obs.lines()
        .map(|l| {
            l.split(" | ")
                .map(|p| match p.split_once(' ') {
                    Some(("x64", r)) if !NATIVE_X64 && r != "n/a" => "x64 lowered",
                    Some(("wasm", r)) if !node && r != "n/a" => "wasm lowered",
                    _ => p,
                })
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Prints the `ADVERSARIAL SUMMARY:` line straight to stderr, past the test harness's output
/// capture, so it shows in every log (CI included) without `--nocapture`.
fn summary(s: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "ADVERSARIAL SUMMARY: {s}");
}

/// Observes `progs` on all cores.
fn observe_all(progs: &[&Prog]) -> Vec<String> {
    let next = AtomicUsize::new(0);
    let out = Mutex::new(vec![String::new(); progs.len()]);
    let n = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(p) = progs.get(i) else { break };
                    let o = observe(&p.path);
                    out.lock().unwrap()[i] = o;
                }
            });
        }
    });
    out.into_inner().unwrap()
}

fn run(slow: bool) {
    assert!(
        !env_set("ADV_ONLY"),
        "ADV_ONLY is set: the corpus would check nothing; use the ignored `inspect` test"
    );
    let ci = env_set("CI");
    let bless = std::env::var("ADV_BLESS").is_ok_and(|v| v == "1");
    assert!(
        !(bless && ci),
        "ADV_BLESS is refused under CI: bless locally and commit"
    );
    let node = onuri_adversarial::node().is_some();
    assert!(
        node || !(ci || env_set("ADV_REQUIRE_NODE")),
        "Node.js not found, and CI or ADV_REQUIRE_NODE is set: the wasm column must run"
    );
    assert!(
        !bless || (NATIVE_X64 && node),
        "bless on a Linux x86-64 host with Node.js: elsewhere the x64 or wasm column is not run"
    );
    let file = root().join("expect.txt");
    let expect = parse_expect(&std::fs::read_to_string(&file).unwrap_or_default());
    let all = discover(&root());
    let progs: Vec<&Prog> = all
        .iter()
        .filter(|p| bless || expect.get(&p.rel).is_some_and(|e| e.slow) == slow)
        .collect();
    let got = observe_all(&progs);
    if bless {
        if slow {
            return;
        }
        let mut new = BTreeMap::new();
        for (p, o) in progs.iter().zip(got) {
            let mut e = expect.get(&p.rel).cloned().unwrap_or_default();
            e.obs = o;
            new.insert(p.rel.clone(), e);
        }
        std::fs::write(&file, render(&new)).unwrap();
        summary(&format!("blessed {} programs", new.len()));
        panic!(
            "blessed {} programs into expect.txt: review the diff, then run again without ADV_BLESS",
            new.len()
        );
    }
    let mut fails = Vec::new();
    let mut known = 0;
    for (p, o) in progs.iter().zip(&got) {
        match expect.get(&p.rel) {
            None => fails.push(format!(
                "{}: not in expect.txt (run with ADV_BLESS=1 and review)\n{o}",
                p.rel
            )),
            Some(e) if mask(&e.obs, node) != *o => {
                let why = match &e.known_bug {
                    Some(n) => format!(
                        "known bug ({n}) changed behaviour: if it is fixed, re-bless and remove the `known-bug:` mark"
                    ),
                    None => "observation changed".into(),
                };
                fails.push(format!(
                    "{}: {why}\n--- expected\n{}\n--- got\n{o}",
                    p.rel, e.obs
                ));
            }
            Some(e) => known += e.known_bug.is_some() as usize,
        }
    }
    if !slow {
        for k in expect.keys() {
            if !all.iter().any(|p| &p.rel == k) {
                fails.push(format!("{k}: in expect.txt but the program is gone"));
            }
        }
    }
    summary(&format!(
        "{}{} programs, {} failures, {known} known bugs unchanged, x64 runs {}, wasm runs {}",
        if slow { "slow: " } else { "" },
        progs.len(),
        fails.len(),
        if NATIVE_X64 { "compared" } else { "skipped" },
        if node {
            "compared"
        } else {
            "skipped (no Node.js)"
        },
    ));
    assert!(fails.is_empty(), "\n{}", fails.join("\n\n"));
}

/// Every program not marked `slow`.
#[test]
fn corpus() {
    run(false);
}

/// The programs marked `slow`.
#[test]
#[ignore = "slow programs of the adversarial corpus"]
fn corpus_slow() {
    run(true);
}

/// Prints the observation of each program in `ADV_ONLY` (comma-separated paths).
#[test]
#[ignore = "a tool: ADV_ONLY=path cargo test -p onuri-adversarial -- --ignored --nocapture inspect"]
fn inspect() {
    let only = std::env::var("ADV_ONLY").unwrap_or_default();
    if only.is_empty() {
        // Also reached by `-- --ignored` for the slow programs: nothing to inspect.
        println!("inspect: set ADV_ONLY to the programs to inspect");
        return;
    }
    for p in only.split(',').filter(|s| !s.is_empty()) {
        println!("== {p}\n{}", observe(Path::new(p)));
    }
}

/// Struct types have no text form, so the corpus cannot hold these as files: modules built
/// here, whose struct pointers are written by name only (ADR-0038 decision 8), run on every
/// backend and agree with the interpreter. Before review round 1 of #194, cg-wasm computed a
/// field's offset over the name-only spelling's empty field list (always 0: `[9, 2]` where
/// the interpreter printed `[1, 9]`) and the native backends refused the `field.addr`.
#[test]
fn struct_modules_agree_on_every_backend() {
    use onuri_interp::ir::{Module, Op, Space, Ty};
    let u32t = Ty::Int {
        signed: false,
        bits: 32,
    };
    let st = |name: &str, fs: Vec<Ty>| Ty::Struct(name.into(), fs);
    let n_ptr = Ty::Ptr {
        volatile: false,
        pointee: Box::new(st("N", vec![])),
        space: Space::Private,
    };
    // `[u8; N]` in the text stands for: 101 = A {u32, u32}, 102 = A by name only,
    // 106 = N {u32, ptr<N>} (a struct that points at itself), 107 = N by name only.
    let defs = [
        (101, st("A", vec![u32t.clone(), u32t.clone()])),
        (102, st("A", vec![])),
        (106, st("N", vec![u32t.clone(), n_ptr])),
        (107, st("N", vec![])),
    ];
    fn map(t: &mut Ty, defs: &[(u64, Ty)]) {
        match t {
            Ty::Array(_, n) if defs.iter().any(|(k, _)| k == n) => {
                *t = defs.iter().find(|(k, _)| k == n).unwrap().1.clone()
            }
            Ty::Array(e, _) => map(e, defs),
            Ty::Ptr { pointee, .. } => map(pointee, defs),
            _ => {}
        }
    }
    let build = |body: &str| -> Module {
        let src = format!("onuri.ir 0\nextern fn @output(u32) -> unit\n{body}");
        let mut m = onuri_interp::parse::parse(&src).unwrap_or_else(|d| panic!("{}", d.to_json()));
        for f in &mut m.fns {
            f.params.iter_mut().for_each(|(_, t)| map(t, &defs));
            for b in &mut f.blocks {
                b.params.iter_mut().for_each(|(_, t)| map(t, &defs));
                for i in &mut b.insts {
                    if let Op::StackAlloc(t) | Op::HeapAlloc(t) = &mut i.op {
                        map(t, &defs)
                    }
                }
            }
        }
        onuri_interp::check::check(&m).unwrap_or_else(|e| panic!("{e:?}"));
        m
    };
    let field1 = |alloc: &str| {
        let free = if alloc == "heap.alloc" {
            "    heap.free %o\n"
        } else {
            ""
        };
        build(&format!(
            "entry\nfn @main() -> unit {{\n^entry:\n    %o = {alloc} [u8; 101]\n    %f0 = field.addr %o, 0\n    %f1 = field.addr %o, 1\n    %one = const u32 1\n    %two = const u32 2\n    store %f0, %one\n    store %f1, %two\n    br ^j(%o)\n^j(%p: ptr<[u8; 102], private>):\n    %g = field.addr %p, 1\n    br ^k(%g)\n^k(%r: ptr<u32, private>):\n    %nine = const u32 9\n    store %r, %nine\n    %a = load %f0\n    call_extern @output(%a)\n    %b = load %f1\n    call_extern @output(%b)\n{free}    ret\n}}\n"
        ))
    };
    let list = build(
        "fn @val(%n: ptr<[u8; 107], private>) -> u32 {\n^entry:\n    %f = field.addr %n, 0\n    %v = load %f\n    ret %v\n}\nentry\nfn @main() -> unit {\n^entry:\n    %a = stack.alloc [u8; 106]\n    %b = stack.alloc [u8; 106]\n    %a0 = field.addr %a, 0\n    %a1 = field.addr %a, 1\n    %b0 = field.addr %b, 0\n    %b1 = field.addr %b, 1\n    %five = const u32 5\n    %nine = const u32 9\n    store %a0, %five\n    store %b0, %nine\n    store %a1, %b\n    store %b1, %a\n    %n = load %a1\n    %nn1 = field.addr %n, 1\n    %back = load %nn1\n    %x = call @val(%n)\n    call_extern @output(%x)\n    %y = call @val(%back)\n    call_extern @output(%y)\n    ret\n}\n",
    );
    let node = onuri_adversarial::node().is_some();
    let all = |out: &str, thumb: &str| {
        mask(
            &format!("[]: interp {out} ok | x64 same | a64 same | thumb {thumb} | wasm same"),
            node,
        )
    };
    // cg-thumb has no heap (E1): the heap object is `n/a` there, the stack one runs.
    for (name, m, want) in [
        (
            "field 1 of a heap object",
            field1("heap.alloc"),
            all("[1, 9]", "n/a"),
        ),
        (
            "field 1 of a stack object",
            field1("stack.alloc"),
            all("[1, 9]", "same"),
        ),
        (
            "a struct that points at itself",
            list,
            all("[9, 5]", "same"),
        ),
    ] {
        assert_eq!(mask(&observe_module(&m, &[vec![]]), node), want, "{name}");
    }
}

/// Device registers (`volatile.*` through `inttoptr` to a volatile integer or array of
/// integers): the interpreter's `EmbeddedHost` and cg-thumb on `thumb-sim` give the same
/// trace of device accesses (direction, address, value), element stepping included. Review
/// round 2 of #194 measured these agree and found that a register block written as a struct
/// did not (packed offsets on the interpreter, aligned on Thumb); that form is a `verify`
/// error now (ADR-0038 decision 10), checked here on both sides.
#[test]
fn volatile_register_programs_agree_on_mmio_traces() {
    use onuri_interp::host::EmbeddedHost;
    use onuri_interp::interp::Machine;
    use onuri_interp::ir::{Op, Space, Ty};
    /// A byte-addressed little-endian register file at 0x4002_0000, logging every access.
    struct Regs {
        uart: thumb_sim::CmsdkUart,
        bytes: std::collections::HashMap<u32, u32>,
        log: Vec<(bool, u64, u64)>,
    }
    impl thumb_sim::Mmio for Regs {
        fn read(&mut self, addr: u32, size: u32) -> Option<u32> {
            if !(0x4002_0000..0x4002_1000).contains(&addr) {
                return self.uart.read(addr, size);
            }
            let v = (0..size).fold(0, |v, k| {
                v | self.bytes.get(&(addr + k)).copied().unwrap_or(0) << (8 * k)
            });
            self.log.push((false, addr.into(), v.into()));
            Some(v)
        }
        fn write(&mut self, addr: u32, size: u32, value: u32) -> bool {
            if !(0x4002_0000..0x4002_1000).contains(&addr) {
                return self.uart.write(addr, size, value);
            }
            for k in 0..size {
                self.bytes.insert(addr + k, (value >> (8 * k)) & 0xff);
            }
            self.log.push((true, addr.into(), value.into()));
            true
        }
    }
    let interp = |m: &onuri_interp::ir::Module| -> Result<Vec<(bool, u64, u64)>, String> {
        let mut vm = Machine::new(m, EmbeddedHost::new(0)).map_err(|d| d.to_json())?;
        vm.run_entry().map_err(|d| d.to_json())?;
        Ok(vm
            .host
            .mmio_log
            .iter()
            .map(|e| (e.write, e.addr, e.value))
            .collect())
    };
    let thumb = |m: &onuri_interp::ir::Module| -> Result<Vec<(bool, u64, u64)>, String> {
        let o = cg_thumb::lower::Options {
            trace: false,
            max_ticks: 6,
            cycles_per_ms: 1000,
            input: vec![],
            uart_rx: 0,
        };
        let img = cg_thumb::lower::lower(m, &o).map_err(|d| d.to_json())?;
        let cfg = thumb_sim::Config {
            vector_faults: true,
            ..thumb_sim::Config::default()
        };
        let regs = Regs {
            uart: thumb_sim::CmsdkUart::uart0(),
            bytes: Default::default(),
            log: vec![],
        };
        let mut sim = thumb_sim::Machine::with_mmio(cfg, regs);
        sim.load_elf(&img.elf).map_err(|e| format!("{e:?}"))?;
        let stop = sim.run(50_000_000);
        if !matches!(stop, thumb_sim::Stop::Breakpoint { imm: 0xAB, .. }) {
            return Err(format!("stopped with {stop:?}"));
        }
        Ok(sim.mmio.log)
    };
    let head = "onuri.ir 0\nentry\nfn @main() -> unit {\n^entry:\n    %a = const u64 1073872896\n";
    let prog = |body: &str| {
        let src = format!("{head}{body}    ret\n}}\n");
        onuri_interp::parse::parse(&src).unwrap_or_else(|d| panic!("{}", d.to_json()))
    };
    let programs = [
        (
            "a loop over four u32 registers, written then read back in reverse",
            prog(
                "    %p = inttoptr %a, ptr<volatile [u32; 4], private>\n    %z = const u32 0\n    br ^w(%z)\n^w(%i: u32):\n    %four = const u32 4\n    %c = lt %i, %four\n    cond_br %c, ^wb(), ^r(%four)\n^wb():\n    %q = elem.addr %p, %i\n    %three = const u32 3\n    %v0 = mul.wrap %i, %three\n    %one = const u32 1\n    %v = add.wrap %v0, %one\n    volatile.store %q, %v\n    %i1 = add.wrap %i, %one\n    br ^w(%i1)\n^r(%j: u32):\n    %zz = const u32 0\n    %e = eq %j, %zz\n    cond_br %e, ^done(), ^rb()\n^rb():\n    %o1 = const u32 1\n    %j1 = sub.wrap %j, %o1\n    %q2 = elem.addr %p, %j1\n    %x = volatile.load %q2\n    br ^r(%j1)\n^done():\n",
            ),
            8,
        ),
        (
            "u8 and u16 registers, stepping from an element pointer, a u64 index",
            prog(
                "    %p = inttoptr %a, ptr<volatile [u8; 8], private>\n    %i3 = const u64 3\n    %q = elem.addr %p, %i3\n    %b = const u8 171\n    volatile.store %q, %b\n    %i2 = const u32 2\n    %q2 = elem.addr %q, %i2\n    %b2 = const u8 205\n    volatile.store %q2, %b2\n    %x = volatile.load %q\n    %y = volatile.load %q2\n    %a2 = const u64 1073872928\n    %w = inttoptr %a2, ptr<volatile [u16; 4], private>\n    %i1 = const u32 1\n    %w1 = elem.addr %w, %i1\n    %h = const u16 48879\n    volatile.store %w1, %h\n    %hh = volatile.load %w1\n",
            ),
            6,
        ),
        (
            "a 2-d register block [[u32; 2]; 3]",
            prog(
                "    %p = inttoptr %a, ptr<volatile [[u32; 2]; 3], private>\n    %i2 = const u32 2\n    %row = elem.addr %p, %i2\n    %i1 = const u32 1\n    %cell = elem.addr %row, %i1\n    %v = const u32 3735928559\n    volatile.store %cell, %v\n    %x = volatile.load %cell\n    %z = const u32 0\n    %r0 = elem.addr %p, %z\n    %c0 = elem.addr %r0, %i1\n    volatile.store %c0, %x\n",
            ),
            3,
        ),
        (
            "a 3-d block of u16 registers, a signed index stepping back",
            prog(
                "    %p = inttoptr %a, ptr<volatile [[[u16; 3]; 2]; 2], private>\n    %i1 = const u32 1\n    %blk = elem.addr %p, %i1\n    %row = elem.addr %blk, %i1\n    %c2 = const u32 2\n    %cell = elem.addr %row, %c2\n    %h = const u16 4660\n    volatile.store %cell, %h\n    %m1 = const i32 -1\n    %back = elem.addr %cell, %m1\n    %h2 = const u16 22136\n    volatile.store %back, %h2\n    %x = volatile.load %cell\n    %y = volatile.load %back\n",
            ),
            4,
        ),
    ];
    for (name, m, n) in &programs {
        let (i, t) = (interp(m), thumb(m));
        assert!(i.as_ref().is_ok_and(|l| l.len() == *n), "{name}: {i:?}");
        assert_eq!(i, t, "{name}: interpreter against thumb-sim");
    }
    // The review's register block as a struct `R {u32, u8, u16, [u32; 2]}` (no text form:
    // the `[u8; 201]` of the text is replaced): refused by both, before any access.
    let mut regs = prog(
        "    %p = inttoptr %a, ptr<volatile [u8; 201], private>\n    %f = field.addr %p, 2\n    %h = const u16 26214\n    volatile.store %f, %h\n",
    );
    let r = Ty::Struct(
        "R".into(),
        vec![
            Ty::Int {
                signed: false,
                bits: 32,
            },
            Ty::Int {
                signed: false,
                bits: 8,
            },
            Ty::Int {
                signed: false,
                bits: 16,
            },
            Ty::Array(
                Box::new(Ty::Int {
                    signed: false,
                    bits: 32,
                }),
                2,
            ),
        ],
    );
    let Op::IntToPtr(_, t) = &mut regs.fns[0].blocks[0].insts[1].op else {
        panic!("the inttoptr")
    };
    *t = Ty::Ptr {
        volatile: true,
        pointee: Box::new(r),
        space: Space::Private,
    };
    let what = "a volatile pointer points at an integer or an array of integers, not at a struct";
    assert!(interp(&regs).is_err_and(|e| e.contains(what)));
    assert!(thumb(&regs).is_err_and(|e| e.contains(what)));
}
