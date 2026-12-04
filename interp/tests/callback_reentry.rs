//! #161: a function whose address foreign code may get (a callback handed to an extern,
//! stored in a `#[layout(c)]` table, passed on through a wrapper, any address-taken function
//! of a C library) may be called by foreign code during any extern call, like an `#[export]`.
//! So it is an enterable root of rule B (RFC-0012 §4.7.3 B3: `foreign_call_under_global_borrow`)
//! and part of the IR check's foreign summary (RFC-0013 §8.3.3: `reentry_conflict`). Before,
//! both checkers accepted a view of `G` held across `ext_call()` while the registered callback
//! clears `G`: a stale read under the borrow fuzzer's host.

use onuri_interp::Diag;
use onuri_interp::front::{Candidate, borrowck};

const PRE: &str = "extern fn output(v: u32);
extern fn ext_call();
global var G: FixedVec<u32, 4> = FixedVec::new();
fn cb() { G.clear(); }
fn quiet() { output(5); }
";

fn rule(d: &Diag) -> String {
    d.extra
        .iter()
        .find(|(k, _)| *k == "rule")
        .map_or_else(|| d.msg.clone(), |(_, v)| v.clone())
}

fn program(decls: &str, body: &str) -> String {
    format!("{PRE}{decls}\n#[entry] fn main() {{\n    let _ = G.push(1);\n{body}\n}}\n")
}

/// The view held across the extern call.
const HELD: &str = "    let s = G.as_slice();\n    unsafe { ext_call(); }\n    output(s[0]);";

#[test]
fn a_callback_foreign_code_may_get_is_an_entry() {
    let lib = "extern fn output(v: u32);
extern fn ext_call();
global var G: FixedVec<u32, 4> = FixedVec::new();
fn cb() { G.clear(); }
#[export(\"go\")] pub fn go() {
    let _ = G.push(1);
    let f: unsafe fn() = cb;
    let s = G.as_slice();
    unsafe { ext_call(); }
    unsafe { output(s[0]); }
}
";
    let cases: Vec<(&str, String, bool)> = vec![
        // The issue's program: handed to an extern.
        (
            "register",
            program(
                "extern fn register(f: unsafe fn());",
                &format!("    unsafe {{ register(cb); }}\n{HELD}"),
            ),
            false,
        ),
        // Passed on through a wrapper.
        (
            "wrapper",
            program(
                "extern fn register(f: unsafe fn());\nfn reg(f: unsafe fn()) { unsafe { register(f); } }",
                &format!("    reg(cb);\n{HELD}"),
            ),
            false,
        ),
        // `Option<unsafe fn()>` in a `#[layout(c)]` table (a NativeActivity callback table).
        (
            "table",
            program(
                "#[layout(c)] struct Tab { on: Option<unsafe fn()>, n: u32 }",
                &format!("    var t = Tab {{ on: Some(cb), n: 0 }};\n{HELD}\n    output(t.n);"),
            ),
            false,
        ),
        // Stored into the table's field later.
        (
            "table field",
            program(
                "#[layout(c)] struct Tab { on: Option<unsafe fn()>, n: u32 }",
                &format!(
                    "    var t = Tab {{ on: None, n: 0 }};\n    t.on = Some(cb);\n{HELD}\n    output(t.n);"
                ),
            ),
            false,
        ),
        // Any address-taken function of a C library.
        ("C library", lib.to_string(), true),
    ];
    for (what, src, lib) in &cases {
        let sh = borrowck::shadow(src, Candidate::A, *lib);
        let old = sh.old.as_ref().expect_err(what);
        assert_eq!(
            rule(old),
            "foreign_call_under_global_borrow",
            "{what}: {}",
            old.to_json()
        );
        let ir = sh.ir.as_ref().unwrap_or_else(|| panic!("{what}: no IR"));
        assert!(
            ir.iter()
                .any(|d| rule(d) == "reentry_conflict" && d.msg.contains("@G")),
            "{what}: {ir:?}"
        );
    }
}

#[test]
fn callbacks_that_cannot_reenter_with_the_view_stay_accepted() {
    for (what, src) in [
        // The registered callback does not touch `G`.
        (
            "quiet callback",
            program(
                "extern fn register(f: unsafe fn());",
                &format!("    unsafe {{ register(quiet); }}\n{HELD}"),
            ),
        ),
        // A copy, not a view, is held across the call.
        (
            "copy",
            program(
                "extern fn register(f: unsafe fn());",
                "    unsafe { register(cb); }\n    let x = G[0];\n    unsafe { ext_call(); }\n    output(x);",
            ),
        ),
    ] {
        let sh = borrowck::shadow(&src, Candidate::A, false);
        assert!(sh.old.is_ok(), "{what}: {}", sh.old.unwrap_err().to_json());
        assert_eq!(sh.ir_accepts(), Some(true), "{what}: {:?}", sh.ir);
    }
}

/// Review of #162: routes the frontend cannot follow by name (a local, a call result, an array
/// element, a field set through a `&mut` parameter, a raw pointer to a table handed to C). The
/// frontend counts every function used as a value as an entry; the IR check follows
/// `foreign_route`. `k4` hands over `quiet`, which does not touch `G`: accepted.
#[test]
fn every_route_to_foreign_code_counts() {
    let k1 = r#"// reenter: @cb
extern fn output(v: u32);
extern fn ext_call();
global var G: FixedVec<u32, 4> = FixedVec::new();
fn cb() { G.clear(); }
fn quiet() { output(5); }
#[layout(c)] struct Tab { on: Option<unsafe fn()>, n: u32 }
extern fn give(t: *Tab);
#[entry] fn main() {
    let _ = G.push(1);
    let f: unsafe fn() = cb;
    var t = Tab { on: None, n: 0 };
    t.on = Some(f);
    unsafe { give(addr_of(t)); }
    let s = G.as_slice();
    unsafe { ext_call(); }
    output(s[0]);
}
"#;
    let k2 = r#"// reenter: @cb
