//! RFC-0012 items 1 and 2 (ADR-0012 step 4): `const` items and array list literals.
//! Conformance programs of RFC-0012 section 7 (item 1, item 2, and the review additions for
//! them: §10.4 finding 7 and 8, §10.5 B4, §10.6 and §10.7), plus typed `rodata` (section 5),
//! and step 5: an immutable `global` is an error whose fix is the `const`.

use onuri_interp::Diag;
use onuri_interp::check::check;
use onuri_interp::front::modules::compile_package;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{Machine, Outcome, Val};
use onuri_interp::ir::{Lit, Module, Op, Ty};

fn compile(src: &str) -> Result<Module, Diag> {
    compile_with(src, Candidate::A)
}

fn ret_val(src: &str) -> Val {
    let m = compile(src).unwrap_or_else(|d| panic!("{}\n{src}", d.to_json()));
    check(&m).unwrap_or_else(|ds| panic!("{}", ds[0].to_json()));
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    match vm.run_entry() {
        Ok(Outcome::Returned(v)) => v,
        o => panic!("{o:?}\n{src}"),
    }
}

fn run(src: &str) -> u64 {
    match ret_val(src) {
        Val::Int { v, .. } => v,
        Val::Bool(b) => b as u64,
        v => panic!("{v:?}"),
    }
}

fn trap(src: &str) -> String {
    let m = compile(src).unwrap_or_else(|d| panic!("{}\n{src}", d.to_json()));
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    match vm.run_entry() {
        Err(d) => d.msg,
        o => panic!("ran to {o:?}, but must trap:\n{src}"),
    }
}

fn reject(src: &str) -> Diag {
    match compile(src) {
        Ok(_) => panic!("compiled, but must fail:\n{src}"),
        Err(d) => d,
    }
}

fn extra<'d>(d: &'d Diag, k: &str) -> Option<&'d str> {
    d.extra
        .iter()
        .find(|(x, _)| *x == k)
        .map(|(_, v)| v.as_str())
}

/// The error is `"rule": "const_of_views"` (RFC-0012 4.1, B4) with the index fix.
fn const_of_views(src: &str) {
    let d = reject(src);
    assert_eq!(
        extra(&d, "rule"),
        Some("const_of_views"),
        "{}\n{src}",
        d.to_json()
    );
    assert!(
        extra(&d, "fix").is_some_and(|f| f.contains("index it")),
        "{}",
        d.to_json()
    );
}

// ---- item 1: `const` ----

#[test]
fn scalar_struct_enum_and_text_consts_fold_into_each_use() {
    let src = "
struct Point { x: u32, y: u32 }
enum Mode { Off, On(u32) }
const N: u32 = 16;
const M: u32 = N * 2 + 1;
const NEG: i8 = -128;
const ON: bool = M > N && !false;
const ORIGIN: Point = Point { x: 3, y: M };
const MODE: Mode = Mode::On(N);
const HI: &str = \"hi!\";
const K: u32 = match MODE { Mode::Off => 0, Mode::On(v) => v + 1 };
fn len(s: &str) -> u32 { return s.byte_len(); }
fn y(p: Point) -> u32 { return p.y; }
#[entry] fn main() -> u32 {
    let p = ORIGIN;
    let m = match MODE { Mode::Off => 0u32, Mode::On(v) => v };
    var t = 0u32;
    if ON { t = 1; }
    return M + p.x + ORIGIN.y + y(ORIGIN) + m + len(HI) + K + (NEG as i32 + 128) as u32 + t;
}";
    assert_eq!(run(src), 33 + 3 + 33 + 33 + 16 + 3 + 17 + 1);
    // A scalar, struct or enum const is a value folded into each use: no global holds it.
    let m = compile(src).unwrap();
    let names: Vec<&str> = m.globals.iter().map(|g| g.name.as_str()).collect();
    assert!(
        names.iter().all(|n| n.starts_with("@str.")),
        "only text literals: {names:?}"
    );
}

#[test]
fn a_trap_during_const_evaluation_is_a_compile_error_naming_the_operation() {
    for (src, op, why) in [
        ("const X: u8 = 200 + 100;", "`+`", "integer overflow"),
        ("const X: u8 = 16 * 16;", "`*`", "integer overflow"),
        ("const X: u32 = 1 - 2;", "`-`", "integer overflow"),
        (
            "const A: i32 = -2147483648; const X: i32 = -A;",
            "`-`",
            "integer overflow",
        ),
        (
            "const A: i8 = -128; const X: i8 = A / -1;",
            "`/`",
            "integer overflow",
        ),
        (
            "const Z: u32 = 0; const X: u32 = 7 / Z;",
            "`/`",
            "division by zero",
        ),
        ("const X: u32 = 7 % 0;", "`%`", "division by zero"),
        ("const X: u32 = 1 << 32;", "`<<`", "not less than the width"),
        ("const X: u8 = 300.0 as u8;", "`as u8`", "does not fit"),
        (
            "const T: [u8; 2] = [1, 2]; const X: u8 = T[2];",
            "index",
            "out of bounds",
        ),
    ] {
        let d = reject(&format!("{src}\n#[entry] fn main() {{ }}"));
        assert!(d.msg.contains(op), "{src}: {}", d.to_json());
        assert!(d.msg.contains(why), "{src}: {}", d.to_json());
        assert!(
            extra(&d, "operation").is_some(),
            "{src}: names the operation: {}",
            d.to_json()
        );
    }
    // Wrapping operators wrap at compile time as at run time.
    assert_eq!(
        run("const X: u8 = 200 +% 100; #[entry] fn main() -> u8 { return X; }"),
        44
    );
}

