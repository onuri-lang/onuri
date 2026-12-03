//! RFC-0012 §4.7 (ADR-0012 step 2): state between calls. Global `Vec` and `Map` values, task
//! state holding them, moves out of globals (B1) and `mem::take`/`mem::replace`, the contexts
//! and rule S (E8 only for shared globals; any-thread exports, B2, B5; kernels), rule B (calls,
//! foreign-reaching calls, whole-statement accesses, escapes) and the precise entry guard.

use onuri_interp::Diag;
use onuri_interp::check::{check, threads};
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::interp::{Ext, Host, Machine, Memory, Outcome, Val};
use onuri_interp::ir::{Module, Op};

/// A test host: `output(u32)` records a number; `reenter()` re-enters the program at the IR
/// function `self.reenter` (a symbol the compiler cannot see, as `dlsym` would find it);
/// `ext_call()` does nothing.
#[derive(Default)]
struct T {
    out: Vec<u64>,
    calls: Vec<String>,
    reenter: Option<String>,
    /// Re-enter only at this `ext_call` (0-based), or at every one when `None`.
    at: Option<usize>,
    ext_calls: usize,
    /// Re-enter once at the first `output` call too (a host that implements `output` itself
    /// and breaks the runtime-import contract: `y01`).
    out_reenter: bool,
}

impl Host for T {
    fn call(&mut self, name: &str, args: &[Val], _mem: &mut Memory) -> Result<Ext, String> {
        self.calls.push(name.to_string());
        match (name, args) {
            ("output", [Val::Int { v, .. }]) => {
                if std::mem::take(&mut self.out_reenter)
                    && let Some(f) = &self.reenter
                {
                    return Ok(Ext::Reenter(f.clone()));
                }
                self.out.push(*v);
                Ok(Ext::Ret(Val::Unit))
            }
            // The adversarial corpus reads its input as `input(i)` = `i + 1` for 4 values.
            ("input_len", []) => Ok(Ext::Ret(u32v(4))),
            ("input", [Val::Int { v, .. }]) => Ok(Ext::Ret(u32v(v + 1))),
            ("ext_call" | "ext2", []) => {
                let k = self.ext_calls;
                self.ext_calls += 1;
                Ok(match &self.reenter {
                    Some(f) if self.at.is_none_or(|a| a == k) => Ext::Reenter(f.clone()),
                    _ => Ext::Ret(Val::Unit),
                })
            }
            _ => Err(format!("unknown extern `{name}`")),
        }
    }
    fn mmio_read(&mut self, _addr: u64, _bits: u8) -> u64 {
        0
    }
    fn mmio_write(&mut self, _addr: u64, _value: u64) {}
}

fn module(src: &str) -> Module {
    let m = compile_with(src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    check(&m).unwrap_or_else(|e| panic!("{}", e[0].to_json()));
    m
}

fn ret(src: &str) -> u64 {
    let m = module(src);
    let mut vm = Machine::new(&m, T::default()).unwrap();
    match vm.run_entry().unwrap_or_else(|d| panic!("{}", d.to_json())) {
        Outcome::Returned(Val::Int { v, .. }) => v,
        o => panic!("{o:?}"),
    }
}

/// The first error: the frontend's, else `check`'s.
fn error(src: &str) -> Diag {
    try_error(src).unwrap_or_else(|| panic!("expected an error:\n{src}"))
}

fn try_error(src: &str) -> Option<Diag> {
    match compile_with(src, Candidate::A) {
        Ok(m) => check(&m).err().map(|e| e[0].clone()),
        Err(d) => Some(d),
    }
}

fn rule(d: &Diag) -> &str {
    d.extra
        .iter()
        .find(|(k, _)| *k == "rule")
        .map_or("", |(_, v)| v.as_str())
}

fn assert_rule(src: &str, want: &str) -> Diag {
    let d = error(src);
    assert_eq!(rule(&d), want, "{}", d.to_json());
    d
}

fn u32v(v: u64) -> Val {
    Val::Int {
        v,
        signed: false,
        bits: 32,
    }
}

// --- 4.7.1: heap collections in `global var` ---

const STORE: &str = "
global var LOG: Vec<u32> = Vec::new();
global var COUNT: Map<u32, u32> = Map::new();

#[export(\"add\")]
pub fn add(x: u32) {
    LOG.push(x);
    var n = 0u32;
    match COUNT.get(&x) { Some(c) => { n = c; } None => {} }
    COUNT.insert(x, n + 1);
}

#[export(\"total\")]
pub fn total() -> u32 {
    var s = 0u32;
    for i in 0..LOG.len() { s += LOG[i]; }
    return s * 1000 + LOG.len() * 10 + COUNT.len();
}

#[export(\"count\")]
pub fn count(x: u32) -> u32 {
    var n = 0u32;
    match COUNT.get(&x) { Some(c) => { n = c; } None => {} }
    return n;
}

#[export(\"clear_log\")]
pub fn clear_log() { LOG = Vec::new(); }
";

#[test]
fn global_vec_and_map_keep_state_across_export_calls() {
    let m = module(STORE);
    let mut vm = Machine::new(&m, T::default()).unwrap();
    // Static zero data: nothing ran and nothing is on the heap before the first call (A6).
    assert_eq!(vm.heap_live_slots(), 0);
    assert_eq!(vm.seed_reads, 0);
    for x in [5, 7, 5, 9] {
        vm.call_export("add", vec![u32v(x)]).unwrap();
    }
    assert_eq!(
        vm.call_export("total", vec![]).unwrap(),
        Outcome::Returned(u32v(26 * 1000 + 40 + 3))
    );
    assert_eq!(
        vm.call_export("count", vec![u32v(5)]).unwrap(),
        Outcome::Returned(u32v(2))
    );
    // The map read its seed once, at its first index allocation.
    assert_eq!(vm.seed_reads, 1);
    // What is live is held by the globals, on purpose: no leak (W6).
    assert!(vm.heap_held_by_globals() > 0);
    assert_eq!(vm.heap_live_slots(), vm.heap_held_by_globals());
    // Assigning a new value drops the old one in place, once.
    let before = vm.heap_held_by_globals();
    vm.call_export("clear_log", vec![]).unwrap();
    assert!(vm.heap_held_by_globals() < before);
    assert_eq!(vm.heap_live_slots(), vm.heap_held_by_globals());
    assert_eq!(
        vm.call_export("total", vec![]).unwrap(),
        Outcome::Returned(u32v(3))
    );
}

#[test]
fn a_global_collection_is_static_zero_data() {
    let m = module(STORE);
    for g in m
        .globals
        .iter()
        .filter(|g| g.name == "@LOG" || g.name == "@COUNT")
    {
        assert_eq!(g.init, onuri_interp::ir::Lit::Int(0), "{}", g.name);
    }
    // No function runs before an export: there is no entry, constructor or init routine, and
    // no code reads the seed outside the map's own generated functions.
    assert!(m.fns.iter().all(|f| !f.attrs.entry));
    for f in &m.fns {
        let seeds = f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .any(|i| matches!(&i.op, Op::CallExtern(c, _) if c == "@rand_seed"));
        assert!(!seeds || f.name.ends_with(".rebuild"), "{}", f.name);
    }
}

#[test]
fn map_new_reads_no_seed() {
    // `Map::new()` calls nothing; the seed is read when the index is first allocated, for a
    // local map as for a global one, and an unseeded map never reads it.
    let src = "#[entry] fn main() -> u32 {
        var a: Map<u32, u32> = Map::new();
        var b: Map<u32, u32> = Map::new_unseeded();
        let n0 = a.len();
        for i in 0u32..50 { b.insert(i, i); }
        MARK
        for i in 0u32..50 { a.insert(i, i * 2); }
        return n0 + a.len() + b.len();
    }";
    for (mark, reads) in [("", 1), ("return 0;", 0)] {
        let m = module(&src.replace("MARK", mark));
        let mut vm = Machine::new(&m, T::default()).unwrap();
        vm.run_entry().unwrap();
        assert_eq!(vm.seed_reads, reads, "{mark}");
    }
    assert_eq!(ret(&src.replace("MARK", "")), 100);
}

