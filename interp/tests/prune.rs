//! `ir::prune` (RFC-0012 §4.9, ADR-0012 decision 3, spec/ir-v0.md section 8.1): one test
//! per root kind and per edge kind, on hand-built IR, plus the hard failure.

use onuri_interp::check::check;
use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{Machine, Outcome, Val};
use onuri_interp::ir::prune::{Kept, closed, closed_in, reach, require};
use onuri_interp::ir::{Module, prune};
use onuri_interp::parse::parse;

fn ir(src: &str) -> Module {
    let m = parse(&format!("onuri.ir 0\n{src}")).unwrap_or_else(|d| panic!("{}", d.to_json()));
    check(&m).unwrap_or_else(|d| panic!("{}", d[0].to_json()));
    m
}

/// The names of the functions, globals and externs that survive, in module order.
fn names(m: &Module) -> (Vec<&str>, Vec<&str>, Vec<&str>) {
    (
        m.fns.iter().map(|f| f.name.as_str()).collect(),
        m.globals.iter().map(|g| g.name.as_str()).collect(),
        m.externs.iter().map(|e| e.name.as_str()).collect(),
    )
}

fn kept_fns(m: &Module) -> Vec<&str> {
    names(m).0
}

/// A function `@name` that returns unit and does nothing.
fn leaf(name: &str) -> String {
    format!("fn {name}() -> unit {{\n^entry:\n  ret\n}}\n")
}

/// A function `@name` that calls each of `callees` (unit functions) and returns.
fn caller(attrs: &str, name: &str, callees: &[&str]) -> String {
    let calls: String = callees.iter().map(|c| format!("  call {c}()\n")).collect();
    format!("{attrs}fn {name}() -> unit {{\n^entry:\n{calls}  ret\n}}\n")
}

// ------------------------------------------------------------------ roots

#[test]
fn entry_is_a_root_and_unreached_functions_go() {
    let m = ir(&format!(
        "{}{}{}{}",
        leaf("@a"),
        caller("", "@dead", &["@b"]),
        leaf("@b"),
        caller("entry\n", "@main", &["@a"]),
    ));
    let p = prune(&m, &[]).unwrap();
    // `@b` is reached only from the unreached `@dead`: both go.
    assert_eq!(kept_fns(&p), ["@a", "@main"]);
}

#[test]
fn no_root_keeps_nothing() {
    let m = ir(&format!("{}{}", leaf("@a"), caller("", "@b", &["@a"])));
    assert_eq!(prune(&m, &[]).unwrap(), Module::default());
}

#[test]
fn interrupt_handler_is_a_root() {
    let m = ir(&format!(
        "{}{}{}{}",
        caller("cap(no_heap)\n", "@tick", &[]),
        leaf("@unused"),
        caller(
            "cap(no_heap)\nhandler(interrupt(3))\n",
            "@on_irq",
            &["@tick"]
        ),
        caller("entry\n", "@main", &[]),
    ));
    assert_eq!(
        kept_fns(&prune(&m, &[]).unwrap()),
        ["@tick", "@on_irq", "@main"]
    );
}

#[test]
fn kernel_handler_is_a_root() {
    let m = ir(&format!(
        "{}{}{}",
        leaf("@unused"),
        caller("cap(gpu)\n", "@helper", &[]),
        caller("cap(gpu)\nhandler(kernel)\n", "@k", &["@helper"]),
    ));
    assert_eq!(kept_fns(&prune(&m, &[]).unwrap()), ["@helper", "@k"]);
}

#[test]
fn export_is_a_root_even_when_no_ir_calls_it() {
    // Web L1's shape: no `entry`, only exports the shim calls (RFC-0008 9.1).
    let m = ir(&format!(
        "{}{}{}",
        leaf("@unused"),
        leaf("@glue"),
        caller("export(\"on_event\")\n", "@on_event", &["@glue"]),
    ));
    let p = prune(&m, &[]).unwrap();
    assert_eq!(kept_fns(&p), ["@glue", "@on_event"]);
    // The interpreter calls it the way the shim does.
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    assert_eq!(
        vm.call_export("on_event", vec![]).unwrap(),
        Outcome::Returned(Val::Unit)
    );
}