#[test]
fn a_const_cycle_names_every_const_in_it() {
    let d = reject(
        "const A: u32 = B + 1;\nconst B: u32 = C;\nconst C: u32 = A * 2;\nconst D: u32 = 1;\n#[entry] fn main() { }",
    );
    assert!(d.msg.contains("const cycle"), "{}", d.to_json());
    let cycle = extra(&d, "cycle").unwrap();
    for n in ["A", "B", "C"] {
        assert!(cycle.contains(n), "{}", d.to_json());
        assert!(d.msg.contains(&format!("`{n}`")), "{}", d.to_json());
    }
    assert!(!cycle.contains('D'));
    // A const that names itself.
    let d = reject("const A: u32 = A;\n#[entry] fn main() { }");
    assert_eq!(extra(&d, "cycle"), Some("A"));
    // A length that depends on the const it sizes.
    let d =
        reject("const T: [u8; N] = [0; N];\nconst N: u32 = T[0] as u32;\n#[entry] fn main() { }");
    assert!(d.msg.contains("const cycle"), "{}", d.to_json());
}

#[test]
fn a_u32_const_is_a_length_and_a_capacity() {
    let src = "
const N: u32 = 4;
const HALF: u32 = N / 2;
struct Row { cells: [u16; N] }
global var hist: [u32; N] = [0u32; N];
global var q: FixedVec<u32, N> = FixedVec::new();
fn sum(a: &[u32; N]) -> u32 { var t = 0u32; for i in 0..N { t = t + a[i]; } return t; }
#[tasks(HALF)] async fn t(k: u32) { hist[k] = k + 1; }
#[entry] fn main() -> u32 {
    var buf: [u8; N] = [7u8; N];
    buf[N - 1] = 1;
    let row = Row { cells: [9u16; N] };
    var name: FixedString<N> = FixedString::new();
    let _ = name.push_str(\"abcdef\");
    var r: Ring<u32, N> = Ring::new();
    let _ = r.push(5);
    var local: FixedVec<u8, HALF> = FixedVec::new();
    let _ = local.push(1);
    let _ = local.push(2);
    let full = local.push(3);
    t::start(0, 1u32);
    t::start(1, 2u32);
    let _ = t::poll(0, Waker { slot: 0, gen: 1 });
    let _ = t::poll(1, Waker { slot: 1, gen: 1 });
    critical { let _ = q.push(3); }
    var a = [1u32; N];
    a[0] = 10;
    var extra = 0u32;
    match full { Ok(()) => {} Err(x) => { extra = x as u32; } }
    return buf[3] as u32 + buf[0] as u32 + row.cells[N - 1] as u32 + name.byte_len()
        + local.len() + extra + hist[1] + hist[2] + sum(&a) + r.len();
}";
    // 1 + 7 + 9 + 0 (does not fit 4) + 2 + 3 + 2 + 3 + 13 + 1
    assert_eq!(run(src), 41);
}

#[test]
fn a_length_names_a_u32_const_that_fits_32_bit_sizes() {
    let d = reject("const N: i32 = 4;\n#[entry] fn main() { var a: [u8; N] = [0u8; N]; }");
    assert!(d.msg.contains("`i32` const"), "{}", d.to_json());
    let d = reject("#[entry] fn main() { var a: [u8; M] = [0u8; 4]; }");
    assert!(d.msg.contains("`M` is not a const"), "{}", d.to_json());
    // RFC-0012 4.1: an object sized by a const fits the targets' 32-bit sizes.
    let d = reject(
        "const N: u32 = 0x40000000;\nglobal var big: [u64; N] = [0u64; N];\n#[entry] fn main() { }",
    );
    assert!(d.msg.contains("2^31"), "{}", d.to_json());
    let d = reject(
        "const N: u32 = 0x20000000;\nstruct S { a: u64, b: u64 }\nfn f(x: &[S; N]) { }\n#[entry] fn main() { }",
    );
    assert!(d.msg.contains("2^31"), "{}", d.to_json());
}

#[test]
fn array_consts_are_typed_naturally_aligned_rodata() {
    let src = "
const OPS: [u16; 3] = [0x4000, 0x4300, 0x4040];
const GRID: [[i8; 2]; 2] = [[-1, 2], [3, -128]];
const BITS: [bool; 2] = [true, false];
const SAME: [u16; 3] = [0x4000, 0x4300, 0x4040];
fn total(xs: &[u16]) -> u32 { var t = 0u32; for x in xs { t = t + x as u32; } return t; }
#[entry] fn main() -> u32 {
    var t = 0u32;
    for x in &OPS { t = t + x as u32; }
    let i = 1u32;
    if BITS[0] { t = t + 1; }
    return t + total(&OPS[1..3]) + OPS[i] as u32 + (GRID[1][1] as i32 + 200) as u32 + SAME[2] as u32;
}";
    assert_eq!(
        run(src),
        (0x4000 + 0x4300 + 0x4040) + 1 + (0x4300 + 0x4040) + 0x4300 + 72 + 0x4040
    );
    let m = compile(src).unwrap();
    let ops = m
        .globals
        .iter()
        .find(|g| g.name == "@OPS")
        .expect("one rodata object");
    assert!(ops.is_rodata());
    assert_eq!(
        ops.ty,
        Ty::Array(
            Box::new(Ty::Int {
                signed: false,
                bits: 16
            }),
            3
        )
    );
    assert_eq!(
        ops.elems.as_deref(),
        Some(&[Lit::Int(0x4000), Lit::Int(0x4300), Lit::Int(0x4040)][..])
    );
    assert_eq!(
        ops.rodata_le().unwrap(),
        [0x00, 0x40, 0x00, 0x43, 0x40, 0x40]
    );
    assert_eq!(ops.rodata_align(), 2);
    let grid = m.globals.iter().find(|g| g.name == "@GRID").unwrap();
    assert_eq!(grid.elems.as_ref().unwrap().len(), 4);
    assert_eq!(grid.rodata_le().unwrap(), [0xFF, 2, 3, 0x80]);
    // An unused const table is not in the program (`ir::prune`, run by every consumer).
    let unused = compile("const T: [u32; 2] = [1, 2];\n#[entry] fn main() { }").unwrap();
    let kept = onuri_interp::ir::prune(&unused, &[]).unwrap();
    assert!(kept.globals.is_empty());
}

