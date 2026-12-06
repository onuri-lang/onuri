//! The borrow-checker soundness fuzzer (`onuri_fuzz_borrow`, `oir-fuzz-borrow`) and the
//! interpreter's debug checks it relies on (`onuri_interp::interp::dbg`).
//!
//! The checks must fire on unsound programs and stay silent on sound ones. A program the
//! checker accepts never faults them, so the unsound programs here are built from accepted
//! ones by editing their IR: a call to a harmless function is redirected to one that changes
//! the borrowed memory, which is exactly what the checker would have rejected in the source.

use onuri_fuzz_borrow::{self as fuzz, GenCfg, Verdict};
use onuri_interp::front::{Candidate, compile_with, ref_params};
use onuri_interp::interp::{DebugChecks, Ext, Host, Machine, Memory, Val};
use onuri_interp::ir::{Module, Op, Ty};
use onuri_interp::parse::parse;

struct Out(Vec<u64>);

impl Host for Out {
    fn call(&mut self, name: &str, args: &[Val], _mem: &mut Memory) -> Result<Ext, String> {
        match (name, args) {
            ("output", [Val::Int { v, .. }]) => {
                self.0.push(*v);
                Ok(Ext::Ret(Val::Unit))
            }
            _ => Err(format!("unknown extern `{name}`")),
        }
    }
    fn mmio_read(&mut self, _addr: u64, _bits: u8) -> u64 {
        0
    }
    fn mmio_write(&mut self, _addr: u64, _value: u64) {}
}

const PRELUDE: &str = "extern fn output(v: u32);
global var G: FixedVec<u32, 4> = FixedVec::new();
fn fill() { let _ = G.push(1u32); let _ = G.push(2u32); let _ = G.push(3u32); let _ = G.push(4u32); }
fn shrink() { G.clear(); let _ = G.push(9u32); }
fn refill() { G.clear(); let _ = G.push(9u32); let _ = G.push(9u32); let _ = G.push(9u32); let _ = G.push(9u32); }
fn peek() -> u32 { return G[0]; }
fn nop() { }
fn zero() -> u32 { return 0u32; }
";

