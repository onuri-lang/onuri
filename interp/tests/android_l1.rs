//! Android L1 litmus (domains/android/VALUES.md), stage 0, on host.android for candidates A, B, C.

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::{AndroidHost, event::*};
use onuri_interp::interp::{Machine, Outcome};

const B: &str = include_str!("../../litmus/android/l1-touch.b.onu");
const A: &str = include_str!("../../litmus/android/l1-touch.a.onu");

/// create, resume, touch x3, pause, resume, touch, destroy (while resumed).
fn script() -> Vec<u32> {
    vec![
        CREATE, RESUME, TOUCH, TOUCH, TOUCH, PAUSE, RESUME, TOUCH, DESTROY,
    ]
}

fn run(src: &str, cand: Candidate, events: Vec<u32>) -> Result<AndroidHost, onuri_interp::Diag> {
    let m = compile_with(src, cand).unwrap();
    check(&m).unwrap();
    let mut vm = Machine::new(&m, AndroidHost::new(events)).unwrap();
    let out = vm.run_entry()?;
    assert!(matches!(out, Outcome::Returned(_)));
    assert_eq!(vm.stats.heap_ops, 0);
    assert_eq!(vm.stats.runtime_steps, 0); // A6
    vm.host
        .finish()
        .map_err(|m| onuri_interp::Diag::new("host", 0, m))?;
    Ok(vm.host)
}

fn expect_trace(h: &AndroidHost) {
    // Surface 1: initial color 0, then 1, 2, 3; surface 2 after resume: color 3 again, then 0.
    assert_eq!(
        h.fills,
        vec![(1, 0), (1, 1), (1, 2), (1, 3), (2, 3), (2, 0)]
    );
    // Both surfaces released exactly once (A4), the second one on DESTROY.
    assert_eq!(h.released, vec![1, 2]);
}

#[test]
fn l1_candidate_b() {
    expect_trace(&run(B, Candidate::B, script()).unwrap());
}

#[test]
fn l1_candidate_a() {
    expect_trace(&run(A, Candidate::A, script()).unwrap());
}

#[test]
fn l1_candidate_c_runs_the_b_program() {
    expect_trace(&run(B, Candidate::C, script()).unwrap());
}

#[test]
fn destroy_after_pause_releases_once() {
    let h = run(B, Candidate::B, vec![CREATE, RESUME, TOUCH, PAUSE, DESTROY]).unwrap();
    assert_eq!(h.fills, vec![(1, 0), (1, 1)]);
    assert_eq!(h.released, vec![1]);
}

#[test]
fn holding_the_surface_past_pause_is_caught() {
    // Without the destructor the surface is never released: the host reports A4.
    let leaky = B.replace("#[drop(release)] resource struct", "resource struct");
    let e = run(&leaky, Candidate::B, script())
        .err()
        .expect("must fail");
    assert!(e.msg.contains("A4"), "{e:?}");
}

#[test]
fn surface_held_at_destroy_is_caught() {
    let leaky = B.replace("#[drop(release)] resource struct", "resource struct");
    let e = run(&leaky, Candidate::B, vec![CREATE, RESUME, TOUCH, DESTROY])
        .err()
        .expect("must fail");
    assert!(e.msg.contains("still held at DESTROY"), "{e:?}");
}

#[test]
fn returning_before_destroy_is_caught() {
    // Exiting on PAUSE leaves DESTROY unhandled.
    let early = B.replace(
        "} else if ev == 3 {\n                    break;",
        "} else if ev == 3 {\n                    return;",
    );
    assert_ne!(early, B);
    let e = run(
        &early,
        Candidate::B,
        vec![CREATE, RESUME, TOUCH, PAUSE, DESTROY],
    )
    .err()
    .expect("must fail");
    assert!(e.msg.contains("not handled"), "{e:?}");
}

#[test]
#[should_panic(expected = "invalid lifecycle script")]
fn invalid_scripts_are_rejected() {
    AndroidHost::new(vec![CREATE, PAUSE, DESTROY]);
}