#[test]
fn reading_a_const_table_is_not_shared_state() {
    // An interrupt handler and main both read a const table: read-only data is no race (E8).
    let src = "
const T: [u32; 2] = [5, 6];
global var seen: Atomic<u32> = 0;
#[handler(interrupt(1))] fn irq() { seen.store(T[1]); }
#[entry] fn main() -> u32 { return T[0] + seen.load(); }";
    let m = compile(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    check(&m).unwrap_or_else(|ds| panic!("{}", ds[0].to_json()));
}

#[test]
fn typed_rodata_in_ir_text() {
    let src = "onuri.ir 0
rodata @t: [u16; 3] = [1, 2, 0xFFFF]
rodata @f: [f32; 2] = [0.5, -1.25]
entry
fn @main() -> u32 {
^entry:
    %p = global.addr @t
    %i = const u32 2
    %e = elem.addr %p, %i
    %v = load %e
    %w = zext.u32 %v
    ret %w
}
";
    let m = onuri_interp::parse::parse(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    assert!(matches!(
        vm.run_entry().unwrap(),
        Outcome::Returned(Val::Int { v: 0xFFFF, .. })
    ));
    assert_eq!(
        m.globals[1].rodata_le().unwrap(),
        [0, 0, 0, 0x3F, 0, 0, 0xA0, 0xBF]
    );
    // A store into typed rodata is a verifier error, like one into text.
    let store = src.replace(
        "    %w = zext.u32 %v\n",
        "    %z = const u16 0\n    store %e, %z\n    %w = zext.u32 %v\n",
    );
    let e = onuri_interp::check::verify(&onuri_interp::parse::parse(&store).unwrap()).unwrap_err();
    assert!(e[0].msg.contains("rodata"), "{}", e[0].to_json());
    // One literal of the element type per element.
    for bad in [
        "rodata @t: [u16; 3] = [1, 2]",
        "rodata @t: [u8; 2] = [1, 256]",
        "rodata @t: [bool; 1] = [1]",
    ] {
        let m = onuri_interp::parse::parse(&format!(
            "onuri.ir 0\n{bad}\nentry\nfn @main() -> unit {{\n^entry:\n    ret\n}}\n"
        ))
        .unwrap();
        let e = onuri_interp::check::verify(&m).unwrap_err();
        assert!(
            e[0].msg.contains("typed rodata"),
            "{bad}: {}",
            e[0].to_json()
        );
    }
}

#[test]
fn const_table_views_live_across_await() {
    // `&OPS[1..3]` is a view of read-only static data, like a text literal (a2).
    let src = "
const OPS: [u16; 4] = [1, 20, 300, 4000];
const NAMES: [&str; 2] = [\"ab\", \"cde\"];
global var out: u32 = 0u32;
global var tk: u32 = 0u32;
fn one(w: Waker) -> Option<u32> { tk = tk + 1u32; if tk % 2u32 == 1u32 { return None; } return Some(1u32); }
fn sum(xs: &[u16]) -> u32 { var t = 0u32; for x in xs { t = t + x as u32; } return t; }
#[tasks(1)] async fn t(k: u32) {
    let v = &OPS[1..3];
    let s = NAMES[k];
    let x = await one();
    let y = await one();
    out = sum(v) + s.byte_len() * 10000u32 + x + y;
}
#[entry] fn main() -> u32 { t::start(0, 1u32); var d = false; while !d { d = t::poll(0, Waker { slot: 0, gen: 1 }); } return out; }";
    assert_eq!(run(src), 320 + 30000 + 2);
}

#[test]
fn a_const_holds_no_code_address() {
    let d = reject("fn f() { }\nconst F: fn() = f;\n#[entry] fn main() { }");
    assert!(d.msg.contains("function pointer"), "{}", d.to_json());
    let d = reject(
        "#[export(\"cb\")] pub fn cb() { }\nconst A: u64 = export_addr(cb);\n#[entry] fn main() { }",
    );
    assert!(d.msg.contains("calls no function"), "{}", d.to_json());
    let d = reject("fn f() -> u32 { return 1; }\nconst A: u32 = f();\n#[entry] fn main() { }");
    assert!(d.msg.contains("calls no function"), "{}", d.to_json());
}

#[test]
fn a_const_is_a_value_not_a_place() {
    let pre = "const N: u32 = 3;\nconst T: [u32; 2] = [1, 2];\nstruct P { x: u32 }\nconst O: P = P { x: 1 };\nfn bump(x: &mut u32) { *x = *x + 1; }\nfn fill(a: &mut [u32; 2]) { a[0] = 0; }\n";
    for body in [
        "bump(&mut N);",
        "fill(&mut T);",
        "bump(&mut T[0]);",
        "let r = &mut O;",
        "N = 4;",
        "T[1] = 5;",
        "O.x = 2;",
        "N += 1;",
    ] {
        let d = reject(&format!("{pre}#[entry] fn main() {{ {body} }}"));
        assert!(
            d.msg.contains("a const is a value, not a place"),
            "{body}: {}",
            d.to_json()
        );
    }
    // `&N` of a scalar or struct const borrows a temporary copy (RFC-0012 4.5, step 6).
    assert_eq!(
        run(&format!(
            "{pre}fn get(x: &u32) -> u32 {{ return *x; }}\nfn gx(p: &P) -> u32 {{ return p.x; }}\n#[entry] fn main() -> u32 {{ let r = &N; let s = &O; return get(&N) * 100 + *r * 10 + gx(&O) + s.x; }}"
        )),
        332
    );
    // A local of the const's name hides it, as any local hides an item.
    assert_eq!(
        run(
            "const N: u32 = 3;\n#[entry] fn main() -> u32 { let a = N; let N = 10u32; return a + N; }"
        ),
        13
    );
}

#[test]
fn float_consts_fold_bit_exactly() {
    let f32_of = |src: &str| match ret_val(src) {
        Val::Float { v, bits: 32 } => (v as f32).to_bits(),
        v => panic!("{v:?}"),
    };
    let f64_of = |src: &str| match ret_val(src) {
        Val::Float { v, bits: 64 } => v.to_bits(),
        v => panic!("{v:?}"),
    };
    assert_eq!(
        f32_of("const X: f32 = 0.1 + 0.2;\n#[entry] fn main() -> f32 { return X; }"),
        (0.1f32 + 0.2f32).to_bits()
    );
    assert_eq!(
        f64_of("const X: f64 = 0.1 + 0.2;\n#[entry] fn main() -> f64 { return X; }"),
        (0.1f64 + 0.2f64).to_bits()
    );
    assert_eq!(
        f32_of("const X: f32 = 1.0 / 3.0;\n#[entry] fn main() -> f32 { return X; }"),
        (1.0f32 / 3.0f32).to_bits()
    );
    assert_eq!(
        f64_of(
            "const A: f64 = 0.1;\nconst X: f64 = A * A * 3.0 - 0.7;\n#[entry] fn main() -> f64 { return X; }"
        ),
        (0.1f64 * 0.1 * 3.0 - 0.7).to_bits()
    );
    // The folded value equals the run-time value of the same expression.
    let src = "const X: f32 = 0.7 * 0.3 + 0.1;\n#[entry] fn main() -> bool { let a = 0.7f32; let b = 0.3f32; return a * b + 0.1 == X; }";
    assert_eq!(run(src), 1);
    // A float table stores the bits of each element.
    let m = compile("const T: [f32; 2] = [0.1, -2.5];\n#[entry] fn main() -> f32 { return T[0]; }")
        .unwrap();
    let t = &m.globals.iter().find(|g| g.name == "@T").unwrap();
    let le = t.rodata_le().unwrap();
    assert_eq!(le[..4], 0.1f32.to_bits().to_le_bytes());
    assert_eq!(le[4..], (-2.5f32).to_bits().to_le_bytes());
}

#[test]
fn a_table_of_text_is_read_only_by_index() {
    let names = "const NAMES: [&str; 3] = [\"zero\", \"\", \"한글\"];\n";
    let src = format!(
        "{names}fn len(s: &str) -> u32 {{ return s.byte_len(); }}
#[entry] fn main() -> u32 {{
    var t = 0u32;
    for i in 0..3u32 {{ t = t * 100u32 + len(NAMES[i]); }}
    let s = NAMES[2];
    if s == \"한글\" && NAMES[0] == \"zero\" {{ t = t + 1u32; }}
    return t + s.count_scalars() * 1000000u32;
}}"
    );
    assert_eq!(run(&src), 40007 + 2000000);
    // One blob plus a table of offsets and lengths: no load-time relocation (A6).
    let m = compile(&src).unwrap();
    let blob = m.globals.iter().find(|g| g.name == "@NAMES.text").unwrap();
    assert_eq!(blob.bytes.as_deref(), Some("zero한글".as_bytes()));
    let offs = m.globals.iter().find(|g| g.name == "@NAMES").unwrap();
    assert_eq!(
        offs.elems.as_deref(),
        Some(
            &[
                Lit::Int(0),
                Lit::Int(4),
                Lit::Int(4),
                Lit::Int(0),
                Lit::Int(4),
                Lit::Int(6)
            ][..]
        )
    );
    // An index past the end traps, like any index.
    let src = format!(
        "{names}#[entry] fn main() -> u32 {{ let i = 3u32; let s = NAMES[i]; return s.byte_len(); }}"
    );
    assert!(trap(&src).contains("bounds"), "{}", trap(&src));
    // B4: no view of the table, no whole use of it.
    let f = "fn f(a: &[&str]) { }\nfn g(s: &str) -> u32 { return s.byte_len(); }\n";
    for body in [
        "let a = &NAMES;",
        "let a = &NAMES[0..2];",
        "let p = unsafe { NAMES.as_ptr() };",
        "for s in &NAMES { let _ = g(s); }",
        "let a = NAMES;",
        "f(NAMES);",
        "let n = NAMES.len();",
    ] {
        const_of_views(&format!("{names}{f}#[entry] fn main() {{ {body} }}"));
    }
    const_of_views(&format!(
        "{names}fn h() -> [&str; 3] {{ return NAMES; }}\n#[entry] fn main() {{ }}"
    ));
    // `[&str; N]` is only the type of a const; `["a", "b"]` only its initializer.
    const_of_views("#[entry] fn main() { let x: [&str; 2] = [\"a\", \"b\"]; }");
    const_of_views("#[entry] fn main() { let x = [\"a\", \"b\"]; }");
    const_of_views("fn f(x: [&str; 2]) { }\n#[entry] fn main() { }");
    const_of_views("struct S { t: [&str; 2] }\n#[entry] fn main() { }");
    // A const holds `&str` only as itself or as the elements of an array.
    const_of_views(
        "struct S { t: u32 }\nconst X: [[&str; 1]; 1] = [[\"a\"]];\n#[entry] fn main() { }",
    );
}