extern fn output(v: u32);
extern fn ext_call();
global var G: FixedVec<u32, 4> = FixedVec::new();
fn cb() { G.clear(); }
fn quiet() { output(5); }
#[layout(c)] struct Tab { on: Option<unsafe fn()>, n: u32 }
extern fn give(t: *Tab);
fn pick() -> unsafe fn() { return cb; }
#[entry] fn main() {
    let _ = G.push(1);
    var t = Tab { on: None, n: 0 };
    t.on = Some(pick());
    unsafe { give(addr_of(t)); }
    let s = G.as_slice();
    unsafe { ext_call(); }
    output(s[0]);
}
"#;
    let k3 = r#"// reenter: @cb
extern fn output(v: u32);
extern fn ext_call();
global var G: FixedVec<u32, 4> = FixedVec::new();
fn cb() { G.clear(); }
fn quiet() { output(5); }
#[layout(c)] struct Tab { on: Option<unsafe fn()>, n: u32 }
extern fn give(t: *Tab);
#[entry] fn main() {
    let _ = G.push(1);
    var fs: [unsafe fn(); 1] = [quiet];
    fs[0] = cb;
    var t = Tab { on: None, n: 0 };
    t.on = Some(fs[0]);
    unsafe { give(addr_of(t)); }
    let s = G.as_slice();
    unsafe { ext_call(); }
    output(s[0]);
}
"#;
    let k4 = r#"// reenter: @quiet
extern fn output(v: u32);
extern fn ext_call();
global var G: FixedVec<u32, 4> = FixedVec::new();
fn cb() { G.clear(); }
fn quiet() { output(5); }
#[layout(c)] struct Tab { on: Option<unsafe fn()>, n: u32 }
extern fn give(t: *Tab);
#[entry] fn main() {
    let _ = G.push(1);
    let f: unsafe fn() = quiet;
    var t = Tab { on: None, n: 0 };
    t.on = Some(f);
    unsafe { give(addr_of(t)); }
    let s = G.as_slice();
    unsafe { ext_call(); }
    output(s[0]);
}
"#;
    let k5 = r#"// reenter: @cb
extern fn output(v: u32);
extern fn ext_call();
global var G: FixedVec<u32, 4> = FixedVec::new();
fn cb() { G.clear(); }
fn quiet() { output(5); }
#[layout(c)] struct Tab { on: Option<unsafe fn()>, n: u32 }
extern fn give(t: *Tab);
#[entry] fn main() {
    let _ = G.push(1);
    let f: unsafe fn() = cb;
    unsafe { var t = Tab { on: Some(f), n: 0 }; give(addr_of(t)); }
    let s = G.as_slice();
    unsafe { ext_call(); }
    output(s[0]);
}
"#;
    let k6 = r#"// reenter: @cb
extern fn output(v: u32);
extern fn ext_call();
global var G: FixedVec<u32, 4> = FixedVec::new();
fn cb() { G.clear(); }
fn quiet() { output(5); }
#[layout(c)] struct Tab { on: Option<unsafe fn()>, n: u32 }
extern fn give(t: *Tab);
fn hand(t: &mut Tab, f: unsafe fn()) { t.on = Some(f); }
#[entry] fn main() {
    let _ = G.push(1);
    var t = Tab { on: None, n: 0 };
    hand(&mut t, cb);
    unsafe { give(addr_of(t)); }
    let s = G.as_slice();
    unsafe { ext_call(); }
    output(s[0]);
}
"#;
    for (what, src) in [("k1", k1), ("k2", k2), ("k3", k3), ("k5", k5), ("k6", k6)] {
        let sh = borrowck::shadow(src, Candidate::A, false);
        let old = sh.old.as_ref().expect_err(what);
        assert_eq!(
            rule(old),
            "foreign_call_under_global_borrow",
            "{what}: {}",
            old.to_json()
        );
        let ir = sh.ir.as_ref().unwrap();
        assert!(
            ir.iter().any(|d| rule(d) == "reentry_conflict"),
            "{what}: {ir:?}"
        );
    }
    let sh = borrowck::shadow(k4, Candidate::A, false);
    assert!(sh.old.is_ok(), "k4: {:?}", sh.old);
    assert_eq!(sh.ir_accepts(), Some(true), "k4: {:?}", sh.ir);
    // A function pointer used only inside the program: the frontend cannot tell, so it counts
    // `cb` as an entry and rejects; the IR check sees no route to foreign code and accepts
    // (recorded in `disagree.txt` as `att161_internal`).
    let internal = program("", &format!("    let f: fn() = cb;\n    f();\n{HELD}"));
    let sh = borrowck::shadow(&internal, Candidate::A, false);
    assert_eq!(
        rule(sh.old.as_ref().unwrap_err()),
        "foreign_call_under_global_borrow"
    );
    assert_eq!(sh.ir_accepts(), Some(true), "{:?}", sh.ir);
}