#[test]
fn runtime_and_shim_symbols_are_roots() {
    // `@trampoline` is reached only from the generated shim (or a backend runtime): it is
    // kept only when the consumer names it, and `require` fails when the consumer looks up a
    // symbol it did not name.
    let m = ir(&format!(
        "{}{}{}{}",
        leaf("@callback_body"),
        caller("", "@trampoline", &["@callback_body"]),
        "global @state: u32 = 0\nextern fn @js_glue() -> unit\n",
        caller("entry\n", "@main", &[]),
    ));
    let p = prune(&m, &["@trampoline", "@state", "@js_glue", "@not_defined"]).unwrap();
    assert_eq!(
        names(&p),
        (
            vec!["@callback_body", "@trampoline", "@main"],
            vec!["@state"],
            vec!["@js_glue"]
        )
    );
    require(&p, "shim", &["@trampoline", "@state", "@js_glue"]).unwrap();

    let p = prune(&m, &[]).unwrap();
    assert_eq!(names(&p), (vec!["@main"], vec![], vec![]));
    let e = require(&p, "shim", &["@trampoline"]).unwrap_err();
    assert_eq!(e.kind, "internal");
    assert!(e.msg.contains("shim refers to `@trampoline`"), "{e:?}");
    assert!(e.extra.contains(&("by", "shim".into())), "{e:?}");
    assert!(e.extra.contains(&("ref", "@trampoline".into())), "{e:?}");
}

// ------------------------------------------------------------------ edges

#[test]
fn call_extern_edge_and_uncalled_externs_emit_no_import() {
    let m = ir(
        "extern fn @used() -> unit\nextern fn @unused() -> unit\nextern fn @only_dead() -> unit\n\
         fn @dead() -> unit {\n^entry:\n  call_extern @only_dead()\n  ret\n}\n\
         entry\nfn @main() -> unit {\n^entry:\n  call_extern @used()\n  ret\n}\n",
    );
    assert_eq!(
        names(&prune(&m, &[]).unwrap()),
        (vec!["@main"], vec![], vec!["@used"])
    );
}

#[test]
fn global_addr_edge_keeps_globals_and_rodata() {
    let m = ir(
        "global @g: u32 = 7\nglobal @unused: u32 = 1\nglobal @dead_only: u32 = 2\n\
         rodata @s: [u8; 2] = b\"hi\"\nrodata @t: [u8; 1] = b\"x\"\n\
         fn @dead() -> u32 {\n^entry:\n  %p = global.addr @dead_only\n  %v = load %p\n  ret %v\n}\n\
         entry\nfn @main() -> u32 {\n^entry:\n  %p = global.addr @g\n  %v = load %p\n\
           %q = global.addr @s\n  %i = const u32 1\n  %e = elem.addr %q, %i\n  %b = load %e\n\
           %w = zext.u32 %b\n  %r = add.wrap %v, %w\n  ret %r\n}\n",
    );
    let p = prune(&m, &[]).unwrap();
    assert_eq!(names(&p), (vec!["@main"], vec!["@g", "@s"], vec![]));
    // The interpreter runs the pruned module with the same result.
    let run = |m: &Module| {
        let mut vm = Machine::new(m, EmbeddedHost::new(0)).unwrap();
        (vm.run_entry().unwrap(), vm.stats.clone())
    };
    assert_eq!(run(&m), run(&p));
    assert_eq!(
        run(&m).0,
        Outcome::Returned(Val::Int {
            v: 7 + b'i' as u64,
            signed: false,
            bits: 32
        })
    );
}