#[test]
fn a_const_holds_plain_data_only() {
    for (src, why) in [
        ("const V: Vec<u32> = Vec::new();", "collection"),
        ("const V: FixedVec<u32, 4> = FixedVec::new();", "collection"),
        (
            "resource struct R { a: u32 }\nconst V: R = R { a: 1 };",
            "owns a resource",
        ),
        ("const V: *u8 = 0;", "raw pointer"),
        ("const V: Atomic<u32> = 0;", "Atomic"),
        (
            "global var G: u32 = 1;\nconst V: u32 = G;",
            "`G` is not a const",
        ),
        ("const V: Option<u32> = Some(1);", "Option"),
        (
            "struct P { x: u32 }\nconst V: [P; 2] = [P { x: 1 }, P { x: 2 }];",
            "scalars",
        ),
        ("const V: u32 = \"ab\".byte_len();", "is a call"),
        ("const V: u32 = 1u8;", "u8"),
    ] {
        let d = reject(&format!("{src}\n#[entry] fn main() {{ }}"));
        assert!(d.msg.contains(why), "{src}: {}", d.to_json());
    }
}

// ---- item 2: array list literals ----

#[test]
fn list_literals_of_every_element_type() {
    let src = "
struct P { a: u8, b: u64 }
enum E { A, B(u16) }
fn sum3(a: [u32; 3]) -> u32 { return a[0] + a[1] + a[2]; }
fn pick(e: E) -> u32 { match e { E::A => { return 1; } E::B(x) => { return x as u32; } } }
struct H { xs: [i16; 2], n: u32 }
#[entry] fn main() -> u32 {
    let u8s = [1u8, 2, 255];
    let u16s: [u16; 2] = [0xFFFF, 1];
    let u64s = [1u64 << 40, 3];
    let i8s: [i8; 2] = [-128, 127];
    let i32s = [-5, 7];
    let i64s = [-(1i64 << 40), 1];
    let bs = [true, false];
    let fs = [0.5f32, 1.25];
    let ds: [f64; 2] = [0.25, 1.0];
    let ps = [P { a: 1, b: 1u64 << 33 }, P { a: 2, b: 5 }];
    let es = [E::A, E::B(40)];
    let nested: [[u32; 2]; 2] = [[1, 2], [3, 4]];
    let h = H { xs: [-3, 4], n: 9 };
    var t = u8s[2] as u32 + u16s[0] as u32 + (u64s[0] >> 40) as u32 + (i8s[0] as i32 + 128) as u32;
    t = t + (i32s[1] + i32s[0]) as u32 + ((i64s[0] >> 40) + 2) as u32 + (fs[1] * 4.0) as u32 + (ds[0] * 8.0) as u32;
    if bs[0] && !bs[1] { t = t + 1000; }
    t = t + (ps[0].b >> 33) as u32 + ps[1].a as u32 + pick(es[0]) + pick(es[1]) + nested[1][0];
    t = t + (h.xs[0] + h.xs[1]) as u32 + h.n + sum3([4, 5, 6]);
    return t;
}";
    let want = 255 + 0xFFFF + 1 + 2 + 1 + 5 + 2 + 1000 + 1 + 2 + 1 + 40 + 3 + 1 + 9 + 15;
    assert_eq!(run(src), want);
}