#[test]
fn global_initializers_are_checked() {
    let cases = [
        (
            "global var M: Map<u32, u32> = Map::new_unseeded();",
            "cannot start unseeded yet",
        ),
        (
            "global var V: Vec<u32> = Vec::with_capacity(4);",
            "starts empty: `= Vec::new()`",
        ),
        (
            "#[drop(close)] resource struct H { fd: i32 }\nfn close(h: H) { }\nglobal var V: Vec<H> = Vec::new();",
            "cannot hold `H`",
        ),
    ];
    for (decl, want) in cases {
        let src = format!("{decl}\n#[entry] fn main() -> u32 {{ return 0; }}");
        let d = error(&src);
        assert!(d.msg.contains(want), "{decl}: {}", d.to_json());
    }
    // Plain-data elements, nested collections of plain data, and structs of them are fine.
    assert_eq!(
        ret("struct P { a: u32, b: u32 }
global var PS: Vec<P> = Vec::new();
global var VV: Vec<Vec<u8>> = Vec::new();
#[entry] fn main() -> u32 {
    PS.push(P { a: 1, b: 2 });
    var inner: Vec<u8> = Vec::new();
    inner.push(7u8);
    VV.push(inner);
    return PS[0].a + PS[0].b + VV.len();
}"),
        4
    );
}

#[test]
fn heap_globals_follow_the_heap_capability() {
    // R2: a function that names a heap global names a heap type.
    let d = error(
        "global var V: Vec<u32> = Vec::new();
#[cap(no_heap)] fn f() -> u32 { return V.len(); }
#[entry] fn main() -> u32 { return f(); }",
    );
    assert!(d.msg.contains("heap"), "{}", d.to_json());
    let d = error(
        "#![cap(no_heap)]
global var V: Vec<u32> = Vec::new();
#[entry] fn main() -> u32 { return 0; }",
    );
    assert!(d.msg.contains("no_heap"), "{}", d.to_json());
}

// --- B1: no moves out of a global; `mem::take` and `mem::replace` ---

#[test]
fn moving_out_of_a_global_is_rejected() {
    let pre = "global var G: Vec<u32> = Vec::new();
fn eat(v: Vec<u32>) -> u32 { return v.len(); }
fn look(v: &Vec<u32>) -> u32 { return v.len(); }
";
    for body in ["let x = G; return x.len();", "return eat(G);"] {
        let src = format!("{pre}#[entry] fn main() -> u32 {{ {body} }}");
        let d = assert_rule(&src, "move_out_of_global");
        assert!(d.msg.contains("mem::take(&mut G)"), "{body}: {}", d.msg);
    }
    let src = format!(
        "{pre}fn give() -> Vec<u32> {{ return G; }}\n#[entry] fn main() -> u32 {{ return 0; }}"
    );
    assert_rule(&src, "move_out_of_global");
    // Lending it is fine.
    assert_eq!(
        ret(&format!(
            "{pre}#[entry] fn main() -> u32 {{ G.push(4); return look(&G); }}"
        )),
        1
    );
}

