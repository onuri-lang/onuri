//! Web L1 litmus (domains/web/VALUES.md), stage 0: the click counter on `host.web`.

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::interp::{Machine, Outcome, Val};
use onuri_interp::ir::{Module, Ty};
use onuri_interp::web::{WebHost, dispatch, ev, tag};

const L1: &str = include_str!("../../litmus/web/l1-counter.onu");

/// The imports the shim may provide (decision 10): DOM calls only, so no clock or random source.
const DOM_IMPORTS: &[&str] = &[
    "dom_body",
    "dom_create",
    "dom_append",
    "dom_replace",
    "dom_remove",
    "dom_release",
    "dom_set_text",
    "dom_listen",
    "dom_get_value",
    "dom_set_value",
];

fn module() -> Module {
    let m = compile_with(L1, Candidate::A).unwrap();
    check(&m).unwrap();
    m
}

/// W1: every export call must return within a step budget.
fn machine(m: &Module) -> Machine<'_, WebHost> {
    let mut vm = Machine::new(m, WebHost::new()).unwrap();
    vm.step_limit = Some(100_000);
    vm
}

fn init(vm: &mut Machine<'_, WebHost>) {
    assert_eq!(
        vm.call_export("init", vec![]).unwrap(),
        Outcome::Returned(Val::Unit)
    );
}

fn clicks(vm: &mut Machine<'_, WebHost>) -> i64 {
    match vm.call_export("clicks", vec![]).unwrap() {
        Outcome::Returned(Val::Int {
            v,
            signed: true,
            bits: 64,
        }) => v as i64,
        other => panic!("clicks gave {other:?}"),
    }
}

/// init, "+1" three times, "초기화", "+1" once.
fn script(vm: &mut Machine<'_, WebHost>) {
    init(vm);
    let plus = vm.host.the(tag::BUTTON, "+1");
    let reset = vm.host.the(tag::BUTTON, "초기화");
    for _ in 0..3 {
        dispatch(vm, plus, ev::CLICK).unwrap();
    }
    assert_eq!(
        vm.host.html(),
        "<span>횟수: 3</span><button>+1</button><button>초기화</button>"
    );
    dispatch(vm, reset, ev::CLICK).unwrap();
    dispatch(vm, plus, ev::CLICK).unwrap();
}

#[test]
fn l1_trace() {
    let m = module();
    let mut vm = machine(&m);
    script(&mut vm);
    assert_eq!(
        vm.host.trace,
        [
            "body 1",
            "create 2 span",
            "text 2 \"횟수: 0\"",
            "append 1 2",
            "create 3 button",
            "text 3 \"+1\"",
            "listen 3 click",
            "append 1 3",
            "create 4 button",
            "text 4 \"초기화\"",
            "listen 4 click",
            "append 1 4",
            "event 3 click",
            "text 2 \"횟수: 1\"",
            "event 3 click",
            "text 2 \"횟수: 2\"",
            "event 3 click",
            "text 2 \"횟수: 3\"",
            "event 4 click",
            "text 2 \"횟수: 0\"",
            "event 3 click",
            "text 2 \"횟수: 1\"",
        ]
    );
    assert_eq!(
        vm.host.html(),
        "<span>횟수: 1</span><button>+1</button><button>초기화</button>"
    );
    // W5: an i64 export (a BigInt in JS) gives the full count.
    assert_eq!(clicks(&mut vm), 5);
    vm.host.finish().unwrap();
    // W1, W6: no heap and no runtime-inserted work at all.
    assert_eq!(vm.stats.heap_ops, 0);
    assert_eq!(vm.stats.runtime_steps, 0);
}

#[test]
fn no_start_work() {
    // W2: no entry (so no start function), and instantiating runs nothing and calls no import.
    let m = module();
    assert!(m.fns.iter().all(|f| !f.attrs.entry));
    let vm = machine(&m);
    assert_eq!(vm.host.calls, 0);
    assert!(vm.host.trace.is_empty());
    assert_eq!(vm.stats, Default::default());
}

