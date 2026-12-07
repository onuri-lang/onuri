//! Oracle tests for the IR -> x86-64 lowering: every program runs on the
//! reference interpreter (with the pilot `TaskHost`) and, on Linux x86-64, as
//! a native ELF; outputs and trap behaviour must agree. Elsewhere the
//! programs are only checked to lower to a well-formed ELF.

/// Writes executables and starts processes under one lock. A child forked by another test
/// thread while an executable is still open for writing would inherit that descriptor, and
/// `exec` of the executable would then fail with ETXTBSY ("Text file busy").
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
static EXEC_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn write_exe(path: &std::path::Path, bytes: &[u8]) {
    use std::os::unix::fs::PermissionsExt;
    let _g = EXEC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::write(path, bytes).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn spawn(cmd: &mut std::process::Command) -> std::process::Child {
    let _g = EXEC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    cmd.spawn().unwrap()
}

mod corpus;

use cg_x64::lower::lower;
use corpus::{
    End, cases_of, check_coverage, interp, op_keys, programs, root, supported_keys, trap_kind,
    value_types,
};
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::ir::Op;

#[test]
fn oracle_has_at_least_100_programs() {
    let n = programs().len();
    assert!(n >= 100, "only {n} oracle programs");
}

/// Every supported instruction and terminator (by operation, overflow mode
/// and operand type) appears in some program, and every trap kind ends at
/// least three programs.
#[test]
fn oracle_programs_cover_every_supported_instruction() {
    check_coverage(&programs());
}

#[test]
fn coverage_keys_name_operation_mode_and_type() {
    let m = onuri_interp::parse::parse(
        "onuri.ir 0\nentry\nfn @main() -> unit {\n^entry:\n    %a = const f32 1.0\n    %b = le %a, %a\n    %c = const i64 1\n    %d = mul.trap %c, %c\n    %e = fcvt.u64 %a\n    ret\n}\n",
    )
    .unwrap();
    let ty = value_types(&m, &m.fns[0]);
    let keys: Vec<_> = m.fns[0].blocks[0]
        .insts
        .iter()
        .flat_map(|i| op_keys(&i.op, &ty).unwrap())
        .collect();
    for k in ["Cmp.Le.f32", "Bin.Mul.Trap.i64", "FCvt.f32.u64"] {
        assert!(keys.iter().any(|x| x == k), "{k} not in {keys:?}");
    }
    // Instructions the lowering rejects have no key; a typo in a key is not covered.
    assert_eq!(op_keys(&Op::GpuBarrier, &ty), None);
    assert!(!supported_keys().contains(&"Cmp.Le.f16".to_string()));
    // An unknown trap message is a test bug, not a silent new kind.
    assert!(std::panic::catch_unwind(|| trap_kind("bogus")).is_err());
}

fn rejects(src: &str, what: &str) {
    let m = onuri_interp::parse::parse(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let e = lower(&m).expect_err(what);
    assert!(e.contains(what), "`{e}` does not mention `{what}`");
}

/// Frames whose locals total 2^31 bytes or more are a compile error: the frame layout used to
/// wrap its i32 offsets (a panic in debug builds, a silently wrong frame in release builds).
#[test]
fn frames_past_2_31_bytes_are_rejected() {
    let main = |body: &str| {
        format!("onuri.ir 0\nentry\nfn @main() -> unit {{\n^entry:\n{body}\n    ret\n}}\n")
    };
    let three = "    %a = stack.alloc [u8; 1073741824]\n    %b = stack.alloc [u8; 1073741824]\n    %c = stack.alloc [u8; 1073741824]";
    rejects(&main(three), "stack frame over");
    rejects(
        &main("    %a = stack.alloc [u64; 1073741824]"),
        "stack frame over",
    );
    rejects(
        &main("    %a = stack.alloc [u8; 2147483647]"),
        "stack frame over",
    );
    // Locals that fit but leave no room for the frame's own slots: the function is named once.
    let m = onuri_interp::parse::parse(&main("    %a = stack.alloc [u8; 2147483624]")).unwrap();
    let e = lower(&m).expect_err("a frame of 2^31 bytes");
    assert!(
        e.starts_with("@main: a stack frame of 2147483648 bytes is over"),
        "{e}"
    );
    // The same from source: three 1 GiB fixed strings in one function.
    let src = "#[entry] fn main() { var a: FixedString<0x40000000> = FixedString::new(); var b: FixedString<0x40000000> = FixedString::new(); var c: FixedString<0x40000000> = FixedString::new(); let _ = a.push_str(\"x\"); let _ = b.push_str(\"y\"); let _ = c.push_str(\"z\"); }";
    let m = compile_with(src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let e = lower(&m).expect_err("three 1 GiB locals");
    assert!(e.contains("stack frame over"), "{e}");
    // Two 1 GiB locals (just under the limit) still lower.
    let two = "    %a = stack.alloc [u8; 1073741824]\n    %b = stack.alloc [u8; 1073741000]";
    let m = onuri_interp::parse::parse(&main(two)).unwrap();
    lower(&m).unwrap_or_else(|e| panic!("{e}"));
    // A global past the i32-addressed data segment is rejected before it is laid out.
    rejects(
        "onuri.ir 0\nglobal @g: [u64; 1073741824] = 0\nentry\nfn @main() -> unit {\n^entry:\n    %p = global.addr @g\n    ret\n}\n",
        "globals too large",
    );
}

/// A field past 2^31 bytes into a (heap) struct is reached with a 64-bit offset, not a wrapped
/// i32 displacement.
#[test]
fn field_offsets_past_i32_lower() {
    use onuri_interp::ir::Ty;
    let mut m = onuri_interp::parse::parse(
        "onuri.ir 0\nentry\nfn @main() -> unit {\n^entry:\n    %p = heap.alloc u32\n    %f = field.addr %p, 1\n    ret\n}\n",
    )
    .unwrap();
    let u = |bits| Ty::Int {
        signed: false,
        bits,
    };
    let big = Ty::Struct(
        "Big".into(),
        vec![Ty::Array(Box::new(u(8)), 3 << 30), u(32)],
    );
    m.fns[0].blocks[0].insts[0].op = Op::HeapAlloc(big);
    lower(&m).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn rejects_unsupported_programs() {
    let wrap = |body: &str| {
        format!("onuri.ir 0\nentry\nfn @main() -> unit {{\n^entry:\n{body}\n    ret\n}}\n")
    };
    // The IR verifier refuses it before the backend does (spec section 8, types).
    rejects(
        &wrap("    %x = const u32 1\n    heap.free %x"),
        "heap.free: needs a pointer",
    );
    // Sizes that overflow u64 are verify errors; a huge representable one
    // lowers (and traps at run time as a failed allocation).
    rejects(
        &wrap("    %p = heap.alloc [u64; 2305843009213693952]"),
        "overflows",
    );
    rejects(
        &wrap("    %p = stack.alloc [[u8; 4294967296]; 4294967296]"),
        "overflows",
    );
    let huge =
        onuri_interp::parse::parse(&wrap("    %p = heap.alloc [u8; 1152921504606846976]")).unwrap();
    lower(&huge).unwrap();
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
    rejects(
        &wrap("    %x = const u8 256"),
        "is not a literal of that type",
    );
    let switch = |v: &str, cases: &str| {
        format!(
            "onuri.ir 0\nentry\nfn @main() -> unit {{\n^entry:\n    %v = const {v}\n    switch %v, ^d{cases}\n^a:\n    ret\n^d:\n    ret\n}}\n"
        )
    };
    rejects(&switch("i8 1", ", 128: ^a"), "does not fit");
    rejects(&switch("u8 1", ", -1: ^a"), "does not fit");
    rejects(&switch("u32 1", ", 1: ^a, 1: ^a"), "appears twice");
    rejects(&switch("bool true", ", 1: ^a"), "switch");
    rejects(&wrap("    %x = add.wrap %nope, %nope"), "undefined value");
    rejects(
        &wrap("    %a = const u32 1\n    %b = const u64 1\n    %x = add.wrap %a, %b"),
        "add: needs two operands of one integer type",
    );
    rejects(
        &wrap("    %p = stack.alloc [u32; 4]\n    %v = load %p"),
        "load: needs a pointer to one scalar",
    );
    rejects(
        &wrap("    %x = call @nope()"),
        "call `@nope`: no such function",
    );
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
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;

    let mut failures = Vec::new();
    let mut runs = 0;
    for p in programs() {
        let path =
            std::env::temp_dir().join(format!("cg-x64-oracle-{}-{}", std::process::id(), p.name));
        write_exe(&path, &lower(&p.module).unwrap());
        for c in &p.cases {
            let (want_out, want_end, _) = interp(&p.module, c);
            let want = (want_out, want_end);
            let out = spawn(
                Command::new(&path)
                    .args(c.iter().map(u32::to_string))
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped()),
            )
            .wait_with_output()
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

/// Lowers IR text `body` (the entry block of `@main`, which may print with
/// `@output`), runs it natively, optionally under a 64 MiB address-space
/// limit, and returns (exit code, signal, stdout lines, stderr).
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn run_native(name: &str, body: &str, limit: bool) -> (Option<i32>, Option<i32>, Vec<u32>, String) {
    use std::os::unix::process::ExitStatusExt;
    let src = format!(
        "onuri.ir 0\nextern fn @output(u32) -> unit\nentry\nfn @main() -> unit {{\n^entry:\n{body}\n}}\n"
    );
    let m = onuri_interp::parse::parse(&src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let path = std::env::temp_dir().join(format!("cg-x64-heap-{}-{name}", std::process::id()));
    write_exe(&path, &lower(&m).unwrap());
    let script = if limit {
        "ulimit -v 65536 && exec \"$0\""
    } else {
        "exec \"$0\""
    };
    let out = spawn(
        std::process::Command::new("sh")
            .args(["-c", script])
            .arg(&path)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped()),
    )
    .wait_with_output()
    .unwrap();
    std::fs::remove_file(&path).unwrap();
    let lines = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| l.parse().unwrap())
        .collect();
    (
        out.status.code(),
        out.status.signal(),
        lines,
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// `grow`'s limit at each element's real maximum capacity (2^31 - 1 bytes; issue #174 item 3,
/// ADR-0045). The interpreter refuses any object past `HEAP_OBJ_SLOTS` (2^22 slots), so on it
/// `try_reserve(max)` fails as `try_reserve(max + 1)` does and a `grow` that compared
/// `need >= max` would pass every interpreted test; the model validation checks the boundary
/// on a small injected `max_cap` instead. Natively the largest buffer is a real `mmap` (never
/// touched, so it costs address space only): `try_reserve(max)` must succeed with exactly
/// that capacity, and `max + 1` must fail.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn try_reserve_at_the_real_maximum_capacity_succeeds() {
    use std::os::unix::process::ExitStatusExt;
    let src = "extern fn output(v: u32);
fn at(n: u32) { var v: Vec<u8> = Vec::new(); match v.try_reserve(n) { Ok(_) => { output(1); } Err(_) => { output(2); } } output(v.capacity()); }
fn at4(n: u32) { var v: Vec<u32> = Vec::new(); match v.try_reserve(n) { Ok(_) => { output(1); } Err(_) => { output(2); } } output(v.capacity()); }
fn at8(n: u32) { var v: Vec<u64> = Vec::new(); match v.try_reserve(n) { Ok(_) => { output(1); } Err(_) => { output(2); } } output(v.capacity()); }
#[entry] fn main() {
    at(2147483647u32); at(2147483648u32);
    at4(536870911); at4(536870912);
    at8(268435455); at8(268435456);
}";
    let m = compile_with(src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let path = std::env::temp_dir().join(format!("cg-x64-maxcap-{}", std::process::id()));
    write_exe(&path, &lower(&m).unwrap());
    let out = spawn(
        std::process::Command::new(&path)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped()),
    )
    .wait_with_output()
    .unwrap();
    std::fs::remove_file(&path).unwrap();
    let lines: Vec<u32> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| l.parse().unwrap())
        .collect();
    assert_eq!(
        (out.status.code(), out.status.signal()),
        (Some(0), None),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        lines,
        [1, 2147483647, 2, 0, 1, 536870911, 2, 0, 1, 268435455, 2, 0],
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// 200 rounds of a 1 MiB block, with or without `heap.free`.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn rounds(free: &str) -> String {
    format!(
        "    %z = const u32 0\n    %n = const u32 200\n    %one = const u32 1\n    br ^l(%z)\n^l(%i: u32):\n    %m = lt %i, %n\n    cond_br %m, ^b(%i), ^e\n^b(%j: u32):\n    %p = heap.alloc [u8; 1048576]\n{free}    %j1 = add.wrap %j, %one\n    br ^l(%j1)\n^e:\n    ret"
    )
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const OOM: &str = "trap: heap allocation failed";
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const BAD_FREE: &str = "trap: heap.free of a pointer not live";

/// Under a 64 MiB address-space limit, 200 freed 1 MiB blocks fit (they are
/// reused) and 200 live ones fail with the allocation-failure trap
/// (RFC-0007 F3), as does one block too big for any address space.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_heap_reuse_and_failure() {
    let ok = run_native("free", &rounds("    heap.free %p\n"), true);
    assert_eq!((ok.0, ok.1), (Some(0), None), "with free: {ok:?}");
    for (name, body, limit) in [
        ("leak", rounds(""), true),
        (
            "huge",
            "    %p = heap.alloc [u8; 1152921504606846976]\n    ret".to_string(),
            false,
        ),
    ] {
        let (code, sig, _, err) = run_native(name, &body, limit);
        assert_eq!((code, sig), (None, Some(4)), "{name}: {err}");
        assert!(err.contains(OOM), "{name}: stderr {err:?}");
    }
}

/// `heap.try_alloc_n` (RFC-0007 F3 `try_*`): under the 64 MiB limit, 1 MiB blocks are taken
/// until `mmap` fails, which gives `false` instead of the trap; a size past any address space
/// gives `false` too, and a plain allocation still works afterwards (a freed block is reused).
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_heap_try_alloc_reports_failure() {
    let body = "    %d = stack.alloc ptr<u8, private>
    %z = const u32 0
    %one = const u32 1
    %mib = const u32 1048576
    %cap = const u32 1000
    br ^l(%z)
^l(%i: u32):
    %ok = heap.try_alloc_n u8, %mib, %d
    cond_br %ok, ^more(%i), ^done(%i)
^more(%j: u32):
    %j1 = add.wrap %j, %one
    %m = lt %j1, %cap
    cond_br %m, ^l(%j1), ^done(%j1)
^done(%n: u32):
    call_extern @output(%n)
    %huge = const u64 1152921504606846976
    %ok2 = heap.try_alloc_n u8, %huge, %d
    %r = zext.u32 %ok2
    call_extern @output(%r)
    %p = load %d
    heap.free %p
    %q = heap.alloc [u8; 1048576]
    call_extern @output(%one)
    ret";
    let (code, sig, out, err) = run_native("try", body, true);
    assert_eq!((code, sig), (Some(0), None), "{err}");
    assert_eq!(out.len(), 3, "{out:?} {err}");
    assert!((10..64).contains(&out[0]), "{out:?}");
    assert_eq!(&out[1..], &[0, 1]);
}

/// First fit skips a free block that is too small and takes a later one:
/// the blocks come back with the values written before they were freed
/// (native only: the interpreter rejects reading freed memory).
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_heap_first_fit_reuses_blocks() {
    // Index 2: a free block keeps its free-list link in its first 8 bytes.
    let body = "    %z = const u32 2
    %small = heap.alloc [u32; 4]
    %big = heap.alloc [u32; 64]
    %s0 = elem.addr %small, %z
    %b0 = elem.addr %big, %z
    %v1 = const u32 111
    %v2 = const u32 222
    store %s0, %v1
    store %b0, %v2
    heap.free %big
    heap.free %small
    %c = heap.alloc [u32; 64]
    %c0 = elem.addr %c, %z
    %w1 = load %c0
    call_extern @output(%w1)
    %d = heap.alloc [u32; 4]
    %d0 = elem.addr %d, %z
    %w2 = load %d0
    call_extern @output(%w2)
    ret";
    let (code, _, out, err) = run_native("firstfit", body, false);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(out, vec![222, 111]);
}

/// `heap.free` traps on a double free, an interior pointer and a stack pointer.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_heap_bad_free_traps() {
    for (name, body) in [
        (
            "double",
            "    %p = heap.alloc u64\n    heap.free %p\n    heap.free %p\n    ret",
        ),
        (
            "interior",
            "    %p = heap.alloc [u64; 4]\n    %i = const u32 1\n    %q = elem.addr %p, %i\n    heap.free %q\n    ret",
        ),
        (
            "stack",
            "    %p = stack.alloc [u64; 4]\n    heap.free %p\n    ret",
        ),
    ] {
        let (code, sig, _, err) = run_native(name, body, false);
        assert_eq!((code, sig), (None, Some(4)), "{name}: {err}");
        assert!(err.contains(BAD_FREE), "{name}: stderr {err:?}");
    }
    // A valid free in between still works.
    let (code, _, _, err) = run_native(
        "valid",
        "    %p = heap.alloc u64\n    %q = heap.alloc u64\n    heap.free %p\n    heap.free %q\n    ret",
        false,
    );
    assert_eq!(code, Some(0), "{err}");
}

/// `large_frame.oir` with 9 nested 1 MiB frames needs more than the usual
/// soft 8 MiB stack limit: the program raises the soft limit to the hard one
/// at start. Under a hard 8 MiB limit it runs out of stack and dies by
/// SIGSEGV on the guard (big frames are probed page by page).
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_stack_limit_is_raised_and_enforced() {
    use std::os::unix::process::ExitStatusExt;
    let src = std::fs::read_to_string(root().join("cg-x64/tests/oracle/large_frame.oir")).unwrap();
    let m = onuri_interp::parse::parse(&src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let path = std::env::temp_dir().join(format!("cg-x64-stack-{}", std::process::id()));
    write_exe(&path, &lower(&m).unwrap());
    let run = |script: &str| {
        spawn(
            std::process::Command::new("sh")
                .args(["-c", script])
                .arg(&path)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped()),
        )
        .wait_with_output()
        .unwrap()
    };
    // Soft 8 MiB; skipped (exit 99) when the hard limit is below 16 MiB.
    let soft = run(
        "h=$(ulimit -H -s); [ \"$h\" = unlimited ] || [ \"$h\" -ge 16384 ] || exit 99; \
         ulimit -S -s 8192 && exec \"$0\" 8",
    );
    if soft.status.code() != Some(99) {
        assert_eq!(soft.status.code(), Some(0), "soft limit: {soft:?}");
        assert_eq!(String::from_utf8_lossy(&soft.stdout), "36036\n131070\n");
    }
    let hard = run("ulimit -s 8192 && exec \"$0\" 8");
    assert_eq!(hard.status.signal(), Some(11), "hard limit: {hard:?}");
    std::fs::remove_file(&path).unwrap();
}

/// RFC-0008: a package of several modules (interp/tests/modules/calc) lowers to one image;
/// its exported function keeps its symbol in the ELF symbol table.
#[test]
fn package_keeps_exported_symbols() {
    let dir = root().join("interp/tests/modules/calc");
    let p = onuri_interp::front::modules::compile_dir(&dir, Candidate::A)
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
    let elf = lower(&p.module).unwrap();
    let syms = cg_x64::elf::symbols(&elf);
    assert_eq!(syms.len(), 1, "{syms:?}");
    assert_eq!(syms[0].0, "onuri_mix");
}

/// `ir::prune` (RFC-0012 §4.9) runs before lowering: an item no root reaches is not in the
/// image. The unused `heap.alloc` links no allocator and the unused `@input` no routine; the
/// declaration of `@input` decides no runtime mode, so the image is byte-identical to the one
/// built without the dead items. (Declarations that pick a runtime mode: net.rs,
/// `prune_keeps_the_async_mode_of_the_declared_externs`.)
#[test]
fn unreached_items_are_not_in_the_image() {
    let used = "onuri.ir 0\nextern fn @output(u32) -> unit\nglobal @g: u32 = 5\n\
        entry\nfn @main() -> unit {\n^entry:\n  %p = global.addr @g\n  %v = load %p\n\
          call_extern @output(%v)\n  ret\n}\n";
    let unused = "extern fn @input(u32) -> u32\nglobal @big: [u32; 300] = 7\n\
        rodata @s: [u8; 3] = b\"abc\"\n\
        fn @dead() -> u32 {\n^entry:\n  %p = global.addr @big\n  %q = global.addr @s\n\
          %h = heap.alloc u32\n  %i = const u32 0\n  %c = call_extern @input(%i)\n  ret %c\n}\n";
    let with = onuri_interp::parse::parse(&format!("{used}{unused}")).unwrap();
    let without = onuri_interp::parse::parse(used).unwrap();
    onuri_interp::check::check(&with).unwrap();
    let (a, b) = (lower(&with).unwrap(), lower(&without).unwrap());
    assert_eq!(a, b);
    // With `@dead` reached, the allocator and the input routine are linked.
    let all_used = format!(
        "onuri.ir 0\nextern fn @output(u32) -> unit\n{unused}entry\nfn @main() -> unit {{\n^entry:\n  %c = call @dead()\n  ret\n}}\n"
    );
    let big = lower(&onuri_interp::parse::parse(&all_used).unwrap()).unwrap();
    assert!(big.len() > a.len(), "{} vs {}", big.len(), a.len());
}

/// The same package run natively matches the interpreter on every case of its root file.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn package_matches_the_interpreter_natively() {
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;

    let dir = root().join("interp/tests/modules/calc");
    let p = onuri_interp::front::modules::compile_dir(&dir, Candidate::A)
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
    let path = std::env::temp_dir().join(format!("cg-x64-package-{}", std::process::id()));
    write_exe(&path, &lower(&p.module).unwrap());
    let cases = cases_of(&std::fs::read_to_string(dir.join("main.onu")).unwrap());
    assert!(cases.len() >= 4);
    for c in &cases {
        let (want_out, want_end, _) = interp(&p.module, c);
        assert_eq!(want_end, End::Ok);
        let out = spawn(
            Command::new(&path)
                .args(c.iter().map(u32::to_string))
                .stdout(std::process::Stdio::piped()),
        )
        .wait_with_output()
        .unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{c:?}: {:?}",
            out.status.signal()
        );
        let got: Vec<u32> = String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(|l| l.parse().unwrap())
            .collect();
        assert_eq!(got, want_out, "{c:?}");
    }
    std::fs::remove_file(&path).unwrap();
}

/// RFC-0011's function-pointer IR, one use each (RFC-0011 section 8, core step 7).
const FNPTR_USES: [(&str, &str); 5] = [
    ("func.addr", "    %p = func.addr @g\n    ret"),
    (
        "call_indirect",
        "    %s = stack.alloc fnptr<() -> unit>\n    %q = load %s\n    call_indirect %q()\n    ret",
    ),
    (
        "fnptr.null",
        "    %p = fnptr.null fnptr<() -> unit>\n    ret",
    ),
    ("fnptr", "    %p = stack.alloc fnptr<() -> unit>\n    ret"),
    ("fnptr", "    ret"),
];

/// RFC-0011 section 4.2: server is in maintenance, so cg-x64 rejects every function pointer
/// form with a structured `unsupported_target` error naming it, and never miscompiles one.
#[test]
fn function_pointers_are_unsupported_target() {
    for (inst, body) in FNPTR_USES {
        let g = if body == "    ret" {
            "fn @g(%f: fnptr<() -> unit>) -> unit {\n^entry:\n    ret\n}\n"
        } else {
            "fn @g() -> unit {\n^entry:\n    ret\n}\n"
        };
        let src = format!("onuri.ir 0\n{g}entry\nfn @main() -> unit {{\n^entry:\n{body}\n}}\n");
        let m = onuri_interp::parse::parse(&src).unwrap_or_else(|d| panic!("{}", d.to_json()));
        let e = lower(&m).expect_err(&src);
        assert!(e.starts_with("{\"error\": \"unsupported_target\""), "{e}");
        assert!(e.contains(&format!("\"inst\": \"{inst}\"")), "{inst}: {e}");
    }
}

/// RFC-0011 sections 4.10 and 7: an `import("lib", "sym")` extern is `unsupported_target` on
/// cg-x64, whose images are static executables, also when no code calls it (the declarations
/// are read from the module as written); the same program without the attribute lowers.
#[test]
fn imports_are_unsupported_target() {
    for body in [
        "    %v = const u32 1\n    call_extern @output(%v)\n    ret",
        "    ret",
    ] {
        let src = |attr: &str| {
            format!(
                "onuri.ir 0\n{attr}extern fn @output(u32) -> unit\nentry\nfn @main() -> unit {{\n^entry:\n{body}\n}}\n"
            )
        };
        let m = onuri_interp::parse::parse(&src("import(\"libc.so\", \"output\")\n"))
            .unwrap_or_else(|d| panic!("{}", d.to_json()));
        let e = lower(&m).expect_err("an import");
        assert!(e.starts_with("{\"error\": \"unsupported_target\""), "{e}");
        assert!(
            e.contains("\"inst\": \"import\"") && e.contains("@output"),
            "{e}"
        );
        let m = onuri_interp::parse::parse(&src("")).unwrap();
        lower(&m).unwrap_or_else(|e| panic!("{e}"));
    }
}

#[path = "../../cg-a64/tests/fnptr_src_corpus/mod.rs"]
mod fnptr_src_corpus;

/// RFC-0011 section 8 core step 7: the source programs that use function pointers and
/// `#[layout(c)]` structs (core steps 1-2) are `unsupported_target` here, never miscompiled.
#[test]
fn function_pointer_programs_from_source_are_unsupported_target() {
    for (name, src, _, _) in fnptr_src_corpus::programs() {
        let m = onuri_interp::front::compile_with(src, onuri_interp::front::Candidate::A)
            .unwrap_or_else(|d| panic!("{name}: {}", d.to_json()));
        let e = cg_x64::lower::lower(&m).expect_err(name);
        assert!(e.contains("unsupported_target"), "{name}: {e}");
    }
}

/// #168: a function and an extern of the same name (a source `fn rand_seed` next to the `Map`
/// seed import). `call_extern` takes the extern's type (`u64`) and `call` the function's
/// (`u32`); the backend used to type both from the function and refused the `u64` store.
const SAME_NAME: &str = "onuri.ir 0
extern fn @output(u32) -> unit
extern fn @rand_seed() -> u64
fn @rand_seed(%x: u32) -> u32 {
^entry:
    %one = const u32 1
    %r = add.wrap %x, %one
    ret %r
}
entry
fn @main() -> unit {
^entry:
    %p = stack.alloc u64
    %q = stack.alloc u32
    %s = call_extern @rand_seed()
    store %p, %s
    %t = load %p
    %d = sub.wrap %t, %s
    %d32 = trunc.u32 %d
    call_extern @output(%d32)
    %six = const u32 6
    %l = call @rand_seed(%six)
    store %q, %l
    %v = load %q
    call_extern @output(%v)
    ret
}
";

#[test]
fn a_function_and_an_extern_may_share_a_name() {
    let m = onuri_interp::parse::parse(SAME_NAME).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let elf = lower(&m).unwrap_or_else(|e| panic!("{e}"));
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        let path = std::env::temp_dir().join(format!("cg-x64-same-name-{}", std::process::id()));
        write_exe(&path, &elf);
        let out = spawn(
            std::process::Command::new(&path)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped()),
        )
        .wait_with_output()
        .unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "0\n7\n");
    }
    let _ = elf;
}