#[test]
fn a_task_cannot_start_with_a_global() {
    let src = "#[cap(no_heap)] fn never(w: Waker) -> Option<u32> { return None; }
global var G: Vec<u32> = Vec::new();
#[tasks(1)] async fn t(v: Vec<u32>) { let x = await never(); }
#[entry] fn main() { t::start(0, G); }";
    assert_rule(src, "move_out_of_global");
}

#[test]
fn mem_take_and_replace() {
    // `take` leaves the empty value; `replace` returns the old one; the old buffer is freed
    // exactly once (the interpreter reports a double free or a leak).
    let src = "global var G: Vec<u32> = Vec::new();
#[entry] fn main() -> u32 {
    G.push(1); G.push(2); G.push(3);
    let old = mem::take(&mut G);
    let a = old.len() * 100 + G.len();
    G.push(9);
    var fresh: Vec<u32> = Vec::new();
    fresh.push(5); fresh.push(6);
    let before = mem::replace(&mut G, fresh);
    let b = before[0] * 10 + G.len();
    var local: Vec<u32> = Vec::new();
    local.push(1);
    let l = mem::take(&mut local);
    return a * 1000 + b * 10 + local.len() + l.len();
}";
    let m = module(src);
    let mut vm = Machine::new(&m, T::default()).unwrap();
    assert_eq!(
        vm.run_entry().unwrap(),
        Outcome::Returned(u32v(300 * 1000 + 92 * 10 + 1))
    );
    assert_eq!(vm.heap_live_slots(), vm.heap_held_by_globals());
}

#[test]
fn mem_take_keeps_a_maps_unseeded_flag() {
    let src = "#[entry] fn main() -> u32 {
        var m: Map<u32, u32> = Map::new_unseeded();
        m.insert(1, 1);
        let old = mem::take(&mut m);
        for i in 0u32..20 { m.insert(i, i); }
        return old.len() + m.len();
    }";
    let m = module(src);
    let mut vm = Machine::new(&m, T::default()).unwrap();
    assert_eq!(vm.run_entry().unwrap(), Outcome::Returned(u32v(21)));
    assert_eq!(vm.seed_reads, 0);
}

#[test]
fn mem_errors() {
    for (body, want) in [
        (
            "var x = 3u32; let y = mem::take(&mut x); return y;",
            "needs a type with an empty value",
        ),
        ("mem::take(&mut G);", "bind it with `let`"),
        ("let v = mem::take(G); return 0;", "as `&mut p`"),
    ] {
        let src = format!(
            "global var G: Vec<u32> = Vec::new();\n#[entry] fn main() -> u32 {{ {body} return 0; }}"
        );
        let d = error(&src);
        assert!(d.msg.contains(want), "{body}: {}", d.to_json());
    }
    // A type holding a view: the moved value would lose its borrow (stage 2).
    let d = error(
        "resource struct Scan { data: &[u32], at: u32 }
#[entry] fn main() -> u32 {
    var a = [1u32; 4];
    var s = Scan { data: &a[0..2], at: 0 };
    let t = mem::replace(&mut s, Scan { data: &a[1..3], at: 1 });
    return t.at;
}",
    );
    assert!(
        d.msg.contains("holds a reference or view"),
        "{}",
        d.to_json()
    );
}

// --- 4.7.2: heap collections in task state ---

#[test]
fn a_task_holds_a_vec_and_cancel_frees_it() {
    let src = "#[cap(no_heap)] fn never(w: Waker) -> Option<u32> { return None; }
#[cap(no_heap)] fn now(w: Waker) -> Option<u32> { return Some(4); }
global var DONE: u32 = 0;
#[tasks(2)] async fn t(k: u32) {
    var v: Vec<u32> = Vec::new();
    v.push(k);
    let x = await now();
    v.push(x);
    let y = await never();
    v.push(y);
    DONE = v.len();
}
#[entry] fn main() -> u32 {
    t::start(0, 7);
    let p = t::poll(0, Waker { slot: 0, gen: 1 });
    let q = t::poll(0, Waker { slot: 0, gen: 1 });
    CANCEL
    return DONE;
}";
    for (cancel, live) in [("t::cancel(0);", false), ("", true)] {
        let m = module(&src.replace("CANCEL", cancel));
        let mut vm = Machine::new(&m, T::default()).unwrap();
        assert_eq!(vm.run_entry().unwrap(), Outcome::Returned(u32v(0)));
        assert_eq!(vm.heap_live_slots() > 0, live, "{cancel}");
    }
}

// --- 4.7.3: contexts and rule S ---

#[test]
fn no_critical_without_a_sharing_context() {
    // No interrupt handler and no any-thread export: a borrow of a global needs no `critical`.
    assert_eq!(
        ret("global var B: [u32; 4] = [0u32; 4];
global var F: FixedVec<u32, 4> = FixedVec::new();
fn sum(a: &[u32]) -> u32 { var s = 0u32; for x in a { s += x; } return s; }
#[entry] fn main() -> u32 {
    let r = &mut B;
    r[1] = 5;
    let _ = F.push(2);
    return sum(&B[0..4]) + sum(F.as_slice());
}"),
        7
    );
}