/// `src` (after the prelude), accepted, with each call `@from` inside `@in_fn` made a call to `@to`.
fn edited(src: &str, in_fn: &str, from: &str, to: &str) -> (Module, String) {
    let src = format!("{PRELUDE}{src}");
    let mut m = compile_with(&src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let f = m.fns.iter_mut().find(|f| f.name == in_fn).unwrap();
    let mut n = 0;
    for b in &mut f.blocks {
        for i in &mut b.insts {
            if let Op::Call(g, _) = &mut i.op
                && g == from
            {
                *g = to.to_string();
                n += 1;
            }
        }
    }
    assert!(n > 0, "no call to {from} in {in_fn}");
    (m, src)
}

/// Run `m`'s entry: with the debug checks for `src`'s reference parameters, or without.
fn run(m: &Module, checks: Option<DebugChecks>) -> Result<Vec<u64>, String> {
    let mut vm = Machine::new(m, Out(Vec::new())).unwrap();
    if let Some(c) = checks {
        vm.enable_debug_checks(c);
    }
    vm.run_entry().map_err(|d| d.msg)?;
    Ok(vm.host.0)
}

fn fault(src: &str, in_fn: &str, from: &str, to: &str, want: &str, plain: &[u64]) {
    let (m, src) = edited(src, in_fn, from, to);
    // Without the checks nothing changes: the stale value is read silently.
    assert_eq!(run(&m, None).as_deref(), Ok(plain));
    let e = run(&m, Some(ref_params(&src).unwrap())).unwrap_err();
    assert!(e.contains(want), "want `{want}`, got `{e}`");
    // The unedited program is clean under the checks.
    let ok = compile_with(&src, Candidate::A).unwrap();
    run(&ok, Some(ref_params(&src).unwrap())).unwrap();
}

#[test]
fn a_view_read_after_its_collection_shrank_is_a_stale_read() {
    // `fn f(s: &[u32]) { bump(); return s[3]; }`: the pre-#100 `global_loan_across_call` hole.
    fault(
        "fn rd(s: &[u32]) -> u32 { nop(); return s[3]; }
#[entry] fn main() { fill(); output(rd(G.as_slice())); }",
        "@rd",
        "@nop",
        "@shrink",
        "debug check: stale read: the slot is past",
        &[4],
    );
}

/// #187: a global `FixedVec` of resources assigned over whole is dropped in place by glue that
/// read the length first. A destructor that clears that global during the drop (here by an IR
/// edit; the frontend rejects the source form as `global_reentrant_drop`) has the glue drop
/// elements a second time, and the debug checks see the glue read past the new length.
#[test]
fn a_destructor_that_clears_the_global_being_assigned_over_is_a_stale_read() {
    fault(
        "#[drop(close)] resource struct Conn { id: u32 }
global var GD: FixedVec<Conn, 4> = FixedVec::new();
fn wipe() { GD.clear(); }
fn close(c: Conn) { output(c.id); if c.id == 1u32 { nop(); } }
#[entry] fn main() { let _ = GD.push(Conn { id: 1u32 }); let _ = GD.push(Conn { id: 2u32 }); let _ = GD.push(Conn { id: 3u32 }); GD = FixedVec::new(); }",
        "@close",
        "@nop",
        "@wipe",
        "debug check: stale read: the slot is past",
        // Six destructor calls for three values.
        &[1, 3, 2, 1, 2, 3],
    );
}

/// #187: the issue's program and its neighbours are rejected, and the fuzzer's generator
/// writes the shapes of the class (whole-global assignment, a local moved into the global,
/// element overwrite, a destructor that uses the global), so campaigns exercise it.
#[test]
fn the_generator_assigns_over_global_collections_of_resources() {
    let v = fuzz::run_source(
        "extern fn output(v: u32);
#[drop(close)] resource struct Conn { id: u32 }
global var G: FixedVec<Conn, 8> = FixedVec::new();
fn close(c: Conn) { output(c.id); if c.id == 1 { critical { G.clear(); } } }
fn fill(k: u32) { critical { for i in 1..k + 1 { match G.push(Conn { id: i }) { Ok(_) => { } Err(x) => { let _ = x; } } } } }
#[entry] fn main() { fill(4); critical { G = FixedVec::new(); } }",
    );
    assert!(
        matches!(&v, Verdict::Rejected(d) if d.contains("assigning over the `global var` `G` drops")),
        "{v:?}"
    );
    // The assignment's drop under a live view of another global (found by the fuzzer).
    let v = fuzz::run_source(
        "extern fn output(v: u32);
#[drop(close)] resource struct Conn { id: u32 }
global var G: FixedVec<u32, 8> = FixedVec::new();
global var GD: FixedVec<Conn, 4> = FixedVec::new();
fn close(c: Conn) { G.clear(); }
#[entry] fn main() { let _ = G.push(5); let _ = GD.push(Conn { id: 1 }); for e in G.as_slice() { output(e); GD = FixedVec::new(); } }",
    );
    assert!(
        matches!(&v, Verdict::Rejected(d) if d.contains("`G` is borrowed by this `for` loop")),
        "{v:?}"
    );
    let shapes = [
        "GD = FixedVec::new();",
        "GDM = FixedMap::new();",
        "GD = gw",
        "] = D { id:",
        "GD.truncate(1u32);",
        "let _ = GDM.insert(",
    ];
    let mut seen = [0u32; 6];
    // Accepted programs that assign over `GD` whole: with a destructor that leaves `GD` alone.
    let (mut dtor, mut accepted_assign, mut rejected_by_rule) = (0, 0, 0);
    for seed in 0..600 {
        let src = fuzz::generate(seed, GenCfg::current());
        for (k, s) in shapes.iter().enumerate() {
            seen[k] += u32::from(src.contains(s));
        }
        let d = src.lines().find(|l| l.starts_with("fn dd(")).unwrap();
        dtor += u32::from(d.contains("GD"));
        if src.contains("GD = ") {
            match fuzz::run_source(&src) {
                Verdict::Rejected(d) => {
                    rejected_by_rule +=
                        u32::from(d.contains("assigning over the `global var` `GD`"))
                }
                Verdict::Clean => accepted_assign += 1,
                v => panic!("seed {seed}: {v:?}\n{src}"),
            }
        }
        assert!(!fuzz::generate(seed, GenCfg::legacy()).contains("GD"));
    }
    for (k, s) in shapes.iter().enumerate() {
        assert!(seen[k] >= 5, "`{s}` in only {} of 600 programs", seen[k]);
    }
    assert!(
        dtor >= 60,
        "the destructor uses `GD` in only {dtor} programs"
    );
    assert!(
        accepted_assign >= 5,
        "{accepted_assign} accepted assignments"
    );
    assert!(
        rejected_by_rule >= 5,
        "{rejected_by_rule} rejected by #187's rule"
    );
}

#[test]
fn a_shared_view_that_sees_a_later_write_is_stale() {
    // The length is back to 4, so only the alias stamp sees it.
    fault(
        "fn rd(s: &[u32]) -> u32 { nop(); return s[1]; }
#[entry] fn main() { fill(); output(rd(G.as_slice())); }",
        "@rd",
        "@nop",
        "@refill",
        "stale read through a shared view (`&` parameter of `@rd`)",
        &[9],
    );
}

#[test]
fn memory_lent_to_a_mut_parameter_is_not_read_through_another_path() {
    fault(
        "global var A: [u32; 4] = [1u32; 4];
fn peeka() -> u32 { return A[0]; }
fn wr(s: &mut [u32]) -> u32 { s[0] = 7u32; return zero(); }
#[entry] fn main() { output(wr(&mut A)); output(A[0]); }",
        "@wr",
        "@zero",
        "@peeka",
        "alias of a unique borrow",
        &[7, 7],
    );
}

#[test]
fn a_shared_view_is_never_written() {
    fault(
        "fn put(s: &mut [u32]) { s[0] = 5u32; }
fn keep(s: &[u32]) { }
fn rd(s: &[u32]) -> u32 { keep(s); return s[0]; }
#[entry] fn main() { fill(); output(rd(G.as_slice())); }",
        "@rd",
        "@keep",
        "@put",
        "write through a shared view",
        &[5],
    );
}

#[test]
fn a_stack_object_is_freed_when_its_call_returns() {
    let m = parse(
        "onuri.ir 0
fn @f() -> ptr<u32, private> {
^entry:
    %a = stack.alloc u32
    %k = const u32 7
    store %a, %k
    ret %a
}
entry
fn @main() -> u32 {
^entry:
    %p = call @f()
    %v = load %p
    ret %v
}
",
    )
    .unwrap();
    let mut vm = Machine::new(&m, Out(Vec::new())).unwrap();
    assert!(vm.run_entry().is_ok());
    let mut vm = Machine::new(&m, Out(Vec::new())).unwrap();
    vm.enable_debug_checks(DebugChecks::default());
    let e = vm.run_entry().unwrap_err();
    assert!(e.msg.contains("use after scope end"), "{}", e.to_json());
}

#[test]
fn reference_parameters_come_from_the_parser() {
    let c = ref_params(
        "fn a(s: &[u32], n: u32, v: &mut FixedVec<u32, 4>) -> u32 { return 0u32; }\n\
         fn b(t: &mut [u32]) { }\nfn c(x: u32) { }\n\
         // fn c(x: &mut [u32]) is not a signature\n",
    )
    .unwrap();
    let a = &c.protect["@a"];
    assert_eq!(a.len(), 2);
    assert_eq!(
        (a[0].ptr.as_str(), a[0].len.as_deref(), a[0].unique),
        ("%arg.s", Some("%arg.s.len"), false)
    );
    assert_eq!(
        (a[1].ptr.as_str(), a[1].len.as_deref(), a[1].unique),
        ("%arg.v", None, true)
    );
    assert!(c.protect["@b"][0].unique);
    assert!(!c.protect.contains_key("@c"));
}

/// A signature in a comment is not one: with a text scanner, `rd`'s `s` would be taken for a
/// `&mut` parameter, and reading `G` while `rd` runs would be a false alias.
#[test]
fn a_signature_in_a_comment_is_ignored() {
    let src = "extern fn output(v: u32);
global var G: FixedVec<u32, 4> = FixedVec::new();
fn peek() -> u32 { return G[0]; }
fn rd(s: &[u32]) -> u32 { return s[0] + peek(); } // an older version was: fn rd(s: &mut [u32])
#[entry] fn main() { let _ = G.push(1u32); output(rd(G.as_slice())); }
";
    assert_eq!(fuzz::run_source(src), Verdict::Clean);
}

/// `Memory::dbg_coll` reads the collections' IR layouts directly: the inline array and the
/// length of a `FixedVec`/`FixedString`, the buffer, length and capacity of a `Vec`, and the
/// entry store as a `Map`'s first field. A layout change must update it.
#[test]
fn collection_layouts_are_what_the_debug_checks_read() {
    let m = compile_with(
        "global var G: FixedVec<u32, 4> = FixedVec::new();
global var GS: FixedString<8> = FixedString::new();
global var GV: Vec<u32> = Vec::new();
global var GM: Map<u32, u32> = Map::new();
#[entry] fn main() { let _ = G.push(1u32); let _ = GS.push_str(\"a\"); GV.push(1u32); let _ = GM.insert(1u32, 2u32); }
",
        Candidate::A,
    )
    .unwrap();
    let recv = |f: &str| -> Ty {
        let f = m.func(f).unwrap_or_else(|| panic!("no {f}"));
        match &f.params[0].1 {
            Ty::Ptr { pointee, .. } => (**pointee).clone(),
            t => panic!("{t:?}"),
        }
    };
    let u32t = Ty::Int {
        signed: false,
        bits: 32,
    };
    let fixed = |n: &str, e: Ty, cap: u64| {
        Ty::Struct(n.into(), vec![Ty::Array(Box::new(e), cap), u32t.clone()])
    };
    assert_eq!(
        recv("@FixedVec<u32, 4>.push"),
        fixed("FixedVec<u32, 4>", u32t.clone(), 4)
    );
    let u8t = Ty::Int {
        signed: false,
        bits: 8,
    };
    assert_eq!(
        recv("@FixedString<8>.push_str"),
        fixed("FixedString<8>", u8t, 8)
    );
    match recv("@Vec<u32>.push") {
        Ty::Struct(n, fs) => {
            assert_eq!(n, "Vec<u32>");
            assert!(
                matches!(&fs[0], Ty::Ptr { pointee, .. } if **pointee == u32t),
                "{fs:?}"
            );
            assert_eq!(fs[1..3], [u32t.clone(), u32t.clone()]);
        }
        t => panic!("{t:?}"),
    }
    match recv("@Map<u32, u32>.insert") {
        Ty::Struct(n, fs) => {
            assert_eq!(n, "Map<u32, u32>");
            assert!(
                matches!(&fs[0], Ty::Struct(v, _) if v.starts_with("Vec<")),
                "{fs:?}"
            );
        }
        t => panic!("{t:?}"),
    }
}

#[test]
fn the_minimizer_keeps_the_failure() {
    let src = "a\nkeep {\n    x\n    y\n}\nb\n";
    let m = fuzz::minimize(src, &|s: &str| s.contains('y'));
    assert_eq!(m, "    y\n");
}

/// `data/fuzz_borrow/`: minimized findings, all rejected now. The `pre100_*` programs are
/// holes PR #100 closed (the fuzzer rediscovers them on the frontend before it); the
/// `fixed139_*` programs are the holes it found on main, closed by #139 (#141, #142, #143,
/// #145); `fixed161_*` is #161 (a callback handed to foreign code re-enters during an extern
/// call, under the host's `register`). An open hole's repro would be named otherwise, fault under the debug checks and be
/// covered by an entry of [`KNOWN_HOLES`].
#[test]
fn minimized_findings() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/fuzz_borrow");
    let mut n = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let src = std::fs::read_to_string(&p).unwrap();
        let v = fuzz::run_source(&src);
        if name.starts_with("pre100_")
            || name.starts_with("fixed139_")
            || name.starts_with("fixed161_")
            || name.starts_with("fixed187_")
        {
            assert!(matches!(v, Verdict::Rejected(_)), "{name}: {v:?}");
        } else {
            assert!(
                matches!(v, Verdict::Hole { .. }) && known_hole(&src, &v),
                "{name} no longer faults (fixed?): {v:?}"
            );
        }
        n += 1;
    }
    assert_eq!(n, 13);
}

