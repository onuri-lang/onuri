//! Oracle tests for the IR -> x86-64 lowering: every program runs on the
//! reference interpreter (with the pilot `TaskHost`) and, on Linux x86-64, as
//! a native ELF; outputs and trap behaviour must agree. Elsewhere the
//! programs are only checked to lower to a well-formed ELF.

use std::path::{Path, PathBuf};

use cg_x64::lower::lower;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::TaskHost;
use onuri_interp::interp::Machine;
use onuri_interp::ir::{Module, Op};

/// Pilot reference programs that only use `input_len`/`input`/`output`.
const PILOT: &[&str] = &[
    "automaton.a",
    "bitrev.a",
    "budget.a",
    "budget.b",
    "checksum.b",
    "cursor.a",
    "cursor.b",
    "ema.a",
    "fields.a",
    "fields.b",
    "fractions.a",
    "lowerbound.a",
    "maxinc.b",
    "merge.b",
    "ring.b",
    "rotate.a",
    "split.a",
    "split.b",
    "stable.a",
    "strip.a",
    "varint.a",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

struct Prog {
    name: String,
    module: Module,
    cases: Vec<Vec<u32>>,
}

/// `; cases: 1 2 | 3 | ` lists the inputs, one case per `|` group.
fn cases_of(src: &str) -> Vec<Vec<u32>> {
    src.lines()
        .find_map(|l| l.strip_prefix("; cases:").or(l.strip_prefix("// cases:")))
        .map(|c| {
            c.split('|')
                .map(|g| g.split_whitespace().map(|n| n.parse().unwrap()).collect())
                .collect()
        })
        .unwrap_or_else(|| vec![vec![]])
}

fn programs() -> Vec<Prog> {
    let mut out = Vec::new();
    for p in PILOT {
        let (task, cand) = p.split_once('.').unwrap();
        let cand = match cand {
            "a" => Candidate::A,
            "b" => Candidate::B,
            _ => Candidate::C,
        };
        let path = root().join(format!("pilot/reference/{p}.onu"));
        let src = std::fs::read_to_string(&path).unwrap();
        let module = compile_with(&src, cand).unwrap_or_else(|d| panic!("{p}: {}", d.to_json()));
        out.push(Prog {
            name: p.to_string(),
            module,
            cases: onuri_interp::pilot::cases(task, true),
        });
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/oracle");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    for f in files {
        let src = std::fs::read_to_string(&f).unwrap();
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        let module = match f.extension().and_then(|e| e.to_str()) {
            Some("oir") => onuri_interp::parse::parse(&src),
            _ => compile_with(&src, Candidate::A),
        }
        .unwrap_or_else(|d| panic!("{name}: {}", d.to_json()));
        out.push(Prog {
            name,
            module,
            cases: cases_of(&src),
        });
    }
    out
}

#[derive(Debug, PartialEq)]
enum End {
    Ok,
    Trap,
    /// A runtime error in the interpreter; exit status 2 natively.
    Error,
}

fn interp(m: &Module, input: &[u32]) -> (Vec<u32>, End) {
    // The interpreter recurses once per IR call: give deep programs room.
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn_scoped(s, || {
                let mut vm = Machine::new(m, TaskHost::new(input.to_vec())).unwrap();
                let end = match vm.run_entry() {
                    Ok(_) => End::Ok,
                    Err(d) if d.kind == "trap" => End::Trap,
                    Err(_) => End::Error,
                };
                (vm.host.output.clone(), end)
            })
            .unwrap()
            .join()
            .unwrap()
    })
}

fn op_name(op: &Op) -> String {
    let s = format!("{op:?}");
    s.split(['(', ' ', '{']).next().unwrap().to_string()
}

#[test]
fn oracle_programs_lower_to_elf() {
    let progs = programs();
    assert!(progs.len() >= 40, "only {} programs", progs.len());
    for p in &progs {
        let elf = lower(&p.module).unwrap_or_else(|e| panic!("{}: {e}", p.name));
        assert_eq!(&elf[..4], b"\x7fELF", "{}", p.name);
        assert_eq!(elf[4], 2, "{}: ELFCLASS64", p.name);
        assert_eq!(u16::from_le_bytes([elf[18], elf[19]]), 0x3E, "{}", p.name);
        let entry = u64::from_le_bytes(elf[24..32].try_into().unwrap());
        assert_eq!(entry, cg_x64::elf::TEXT_VADDR, "{}", p.name);
        // Every case is a meaningful test: it ends normally or in a trap.
        for c in &p.cases {
            let (_, end) = interp(&p.module, c);
            assert_ne!(
                end,
                End::Error,
                "{} {c:?}: interpreter runtime error",
                p.name
            );
        }
    }
}