#[test]
fn an_interrupt_handler_sharing_a_global_still_needs_critical() {
    // E8 keeps failing whenever a handler shares a global: here with the main context of an
    // export as well as `entry`.
    for root in [
        "#[entry] fn main() { let r = &mut N; *r = 1; }",
        "#[export(\"poke\")] pub fn poke() { N = 2; }",
    ] {
        let src = format!(
            "global var N: u32 = 0;\n#[handler(interrupt(3))] fn tick() {{ critical {{ N = N +% 1; }} }}\n{root}"
        );
        let d = error(&src);
        assert!(
            d.msg.contains("(E8)") && d.msg.contains("@N"),
            "{root}: {}",
            d.to_json()
        );
    }
}

#[test]
fn heap_globals_stay_out_of_interrupt_context() {
    let d = assert_rule(
        "global var V: Vec<u32> = Vec::new();
fn log(x: u32) { V.push(x); }
#[handler(interrupt(1))] fn irq() { log(1); }
#[entry] fn main() { }",
        "heap_global_in_interrupt",
    );
    assert!(d.msg.contains("`V`"), "{}", d.msg);
}

#[test]
fn kernels_name_no_global() {
    for g in ["global var G: u32 = 0;", "global var G: Atomic<u32> = 0;"] {
        let src = format!(
            "{g}
fn helper() -> u32 {{ return G.load(); }}
#[cap(gpu)] #[handler(kernel)]
fn k(out: &mut [u32]) {{ out[0] = 1; }}
#[entry] fn main() {{ }}"
        )
        .replace(
            "G.load()",
            if g.contains("Atomic") {
                "G.load()"
            } else {
                "G"
            },
        );
        // Not reached from the kernel: accepted.
        compile_with(&src, Candidate::A).unwrap();
        let src = src.replace("out[0] = 1;", "out[0] = helper();");
        assert_rule(&src, "global_in_kernel");
    }
}

const THREADED: &str = "global var N: u32 = 0;
global var A: Atomic<u32> = 0;
ATTR
#[export(\"bump\")]
pub fn bump() -> u32 { BODY }
";

fn threads_rule(attr: &str, body: &str, one_thread: bool) -> Result<(), Vec<Diag>> {
    let src = THREADED.replace("ATTR", attr).replace("BODY", body);
    let m = compile_with(&src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    check(&m).unwrap();
    threads(&m, one_thread)
}

#[test]
fn a_native_export_is_any_thread() {
    // B2: a C or JNI export writing a plain global races with itself on a native target.
    let e = threads_rule("", "N = N + 1; return N;", false).unwrap_err();
    assert_eq!(rule(&e[0]), "thread_shared_global", "{}", e[0].to_json());
    // `critical` is no lock between threads.
    let e = threads_rule("", "critical { N = N + 1; } return 0;", false).unwrap_err();
    assert_eq!(rule(&e[0]), "thread_shared_global");
    // Accepted: `ui_thread`, a one-thread target (Wasm, the interpreter), `Atomic<T>`.
    threads_rule("#[cap(ui_thread)]", "N = N + 1; return N;", false).unwrap();
    threads_rule("", "N = N + 1; return N;", true).unwrap();
    threads_rule("", "A.store(A.load() + 1); return A.load();", false).unwrap();
}

#[test]
fn a_native_export_on_cg_a64_is_checked() {
    let src = THREADED
        .replace("ATTR", "")
        .replace("BODY", "N = N + 1; return N;")
        + "#[entry] fn main() -> u32 { return bump(); }";
    let m = compile_with(&src, Candidate::A).unwrap();
    let e = cg_a64_like(&m);
    assert!(e.contains("thread_shared_global"), "{e}");
}

/// What every native backend runs before lowering (cg-x64, cg-a64, cg-thumb).
fn cg_a64_like(m: &Module) -> String {
    threads(m, false).map_or_else(|e| e[0].to_json(), |_| String::new())
}

#[test]
fn task_pools_reached_from_an_any_thread_export() {
    // B5: `f::poll` touches the pool global `@t.tasks`.
    let src = "#[cap(no_heap)] fn never(w: Waker) -> Option<u32> { return None; }
#[tasks(1)] async fn t(k: u32) { let x = await never(); }
ATTR
#[export(\"step\")]
pub fn step() -> bool { return t::poll(0, Waker { slot: 0, gen: 1 }); }
#[entry] fn main() { t::start(0, 1); }";
    let m = module(&src.replace("ATTR", ""));
    let e = threads(&m, false).unwrap_err();
    assert_eq!(rule(&e[0]), "thread_shared_global");
    assert!(e[0].msg.contains("task pool"), "{}", e[0].msg);
    let m = module(&src.replace("ATTR", "#[cap(ui_thread)]"));
    threads(&m, false).unwrap();
}

// --- Rule B ---

const FV: &str = "global var G: FixedVec<u32, 8> = FixedVec::new();
global var V: Vec<u32> = Vec::new();
global var M: Map<u32, u32> = Map::new();
global var S: FixedString<16> = FixedString::new();
fn grow() -> u32 { V.push(1); return 0; }
fn peek() -> u32 { return V.len(); }
fn growm() -> u32 { M.insert(9, 9); return 0; }
fn bump() -> u32 { G.clear(); return 0; }
fn id(s: &[u32]) -> &[u32] { return s; }
";

fn with_fv(body: &str) -> String {
    format!("{FV}#[entry] fn main() -> u32 {{ {body} }}")
}

#[test]
fn an_access_to_a_global_collection_borrows_it_for_the_statement() {
    for body in [
        "V.push(grow()); return 0;",
        "V.push(peek()); return 0;",
        "V.push(1); V[0] = grow(); return 0;",
        "V.push(1); V[grow()] = 3; return 0;",
        "M.insert(1, growm()); return 0;",
        "V.push(1); V[0] = V.remove(0); return 0;",
        "let _ = S.push_str(S.as_str()); return 0;",
    ] {
        let d = error(&with_fv(body));
        assert_eq!(rule(&d), "global_borrow_call", "{body}: {}", d.to_json());
    }
    // Reads of the closed list inside the access are not rule-B calls (Rust's two-phase order).
    assert_eq!(
        ret(&with_fv(
            "V.push(V.len()); V.push(V.len()); V[V.len() - 1] = 7; M.insert(5, M.len()); M.insert(6, M.len()); let g = grow(); return V[1] * 10 + V.len() + M.len();"
        )),
        7 * 10 + 3 + 2
    );
}

#[test]
fn if_match_and_block_values_follow_the_global_rules() {
    // RFC-0012 §4.3 joins: a view from either branch keeps its borrow of the global; a branch
    // value never moves a global out; a branch inside a whole-statement access is part of it.
    for (body, want) in [
        (
            "let c = G.len() > 0; let s = if c { G.as_slice() } else { G.as_slice() }; let x = bump(); return s[0];",
            "global_borrow_call",
        ),
        (
            "let n = { let s = G.as_slice(); let x = bump(); s[0] }; return n;",
            "global_borrow_call",
        ),
        (
            "V.push(if V.len() > 0 { grow() } else { 1 }); return 0;",
            "global_borrow_call",
        ),
        (
            "let v: Vec<u32> = if V.len() > 0 { V } else { Vec::new() }; return v.len();",
            "move_out_of_global",
        ),
        (
            "let v: Vec<u32> = { V }; return v.len();",
            "move_out_of_global",
        ),
    ] {
        let d = error(&with_fv(body));
        assert_eq!(rule(&d), want, "{body}: {}", d.to_json());
    }
    // Reads of the closed list inside a branch of the access are fine.
    assert_eq!(
        ret(&with_fv(
            "V.push(if V.len() == 0 { 7 } else { V.len() }); V.push(if V.len() == 0 { 7 } else { V.len() }); return V[0] * 10 + V[1];"
        )),
        71
    );
    // A joined view across a foreign-reaching call, with an export that changes the global.
    assert_rule(
        &foreign(
            POKE,
            "let c = G.len() > 0; let s = if c { G.as_slice() } else { G.as_slice() }; ext_call(); return s[0];",
        ),
        "foreign_call_under_global_borrow",
    );
}

#[test]
fn a_borrow_through_elision_stays_live() {
    // `let r = id(&G); reset(); use(r);` (server round-2 note).
    let d = assert_rule(
        &with_fv("let _ = G.push(4); let r = id(G.as_slice()); let x = bump(); return r[0];"),
        "global_borrow_call",
    );
    assert!(d.msg.contains("`G`"), "{}", d.msg);
}

#[test]
fn a_borrow_of_a_global_may_not_cross_await() {
    let src = "#[cap(no_heap)] fn now(w: Waker) -> Option<u32> { return Some(1); }
global var G: FixedVec<u32, 4> = FixedVec::new();
#[tasks(1)] async fn t(k: u32) {
    let s = G.as_slice();
    let x = await now();
    let y = s[0];
}
#[entry] fn main() { t::start(0, 1); }";
    assert_rule(src, "global_borrow_escapes");
}

