//! `host.web` and `Machine::call_export` semantics (domains/web/VALUES.md), on a probe program
//! whose exports each make one import call.

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::interp::{MAP_SEED, Machine, Outcome, Val};
use onuri_interp::ir::Module;
use onuri_interp::web::{WebHost, tag};

const PROBE: &str = r#"
extern fn dom_body() -> i32;
extern fn dom_create(tag: u32) -> i32;
extern fn dom_append(parent: i32, child: i32);
extern fn dom_replace(old: i32, new: i32);
extern fn dom_remove(node: i32);
extern fn dom_release(node: i32);
extern fn dom_set_text(node: i32, p: *u8, n: u32);
extern fn dom_listen(node: i32, kind: u32);

#[export("body")] pub fn body() -> i32 { return dom_body(); }
#[export("mk")] pub fn mk(t: u32) -> i32 { return dom_create(t); }
#[export("append")] pub fn append(p: i32, c: i32) { dom_append(p, c); }
#[export("replace")] pub fn replace(o: i32, n: i32) { dom_replace(o, n); }
#[export("remove")] pub fn remove(n: i32) { dom_remove(n); }
#[export("release")] pub fn release(n: i32) { dom_release(n); }
#[export("listen")] pub fn listen(n: i32, k: u32) { dom_listen(n, k); }
#[export("set_text")] pub fn set_text(n: i32, ch: u8) {
    var b = [0u8; 1];
    b[0] = ch;
    unsafe { dom_set_text(n, addr_of(b[0]), 1); }
}
#[export("spin")] pub fn spin() { var i = 0u32; loop { i = i +% 1; } }
"#;

fn module(src: &str) -> Module {
    let m = compile_with(src, Candidate::A).unwrap();
    check(&m).unwrap();
    m
}

fn i32v(v: i32) -> Val {
    Val::Int {
        v: v as u32 as u64,
        signed: true,
        bits: 32,
    }
}

fn u32v(v: u32) -> Val {
    Val::Int {
        v: v as u64,
        signed: false,
        bits: 32,
    }
}

fn u8v(v: u8) -> Val {
    Val::Int {
        v: v as u64,
        signed: false,
        bits: 8,
    }
}

fn mk(vm: &mut Machine<'_, WebHost>, t: u32) -> i32 {
    match vm.call_export("mk", vec![u32v(t)]).unwrap() {
        Outcome::Returned(Val::Int { v, .. }) => v as u32 as i32,
        other => panic!("{other:?}"),
    }
}

fn call(vm: &mut Machine<'_, WebHost>, f: &str, args: Vec<Val>) -> Result<(), String> {
    vm.call_export(f, args).map(|_| ()).map_err(|d| d.msg)
}

#[test]
fn body_is_in_the_trace() {
    let m = module(PROBE);
    let mut vm = Machine::new(&m, WebHost::new()).unwrap();
    call(&mut vm, "body", vec![]).unwrap();
    assert_eq!(vm.host.trace, ["body 1"]);
}

#[test]
fn set_text_detaches_children_and_finish_reports_them() {
    let m = module(PROBE);
    let mut vm = Machine::new(&m, WebHost::new()).unwrap();
    let div = mk(&mut vm, tag::DIV);
    let p = mk(&mut vm, tag::P);
    let li = mk(&mut vm, tag::LI);
    call(&mut vm, "append", vec![i32v(1), i32v(div)]).unwrap();
    call(&mut vm, "append", vec![i32v(div), i32v(p)]).unwrap();
    call(&mut vm, "append", vec![i32v(p), i32v(li)]).unwrap();
    vm.host.finish().unwrap();
    call(&mut vm, "set_text", vec![i32v(div), u8v(b'x')]).unwrap();
    assert_eq!(vm.host.html(), "<div>x</div>");
    // `p` and its child `li` are detached and still held: both are listed.
    let e = vm.host.finish().unwrap_err();
    assert!(
        e.contains("W6") && e.contains(&format!("[{p}, {li}]")),
        "{e}"
    );
    call(&mut vm, "release", vec![i32v(p)]).unwrap();
    let e = vm.host.finish().unwrap_err();
    assert!(e.contains(&format!("[{li}]")), "{e}");
    call(&mut vm, "release", vec![i32v(li)]).unwrap();
    vm.host.finish().unwrap();
}

#[test]
fn remove_and_replace_only_detach() {
    let m = module(PROBE);
    let mut vm = Machine::new(&m, WebHost::new()).unwrap();
    let a = mk(&mut vm, tag::P);
    let b = mk(&mut vm, tag::P);
    call(&mut vm, "append", vec![i32v(1), i32v(a)]).unwrap();
    call(&mut vm, "replace", vec![i32v(a), i32v(b)]).unwrap();
    // `a` is detached but still the program's: it can be attached again.
    call(&mut vm, "append", vec![i32v(1), i32v(a)]).unwrap();
    call(&mut vm, "remove", vec![i32v(b)]).unwrap();
    assert!(vm.host.finish().is_err());
    call(&mut vm, "release", vec![i32v(b)]).unwrap();
    vm.host.finish().unwrap();
    // A released handle cannot be used or released again.
    let e = call(&mut vm, "append", vec![i32v(1), i32v(b)]).unwrap_err();
    assert!(e.contains("released"), "{e}");
    assert!(call(&mut vm, "release", vec![i32v(b)]).is_err());
    assert!(call(&mut vm, "release", vec![i32v(1)]).is_err());
}