#[test]
fn list_literal_rules() {
    let d = reject("#[entry] fn main() { let a: [u8; 2] = []; }");
    assert!(d.msg.contains("at least one element"), "{}", d.to_json());
    let d = reject("#[entry] fn main() { let a = [1u8, 2u16]; }");
    assert!(d.msg.contains("expected"), "{}", d.to_json());
    let d = reject("#[entry] fn main() { let a: [u8; 3] = [1, 2]; }");
    assert!(d.msg.contains("3 elements, found 2"), "{}", d.to_json());
    let d = reject("#[entry] fn main() { let a: u32 = [1, 2]; }");
    assert!(d.msg.contains("array literal"), "{}", d.to_json());
    // A `global` starts from one literal (IR v0): a table that never changes is a `const`.
    let d = reject("global var g: [u8; 3] = [1, 2, 3];\n#[entry] fn main() { }");
    assert!(d.msg.contains("const"), "{}", d.to_json());
    // No reference or view elements (B4), and no resources in arrays (v0).
    let d = reject("#[entry] fn main() { let x = 1u32; let a = [&x, &x]; }");
    assert!(d.msg.contains("reference"), "{}", d.to_json());
    let d = reject(
        "#[drop(close)] resource struct R { a: u32 }\nfn close(r: R) { }\n#[entry] fn main() { let a = [R { a: 1 }]; }",
    );
    assert!(d.msg.contains("resource"), "{}", d.to_json());
    // Only where a repeat literal may stand.
    reject("#[entry] fn main() -> u32 { return [1u32, 2][0]; }");
    let d = reject("fn f(x: u32) { }\n#[entry] fn main() { f([1u32, 2]); }");
    assert!(d.msg.contains("array literal"), "{}", d.to_json());
}

#[test]
fn list_elements_are_evaluated_left_to_right() {
    let src = "
global var trace: u32 = 0;
fn note(k: u32) -> u32 { trace = trace * 10 + k; return k; }
#[entry] fn main() -> u32 {
    let a = [note(1), note(2), note(3)];
    let b: [[u32; 2]; 2] = [[note(4), note(5)], [note(6), note(7)]];
    return trace * 10 + a[0] + b[1][1];
}";
    assert_eq!(run(src), 12345670 + 1 + 7);
}

// ---- modules: `pub const` (RFC-0008 interfaces) ----