const FOREIGN: &str = "extern fn ext_call();
extern fn output(v: u32);
global var G: FixedVec<u32, 4> = FixedVec::new();
POKE
fn via() { ext_call(); }
fn f(s: &[u32]) -> u32 { via(); return s[0]; }
#[entry] fn main() -> u32 { let _ = G.push(1); BODY }
";

fn foreign(poke: &str, body: &str) -> String {
    FOREIGN.replace("POKE", poke).replace("BODY", body)
}

const POKE: &str = "#[export(\"poke\")] pub fn poke() { G.clear(); }";

#[test]
fn a_borrow_across_a_foreign_call_with_an_export_touching_the_global() {
    // B3, RFC-0011 N9: foreign code may re-enter through `poke`, which changes `G`.
    for body in [
        "let s = G.as_slice(); ext_call(); return s[0];",
        "let s = G.as_slice(); via(); return s[0];",
        "return f(G.as_slice());",
    ] {
        assert_rule(&foreign(POKE, body), "foreign_call_under_global_borrow");
    }
    // An export that only reads `G` does not conflict with a shared borrow.
    let reader = "#[export(\"peek\")] pub fn peek() -> u32 { return G.len(); }";
    module(&foreign(
        reader,
        "let s = G.as_slice(); ext_call(); return s[0];",
    ));
    // Ending the borrow before the call is fine.
    module(&foreign(POKE, "let x = G[0]; ext_call(); return x;"));
}

fn guard_insts(m: &Module) -> usize {
    m.fns
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
        .filter(|i| matches!(&i.op, Op::GlobalAddr(g) if g == "@guard.entry"))
        .count()
}