#[test]
fn address_taken_only_into_data_keeps_the_global() {
    // `@g`'s address goes through a stack slot (data) before it is read: the `global.addr`
    // in kept code is the edge, wherever the address goes afterwards. IR v0 has no code
    // address in data: no `func.addr`, and a global's initializer is a literal (RFC-0012 §4.1).
    let m = ir("global @g: u32 = 41\nglobal @h: u32 = 0\n\
         entry\nfn @main() -> u32 {\n^entry:\n  %slot = stack.alloc ptr<u32, private>\n\
           %a = global.addr @g\n  store %slot, %a\n  %p = load %slot\n  %v = load %p\n\
           %one = const u32 1\n  %r = add.wrap %v, %one\n  ret %r\n}\n");
    let p = prune(&m, &[]).unwrap();
    assert_eq!(names(&p).1, ["@g"]);
    let mut vm = Machine::new(&p, EmbeddedHost::new(0)).unwrap();
    assert_eq!(
        vm.run_entry().unwrap(),
        Outcome::Returned(Val::Int {
            v: 42,
            signed: false,
            bits: 32
        })
    );
}

#[test]
fn drop_glue_reached_only_through_collection_methods_is_kept() {
    // The frontend lowers drops and collection methods to plain calls: `@Vec<Conn>.clear`
    // runs `@drop.Conn` on each element, and the entry never names `@drop.Conn` itself. The
    // glue of an instance no kept code uses (`@drop.Other`, `@Vec<Other>.clear`) goes.
    let m = ir(&format!(
        "{}{}{}{}{}{}",
        leaf("@drop.Conn"),
        leaf("@drop.Other"),
        caller("", "@Vec<Conn>.clear", &["@drop.Conn"]),
        caller("", "@Vec<Other>.clear", &["@drop.Other"]),
        caller("", "@Vec<Conn>.drop", &["@Vec<Conn>.clear"]),
        caller("entry\n", "@main", &["@Vec<Conn>.drop"]),
    ));
    assert_eq!(
        kept_fns(&prune(&m, &[]).unwrap()),
        ["@drop.Conn", "@Vec<Conn>.clear", "@Vec<Conn>.drop", "@main"]
    );
}

#[test]
fn drop_glue_of_a_real_program_is_kept() {
    // The same through the frontend: `close` runs only as `Conn`'s destructor, reached from
    // the generated drop of `Vec<Conn>`.
    let src = "#[drop(close)] resource struct Conn { id: u32 }\n\
        fn close(c: Conn) { }\n\
        fn never() -> u32 { return 3; }\n\
        #[entry] fn main() -> u32 { var v: Vec<Conn> = Vec::new(); v.push(Conn { id: 1 }); return v.len(); }";
    let m = onuri_interp::front::compile_with(src, onuri_interp::front::Candidate::A)
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
    check(&m).unwrap();
    let p = prune(&m, &[]).unwrap();
    assert!(p.func("@close").is_some(), "{:?}", kept_fns(&p));
    assert!(p.func("@never").is_none(), "{:?}", kept_fns(&p));
    assert!(p.fns.len() < m.fns.len());
    let run = |m: &Module| {
        let mut vm = Machine::new(m, EmbeddedHost::new(0)).unwrap();
        (vm.run_entry().unwrap(), vm.stats.clone())
    };
    assert_eq!(run(&m), run(&p));
}

#[test]
fn recursion_and_cycles_terminate() {
    let m = ir(&format!(
        "{}{}{}{}",
        caller("", "@a", &["@b"]),
        caller("", "@b", &["@a"]),
        caller("", "@c", &["@c"]),
        caller("entry\n", "@main", &["@a"]),
    ));
    assert_eq!(kept_fns(&prune(&m, &[]).unwrap()), ["@a", "@b", "@main"]);
}

#[test]
fn survivors_keep_their_order() {
    let m = ir(&format!(
        "{}{}{}{}{}",
        leaf("@z"),
        leaf("@gone"),
        leaf("@a"),
        leaf("@m"),
        caller("entry\n", "@main", &["@m", "@a", "@z"]),
    ));
    assert_eq!(
        kept_fns(&prune(&m, &[]).unwrap()),
        ["@z", "@a", "@m", "@main"]
    );
}