#[test]
fn pub_consts_cross_modules() {
    let files: Vec<(String, String)> = [
        (
            "main.onu",
            "use pkg::cfg;\nuse pkg::cfg::{N, TABLE, NAMES, Mode, MODE};\nfn len(s: &str) -> u32 { return s.byte_len(); }\n#[entry] fn main() -> u32 {\n    var buf: [u8; N] = [0u8; N];\n    buf[N - 1] = 2;\n    let m = match MODE { Mode::Off => 0u32, Mode::Fast(v) => v };\n    return buf[N - 1] as u32 + TABLE[1] + len(NAMES[1]) + cfg::DOUBLE + m;\n}\n",
        ),
        (
            "cfg.onu",
            "const BASE: u32 = 3;\npub const N: u32 = BASE + 1;\npub const DOUBLE: u32 = N * 2;\npub const TABLE: [u32; N] = [10, 20, 30, 40];\npub const NAMES: [&str; 2] = [\"a\", \"bcd\"];\npub enum Mode { Off, Fast(u32) }\npub const MODE: Mode = Mode::Fast(100);\n",
        ),
    ]
    .iter()
    .map(|(f, s)| (f.to_string(), s.to_string()))
    .collect();
    let p = compile_package(&files, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    p.check().unwrap_or_else(|ds| panic!("{}", ds[0].to_json()));
    let mut vm = Machine::new(&p.module, EmbeddedHost::new(0)).unwrap();
    match vm.run_entry().unwrap() {
        Outcome::Returned(Val::Int { v, .. }) => assert_eq!(v, 2 + 20 + 3 + 8 + 100),
        o => panic!("{o:?}"),
    }
    // The interface holds the folded value, not the expression.
    let i = &p.interfaces["pkg::cfg"].items["DOUBLE"];
    let onuri_interp::front::parse::Item::Const { init, .. } = &i.decl else {
        panic!("{:?}", i.decl)
    };
    assert!(
        matches!(init.kind, onuri_interp::front::parse::ExprKind::Int(8, _)),
        "{init:?}"
    );
    // A private const is not visible to another module.
    let mut bad = files.clone();
    bad[0].1 = "use pkg::cfg::BASE;\n#[entry] fn main() -> u32 { return BASE; }\n".into();
    let d = compile_package(&bad, Candidate::A).unwrap_err();
    assert!(d.msg.contains("pub"), "{}", d.to_json());
}

/// The table IR a const table lowers to is the IR every backend reads: `global.addr` of the
/// table, never a copy on the stack.
#[test]
fn indexing_a_const_table_reads_rodata() {
    let m = compile(
        "const T: [u32; 3] = [7, 8, 9];\n#[entry] fn main() -> u32 { let i = 2u32; return T[i]; }",
    )
    .unwrap();
    let main = m.fns.iter().find(|f| f.name == "@main").unwrap();
    let ops: Vec<&Op> = main
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .map(|i| &i.op)
        .collect();
    assert!(
        ops.iter()
            .any(|o| matches!(o, Op::GlobalAddr(g) if g == "@T"))
    );
    assert!(!ops.iter().any(|o| matches!(o, Op::StackAlloc(_))));
}

// ---- review of #114 ----

#[test]
fn every_object_fits_32_bit_sizes_in_full() {
    // Nested arrays, struct sums, fixed collections' inline storage and task pools are counted
    // in full after const lengths are replaced (RFC-0012 4.1).
    for src in [
        "const H: u32 = 0x10000000;\n#[entry] fn main() { var a: [[u64; H]; 4] = [[0u64; H]; 4]; }",
        "const H: u32 = 0x10000000;\nstruct S { a: [u64; H], b: [u64; H] }\n#[entry] fn main() { }",
        "#[entry] fn main() { var v: FixedVec<u64, 0x40000000> = FixedVec::new(); }",
        "const N: u32 = 0x40000000;\n#[entry] fn main() { var v: FixedVec<u64, N> = FixedVec::new(); }",
        "#[entry] fn main() { var s: FixedString<0x80000000> = FixedString::new(); }",
        "fn f(s: &[FixedString<0x40000000>; 2]) { }\n#[entry] fn main() { }",
        "struct S { v: FixedVec<u32, 0x1000000> }\nfn f(s: &[S; 64]) { }\n#[entry] fn main() { }",
        "#[entry] fn main() { var a = [0u64; 0x40000000]; }",
        "const H: u32 = 0x10000000;\nenum E { A([u64; H]), B }\n#[entry] fn main() { let e = E::B; let f = e; }",
        "enum E { A([u64; 0x10000000]), B }\n#[entry] fn main() { }",
        "fn w(x: Waker) -> Option<u32> { return None; }\n#[tasks(0x10000000)] async fn t(k: u64) { let x = await w(); }\n#[entry] fn main() { }",
    ] {
        let d = reject(src);
        assert_eq!(
            extra(&d, "rule"),
            Some("object_too_large"),
            "{src}: {}",
            d.to_json()
        );
        assert!(d.msg.contains("2^31"), "{}", d.to_json());
    }
    // A single FixedString<2^30> (2^30 + 4 bytes) is within the limit: compiled, not run.
    compile("#[entry] fn main() { var s: FixedString<0x40000000> = FixedString::new(); }")
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
}

#[test]
fn a_const_match_is_checked_like_a_run_time_match() {
    let pre = "enum E { A, B(u32) }\nenum F { X }\nconst C: E = E::B(3);\n";
    for (k, why) in [
        ("match C { E::B(v) => v }", "non-exhaustive"),
        ("match C { F::X => 1, _ => 2 }", "expected E"),
        (
            "match C { E::A => 1, E::B(v) => v == 3 }",
            "different types",
        ),
        (
            "match C { E::A => 1, E::B(v) => v, E::Z => 0 }",
            "no variant",
        ),
    ] {
        let d = reject(&format!(
            "{pre}const K: u32 = {k};\n#[entry] fn main() {{ }}"
        ));
        assert!(d.msg.contains(why), "{k}: {}", d.to_json());
    }
    assert_eq!(
        run(&format!(
            "{pre}const K: u32 = match C {{ E::A => 1, E::B(v) => v * 10 }};\n#[entry] fn main() -> u32 {{ return K; }}"
        )),
        30
    );
}

#[test]
fn negating_a_const_is_the_run_time_negation() {
    for src in [
        "const A: u32 = 0;\nconst X: u32 = -A;\n#[entry] fn main() { }",
        "const A: u32 = 0;\n#[entry] fn main() -> u32 { return -A; }",
        "const A: u8 = 3;\n#[entry] fn main() -> u8 { let x = -A; return x; }",
    ] {
        let d = reject(src);
        assert!(d.msg.contains("signed"), "{src}: {}", d.to_json());
    }
    let d =
        reject("const A: i64 = -9223372036854775808;\nconst X: i64 = -A;\n#[entry] fn main() { }");
    assert_eq!(extra(&d, "operation"), Some("`-`"), "{}", d.to_json());
    assert_eq!(
        run("const A: i32 = -5;\nconst B: i32 = -A;\n#[entry] fn main() -> i32 { return -A + B; }"),
        10
    );
}

#[test]
fn the_fix_for_writing_a_const_compiles() {
    for (decl, write) in [
        ("const T: [u32; 2] = [1, 2];", "T[1] = 5;"),
        ("const T: [u16; 6] = [1, 2, 3, 4, 5, 6];", "T[0] = 9;"),
        (
            "const T: [[i8; 2]; 3] = [[1, 2], [3, 4], [5, 6]];",
            "T[1][0] = 9;",
        ),
        ("const T: [bool; 5] = [true; 5];", "T[4] = false;"),
        ("const T: u32 = 3;", "T += 1;"),
    ] {
        let d = reject(&format!("{decl}\n#[entry] fn main() {{ {write} }}"));
        let fix = extra(&d, "fix").unwrap();
        let code = fix.split('`').nth(3).unwrap_or_else(|| panic!("{fix}"));
        let src = format!("{decl}\n#[entry] fn main() {{ {code} }}");
        compile(&src).unwrap_or_else(|e| panic!("{fix}\n{src}\n{}", e.to_json()));
    }
    // Across modules the fix names the const by its source path.
    let files: Vec<(String, String)> = [
        (
            "main.onu",
            "use pkg::cfg;\n#[entry] fn main() { cfg::T[0] = 1; }\n",
        ),
        ("cfg.onu", "pub const T: [u32; 2] = [1, 2];\n"),
    ]
    .iter()
    .map(|(f, s)| (f.to_string(), s.to_string()))
    .collect();
    let d = compile_package(&files, Candidate::A).unwrap_err();
    let fix = extra(&d, "fix").unwrap_or_else(|| panic!("{}", d.to_json()));
    assert!(
        fix.contains("pkg::cfg::T[0]") && !fix.contains("pkg.cfg"),
        "{fix}"
    );
    let code = fix.split('`').nth(3).unwrap();
    let mut ok = files.clone();
    ok[0].1 = format!("use pkg::cfg;\n#[entry] fn main() {{ {code} }}\n");
    compile_package(&ok, Candidate::A).unwrap_or_else(|e| panic!("{code}: {}", e.to_json()));
}

#[test]
fn a_length_never_silently_uses_a_const_a_local_hides() {
    for src in [
        "const N: u32 = 4;\n#[entry] fn main() { let N = 2u32; var a: [u8; N] = [0u8; 4]; }",
        "const N: u32 = 4;\n#[entry] fn main() { let N = 2u32; var a = [0u8; N]; }",
        "const N: u32 = 4;\nfn f(N: u32, a: &[u8; N]) { }\n#[entry] fn main() { }",
        "const N: u32 = 4;\n#[entry] fn main() { for N in 0..2u32 { var v: FixedVec<u8, N> = FixedVec::new(); } }",
    ] {
        let d = reject(src);
        assert_eq!(
            extra(&d, "rule"),
            Some("length_shadowed"),
            "{src}: {}",
            d.to_json()
        );
    }
    let files: Vec<(String, String)> = [
        (
            "main.onu",
            "use pkg::cfg::N;\n#[entry] fn main() { let N = 1u32; var a = [0u8; N]; }\n",
        ),
        ("cfg.onu", "pub const N: u32 = 4;\n"),
    ]
    .iter()
    .map(|(f, s)| (f.to_string(), s.to_string()))
    .collect();
    let d = compile_package(&files, Candidate::A).unwrap_err();
    assert_eq!(
        extra(&d, "rule"),
        Some("length_shadowed"),
        "{}",
        d.to_json()
    );
}

// ---- ADR-0012 step 5: an immutable `global` is a `const` ----

/// A `global` that is neither `var` nor `Atomic` is `"rule": "immutable_global"` (RFC-0012
/// 4.1), and its fix, pasted over the item, compiles to the same program.
#[test]
fn an_immutable_global_is_an_error_whose_fix_compiles() {
    let main = "#[entry] fn main() -> u32 { return USE; }";
    for (item, fixed, uses) in [
        ("global N: u32 = 7;", "const N: u32 = 7;", "N"),
        (
            "pub global E: i32 = -3;",
            "pub const E: i32 = -3;",
            "(E + 10) as u32",
        ),
        (
            "global H: u64 = 0x10u64;",
            "const H: u64 = 16u64;",
            "H as u32",
        ),
        (
            "global T:[u8;4]=[9u8;  4];",
            "const T: [u8;4] = [9u8; 4];",
            "T[3] as u32",
        ),
        (
            "global F: f32 = 1.5f32;",
            "const F: f32 = 1.5f32;",
            "(F * 2.0f32) as u32",
        ),
        ("global D: f64 = 2.0;", "const D: f64 = 2.0;", "D as u32"),
        (
            "global B: bool = true;",
            "const B: bool = true;",
            "B as u32",
        ),
    ] {
        let src = format!("{item}\n{}", main.replace("USE", uses));
        let d = reject(&src);
        assert_eq!(
            extra(&d, "rule"),
            Some("immutable_global"),
            "{}",
            d.to_json()
        );
        assert_eq!(d.line, 1);
        assert!(d.msg.contains("const"), "{}", d.to_json());
        let fix = extra(&d, "fix").unwrap();
        assert_eq!(fix, format!("write `{fixed}`"), "{item}");
        let pasted = fix
            .strip_prefix("write `")
            .and_then(|f| f.strip_suffix('`'))
            .unwrap();
        run(&format!("{pasted}\n{}", main.replace("USE", uses)));
    }
    // `global var` and `Atomic` globals are unchanged.
    assert_eq!(
        run(
            "global var G: u32 = 4;\nglobal A: Atomic<u32> = 1;\n#[entry] fn main() -> u32 { G = G + 1; A.store(A.load() + G); return A.load(); }"
        ),
        6
    );
    // In a package as well, naming the file.
    let files: Vec<(String, String)> = [
        (
            "main.onu",
            "use pkg::cfg::K;\n#[entry] fn main() -> u32 { return K; }\n",
        ),
        ("cfg.onu", "\npub global K: u32 = 5;\n"),
    ]
    .iter()
    .map(|(f, s)| (f.to_string(), s.to_string()))
    .collect();
    let d = compile_package(&files, Candidate::A).unwrap_err();
    assert_eq!(
        extra(&d, "rule"),
        Some("immutable_global"),
        "{}",
        d.to_json()
    );
    assert_eq!((extra(&d, "file"), d.line), (Some("cfg.onu"), 2));
    assert_eq!(extra(&d, "fix"), Some("write `pub const K: u32 = 5;`"));
}

/// Review of #117: a fix never changes a value. An `f32` item is rebuilt at `f32` width (one
/// rounding, as written); a literal that overflows gives no paste-ready fix; a type that cannot
/// be a `const` gets the `global var` fix; arrays of `Atomic` stay globals.
#[test]
fn an_immutable_global_fix_keeps_every_value() {
    fn bits(src: &str) -> u32 {
        match ret_val(src) {
            Val::Float { v, .. } => (v as f32).to_bits(),
            v => panic!("{v:?}"),
        }
    }
    let main = "#[entry] fn main() -> f32 { return X; }";
    for lit in [
        "1.1262136101722717285156251",
        "1.1262136101722717285156251f32",
        "0.1",
        "340282346638528859811704183484516925440.0",
        "0.000000000000000000000000000000000000000000001",
    ] {
        let item = format!("global X: f32 = {lit};");
        let d = reject(&format!("{item}\n{main}"));
        let fix = extra(&d, "fix").unwrap_or_else(|| panic!("{}", d.to_json()));
        let pasted = fix
            .strip_prefix("write `")
            .and_then(|f| f.strip_suffix('`'))
            .unwrap();
        let want = bits(&format!("global var X: f32 = {lit};\n{main}"));
        assert_eq!(
            bits(&format!("{pasted}\n{main}")),
            want,
            "{item} -> {pasted}"
        );
        assert_eq!(
            bits(&format!("const X: f32 = {lit};\n{main}")),
            want,
            "{item}"
        );
    }
    let want = bits(
        "const X: f32 = 1.1262136101722717285156251;\n#[entry] fn main() -> f32 { return X; }",
    );
    assert_eq!(want, 0x3F90_27C5);
    // An `f32` array, likewise.
    let d = reject("global T: [f32; 2] = [1.1262136101722717285156251; 2];\n#[entry] fn main() {}");
    assert_eq!(
        extra(&d, "fix"),
        Some("write `const T: [f32; 2] = [1.1262137; 2];`")
    );
    // A literal that overflows its width has no text that reads back to it: no fix.
    for item in [
        "global X: f32 = 1000000000000000000000000000000000000000.0;".to_string(),
        format!("global X: f64 = 1{}.0;", "0".repeat(400)),
    ] {
        let d = reject(&format!("{item}\n#[entry] fn main() {{}}"));
        assert_eq!(
            extra(&d, "rule"),
            Some("immutable_global"),
            "{}",
            d.to_json()
        );
        assert_eq!(extra(&d, "fix"), None, "{item}: {}", d.to_json());
    }
    // A fixed collection or another non-const type: the fix is `global var`, and it compiles.
    for (item, fixed) in [
        (
            "global Q: FixedVec<u32, 4> = FixedVec::new();",
            "global var Q: FixedVec<u32, 4> = FixedVec::new();",
        ),
        (
            "global S: FixedString<8> = FixedString::new();",
            "global var S: FixedString<8> = FixedString::new();",
        ),
    ] {
        let main = "#[entry] fn main() {}";
        let d = reject(&format!("{item}\n{main}"));
        assert_eq!(
            extra(&d, "rule"),
            Some("immutable_global"),
            "{}",
            d.to_json()
        );
        assert!(d.msg.contains("global var"), "{}", d.to_json());
        assert_eq!(extra(&d, "fix"), Some(format!("write `{fixed}`").as_str()));
        compile(&format!("{fixed}\n{main}")).unwrap_or_else(|d| panic!("{}", d.to_json()));
    }
    // `pub`: a `pub global var` is not allowed either, so the fix names accessors.
    let d = reject("pub global Q: FixedVec<u32, 4> = FixedVec::new();\n#[entry] fn main() {}");
    assert!(
        extra(&d, "fix").is_some_and(|f| f.contains("pub fn")),
        "{}",
        d.to_json()
    );
    // An array of `Atomic` cells is an `Atomic` global: not this error.
    let d = compile("global A: [Atomic<u32>; 2] = [0u32; 2];\n#[entry] fn main() {}");
    if let Err(d) = d {
        assert_ne!(
            extra(&d, "rule"),
            Some("immutable_global"),
            "{}",
            d.to_json()
        );
    }
}
