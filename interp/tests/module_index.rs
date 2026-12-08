//! `Module::index_scope` (issue #218): inside a scope, `Module::func` and `Module::ext` answer
//! from a name index, and the answer is the linear search's: the first item of a name, `None`
//! for a missing one. Outside every scope (after the guard drops, or for another module) they
//! search the lists as they are now, so a change made after a scope closed is seen.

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
fn a_scope_gives_the_linear_answer() {
    let m = ir(SRC);
    let plain = lookups(&m);
    // A duplicate name finds the first item, as `Iterator::find` does.
    assert_eq!(plain, [Some(0), Some(2), None, Some(0), None]);
    let _ix = m.index_scope();
    assert_eq!(lookups(&m), plain);
    // A nested scope of the same module, and a scope of another module, change nothing.
    let other = ir("fn @h() -> unit {\n^entry:\n    ret\n}\n");
    {
        let _a = m.index_scope();
        let _b = other.index_scope();
        assert_eq!(lookups(&m), plain);
        assert_eq!(at(&other.fns, other.func("@h")), Some(0));
        assert_eq!(other.func("@f").map(|f| &f.name), None);
    }
    assert_eq!(lookups(&m), plain);
}

#[test]
fn a_closed_scope_leaves_no_stale_index() {
    let mut m = ir(SRC);
    {
        let _ix = m.index_scope();
        assert_eq!(lookups(&m), [Some(0), Some(2), None, Some(0), None]);
    }
    // Renamed, reordered and removed after the scope closed: the lookups see the new lists,
    // with or without a new scope.
    m.fns[2].name = "@h".into();
    m.fns.swap(0, 1);
    m.externs.remove(0);
    let want = [Some(0), None, Some(2), Some(0), None];
    assert_eq!(lookups(&m), want);
    let _ix = m.index_scope();
    assert_eq!(lookups(&m), want);
}
