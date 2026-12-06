//! RFC-0011 core step 4: `host.jni`, the interpreter's JVM (`onuri_interp::jni_host`,
//! ADR-0034).
//!
//! Two halves. The first runs the criterion-1c library (`cg-a64/tests/jni/echo.onu`) on the
//! interpreter: the generated `JNI_OnLoad`, `RegisterNatives`, both natives and the A5 corpus
//! (`cg-a64/tests/jni_roundtrip.rs` compares these runs with the native library's on
//! `a64-sim`). The second is the attack list: each test is a library whose `unsafe` raw JNI
//! does something a JVM leaves undefined, and the host must stop the run and name it. That is
//! what makes the host an oracle for `std::jni` (core step 5): a safe function that can be
//! driven into any of these fails its test here instead of corrupting a JVM.

use onuri_interp::Diag;
use onuri_interp::front::{Candidate, compile_library};
use onuri_interp::interp::{Machine, with_stack};
use onuri_interp::ir::Module;
use onuri_interp::jni_host::*;

const ECHO: &str = include_str!("../../cg-a64/tests/jni/echo.onu");
const ECHO_CLASS: &str = "dev/onuri/jni/Echo";
const ECHO_DESC: &str = "(Ljava/lang/String;)Ljava/lang/String;";

fn lib(src: &str) -> Module {
    let m = compile_library(src, Candidate::A).unwrap_or_else(|d| panic!("{}\n{src}", d.to_json()));
    onuri_interp::check::check(&m).unwrap_or_else(|e| panic!("{e:?}"));
    m
}