#[test]
fn nothing_unused_means_the_same_module() {
    let m = ir(&format!(
        "global @g: u32 = 0\nextern fn @e() -> unit\n{}fn @f() -> unit {{\n^entry:\n  %p = global.addr @g\n  call_extern @e()\n  ret\n}}\n{}",
        leaf("@a"),
        caller("entry\n", "@main", &["@a", "@f"]),
    ));
    assert_eq!(prune(&m, &[]).unwrap(), m);
}

// ------------------------------------------------------------------ hard failure

#[test]
fn a_broken_root_list_fails_naming_both() {
    let m = ir(&format!(
        "{}{}",
        caller("", "@helper", &[]),
        caller("entry\n", "@main", &["@helper"]),
    ));
    // Drop `@helper` from the kept set, as a root list that missed it would.
    let mut k: Kept = reach(&m, &[]);
    k.fns.remove("@helper");
    let e = closed_in(&m, &k).unwrap_err();
    assert_eq!(e.kind, "internal");
    assert!(
        e.msg.contains("`@main` refers to function `@helper`"),
        "{e:?}"
    );
    assert!(e.extra.contains(&("fn", "@main".into())));
    assert!(e.extra.contains(&("ref", "@helper".into())));

    // The same on a built module: a global and an extern removed under a kept function.
    let m = ir("global @g: u32 = 0\nextern fn @e() -> unit\n\
         entry\nfn @main() -> unit {\n^entry:\n  %p = global.addr @g\n  call_extern @e()\n  ret\n}\n");
    let mut broken = m.clone();
    broken.globals.clear();
    let e = closed(&broken).unwrap_err();
    assert!(e.msg.contains("refers to global `@g`"), "{e:?}");
    let mut broken = m.clone();
    broken.externs.clear();
    let e = closed(&broken).unwrap_err();
    assert!(e.msg.contains("refers to extern `@e`"), "{e:?}");
    closed(&m).unwrap();
}

#[test]
fn roots_lists_every_kind() {
    let m = ir(&format!(
        "{}{}{}{}{}global @rt: u32 = 0\n",
        caller("entry\n", "@main", &[]),
        caller("cap(no_heap)\nhandler(interrupt(1))\n", "@irq", &[]),
        caller("cap(gpu)\nhandler(kernel)\n", "@k", &[]),
        caller("export(\"exp\")\n", "@exp", &[]),
        leaf("@other"),
    ));
    let r = prune::roots(&m, &["@rt", "@other"]);
    use prune::Ref;
    assert_eq!(
        r,
        [
            Ref::Fn("@main"),
            Ref::Fn("@irq"),
            Ref::Fn("@k"),
            Ref::Fn("@exp"),
            Ref::Global("@rt"),
            Ref::Fn("@other"),
        ]
    );
}

#[test]
fn a_reference_to_an_undefined_item_is_a_verify_error() {
    // Not the pass's failure but the producer's (the capability checker reports it too).
    let m = parse("onuri.ir 0\nentry\nfn @main() -> unit {\n^entry:\n  call @nope()\n  ret\n}\n")
        .unwrap();
    let e = prune(&m, &[]).unwrap_err();
    assert_eq!(
        (e.kind, e.msg.as_str()),
        ("verify", "unknown function `@nope`")
    );
}

#[test]
fn func_addr_is_an_edge() {
    // RFC-0014: `func.addr` names only exports, which are roots anyway; the edge is recorded so
    // the graph is closed under every reference.
    let m = ir(&format!(
        "{}{}export(\"on_create\")\nfn @on_create() -> unit {{\n^entry:\n  %f = func.addr @cb\n  ret\n}}\n",
        leaf("@unused"),
        caller("export(\"cb\")\n", "@cb", &[]),
    ));
    let insts: Vec<_> = m.fns[2].blocks[0].insts.iter().map(|i| &i.op).collect();
    assert_eq!(prune::refs(insts[0]), Some(prune::Ref::Fn("@cb")));
    let p = prune(&m, &[]).unwrap();
    assert_eq!(kept_fns(&p), ["@cb", "@on_create"]);
    closed(&p).unwrap();
}
