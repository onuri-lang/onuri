//! `Module::with_index` (issue #218): inside the call, `Module::func` and `Module::ext` answer
//! from a name index, and the answer is the linear search's: the first item of a name, `None`
//! for a missing one. The index ends with the call (also on unwind), so a module changed
//! afterwards, or another module put at the same address, is never answered from it. The
//! changes below keep the lists' buffer and length, so only a removed index gives the answers
//! checked here; run these in release too, where no debug assertion compares the answers.

use onuri_interp::ir::Module;
use onuri_interp::parse::parse;

fn ir(src: &str) -> Module {
    parse(&format!("onuri.ir 0\n{src}")).unwrap_or_else(|d| panic!("{}", d.to_json()))
}

const SRC: &str = "extern fn @e() -> unit
extern fn @e() -> u32
fn @f() -> unit {
^entry:
    ret
}
fn @f() -> u32 {
^entry:
    %x = const u32 1
    ret %x
}
fn @g() -> unit {
^entry:
    ret
}
";

/// The index in its list of what a lookup found.
fn at<T>(list: &[T], found: Option<&T>) -> Option<usize> {
    found.map(|x| list.iter().position(|y| std::ptr::eq(x, y)).unwrap())
}

fn lookups(m: &Module) -> [Option<usize>; 5] {
    [
        at(&m.fns, m.func("@f")),
        at(&m.fns, m.func("@g")),
        at(&m.fns, m.func("@h")),
        at(&m.externs, m.ext("@e")),
        at(&m.externs, m.ext("@x")),
    ]
}

#[test]
fn the_index_gives_the_linear_answer() {
    let m = ir(SRC);
    let plain = lookups(&m);
    // A duplicate name finds the first item, as `Iterator::find` does.
    assert_eq!(plain, [Some(0), Some(2), None, Some(0), None]);
    m.with_index(|| {
        assert_eq!(lookups(&m), plain);
        // A nested call for the same module, and one for another module, change nothing.
        let other = ir("fn @h() -> unit {\n^entry:\n    ret\n}\n");
        m.with_index(|| {
            other.with_index(|| {
                assert_eq!(lookups(&m), plain);
                assert_eq!(at(&other.fns, other.func("@h")), Some(0));
                assert!(other.func("@f").is_none());
            })
        });
        assert_eq!(lookups(&m), plain);
    });
}

/// Renamed and reordered in place: the lists keep their buffer and their length.
fn change(m: &mut Module) {
    m.fns[2].name = "@h".into();
    m.fns.swap(0, 1);
    m.externs[0].name = "@x".into();
}

/// What [`lookups`] gives after [`change`]: `@g` is gone and `@h` exists; the first `@e` is
/// now the second extern, and `@x` exists. An index of the old lists would miss `@h` and `@x`.
const CHANGED: [Option<usize>; 5] = [Some(0), None, Some(2), Some(1), Some(0)];

#[test]
fn no_index_outlives_its_call() {
    let mut m = ir(SRC);
    m.with_index(|| assert_eq!(lookups(&m), [Some(0), Some(2), None, Some(0), None]));
    change(&mut m);
    assert_eq!(lookups(&m), CHANGED);
    m.with_index(|| assert_eq!(lookups(&m), CHANGED));
}

#[test]
fn no_index_outlives_a_panic() {
    let mut m = ir(SRC);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        m.with_index(|| {
            assert_eq!(lookups(&m), [Some(0), Some(2), None, Some(0), None]);
            panic!("inside the index");
        })
    }));
    assert!(r.is_err());
    change(&mut m);
    assert_eq!(lookups(&m), CHANGED);
}

#[test]
fn a_new_module_at_the_same_address_is_not_answered_from_an_old_index() {
    // The same heap slot holds one module, then another, built on the first one's list
    // buffers (as an allocator may hand them out again) with the same lengths.
    let mut slot = Box::new(ir(SRC));
    let at_before = (
        std::ptr::from_ref::<Module>(&slot),
        slot.fns.as_ptr(),
        slot.externs.as_ptr(),
    );
    slot.with_index(|| assert_eq!(lookups(&slot), [Some(0), Some(2), None, Some(0), None]));
    let mut next = Module {
        fns: std::mem::take(&mut slot.fns),
        externs: std::mem::take(&mut slot.externs),
        ..Module::default()
    };
    change(&mut next);
    *slot = next;
    let at_after = (
        std::ptr::from_ref::<Module>(&slot),
        slot.fns.as_ptr(),
        slot.externs.as_ptr(),
    );
    assert_eq!(at_after, at_before);
    assert_eq!(lookups(&slot), CHANGED);
    slot.with_index(|| assert_eq!(lookups(&slot), CHANGED));
}