#[test]
fn the_entry_guard_traps_an_unseen_reentry() {
    // No export touches `G`, so the borrow across the foreign call compiles; an entry the
    // compiler cannot see (the host re-entering `main` during `ext_call`) traps instead of
    // changing `G` under the borrow.
    let src = foreign("", "let s = G.as_slice(); ext_call(); return s[0];");
    let m = module(&src);
    assert!(guard_insts(&m) > 0);
    let mut vm = Machine::new(&m, T::default()).unwrap();
    assert_eq!(vm.run_entry().unwrap(), Outcome::Returned(u32v(1)));
    let host = T {
        reenter: Some("@main".into()),
        ..T::default()
    };
    let mut vm = Machine::new(&m, host).unwrap();
    let d = vm.run_entry().unwrap_err();
    assert_eq!(d.kind, "trap", "{}", d.to_json());
    assert!(d.to_json().contains("\"code\": \"2\""), "{}", d.to_json());
    // The guard is restored after the call: a later re-entry, with no borrow live, runs.
    let src = foreign(
        "",
        "let s = G.as_slice(); ext_call(); let y = s[0];\n    ext_call(); return y;",
    );
    let m = module(&src);
    let host = T {
        reenter: Some("@main".into()),
        at: Some(1),
        ..T::default()
    };
    let mut vm = Machine::new(&m, host).unwrap();
    assert_eq!(vm.run_entry().unwrap(), Outcome::Returned(u32v(1)));
    assert_eq!(vm.host.ext_calls, 4);
}

#[test]
fn the_entry_guard_covers_a_destructor_that_calls_foreign_code() {
    // The borrow is live across a scope end whose destructor reaches an extern (review r01 with
    // no export touching `G`): the drop is guarded, and an unseen re-entry traps.
    let src = "extern fn ext_call();
global var G: FixedVec<u32, 4> = FixedVec::new();
#[drop(close)] resource struct Tok { id: u32 }
fn close(t: Tok) { ext_call(); }
#[entry] fn main() -> u32 {
    let _ = G.push(1);
    let s = G.as_slice();
    {
        let t = Tok { id: 1 };
    }
    return s[0];
}";
    let m = module(src);
    assert!(guard_insts(&m) > 0);
    let mut vm = Machine::new(&m, T::default()).unwrap();
    assert_eq!(vm.run_entry().unwrap(), Outcome::Returned(u32v(1)));
    let host = T {
        reenter: Some("@main".into()),
        ..T::default()
    };
    let mut vm = Machine::new(&m, host).unwrap();
    let d = vm.run_entry().unwrap_err();
    assert!(d.to_json().contains("\"code\": \"2\""), "{}", d.to_json());
}

/// The scope-end drop rules of #122 (RFC-0012 10.8: `for_body_drop`, `view_holder_drop`, the
/// drop order of H3) under rule B: a destructor that reaches an extern changes what the exports
/// foreign code may re-enter change. With `ex` an export that clears `G` it is
/// `foreign_call_under_global_borrow`; with no export touching `G` it compiles and the
/// destructor is guarded (`at` the `k`-th `ext_call`), so an unseen re-entry of `main` traps.
const SCOPE_END: &str = "extern fn ext_call();
extern fn output(v: u32);
global var G: FixedVec<u32, 8> = FixedVec::new();
#[drop(close)] resource struct Tok { id: u32 }
fn close(t: Tok) { ext_call(); }
#[drop(look)] resource struct Scan { data: &[u32], at: u32 }
fn look(s: Scan) { ext_call(); output(s.data.len()); }
#[drop(nop)] resource struct Scan0 { data: &[u32], at: u32 }
fn nop(s: Scan0) { output(s.data.len()); }
EX
#[entry] fn main() {
    let _ = G.push(5);
    let _ = G.push(6);
    BODY
}
";

const EX: &str = "#[cap(ui_thread)] #[export(\"ex\")] pub fn ex() { G.clear(); }";

#[test]
fn scope_end_drops_that_reach_foreign_code_follow_rule_b() {
    let bodies = [
        // H1: a resource the `for` body owns, dropped at the end of every iteration.
        "for x in G.as_slice() {\n        output(x);\n        let t = Tok { id: x };\n    }",
        // H2: a holder whose own destructor reaches foreign code, at function-body level.
        "let sc = Scan { data: G.as_slice(), at: 0 };\n    output(sc.at);",
        // H3: a resource bound after a holder, so dropped before it.
        "let sc = Scan0 { data: G.as_slice(), at: 0 };\n    let t = Tok { id: 1 };\n    output(sc.at);",
        // The same in a nested block.
        "{\n        let sc = Scan0 { data: G.as_slice(), at: 0 };\n        let t = Tok { id: 1 };\n    }\n    output(G.len());",
    ];
    for body in bodies {
        let src = SCOPE_END.replace("EX", EX).replace("BODY", body);
        let d = assert_rule(&src, "foreign_call_under_global_borrow");
        assert!(d.msg.contains("may run foreign code"), "{body}: {}", d.msg);
        // No export touches `G`: an unseen entry could, so the drop is guarded.
        let src = SCOPE_END.replace("EX", "").replace("BODY", body);
        let m = module(&src);
        assert!(guard_insts(&m) > 0, "{body}");
        let mut vm = Machine::new(&m, T::default()).unwrap();
        vm.run_entry()
            .unwrap_or_else(|d| panic!("{body}: {}", d.to_json()));
        let host = T {
            reenter: Some("@main".into()),
            at: Some(0),
            ..T::default()
        };
        let mut vm = Machine::new(&m, host).unwrap();
        let d = vm.run_entry().unwrap_err();
        assert!(
            d.to_json().contains("\"code\": \"2\""),
            "{body}: {}",
            d.to_json()
        );
    }
}

