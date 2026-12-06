//! RFC-0011 core step 3, the import half: `#[import(c = "lib.so")] extern fn name(…) -> T;`
//! (section 4.5) and the IR attribute `import("lib", "sym")` (section 7). ADR-0043.
//!
//! An import is a trust point, not a safe function: this file shows that no safe code calls
//! one or takes its address (section 4.10 and N1), that its result cannot be dropped
//! unnoticed (S4), that a call of one counts as foreign code whatever its name (N9), and that
//! the attribute names exactly one symbol of one library file. The dynamic binding
//! (`DT_NEEDED`, `.dynsym`, PLT/GOT) and its execution are in `cg-a64/tests/import_c.rs`.

use onuri_interp::Diag;
use onuri_interp::check::{check, verify};
use onuri_interp::front::{Candidate, compile_library, compile_with, modules};
use onuri_interp::host::TaskHost;
use onuri_interp::interp::{Machine, Outcome, Val};
use onuri_interp::ir::Module;
use onuri_interp::parse::parse;

fn rule(d: &Diag) -> String {
    d.extra
        .iter()
        .find(|(k, _)| *k == "rule")
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

fn exe(src: &str) -> Result<Module, Diag> {
    compile_with(src, Candidate::A)
}

fn lib(src: &str) -> Result<Module, Diag> {
    compile_library(src, Candidate::A)
}

/// `src` is rejected, as an executable and as a C library, with `want` (the `rule` key or the
/// diagnostic kind).
fn rejects(src: &str, want: &str) -> Diag {
    let mut last = None;
    for (how, r) in [("executable", exe(src)), ("library", lib(src))] {
        let d = match r {
            Ok(_) => panic!("accepted as {how}, want {want}:\n{src}"),
            Err(d) => d,
        };
        assert!(
            rule(&d) == want || d.kind == want,
            "{how}: want {want}, got {}\n{src}",
            d.to_json()
        );
        last = Some(d);
    }
    last.unwrap()
}

fn accepts(m: Result<Module, Diag>) -> Module {
    let m = m.unwrap_or_else(|d| panic!("{}", d.to_json()));
    verify(&m).unwrap_or_else(|e| panic!("{e:?}"));
    check(&m).unwrap_or_else(|e| panic!("{e:?}"));
    m
}

/// An executable and a library around the same import and body.
fn program(decl: &str, body: &str) -> String {
    format!(
        "{decl}\n#[export(\"run\")]\npub fn run(a: u32) -> u32 {{\n    {body}\n}}\n#[entry]\nfn main() -> u32 {{ return run(1); }}\n"
    )
}

const GETPID: &str = "#[import(c = \"libc.so\")]\nextern fn getpid() -> i32;";
const RELEASE: &str = "#[import(c = \"libandroid.so\")]\nextern fn ANativeWindow_release(w: u64);";

#[test]
fn the_rfc_form_gives_an_ir_import() {
    // RFC-0011 4.5: "`DT_NEEDED` for the library, the symbol is the function name".
    for m in [
        accepts(exe(&program(
            RELEASE,
            "unsafe { ANativeWindow_release(7u64); } return a;",
        ))),
        accepts(lib(&program(
            RELEASE,
            "unsafe { ANativeWindow_release(7u64); } return a;",
        ))),
    ] {
        let e = m.ext("@ANativeWindow_release").expect("the extern");
        assert_eq!(
            e.attrs.import,
            Some(("libandroid.so".into(), "ANativeWindow_release".into()))
        );
    }
    // A plain `extern fn` carries none: it is what it was, a function the host provides.
    let m = accepts(exe(
        "extern fn output(v: u32);\n#[entry]\nfn main() { output(1); }\n",
    ));
    assert_eq!(m.ext("@output").unwrap().attrs.import, None);
}

#[test]
fn no_safe_code_calls_an_import_or_takes_its_address() {
    // Section 4.10: "Calling any C import, or taking its address, outside `unsafe`":
    // `unsafe_required`. In an executable a plain extern with scalar arguments is a safe call
    // (a runtime function); an import never is, whatever its arguments.
    for body in [
        "let p = getpid(); return a;",
        "if a > 0 { let p = getpid(); } return a;",
        "let p = helper(); return a;",
    ] {
        let src = format!(
            "{}\nfn helper() -> i32 {{ return getpid(); }}\n",
            program(GETPID, body)
        );
        let d = rejects(&src, "unsafe_required");
        assert!(d.msg.contains("C import `getpid`"), "{}", d.to_json());
        assert!(d.extra.iter().any(|(k, _)| *k == "fix"), "{}", d.to_json());
    }
    // With no result and no pointer argument too.
    rejects(
        &program(RELEASE, "ANativeWindow_release(7u64); return a;"),
        "unsafe_required",
    );
    // Its address (N1, B6-2): `unsafe_required` outside `unsafe`; inside, IR has no form for
    // it yet, so there is no value of it at all.
    rejects(
        &program(GETPID, "let f: unsafe fn() -> i32 = getpid; return a;"),
        "unsafe_required",
    );
    rejects(
        &program(
            GETPID,
            "unsafe { let f: unsafe fn() -> i32 = getpid; } return a;",
        ),
        "not_in_v0",
    );
    // `export_addr` takes an export, never an import.
    for src in [
        program(GETPID, "let x = export_addr(getpid); return a;"),
        program(GETPID, "unsafe { let x = export_addr(getpid); } return a;"),
    ] {
        assert!(exe(&src).is_err() && lib(&src).is_err(), "{src}");
    }
    // Inside `unsafe` the call is accepted, in both kinds of program.
    let ok = program(
        GETPID,
        "let p = unsafe { getpid() }; if p == 0 { return 0; } return a;",
    );
    accepts(exe(&ok));
    accepts(lib(&ok));
}

#[test]
fn the_result_of_an_import_is_must_use() {
    // Section 4.5, "Must use" (S4): no `#[must_use]` written.
    let d = rejects(
        &program(GETPID, "unsafe { getpid(); } return a;"),
        "unused_result",
    );
    assert!(d.msg.contains("getpid"), "{}", d.to_json());
    // Discarded on purpose, or used.
    for body in [
        "unsafe { let _ = getpid(); } return a;",
        "let p = unsafe { getpid() }; if p > 0 { return a; } return 0;",
    ] {
        accepts(exe(&program(GETPID, body)));
    }
    // An import that returns nothing has nothing to use.
    accepts(exe(&program(
        RELEASE,
        "unsafe { ANativeWindow_release(1u64); } return a;",
    )));
}

#[test]
fn the_attribute_names_one_symbol_of_one_library_file() {
    // Where it may stand.
    for src in [
        "#[import(c = \"libc.so\")]\nfn f() -> u32 { return 1; }\n#[entry]\nfn main() -> u32 { return f(); }\n",
        "#[import(c = \"libc.so\")]\npub fn f() -> u32 { return 1; }\n#[entry]\nfn main() -> u32 { return f(); }\n",
        "#[import(c = \"libc.so\")]\nglobal var G: u32 = 0;\n#[entry]\nfn main() -> u32 { return 1; }\n",
        "#[import(c = \"libc.so\")]\nstruct S { a: u32 }\n#[entry]\nfn main() -> u32 { return 1; }\n",
        "#[import(c = \"libc.so\")]\n#[import(c = \"libm.so\")]\nextern fn getpid() -> i32;\n#[entry]\nfn main() -> u32 { return 1; }\n",
    ] {
        rejects(src, "import_form");
    }
    // The library is a file name: never a path, never empty, never a name a linker could not
    // have written into `DT_NEEDED`.
    for lib in [
        "",
        "/system/lib64/libc.so",
        "../libc.so",
        "lib/libc.so",
        ".",
        "..",
        ".hidden.so",
        "-lc",
        "lib c.so",
        "libc.so\\0",
        "libc.so\\n",
        "lib\\\"c.so",
        "libç.so",
        "lib$ORIGIN.so",
    ] {
        let src = format!(
            "#[import(c = \"{lib}\")]\nextern fn getpid() -> i32;\n#[entry]\nfn main() -> u32 {{ return 1; }}\n"
        );
        let d = match exe(&src) {
            Ok(_) => panic!("accepted {lib:?}"),
            Err(d) => d,
        };
        // An escape the lexer refuses is a parse error of its own; everything else is this rule.
        assert!(
            rule(&d) == "import_form" || d.kind == "parse" || d.kind == "lex",
            "{lib:?}: {}",
            d.to_json()
        );
    }
    let long = format!(
        "#[import(c = \"{}.so\")]\nextern fn getpid() -> i32;\n#[entry]\nfn main() -> u32 {{ return 1; }}\n",
        "a".repeat(300)
    );
    rejects(&long, "import_form");
    // The other bindings of section 4.5 are not this step.
    for key in ["js", "js_method", "js_get", "js_set"] {
        rejects(
            &format!(
                "#[import({key} = \"x\")]\nextern fn f() -> u32;\n#[entry]\nfn main() -> u32 {{ return 1; }}\n"
            ),
            "not_in_v0",
        );
    }
    for form in [
        "#[import(jni = \"x\")]",
        "#[import(rust = \"x\")]",
        "#[import(c)]",
        "#[import(\"libc.so\")]",
        "#[import(c = libc)]",
        "#[import(c = 1)]",
    ] {
        let src = format!(
            "{form}\nextern fn getpid() -> i32;\n#[entry]\nfn main() -> u32 {{ return 1; }}\n"
        );
        assert!(exe(&src).is_err(), "{form}");
    }
    // The `Map` seed is the runtime's own routine in every image (ADR-0030).
    rejects(
        "#[import(c = \"libc.so\")]\nextern fn rand_seed() -> u64;\n#[entry]\nfn main() -> u32 { return 1; }\n",
        "runtime_import_signature",
    );
}

#[test]
fn an_import_is_foreign_code_whatever_its_name() {
    // `output(u32)` is a runtime function of an executable: a call of it never re-enters the
    // program, so a borrow of a `global var` may be live across it. The C function `output` of
    // a library is foreign code that may call back into an export (N9), also under that name
    // and signature.
    let prog = |decl: &str, call: &str| {
        format!(
            "{decl}\nglobal var G: FixedVec<u32, 4> = FixedVec::new();\n#[export(\"poke\")]\npub fn poke() {{ G.clear(); }}\n#[entry]\nfn main() -> u32 {{\n    let _ = G.push(4);\n    let s = G.as_slice();\n    {call}\n    return s[0];\n}}\n"
        )
    };
    accepts(exe(&prog("extern fn output(v: u32);", "output(1);")));
    let d = exe(&prog(
        "#[import(c = \"libc.so\")]\nextern fn output(v: u32);",
        "unsafe { output(1); }",
    ))
    .expect_err("a foreign call under a borrow of a global");
    assert!(
        matches!(
            rule(&d).as_str(),
            "global_borrow_call" | "foreign_call_under_global_borrow"
        ),
        "{}",
        d.to_json()
    );
}

#[test]
fn the_interpreter_runs_an_import_through_its_host() {
    // The interpreter has no loader: the host stands for the library, by the symbol.
    let m = accepts(exe(
        "#[import(c = \"libhost.so\")]\nextern fn output(v: u32);\n#[entry]\nfn main() -> u32 { unsafe { output(41); } return 1; }\n",
    ));
    let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
    assert!(matches!(
        vm.run_entry().unwrap(),
        Outcome::Returned(Val::Int { v: 1, .. })
    ));
    assert_eq!(vm.host.output, [41]);
    // A symbol no host provides is an error that names it, never a silent no-op.
    let m = accepts(exe(&program(
        GETPID,
        "let p = unsafe { getpid() }; if p == 0 { return 0; } return a;",
    )));
    let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
    let e = vm.run_entry().expect_err("no host function");
    assert!(e.to_json().contains("getpid"), "{}", e.to_json());
}

#[test]
fn every_file_binds_a_symbol_to_the_same_library() {
    // Externs are not namespaced: each file that calls one declares it (RFC-0008 4.3), and
    // the program has one IR declaration. Two libraries for one symbol are an error.
    let files = |other: &str| {
        vec![
            (
                "main.onu".to_string(),
                "use pkg::a::f;\n#[import(c = \"libc.so\")]\nextern fn getpid() -> i32;\n#[entry]\nfn main() -> u32 { let _ = unsafe { getpid() }; return f(); }\n".to_string(),
            ),
            (
                "a.onu".to_string(),
                format!(
                    "{other}\nextern fn getpid() -> i32;\npub fn f() -> u32 {{ let _ = unsafe {{ getpid() }}; return 1; }}\n"
                ),
            ),
        ]
    };
    let ok = modules::compile_package(&files("#[import(c = \"libc.so\")]"), Candidate::A)
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
    assert_eq!(
        ok.module.ext("@getpid").unwrap().attrs.import,
        Some(("libc.so".into(), "getpid".into()))
    );
    for other in ["#[import(c = \"libm.so\")]", ""] {
        let d = match modules::compile_package(&files(other), Candidate::A) {
            Ok(_) => panic!("accepted {other:?}"),
            Err(d) => d,
        };
        assert!(d.to_json().contains("#[import(c ="), "{}", d.to_json());
    }
}

#[test]
fn the_ir_attribute_is_checked_by_the_verifier() {
    let ir = |attr: &str, item: &str| {
        format!(
            "onuri.ir 0\n\n{attr}\n{item}\n\nentry\nfn @main() -> u32 {{\n^entry:\n    %r = const u32 1\n    ret %r\n}}\n"
        )
    };
    // The text form of section 7 parses to the attribute.
    let m = parse(&ir(
        "import(\"libc.so\", \"getpid\")",
        "extern fn @getpid() -> i32",
    ))
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    assert_eq!(
        m.ext("@getpid").unwrap().attrs.import,
        Some(("libc.so".into(), "getpid".into()))
    );
    verify(&m).unwrap_or_else(|e| panic!("{e:?}"));
    // The symbol is the extern's own name; the library is a file name; a function with a
    // body is not imported.
    for (attr, item, want) in [
        (
            "import(\"libc.so\", \"getppid\")",
            "extern fn @getpid() -> i32",
            "own symbol",
        ),
        (
            "import(\"/lib/libc.so\", \"getpid\")",
            "extern fn @getpid() -> i32",
            "not a path",
        ),
        (
            "import(\"\", \"getpid\")",
            "extern fn @getpid() -> i32",
            "not a path",
        ),
        (
            "import(\"..\", \"getpid\")",
            "extern fn @getpid() -> i32",
            "not a path",
        ),
        (
            "import(\"libc.so\", \"f\")",
            "fn @f() -> u32 {\n^entry:\n    %r = const u32 1\n    ret %r\n}",
            "belongs on an `extern fn`",
        ),
    ] {
        let m = parse(&ir(attr, item)).unwrap_or_else(|d| panic!("{attr}: {}", d.to_json()));
        let e = verify(&m).expect_err(attr);
        assert!(
            e.iter().any(|d| d.msg.contains(want)),
            "{attr}: want {want}: {e:?}"
        );
    }
}

#[test]
fn no_import_under_gpu() {
    // Section 4.10: "Boundary types, imports and exports under `cap(gpu)`": `capability`.
    // The import is declared `no_heap`, so it is this rule that refuses it, in source and in
    // IR text; the same call from host code is accepted.
    let src = |cap: &str| {
        format!(
            "#[import(c = \"libc.so\")]\n#[cap(no_heap)]\nextern fn getpid() -> i32;\n{cap}\nfn k(a: u32) -> u32 {{\n    let p = unsafe {{ getpid() }};\n    if p == 0 {{ return 0; }}\n    return a;\n}}\n#[entry]\nfn main() -> u32 {{ return k(1); }}\n"
        )
    };
    accepts(exe(&src("#[cap(no_heap)]")));
    let m = exe(&src("#[cap(gpu)]")).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let e = check(&m).expect_err("an import under gpu");
    assert!(
        e.iter().any(|d| d.kind == "capability"
            && d.msg.contains("C import `@getpid` under `cap(gpu)`")
            && d.extra.contains(&("cap", "gpu".to_string()))),
        "{e:?}"
    );
}