fn rule(d: &Diag) -> String {
    d.extra
        .iter()
        .find(|(k, _)| *k == "rule")
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn jstr(s: &str) -> JVal {
    JVal::L(Some(Obj::Str(utf16(s))))
}

/// Runs `f` on a machine that has loaded `src` (`JNI_OnLoad` succeeded) against `model`.
fn with_loaded<T: Send>(
    src: &str,
    model: Model,
    f: impl FnOnce(&mut Machine<JniHost>) -> T + Send,
) -> T {
    let m = lib(src);
    with_stack(|| {
        let mut vm = Machine::new(&m, JniHost::new(model)).unwrap();
        assert_eq!(vm.jni_on_load().unwrap(), JNI_VERSION_1_6);
        assert_eq!(vm.host.jvm.pending(), None);
        f(&mut vm)
    })
}

fn with_echo<T: Send>(f: impl FnOnce(&mut Machine<JniHost>) -> T + Send) -> T {
    with_loaded(ECHO, Model::for_source(ECHO).unwrap(), f)
}

fn echo(vm: &mut Machine<JniHost>, arg: JVal) -> Result<JVal, Diag> {
    vm.call_native(ECHO_CLASS, "echo", ECHO_DESC, None, &[arg])
}

// ---------------------------------------------------------------------------------------
// The 1c library on the interpreter.
// ---------------------------------------------------------------------------------------

#[test]
fn the_1c_library_loads_and_binds_its_natives() {
    with_echo(|vm| {
        let j = &vm.host.jvm;
        assert_eq!(j.asked_version, Some(JNI_VERSION_1_6));
        assert_eq!(
            j.register_calls,
            vec![
                (
                    ECHO_CLASS.to_string(),
                    vec![("loaded".into(), "()Z".into())]
                ),
                (
                    ECHO_CLASS.to_string(),
                    vec![("echo".into(), ECHO_DESC.into())]
                ),
            ]
        );
        assert!(j.native(ECHO_CLASS, "loaded", "()Z").is_some());
        assert!(j.native(ECHO_CLASS, "echo", ECHO_DESC).is_some());
        // One cached class (`java.lang.String`, for the glue's `IsInstanceOf`), and no local
        // survives the load: the frame around `JNI_OnLoad` took them (RFC-0011 section 8, core
        // step 6, "no locals left after load").
        assert_eq!(j.global_count(), 1);
        assert_eq!(j.local_count(), 0);
        assert!(j.unregistered.is_empty());
        assert_eq!(
            vm.call_native(ECHO_CLASS, "loaded", "()Z", None, &[])
                .unwrap(),
            JVal::Z(1)
        );
    });
}

#[test]
fn the_a5_corpus_round_trips_on_the_interpreter() {
    with_echo(|vm| {
        let mut cases: Vec<Vec<u16>> = [
            "한글",
            "\u{FEFF}한글",
            "\u{1112}\u{1161}\u{11AB}\u{1100}\u{1173}\u{11AF}",
            "😀 𝄞 𠀀",
            "e\u{301} ñ Ω",
            "ㅎ",
            "하",
            "한",
            "한ㄱ",
            "한그",
            "",
            "plain",
            "a\0b",
        ]
        .iter()
        .map(|s| utf16(s))
        .collect();
        cases.push(vec![0x41; 1024]);
        cases.push(utf16(&"한".repeat(1024)));
        for units in cases {
            let before = vm.host.jvm.calls.len();
            let r = echo(vm, JVal::L(Some(Obj::Str(units.clone())))).unwrap();
            let empty = units.is_empty();
            assert_eq!(r, JVal::L(Some(Obj::Str(units))));
            let j = &vm.host.jvm;
            assert_eq!(j.pending(), None);
            // `jni::read_str`, then `jni::new_str`: each starts with the check of RFC-0011
            // 4.7 (no JNI call with an exception pending). The empty string has no region
            // to copy; its length of 0 is checked against a failed call instead.
            let want: &[&str] = if empty {
                &[
                    "IsInstanceOf",
                    "ExceptionCheck",
                    "GetStringLength",
                    "ExceptionCheck",
                    "ExceptionCheck",
                    "NewString",
                ]
            } else {
                &[
                    "IsInstanceOf",
                    "ExceptionCheck",
                    "GetStringLength",
                    "GetStringRegion",
                    "ExceptionCheck",
                    "ExceptionCheck",
                    "NewString",
                ]
            };
            assert_eq!(&j.calls[before..], want);
            // The receiver, the argument and the result: three locals, inside JNI's 16
            // without `EnsureLocalCapacity`; none is left when the native returns.
            assert_eq!(j.locals_at_return, 3);
            assert_eq!(j.local_count(), 0);
            assert_eq!(j.global_count(), 1);
        }
    });
}

#[test]
fn what_is_not_text_throws_and_null_stays_null() {
    with_echo(|vm| {
        // null in, null out, without a JNI call.
        let before = vm.host.jvm.calls.len();
        assert_eq!(echo(vm, JVal::L(None)).unwrap(), JVal::L(None));
        assert_eq!(vm.host.jvm.calls.len(), before);
        // A lone surrogate is not text (S7).
        for bad in [vec![0xD800], vec![0x41, 0xDC00, 0x42], vec![0xD800, 0xD800]] {
            assert_eq!(
                echo(vm, JVal::L(Some(Obj::Str(bad)))).unwrap(),
                JVal::L(None)
            );
            assert_eq!(
                vm.host.jvm.pending(),
                Some((
                    "java/lang/IllegalArgumentException".into(),
                    "onuri: lone surrogate (not text)".into()
                ))
            );
            vm.host.jvm.clear_pending();
        }
        // Past the buffer: refused before any copy.
        let before = vm.host.jvm.calls.len();
        assert_eq!(
            echo(vm, JVal::L(Some(Obj::Str(vec![0x41; 1025])))).unwrap(),
            JVal::L(None)
        );
        assert!(!vm.host.jvm.calls[before..].contains(&"GetStringRegion"));
        assert_eq!(
            vm.host.jvm.pending().unwrap().1,
            "onuri: string longer than 1024 UTF-16 units"
        );
        vm.host.jvm.clear_pending();
        // An object of another class (a hostile caller through reflection or a wrong
        // descriptor): the glue refuses it before `echo` runs.
        assert_eq!(
            echo(vm, JVal::L(Some(Obj::Other("java/lang/Integer".into())))).unwrap(),
            JVal::L(None)
        );
        let (c, msg) = vm.host.jvm.pending().unwrap();
        assert_eq!(c, "java/lang/IllegalArgumentException");
        assert!(msg.contains("is not a java.lang.String"), "{msg}");
    });
}

#[test]
fn a_jvm_that_lies_or_fails_never_gets_a_silent_result() {
    // A length the JVM lies about: more than the buffer and a negative one are refused; less
    // than the string gives the shorter text.
    for (lie, want) in [(2000, None), (-1, None), (2, Some(utf16("ab")))] {
        with_echo(move |vm| {
            vm.host.jvm.faults.push(Fault::LengthIs(lie));
            let r = echo(vm, jstr("abcd")).unwrap();
            assert_eq!(r, JVal::L(want.map(Obj::Str)));
        });
    }
    // Every JNI call `echo` makes, failing with an exception: the native returns null and
    // makes no further call but the exempt ones (the host would stop it).
    for name in ["GetStringLength", "GetStringRegion", "NewString"] {
        with_echo(move |vm| {
            vm.host.jvm.faults.push(Fault::Throws {
                name,
                nth: 0,
                class: "java/lang/OutOfMemoryError",
            });
            assert_eq!(echo(vm, jstr("abcd")).unwrap(), JVal::L(None), "{name}");
            assert_eq!(
                vm.host.jvm.pending().unwrap().0,
                "java/lang/OutOfMemoryError"
            );
        });
    }
    // A table without an entry: `std::jni` stops the program (`jni_no_function`, ADR-0037),
    // never a call through null and never a silent null.
    for name in ["GetStringLength", "GetStringRegion", "NewString"] {
        with_echo(move |vm| {
            vm.host.jvm.faults.push(Fault::NullEntry(name));
            let d = echo(vm, jstr("abcd")).unwrap_err();
            assert!(d.msg.starts_with("jni_no_function"), "{name}: {}", d.msg);
        });
    }
    // A JVM whose `GetStringLength` throws (the specification says it throws nothing): the
    // `Err` goes back, and no call follows.
    with_echo(|vm| {
        vm.host.jvm.faults.push(Fault::Throws {
            name: "GetStringLength",
            nth: 0,
            class: "java/lang/OutOfMemoryError",
        });
        let before = vm.host.jvm.calls.len();
        assert_eq!(echo(vm, jstr("abcd")).unwrap(), JVal::L(None));
        assert!(!vm.host.jvm.calls[before..].contains(&"NewString"));
        assert_eq!(
            vm.host.jvm.pending().unwrap().0,
            "java/lang/OutOfMemoryError"
        );
    });
}

#[test]
fn a_failed_load_binds_nothing_and_a_second_load_binds_again() {
    let m = lib(ECHO);
    with_stack(|| {
        // The Java declaration differs: `echo` is not static.
        let mut model = Model::for_source(ECHO).unwrap();
        model.class_mut(ECHO_CLASS).methods[1].2 = false;
        let mut vm = Machine::new(&m, JniHost::new(model)).unwrap();
        assert_eq!(vm.jni_on_load().unwrap(), JNI_ERR);
        let j = &mut vm.host.jvm;
        assert_eq!(j.pending().unwrap().0, "java/lang/NoSuchMethodError");
        assert!(j.natives.is_empty() && j.register_calls.is_empty());
        assert_eq!((j.global_count(), j.local_count()), (0, 0));
        j.clear_pending();
        // Java fixes the class (a second class loader's copy) and loads again, twice.
        j.model.class_mut(ECHO_CLASS).methods[1].2 = true;
        assert_eq!(vm.jni_on_load().unwrap(), JNI_VERSION_1_6);
        assert_eq!(vm.jni_on_load().unwrap(), JNI_VERSION_1_6);
        // The cached class is published once and used again (ADR-0031 section 6).
        assert_eq!(vm.host.jvm.global_count(), 1);
        assert_eq!(echo(&mut vm, jstr("한글")).unwrap(), jstr("한글"));
    });
    // A JVM older than JNI 1.6, a `GetEnv` that gives NULL and a table without `GetEnv`: the
    // load fails with `JNI_ERR`.
    for fault in [None, Some(Fault::GetEnvNull), Some(Fault::GetEnvMissing)] {
        with_stack(|| {
            let mut vm = Machine::new(&m, JniHost::new(Model::for_source(ECHO).unwrap())).unwrap();
            match fault {
                None => vm.host.jvm.max_version = 0x0001_0004,
                Some(f) => vm.host.jvm.faults.push(f),
            }
            assert_eq!(vm.jni_on_load().unwrap(), JNI_ERR);
            assert!(vm.host.jvm.natives.is_empty());
        });
    }
    // ART's loaders: no `getPlatformClassLoader`, and `BootClassLoader`.
    with_stack(|| {
        let mut art = Model::art();
        art.classes.push(app_class(
            ECHO_CLASS,
            &[
                ("loaded", "()Z", true, true),
                ("echo", ECHO_DESC, true, true),
            ],
        ));
        let mut vm = Machine::new(&m, JniHost::new(art)).unwrap();
        assert_eq!(vm.jni_on_load().unwrap(), JNI_VERSION_1_6);
        assert_eq!(vm.host.jvm.pending(), None);
    });
}

// ---------------------------------------------------------------------------------------
// The attack list: raw JNI that a JVM leaves undefined. The host names each.
// ---------------------------------------------------------------------------------------

/// The attack library (also a corpus program, `tests/adversarial/jni_host/raw_attacks.onu`):
/// a `#[layout(c)]` view of the `JNIEnv` table with one wrapper `j_<Name>(env, …)` per entry;
/// `run(k, s)` commits attack `k`; `obj(k)` returns a reference; `flag` takes a `jboolean`;
/// `worker` is what a thread the program started would run.
const ATTACKS: &str = include_str!("../../tests/adversarial/jni_host/raw_attacks.onu");

const ATT: &str = "dev/x/Att";
const RUN: &str = "(ILjava/lang/String;)I";

fn with_attacks<T: Send>(f: impl FnOnce(&mut Machine<JniHost>) -> T + Send) -> T {
    with_loaded(ATTACKS, Model::for_source(ATTACKS).unwrap(), f)
}

fn run(vm: &mut Machine<JniHost>, k: i32) -> Result<JVal, Diag> {
    vm.call_native(ATT, "run", RUN, None, &[JVal::I(k), jstr("abcd")])
}

/// Attack `k` stops the run with an error that holds every part of `want`.
fn stops(k: i32, want: &[&str]) {
    with_attacks(|vm| {
        let d = run(vm, k).expect_err("the host let the attack through");
        for w in want {
            assert!(d.msg.contains(w), "attack {k}: want `{w}` in: {}", d.msg);
        }
    });
}

#[test]
fn a_stale_local_reference_is_named() {
    // After `PopLocalFrame`, after `DeleteLocalRef`, and after its native returned.
    stops(1, &["GetStringLength", "stale reference", "PopLocalFrame"]);
    stops(2, &["GetStringLength", "stale reference", "DeleteLocalRef"]);
    with_attacks(|vm| {
        assert_eq!(run(vm, 3).unwrap(), JVal::I(0));
        let d = run(vm, 4).unwrap_err();
        assert!(d.msg.contains("stale reference"), "{}", d.msg);
        assert!(d.msg.contains("its native call returned"), "{}", d.msg);
    });
}

#[test]
fn a_call_with_an_exception_pending_is_named() {
    stops(
        5,
        &[
            "jni_exception_pending",
            "GetStringLength",
            "IllegalStateException",
        ],
    );
    // The exempt calls are allowed, and clearing it makes every call legal again.
    with_attacks(|vm| assert_eq!(run(vm, 27).unwrap(), JVal::I(4)));
}

#[test]
fn locals_past_the_frames_capacity_are_named() {
    stops(6, &["NewString", "local reference table overflow", "16"]);
    // `EnsureLocalCapacity` and a frame per iteration are the two legal forms.
    with_attacks(|vm| {
        assert_eq!(run(vm, 7).unwrap(), JVal::I(17));
        assert!(vm.host.jvm.max_locals > 16);
        assert_eq!(run(vm, 8).unwrap(), JVal::I(40));
        assert_eq!(vm.host.jvm.local_count(), 0);
    });
}

#[test]
fn frames_are_pushed_and_popped_in_pairs() {
    stops(16, &["PopLocalFrame without a frame"]);
    stops(17, &["1 local frame(s) pushed and not popped"]);
    // `PopLocalFrame(result)` moves the result to the outer frame.
    with_attacks(|vm| assert_eq!(run(vm, 18).unwrap(), JVal::I(3)));
}

#[test]
fn a_reference_of_the_wrong_kind_or_class_or_none_is_named() {
    stops(9, &["GetStringLength of a non-string"]);
    stops(10, &["GetStringLength", "null reference"]);
    stops(11, &["GetStringLength", "forged"]);
    stops(12, &["ThrowNew of java/lang/String, not a Throwable"]);
    stops(
        26,
        &["GetIntArrayRegion", "java/lang/String is not a `int[]`"],
    );
    stops(29, &["GetStringLength of a non-string"]);
    stops(19, &["DeleteGlobalRef", "stale reference", "deleted by"]);
    stops(20, &["DeleteLocalRef", "which is a global reference"]);
}

#[test]
fn names_are_strict_modified_utf8() {
    // RFC-0011 4.12 (B5-3): a truncated sequence a JVM could read past, and a 4-byte form.
    stops(13, &["FindClass", "not Modified UTF-8"]);
    stops(14, &["FindClass", "not Modified UTF-8"]);
    assert_eq!(from_mutf8(&[0xC0, 0x80]).unwrap(), "\0");
    assert_eq!(
        from_mutf8(&[0xED, 0xA0, 0xB4, 0xED, 0xB4, 0x9E]).unwrap(),
        "𝄞"
    );
    for bad in [
        &[0xE0u8][..],
        &[0xC1, 0x81],
        &[0xE0, 0x80, 0x80],
        &[0x80],
        &[0xF0, 0x9F, 0x98, 0x80],
        &[0xED, 0xA0, 0xB4],
    ] {
        assert!(from_mutf8(bad).is_err(), "{bad:x?}");
    }
}

#[test]
fn a_copy_past_the_buffer_is_named() {
    with_attacks(|vm| {
        let long = JVal::L(Some(Obj::Str(vec![0x41; 65])));
        let d = vm
            .call_native(ATT, "run", RUN, None, &[JVal::I(15), long])
            .unwrap_err();
        assert!(d.msg.contains("GetStringRegion"), "{}", d.msg);
        assert!(d.msg.contains("outside the buffer"), "{}", d.msg);
    });
}

#[test]
fn a_copied_or_forged_env_is_refused_twice() {
    // Issue #177 item 1: by the compiler in every safe and unsafe spelling of a copy …
    let nat = |body: &str| {
        format!(
            "fn f(env: &Env, cls: &JClass) -> bool {{ return true; }}\n#[export(jni = \"dev.x.A.a\")]\npub fn a(env: &Env, cls: &JClass) -> bool {{ {body} }}\n"
        )
    };
    for body in [
        "let e = *env; return f(&e, cls);",
        "var e = *env; return f(&e, cls);",
        "unsafe { let e = *env; return f(&e, cls); }",
        "let a = [*env]; return f(&a[0], cls);",
        "let e = if true { *env } else { *env }; return f(&e, cls);",
        "let e = { *env }; return f(&e, cls);",
        "let e: Env = *env; return f(&e, cls);",
    ] {
        let d = compile_library(&nat(body), Candidate::A).expect_err(body);
        assert_eq!(rule(&d), "boundary_type", "{body}: {}", d.to_json());
    }
    for decl in [
        "struct W { e: Env }",
        "fn g(e: Env) -> bool { return true; }",
        "fn g(e: &mut Env) -> bool { return true; }",
        "fn g(e: *Env) -> bool { return true; }",
        "fn g(e: Option<Env>) -> bool { return true; }",
        "fn g(e: &[Env; 2]) -> bool { return true; }",
    ] {
        let d = compile_library(&format!("{decl}\n{}", nat("return true;")), Candidate::A)
            .expect_err(decl);
        assert_eq!(rule(&d), "boundary_type", "{decl}: {}", d.to_json());
    }
    // … while passing the reference on, also re-borrowed, stays legal …
    for body in [
        "return f(env, cls);",
        "return f(&*env, cls);",
        "let r = &*env; return f(r, cls);",
    ] {
        compile_library(&nat(body), Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    }
    // … and by the host, when `unsafe` code builds one field by field.
    stops(21, &["GetStringLength", "a copy or a forged `Env`"]);
}

#[test]
fn a_cached_env_on_another_thread_is_named() {
    with_attacks(|vm| {
        // Thread 0 caches its `JNIEnv*` (from `GetJavaVM` and `GetEnv`) and may use it.
        assert_eq!(run(vm, 22).unwrap(), JVal::I(4));
        assert_eq!(run(vm, 23).unwrap(), JVal::I(4));
        // A second Java thread calls the native that uses the cached one.
        let t = vm.host.jvm.new_thread(true);
        vm.host.jvm.set_thread(t);
        let d = run(vm, 23).unwrap_err();
        assert!(
            d.msg.contains("the JNIEnv of thread 0 used on thread 1"),
            "{}",
            d.msg
        );
        // With its own it is fine.
        assert_eq!(run(vm, 22).unwrap(), JVal::I(4));
    });
}

#[test]
fn references_and_threads_in_the_model() {
    let mut j = Jvm::new(Model::hotspot());
    // No frame outside a native call: Java code holds objects, not JNI locals.
    assert!(
        j.local(Obj::Str(utf16("x")))
            .unwrap_err()
            .contains("no local frame")
    );
    // A global is valid on every thread.
    let g = j.global(Obj::Str(utf16("g")));
    assert_eq!(j.obj(g, "t0").unwrap(), Obj::Str(utf16("g")));
    let t = j.new_thread(true);
    j.set_thread(t);
    assert_eq!(j.obj(g, "t1").unwrap(), Obj::Str(utf16("g")));
    assert!(j.obj(g + 8, "t1").unwrap_err().contains("forged"));
    assert!(j.obj(0, "t1").unwrap_err().contains("null"));
}

#[test]
fn primitive_arrays_and_references_work_as_jni_says() {
    with_attacks(|vm| {
        // 6 + 7 + (-8) + 100 * 8.
        assert_eq!(run(vm, 24).unwrap(), JVal::I(805));
        // A region past the array raises `ArrayIndexOutOfBoundsException` and copies nothing.
        assert_eq!(run(vm, 25).unwrap(), JVal::I(1));
        assert_eq!(
            vm.host.jvm.pending().unwrap().0,
            "java/lang/ArrayIndexOutOfBoundsException"
        );
        vm.host.jvm.clear_pending();
        // An array no heap holds: null and `OutOfMemoryError`, not an allocation in the host.
        assert_eq!(run(vm, 30).unwrap(), JVal::I(1));
        assert_eq!(
            vm.host.jvm.pending().unwrap().0,
            "java/lang/OutOfMemoryError"
        );
        vm.host.jvm.clear_pending();
        assert_eq!(run(vm, 28).unwrap(), JVal::I(4));
        // The one global is the `String` class the glue cached at load.
        assert_eq!(
            (vm.host.jvm.global_count(), vm.host.jvm.local_count()),
            (1, 0)
        );
    });
}

#[test]
fn what_a_native_returns_is_checked() {
    let obj = |vm: &mut Machine<JniHost>, k: i32| {
        vm.call_native(ATT, "obj", "(I)Ljava/lang/String;", None, &[JVal::I(k)])
    };
    with_attacks(|vm| {
        assert_eq!(obj(vm, 0).unwrap(), JVal::L(Some(Obj::Str(vec![0x41; 3]))));
        for (k, want) in [
            (1, "stale reference"),
            (2, "is a java/lang/Class, not the java/lang/String"),
            (4, "stale reference"),
            (5, "forged"),
        ] {
            let d = obj(vm, k).unwrap_err();
            assert!(d.msg.contains("the result of obj"), "{}", d.msg);
            assert!(d.msg.contains(want), "{k}: {}", d.msg);
        }
        // A reference the caller passes as it is (the first local the JVM ever made, long
        // dead): named at its first use.
        let d = vm
            .call_native(
                ATT,
                "run",
                RUN,
                None,
                &[JVal::I(28), JVal::Ref(0x7700_0010)],
            )
            .unwrap_err();
        assert!(d.msg.contains("stale reference"), "{}", d.msg);
    });
}

#[test]
fn a_jboolean_other_than_0_or_1_traps_at_the_boundary() {
    with_attacks(|vm| {
        let f = |vm: &mut Machine<JniHost>, b: u8| {
            vm.call_native(ATT, "flag", "(Z)Z", None, &[JVal::Z(b)])
        };
        assert_eq!(f(vm, 0).unwrap(), JVal::Z(1));
        assert_eq!(f(vm, 1).unwrap(), JVal::Z(0));
        let d = f(vm, 2).unwrap_err();
        assert_eq!(d.kind, "trap");
        assert!(d.msg.starts_with("boundary_bool"), "{}", d.msg);
        // The frame of the trapped call is gone; the next call is clean.
        assert_eq!(vm.host.jvm.local_count(), 0);
        assert_eq!(f(vm, 1).unwrap(), JVal::Z(0));
    });
}

#[test]
fn a_native_thread_attaches_and_detaches() {
    with_attacks(|vm| {
        let t = vm.host.jvm.new_thread(false);
        vm.host.jvm.set_thread(t);
        // Detached: `GetEnv` gives `JNI_EDETACHED`; attached: the thread's own `JNIEnv`.
        assert_eq!(
            vm.call_c("worker", &[VM, 0]).unwrap() as i32,
            JNI_VERSION_1_6
        );
        assert!(!vm.host.jvm.threads[t].attached);
        // Its `JNIEnv` after `DetachCurrentThread` is no longer one.
        let d = vm.call_c("worker", &[VM, 1]).unwrap_err();
        assert!(d.msg.contains("stale JNIEnv"), "{}", d.msg);
        assert!(d.msg.contains("thread 1 detached"), "{}", d.msg);
        // Left attached, it stays attached; `GetEnv` then succeeds, which `worker` reports.
        vm.call_c("worker", &[VM, 2]).unwrap();
        assert!(vm.host.jvm.threads[t].attached);
        assert_eq!(vm.call_c("worker", &[VM, 0]).unwrap() as i32, -1);
        // A native thread never runs a native method.
        let d = run(vm, 28).unwrap_err();
        assert!(d.msg.contains("is not a Java thread"), "{}", d.msg);
        // A Java thread is never detached by native code.
        vm.host.jvm.set_thread(0);
        let d = vm.call_c("worker", &[VM, 3]).unwrap_err();
        assert!(
            d.msg.contains("DetachCurrentThread on thread 0"),
            "{}",
            d.msg
        );
        // The `JavaVM*` is the JVM's.
        let d = vm.call_c("worker", &[VM + 8, 0]).unwrap_err();
        assert!(
            d.msg.contains("no JNIEnv, JavaVM or JNI table entry"),
            "{}",
            d.msg
        );
    });
}

// ---------------------------------------------------------------------------------------
// Review round 1 of #180: the buffer a call was given (B1), and the JNI specification at
// its edges (N1 to N5).
// ---------------------------------------------------------------------------------------

/// `tests/adversarial/jni_host/buffer_bounds.onu`: copies through a buffer that is part of a
/// larger memory object.
const BUF: &str = include_str!("../../tests/adversarial/jni_host/buffer_bounds.onu");

fn with_buf<T: Send>(f: impl FnOnce(&mut Machine<JniHost>) -> T + Send) -> T {
    with_loaded(BUF, Model::for_source(BUF).unwrap(), f)
}

fn buf(vm: &mut Machine<JniHost>, k: i32) -> Result<JVal, Diag> {
    vm.call_native(
        "dev/x/Buf",
        "run",
        RUN,
        None,
        &[JVal::I(k), jstr("ABCDEFGH")],
    )
}

/// Attack `k` and `k + 2 * step`, … of the four families are stopped and named; the call
/// after each (`k + 1`) is the legal form and gives `legal`.
fn buffer_family(first: i32, legal: [i32; 4]) {
    let fns = [
        ("GetStringRegion", "writes"),
        ("NewString", "reads"),
        ("GetIntArrayRegion", "writes"),
        ("SetIntArrayRegion", "reads"),
    ];
    with_buf(|vm| {
        for (i, (f, verb)) in fns.iter().enumerate() {
            let k = first + 2 * i as i32;
            let d = buf(vm, k).expect_err("the host let the copy through");
            assert!(d.msg.contains(f), "{k}: {}", d.msg);
            assert!(d.msg.contains(verb), "{k}: {}", d.msg);
            assert!(d.msg.contains("outside the buffer"), "{k}: {}", d.msg);
            assert!(d.msg.contains("through a buffer of 4"), "{k}: {}", d.msg);
            // Nothing was copied and no exception is left; the same call inside the buffer
            // works and leaves the neighbour as it was.
            assert_eq!(vm.host.jvm.pending(), None, "{k}");
            assert_eq!(buf(vm, k + 1).unwrap(), JVal::I(legal[i]), "{}", k + 1);
        }
    });
}

#[test]
fn a_copy_past_a_struct_field_is_named() {
    // `Two { a: [u16; 4], b: [u16; 4] }`, the call gets `&mut w.a` and a count of 8: the
    // reproducer of the review, where `w.b` was overwritten without an error.
    buffer_family(1, [6807, 4, 7, 500]);
}

#[test]
fn a_copy_past_a_row_of_an_array_is_named() {
    // `[[T; 4]; 2]`, the call gets `&mut m[0]` and a count of 8.
    buffer_family(11, [6807, 4, 7, 500]);
}

#[test]
fn a_copy_past_the_array_of_an_element_pointer_is_named() {
    // `&mut w.u[4]` of a field `u: [T; 8]`, a count of 5: the pointer's type has no length,
    // the allocation's has.
    buffer_family(21, [6807, 4, 8, 500]);
    with_buf(|vm| {
        // A pointer to a lone value is a buffer of one.
        let d = buf(vm, 29).unwrap_err();
        assert!(
            d.msg
                .contains("GetStringRegion: writes 2 element(s) through a buffer of 1"),
            "{}",
            d.msg
        );
    });
}

#[test]
fn the_field_of_a_one_slot_struct_in_an_array_is_a_buffer_of_one() {
    // #179 N-a: `[W1; 3]` with `W1 { v: u16 }`, the call gets `&mut xs[1].v` and a count of
    // 2. The struct and its field share a slot, so the host took the pointer for one to a row
    // of structs and let the copy run into `xs[2].v`.
    with_buf(|vm| {
        let d = buf(vm, 31).unwrap_err();
        assert!(
            d.msg
                .contains("GetStringRegion: writes 2 element(s) through a buffer of 1"),
            "{}",
            d.msg
        );
        assert_eq!(buf(vm, 32).unwrap(), JVal::I(0x41 * 100 + 7));
    });
}

#[test]
fn register_natives_reads_its_records_inside_the_array_it_was_given() {
    // #179 N-e: one `JNINativeMethod` and `nMethods` = 2.
    with_buf(|vm| {
        let d = buf(vm, 33).unwrap_err();
        assert!(
            d.msg.contains(
                "RegisterNatives: reads 2 record(s) through an array of 1: record 1 is outside the buffer"
            ),
            "{}",
            d.msg
        );
        // Nothing was bound by the refused call, and the one record with a NULL name is
        // refused for its name.
        assert_eq!(vm.host.jvm.register_calls.len(), 1);
        let d = buf(vm, 34).unwrap_err();
        assert!(d.msg.contains("RegisterNatives"), "{}", d.msg);
        assert!(!d.msg.contains("outside the buffer"), "{}", d.msg);
        assert_eq!(vm.host.jvm.register_calls.len(), 1);
    });
}

#[test]
fn a_c_string_ends_inside_its_buffer() {
    with_buf(|vm| {
        // Four bytes without a NUL in `a: [u8; 4]`; the NUL is in the next field.
        let d = buf(vm, 9).unwrap_err();
        assert!(d.msg.contains("FindClass"), "{}", d.msg);
        assert!(
            d.msg.contains("not NUL-terminated inside its buffer"),
            "{}",
            d.msg
        );
        assert_eq!(buf(vm, 10).unwrap(), JVal::I(1));
    });
}

#[test]
fn the_stated_limit_of_the_buffer_check() {
    // ADR-0034 decision 3: a pointer to element 2 of `[u16; 8]` that the program means as a
    // range of two is bounded by the array's end, not by the range: six units are written
    // and nothing is reported. If this starts to fail, the host got stricter: update the ADR
    // and `spec/ir-v0.md`.
    with_buf(|vm| assert_eq!(buf(vm, 30).unwrap(), JVal::I(7007)));
}

/// `tests/adversarial/jni_host/spec_edges.onu`.
const EDGES: &str = include_str!("../../tests/adversarial/jni_host/spec_edges.onu");
const EDGE: &str = "dev/x/Edge";

fn with_edges<T: Send>(model: Model, f: impl FnOnce(&mut Machine<JniHost>) -> T + Send) -> T {
    with_loaded(EDGES, model, f)
}

fn edges_model() -> Model {
    Model::for_source(EDGES).unwrap()
}

fn edge(vm: &mut Machine<JniHost>, k: i32) -> Result<JVal, Diag> {
    vm.call_native(EDGE, "edge", RUN, None, &[JVal::I(k), jstr("abcd")])
}

#[test]
fn get_env_grants_only_the_jni_versions_the_jvm_has() {
    with_edges(edges_model(), |vm| {
        let ver = |vm: &mut Machine<JniHost>, v: i32| {
            vm.call_native(EDGE, "ver", "(I)I", None, &[JVal::I(v)])
                .unwrap()
        };
        for v in [0x10001, 0x10002, 0x10004, 0x10006] {
            assert_eq!(ver(vm, v), JVal::I(0), "{v:#x}");
        }
        // Not a version constant, or one above the JVM's: `JNI_EVERSION`, and NULL in `*penv`
        // (`ver` adds 1000 when it is not).
        for v in [
            0,
            7,
            0x10003,
            0x10005,
            0x10007,
            0x10008,
            0x90000,
            0x7fff_ffff,
            i32::MIN,
            -1,
        ] {
            assert_eq!(ver(vm, v), JVal::I(JNI_EVERSION), "{v:#x}");
        }
        // A newer JVM grants its own constants and still nothing between them.
        vm.host.jvm.max_version = 0x0009_0000;
        assert_eq!(ver(vm, 0x10008), JVal::I(0));
        assert_eq!(ver(vm, 0x90000), JVal::I(0));
        assert_eq!(ver(vm, 0x10007), JVal::I(JNI_EVERSION));
        assert_eq!(ver(vm, 0xa0000), JVal::I(JNI_EVERSION));
    });
    assert!(version_supported(0x10006, JNI_VERSION_1_6));
    assert!(!version_supported(0x10006, 0x10004));
}

#[test]
fn the_jnienv_of_an_earlier_attach_is_stale() {
    for (k, want) in [
        // A read of the old `JNIEnv`'s table word.
        (1, "read at"),
        // A call through the live table with the old `JNIEnv*`.
        (2, "GetVersion: stale JNIEnv"),
    ] {
        with_edges(edges_model(), |vm| {
            let t = vm.host.jvm.new_thread(false);
            vm.host.jvm.set_thread(t);
            // The second attach gives another address (`reattach` checks it) that works.
            assert_eq!(
                vm.call_c("reattach", &[VM, 0]).unwrap() as i32,
                JNI_VERSION_1_6
            );
            assert_eq!(vm.host.jvm.env_of(t), 0);
            let d = vm.call_c("reattach", &[VM, k]).unwrap_err();
            assert!(d.msg.contains(want), "{k}: {}", d.msg);
            assert!(d.msg.contains("stale JNIEnv"), "{k}: {}", d.msg);
            assert!(d.msg.contains("thread 1 detached"), "{k}: {}", d.msg);
            // The thread is attached (the failed run did not reach its detach) with a
            // `JNIEnv` no other attach had.
            let e = vm.host.jvm.env_of(t);
            assert!(e != 0 && e != vm.host.jvm.env_of(0));
        });
    }
}

#[test]
fn find_class_without_a_java_frame_uses_the_system_loader() {
    let lookup = |vm: &mut Machine<JniHost>, k: u64| {
        let t = vm.host.jvm.new_thread(false);
        vm.host.jvm.set_thread(t);
        let r = vm.call_c("lookup", &[VM, k]).unwrap() as i32;
        assert_eq!(vm.host.jvm.pending(), None);
        vm.host.jvm.set_thread(0);
        r
    };
    // HotSpot: the system loader is the application loader. It finds the app class and the
    // boot classes, not a class of another loader.
    let mut hotspot = edges_model();
    let mut other = app_class("p/Other", &[]);
    other.loader = APP2;
    hotspot.classes.push(other);
    with_edges(hotspot, |vm| {
        assert_eq!(lookup(vm, 0), 1);
        assert_eq!(lookup(vm, 1), 1);
        assert_eq!(lookup(vm, 2), 0);
        // Inside a native the class of the native is found.
        assert_eq!(edge(vm, 10).unwrap(), JVal::I(1));
    });
    // ART: a thread the program attached does not see the app's classes.
    let mut art = Model::art();
    art.classes
        .extend(edges_model().classes.into_iter().filter(|c| c.name == EDGE));
    with_edges(art, |vm| {
        assert_eq!(lookup(vm, 0), 0);
        assert_eq!(lookup(vm, 1), 1);
        assert_eq!(edge(vm, 10).unwrap(), JVal::I(1));
    });
}

#[test]
fn the_host_follows_the_jni_specification_at_its_edges() {
    with_edges(edges_model(), |vm| {
        // `PushLocalFrame` is one of the calls JNI allows with an exception pending.
        assert_eq!(edge(vm, 1).unwrap(), JVal::I(0));
        assert_eq!(vm.host.jvm.pending(), None);
        assert!(EXEMPT.contains(&"PushLocalFrame"));
        // `ThrowNew(cls, NULL)`: a throwable without a message.
        assert_eq!(edge(vm, 2).unwrap(), JVal::I(0));
        assert_eq!(
            vm.host.jvm.pending(),
            Some(("java/lang/IllegalStateException".into(), String::new()))
        );
        vm.host.jvm.clear_pending();
        // `NewString(NULL, 0)` is the empty string; with a length it is an error.
        assert_eq!(edge(vm, 3).unwrap(), JVal::I(0));
        let d = edge(vm, 4).unwrap_err();
        assert!(
            d.msg.contains("NewString: a NULL buffer with length 3"),
            "{}",
            d.msg
        );
        // `IsSameObject` is identity: a global of the string is the string, two new strings
        // of one text are two objects, NULL is NULL only.
        assert_eq!(edge(vm, 5).unwrap(), JVal::I(1010));
        // `IsInstanceOf(NULL, cls)` is true.
        assert_eq!(edge(vm, 6).unwrap(), JVal::I(11));
        // `DeleteLocalRef(NULL)`, `DeleteGlobalRef(NULL)`; `NewGlobalRef(NULL)` is NULL.
        assert_eq!(edge(vm, 7).unwrap(), JVal::I(0));
        assert_eq!(vm.host.jvm.global_count(), 1);
        let d = edge(vm, 8).unwrap_err();
        assert!(
            d.msg.contains("local reference table overflow"),
            "{}",
            d.msg
        );
        assert_eq!(edge(vm, 9).unwrap(), JVal::I(17));
    });
}

#[test]
fn a_table_view_with_a_wrong_slot_is_named() {
    // `GetStringLength` (164) declared one slot early (`NewString`) and one late.
    for (pad, want) in [
        (163, "NewString takes 3 argument(s) in C, called with 2"),
        (
            165,
            "the program called GetStringChars, which host.jni does not provide",
        ),
    ] {
        let src = format!(
            r#"
#[layout(c)] pub struct Table {{ r0: [u64; {pad}], len: Option<unsafe fn(&Env, u64) -> i32> }}
#[layout(c)] pub struct TableAt {{ p: *Table }}
#[export(jni = "dev.x.W.len")]
pub fn len(env: &Env, cls: &JClass, s: Option<&JString>) -> i32 {{
    var t = TableAt {{ p: 0 }};
    unsafe {{
        t.p = env.functions;
        let f = (*t.p).len;
        match s {{
            Some(x) => {{ match f {{ Some(g) => {{ return g(env, x.raw); }} None => {{ return -1; }} }} }}
            None => {{ return -2; }}
        }}
    }}
}}
"#
        );
        with_loaded(&src, Model::for_source(&src).unwrap(), |vm| {
            let d = vm
                .call_native(
                    "dev/x/W",
                    "len",
                    "(Ljava/lang/String;)I",
                    None,
                    &[jstr("ab")],
                )
                .unwrap_err();
            assert!(d.msg.contains(want), "{}", d.msg);
        });
    }
}

#[test]
fn issue_177_generated_names_and_duplicate_exports() {
    let nat = "#[export(jni = \"dev.x.A.a\")]\npub fn a(env: &Env, cls: &JClass) -> bool { return true; }\n";
    // Item 2: no position names a generated item; item 6: a definition is reported on the
    // user's line.
    for (decl, want) in [
        ("fn g(v: &JniXVm) -> i32 { return 0; }", "private_item"),
        (
            "fn g(v: &JniXVm) -> i32 { return JNI_OnLoad(v, 0); }",
            "private_item",
        ),
        (
            "fn g() { unsafe { let x = JniXLoadEnv { functions: 0 }; } }",
            "private_item",
        ),
        ("mod m { pub fn g() { jnix_load(0); } }", "private_item"),
        (
            "fn g() -> u64 { return JNIX_CLS_0.load(); }",
            "private_item",
        ),
        ("struct S { t: JniXTblAt }", "private_item"),
        ("fn JNI_OnLoad() {}", "jni_reserved"),
        ("struct JniXMine { a: u32 }", "jni_reserved"),
        ("fn jnix_mine() {}", "jni_reserved"),
        ("global JNIX_MINE: Atomic<u64> = 0;", "jni_reserved"),
    ] {
        let d = compile_library(&format!("\n\n{decl}\n{nat}"), Candidate::A).expect_err(decl);
        assert_eq!(rule(&d), want, "{decl}: {}", d.to_json());
        assert_eq!(d.line, 3, "{decl}: {}", d.to_json());
    }
    // Item 3: the glue's locals `fc` and `tn` are in the hygiene space; a program may use
    // both names for its own functions and locals.
    lib(&format!(
        "fn fc() -> bool {{ return true; }}\nfn tn() -> bool {{ let fc = 1; let tn = 2; return fc + tn == 3; }}\n{nat}"
    ));
    // Item 4: a second plain export on one function is an error, not a silent last-wins.
    let d = compile_library(
        "#[export(\"s1\")] #[export(\"s2\")] pub fn g() {}\n",
        Candidate::A,
    )
    .unwrap_err();
    assert!(
        d.msg.contains("exported under one symbol"),
        "{}",
        d.to_json()
    );
    // A program without a native keeps every one of these names.
    let m = compile_library(
        "struct Env { a: u32 }\nfn jnix_mine(e: Env) -> u32 { return e.a; }\n#[export(\"go\")] pub fn go() -> u32 { let e = Env { a: 7 }; return jnix_mine(e); }\n",
        Candidate::A,
    );
    assert!(m.is_ok(), "{:?}", m.err().map(|d| d.to_json()));
}

// ---------------------------------------------------------------------------------------
// `std::jni` (RFC-0011 core step 5, ADR-0037): safe code against the strict host. Each test
// is one thing a JVM leaves undefined; the program has no `unsafe`.
// ---------------------------------------------------------------------------------------

const STD: &str = include_str!("../../tests/adversarial/jni_host/std_jni.onu");
const STD_CLASS: &str = "dev/x/Std";

fn with_std<T: Send>(f: impl FnOnce(&mut Machine<JniHost>) -> T + Send) -> T {
    assert!(
        !STD.contains("unsafe {"),
        "the std::jni cases are safe code"
    );
    with_loaded(STD, Model::for_source(STD).unwrap(), f)
}

/// `Std.run(k, s)`, with the JNI calls it made.
fn srun(vm: &mut Machine<JniHost>, k: i32, s: JVal) -> (Result<JVal, Diag>, Vec<&'static str>) {
    vm.host.jvm.calls.clear();
    let r = vm.call_native(STD_CLASS, "run", RUN, None, &[JVal::I(k), s]);
    (r, vm.host.jvm.calls.clone())
}

fn smk(vm: &mut Machine<JniHost>, k: i32, s: JVal) -> Result<JVal, Diag> {
    vm.host.jvm.calls.clear();
    vm.call_native(
        STD_CLASS,
        "mk",
        "(ILjava/lang/String;)Ljava/lang/String;",
        None,
        &[JVal::I(k), s],
    )
}

fn sints(vm: &mut Machine<JniHost>, k: i32) -> (Result<JVal, Diag>, Vec<&'static str>) {
    vm.host.jvm.calls.clear();
    let r = vm.call_native(STD_CLASS, "ints", "(I)I", None, &[JVal::I(k)]);
    (r, vm.host.jvm.calls.clone())
}

/// The call ended in the `std::jni` trap `name`.
fn std_trap(r: Result<JVal, Diag>, name: &str) {
    let d = r.expect_err("no trap");
    assert_eq!(d.kind, "trap", "{}", d.to_json());
    assert!(d.msg.starts_with(name), "want {name}: {}", d.msg);
}

fn pending_class(vm: &mut Machine<JniHost>) -> String {
    let p = vm.host.jvm.pending().expect("an exception is pending").0;
    vm.host.jvm.clear_pending();
    p
}

/// A model with `faults`, loaded.
fn with_std_faults<T: Send>(
    faults: Vec<Fault>,
    f: impl FnOnce(&mut Machine<JniHost>) -> T + Send,
) -> T {
    with_std(|vm| {
        vm.host.jvm.faults = faults;
        f(vm)
    })
}

#[test]
fn std_strings_round_trip_and_never_copy_past_a_buffer() {
    with_std(|vm| {
        assert_eq!(srun(vm, 1, jstr("ABC")).0.unwrap(), JVal::I(3));
        assert_eq!(srun(vm, 1, jstr("한글😀")).0.unwrap(), JVal::I(10));
        // Longer than the UTF-16 buffer: `TooLong(5)`, and `GetStringRegion` is not called,
        // so the buffer keeps its 7s (1000 + 5 + 7).
        let (r, calls) = srun(vm, 2, jstr("ABCDE"));
        assert_eq!(r.unwrap(), JVal::I(1012));
        assert!(calls.contains(&"GetStringLength"), "{calls:?}");
        assert!(!calls.contains(&"GetStringRegion"), "{calls:?}");
        // The UTF-8 side is too small: `DstFull` at unit 1; a lone surrogate is `Invalid`
        // at its index, and U+FFFD only when the program asked for it.
        assert_eq!(srun(vm, 3, jstr("한글")).0.unwrap(), JVal::I(2001));
        let lone = JVal::L(Some(Obj::Str(vec![0x41, 0xD800, 0x42])));
        assert_eq!(srun(vm, 4, lone.clone()).0.unwrap(), JVal::I(3001));
        assert_eq!(srun(vm, 5, lone).0.unwrap(), JVal::I(5));
        // `null` is `None`: no JNI call at all.
        let (r, calls) = srun(vm, 28, JVal::L(None));
        assert_eq!(r.unwrap(), JVal::I(-28));
        assert!(calls.is_empty(), "{calls:?}");
        // New strings.
        assert_eq!(smk(vm, 1, jstr("x")).unwrap(), jstr("한글 text 😀"));
        assert_eq!(smk(vm, 2, jstr("x")).unwrap(), jstr(""));
        assert_eq!(
            smk(vm, 3, jstr("round😀trip")).unwrap(),
            jstr("round😀trip")
        );
        assert_eq!(smk(vm, 4, jstr("x")).unwrap(), JVal::L(None));
        assert_eq!(
            smk(vm, 6, JVal::L(Some(Obj::Str(vec![0x41, 0xDC00])))).unwrap(),
            jstr("A\u{FFFD}")
        );
        assert_eq!(vm.host.jvm.local_count(), 0);
    });
}

#[test]
fn std_never_trusts_a_length_the_jvm_gives() {
    // A JVM that says the string is longer than it is, or of negative length: std's count
    // for `GetStringRegion` is at most the buffer it has (16 units), or no call is made.
    with_std_faults(vec![Fault::LengthIs(17)], |vm| {
        let (r, calls) = srun(vm, 1, jstr("ABC"));
        assert_eq!(r.unwrap(), JVal::I(1017));
        assert!(!calls.contains(&"GetStringRegion"), "{calls:?}");
    });
    with_std_faults(vec![Fault::LengthIs(-1)], |vm| {
        let (r, calls) = srun(vm, 1, jstr("ABC"));
        // `Err(JniError::Version)` with nothing pending: the glue throws.
        assert_eq!(r.unwrap(), JVal::I(0));
        assert!(!calls.contains(&"GetStringRegion"), "{calls:?}");
        assert_eq!(pending_class(vm), "java/lang/IllegalStateException");
    });
    with_std_faults(vec![Fault::LengthIs(1 << 20)], |vm| {
        let (r, calls) = srun(vm, 1, jstr("ABC"));
        assert_eq!(r.unwrap(), JVal::I(1000 + (1 << 20)));
        assert!(!calls.contains(&"GetStringRegion"), "{calls:?}");
    });
    // A length inside the buffer but past the string: the JVM's own range check throws
    // (`StringIndexOutOfBoundsException`), and std returns the `Err` without decoding.
    with_std_faults(vec![Fault::LengthIs(9)], |vm| {
        let (r, _) = srun(vm, 1, jstr("ABC"));
        assert_eq!(r.unwrap(), JVal::I(0));
        assert_eq!(
            pending_class(vm),
            "java/lang/StringIndexOutOfBoundsException"
        );
    });
}

#[test]
fn std_makes_no_jni_call_with_an_exception_pending() {
    with_std(|vm| {
        // 7: `throw_new`, then a read: the trap comes before `GetStringLength`.
        let (r, calls) = srun(vm, 7, jstr("x"));
        std_trap(r, "jni_exception_pending");
        assert!(!calls.contains(&"GetStringLength"), "{calls:?}");
        assert_eq!(pending_class(vm), "java/lang/IllegalStateException");
        // 19: nor is a local frame pushed.
        let (r, calls) = srun(vm, 19, jstr("x"));
        std_trap(r, "jni_exception_pending");
        assert!(!calls.contains(&"PushLocalFrame"), "{calls:?}");
        vm.host.jvm.clear_pending();
        // 8: taken first (`ExceptionOccurred`, `ExceptionClear`), every call is legal again.
        let (r, calls) = srun(vm, 8, jstr("x"));
        assert_eq!(r.unwrap(), JVal::I(1));
        assert!(calls.contains(&"ExceptionClear"), "{calls:?}");
        assert_eq!(vm.host.jvm.pending(), None);
        // 18: nothing pending is `None`.
        assert_eq!(srun(vm, 18, jstr("x")).0.unwrap(), JVal::I(0));
        // 17 and 20: a `Global<T>` dropped and a frame popped on the way out of an `Err`,
        // both with the exception pending: the two calls JNI allows then, and no trap.
        let (r, calls) = srun(vm, 17, jstr("kept"));
        assert_eq!(r.unwrap(), JVal::I(0));
        assert!(calls.contains(&"DeleteGlobalRef"), "{calls:?}");
        assert_eq!(pending_class(vm), "java/lang/IllegalArgumentException");
        let (r, calls) = srun(vm, 20, jstr("x"));
        assert_eq!(r.unwrap(), JVal::I(0));
        assert!(calls.contains(&"PopLocalFrame"), "{calls:?}");
        assert_eq!(pending_class(vm), "java/lang/IllegalArgumentException");
    });
    // A JNI call of std's that throws in the middle: the next call is not made.
    with_std_faults(
        vec![Fault::Throws {
            name: "GetStringRegion",
            nth: 0,
            class: "java/lang/OutOfMemoryError",
        }],
        |vm| {
            let (r, _) = srun(vm, 1, jstr("ABC"));
            assert_eq!(r.unwrap(), JVal::I(0));
            assert_eq!(pending_class(vm), "java/lang/OutOfMemoryError");
        },
    );
    with_std_faults(
        vec![Fault::Throws {
            name: "NewString",
            nth: 0,
            class: "java/lang/OutOfMemoryError",
        }],
        |vm| {
            assert_eq!(smk(vm, 1, jstr("x")).unwrap(), JVal::L(None));
            assert_eq!(pending_class(vm), "java/lang/OutOfMemoryError");
        },
    );
}

#[test]
fn std_throws_only_a_throwable_by_a_checked_name() {
    with_std(|vm| {
        // Not a JNI class name: stopped before any JNI call.
        for k in [9, 26, 27] {
            let (r, calls) = srun(vm, k, jstr("x"));
            std_trap(r, "jni_bad_name");
            assert!(!calls.contains(&"FindClass"), "{k}: {calls:?}");
            assert!(!calls.contains(&"ThrowNew"), "{k}: {calls:?}");
            assert_eq!(vm.host.jvm.pending(), None);
        }
        // 10: a message is not a name. Its scalar above U+FFFF is thrown, as the surrogate
        // pair Modified UTF-8 has for it (ADR-0041 decision 1).
        let (r, _) = srun(vm, 10, jstr("x"));
        assert_eq!(r.unwrap(), JVal::I(0));
        assert_eq!(
            vm.host.jvm.pending(),
            Some(("java/lang/Error".into(), "😀".into()))
        );
        vm.host.jvm.clear_pending();
        // A class that is not there: Java sees the JVM's own error.
        let (r, calls) = srun(vm, 11, jstr("x"));
        assert_eq!(r.unwrap(), JVal::I(0));
        assert!(!calls.contains(&"ThrowNew"), "{calls:?}");
        assert_eq!(pending_class(vm), "java/lang/NoClassDefFoundError");
        // `ThrowNew` with a class that is not a `Throwable` is undefined: never called.
        let (r, calls) = srun(vm, 12, jstr("x"));
        std_trap(r, "jni_not_throwable");
        assert!(calls.contains(&"IsAssignableFrom"), "{calls:?}");
        assert!(!calls.contains(&"ThrowNew"), "{calls:?}");
        assert_eq!(vm.host.jvm.pending(), None);
        // The two class references of a throw are deleted: a loop of throws fills no table.
        let (r, calls) = srun(vm, 17, jstr("kept"));
        assert_eq!(r.unwrap(), JVal::I(0));
        assert_eq!(calls.iter().filter(|c| **c == "DeleteLocalRef").count(), 2);
        vm.host.jvm.clear_pending();
    });
}

#[test]
fn std_local_frames_bound_the_references_and_keep_none() {
    with_std(|vm| {
        // 13: 50 locals in 5 frames of 10; the native's own frame never holds more than
        // its two arguments.
        let (r, calls) = srun(vm, 13, jstr("x"));
        assert_eq!(r.unwrap(), JVal::I(50));
        assert_eq!(calls.iter().filter(|c| **c == "PushLocalFrame").count(), 5);
        assert_eq!(calls.iter().filter(|c| **c == "PopLocalFrame").count(), 5);
        assert!(vm.host.jvm.max_locals <= 10, "{}", vm.host.jvm.max_locals);
        assert_eq!(vm.host.jvm.locals_at_return, 2);
        // 14 and 15: more locals than the frame holds is the program's defect, and the one
        // thing here the JVM is left to report (ART aborts; RFC-0011 4.10).
        for k in [14, 15] {
            let d = srun(vm, k, jstr("x")).0.unwrap_err();
            assert!(
                d.msg.contains("local reference table overflow"),
                "{}",
                d.msg
            );
        }
        // 22: a negative capacity is not passed on.
        let (r, calls) = srun(vm, 22, jstr("x"));
        assert_eq!(r.unwrap(), JVal::I(0));
        assert!(!calls.contains(&"PushLocalFrame"), "{calls:?}");
        vm.host.jvm.clear_pending();
        // 25: what crosses a frame is an owned global reference in the context.
        assert_eq!(srun(vm, 25, jstr("kept")).0.unwrap(), JVal::I(4));
        assert_eq!(vm.host.jvm.global_count(), 1);
    });
    // `PushLocalFrame` fails: the callee does not run and nothing is popped.
    with_std_faults(
        vec![Fault::Throws {
            name: "PushLocalFrame",
            nth: 0,
            class: "java/lang/OutOfMemoryError",
        }],
        |vm| {
            let (r, calls) = srun(vm, 13, jstr("x"));
            assert_eq!(r.unwrap(), JVal::I(0));
            assert!(!calls.contains(&"PopLocalFrame"), "{calls:?}");
            assert!(!calls.contains(&"NewString"), "{calls:?}");
            assert_eq!(pending_class(vm), "java/lang/OutOfMemoryError");
        },
    );
}

#[test]
fn std_global_references_are_deleted_once_and_work_on_any_thread() {
    with_std(|vm| {
        // The one global at rest is the class the glue cached at load.
        assert_eq!(vm.host.jvm.global_count(), 1);
        let (r, calls) = srun(vm, 16, jstr("kept"));
        assert_eq!(r.unwrap(), JVal::I(4));
        assert_eq!(calls.iter().filter(|c| **c == "NewGlobalRef").count(), 1);
        assert_eq!(calls.iter().filter(|c| **c == "DeleteGlobalRef").count(), 1);
        // The destructor asks the `Vm` cell for this thread's `JNIEnv`.
        assert!(calls.contains(&"GetEnv"), "{calls:?}");
        assert_eq!(vm.host.jvm.global_count(), 1);
        // 21: an upcast, a global of it and a local back.
        assert_eq!(srun(vm, 21, jstr("x")).0.unwrap(), JVal::I(1));
        // mk 5: the object goes back to Java as a new local after its global is deleted.
        assert_eq!(smk(vm, 5, jstr("kept")).unwrap(), jstr("kept"));
        assert_eq!(vm.host.jvm.global_count(), 1);
        // The `Vm` cell was written by the load.
        assert_eq!(srun(vm, 24, jstr("x")).0.unwrap(), JVal::I(1));
        // The same on another Java thread: its own `JNIEnv`, its own locals.
        let t = vm.host.jvm.new_thread(true);
        vm.host.jvm.set_thread(t);
        assert_eq!(srun(vm, 16, jstr("kept")).0.unwrap(), JVal::I(4));
        assert_eq!(srun(vm, 13, jstr("x")).0.unwrap(), JVal::I(50));
        assert_eq!(smk(vm, 3, jstr("other")).unwrap(), jstr("other"));
        assert_eq!(
            (vm.host.jvm.global_count(), vm.host.jvm.local_count()),
            (1, 0)
        );
    });
    // `NewGlobalRef` fails: an `Err`, no `Global` is made and so none is deleted.
    with_std_faults(
        vec![Fault::Throws {
            name: "NewGlobalRef",
            nth: 0,
            class: "java/lang/OutOfMemoryError",
        }],
        |vm| {
            let (r, calls) = srun(vm, 16, jstr("kept"));
            assert_eq!(r.unwrap(), JVal::I(0));
            assert!(!calls.contains(&"DeleteGlobalRef"), "{calls:?}");
            assert!(!calls.contains(&"NewLocalRef"), "{calls:?}");
            assert_eq!(pending_class(vm), "java/lang/OutOfMemoryError");
        },
    );
    with_std_faults(vec![Fault::NullEntry("NewGlobalRef")], |vm| {
        std_trap(srun(vm, 16, jstr("kept")).0, "jni_no_function");
    });
}

#[test]
fn std_arrays_copy_exactly_the_view_they_are_given() {
    with_std(|vm| {
        assert_eq!(sints(vm, 1).0.unwrap(), JVal::I(5));
        assert_eq!(sints(vm, 2).0.unwrap(), JVal::I(10));
        // 3 and 8: a range outside the array is refused by std before the region call.
        for k in [3, 8] {
            let (r, calls) = sints(vm, k);
            assert_eq!(r.unwrap(), JVal::I(0));
            assert_eq!(
                pending_class(vm),
                "java/lang/ArrayIndexOutOfBoundsException"
            );
            if k == 3 {
                assert!(!calls.contains(&"GetIntArrayRegion"), "{calls:?}");
            }
        }
        // 4: 70 elements in two calls of at most 64.
        let (r, calls) = sints(vm, 4);
        assert_eq!(r.unwrap(), JVal::I(248565));
        assert_eq!(
            calls.iter().filter(|c| **c == "SetIntArrayRegion").count(),
            2
        );
        // 5: a negative length never reaches `NewIntArray`.
        let (r, calls) = sints(vm, 5);
        assert_eq!(r.unwrap(), JVal::I(0));
        assert!(!calls.contains(&"NewIntArray"), "{calls:?}");
        assert_eq!(pending_class(vm), "java/lang/NegativeArraySizeException");
        // 6: a part of a buffer: `b[2..4]` gets elements 1 and 2, its neighbours keep 7.
        assert_eq!(sints(vm, 6).0.unwrap(), JVal::I(772377));
        // 7: a part of an array; a write past its end changes nothing.
        assert_eq!(sints(vm, 7).0.unwrap(), JVal::I(6713));
        // 9: the other six element types.
        assert_eq!(sints(vm, 9).0.unwrap(), JVal::I(64));
        assert_eq!(vm.host.jvm.local_count(), 0);
    });
}

#[test]
fn std_stops_at_a_jni_function_the_table_lacks() {
    for (slot, k) in [
        ("GetStringLength", 1),
        ("PushLocalFrame", 13),
        ("ExceptionOccurred", 18),
        // The check every function starts with: a table without it is `jni_no_function`,
        // not `jni_exception_pending` (ADR-0041 decision 6).
        ("ExceptionCheck", 1),
        ("ExceptionCheck", 13),
        ("ExceptionCheck", 16),
        // `throw_new` asks for room for its two class references first.
        ("EnsureLocalCapacity", 17),
    ] {
        with_std_faults(vec![Fault::NullEntry(slot)], |vm| {
            std_trap(srun(vm, k, jstr("x")).0, "jni_no_function");
        });
    }
    with_std_faults(vec![Fault::NullEntry("NewIntArray")], |vm| {
        std_trap(sints(vm, 1).0, "jni_no_function");
    });
}

#[test]
fn jni_on_load_runs_after_the_registrations_in_a_frame_of_its_own() {
    let m = lib(STD);
    with_stack(|| {
        let mut vm = Machine::new(&m, JniHost::new(Model::for_source(STD).unwrap())).unwrap();
        assert_eq!(vm.jni_on_load().unwrap(), JNI_VERSION_1_6);
        let calls = vm.host.jvm.calls.clone();
        let at = |n: &str| {
            calls
                .iter()
                .position(|c| *c == n)
                .unwrap_or_else(|| panic!("{n}: {calls:?}"))
        };
        // The `Vm` cell before any native is bound; the program's work after the last one.
        assert!(at("GetJavaVM") < at("RegisterNatives"), "{calls:?}");
        let last_reg = calls.iter().rposition(|c| *c == "RegisterNatives").unwrap();
        assert!(last_reg < at("PushLocalFrame"), "{calls:?}");
        assert!(at("PushLocalFrame") < at("NewString"), "{calls:?}");
        assert!(at("NewString") < at("PopLocalFrame"), "{calls:?}");
        // The string it made died with that frame; the load left nothing pending.
        assert_eq!(vm.host.jvm.local_count(), 0);
        assert_eq!(vm.host.jvm.pending(), None);
        assert_eq!(vm.host.jvm.natives.len(), 3);
    });
    // Its `Err`, with or without an exception, fails the load: nothing stays bound.
    for (body, want) in [
        (
            "return Err(jni::throw_new(env, \"java/lang/IllegalStateException\", \"no\"));",
            "java/lang/IllegalStateException",
        ),
        ("return Err(JniError::Version);", "java/lang/"),
    ] {
        let src = format!(
            "#[export(jni = \"dev.x.L.f\")]\npub fn f(env: &Env, cls: &JClass) -> Result<i32, JniError> {{ return Ok(1); }}\n#[jni_on_load]\nfn load(env: &Env) -> Result<(), JniError> {{ {body} }}\n"
        );
        let m = lib(&src);
        with_stack(|| {
            let mut vm = Machine::new(&m, JniHost::new(Model::for_source(&src).unwrap())).unwrap();
            assert_eq!(vm.jni_on_load().unwrap(), -1, "JNI_ERR");
            let (class, _) = vm
                .host
                .jvm
                .pending()
                .expect("the load failed with an exception");
            assert!(class.starts_with(want), "{class}");
            assert_eq!(vm.host.jvm.natives.len(), 0);
            assert!(vm.host.jvm.unregistered.contains(&"dev/x/L".to_string()));
        });
    }
}

// ---------------------------------------------------------------------------------------
// The follow-ups of core step 5 (ADR-0041, issue #185): the error paths of `std::jni`.
// ---------------------------------------------------------------------------------------

const ERRS: &str = include_str!("../../tests/adversarial/jni_host/std_errors.onu");
const ERRS_CLASS: &str = "dev/x/Errs";
const IAE: &str = "java/lang/IllegalArgumentException";

fn with_errs<T: Send>(faults: Vec<Fault>, f: impl FnOnce(&mut Machine<JniHost>) -> T + Send) -> T {
    assert!(
        !ERRS.contains("unsafe {"),
        "the std::jni cases are safe code"
    );
    with_loaded(ERRS, Model::for_source(ERRS).unwrap(), |vm| {
        vm.host.jvm.faults = faults;
        f(vm)
    })
}

/// `Errs.<name>(a, b)`, with the JNI calls it made.
fn ecall(
    vm: &mut Machine<JniHost>,
    name: &str,
    a: i32,
    b: i32,
) -> (Result<JVal, Diag>, Vec<&'static str>) {
    vm.host.jvm.calls.clear();
    let r = vm.call_native(ERRS_CLASS, name, "(II)I", None, &[JVal::I(a), JVal::I(b)]);
    (r, vm.host.jvm.calls.clone())
}

/// `Errs.full(made)`, with the JNI calls it made.
fn full(vm: &mut Machine<JniHost>, made: i32) -> (Result<JVal, Diag>, Vec<&'static str>) {
    vm.host.jvm.calls.clear();
    let r = vm.call_native(ERRS_CLASS, "full", "(I)I", None, &[JVal::I(made)]);
    (r, vm.host.jvm.calls.clone())
}

/// The bytes a scalar takes in Modified UTF-8: U+0000 two, above U+FFFF a surrogate pair.
fn mutf8_len(c: char) -> usize {
    match c as u32 {
        0 => 2,
        0x01..=0x7F => 1,
        0x80..=0x7FF => 2,
        0x800..=0xFFFF => 3,
        _ => 6,
    }
}

/// What `jni::throw_new` gives the JVM for the message `t` (ADR-0041 decision 1): `t`, or,
/// when its Modified UTF-8 is longer than 511 bytes, its longest prefix of whole scalars of
/// at most 508 bytes and then `…`.
fn thrown(t: &str) -> String {
    if t.chars().map(mutf8_len).sum::<usize>() <= 511 {
        return t.to_string();
    }
    let mut out = String::new();
    let mut k = 0;
    for c in t.chars() {
        if k + mutf8_len(c) > 508 {
            break;
        }
        k += mutf8_len(c);
        out.push(c);
    }
    out.push('…');
    out
}

/// The message `Errs.msg(kind, n)` builds (`fill` in `std_errors.onu`).
fn built(kind: i32, n: usize) -> String {
    match kind {
        0 => "a".repeat(n),
        1 => "é".repeat(n / 2),
        2 => "한".repeat(n / 3),
        3 => "😀".repeat(n / 4),
        4 => "\0".repeat(n),
        5 => "a".repeat(505) + "😀",
        6 => "a".repeat(508) + "😀",
        _ => unreachable!(),
    }
}

#[test]
fn std_throw_new_takes_any_run_time_message() {
    with_errs(vec![], |vm| {
        // No message stops the program: every one is thrown, whole or cut at a scalar with
        // a final `…`. The host reads the bytes as a JVM does, up to the NUL, and refuses
        // anything that is not strict Modified UTF-8 (`from_mutf8`), so each case also shows
        // that what `std` wrote is well formed and ends inside its buffer.
        let mut cut = 0;
        for (kind, n) in [
            (0, 0),
            (0, 3),
            (0, 508),
            (0, 509),
            (0, 511),
            (0, 512),
            (0, 600),
            (0, 5000),
            (1, 2),
            (1, 508),
            (1, 510),
            (1, 512),
            (1, 5000),
            (2, 3),
            (2, 507),
            (2, 510),
            (2, 513),
            (2, 4998),
            (3, 4),
            (3, 336),
            (3, 340),
            (3, 344),
            (3, 5000),
            (4, 1),
            (4, 254),
            (4, 255),
            (4, 256),
            (4, 5000),
            (5, 509),
            (6, 512),
        ] {
            let t = built(kind, n as usize);
            assert_eq!(t.len(), n as usize);
            let want = thrown(&t);
            let bytes: usize = want.chars().map(mutf8_len).sum();
            assert!(bytes <= 511, "{kind} {n}: {bytes} bytes");
            if want != t {
                cut += 1;
                assert!(want.ends_with('…') && t.starts_with(want.trim_end_matches('…')));
            }
            let (r, calls) = ecall(vm, "msg", kind, n);
            assert_eq!(r.unwrap(), JVal::I(0), "{kind} {n}");
            assert_eq!(
                vm.host.jvm.pending(),
                Some((IAE.to_string(), want)),
                "{kind} {n}"
            );
            assert!(calls.contains(&"ThrowNew"), "{kind} {n}: {calls:?}");
            vm.host.jvm.clear_pending();
            assert_eq!(vm.host.jvm.local_count(), 0);
        }
        assert_eq!(cut, 12);
        // The edges, spelled out: 511 bytes fit; 512 do not; a pair is never split.
        assert_eq!(thrown(&built(0, 511)), "a".repeat(511));
        assert_eq!(thrown(&built(0, 512)), "a".repeat(508) + "…");
        assert_eq!(thrown(&built(5, 509)), "a".repeat(505) + "😀");
        assert_eq!(thrown(&built(6, 512)), "a".repeat(508) + "…");
        assert_eq!(thrown(&built(3, 344)), "😀".repeat(84) + "…");
        assert_eq!(thrown(&built(4, 256)), "\0".repeat(254) + "…");
        // The class name is the program's own choice and is still checked: `a.a` traps
        // before any JNI call.
        let (r, calls) = ecall(vm, "msg", 9, 3);
        std_trap(r, "jni_bad_name");
        assert!(!calls.contains(&"FindClass"), "{calls:?}");
        assert_eq!(vm.host.jvm.pending(), None);
    });
    // Text that Java supplied, as the message: the caller of a library cannot stop it.
    with_errs(vec![], |vm| {
        for (units, want) in [
            (utf16("plain"), "plain".to_string()),
            (utf16("한글😀"), "한글😀".to_string()),
            (vec![0x41, 0, 0x42], "A\0B".to_string()),
            (
                vec![0xD83D, 0xDE00, 0, 0xD83D, 0xDE00],
                "😀\0😀".to_string(),
            ),
            (vec![0], "\0".to_string()),
            (vec![], String::new()),
        ] {
            let r = vm.call_native(
                ERRS_CLASS,
                "rethrow",
                "(Ljava/lang/String;)I",
                None,
                &[JVal::L(Some(Obj::Str(units)))],
            );
            assert_eq!(r.unwrap(), JVal::I(0));
            assert_eq!(
                vm.host.jvm.pending(),
                Some(("java/lang/IllegalStateException".to_string(), want))
            );
            vm.host.jvm.clear_pending();
        }
    });
}

#[test]
fn a_str_that_is_not_utf8_is_still_a_well_formed_message() {
    // A `&str` holds valid UTF-8: safe code makes one from a literal, from `text::from_utf8`
    // (which checks) or as a part of one at scalar boundaries. Only
    // `unsafe { text::from_utf8_unchecked }` can break that. `throw_new` does not rely on
    // it: each byte that is not part of a valid sequence becomes U+FFFD, no index leaves the
    // text, and the JVM still gets strict Modified UTF-8 (the host refuses anything else).
    let src = r#"
#[export(jni = "dev.x.Bad.f")]
pub fn f(env: &Env, cls: &JClass, k: i32) -> Result<i32, JniError> {
    var b = [0x61u8; 8];
    if k == 0 { b[1] = 0x80u8; }
    if k == 1 { b[7] = 0xE0u8; }
    if k == 2 { b[6] = 0xF0u8; b[7] = 0x9Fu8; }
    if k == 3 { b[1] = 0xEDu8; b[2] = 0xA0u8; b[3] = 0x80u8; }
    if k == 4 { b[1] = 0xC0u8; b[2] = 0x80u8; }
    if k == 5 { b[1] = 0xF4u8; b[2] = 0x90u8; b[3] = 0x80u8; b[4] = 0x80u8; }
    if k == 6 { b[1] = 0xE0u8; b[2] = 0x80u8; b[3] = 0x80u8; }
    if k == 7 { b[1] = 0xFFu8; }
    let t = unsafe { text::from_utf8_unchecked(&b) };
    return Err(jni::throw_new(env, "java/lang/IllegalStateException", t));
}
"#;
    with_loaded(src, Model::for_source(src).unwrap(), |vm| {
        for (k, want) in [
            (0, "a\u{FFFD}aaaaaa"),
            (1, "aaaaaaa\u{FFFD}"),
            (2, "aaaaaa\u{FFFD}\u{FFFD}"),
            (3, "a\u{FFFD}\u{FFFD}\u{FFFD}aaaa"),
            (4, "a\u{FFFD}\u{FFFD}aaaaa"),
            (5, "a\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}aaa"),
            (6, "a\u{FFFD}\u{FFFD}\u{FFFD}aaaa"),
            (7, "a\u{FFFD}aaaaaa"),
        ] {
            let r = vm.call_native("dev/x/Bad", "f", "(I)I", None, &[JVal::I(k)]);
            assert_eq!(r.unwrap(), JVal::I(0), "{k}");
            assert_eq!(
                vm.host.jvm.pending(),
                Some(("java/lang/IllegalStateException".into(), want.to_string())),
                "{k}"
            );
            vm.host.jvm.clear_pending();
        }
    });
}

#[test]
fn std_error_paths_need_no_room_in_the_callers_frame() {
    let pending = |vm: &mut Machine<JniHost>| pending_class(vm);
    with_errs(vec![], |vm| {
        // `throw_new` in a frame of capacity 0 and 1: the exception, not an overflow. Its
        // two class references are asked for, made and deleted inside the call.
        for cap in [0, 1] {
            let (r, calls) = ecall(vm, "frames", 1, cap);
            assert_eq!(r.unwrap(), JVal::I(0), "{cap}");
            let throw: Vec<&str> = calls
                .iter()
                .copied()
                .skip_while(|c| *c != "PushLocalFrame")
                .collect();
            assert_eq!(
                throw,
                [
                    "PushLocalFrame",
                    "ExceptionCheck",
                    "EnsureLocalCapacity",
                    "FindClass",
                    "FindClass",
                    "IsAssignableFrom",
                    "ThrowNew",
                    "DeleteLocalRef",
                    "DeleteLocalRef",
                    "PopLocalFrame",
                    "ExceptionCheck"
                ],
                "{cap}"
            );
            assert_eq!(pending(vm), IAE);
            assert_eq!(vm.host.jvm.local_count(), 0);
        }
        // The other error paths of `std` that throw: a negative length, a range outside the
        // array (get and set), a class that is not there, a frame inside a frame.
        for (k, cap, want) in [
            (2, 0, "java/lang/NegativeArraySizeException"),
            (3, 0, "java/lang/ArrayIndexOutOfBoundsException"),
            (4, 0, "java/lang/ArrayIndexOutOfBoundsException"),
            (5, 0, "java/lang/NoClassDefFoundError"),
            (6, 1, "java/lang/IllegalStateException"),
            (7, 0, IAE),
            (7, 1, IAE),
        ] {
            let (r, _) = ecall(vm, "frames", k, cap);
            assert_eq!(r.unwrap(), JVal::I(0), "{k} {cap}");
            assert_eq!(pending(vm), want, "{k} {cap}");
            assert_eq!(vm.host.jvm.local_count(), 0);
        }
        // What makes no reference needs no capacity either.
        assert_eq!(ecall(vm, "frames", 8, 0).0.unwrap(), JVal::I(13));
        // A local the callee itself asks for in a frame of 0 is still the program's defect,
        // which the JVM reports (RFC-0011 4.10): `std` hides its own need, not the caller's.
        let d = ecall(vm, "frames", 9, 0).0.unwrap_err();
        assert!(
            d.msg
                .contains("NewIntArray: local reference table overflow"),
            "{}",
            d.msg
        );
        // The glue's `IllegalStateException` for an `Err` with nothing pending, from a
        // native that filled all 16 entries of its own frame (its class and 15 arrays).
        for made in [14, 15] {
            let (r, calls) = full(vm, made);
            assert_eq!(r.unwrap(), JVal::I(0), "{made}");
            assert!(calls.contains(&"EnsureLocalCapacity"), "{calls:?}");
            assert_eq!(
                vm.host.jvm.pending(),
                Some((
                    "java/lang/IllegalStateException".into(),
                    "onuri: JniError::Version".into()
                ))
            );
            vm.host.jvm.clear_pending();
        }
    });
    // `EnsureLocalCapacity` fails: its `OutOfMemoryError` is what Java sees, and no class is
    // looked up.
    with_errs(
        vec![Fault::Throws {
            name: "EnsureLocalCapacity",
            nth: 0,
            class: "java/lang/OutOfMemoryError",
        }],
        |vm| {
            let (r, calls) = ecall(vm, "frames", 1, 0);
            assert_eq!(r.unwrap(), JVal::I(0));
            assert!(!calls.contains(&"FindClass"), "{calls:?}");
            assert!(calls.contains(&"PopLocalFrame"), "{calls:?}");
            assert_eq!(pending(vm), "java/lang/OutOfMemoryError");
        },
    );
    with_errs(
        vec![Fault::Throws {
            name: "EnsureLocalCapacity",
            nth: 0,
            class: "java/lang/OutOfMemoryError",
        }],
        |vm| {
            let (r, calls) = full(vm, 15);
            assert_eq!(r.unwrap(), JVal::I(0));
            assert!(!calls.contains(&"FindClass"), "{calls:?}");
            assert_eq!(pending(vm), "java/lang/OutOfMemoryError");
        },
    );
    // A table without the entry: `std` stops (`jni_no_function`), and so does the glue
    // (ADR-0043 decision 1).
    with_errs(vec![Fault::NullEntry("EnsureLocalCapacity")], |vm| {
        std_trap(ecall(vm, "frames", 1, 0).0, "jni_no_function");
    });
    with_errs(vec![Fault::NullEntry("EnsureLocalCapacity")], |vm| {
        let (r, calls) = full(vm, 14);
        std_trap(r, "jni_no_function");
        assert!(!calls.contains(&"FindClass"), "{calls:?}");
    });
}

#[test]
fn the_glue_never_gives_java_a_silent_result_for_an_err() {
    // A native returned `Err` with nothing pending (`full` returns `Err(JniError::Version)`).
    // The glue needs four table entries to tell Java: `ExceptionCheck`,
    // `EnsureLocalCapacity`, `FindClass`, `ThrowNew`. A table without one of them (a mock; no
    // JVM) used to give Java 0 with no exception, or a 17th local in a full frame; each is
    // now the trap `jni_no_function`, and no call follows the missing one (issue #185,
    // ADR-0043 decision 1).
    for (slot, after) in [
        ("ExceptionCheck", "EnsureLocalCapacity"),
        ("EnsureLocalCapacity", "FindClass"),
        ("FindClass", "ThrowNew"),
        ("ThrowNew", "DeleteLocalRef"),
    ] {
        for made in [0, 15] {
            with_errs(vec![Fault::NullEntry(slot)], |vm| {
                let (r, calls) = full(vm, made);
                std_trap(r, "jni_no_function");
                assert!(!calls.contains(&after), "{slot} {made}: {calls:?}");
                assert_eq!(vm.host.jvm.pending(), None, "{slot} {made}");
            });
        }
    }
    // With every entry there: the exception that names the variant.
    with_errs(vec![], |vm| {
        let (r, _) = full(vm, 0);
        assert_eq!(r.unwrap(), JVal::I(0));
        assert_eq!(
            vm.host.jvm.pending(),
            Some((
                "java/lang/IllegalStateException".into(),
                "onuri: JniError::Version".into()
            ))
        );
    });
}

#[test]
fn every_array_family_throws_its_errors_in_a_frame_of_no_capacity() {
    // The three error paths of each primitive array family that throw (a negative length, a
    // read and a write outside the array), each inside `jni::with_local_frame(env, 0, …)`.
    for (p, big, t, zero) in [
        ("byte", "Byte", "i8", "0i8"),
        ("char", "Char", "u16", "0u16"),
        ("short", "Short", "i16", "0i16"),
        ("int", "Int", "i32", "0"),
        ("long", "Long", "i64", "0i64"),
        ("float", "Float", "f32", "0.0f32"),
        ("double", "Double", "f64", "0.0"),
    ] {
        let src = format!(
            r#"
struct Cx {{ k: i32 }}
fn fails(env: &Env, obj: &J{big}Array, cx: &mut Cx) -> Result<(), JniError> {{
    if cx.k == 1 {{
        let a = jni::new_{p}_array(env, -1)?;
        return Ok(());
    }}
    var b = [{zero}; 4];
    if cx.k == 2 {{
        jni::get_{p}_array_region(env, obj, 1, &mut b)?;
        return Ok(());
    }}
    let c: [{t}; 4] = [{zero}; 4];
    jni::set_{p}_array_region(env, obj, -1, &c)?;
    return Ok(());
}}
#[export(jni = "dev.x.Fam.f")]
pub fn f(env: &Env, cls: &JClass, k: i32) -> Result<i32, JniError> {{
    let a = jni::new_{p}_array(env, 4)?;
    var cx = Cx {{ k: k }};
    jni::with_local_frame(env, 0, a, &mut cx, fails)?;
    return Ok(1);
}}
"#
        );
        with_loaded(&src, Model::for_source(&src).unwrap(), |vm| {
            for (k, want) in [
                (1, "java/lang/NegativeArraySizeException"),
                (2, "java/lang/ArrayIndexOutOfBoundsException"),
                (3, "java/lang/ArrayIndexOutOfBoundsException"),
            ] {
                vm.host.jvm.calls.clear();
                let r = vm.call_native("dev/x/Fam", "f", "(I)I", None, &[JVal::I(k)]);
                assert_eq!(r.unwrap(), JVal::I(0), "{p} {k}");
                assert_eq!(pending_class(vm), want, "{p} {k}");
                let calls = &vm.host.jvm.calls;
                for never in [
                    format!("Get{big}ArrayRegion"),
                    format!("Set{big}ArrayRegion"),
                ] {
                    assert!(!calls.contains(&never.as_str()), "{p} {k}: {calls:?}");
                }
                assert_eq!(
                    calls
                        .iter()
                        .filter(|c| **c == format!("New{big}Array"))
                        .count(),
                    1,
                    "{p} {k}: a negative length never reaches the JVM"
                );
                assert_eq!(vm.host.jvm.local_count(), 0);
            }
        });
    }
}

// ---------------------------------------------------------------------------------------
// ADR-0041 decision 3: a `Global<T>` is not kept in a `global var`.
// ---------------------------------------------------------------------------------------

const KEEP: &str = include_str!("../../tests/adversarial/jni_host/global_in_global.onu");

#[test]
fn a_global_reference_in_a_global_is_refused_and_would_be_deleted_once() {
    // The program is refused when it is compiled, also for the interpreter: a native runs on
    // any Java thread, two at once, and `critical` is not a lock between threads.
    let d = compile_library(KEEP, Candidate::A).unwrap_err();
    assert_eq!(rule(&d), "thread_shared_global", "{}", d.to_json());
    assert!(d.msg.contains("`@G`"), "{}", d.msg);
    // What it would do one call at a time (the rule off, `with_one_thread`): every way a
    // `Global<T>` leaves the collection deletes its reference exactly once, on the thread
    // that drops it. The host refuses a second `DeleteGlobalRef` of a reference and any use
    // after it, so a double drop or a stale use would be an error here, not a count.
    let m = onuri_interp::front::jni::with_one_thread(|| lib(KEEP));
    // An assignment over the whole global is refused by a second rule as well (ADR-0040):
    // the destructor calls the JVM through the `JNIEnv` table, and a call through a pointer
    // may reach the native again, which uses the global.
    for (from, to) in [
        ("G.clear(); r = 4;", "G = FixedVec::new(); r = 4;"),
        (
            "let _ = M.remove(&7); r = 11;",
            "M = FixedMap::new(); r = 11;",
        ),
    ] {
        assert!(KEEP.contains(from));
        let d = onuri_interp::front::jni::with_one_thread(|| {
            compile_library(&KEEP.replace(from, to), Candidate::A)
        })
        .unwrap_err();
        assert_eq!(rule(&d), "global_reentrant_drop", "{}", d.to_json());
    }
    with_stack(|| {
        let mut vm = Machine::new(&m, JniHost::new(Model::for_source(KEEP).unwrap())).unwrap();
        assert_eq!(vm.jni_on_load().unwrap(), JNI_VERSION_1_6);
        let vm = &mut vm;
        let mut put = |vm: &mut Machine<JniHost>, k: i32, s: &str| -> i32 {
            vm.host.jvm.calls.clear();
            let r = vm
                .call_native(
                    "dev/x/Keep",
                    "put",
                    "(ILjava/lang/String;)I",
                    None,
                    &[JVal::I(k), jstr(s)],
                )
                .unwrap_or_else(|d| panic!("put {k}: {}", d.to_json()));
            assert_eq!(vm.host.jvm.pending(), None, "put {k}");
            assert_eq!(vm.host.jvm.local_count(), 0, "put {k}");
            match r {
                JVal::I(v) => v,
                o => panic!("{o:?}"),
            }
        };
        let deletes = |vm: &Machine<JniHost>| {
            vm.host
                .jvm
                .calls
                .iter()
                .filter(|c| **c == "DeleteGlobalRef")
                .count()
        };
        // One global at rest: the class the glue cached at load.
        let rest = vm.host.jvm.global_count();
        let fill =
            |vm: &mut Machine<JniHost>,
             put: &mut dyn FnMut(&mut Machine<JniHost>, i32, &str) -> i32| {
                for (i, s) in ["a", "bb", "ccc"].iter().enumerate() {
                    assert_eq!(put(vm, 1, s), i as i32 + 1);
                }
            };
        // (the path, the references it deletes, what `G` holds after)
        for (k, deleted, left) in [(4, 3, 0), (5, 2, 1), (7, 1, 2), (8, 1, 2)] {
            fill(vm, &mut put);
            assert_eq!(vm.host.jvm.global_count(), rest + 3);
            // The path runs on another Java thread than the one that made the references.
            let t = vm.host.jvm.new_thread(true);
            vm.host.jvm.set_thread(t);
            assert_eq!(put(vm, k, "x"), k);
            assert_eq!(deletes(vm), deleted, "path {k}");
            assert_eq!(vm.host.jvm.global_count(), rest + left, "path {k}");
            assert_eq!(put(vm, 2, "x"), left as i32 * 10);
            // Emptied by the same path again and by `clear`: nothing is deleted twice.
            assert_eq!(put(vm, k, "x"), k);
            assert_eq!(put(vm, 4, "x"), 4);
            assert_eq!(put(vm, 4, "x"), 4);
            assert_eq!(deletes(vm), 0, "path {k}: a second clear deletes nothing");
            assert_eq!(vm.host.jvm.global_count(), rest, "path {k}");
            vm.host.jvm.set_thread(0);
        }
        // Moved out and used: the object is still the string that was kept.
        fill(vm, &mut put);
        assert_eq!(put(vm, 3, "x"), 3);
        assert_eq!(deletes(vm), 1);
        assert_eq!(put(vm, 3, "x"), 2);
        assert_eq!(put(vm, 3, "x"), 1);
        assert_eq!(put(vm, 3, "x"), -4);
        assert_eq!(vm.host.jvm.global_count(), rest);
        // `FixedMap`: an insert over a key that is there drops the old value once, and
        // `remove` what is left.
        assert_eq!(put(vm, 10, "first"), 1);
        assert_eq!((deletes(vm), vm.host.jvm.global_count()), (0, rest + 1));
        assert_eq!(put(vm, 10, "second"), 1);
        assert_eq!((deletes(vm), vm.host.jvm.global_count()), (1, rest + 1));
        assert_eq!(put(vm, 11, "x"), 11);
        assert_eq!((deletes(vm), vm.host.jvm.global_count()), (1, rest));
        assert_eq!(put(vm, 11, "x"), 11);
        assert_eq!(deletes(vm), 0);
        // A thread Java did not start, not attached: the drop traps `jni_drop_detached`
        // before any JNI call through an `Env`, and the reference is still live.
        fill(vm, &mut put);
        let t = vm.host.jvm.new_thread(false);
        vm.host.jvm.set_thread(t);
        vm.host.jvm.calls.clear();
        let d = vm.call_c("keep_drain", &[]).unwrap_err();
        assert_eq!(d.kind, "trap", "{}", d.to_json());
        assert!(d.msg.starts_with("jni_drop_detached"), "{}", d.msg);
        assert!(!vm.host.jvm.calls.contains(&"DeleteGlobalRef"));
        assert_eq!(vm.host.jvm.global_count(), rest + 3);
    });
}