#[test]
fn a_holder_at_function_body_level_drops_before_by_value_parameters() {
    // Review of #109: a function's end drops its locals (latest first) and then its by-value
    // parameters (the later first), so a parameter whose destructor clears `G` runs after the
    // holder's destructor has read its view. Also run on every native
    // backend by the oracle (cg-x64/tests/oracle/global_holder_param.onu).
    assert_eq!(
        run_oracle("global_holder_param.onu", vec![0]),
        [6, 3, 7, 101, 0, 5, 3, 7, 103, 102, 0]
    );
    assert_eq!(
        run_oracle("global_holder_param.onu", vec![1]),
        [6, 3, 7, 101, 0, 6, 3, 7, 103, 102, 0]
    );
    // A resource bound after the holder in the body is dropped before it: rejected.
    let src = "extern fn output(v: u32);
global var G: FixedVec<u32, 8> = FixedVec::new();
#[drop(close)] resource struct Tok { id: u32 }
fn close(t: Tok) { G.clear(); }
#[drop(look)] resource struct Scan { data: &[u32], at: u32 }
fn look(s: Scan) { output(s.data.len()); }
fn run(t: Tok) {
    let sc = Scan { data: G.as_slice(), at: 1 };
    let u = Tok { id: 3 };
    output(sc.at);
}
#[entry] fn main() { let _ = G.push(5); run(Tok { id: 1 }); }";
    assert_rule(src, "view_holder_drop");
}

#[test]
fn a_program_with_no_such_borrow_has_no_guard() {
    let m = module(&foreign("", "let x = G[0]; ext_call(); return x;"));
    assert_eq!(guard_insts(&m), 0);
    // The runtime's own imports never re-enter the program: no error, no guard.
    let m = module(&foreign(
        POKE,
        "let s = G.as_slice(); output(s[0]); return s[0];",
    ));
    assert_eq!(guard_insts(&m), 0);
    let m = module(STORE);
    assert_eq!(guard_insts(&m), 0);
    let m = module(include_str!("../../litmus/web/l1-counter.onu"));
    assert_eq!(guard_insts(&m), 0);
    let m = module(include_str!("../../litmus/web/l2-preview.onu"));
    assert_eq!(guard_insts(&m), 0);
}

// --- The oracle programs (cg-x64/tests/oracle, shared with cg-a64; cg-thumb rejects the heap) ---

fn run_oracle(name: &str, input: Vec<u32>) -> Vec<u32> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../cg-x64/tests/oracle/{name}"));
    let m = module(&std::fs::read_to_string(path).unwrap());
    let mut vm = Machine::new(&m, onuri_interp::host::TaskHost::new(input)).unwrap();
    vm.run_entry()
        .unwrap_or_else(|d| panic!("{name}: {}", d.to_json()));
    vm.host.output.clone()
}

#[test]
fn oracle_programs_run_to_the_end() {
    let out = run_oracle("global_vec_map.onu", vec![7, 5, 5, 9, 5, 1, 9, 2]);
    // 8 entries, keys {7, 5, 9, 1, 2}, names for 5, 5, 9, 5, 1, 9; the log taken out leaves 0;
    // the old map had the five keys plus 77.
    assert_eq!(&out[..3], &[8, 5, 6], "{out:?}");
    assert_eq!(&out[4..8], &[8, 0, 6, 1], "{out:?}");
    let out = run_oracle("task_vec.onu", vec![4]);
    assert_eq!(out.len(), 2, "{out:?}");
}

// --- The adversarial corpus of the #109 review (tests/data/global_state) ---

/// What happens to one corpus program: rejected by the frontend (`reject` with its rule, or the
/// start of its message), by `check` (`check`), or run on the interpreter with the re-entry its
/// `// reenter: @f [k]` line asks for (`ok` with its outputs, `trap` with its code, or
/// `error`), plus the any-thread rule of a native target when it fails (`threads:`).
fn verdict(src: &str) -> String {
    let m = match compile_with(src, Candidate::A) {
        Ok(m) => m,
        Err(d) => {
            let r = rule(&d);
            return if r.is_empty() {
                format!("reject {}", d.msg.chars().take(48).collect::<String>())
            } else {
                format!("reject {r}")
            };
        }
    };
    if let Err(e) = check(&m) {
        return format!("check {}", e[0].msg.chars().take(48).collect::<String>());
    }
    let thr = match threads(&m, false) {
        Ok(()) => String::new(),
        Err(e) => format!(" threads:{}", rule(&e[0])),
    };
    let mut host = T::default();
    for l in src.lines() {
        if let Some(r) = l.strip_prefix("// reenter: ") {
            let mut it = r.split_whitespace();
            host.reenter = it.next().map(str::to_string);
            host.at = it.next().map(|s| s.parse().unwrap());
        }
    }
    host.out_reenter = src.contains("// host re-enters on `output`");
    let export = src
        .lines()
        .find_map(|l| l.strip_prefix("// export: ").map(|s| s.trim().to_string()));
    let mut vm = Machine::new(&m, host).unwrap();
    let run = match &export {
        Some(e) => vm.call_export(e, vec![]),
        None => vm.run_entry(),
    };
    let end = match run {
        Ok(_) => format!("ok {:?}", vm.host.out),
        Err(d) if d.kind == "trap" => {
            let code = d
                .extra
                .iter()
                .find(|(k, _)| *k == "code")
                .map_or("-".to_string(), |(_, v)| v.clone());
            format!("trap {code} {:?}", vm.host.out)
        }
        Err(d) => format!("error {}", d.msg.chars().take(48).collect::<String>()),
    };
    // A program that ran must not leak: what is live is held by globals.
    if vm.heap_live_slots() != vm.heap_held_by_globals() {
        return format!("{end}{thr} LEAK");
    }
    format!("{end}{thr}")
}