/// An open hole the smoke test tolerates until it is fixed: its tracking issue, the fault
/// classes it shows, and its shape on one line of a minimized program.
struct KnownHole {
    #[allow(dead_code)]
    issue: &'static str,
    classes: &'static [&'static str],
    shape: fn(&str) -> bool,
}

/// Open holes the fuzzer finds on `main` today (tracked; ADR-0007 principle 2). None: #139
/// closed the four it found (#141, #142, #143, #145). When the fuzzer finds a hole that is
/// tracked but not fixed yet, add an entry with its issue, its classes and its shape (see
/// [`EXAMPLE_HOLES`]), and its minimized repro to `data/fuzz_borrow`; remove both with the fix.
const KNOWN_HOLES: &[KnownHole] = &[];

const STALE: &[&str] = &["stale read", "stale read through a shared view"];

/// The four holes #139 closed, kept as entries the matcher's own tests use.
const EXAMPLE_HOLES: &[KnownHole] = &[
    KnownHole {
        issue: "#141",
        classes: STALE,
        shape: for_value_scope,
    },
    KnownHole {
        issue: "#142",
        classes: STALE,
        shape: call_of_value_scope,
    },
    KnownHole {
        issue: "#143",
        classes: STALE,
        shape: changing_bound,
    },
    KnownHole {
        issue: "#145",
        classes: STALE,
        shape: reslice_value_scope,
    },
];

