//! The interpreter's memory objects share their allocation type (`Obj::ty`, issue #179 N-b):
//! remembering it for `Memory::extent` (ADR-0034 decision 3) costs no copy of the type per
//! allocation, and changes neither a result nor a metered step.

use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{Machine, Outcome, Val, with_stack};

/// A call loop whose callee has struct locals of a deep type: four allocations per call.
const STRUCT_LOCALS: &str = "
struct In { a: u32, b: u32, c: [u32; 8] }
struct Mid { x: In, y: In, w: In, v: In }
struct Big { p: Mid, q: Mid, r: Mid, s: Mid }

fn work(i: u32) -> u32 {
    var a = In { a: i, b: 1, c: [0u32; 8] };
    var b = In { a: 2, b: i, c: [1u32; 8] };
    var m = Mid { x: a, y: b, w: a, v: b };
    var g = Big { p: m, q: m, r: m, s: m };
    g.p.x.a = g.q.y.b + 1;
    return g.p.x.a + m.v.b + a.c[3] + b.c[2];
}

#[entry]
fn main() -> u32 {
    var i = 0u32;
    var s = 0u32;
    while i < 2000 {
        s = (s + work(i)) % 1000003;
        i += 1;
    }
    return s;
}
";

#[test]
fn a_struct_local_loop_keeps_its_result_and_its_metered_steps() {
    let m = compile_with(STRUCT_LOCALS, Candidate::A).unwrap();
    let (out, steps) = with_stack(|| {
        let mut vm = Machine::new(&m, EmbeddedHost::new(1)).unwrap();
        vm.step_limit = Some(u64::MAX);
        let out = vm.run_entry().unwrap();
        (out, vm.steps())
    });
    let Outcome::Returned(Val::Int { v, .. }) = out else {
        panic!("{out:?}");
    };
    // 2 * i + 2 summed over 0..2000, reduced by the modulus.
    assert_eq!(v, (2 * (1999 * 2000 / 2) + 2 * 2000) % 1000003);
    // Pinned on `6c21d63` (a copy of the type per allocation) and unchanged by sharing it.
    assert_eq!(steps, STEPS);
}

const STEPS: u64 = 506_010;