#[test]
fn adversarial_corpus_verdicts() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/global_state");
    let table = dir.join("verdicts.txt");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "onu"))
        .map(|p| p.file_stem().unwrap().to_string_lossy().to_string())
        .collect();
    names.sort();
    let got: Vec<String> = names
        .iter()
        .map(|n| {
            let src = std::fs::read_to_string(dir.join(format!("{n}.onu"))).unwrap();
            format!("{n}\t{}", verdict(&src))
        })
        .collect();
    if std::env::var("BLESS").is_ok() {
        std::fs::write(&table, got.join("\n") + "\n").unwrap();
        return;
    }
    let want = std::fs::read_to_string(&table).unwrap();
    let want: Vec<&str> = want.lines().collect();
    let diff: Vec<String> = got
        .iter()
        .zip(want.iter().chain(std::iter::repeat(&"")))
        .filter(|(g, w)| g != w)
        .map(|(g, w)| format!("got  {g}\nwant {w}"))
        .collect();
    assert!(
        diff.is_empty() && got.len() == want.len(),
        "{}",
        diff.join("\n")
    );
    // The review's decisions, spelled out (fix attempt 1 of #109).
    let row = |n: &str| {
        got.iter()
            .find(|r| r.starts_with(&format!("{n}\t")))
            .unwrap()
            .clone()
    };
    for n in ["r01", "r01b", "r01c", "r01e", "r10"] {
        assert!(
            row(n).contains("reject foreign_call_under_global_borrow"),
            "{}",
            row(n)
        );
    }
    for n in ["r08", "r09"] {
        assert!(row(n).contains("\tok "), "{}", row(n));
    }
    assert!(
        row("s08").contains("threads:thread_shared_global"),
        "{}",
        row("s08")
    );
    assert!(
        row("m12").contains("reject move_out_of_global"),
        "{}",
        row("m12")
    );
    assert!(
        row("v01").contains("reject global_holds_resource"),
        "{}",
        row("v01")
    );
    assert!(
        row("e06").contains("reject global_borrow_call"),
        "{}",
        row("e06")
    );
    // Second pass (fix attempt 2): drops on `break`/`continue`/`return` lines are guarded,
    // like the controls; a `Map` of plain-data collections is a valid global.
    for n in ["g01", "g02", "g08", "g03", "g04", "g09"] {
        assert!(row(n).contains("\ttrap 2 "), "{}", row(n));
    }
    for n in ["q00", "q03", "q05", "r07"] {
        assert!(row(n).contains("\tok "), "{}", row(n));
    }
    // Third pass (fix attempt 3, D-1): a view a block/`if`/`match` value forms is live across
    // that scope's own end-of-scope drops. Since the rebase onto #113 one rule covers it, at
    // lowering and by the value's type: a value scope whose value holds a view or reference may
    // not drop a resource at its end (`value_scope_drop`, RFC-0012 10.8), whatever the
    // destructor does. d05, d08 and d11 hold the view across a later statement as well, which
    // the earlier loan rules reject first.
    for n in ["d03", "d06", "d07", "d09", "d09c", "d09m", "d10", "d13"] {
        assert!(row(n).contains("reject value_scope_drop"), "{}", row(n));
    }
    for n in ["d05", "d08"] {
        assert!(
            row(n).contains("reject foreign_call_under_global_borrow"),
            "{}",
            row(n)
        );
    }
    assert!(
        row("d11").contains("reject global_borrow_call"),
        "{}",
        row("d11")
    );
    // A plain struct of plain data and plain-data collections is a valid global element; a
    // resource at any depth is not.
    for k in 1..=12 {
        let n = format!("z{k:02}");
        assert!(row(&n).contains("\tok "), "{}", row(&n));
    }
    for k in 13..=20 {
        let n = format!("z{k:02}");
        assert!(
            row(&n).contains("reject global_holds_resource"),
            "{}",
            row(&n)
        );
    }
    let v03 = std::fs::read_to_string(dir.join("v03.onu")).unwrap();
    let d = error(&v03);
    assert!(d.msg.contains("`Tok`"), "{}", d.msg);
}

#[test]
fn every_extern_of_a_c_library_may_reenter() {
    // RFC-0014: in a C library no import is exempt, not even one named like a runtime routine.
    let src = "global var G: FixedVec<u32, 4> = FixedVec::new();
extern fn NAME(v: u32);
#[cap(ui_thread)] #[export(\"lib_clear\")]
pub fn on_clear(a: u64) { G.clear(); }
#[cap(ui_thread)] #[export(\"lib_read\")]
pub fn on_read(a: u64) -> u32 {
    let _ = G.push(1);
    let s = G.as_slice();
    unsafe { NAME(3); }
    return s[0];
}
";
    for n in ["output", "uart_start", "host_log"] {
        let src = src.replace("NAME", n);
        let e = onuri_interp::front::compile_library(&src, Candidate::A).unwrap_err();
        assert_eq!(
            rule(&e),
            "foreign_call_under_global_borrow",
            "{n}: {}",
            e.to_json()
        );
    }
    // Outside a C library a runtime routine is exempt only with its runtime signature.
    let plain = src.replace("unsafe { NAME(3); }", "NAME(3);");
    module(&plain.replace("NAME", "output"));
    let wrong = plain
        .replace("NAME(v: u32)", "NAME(v: u64)")
        .replace("NAME(3)", "NAME(3u64)")
        .replace("NAME", "output");
    let e = error(&wrong);
    assert_eq!(
        rule(&e),
        "foreign_call_under_global_borrow",
        "{}",
        e.to_json()
    );
}