/// Whether a failure is a known open hole ([`KNOWN_HOLES`]).
fn known_hole(src: &str, v: &Verdict) -> bool {
    known_hole_in(src, v, KNOWN_HOLES)
}

/// Whether a failure is one of `holes`: its class is one of the hole's, and the hole's shape is
/// on a statement that leads to the fault. Matched on a *minimized* program and only on the
/// faulting line and the statements before it in its function and, for a fault inside a
/// function, the same for each call of that function (transitively). Attribute lines and
/// comments are never matched.
fn known_hole_in(src: &str, v: &Verdict, holes: &[KnownHole]) -> bool {
    let Verdict::Hole { class, diag, .. } = v else {
        return false;
    };
    let lines: Vec<&str> = src.lines().collect();
    let Some(fault) = diag
        .split("\"line\": ")
        .nth(1)
        .and_then(|s| s.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|&l| l >= 1 && l <= lines.len())
    else {
        return false;
    };
    let path: Vec<&str> = related_lines(&lines, fault - 1)
        .into_iter()
        .map(|i| lines[i].trim_start())
        .filter(|t| !t.starts_with("#[") && !t.starts_with("//"))
        .map(|t| t.split("//").next().unwrap_or(t))
        .collect();
    holes
        .iter()
        .any(|h| h.classes.contains(&class.as_str()) && path.iter().any(|t| (h.shape)(t)))
}