/// Every supported instruction and terminator appears in some program, and
/// both overflow modes and a trap are exercised.
#[test]
fn oracle_programs_cover_every_supported_instruction() {
    let progs = programs();
    let mut seen = std::collections::HashSet::new();
    let mut traps = 0;
    for p in &progs {
        for f in &p.module.fns {
            for b in &f.blocks {
                for i in &b.insts {
                    seen.insert(op_name(&i.op));
                    if let Op::Bin(op, Some(m), ..) = &i.op {
                        seen.insert(format!("{op:?}.{m:?}"));
                    }
                }
                let t = format!("{:?}", b.term);
                seen.insert(t.split('(').next().unwrap().to_string());
            }
        }
        traps += p
            .cases
            .iter()
            .filter(|c| interp(&p.module, c).1 == End::Trap)
            .count();
    }
    let want = [
        "Const",
        "Bin",
        "Not",
        "Cmp",
        "Zext",
        "Sext",
        "Trunc",
        "ElemAddr",
        "FieldAddr",
        "CopyBytes",
        "GlobalAddr",
        "StackAlloc",
        "HeapAlloc",
        "HeapFree",
        "Load",
        "Store",
        "AtomicLoad",
        "AtomicStore",
        "AtomicAdd",
        "CriticalEnter",
        "CriticalExit",
        "Call",
        "CallExtern",
        "BoundsCheck",
        "FBin",
        "FNeg",
        "FCvt",
        "Br",
        "CondBr",
        "Ret",
        "Trap",
    ];
    let mut missing: Vec<String> = want
        .iter()
        .filter(|w| !seen.contains(**w))
        .map(|w| w.to_string())
        .collect();
    for op in ["Add", "Sub", "Mul", "Div", "Rem"] {
        for m in ["Wrap", "Trap"] {
            let k = format!("{op}.{m}");
            if !seen.contains(&k) {
                missing.push(k);
            }
        }
    }
    assert!(missing.is_empty(), "not covered: {missing:?}");
    assert!(traps >= 10, "only {traps} trapping cases");
}

