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
        // A function pointer used only inside the program: nothing hands it to foreign code.
        (
            "internal pointer",
            program("", &format!("    let f: fn() = cb;\n    f();\n{HELD}")),
        ),
    ] {
        let sh = borrowck::shadow(&src, Candidate::A, false);
        assert!(sh.old.is_ok(), "{what}: {}", sh.old.unwrap_err().to_json());
        assert_eq!(sh.ir_accepts(), Some(true), "{what}: {:?}", sh.ir);
    }
}
