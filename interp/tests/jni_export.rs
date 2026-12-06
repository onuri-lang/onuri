//! RFC-0011 core step 3 in the frontend: the JNI export form
//! (`#[export(jni = "pkg.Class.method")]`, section 4.5; ADR-0031). Every
//! compile-time rule of section 4.10 for natives has a program that must be
//! rejected with its rule here; the generated `JNI_OnLoad` and glue run on the
//! mock JVM, the static host and a real JVM in `cg-a64/tests/jni_roundtrip.rs`.

use onuri_interp::Diag;
use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_library, compile_with, jni, lower, modules};
use onuri_interp::ir::{Module, Op};

fn lib(src: &str) -> Result<Module, Diag> {
    compile_library(src, Candidate::A)
}

fn rule(d: &Diag) -> String {
    d.extra
        .iter()
        .find(|(k, _)| *k == "rule")
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

/// `src` is rejected with `want` (the `rule` key, or the diagnostic kind).
fn rejects(src: &str, want: &str) -> Diag {
    let d = match lib(src) {
        Ok(_) => panic!("accepted, want {want}:\n{src}"),
        Err(d) => d,
    };
    assert!(
        rule(&d) == want || d.kind == want,
        "want {want}, got {}\n{src}",
        d.to_json()
    );
    d
}

fn accepts(src: &str) -> Module {
    let m = lib(src).unwrap_or_else(|d| panic!("{}\n{src}", d.to_json()));
    check(&m).unwrap_or_else(|e| panic!("{e:?}\n{src}"));
    m
}

const NATIVE: &str = r#"
#[export(jni = "dev.x.Echo.f")]
pub fn f(env: &Env, cls: &JClass, s: Option<&JString>) -> Result<Option<&JString>, JniError> {
    return Ok(s);
}
"#;

#[test]
fn the_rfc_form_compiles() {
    let m = accepts(NATIVE);
    // One dynamic symbol: the generated `JNI_OnLoad`. The native itself and
    // its glue are plain functions; the glue is bound by `RegisterNatives`.
    let exports: Vec<&str> = m
        .fns
        .iter()
        .filter_map(|f| f.attrs.export.as_deref())
        .collect();
    assert_eq!(exports, ["JNI_OnLoad"]);
    // The glue reads the class it checks against with an atomic load (the
    // global reference is written once at load with release ordering).
    let glue = m.fns.iter().find(|f| f.name == "@jnix_glue_0").unwrap();
    assert!(
        glue.blocks
            .iter()
            .flat_map(|b| &b.insts)
            .any(|i| matches!(&i.op, Op::AtomicLoad(_))),
        "the glue loads the cached class with acquire ordering"
    );
}

#[test]
fn descriptors_come_from_the_signature() {
    let src = r#"
#[export(jni = "p.C.a")]
pub fn a(env: &Env, cls: &JClass) {}
#[export(jni = "p.C.b")]
pub fn b(env: &Env, this: &JObject, x: i8, y: i16, z: u16, w: i32, v: i64, s: f32, t: f64, q: bool) -> bool { return q; }
#[export(jni = "p.C.c")]
pub fn c(env: &Env, cls: &JClass, o: Option<&JObject>, k: Option<&JClass>, s: Option<&JString>, e: Option<&JThrowable>) -> &JObject { return cls.as_object(); }
#[export(jni = "p.C.d")]
pub fn d(env: &Env, cls: &JClass, a: Option<&JByteArray>, b: Option<&JCharArray>, c: Option<&JShortArray>, i: Option<&JIntArray>, j: Option<&JLongArray>, f: Option<&JFloatArray>, g: Option<&JDoubleArray>) -> Result<Option<&JIntArray>, JniError> { return Ok(i); }
#[export(jni = "p.C.e")]
pub fn e(env: &Env, cls: &JClass) -> Result<(), JniError> { return Ok(()); }
"#;
    let r = jni::registrations_of(src);
    // `as_object` is `std::jni`'s (core step 5): the registrations do not
    // need the bodies.
    assert_eq!(
        r.unwrap(),
        [
            ("p.C.a".to_string(), "()V".to_string()),
            ("p.C.b".into(), "(BSCIJFDZ)Z".into()),
            (
                "p.C.c".into(),
                "(Ljava/lang/Object;Ljava/lang/Class;Ljava/lang/String;Ljava/lang/Throwable;)Ljava/lang/Object;".into()
            ),
            ("p.C.d".into(), "([B[C[S[I[J[F[D)[I".into()),
            ("p.C.e".into(), "()V".into()),
        ]
    );
}

#[test]
fn hand_written_jni_names_are_jni_export_form() {
    for (sym, fix) in [
        ("Java_dev_x_Echo_f", "jni = \"dev.x.Echo.f\""),
        ("Java_p_Outer_00024Inner_f", "jni = \"p.Outer$Inner.f\""),
        ("Java_p_q_1r_C_m", "jni = \"p.q_r.C.m\""),
        ("JNI_OnLoad", "jni = \"pkg.Class.method\""),
        ("JNI_OnUnload", "jni = \"pkg.Class.method\""),
        ("JNI_OnLoad_onuri", "jni = \"pkg.Class.method\""),
    ] {
        let src = format!(
            "#[export(\"{sym}\")]\npub fn f(a: u64, b: u64) -> u64 {{ return unsafe {{ a }}; }}\n"
        );
        let d = rejects(&src, "jni_export_form");
        let f = d.extra.iter().find(|(k, _)| *k == "fix").unwrap().1.clone();
        assert!(f.contains(fix), "{sym}: {f}");
    }
    // The same in a program that is not a C library.
    let d = compile_with(
        "#[export(\"Java_a_B_c\")]\npub fn c() -> u32 { return 1; }\n",
        Candidate::A,
    )
    .unwrap_err();
    assert_eq!(rule(&d), "jni_export_form");
}

#[test]
fn platform_classes_are_jni_export_platform() {
    for t in [
        "java.lang.String.f",
        "javax.crypto.Cipher.f",
        "jdk.internal.misc.Unsafe.f",
        "sun.misc.Unsafe.f",
        "com.sun.X.f",
        "android.app.Activity.f",
        "dalvik.system.X.f",
        "libcore.io.X.f",
        "com.android.X.f",
        "org.w3c.dom.X.f",
        "org.xml.sax.X.f",
        "org.ietf.jgss.X.f",
        "org.json.X.f",
        "org.apache.http.X.f",
        "org.apache.harmony.X.f",
    ] {
        rejects(&NATIVE.replace("dev.x.Echo.f", t), "jni_export_platform");
    }
    accepts(&NATIVE.replace("dev.x.Echo.f", "androidx.core.Echo.f"));
}

#[test]
fn targets_are_java_names() {
    for t in [
        "Echo",
        "dev.x.Echo.<init>",
        "dev..Echo.f",
        "dev.x.Echo.1f",
        "dev/x/Echo.f",
    ] {
        rejects(&NATIVE.replace("dev.x.Echo.f", t), "jni_export_form");
    }
    // A nested class is its binary name; a class without a package is fine.
    accepts(&NATIVE.replace("dev.x.Echo.f", "dev.x.Outer$Inner.f"));
    accepts(&NATIVE.replace("dev.x.Echo.f", "Echo.f"));
    // A name too long for the glue's buffers.
    let long = format!("dev.{}.Echo.f", "x".repeat(600));
    rejects(&NATIVE.replace("dev.x.Echo.f", &long), "not_in_v0");
}

#[test]
fn an_exact_repeat_is_jni_export_duplicate() {
    let two = format!("{NATIVE}{}", NATIVE.replace("pub fn f(", "pub fn g("));
    rejects(&two, "jni_export_duplicate");
    // An overload (another descriptor) is another target.
    let overload = format!(
        "{NATIVE}\n#[export(jni = \"dev.x.Echo.f\")]\npub fn g(env: &Env, cls: &JClass, k: i32) -> i32 {{ return k; }}\n"
    );
    accepts(&overload);
}

#[test]
fn the_receiver_is_this_jobject_or_cls_jclass() {
    for recv in [
        "this: &JString",
        "cls: Option<&JClass>",
        "k: i32",
        "e: &Env",
    ] {
        rejects(&NATIVE.replace("cls: &JClass", recv), "jni_export_receiver");
    }
    rejects(
        "#[export(jni = \"a.B.c\")]\npub fn c(env: &Env) {}\n",
        "jni_export_form",
    );
    accepts(&NATIVE.replace("cls: &JClass", "this: &JObject"));
}

#[test]
fn the_first_parameter_is_env() {
    for first in ["env: u64", "env: &JObject"] {
        rejects(&NATIVE.replace("env: &Env", first), "jni_export_form");
    }
    // `&mut Env` is no type at all: the `JNIEnv` is only shared (ADR-0034).
    rejects(
        &NATIVE.replace("env: &Env", "env: &mut Env"),
        "boundary_type",
    );
}

#[test]
fn an_object_parameter_is_nullable() {
    rejects(
        &NATIVE.replace("s: Option<&JString>", "s: &JString"),
        "jni_nullable_param",
    );
}

#[test]
fn only_java_types_cross() {
    for p in [
        "n: u8",
        "n: u32",
        "n: u64",
        "n: &str",
        "n: *u8",
        "n: Option<i32>",
        "n: [i32; 2]",
    ] {
        rejects(
            &NATIVE
                .replace("s: Option<&JString>", p)
                .replace("return Ok(s);", "return Ok(None);"),
            "boundary_type",
        );
    }
    for r in ["u32", "Result<i32, u8>", "Option<i32>", "&Env"] {
        rejects(
            &format!(
                "#[export(jni = \"a.B.c\")]\npub fn c(env: &Env, cls: &JClass) -> {r} {{ loop {{}} }}\n"
            ),
            "boundary_type",
        );
    }
}

#[test]
fn a_handle_is_written_as_a_reference_and_never_mut() {
    // A bare handle type (it would be a value), and `&mut` of one.
    rejects(
        &NATIVE.replace("s: Option<&JString>", "s: Option<JString>"),
        "boundary_type",
    );
    rejects(
        &NATIVE.replace("s: Option<&JString>", "s: Option<&mut JString>"),
        "boundary_type",
    );
    rejects(
        &format!("{NATIVE}\nfn g(s: &mut JString) {{}}\n"),
        "boundary_type",
    );
}

#[test]
fn safe_code_never_forges_or_reads_a_handle() {
    // Making a handle from an integer, and reading or setting its reference,
    // only inside `unsafe` (ADR-0031).
    for body in [
        "let h = JString { raw: 5u64 }; return Ok(Some(h));",
        "match s { Some(h) => { let r = h.raw; } None => {} } return Ok(None);",
        "match s { Some(h) => { var g: &JString = h; g.raw = 1u64; return Ok(Some(g)); } None => {} } return Ok(None);",
    ] {
        rejects(&NATIVE.replace("return Ok(s);", body), "unsafe_required");
    }
    accepts(&NATIVE.replace(
        "return Ok(s);",
        "unsafe { let h = JString { raw: 5u64 }; return Ok(Some(h)); }",
    ));
}

#[test]
fn safe_code_never_makes_an_env_or_a_vm() {
    // `Env { functions: 0 }` and `JniXVm { functions: 0 }` are null pointers
    // the glue and `JNI_OnLoad` would read through (review of #171): like a
    // handle, only `unsafe` code makes one. Null or not is the same rule.
    for body in [
        "let e = Env { functions: 0 }; return f(&e, cls, s);",
        "let e = Env { functions: 4096 }; return f(&e, cls, s);",
    ] {
        rejects(&NATIVE.replace("return Ok(s);", body), "unsafe_required");
    }
    // The `JavaVM` struct and `JNI_OnLoad` are generated names: user code does
    // not name them at all, `unsafe` or not (ADR-0034, issue #177 item 2).
    for body in [
        "let v = JniXVm { functions: 0 }; let r = JNI_OnLoad(&v, 0); return Ok(s);",
        "let v = JniXVm { functions: 4096 }; let r = JNI_OnLoad(&v, 0); return Ok(s);",
        "let v = unsafe { JniXVm { functions: 0 } }; return Ok(s);",
    ] {
        rejects(&NATIVE.replace("return Ok(s);", body), "private_item");
    }
    // Also in a helper; another file of the package cannot make one either.
    rejects(
        &format!(
            "{NATIVE}\nfn a() -> i32 {{ let v = JniXVm {{ functions: 0 }}; return JNI_OnLoad(&v, 0); }}\n"
        ),
        "private_item",
    );
    let files = vec![
        ("lib.onu".to_string(), format!("use pkg::a;\n{NATIVE}")),
        (
            "a.onu".to_string(),
            "pub fn x() { let e = Env { functions: 0 }; }\n".to_string(),
        ),
    ];
    let d = lower::with_c_library(|| modules::compile_package(&files, Candidate::A))
        .map(|_| ())
        .unwrap_err();
    // The generated `Env` belongs to the root file: another file cannot name it.
    assert!(
        d.msg.contains("unknown resource type `Env`"),
        "{}",
        d.to_json()
    );
}

#[test]
fn generated_locals_never_meet_program_names() {
    // Every local of the generated glue is in the reserved `jnix_v_` space,
    // so a program function of any short name is no `fn_name_shadowed`.
    let mut src = NATIVE.to_string();
    for n in [
        "own", "nb", "db", "regd", "env", "recv", "first", "i", "x", "w0", "k0", "c0", "l0", "m0",
        "q0", "a0", "p0", "g0", "n0", "d0", "f0",
    ] {
        src.push_str(&format!("fn {n}() -> i32 {{ return 1; }}\n"));
    }
    accepts(&src);
}

#[test]
fn one_jni_target_per_function() {
    // Two `#[export(jni = …)]` on one function: the first was dropped
    // silently (review of #171).
    let d = rejects(
        "#[export(jni = \"dev.x.Echo.g\")]\n#[export(jni = \"dev.x.Echo.h\")]\npub fn g(env: &Env, cls: &JClass) -> i32 { return 1; }\n",
        "parse",
    );
    assert!(d.msg.contains("written once"), "{}", d.msg);
    // Also the same target twice.
    rejects(
        "#[export(jni = \"dev.x.Echo.g\")]\n#[export(jni = \"dev.x.Echo.g\")]\npub fn g(env: &Env, cls: &JClass) -> i32 { return 1; }\n",
        "parse",
    );
}

#[test]
fn float_and_double_natives_compile() {
    // The glue's own locals never take the name of a type: `f32` and `f64`
    // were renamed with the numbered locals (review of #171). 40 natives, so
    // every numbered local passes 32 and 64 would be next to a type's digits.
    let mut src = String::from(
        "#[export(jni = \"dev.x.F.f\")]\npub fn f(env: &Env, cls: &JClass, x: f32, k: i32, y: f64) -> f64 { return (x as f64) + y + (k as f64); }\n#[export(jni = \"dev.x.F.g\")]\npub fn g(env: &Env, cls: &JClass, x: f32, s: Option<&JString>) -> Result<f32, JniError> { return Ok(x); }\n",
    );
    for k in 0..40 {
        src.push_str(&format!(
            "#[export(jni = \"dev.x.F.n{k}\")]\npub fn n{k}(env: &Env, cls: &JClass, x: f64) -> f32 {{ return x as f32; }}\n"
        ));
    }
    accepts(&src);
    let r = jni::registrations_of(&src).unwrap();
    assert_eq!(r[0], ("dev.x.F.f".to_string(), "(FID)D".to_string()));
    assert_eq!(r[1].1, "(FLjava/lang/String;)F");
}

#[test]
fn generated_names_are_reserved_and_private() {
    for item in [
        "pub struct JString { raw: u64 }",
        "pub struct Env { x: u32 }",
        "pub enum JniError { A }",
        "fn jnix_load(env: u64) -> i32 { return 0; }",
        "global JNIX_CLS_0: Atomic<u64> = 0;",
        "struct JniXVm { x: u32 }",
    ] {
        rejects(&format!("{NATIVE}\n{item}\n"), "jni_reserved");
    }
    // A user `JNI_OnLoad` that is not an export collides with the generated one.
    rejects(&format!("{NATIVE}\nfn JNI_OnLoad() {{}}\n"), "jni_reserved");
    // User code does not call the generated helpers or touch the cached
    // classes: they make raw JNI calls and are what the glue checks against.
    for body in [
        "let k = JNIX_CLS_0.load(); return Ok(s);",
        "jnix_n_throw(env, &b\"x\", &b\"y\"); return Ok(s);",
        "let n = [0u8; 512]; let r = jnix_register(0u64, 0u64, n, n, f); return Ok(s);",
    ] {
        rejects(&NATIVE.replace("return Ok(s);", body), "private_item");
    }
}

#[test]
fn natives_run_on_any_thread() {
    // A native touches a plain global: Java may call it on two threads at
    // once (RFC-0011 4.8). The rule is applied when the library is compiled (ADR-0041
    // decision 3), so the interpreter runs no program a native backend refuses for it.
    let src = format!(
        "global var N: u32 = 0;\n{}",
        NATIVE.replace("return Ok(s);", "N = N + 1; return Ok(s);")
    );
    let d = rejects(&src, "thread_shared_global");
    assert!(
        d.kind == "capability" && d.msg.contains("`@N`") && d.msg.contains("jnix_glue_0"),
        "{}",
        d.to_json()
    );
    assert!(d.extra.iter().any(|(k, _)| *k == "fix"), "{}", d.to_json());
    // Through a helper, in `critical` (a mask of interrupts, not a lock), and from
    // `#[jni_on_load]`, which runs on the thread that loads the library.
    for body in [
        "fn bump() { N = N + 1; }\n#[export(jni = \"dev.x.Echo.g\")]\npub fn g(env: &Env, cls: &JClass) -> i32 { bump(); return 1; }",
        "#[export(jni = \"dev.x.Echo.g\")]\npub fn g(env: &Env, cls: &JClass) -> i32 { critical { N = N + 1; } return 1; }",
        "#[export(jni = \"dev.x.Echo.g\")]\npub fn g(env: &Env, cls: &JClass) -> i32 { return 1; }\n#[jni_on_load]\nfn load(env: &Env) -> Result<(), JniError> { N = 1; return Ok(()); }",
    ] {
        rejects(
            &format!("global var N: u32 = 0;\n{body}\n"),
            "thread_shared_global",
        );
    }
    // A `Global<T>` kept in a global collection is such a global: two threads popping at
    // once would delete one reference twice. (With the rule off, one call at a time, every
    // drop path deletes once: `interp/tests/jni_host.rs`.)
    for (decl, put) in [
        (
            "global var G: FixedVec<Global<JString>, 4> = FixedVec::new();",
            "critical { let _ = G.push(g); }",
        ),
        (
            "global var G: FixedMap<u32, Global<JString>, 4> = FixedMap::new();",
            "critical { let _ = G.insert(1, g); }",
        ),
    ] {
        let d = rejects(
            &format!(
                "{decl}\n{}",
                NATIVE.replace(
                    "return Ok(s);",
                    &format!(
                        "match s {{ Some(x) => {{ let g = jni::new_global_ref_string(env, x)?; {put} }} None => {{}} }} return Ok(s);"
                    )
                )
            ),
            "thread_shared_global",
        );
        assert!(d.msg.contains("`@G`"), "{}", d.to_json());
    }
    // A heap collection of them is refused as a global of any program.
    rejects(
        &format!(
            "global var G: Vec<Global<JString>> = Vec::new();\n{}",
            NATIVE
        ),
        "global_holds_resource",
    );
    // The heap is one global with no lock (the heap clause of the thread rule; RFC-0012
    // 10.12): a native that grows a local `Vec` is refused on the interpreter as it always
    // was on `cg-a64` (ADR-0041 decision 3, as amended). The fix names what a native can
    // write today, not `#[cap(ui_thread)]`, which is `not_in_v0` for a native.
    let d = rejects(
        &NATIVE.replace(
            "return Ok(s);",
            "var v: Vec<u32> = Vec::new(); v.push(1); return Ok(s);",
        ),
        "thread_shared_global",
    );
    assert!(
        d.msg.contains("may allocate or free on the heap"),
        "{}",
        d.to_json()
    );
    let fix = d
        .extra
        .iter()
        .find(|(k, _)| *k == "fix")
        .map(|(_, v)| v.to_string())
        .unwrap_or_else(|| panic!("{}", d.to_json()));
    assert!(
        fix.contains("FixedVec<T, N>") && fix.contains("is not in v0"),
        "{fix}"
    );
    // An `Atomic` is fine, and so is a global no native reaches.
    let m = accepts(&format!(
        "global N: Atomic<u32> = 0;\n{}",
        NATIVE.replace("return Ok(s);", "N.store(1); return Ok(s);")
    ));
    onuri_interp::check::threads(&m, false).unwrap();
    accepts(&format!("global var N: u32 = 0;\n{NATIVE}"));
    // The rule can be switched off only for tests of the host, and the native backends
    // apply it again to what they lower.
    let m = onuri_interp::front::jni::with_one_thread(|| accepts(&src));
    let e = onuri_interp::check::threads(&m, false).unwrap_err();
    assert!(e.iter().any(|d| rule(d) == "thread_shared_global"), "{e:?}");
    rejects(&src, "thread_shared_global");
}

#[test]
fn where_a_native_may_not_be() {
    // Not in a C library: a JVM loads a `.so`.
    let d = compile_with(NATIVE, Candidate::A).unwrap_err();
    assert_eq!(rule(&d), "not_in_v0", "{}", d.to_json());
    // `ui_thread`: the recorded UI thread comes with RFC-0011 Android step 4.
    rejects(
        &NATIVE.replace("#[export(jni", "#[cap(ui_thread)]\n#[export(jni"),
        "not_in_v0",
    );
    // Not `pub`.
    let d = lib(&NATIVE.replace("pub fn f", "fn f")).unwrap_err();
    assert!(d.msg.contains("pub fn"), "{}", d.to_json());
    // Both forms at once.
    let d = lib(&NATIVE.replace(
        "#[export(jni = \"dev.x.Echo.f\")]",
        "#[export(jni = \"dev.x.Echo.f\")]\n#[export(\"f\")]",
    ))
    .unwrap_err();
    assert!(d.msg.contains("not both"), "{}", d.to_json());
    // `#[jni_on_load]` (RFC-0011 4.8) belongs to a library with a native: one, in its form.
    let on_load = "#[jni_on_load]\nfn load(env: &Env) -> Result<(), JniError> { return Ok(()); }\n";
    accepts(&format!("{NATIVE}\n{on_load}"));
    rejects(
        &format!("{on_load}\n#[export(\"q\")]\npub fn q() -> i32 {{ return 1; }}\n"),
        "not_in_v0",
    );
    rejects(
        &format!(
            "{NATIVE}\n{on_load}\n{}",
            on_load.replace("fn load", "fn again")
        ),
        "jni_export_duplicate",
    );
    rejects(
        &format!(
            "{NATIVE}\n{}",
            on_load.replace("(env: &Env)", "(env: &Env, k: i32)")
        ),
        "jni_export_form",
    );
    rejects(
        &format!(
            "{NATIVE}\n{}",
            on_load
                .replace("Result<(), JniError>", "Result<i32, JniError>")
                .replace("Ok(())", "Ok(1)")
        ),
        "jni_export_form",
    );
    // In a submodule: the root file only, for now (ADR-0031).
    let files = [
        (
            "lib.onu".to_string(),
            "pub fn k() -> u32 { return 1; }\n".to_string(),
        ),
        ("a.onu".to_string(), NATIVE.to_string()),
    ];
    let d = lower::with_c_library(|| modules::compile_package(&files, Candidate::A))
        .map(|_| ())
        .unwrap_err();
    assert_eq!(rule(&d), "not_in_v0", "{}", d.to_json());
}

#[test]
fn programs_without_natives_keep_their_names() {
    // `&JString` is the interim handle only in a package with a JNI native:
    // elsewhere these are ordinary names and references.
    let src = "
struct JString { n: u32 }
struct Env { k: u32 }
fn len(s: &JString) -> u32 { return s.n; }
#[entry]
fn main() -> u32 {
    let s = JString { n: 4 };
    let e = Env { k: 1 };
    return len(&s) + e.k;
}
";
    compile_with(src, Candidate::A).unwrap();
}

// ---------------------------------------------------------------------------------------
// `std::jni` (RFC-0011 core step 5, ADR-0037): what safe code may not write.
// ---------------------------------------------------------------------------------------

/// `NATIVE` with `rest` after it.
fn with_native(rest: &str) -> String {
    format!("{NATIVE}\n{rest}\n")
}

#[test]
fn a_scoped_handle_lives_only_in_locals_parameters_and_results() {
    // A field, an enum payload, a global, inside a collection or an `Option`: a place that
    // outlives the native call or the local frame the reference belongs to.
    for src in [
        "struct S { s: &JString }",
        "struct S { s: Option<&JString> }",
        "struct S { s: [&JClass; 2] }",
        "resource struct S { s: &JObject }",
        "enum E { A, B(&JClass) }",
        "global var G: Vec<&JString> = Vec::new();",
        "global var G: Option<&JIntArray> = None;",
        // The `JNIEnv*` is thread-local in the same way.
        "struct S { e: &Env }",
    ] {
        let d = rejects(&with_native(src), "boundary_handle_escapes");
        assert!(d.msg.contains("RFC-0011 4.4"), "{}", d.msg);
    }
    // An owned global reference is what a field holds.
    accepts(&with_native(
        "resource struct K { g: Global<JString>, n: u32 }",
    ));
    // A handle as a local, a parameter, a result and inside `Option`/`Result` there.
    accepts(&with_native(
        "fn pick(a: &JString, b: Option<&JString>) -> Option<&JString> { let c = a; return Some(c); }",
    ));
}

#[test]
fn nothing_leaves_a_local_frame_through_its_context() {
    let call = "fn g(env: &Env, s: &JString) -> Result<(), JniError> { var c = CX; jni::with_local_frame(env, 4, s, &mut c, cb)?; return Ok(()); }";
    let case = |cx_ty: &str, cx: &str, ret: &str| {
        with_native(&format!(
            "struct C {{ n: u32 }}\nfn cb(env: &Env, o: &JString, cx: &mut {cx_ty}) -> {ret} {{ return Ok(()); }}\n{}",
            call.replace("CX", cx)
        ))
    };
    accepts(&case("C", "C { n: 0 }", "Result<(), JniError>"));
    accepts(&case("u32", "0u32", "Result<(), JniError>"));
    // The context would carry a local reference of the frame out of it.
    for (t, v) in [
        ("Option<&JString>", "Some(s)"),
        ("[&JString; 2]", "[s, s]"),
        ("&JString", "s"),
    ] {
        rejects(&case(t, v, "Result<(), JniError>"), "frame_context_borrows");
    }
    // The callee's form: it returns no handle, and it is a named function.
    let d = rejects(
        &case("C", "C { n: 0 }", "Result<&JString, JniError>")
            .replace("return Ok(()); }\nfn g", "return Ok(o); }\nfn g"),
        "jni_frame_callee",
    );
    assert!(
        d.msg.contains("must return `Result<(), JniError>`"),
        "{}",
        d.msg
    );
    rejects(
        &with_native(&call.replace("CX", "0u32").replace(", cb)", ", 5)")),
        "jni_frame_callee",
    );
    rejects(
        &with_native(
            &call
                .replace("CX", "0u32")
                .replace(", &mut c, cb)", ", &mut c)"),
        ),
        "jni_frame_callee",
    );
    // Another context type than the callee's is a type error.
    let d = lib(&case("C", "0u32", "Result<(), JniError>")).unwrap_err();
    assert_eq!(d.kind, "type", "{}", d.to_json());
}

#[test]
fn std_jni_types_are_opaque_and_its_helpers_private() {
    // The bits of an owned reference and of the `Vm` are not read; neither is forged.
    rejects(
        &with_native(
            "fn g(env: &Env, s: &JString) -> Result<u64, JniError> { let k = jni::new_global_ref_string(env, s)?; return Ok(k.raw); }",
        ),
        "unsafe_required",
    );
    rejects(
        &with_native("fn g() -> u64 { let v = jni::vm(); return v.raw; }"),
        "unsafe_required",
    );
    rejects(
        &with_native("fn g() { let v = Vm { raw: 4096 }; }"),
        "unsafe_required",
    );
    rejects(
        &with_native("fn g() { let k = JniXGlobal_JString { raw: 5 }; }"),
        "private_item",
    );
    // A `Global<T>` is a resource: moved, never copied, and not used after the move that
    // deletes it.
    let moved = "fn eat(g: Global<JString>) {}\nfn g(env: &Env, s: &JString) -> Result<(), JniError> { let k = jni::new_global_ref_string(env, s)?; eat(k); let l = jni::new_local_ref_string(env, &k)?; return Ok(()); }";
    let d = lib(&with_native(moved)).unwrap_err();
    assert!(d.msg.contains("was moved"), "{}", d.to_json());
    let copied = "fn g(env: &Env, s: &JString) -> Result<(), JniError> { let k = jni::new_global_ref_string(env, s)?; let a = k; let b = k; return Ok(()); }";
    let d = lib(&with_native(copied)).unwrap_err();
    assert!(d.msg.contains("was moved"), "{}", d.to_json());
    // `Global<T>` of what is not a JNI class.
    rejects(&with_native("fn g(x: Global<u32>) {}"), "binding_mismatch");
    // The helpers and builtins of std are not named, in a JNI library or outside one.
    for body in [
        "jnix_s_pop(env);",
        "let _ = jnix_trap(11);",
        "let _ = jnix_s_new_local(env, 5u64);",
        "JNIX_VM.store(5u64);",
    ] {
        rejects(
            &with_native(&format!("fn g(env: &Env) {{ {body} }}")),
            "private_item",
        );
    }
    for src in [
        "fn g() { let _ = jnix_trap(11); }\n#[export(\"q\")]\npub fn q() -> i32 { g(); return 1; }\n",
        "fn h(x: &mut u32) -> i32 { return 0; }\n#[export(\"q\")]\npub fn q() -> i32 { let f: fn(&mut u32) -> i32 = h; return jnix_env_call(4096u64, f); }\n",
    ] {
        rejects(src, "private_item");
    }
    // The types of std are not redefined; a function std lacks is named as such.
    for n in ["StrError", "Vm", "Global"] {
        rejects(
            &with_native(&format!("struct {n} {{ n: u32 }}")),
            "jni_reserved",
        );
    }
    let d = rejects(
        &with_native("fn g(env: &Env) { jni::call_void_method(env); }"),
        "unknown_item",
    );
    assert!(d.msg.contains("jni::call_void_method"), "{}", d.msg);
}

#[test]
fn a_handle_of_another_class_or_none_is_a_type_error() {
    // The class is in the type: a `jclass` is not read as a string, an `int[]` not as a
    // `byte[]`, and `null` (`None`) is not passed where a reference is needed.
    let read = |t: &str| {
        with_native(&format!(
            "fn g(env: &Env, s: {t}) -> i32 {{ var u = [0u16; 4]; var b = [0u8; 4]; match jni::read_str(env, s, &mut u, &mut b) {{ Ok(n) => {{ return 0; }} Err(_) => {{ return 1; }} }} }}"
        ))
    };
    accepts(&read("&JString"));
    for t in ["&JClass", "&JObject", "Option<&JString>"] {
        assert_eq!(lib(&read(t)).unwrap_err().kind, "type");
    }
    let region = |a: &str, e: &str| {
        with_native(&format!(
            "fn g(env: &Env, a: &{a}) -> Result<(), JniError> {{ var b = [{e}; 4]; jni::get_int_array_region(env, a, 0, &mut b)?; return Ok(()); }}"
        ))
    };
    accepts(&region("JIntArray", "0"));
    // Another array class; a buffer of another element type (its size is not the array's).
    assert_eq!(lib(&region("JByteArray", "0")).unwrap_err().kind, "type");
    assert_eq!(lib(&region("JIntArray", "0i64")).unwrap_err().kind, "type");
    assert_eq!(lib(&region("JIntArray", "0i8")).unwrap_err().kind, "type");
}