/// #141: a `for` over a view made by a value scope (`for e in { G.as_slice() } {`, an `if` or
/// `match` value, or one passed through a call such as `idv({ … })`).
fn for_value_scope(t: &str) -> bool {
    t.starts_with("for ") && t.matches('{').count() > 1
}

/// #142: a value-scope view passed to a call (`idv(if c { G.as_slice() } else { … })`).
fn call_of_value_scope(t: &str) -> bool {
    ["(if ", "(match ", "({"].iter().any(|p| {
        t.match_indices(p)
            .any(|(i, _)| t[..i].chars().last().is_some_and(is_ident))
    })
}

/// #143: an index, range bound or `get` argument that calls something which may change the
/// base (`&v[0u32..pushr(&mut v)]`, `t.get(0u32..pushb(&mut b))`, `G[bumpr()]`).
fn changing_bound(t: &str) -> bool {
    index_args(t).iter().any(|a| changes(a))
}

/// #145: a re-slice of a block value (`&{ G.as_slice() }[0..3]`, `&mut { … }[…]`).
fn reslice_value_scope(t: &str) -> bool {
    ["&{", "&mut {"]
        .iter()
        .any(|p| t.match_indices(p).any(|(i, _)| t[i..].contains("}[")))
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The text of each index or slice bracket (`x[…]`, `…)[…]`, `…][…]`, `…}[…]`; not a type
/// such as `&[u32]` or `[u32; 4]`, nor an attribute) and of each `.get(…)` argument.
fn index_args(t: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut inside = |start: usize, open: char, close: char| {
        let mut depth = 1;
        for (j, c) in t[start..].char_indices() {
            if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    out.push(&t[start..start + j]);
                    return;
                }
            }
        }
    };
    for (i, _) in t.match_indices('[') {
        if t[..i]
            .chars()
            .last()
            .is_some_and(|c| is_ident(c) || matches!(c, ']' | ')' | '}'))
        {
            inside(i + 1, '[', ']');
        }
    }
    for (i, _) in t.match_indices(".get(") {
        inside(i + 5, '(', ')');
    }
    out
}