#[test]
fn hierarchy_errors() {
    let m = module(PROBE);
    let mut vm = Machine::new(&m, WebHost::new()).unwrap();
    let outer = mk(&mut vm, tag::DIV);
    let inner = mk(&mut vm, tag::DIV);
    call(&mut vm, "append", vec![i32v(1), i32v(outer)]).unwrap();
    call(&mut vm, "append", vec![i32v(outer), i32v(inner)]).unwrap();
    // Replacing a node with its own ancestor, or with itself.
    for (old, new) in [(inner, outer), (inner, 1), (inner, inner)] {
        let e = call(&mut vm, "replace", vec![i32v(old), i32v(new)]).unwrap_err();
        assert!(e.contains("HierarchyRequestError"), "{e}");
    }
    let e = call(&mut vm, "append", vec![i32v(inner), i32v(outer)]).unwrap_err();
    assert!(e.contains("HierarchyRequestError"), "{e}");
    assert_eq!(vm.host.html(), "<div><div></div></div>");
}

#[test]
fn a_second_listener_is_an_error() {
    let m = module(PROBE);
    let mut vm = Machine::new(&m, WebHost::new()).unwrap();
    let b = mk(&mut vm, tag::BUTTON);
    call(&mut vm, "listen", vec![i32v(b), u32v(1)]).unwrap();
    call(&mut vm, "listen", vec![i32v(b), u32v(2)]).unwrap();
    let e = call(&mut vm, "listen", vec![i32v(b), u32v(1)]).unwrap_err();
    assert!(e.contains("already listens for click"), "{e}");
}

#[test]
fn invalid_utf8_going_out_is_rejected() {
    let m = module(PROBE);
    let mut vm = Machine::new(&m, WebHost::new()).unwrap();
    let p = mk(&mut vm, tag::P);
    call(&mut vm, "set_text", vec![i32v(p), u8v(b'a')]).unwrap();
    for bad in [0xFF, 0x80, 0xC3] {
        let e = call(&mut vm, "set_text", vec![i32v(p), u8v(bad)]).unwrap_err();
        assert!(e.contains("not valid UTF-8"), "{e}");
    }
}

#[test]
fn export_arguments_are_range_checked() {
    let m = module(PROBE);
    let mut vm = Machine::new(&m, WebHost::new()).unwrap();
    let wide = Val::Int {
        v: 1 << 40,
        signed: false,
        bits: 32,
    };
    let e = call(&mut vm, "mk", vec![wide]).unwrap_err();
    assert!(e.contains("parameter `t`"), "{e}");
    let wide8 = Val::Int {
        v: 256,
        signed: false,
        bits: 8,
    };
    assert!(call(&mut vm, "set_text", vec![i32v(1), wide8]).is_err());
    // A negative i32 is stored masked, so it is in range.
    let e = call(&mut vm, "remove", vec![i32v(-1)]).unwrap_err();
    assert!(e.contains("node -1 does not exist"), "{e}");
    assert_eq!(vm.host.calls, 1);
}

#[test]
fn a_spinning_export_fails_its_step_budget() {
    let m = module(PROBE);
    let mut vm = Machine::new(&m, WebHost::new()).unwrap();
    vm.step_limit = Some(10_000);
    let e = call(&mut vm, "spin", vec![]).unwrap_err();
    assert!(e.contains("step budget"), "{e}");
    // The budget is per call: the next export runs normally.
    mk(&mut vm, tag::P);
}

/// W7: a program that keeps a `Map` and shows it in insertion order makes the same DOM calls
/// under any hash seed.
#[test]
fn map_seed_does_not_reach_the_dom() {
    let src = r#"
extern fn dom_body() -> i32;
extern fn dom_create(tag: u32) -> i32;
extern fn dom_append(parent: i32, child: i32);

#[export("init")]
pub fn init() {
    var m: Map<u32, u32> = Map::new();
    var k = 0u32;
    while k < 40 {
        let _ = m.insert(k *% 2654435761u32, 1 + k % 7);
        k += 1;
    }
    let _ = m.remove(&0u32);
    let body = dom_body();
    var i = 0u32;
    while i < m.len() {
        if let Some(e) = m.entry_at(i) {
            dom_append(body, dom_create(e.value));
        }
        i += 1;
    }
}
"#;
    let m = module(src);
    // The program does read the seed.
    assert!(
        m.externs
            .iter()
            .any(|e| e.name.trim_start_matches('@') == "rand_seed")
    );
    let run = |seed: u64| {
        let mut vm = Machine::new(&m, WebHost::new()).unwrap();
        vm.map_seed = seed;
        vm.call_export("init", vec![]).unwrap();
        vm.host.trace
    };
    let base = run(MAP_SEED);
    assert_eq!(base.len(), 1 + 2 * 39);
    for seed in [0, 1, 0xdead_beef, u64::MAX] {
        assert_eq!(run(seed), base, "seed {seed:#x}");
    }
}