fn rejects(src: &str, what: &str) {
    let m = onuri_interp::parse::parse(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let e = lower(&m).expect_err(what);
    assert!(e.contains(what), "`{e}` does not mention `{what}`");
}

#[test]
fn rejects_unsupported_programs() {
    let wrap = |body: &str| {
        format!("onuri.ir 0\nentry\nfn @main() -> unit {{\n^entry:\n{body}\n    ret\n}}\n")
    };
    rejects(
        &wrap("    %x = const u32 1\n    heap.free %x"),
        "expected a pointer",
    );
    rejects(
        &wrap(
            "    %a = const u32 4\n    %p = inttoptr %a, ptr<volatile u32, private>\n    %v = volatile.load %p",
        ),
        "volatile",
    );
    rejects(&wrap("    %i = gpu.local_id 0"), "gpu");
    rejects(&wrap("    gpu.barrier"), "gpu");
    rejects(&wrap("    %s = gpu.shared_alloc u32"), "gpu");
    rejects(
        "onuri.ir 0\nhandler(interrupt(3))\nfn @h() -> unit {\n^entry:\n    ret\n}\nentry\nfn @main() -> unit {\n^entry:\n    ret\n}\n",
        "handler",
    );
    rejects(
        "onuri.ir 0\nhandler(kernel)\nfn @k() -> unit {\n^entry:\n    ret\n}\nentry\nfn @main() -> unit {\n^entry:\n    ret\n}\n",
        "handler",
    );
    rejects(
        "onuri.ir 0\nextern fn @ui_next_event() -> u32\nentry\nfn @main() -> unit {\n^entry:\n    ret\n}\n",
        "not supported by the native runtime",
    );
    rejects(
        "onuri.ir 0\nextern fn @output(u64) -> unit\nentry\nfn @main() -> unit {\n^entry:\n    ret\n}\n",
        "wrong signature",
    );
    for sig in [
        "@net_accept() -> u32",
        "@net_recv(i32, ptr<u32, private>, u32) -> u32",
        "@net_emit(i32, u32) -> unit",
        "@net_close(u32) -> unit",
    ] {
        rejects(
            &format!(
                "onuri.ir 0\nextern fn {sig}\nentry\nfn @main() -> unit {{\n^entry:\n    ret\n}}\n"
            ),
            "wrong signature",
        );
    }
    rejects(
        "onuri.ir 0\nfn @main() -> unit {\n^entry:\n    ret\n}\n",
        "no `entry`",
    );
    rejects(
        "onuri.ir 0\nentry\nfn @main(%a: u32) -> unit {\n^entry:\n    ret\n}\n",
        "no parameters",
    );
    rejects(&wrap("    %x = const u8 256"), "does not fit");
    rejects(&wrap("    %x = add.wrap %nope, %nope"), "undefined value");
    rejects(
        &wrap("    %a = const u32 1\n    %b = const u64 1\n    %x = add.wrap %a, %b"),
        "do not match",
    );
    rejects(
        &wrap("    %p = stack.alloc [u32; 4]\n    %v = load %p"),
        "cannot load",
    );
    rejects(&wrap("    %x = call @nope()"), "unknown function");
    // An IR function called through `call_extern` is an error, not a panic.
    rejects(
        "onuri.ir 0\nfn @f() -> unit {\n^entry:\n    ret\n}\nentry\nfn @main() -> unit {\n^entry:\n    call_extern @f()\n    ret\n}\n",
        "not an extern",
    );
    // The pilot programs that open files or connections.
    for p in ["quota.a", "relay.a"] {
        let src = std::fs::read_to_string(root().join(format!("pilot/reference/{p}.onu"))).unwrap();
        let m = compile_with(&src, Candidate::A).unwrap();
        let e = lower(&m).unwrap_err();
        assert!(
            e.contains("not supported by the native runtime"),
            "{p}: {e}"
        );
    }
}

/// Runs every case natively and compares it with the interpreter.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_oracle() {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;

    let mut failures = Vec::new();
    let mut runs = 0;
    for p in programs() {
        let path =
            std::env::temp_dir().join(format!("cg-x64-oracle-{}-{}", std::process::id(), p.name));
        std::fs::write(&path, lower(&p.module).unwrap()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        for c in &p.cases {
            let want = interp(&p.module, c);
            let out = Command::new(&path)
                .args(c.iter().map(u32::to_string))
                .output()
                .unwrap();
            let end = match (out.status.code(), out.status.signal()) {
                (Some(0), _) => End::Ok,
                (Some(2), _) => End::Error,
                (_, Some(4)) => End::Trap, // SIGILL from ud2
                (code, sig) => panic!("{} {c:?}: exit {code:?}, signal {sig:?}", p.name),
            };
            let got: Vec<u32> = String::from_utf8(out.stdout)
                .unwrap()
                .lines()
                .map(|l| l.parse().unwrap())
                .collect();
            runs += 1;
            if (got.clone(), end) != want {
                failures.push(format!(
                    "{} {c:?}: native {got:?}, interpreter {want:?}",
                    p.name
                ));
            }
        }
        std::fs::remove_file(&path).unwrap();
    }
    assert!(
        failures.is_empty(),
        "{} of {runs} runs differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
    eprintln!("{runs} native runs agree with the interpreter");
}

/// Under a 64 MiB address-space limit, 200 live 1 MiB blocks must trap
/// (allocation failure, RFC-0007 F3) and 200 freed ones must not: freed
/// blocks are reused.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_heap_reuse_and_failure() {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;

    for (free, want_trap) in [("    heap.free %p\n", false), ("", true)] {
        let src = format!(
            "onuri.ir 0\nentry\nfn @main() -> unit {{\n^entry:\n    %z = const u32 0\n    %n = const u32 200\n    %one = const u32 1\n    br ^l(%z)\n^l(%i: u32):\n    %m = lt %i, %n\n    cond_br %m, ^b(%i), ^e\n^b(%j: u32):\n    %p = heap.alloc [u8; 1048576]\n{free}    %j1 = add.wrap %j, %one\n    br ^l(%j1)\n^e:\n    ret\n}}\n"
        );
        let m = onuri_interp::parse::parse(&src).unwrap();
        let path =
            std::env::temp_dir().join(format!("cg-x64-heap-{}-{want_trap}", std::process::id()));
        std::fs::write(&path, lower(&m).unwrap()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let st = Command::new("sh")
            .args(["-c", "ulimit -v 65536 && exec \"$0\""])
            .arg(&path)
            .status()
            .unwrap();
        std::fs::remove_file(&path).unwrap();
        if want_trap {
            assert_eq!(st.signal(), Some(4), "no free: {st}");
        } else {
            assert_eq!(st.code(), Some(0), "with free: {st}");
        }
    }
}