/// Whether an argument may change what it indexes: it lends something `&mut` or calls a
/// function that changes globals (`bumpr()`, a generated helper `fK(…)`).
fn changes(a: &str) -> bool {
    a.contains("&mut ")
        || a.contains("bumpr(")
        || a.match_indices('f').any(|(i, _)| {
            let digits: String = a[i + 1..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            !digits.is_empty()
                && a[i + 1 + digits.len()..].starts_with('(')
                && !a[..i].chars().last().is_some_and(is_ident)
        })
}

/// The lines that lead to a fault at line `fault` (0-based): it and the lines before it in its
/// function, and the same for every call of that function, transitively.
fn related_lines(lines: &[&str], fault: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut work = vec![fault];
    let mut seen_fns = std::collections::HashSet::new();
    while let Some(at) = work.pop() {
        let Some(start) = (0..=at).rev().find(|&i| fn_name(lines[i]).is_some()) else {
            out.push(at);
            continue;
        };
        out.extend(start..=at);
        let name = fn_name(lines[start]).unwrap();
        if !seen_fns.insert(name.to_string()) {
            continue;
        }
        let call = format!("{name}(");
        for (i, l) in lines.iter().enumerate() {
            let calls = l.match_indices(&call).any(|(k, _)| {
                !l[..k].chars().last().is_some_and(is_ident) && !l[..k].ends_with("fn ")
            });
            if calls {
                work.push(i);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The name of the function a line defines (`fn f(`, `pub fn f(`, `#[…] fn f(`,
/// `#[tasks(1)] async fn f(`).
fn fn_name(l: &str) -> Option<&str> {
    let t = l.trim_start();
    let at = t.find("fn ")?;
    let head = &t[..at];
    if !(head.is_empty()
        || head.ends_with("pub ")
        || head.ends_with("async ")
        || head.ends_with("] "))
    {
        return None;
    }
    let rest = &t[at + 3..];
    let end = rest.find('(')?;
    let name = rest[..end].trim();
    (!name.is_empty() && name.chars().all(is_ident)).then_some(name)
}

/// The matcher looks at the statements that lead to the fault, never at attributes or at
/// unrelated lines: a program whose only brackets are attributes, or whose fault comes from a
/// different shape next to an unrelated `a[input(0u32)]`, is not a known hole.
#[test]
fn known_hole_needs_the_shape_on_the_faulting_path() {
    let hole = |line: usize| Verdict::Hole {
        class: "stale read".into(),
        diag: format!("{{\"error\": \"runtime\", \"msg\": \"debug check\", \"line\": {line}}}"),
        run: String::new(),
    };
    let attrs = "extern fn output(v: u32);
#[drop(dd)] resource struct D { id: u32 }
fn dd(d: D) { }
#[export(\"ex\")] pub fn ex() { }
#[tasks(1)] async fn task(x: u32) { }
#[entry] fn main() {
    var a = [1u32; 4];
    output(a[0]);
}
";
    assert!(!known_hole_in(attrs, &hole(8), EXAMPLE_HOLES));
    let unrelated = "extern fn output(v: u32);
extern fn input(i: u32) -> u32;
fn rd(s: &[u32], i: u32) -> u32 { return s[i]; }
#[entry] fn main() {
    var a = [1u32; 4];
    output(a[input(0u32)]);
    let s = &a[0..2];
    output(rd(s, 1));
}
";
    assert!(!known_hole_in(unrelated, &hole(3), EXAMPLE_HOLES));
    // The same fault through a bound that changes the base is hole 3, also when the fault is
    // reported inside the callee.
    let bound = unrelated.replace("let s = &a[0..2];", "let s = &a[0u32..pusha(&mut a)];");
    assert!(known_hole_in(&bound, &hole(3), EXAMPLE_HOLES));
    // A known shape elsewhere in the program, off the faulting path, does not count.
    let off_path =
        format!("{unrelated}fn other() {{ var b = [1u32; 4]; for e in {{ &b }} {{ }} }}\n");
    assert!(!known_hole_in(&off_path, &hole(3), EXAMPLE_HOLES));
}

/// A known shape on the faulting path does not cover a fault of another class.
#[test]
fn known_hole_needs_a_known_class() {
    let fault = |class: &str, line: usize| Verdict::Hole {
        class: class.into(),
        diag: format!("{{\"error\": \"runtime\", \"msg\": \"debug check\", \"line\": {line}}}"),
        run: String::new(),
    };
    // A use after scope end in `main`, after a harmless hole-2 line.
    let scope_end = "extern fn output(v: u32);
global var G: FixedVec<u32, 4> = FixedVec::new();
fn idv(s: &[u32]) -> &[u32] { return s; }
fn rd2v(s: &[u32], i: u32) -> u32 { if s.len() > i { return s[i]; } return 0u32; }
#[entry] fn main() {
    output(rd2v(idv(if G.len() > 9 { G.as_slice() } else { G.as_slice() }), 0u32));
    output(rd2v(G.as_slice(), 1u32));
}
";
    assert!(known_hole_in(
        scope_end,
        &fault("stale read", 7),
        EXAMPLE_HOLES
    ));
    // No hole is open on main today.
    assert!(!known_hole(scope_end, &fault("stale read", 7)));
    assert!(!known_hole_in(
        scope_end,
        &fault("use after scope end", 7),
        EXAMPLE_HOLES
    ));
    // An alias of a unique borrow in the helper `f0`, with an unrelated value-scope `for`
    // before the call.
    let alias = "extern fn output(v: u32);
global var G: FixedVec<u32, 4> = FixedVec::new();
fn f0(s: &mut [u32]) { let _ = G.push(1u32); s[0] = 2u32; }
#[entry] fn main() {
    var a = [1u32; 4];
    for e in { &a } { output(e); }
    f0(G.as_mut_slice());
}
";
    assert!(known_hole_in(alias, &fault("stale read", 3), EXAMPLE_HOLES));
    assert!(!known_hole_in(
        alias,
        &fault("alias of a unique borrow", 3),
        EXAMPLE_HOLES
    ));
    for c in [
        "write through a shared view",
        "use after free",
        "load from uninitialized memory",
        "out-of-bounds memory access",
    ] {
        assert!(!known_hole_in(alias, &fault(c, 3), EXAMPLE_HOLES), "{c}");
    }
}

/// CI-sized smoke run: the 2000 programs of seeds `SMOKE..SMOKE + 2000`, split across threads
/// (the same programs on any machine). The generator must reach the checker (a fair share
/// accepted), no accepted program may break the interpreter, and every soundness finding,
/// minimized first, must be a known open hole.
#[test]
fn smoke_2000_programs() {
    const SMOKE: u64 = 7_000_000;
    const N: u64 = 2000;
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(8)) as u64;
    let results: Vec<_> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads)
            .map(|t| {
                let (lo, hi) = (SMOKE + N * t / threads, SMOKE + N * (t + 1) / threads);
                std::thread::Builder::new()
                    .stack_size(256 << 20)
                    .spawn_scoped(s, move || {
                        let mut cfg = GenCfg::current();
                        cfg.c_library = true;
                        let (st, found) = fuzz::campaign(lo, hi - lo, cfg);
                        let found: Vec<_> = found
                            .into_iter()
                            .map(|f| {
                                let min = match &f.verdict {
                                    Verdict::Hole { .. } => {
                                        fuzz::minimize(&f.src, &fuzz::same_failure(&f.verdict))
                                    }
                                    _ => f.src.clone(),
                                };
                                let mv = fuzz::run_source(&min);
                                (f, min, mv)
                            })
                            .collect();
                        (st, found)
                    })
                    .unwrap()
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let (mut programs, mut accepted) = (0, 0);
    for (st, found) in results {
        programs += st.programs;
        accepted += st.accepted;
        for (f, min, mv) in found {
            match &f.verdict {
                Verdict::Hole { .. } if known_hole(&min, &mv) => {}
                v => panic!("seed {}: {v:?}\nminimized ({mv:?}):\n{min}", f.seed),
            }
        }
    }
    assert_eq!(programs, N);
    assert!(
        accepted * 100 >= programs * 15,
        "only {accepted} of {programs} programs are accepted"
    );
}

/// RFC-0013 §10: every program that `interp/tests/borrowck/disagree.txt` lists as accepted by
/// the IR check and rejected by the old checker runs clean under the debug checks with the old
/// checker's loan pass off. A hole here is a hole of the IR check; an internal failure means
/// the recorded reason is not shown by a run.
#[test]
fn every_recorded_ir_acceptance_runs_clean() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    let text = std::fs::read_to_string(root.join("interp/tests/borrowck/disagree.txt")).unwrap();
    let mut n = 0;
    let mut bad = Vec::new();
    for line in text.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.get(1) != Some(&"old-rejects-new-accepts") {
            continue;
        }
        let src = std::fs::read_to_string(root.join(cols[0])).unwrap();
        // With the normal capacities, and with every growth reallocating (§11.4).
        let v = fuzz::ground_truth_without_old_checker(&src);
        if !matches!(v, Verdict::Clean) {
            bad.push(format!("{}: {v:?}", cols[0]));
        }
        n += 1;
    }
    assert!(n >= 25, "{n} entries");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// RFC-0013 §11.1, §11.4: every program of the #71 regression suite that is accepted
/// (`main=run=N`) runs clean under the debug checks, with the normal capacities and with every
/// growth of a `Vec` reallocating and freeing the old buffer. The four round-1 assignment
/// programs were use after free under the evaluation order before 27524a7; this is the run
/// that shows they are safe under the order stage 1 ships (§14.1 item 2).
#[test]
fn the_accepted_pr71_programs_run_clean_under_the_debug_checks() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("interp/tests/borrowck/pr71");
    let mut n = 0;
    let mut bad = Vec::new();
    for f in fuzz::onu_files(&dir) {
        let src = std::fs::read_to_string(&f).unwrap();
        if !src.starts_with("// pr71: main=run=") {
            continue;
        }
        for (what, v) in [
            ("normal", fuzz::run_source(&src)),
            ("tight", fuzz::run_source_tight(&src, false)),
        ] {
            if !matches!(v, Verdict::Clean) {
                bad.push(format!("{} ({what}): {v:?}", f.display()));
            }
        }
        n += 1;
    }
    assert!(n >= 14, "{n} accepted programs");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// §11.4's physical mode finds what the normal capacities hide: a pointer into a `Vec`'s
/// buffer held across a `push` that has room is not a use after free, and with every growth
/// reallocating it is. (The IR edit stands for a checker that missed it.)
#[test]
fn tight_growth_turns_a_held_buffer_pointer_into_a_use_after_free() {
    use onuri_interp::front::borrowck;
    let src = "extern fn output(v: u32);
#[entry] fn main() { var v: Vec<u32> = Vec::new(); v.push(1); v.push(2); let a = v[0]; v.push(3); output(a + v[0]); }";
    for tight in [false, true] {
        let mut m = if tight {
            borrowck::test_only_tight_growth(|| compile_with(src, Candidate::A))
        } else {
            compile_with(src, Candidate::A)
        }
        .unwrap();
        // Make the last `v[0]` read through the buffer pointer loaded for the first one.
        let main = m.fns.iter_mut().find(|f| f.name == "@main").unwrap();
        let mut first: Option<String> = None;
        let mut edits = 0;
        for b in &mut main.blocks {
            for i in &mut b.insts {
                if let (Op::ElemAddr(buf, _), Some(_)) = (&mut i.op, &i.dest) {
                    match &first {
                        None => first = Some(buf.clone()),
                        Some(p) => {
                            buf.clone_from(p);
                            edits += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(edits, 1, "the program reads `v[0]` twice");
        let r = run(&m, None);
        if tight {
            let e = r.unwrap_err();
            assert!(e.contains("use after free"), "{e}");
        } else {
            r.unwrap();
        }
    }
}