#[test]
fn exports_and_imports() {
    let m = module();
    // W7, W9: imports are DOM calls only (no markup call), and no clock or random source.
    for e in &m.externs {
        let name = e.name.trim_start_matches('@');
        assert!(DOM_IMPORTS.contains(&name), "import {name}");
    }
    // W5: the exports and their types are what the shim generator sees (`i64` as BigInt).
    let mut exports: Vec<(String, Vec<Ty>, Ty)> = m
        .fns
        .iter()
        .filter_map(|f| {
            f.attrs.export.as_ref().map(|s| {
                (
                    s.clone(),
                    f.params.iter().map(|(_, t)| t.clone()).collect(),
                    f.ret.clone(),
                )
            })
        })
        .collect();
    exports.sort_by(|a, b| a.0.cmp(&b.0));
    let int = |signed, bits| Ty::Int { signed, bits };
    assert_eq!(
        exports,
        [
            ("clicks".to_string(), vec![], int(true, 64)),
            ("init".to_string(), vec![], Ty::Unit),
            (
                "on_event".to_string(),
                vec![int(true, 32), int(false, 32)],
                Ty::Unit
            ),
        ]
    );
}

#[test]
fn deterministic() {
    // W7: the same events give the same trace.
    let m = module();
    let mut a = machine(&m);
    let mut b = machine(&m);
    script(&mut a);
    script(&mut b);
    assert_eq!(a.host.trace, b.host.trace);
    assert_eq!(a.stats, b.stats);
}

#[test]
fn init_twice_does_nothing() {
    let m = module();
    let mut vm = machine(&m);
    init(&mut vm);
    let n = vm.host.trace.len();
    init(&mut vm);
    assert_eq!(vm.host.trace.len(), n);
    assert_eq!(vm.host.live_nodes(), 4);
}

#[test]
fn events_on_unknown_nodes_are_ignored() {
    let m = module();
    let mut vm = machine(&m);
    init(&mut vm);
    let label = vm.host.find(tag::SPAN)[0];
    let n = vm.host.trace.len();
    // The shim only delivers events the program listens for; a direct call with another node
    // or kind changes nothing.
    let i32v = |v: i32| Val::Int {
        v: v as u32 as u64,
        signed: true,
        bits: 32,
    };
    let u32v = |v: u32| Val::Int {
        v: v as u64,
        signed: false,
        bits: 32,
    };
    for (node, kind) in [(label, ev::CLICK), (3, ev::INPUT), (99, ev::CLICK)] {
        vm.call_export("on_event", vec![i32v(node), u32v(kind)])
            .unwrap();
    }
    assert_eq!(vm.host.trace.len(), n);
    assert_eq!(clicks(&mut vm), 0);
    assert!(dispatch(&mut vm, label, ev::CLICK).is_err());
}

#[test]
fn export_arguments_are_type_checked() {
    let m = module();
    let mut vm = machine(&m);
    let e = vm
        .call_export(
            "on_event",
            vec![
                Val::Int {
                    v: 3,
                    signed: false,
                    bits: 32,
                },
                Val::Int {
                    v: 1,
                    signed: false,
                    bits: 32,
                },
            ],
        )
        .unwrap_err();
    assert!(e.msg.contains("parameter `node`"), "{e:?}");
    assert!(vm.call_export("main", vec![]).is_err());
}

#[test]
fn unused_text_library_is_removed() {
    // W8 (RFC-0012 §4.9, ADR-0012 step 1): the v0 frontend still links the whole text library
    // into a program that uses text, but `ir::prune` removes what no export reaches before
    // the interpreter and every backend see the module. L1 reaches none of the library.
    use onuri_interp::ir::prune;
    let m = module();
    let text_fns = m.fns.iter().filter(|f| f.name.contains("text.")).count();
    assert_eq!((m.fns.len(), text_fns), (21, 15));
    let p = prune(&m, &[]).unwrap();
    assert_eq!(p.fns.len(), 6);
    assert!(
        p.fns.iter().all(|f| !f.name.contains("text.")),
        "{:?}",
        p.fns.iter().map(|f| &f.name).collect::<Vec<_>>()
    );
    // Every export survives, and every import left is one a kept function calls.
    let exports =
        |m: &onuri_interp::ir::Module| m.fns.iter().filter(|f| f.attrs.export.is_some()).count();
    assert_eq!(exports(&p), exports(&m));
    assert!(
        p.externs
            .iter()
            .all(|e| DOM_IMPORTS.contains(&e.name.trim_start_matches('@')))
    );
    // Running the pruned module gives the same trace.
    let run = |m: &onuri_interp::ir::Module| {
        let mut vm = machine(m);
        script(&mut vm);
        (vm.host.trace.clone(), clicks(&mut vm))
    };
    assert_eq!(run(&m), run(&p));
}
