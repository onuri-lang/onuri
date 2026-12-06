//! RFC-0011 core step 3 and Android step 3 in the frontend: `#[export(jni = "pkg.Class.method")]`
//! natives, registered by a generated `JNI_OnLoad` with `RegisterNatives` (RFC-0011 sections
//! 4.5, 4.12; ADR-0031).
//!
//! A JNI native is a plain Onuri function with the signature of section 4.5:
//!
//! ```text
//! #[export(jni = "dev.onuri.jni.Echo.echo")]
//! pub fn echo(env: &Env, cls: &JClass, s: Option<&JString>) -> Result<Option<&JString>, JniError>
//! ```
//!
//! [`expand`] checks every native against the rules of section 4.5 and adds Onuri source,
//! lowered like the program's own:
//!
//! - **Glue per native** (`jnix_glue_k`): the C entry the JVM calls. Its parameters are the
//!   JNI ones (`JNIEnv*`, the receiver, the arguments; objects are `u64` references), so the
//!   boundary checks of every address-taken function apply (`bool` is 0 or 1, narrow integers
//!   are extended, the `JNIEnv*` is not null). It checks every object parameter whose type is
//!   not `JObject` with `IsInstanceOf` against the class cached at load and throws
//!   `IllegalArgumentException` naming the first one that does not match; then it calls the
//!   native and maps its result: `Err(e)` leaves a pending exception for Java, or throws
//!   `IllegalStateException` naming the variant when none is pending; the C result is then 0
//!   or null (section 4.7).
//! - **`JNI_OnLoad`**: `GetEnv` for JNI 1.6, then every check before any registration (each
//!   target class found, its class loader neither the boot nor the platform loader, one loader
//!   for all targets, each method's static-ness, and that the target class itself declares the
//!   method), then the classes the glue checks against cached as global references, then
//!   `RegisterNatives` for each method. Any failure takes the fixed path of section 4.5:
//!   `ExceptionOccurred`, `ExceptionClear`, `UnregisterNatives` for every class registered so
//!   far, the global references this load made and has not published deleted, then the kept
//!   exception thrown again or an `IllegalStateException` naming the failure, and `JNI_ERR`.
//!   A JVM may call `JNI_OnLoad` again on the same image (a second file name or class loader):
//!   a cached class, once published, is never deleted or replaced, and a later load uses it
//!   again and registers again (ADR-0031 section 6).
//!
//! No `Java_…` symbol is exported, so nothing binds a native before `RegisterNatives` does, and
//! a hand-written `Java_…` or `JNI_OnLoad` export is `jni_export_form` ([`form_error`]).
//!
//! **Interim handles (ADR-0031).** `extern type` and `std::jni` are core step 5. Until
//! then a JNI handle type (`JString`, …) is a small struct holding the JNI reference, written
//! `&JString` in a package that has a JNI native (the parser reads `&JString` as that struct;
//! a bare `JString` type and `&mut JString` are errors). Its field `raw` is read and a handle is
//! made only inside `unsafe`, so safe code can neither forge one nor read its bits. `Env` is the
//! `#[layout(c)]` `JNIEnv` (`functions: *…`), so raw JNI stays `unsafe` field reads, as in
//! ADR-0024. It is written `&Env` and nothing else, and never read out of its reference
//! (`*env`): a `JNIEnv` is valid only at the address the JVM gave (ADR-0034, issue #177).
//!
//! The interpreter runs such a library on `host.jni` (`crate::jni_host`, RFC-0011 core step 4).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::lex::{self, Tok};
use super::parse::{self, ExprKind, FnDecl, Item, TyExpr};
use crate::Diag;

type R<T> = Result<T, Diag>;

/// The JNI handle types of section 4.12 and the class each stands for: a binary class name or
/// a primitive-array descriptor (section 4.3).
pub const HANDLES: [(&str, &str); 11] = [
    ("JObject", "java/lang/Object"),
    ("JClass", "java/lang/Class"),
    ("JString", "java/lang/String"),
    ("JThrowable", "java/lang/Throwable"),
    ("JByteArray", "[B"),
    ("JCharArray", "[C"),
    ("JShortArray", "[S"),
    ("JIntArray", "[I"),
    ("JLongArray", "[J"),
    ("JFloatArray", "[F"),
    ("JDoubleArray", "[D"),
];

/// The name each handle type has in a `std::jni` function that exists once per class
/// (`jni::new_global_ref_string`): v0 has neither generic functions nor methods (ADR-0037).
pub const KINDS: [(&str, &str); 11] = [
    ("JObject", "object"),
    ("JClass", "class"),
    ("JString", "string"),
    ("JThrowable", "throwable"),
    ("JByteArray", "byte_array"),
    ("JCharArray", "char_array"),
    ("JShortArray", "short_array"),
    ("JIntArray", "int_array"),
    ("JLongArray", "long_array"),
    ("JFloatArray", "float_array"),
    ("JDoubleArray", "double_array"),
];

/// The primitive array families of section 4.12: the JNI name part, the `std::jni` name
/// part, the element type and its zero.
const FAMILIES: [(&str, &str, &str, &str); 7] = [
    ("Byte", "byte", "i8", "0i8"),
    ("Char", "char", "u16", "0u16"),
    ("Short", "short", "i16", "0i16"),
    ("Int", "int", "i32", "0"),
    ("Long", "long", "i64", "0i64"),
    ("Float", "float", "f32", "0.0f32"),
    ("Double", "double", "f64", "0.0"),
];

/// The trap codes of `std::jni` (IR `trap N`; RFC-0011 section 4.10), by their rule names.
pub const TRAPS: [(u32, &str); 6] = [
    (11, "jni_exception_pending"),
    (12, "jni_bad_name"),
    (13, "jni_not_throwable"),
    (14, "jni_no_vm"),
    (15, "jni_drop_detached"),
    (16, "jni_no_function"),
];

/// The rule name of a `std::jni` trap code.
pub fn trap_name(code: u32) -> Option<&'static str> {
    TRAPS.iter().find(|(c, _)| *c == code).map(|(_, n)| *n)
}

/// The generated resource behind `Global<h>` (RFC-0011 4.4).
pub fn global_ty(h: &str) -> String {
    format!("JniXGlobal_{h}")
}

/// Whether `n` is a type only `std::jni` reads and makes: a handle, a `Global<T>` or `Vm`.
/// Safe code neither builds one nor reads its `raw` field.
pub fn is_opaque(n: &str) -> bool {
    is_handle(n) || n.starts_with("JniXGlobal_") || n == "Vm"
}

/// Names a package with a JNI native may not define: the handles, `Env`, `JniError`, the
/// types of `std::jni`, and the prefixes of the generated items.
const RESERVED: [&str; 5] = ["Env", "JniError", "StrError", "Vm", "Global"];
const RESERVED_PREFIXES: [&str; 3] = ["JniX", "jnix_", "JNIX_"];

/// Class prefixes a native may not bind to (section 4.5, `jni_export_platform`).
pub const PLATFORM: [&str; 15] = [
    "java.",
    "javax.",
    "jdk.",
    "sun.",
    "com.sun.",
    "android.",
    "dalvik.",
    "libcore.",
    "com.android.",
    "org.w3c.",
    "org.xml.",
    "org.ietf.",
    "org.json.",
    "org.apache.http.",
    "org.apache.harmony.",
];

/// JNI version the generated `JNI_OnLoad` asks `GetEnv` for and returns.
pub const JNI_VERSION_1_6: i32 = 0x0001_0006;

/// Size of the buffers that hold one NUL-terminated Modified UTF-8 name, descriptor or
/// message: a longer one is a compile error.
const NAME_CAP: usize = 512;

/// `struct JNINativeInterface_` of jni.h (JDK 17), in order: the index of each name is its
/// slot in the table a `JNIEnv` points at.
pub const ENV_FNS: [&str; 234] = [
    "reserved0",
    "reserved1",
    "reserved2",
    "reserved3",
    "GetVersion",
    "DefineClass",
    "FindClass",
    "FromReflectedMethod",
    "FromReflectedField",
    "ToReflectedMethod",
    "GetSuperclass",
    "IsAssignableFrom",
    "ToReflectedField",
    "Throw",
    "ThrowNew",
    "ExceptionOccurred",
    "ExceptionDescribe",
    "ExceptionClear",
    "FatalError",
    "PushLocalFrame",
    "PopLocalFrame",
    "NewGlobalRef",
    "DeleteGlobalRef",
    "DeleteLocalRef",
    "IsSameObject",
    "NewLocalRef",
    "EnsureLocalCapacity",
    "AllocObject",
    "NewObject",
    "NewObjectV",
    "NewObjectA",
    "GetObjectClass",
    "IsInstanceOf",
    "GetMethodID",
    "CallObjectMethod",
    "CallObjectMethodV",
    "CallObjectMethodA",
    "CallBooleanMethod",
    "CallBooleanMethodV",
    "CallBooleanMethodA",
    "CallByteMethod",
    "CallByteMethodV",
    "CallByteMethodA",
    "CallCharMethod",
    "CallCharMethodV",
    "CallCharMethodA",
    "CallShortMethod",
    "CallShortMethodV",
    "CallShortMethodA",
    "CallIntMethod",
    "CallIntMethodV",
    "CallIntMethodA",
    "CallLongMethod",
    "CallLongMethodV",
    "CallLongMethodA",
    "CallFloatMethod",
    "CallFloatMethodV",
    "CallFloatMethodA",
    "CallDoubleMethod",
    "CallDoubleMethodV",
    "CallDoubleMethodA",
    "CallVoidMethod",
    "CallVoidMethodV",
    "CallVoidMethodA",
    "CallNonvirtualObjectMethod",
    "CallNonvirtualObjectMethodV",
    "CallNonvirtualObjectMethodA",
    "CallNonvirtualBooleanMethod",
    "CallNonvirtualBooleanMethodV",
    "CallNonvirtualBooleanMethodA",
    "CallNonvirtualByteMethod",
    "CallNonvirtualByteMethodV",
    "CallNonvirtualByteMethodA",
    "CallNonvirtualCharMethod",
    "CallNonvirtualCharMethodV",
    "CallNonvirtualCharMethodA",
    "CallNonvirtualShortMethod",
    "CallNonvirtualShortMethodV",
    "CallNonvirtualShortMethodA",
    "CallNonvirtualIntMethod",
    "CallNonvirtualIntMethodV",
    "CallNonvirtualIntMethodA",
    "CallNonvirtualLongMethod",
    "CallNonvirtualLongMethodV",
    "CallNonvirtualLongMethodA",
    "CallNonvirtualFloatMethod",
    "CallNonvirtualFloatMethodV",
    "CallNonvirtualFloatMethodA",
    "CallNonvirtualDoubleMethod",
    "CallNonvirtualDoubleMethodV",
    "CallNonvirtualDoubleMethodA",
    "CallNonvirtualVoidMethod",
    "CallNonvirtualVoidMethodV",
    "CallNonvirtualVoidMethodA",
    "GetFieldID",
    "GetObjectField",
    "GetBooleanField",
    "GetByteField",
    "GetCharField",
    "GetShortField",
    "GetIntField",
    "GetLongField",
    "GetFloatField",
    "GetDoubleField",
    "SetObjectField",
    "SetBooleanField",
    "SetByteField",
    "SetCharField",
    "SetShortField",
    "SetIntField",
    "SetLongField",
    "SetFloatField",
    "SetDoubleField",
    "GetStaticMethodID",
    "CallStaticObjectMethod",
    "CallStaticObjectMethodV",
    "CallStaticObjectMethodA",
    "CallStaticBooleanMethod",
    "CallStaticBooleanMethodV",
    "CallStaticBooleanMethodA",
    "CallStaticByteMethod",
    "CallStaticByteMethodV",
    "CallStaticByteMethodA",
    "CallStaticCharMethod",
    "CallStaticCharMethodV",
    "CallStaticCharMethodA",
    "CallStaticShortMethod",
    "CallStaticShortMethodV",
    "CallStaticShortMethodA",
    "CallStaticIntMethod",
    "CallStaticIntMethodV",
    "CallStaticIntMethodA",
    "CallStaticLongMethod",
    "CallStaticLongMethodV",
    "CallStaticLongMethodA",
    "CallStaticFloatMethod",
    "CallStaticFloatMethodV",
    "CallStaticFloatMethodA",
    "CallStaticDoubleMethod",
    "CallStaticDoubleMethodV",
    "CallStaticDoubleMethodA",
    "CallStaticVoidMethod",
    "CallStaticVoidMethodV",
    "CallStaticVoidMethodA",
    "GetStaticFieldID",
    "GetStaticObjectField",
    "GetStaticBooleanField",
    "GetStaticByteField",
    "GetStaticCharField",
    "GetStaticShortField",
    "GetStaticIntField",
    "GetStaticLongField",
    "GetStaticFloatField",
    "GetStaticDoubleField",
    "SetStaticObjectField",
    "SetStaticBooleanField",
    "SetStaticByteField",
    "SetStaticCharField",
    "SetStaticShortField",
    "SetStaticIntField",
    "SetStaticLongField",
    "SetStaticFloatField",
    "SetStaticDoubleField",
    "NewString",
    "GetStringLength",
    "GetStringChars",
    "ReleaseStringChars",
    "NewStringUTF",
    "GetStringUTFLength",
    "GetStringUTFChars",
    "ReleaseStringUTFChars",
    "GetArrayLength",
    "NewObjectArray",
    "GetObjectArrayElement",
    "SetObjectArrayElement",
    "NewBooleanArray",
    "NewByteArray",
    "NewCharArray",
    "NewShortArray",
    "NewIntArray",
    "NewLongArray",
    "NewFloatArray",
    "NewDoubleArray",
    "GetBooleanArrayElements",
    "GetByteArrayElements",
    "GetCharArrayElements",
    "GetShortArrayElements",
    "GetIntArrayElements",
    "GetLongArrayElements",
    "GetFloatArrayElements",
    "GetDoubleArrayElements",
    "ReleaseBooleanArrayElements",
    "ReleaseByteArrayElements",
    "ReleaseCharArrayElements",
    "ReleaseShortArrayElements",
    "ReleaseIntArrayElements",
    "ReleaseLongArrayElements",
    "ReleaseFloatArrayElements",
    "ReleaseDoubleArrayElements",
    "GetBooleanArrayRegion",
    "GetByteArrayRegion",
    "GetCharArrayRegion",
    "GetShortArrayRegion",
    "GetIntArrayRegion",
    "GetLongArrayRegion",
    "GetFloatArrayRegion",
    "GetDoubleArrayRegion",
    "SetBooleanArrayRegion",
    "SetByteArrayRegion",
    "SetCharArrayRegion",
    "SetShortArrayRegion",
    "SetIntArrayRegion",
    "SetLongArrayRegion",
    "SetFloatArrayRegion",
    "SetDoubleArrayRegion",
    "RegisterNatives",
    "UnregisterNatives",
    "MonitorEnter",
    "MonitorExit",
    "GetJavaVM",
    "GetStringRegion",
    "GetStringUTFRegion",
    "GetPrimitiveArrayCritical",
    "ReleasePrimitiveArrayCritical",
    "GetStringCritical",
    "ReleaseStringCritical",
    "NewWeakGlobalRef",
    "DeleteWeakGlobalRef",
    "ExceptionCheck",
    "NewDirectByteBuffer",
    "GetDirectBufferAddress",
    "GetDirectBufferCapacity",
    "GetObjectRefType",
    "GetModule",
];

/// `struct JNIInvokeInterface_` of jni.h, in order.
pub const VM_FNS: [&str; 8] = [
    "reserved0",
    "reserved1",
    "reserved2",
    "DestroyJavaVM",
    "AttachCurrentThread",
    "DetachCurrentThread",
    "GetEnv",
    "AttachCurrentThreadAsDaemon",
];

/// The slot of the `JNIEnv` table entry `name`.
pub fn env_index(name: &str) -> usize {
    ENV_FNS
        .iter()
        .position(|n| *n == name)
        .unwrap_or_else(|| panic!("no JNI function {name}"))
}

/// Whether `n` is a JNI handle type (ADR-0031).
pub fn is_handle(n: &str) -> bool {
    HANDLES.iter().any(|(h, _)| *h == n)
}

fn class_of(h: &str) -> &'static str {
    HANDLES
        .iter()
        .find(|(n, _)| *n == h)
        .map(|(_, c)| *c)
        .expect("a JNI handle type")
}

/// The JNI descriptor of a handle's class: `L…;` or a primitive-array descriptor.
fn descriptor_of(h: &str) -> String {
    let c = class_of(h);
    if c.starts_with('[') {
        c.to_string()
    } else {
        format!("L{c};")
    }
}

/// Whether the tokens of a file have a JNI native: `export ( jni =`.
pub fn uses_jni(toks: &[lex::Token]) -> bool {
    toks.windows(4).any(|w| {
        matches!(
            (&w[0].tok, &w[1].tok, &w[2].tok, &w[3].tok),
            (Tok::Ident(e), Tok::Punct("("), Tok::Ident(j), Tok::Punct("="))
                if e == "export" && j == "jni"
        )
    })
}

thread_local! {
    /// Set by [`with_one_thread`].
    static ONE_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` with [`thread_rule`] off: the program is compiled as for a JVM with one thread.
/// Only for tests of `host.jni` that show what a program the rule rejects would do (the drop
/// paths of a `Global<T>` kept in a `global`, ADR-0041 decision 3). No JVM has one thread, and
/// `cg-a64` runs the rule again on what it lowers, so nothing compiled this way becomes a
/// library.
#[doc(hidden)]
pub fn with_one_thread<T>(f: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            ONE_THREAD.with(|c| c.set(self.0));
        }
    }
    let _restore = Restore(ONE_THREAD.with(|c| c.replace(true)));
    f()
}

/// RFC-0011 4.8, "Concurrent entries" (S1), for a library with a JNI native (ADR-0041
/// decision 3). Java may call a native on any thread, and two threads may call the same
/// native at once, so a JNI library is a program for a target with threads on every backend,
/// the interpreter included (`host.jni` has Java threads): a `global var` a native reaches,
/// directly or through a function, must be an `Atomic`, and `critical` is not a lock between
/// threads (`thread_shared_global`). This is the rule the native backends already apply to
/// every library ([`crate::check::threads`]); here it is applied when the program is
/// compiled, so that what the interpreter accepts and runs is what can be built. In
/// particular a `global var` cannot keep a `Global<T>` across native calls: two Java threads
/// pushing or popping at once would delete one reference twice.
pub(super) fn thread_rule(m: &crate::ir::Module) -> R<()> {
    if ONE_THREAD.with(|c| c.get()) || !m.fns.iter().any(|f| f.name.starts_with("@jnix_glue_")) {
        return Ok(());
    }
    crate::check::threads(m, false).map_err(|mut e| {
        let d = e.remove(0);
        if d.msg.contains("without an atomic") {
            d.with(
                "fix",
                "a JNI native runs on any Java thread, also twice at once: keep the state in an `Atomic<T>`; a `Global<T>` lives inside one native call and the frames it opens until UI slots arrive (RFC-0011 4.4)",
            )
        } else if d.msg.contains("may allocate or free on the heap") {
            // The checker's own advice is `#[cap(ui_thread)]`, which a native cannot have yet
            // (`not_in_v0`, ADR-0031 X7).
            d.with(
                "fix",
                "a JNI native runs on any Java thread, also twice at once, and the heap has no lock: use a fixed collection (`FixedVec<T, N>`, `FixedMap<K, V, N>`) or an array there; a `#[cap(ui_thread)]` native is not in v0 (RFC-0011 4.8)",
            )
        } else {
            d
        }
    })
}

/// ADR-0034 (issue #177 items 2 and 6): a file of a package with a JNI native names nothing
/// generated, anywhere: not as a type, a struct literal, a call, a path or a definition. The
/// tokens are checked, so no position is missed, and the line is the user's. A definition is
/// `jni_reserved`; any other use is `private_item`.
pub fn check_user_tokens(toks: &[lex::Token]) -> R<()> {
    const DEFS: [&str; 12] = [
        "fn", "struct", "enum", "global", "const", "mod", "resource", "class", "type", "var",
        "let", "extern",
    ];
    for (i, t) in toks.iter().enumerate() {
        let Tok::Ident(n) = &t.tok else { continue };
        if !generated(n) && n != "JNI_OnLoad" {
            continue;
        }
        let defines =
            i > 0 && matches!(&toks[i - 1].tok, Tok::Ident(k) if DEFS.contains(&k.as_str()));
        return Err(if defines {
            rule(
                "jni_reserved",
                t.line,
                format!(
                    "`{n}` is reserved in a program with a JNI native: `JNI_OnLoad` and the `JniX…`, `jnix_…` and `JNIX_…` items are generated (ADR-0031)"
                ),
            )
        } else {
            rule(
                "private_item",
                t.line,
                format!("`{n}` is generated JNI glue (ADR-0031): user code does not name it"),
            )
        });
    }
    Ok(())
}

fn rule(rule: &'static str, line: usize, msg: impl Into<String>) -> Diag {
    Diag::new("type", line, msg).with("rule", rule)
}

/// `jni_export_form` for a hand-written JNI symbol (section 4.5): a `Java_…` name, or
/// `JNI_OnLoad`/`JNI_OnUnload` (and their static-library forms `JNI_OnLoad_L`). The compiler
/// generates `JNI_OnLoad` and registers every native with `RegisterNatives`.
pub fn form_error(sym: &str, line: usize) -> Option<Diag> {
    if sym.starts_with("Java_") {
        let fix = match demangle(sym) {
            Some(t) => format!(
                "write `#[export(jni = \"{t}\")]` on `pub fn f(env: &Env, cls: &JClass, …)`; the compiler registers it with `RegisterNatives`"
            ),
            None => "write `#[export(jni = \"pkg.Class.method\")]`; the compiler registers it with `RegisterNatives`".into(),
        };
        return Some(
            rule(
                "jni_export_form",
                line,
                format!(
                    "`{sym}` is a hand-mangled JNI name: a `Java_…` symbol cannot be checked against the Java declaration, and the mangling is easy to get wrong (`_1` for `_`, `_00024` for `$`) (RFC-0011 4.5)"
                ),
            )
            .with("fix", fix),
        );
    }
    if sym == "JNI_OnLoad"
        || sym.starts_with("JNI_OnLoad_")
        || sym == "JNI_OnUnload"
        || sym.starts_with("JNI_OnUnload_")
    {
        return Some(
            rule(
                "jni_export_form",
                line,
                format!(
                    "`{sym}` is generated by the compiler for the `#[export(jni = …)]` natives (RFC-0011 4.5)"
                ),
            )
            .with(
                "fix",
                "drop this export and declare each native with `#[export(jni = \"pkg.Class.method\")]`; load-time work comes with `#[jni_on_load]` (RFC-0011 core step 5)",
            ),
        );
    }
    None
}

/// A `jni =` target: `pkg.Class.method`.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    /// The class's binary name in JNI form (`dev/onuri/jni/Echo`).
    pub class: String,
    /// The class as written (`dev.onuri.jni.Echo`).
    pub dotted: String,
    pub method: String,
}

fn java_ident(s: &str) -> bool {
    let mut c = s.chars();
    match c.next() {
        Some(f) if f.is_alphabetic() || f == '_' || f == '$' => {
            c.all(|x| x.is_alphanumeric() || x == '_' || x == '$')
        }
        _ => false,
    }
}

/// Parses and checks a `jni =` target: Java identifiers joined by `.`, the last one the method
/// (a nested class is `Outer$Inner`, its binary name). Errors: (rule, message).
pub fn parse_target(s: &str) -> Result<Target, (&'static str, String)> {
    let segs: Vec<&str> = s.split('.').collect();
    if segs.len() < 2 || segs.iter().any(|x| !java_ident(x)) {
        return Err((
            "jni_export_form",
            format!(
                "`{s}` is not a Java method: write the class's binary name and the method, joined by `.` (`dev.onuri.demo.Echo.echo`; a nested class is `Outer$Inner`)"
            ),
        ));
    }
    let (cls, method) = segs.split_at(segs.len() - 1);
    let dotted = cls.join(".");
    if let Some(p) = PLATFORM.iter().find(|p| dotted.starts_with(*p)) {
        return Err((
            "jni_export_platform",
            format!(
                "`{dotted}` is in `{p}…`, a JDK or platform package: a native may bind only to the app's own classes, never re-register a JDK or platform native (RFC-0011 4.5)"
            ),
        ));
    }
    Ok(Target {
        class: cls.join("/"),
        dotted,
        method: method[0].to_string(),
    })
}

/// Modified UTF-8 (JNI specification, "Modified UTF-8 Strings"): U+0000 as `C0 80`, a
/// supplementary character as its two surrogates, three bytes each (RFC-0011 4.5, m7).
pub fn mutf8(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut put = |u: u32| {
        if u != 0 && u < 0x80 {
            out.push(u as u8);
        } else if u < 0x800 {
            out.push(0xC0 | (u >> 6) as u8);
            out.push(0x80 | (u & 0x3F) as u8);
        } else {
            out.push(0xE0 | (u >> 12) as u8);
            out.push(0x80 | ((u >> 6) & 0x3F) as u8);
            out.push(0x80 | (u & 0x3F) as u8);
        }
    };
    for unit in s.encode_utf16() {
        put(unit as u32);
    }
    out
}

/// The JNI short name of a native (JNI specification, "Resolving Native Method Names"):
/// `Java_`, the mangled class, `_`, the mangled method, and, for an overloaded method, `__` and
/// the mangled argument descriptor. Onuri never exports one; [`form_error`] and the tests use it.
pub fn mangle(class: &str, method: &str, args: Option<&str>) -> String {
    fn esc(s: &str, out: &mut String) {
        for c in s.chars() {
            match c {
                c if c.is_ascii_alphanumeric() => out.push(c),
                '/' => out.push('_'),
                '_' => out.push_str("_1"),
                ';' => out.push_str("_2"),
                '[' => out.push_str("_3"),
                c => {
                    let mut b = [0u16; 2];
                    for u in c.encode_utf16(&mut b) {
                        let _ = write!(out, "_0{u:04x}");
                    }
                }
            }
        }
    }
    let mut out = String::from("Java_");
    esc(class, &mut out);
    out.push('_');
    esc(method, &mut out);
    if let Some(a) = args {
        out.push_str("__");
        esc(a, &mut out);
    }
    out
}

/// The `jni =` target of a JNI short or long name (the inverse of [`mangle`], without the
/// argument descriptor), for the fix of `jni_export_form`. `None` if it is not one.
pub fn demangle(sym: &str) -> Option<String> {
    let s = sym.strip_prefix("Java_")?;
    let b: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut units: Vec<u16> = Vec::new();
    let flush = |units: &mut Vec<u16>, out: &mut String| {
        if !units.is_empty() {
            out.push_str(&String::from_utf16_lossy(units));
            units.clear();
        }
    };
    while i < b.len() {
        let c = b[i];
        if c != '_' {
            if !c.is_ascii_alphanumeric() {
                return None;
            }
            flush(&mut units, &mut out);
            out.push(c);
            i += 1;
            continue;
        }
        match b.get(i + 1) {
            Some('1') => {
                flush(&mut units, &mut out);
                out.push('_');
                i += 2;
            }
            Some('2') | Some('3') => return None,
            Some('0') => {
                let hex: String = b.get(i + 2..i + 6)?.iter().collect();
                units.push(u16::from_str_radix(&hex, 16).ok()?);
                i += 6;
            }
            // `__` starts the argument descriptor of an overloaded name, unless the second
            // `_` begins an escape (a segment that starts with `_` or a non-ASCII character).
            Some('_') if !matches!(b.get(i + 2), Some('0' | '1')) => {
                flush(&mut units, &mut out);
                break;
            }
            Some(_) => {
                flush(&mut units, &mut out);
                out.push('.');
                i += 1;
            }
            None => return None,
        }
    }
    flush(&mut units, &mut out);
    if out.split('.').count() < 2 || out.split('.').any(|x| !java_ident(x)) {
        return None;
    }
    Some(out)
}

/// A Java type in a native's signature.
#[derive(Debug, Clone, PartialEq)]
enum JTy {
    /// A primitive: its descriptor letter and Onuri type.
    Prim(char, &'static str),
    /// An object: the handle type, and whether Java may pass or get null (`Option<&T>`).
    Obj(String, bool),
}

const PRIMS: [(&str, char); 8] = [
    ("i8", 'B'),
    ("i16", 'S'),
    ("u16", 'C'),
    ("i32", 'I'),
    ("i64", 'J'),
    ("f32", 'F'),
    ("f64", 'D'),
    ("bool", 'Z'),
];

fn java_ty(t: &TyExpr) -> Option<JTy> {
    match t {
        TyExpr::Named(n) => {
            if let Some((o, c)) = PRIMS.iter().find(|(o, _)| o == n) {
                return Some(JTy::Prim(*c, o));
            }
            is_handle(n).then(|| JTy::Obj(n.clone(), false))
        }
        TyExpr::Generic(g, inner) if g == "Option" => match &**inner {
            TyExpr::Named(n) if is_handle(n) => Some(JTy::Obj(n.clone(), true)),
            _ => None,
        },
        _ => None,
    }
}

impl JTy {
    fn desc(&self) -> String {
        match self {
            JTy::Prim(c, _) => c.to_string(),
            JTy::Obj(h, _) => descriptor_of(h),
        }
    }
    /// The type of the C parameter or result in the glue.
    fn c_ty(&self) -> &'static str {
        match self {
            JTy::Prim(_, o) => o,
            JTy::Obj(..) => "u64",
        }
    }
    fn zero(&self) -> &'static str {
        match self {
            JTy::Prim(_, o) => match *o {
                "i8" => "0i8",
                "i16" => "0i16",
                "u16" => "0u16",
                "i32" => "0i32",
                "i64" => "0i64",
                "f32" => "0.0f32",
                "f64" => "0.0f64",
                _ => "false",
            },
            JTy::Obj(..) => "0u64",
        }
    }
}

/// A native's result.
#[derive(Debug, Clone, PartialEq)]
struct Ret {
    /// `None`: `()`, descriptor `V`.
    ty: Option<JTy>,
    /// `Result<B, JniError>`.
    result: bool,
}

/// One checked native.
#[derive(Debug, Clone)]
struct Native {
    user: String,
    target: Target,
    is_static: bool,
    params: Vec<(String, JTy)>,
    ret: Ret,
    desc: String,
}

fn ty_src(t: &TyExpr) -> String {
    let s = super::modules::ty_src(t);
    // The parser reads `&JString` as the handle `JString` (ADR-0031): print it as written.
    let mut out = s.clone();
    for (h, _) in HANDLES {
        out = out.replace(h, &format!("&{h}"));
    }
    out.replace("&&", "&")
}

/// Checks one native's attributes and signature (section 4.5).
fn native(f: &FnDecl, target: &str) -> R<Native> {
    let line = f.line;
    let target = parse_target(target).map_err(|(r, m)| rule(r, line, m))?;
    if f.attrs.ui_thread {
        return Err(rule(
            "not_in_v0",
            line,
            format!(
                "`{}` is `#[cap(ui_thread)]`: a `ui_thread` JNI native checks its thread against the UI thread that the NativeActivity glue records, which comes with RFC-0011 Android step 4; until then a JNI native runs on any thread (RFC-0011 4.8, section 9 item 16)",
                f.name
            ),
        ));
    }
    if f.attrs.gpu || f.attrs.kernel {
        return Err(Diag::new(
            "capability",
            line,
            format!(
                "`{}` is GPU code: no boundary form exists under `cap(gpu)` (RFC-0011 4.1)",
                f.name
            ),
        )
        .with("cap", "gpu"));
    }
    if f.attrs.entry || f.attrs.interrupt.is_some() || f.tasks.is_some() {
        return Err(rule(
            "jni_export_form",
            line,
            format!(
                "`{}` cannot be a JNI native: it is the entry, a handler or an `async fn`",
                f.name
            ),
        ));
    }
    let form = |msg: &str| {
        rule(
            "jni_export_form",
            line,
            format!(
                "`{}`: {msg}; a JNI native is `fn {}(env: &Env, cls: &JClass, …)` (static) or `fn {}(env: &Env, this: &JObject, …)` (instance) (RFC-0011 4.5)",
                f.name, f.name, f.name
            ),
        )
    };
    let env_ok = |t: &TyExpr| matches!(t, TyExpr::Ref(false, x) if matches!(&**x, TyExpr::Named(n) if n == "Env"));
    match f.params.first() {
        Some(p) if env_ok(&p.ty) => {}
        _ => return Err(form("the first parameter is `env: &Env`")),
    }
    let is_static = match f.params.get(1).map(|p| &p.ty) {
        Some(TyExpr::Named(n)) if n == "JObject" => false,
        Some(TyExpr::Named(n)) if n == "JClass" => true,
        Some(t) => {
            return Err(rule(
                "jni_export_receiver",
                line,
                format!(
                    "the receiver of `{}` is `{}`: it is exactly `this: &JObject` (an instance method) or `cls: &JClass` (a static method; `class` is a keyword in v0), because `RegisterNatives` never checks the receiver's class (RFC-0011 4.5, pass 4 B2)",
                    f.name,
                    ty_src(t)
                ),
            )
            .with("fix", "write `this: &JObject` or `cls: &JClass`"));
        }
        None => return Err(form("the second parameter is the receiver")),
    };
    let mut params = Vec::new();
    for p in &f.params[2..] {
        match java_ty(&p.ty) {
            Some(JTy::Obj(h, false)) => {
                return Err(rule(
                    "jni_nullable_param",
                    line,
                    format!(
                        "parameter `{}: &{h}` of `{}`: Java may pass `null` for any object parameter (RFC-0011 4.5, H3)",
                        p.name, f.name
                    ),
                )
                .with("fix", format!("write `{}: Option<&{h}>`", p.name)));
            }
            Some(t) => params.push((p.name.clone(), t)),
            None => {
                return Err(rule(
                    "boundary_type",
                    line,
                    format!(
                        "parameter `{}: {}` of `{}` is not a Java type (RFC-0011 4.12, H4)",
                        p.name,
                        ty_src(&p.ty),
                        f.name
                    ),
                )
                .with(
                    "fix",
                    "use `i8` (byte), `i16` (short), `u16` (char), `i32` (int), `i64` (long), `f32`, `f64`, `bool` or `Option<&JObject>`, `Option<&JString>`, …: Java has no unsigned types",
                ));
            }
        }
    }
    let (inner, result) = match &f.ret {
        TyExpr::Result(ok, e) if matches!(&**e, TyExpr::Named(n) if n == "JniError") => {
            (&**ok, true)
        }
        t => (t, false),
    };
    let ret = match inner {
        TyExpr::Unit => Ret { ty: None, result },
        t => match java_ty(t) {
            Some(j) => Ret {
                ty: Some(j),
                result,
            },
            None => {
                return Err(rule(
                    "boundary_type",
                    line,
                    format!(
                        "the result `{}` of `{}` is not a Java type (RFC-0011 4.5, 4.12)",
                        ty_src(&f.ret),
                        f.name
                    ),
                )
                .with(
                    "fix",
                    "return `()`, a Java primitive, `&JString`, `Option<&JString>` (or another handle), or `Result<B, JniError>` of one",
                ));
            }
        },
    };
    let desc = format!(
        "({}){}",
        params.iter().map(|(_, t)| t.desc()).collect::<String>(),
        ret.ty.as_ref().map_or("V".to_string(), JTy::desc)
    );
    Ok(Native {
        user: f.name.clone(),
        target,
        is_static,
        params,
        ret,
        desc,
    })
}

fn item_name(it: &Item) -> Option<(&str, usize)> {
    match it {
        Item::Fn(f) => Some((&f.name, f.line)),
        Item::Extern { name, line, .. }
        | Item::Global { name, line, .. }
        | Item::Const { name, line, .. }
        | Item::Resource { name, line, .. }
        | Item::Class { name, line, .. }
        | Item::Struct { name, line, .. }
        | Item::Enum { name, line, .. }
        | Item::Mod { name, line, .. } => Some((name, *line)),
    }
}

fn reserved(n: &str) -> bool {
    RESERVED.contains(&n) || is_handle(n) || RESERVED_PREFIXES.iter().any(|p| n.starts_with(p))
}

fn generated(n: &str) -> bool {
    RESERVED_PREFIXES.iter().any(|p| n.starts_with(p))
}

/// A byte-string literal `b"…"` of `bytes`.
fn lit(bytes: &[u8]) -> String {
    let mut s = String::from("b\"");
    for &b in bytes {
        if (0x20..0x7f).contains(&b) && !matches!(b, b'"' | b'\\') {
            s.push(b as char);
        } else {
            let _ = write!(s, "\\x{b:02x}");
        }
    }
    s.push('"');
    s
}

/// A Modified UTF-8 literal of `text`, checked to fit a name buffer.
fn mlit(text: &str, line: usize) -> R<String> {
    let b = mutf8(text);
    if b.len() >= NAME_CAP {
        return Err(rule(
            "not_in_v0",
            line,
            format!(
                "`{}…` is {} bytes in Modified UTF-8: the generated JNI glue holds names, descriptors and messages of at most {} bytes",
                text.chars().take(40).collect::<String>(),
                b.len(),
                NAME_CAP - 1
            ),
        ));
    }
    Ok(lit(&b))
}

/// The JNI entries a table view declares: (slot name in jni.h, field, function pointer type).
/// A `#[layout(c)]` view of the `JNIEnv` table with `entries`, the other slots `u64`.
fn table<S: AsRef<str>>(name: &str, entries: &[(S, S, S)]) -> String {
    let mut slots: Vec<(usize, &str, &str)> = entries
        .iter()
        .map(|(n, f, t)| (env_index(n.as_ref()), f.as_ref(), t.as_ref()))
        .collect();
    slots.sort();
    let mut s = format!("#[layout(c)] pub struct {name} {{\n");
    let mut at = 0;
    for (k, f, t) in slots {
        if k > at {
            let _ = writeln!(s, "    r{at}: [u64; {}],", k - at);
        }
        let _ = writeln!(s, "    {f}: Option<unsafe fn({t}>, // {k}");
        at = k + 1;
    }
    s.push_str("}\n");
    s
}

/// The JNI entries the glue of a native call uses: the `JNIEnv*` is `&Env`.
const NATIVE_ENTRIES: &[(&str, &str, &str)] = &[
    ("FindClass", "find_class", "&Env, &[u8; 512]) -> u64"),
    ("ThrowNew", "throw_new", "&Env, u64, &[u8; 512]) -> i32"),
    ("IsInstanceOf", "is_instance_of", "&Env, u64, u64) -> u8"),
    ("ExceptionCheck", "exception_check", "&Env) -> u8"),
    // `std::jni` (core step 5, ADR-0037). A buffer is a pointer to its first element with a
    // count the caller proved, or a whole array of std's own.
    (
        "IsAssignableFrom",
        "is_assignable_from",
        "&Env, u64, u64) -> u8",
    ),
    ("ExceptionOccurred", "exception_occurred", "&Env) -> u64"),
    ("ExceptionClear", "exception_clear", "&Env)"),
    ("PushLocalFrame", "push_local_frame", "&Env, i32) -> i32"),
    ("PopLocalFrame", "pop_local_frame", "&Env, u64) -> u64"),
    ("NewGlobalRef", "new_global_ref", "&Env, u64) -> u64"),
    ("DeleteLocalRef", "delete_local_ref", "&Env, u64)"),
    ("NewLocalRef", "new_local_ref", "&Env, u64) -> u64"),
    (
        "EnsureLocalCapacity",
        "ensure_local_capacity",
        "&Env, i32) -> i32",
    ),
    ("NewString", "new_string", "&Env, &mut u16, i32) -> u64"),
    ("GetStringLength", "get_string_length", "&Env, u64) -> i32"),
    (
        "GetStringRegion",
        "get_string_region",
        "&Env, u64, i32, i32, &mut u16)",
    ),
    ("GetArrayLength", "get_array_length", "&Env, u64) -> i32"),
];

/// [`NATIVE_ENTRIES`] with the three entries of each primitive array family.
fn native_entries() -> Vec<(String, String, String)> {
    let mut v: Vec<(String, String, String)> = NATIVE_ENTRIES
        .iter()
        .map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string()))
        .collect();
    for (big, small, t, _) in FAMILIES {
        v.push((
            format!("New{big}Array"),
            format!("new_{small}_array"),
            "&Env, i32) -> u64".into(),
        ));
        v.push((
            format!("Get{big}ArrayRegion"),
            format!("get_{small}_array_region"),
            format!("&Env, u64, i32, i32, &mut {t})"),
        ));
        v.push((
            format!("Set{big}ArrayRegion"),
            format!("set_{small}_array_region"),
            format!("&Env, u64, i32, i32, &[{t}; 64])"),
        ));
    }
    v
}

/// `std::jni` in v0 source (`jni_std.onu`), each `//@handle` section once per JNI class and
/// each `//@family` section once per primitive array family.
fn std_source() -> String {
    let src = include_str!("jni_std.onu");
    let mut out = String::new();
    let mut section: Option<(&str, String)> = None;
    for line in src.lines() {
        match (line.trim(), &mut section) {
            ("//@handle", None) => section = Some(("handle", String::new())),
            ("//@family", None) => section = Some(("family", String::new())),
            ("//@end", Some((kind, body))) => {
                if *kind == "handle" {
                    for (h, k) in KINDS {
                        out.push_str(&body.replace("{H}", h).replace("{h}", k));
                    }
                } else {
                    for (big, small, t, z) in FAMILIES {
                        out.push_str(
                            &body
                                .replace("{P}", big)
                                .replace("{p}", small)
                                .replace("{T}", t)
                                .replace("{Z}", z),
                        );
                    }
                }
                section = None;
            }
            (_, Some((_, body))) => {
                body.push_str(line);
                body.push('\n');
            }
            (_, None) => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out
}

/// The functions of `std::jni` a program may call, as `jni.name`.
pub fn std_functions() -> Vec<String> {
    let mut v = Vec::new();
    for line in std_source().lines() {
        if let Some(rest) = line.strip_prefix("fn jnix_p_")
            && let Some((name, _)) = rest.split_once('(')
        {
            v.push(format!("jni.{name}"));
        }
    }
    v.push(FRAME.to_string());
    v
}

/// `jni::with_local_frame(env, capacity, obj, &mut cx, f)` (RFC-0011 4.4), as the parser
/// gives it. [`expand`] replaces each call by a call of a wrapper generated for `f`.
const FRAME: &str = "jni.with_local_frame";

/// The JNI entries `JNI_OnLoad` uses: there the `JNIEnv*` is the `u64` `GetEnv` wrote, since
/// IR has no reference made from an integer that may be passed on (ADR-0024 decision 1).
const LOAD_ENTRIES: &[(&str, &str, &str)] = &[
    ("FindClass", "find_class", "u64, &[u8; 512]) -> u64"),
    (
        "ToReflectedMethod",
        "to_reflected_method",
        "u64, u64, u64, u8) -> u64",
    ),
    ("Throw", "throw", "u64, u64) -> i32"),
    ("ThrowNew", "throw_new", "u64, u64, &[u8; 512]) -> i32"),
    ("ExceptionOccurred", "exception_occurred", "u64) -> u64"),
    ("ExceptionClear", "exception_clear", "u64)"),
    ("NewGlobalRef", "new_global_ref", "u64, u64) -> u64"),
    ("DeleteGlobalRef", "delete_global_ref", "u64, u64)"),
    ("DeleteLocalRef", "delete_local_ref", "u64, u64)"),
    ("IsSameObject", "is_same_object", "u64, u64, u64) -> u8"),
    (
        "EnsureLocalCapacity",
        "ensure_local_capacity",
        "u64, i32) -> i32",
    ),
    ("IsInstanceOf", "is_instance_of", "u64, u64, u64) -> u8"),
    (
        "GetMethodID",
        "get_method_id",
        "u64, u64, &[u8; 512], &[u8; 512]) -> u64",
    ),
    (
        "CallObjectMethodA",
        "call_object_method_a",
        "u64, u64, u64, &[u64; 1]) -> u64",
    ),
    (
        "GetStaticMethodID",
        "get_static_method_id",
        "u64, u64, &[u8; 512], &[u8; 512]) -> u64",
    ),
    (
        "CallStaticObjectMethodA",
        "call_static_object_method_a",
        "u64, u64, u64, &[u64; 1]) -> u64",
    ),
    // Read only to test for null; `jnix_register` makes the call (ADR-0031).
    (
        "RegisterNatives",
        "register_natives",
        "u64, u64, u64, i32) -> i32",
    ),
    (
        "UnregisterNatives",
        "unregister_natives",
        "u64, u64) -> i32",
    ),
    ("ExceptionCheck", "exception_check", "u64) -> u8"),
    // The `Vm` cell and the frame around `#[jni_on_load]` (RFC-0011 4.8, ADR-0037).
    ("GetJavaVM", "get_java_vm", "u64, &mut u64) -> i32"),
    ("PushLocalFrame", "push_local_frame", "u64, i32) -> i32"),
    ("PopLocalFrame", "pop_local_frame", "u64, u64) -> u64"),
];

/// A wrapper of one load-side entry: `jnix_l_<field>(env, args…)`, the entry's default when
/// the slot is null.
fn load_wrapper(field: &str, args: &[&str], ret: Option<(&str, &str)>) -> String {
    let params: String = args
        .iter()
        .enumerate()
        .map(|(k, t)| format!(", a{k}: {t}"))
        .collect();
    let call: String = (0..args.len()).map(|k| format!(", a{k}")).collect();
    let (rt, body, none) = match ret {
        Some((t, d)) => (
            format!(" -> {t}"),
            format!("return f(env{call});"),
            format!("return {d};"),
        ),
        None => (String::new(), format!("f(env{call});"), String::new()),
    };
    format!(
        "fn jnix_l_{field}(env: u64{params}){rt} {{
    var t = JniXTblAt {{ p: 0 }};
    unsafe {{
        // Invariant: `env` is the `JNIEnv*` that `GetEnv` gave this thread, for this load.
        t.p = jnix_l_tbl(env);
        let g = (*t.p).{field};
        match g {{
            Some(f) => {{ {body} }}
            None => {{ {none} }}
        }}
    }}
}}
"
    )
}

/// The fixed part of the generated source: the tables, the handle types, `JniError` and the
/// helpers.
fn prelude() -> String {
    let mut s = String::new();
    s.push_str("// Generated for `#[export(jni = …)]` natives (RFC-0011 4.5, ADR-0031).\n");
    s.push_str("#[layout(c)] pub struct Env { functions: *JniXNat }\n");
    s.push_str(&table("JniXNat", &native_entries()));
    s.push_str("#[layout(c)] pub struct JniXVm { functions: *JniXInv }\n");
    s.push_str(
        "#[layout(c)] pub struct JniXInv { r0: [u64; 6], get_env: Option<unsafe fn(&JniXVm, &mut u64, i32) -> i32> }\n",
    );
    s.push_str(&table("JniXLoad", LOAD_ENTRIES));
    s.push_str("#[layout(c)] pub struct JniXLoadEnv { functions: *JniXLoad }\n");
    s.push_str("#[layout(c)] pub struct JniXEnvAt { p: *JniXLoadEnv }\n");
    s.push_str("#[layout(c)] pub struct JniXTblAt { p: *JniXLoad }\n");
    for (h, _) in HANDLES {
        let _ = writeln!(s, "pub struct {h} {{ raw: u64 }}");
    }
    s.push_str("pub enum JniError { Exception, OutOfMemory, Detached, Version }\n");
    s.push_str(
        "
// Copies `src` into `dst` as a NUL-terminated string (every generated name fits).
fn jnix_name(dst: &mut [u8; 512], src: &[u8]) {
    var i = 0u32;
    while i < src.len() && i < 511 {
        dst[i] = src[i];
        i += 1;
    }
    while i < 512 {
        dst[i] = 0u8;
        i += 1;
    }
}

// Whether an exception is pending. A table without the entry traps `jni_no_function`: the
// glue cannot tell Java anything without it, and a return would be a silent 0 (ADR-0043
// decision 1). No JVM has such a table.
fn jnix_n_pending(env: &Env) -> bool {
    unsafe {
        // Invariant: `env` is the `JNIEnv*` of the current native call.
        let g = (*env.functions).exception_check;
        match g {
            Some(f) => { return f(env) != 0u8; }
            None => { let _ = jnix_trap(16); }
        }
    }
    return true;
}

// Throws `class(msg)`. If `FindClass` fails, its `NoClassDefFoundError` is what Java sees.
// The class reference is one local the native did not ask for: `EnsureLocalCapacity(1)` makes
// room for it first, so a native that filled its frame still gets its exception (ADR-0041
// decision 2). If that fails, the JVM's `OutOfMemoryError` is what Java sees; a JVM that
// fails without one (HotSpot, for a capacity it refuses) still gets the lookup, so Java never
// gets a silent result. A table without one of the four entries traps `jni_no_function`
// (ADR-0043 decision 1): returning would give Java 0 or null with no exception.
fn jnix_n_throw(env: &Env, cn: &[u8], msg: &[u8]) {
    var c = [0u8; 512];
    jnix_name(&mut c, cn);
    var m = [0u8; 512];
    jnix_name(&mut m, msg);
    unsafe {
        // Invariant: no exception is pending (every caller checked), and both strings are
        // NUL-terminated Modified UTF-8 inside their buffers.
        let g = (*env.functions).ensure_local_capacity;
        match g {
            Some(f) => {
                if f(env, 1) != 0 && jnix_n_pending(env) { return; }
            }
            None => { let _ = jnix_trap(16); }
        }
        let fc = (*env.functions).find_class;
        let tn = (*env.functions).throw_new;
        match fc {
            Some(f) => {
                let k = f(env, &c);
                if k == 0u64 { return; }
                match tn {
                    Some(t) => { let _ = t(env, k, &m); }
                    None => { let _ = jnix_trap(16); }
                }
            }
            None => { let _ = jnix_trap(16); }
        }
    }
}

// RFC-0011 4.5 (pass 5, U5-1): an object parameter is null (`None`) or an instance of the
// class cached at load; otherwise `IllegalArgumentException(msg)` and false.
fn jnix_n_check(env: &Env, obj: u64, cls: u64, msg: &[u8]) -> bool {
    if obj == 0u64 { return true; }
    if cls != 0u64 {
        unsafe {
            // Invariant: `obj` is a reference the JVM passed to this call, `cls` a global
            // reference made at load.
            let g = (*env.functions).is_instance_of;
            match g {
                Some(f) => {
                    if f(env, obj, cls) == 1u8 { return true; }
                }
                None => {}
            }
        }
    }
    jnix_n_throw(env, &b\"java/lang/IllegalArgumentException\", msg);
    return false;
}

// RFC-0011 4.7: a native returned `Err(e)`. A pending exception is what Java sees; with none
// pending, `IllegalStateException` names the variant, so Java never gets a silent 0 or null.
fn jnix_n_err(env: &Env, e: JniError) {
    if jnix_n_pending(env) { return; }
    match e {
        JniError::Exception => { jnix_n_throw(env, &b\"java/lang/IllegalStateException\", &b\"onuri: JniError::Exception\"); }
        JniError::OutOfMemory => { jnix_n_throw(env, &b\"java/lang/IllegalStateException\", &b\"onuri: JniError::OutOfMemory\"); }
        JniError::Detached => { jnix_n_throw(env, &b\"java/lang/IllegalStateException\", &b\"onuri: JniError::Detached\"); }
        JniError::Version => { jnix_n_throw(env, &b\"java/lang/IllegalStateException\", &b\"onuri: JniError::Version\"); }
    }
}

// The table a load-time `JNIEnv*` points at.
fn jnix_l_tbl(env: u64) -> u64 {
    var e = JniXEnvAt { p: 0 };
    unsafe {
        // Invariant: `env` is the `JNIEnv*` that `GetEnv` gave; its first word is the table.
        e.p = env;
        return (*e.p).functions;
    }
}
",
    );
    for (_, field, t) in LOAD_ENTRIES {
        if *field == "register_natives" {
            continue;
        }
        let (args, ret) = t.split_once(')').unwrap();
        let args: Vec<&str> = args.split(", ").skip(1).collect();
        let ret = ret.trim().strip_prefix("-> ").map(|r| {
            (
                r,
                match r {
                    // Neither true nor false: every caller lets only the one value it
                    // expects pass, so a missing entry fails the load.
                    "u8" => "2u8",
                    "u64" => "0u64",
                    _ => "-1",
                },
            )
        });
        // `jnix_l_find` and the method lookups take a name and copy it into a buffer.
        match *field {
            "find_class" => s.push_str(
                "fn jnix_l_find_class(env: u64, n: &[u8]) -> u64 {
    var b = [0u8; 512];
    jnix_name(&mut b, n);
    var t = JniXTblAt { p: 0 };
    unsafe {
        // Invariant: `env` is the load's `JNIEnv*`; `b` is NUL-terminated Modified UTF-8.
        t.p = jnix_l_tbl(env);
        let g = (*t.p).find_class;
        match g {
            Some(f) => { return f(env, &b); }
            None => { return 0u64; }
        }
    }
}
",
            ),
            "throw_new" => s.push_str(
                "fn jnix_l_throw_new(env: u64, c: u64, n: &[u8]) -> i32 {
    var b = [0u8; 512];
    jnix_name(&mut b, n);
    var t = JniXTblAt { p: 0 };
    unsafe {
        // Invariant: `env` is the load's `JNIEnv*`; `c` a class it found; no exception pending.
        t.p = jnix_l_tbl(env);
        let g = (*t.p).throw_new;
        match g {
            Some(f) => { return f(env, c, &b); }
            None => { return -1; }
        }
    }
}
",
            ),
            "get_method_id" | "get_static_method_id" => {
                let _ = write!(
                    s,
                    "fn jnix_l_{field}(env: u64, c: u64, n: &[u8], d: &[u8]) -> u64 {{
    var nb = [0u8; 512];
    jnix_name(&mut nb, n);
    var db = [0u8; 512];
    jnix_name(&mut db, d);
    var t = JniXTblAt {{ p: 0 }};
    unsafe {{
        // Invariant: `env` is the load's `JNIEnv*`; `c` a class it found; both strings are
        // NUL-terminated Modified UTF-8.
        t.p = jnix_l_tbl(env);
        let g = (*t.p).{field};
        match g {{
            Some(f) => {{ return f(env, c, &nb, &db); }}
            None => {{ return 0u64; }}
        }}
    }}
}}
"
                );
            }
            _ => s.push_str(&load_wrapper(field, &args, ret)),
        }
    }
    s.push_str(
        "
// Whether the table has `RegisterNatives` (`jnix_register` calls it).
fn jnix_l_can_register(env: u64) -> bool {
    var t = JniXTblAt { p: 0 };
    unsafe {
        // Invariant: `env` is the load's `JNIEnv*`.
        t.p = jnix_l_tbl(env);
        let g = (*t.p).register_natives;
        match g {
            Some(_) => { return true; }
            None => { return false; }
        }
    }
}

fn jnix_l_pending(env: u64) -> bool {
    return jnix_l_exception_check(env) != 0u8;
}

// The pending exception is an instance of `class` (a lookup that may legitimately find
// nothing): clear it and say true. Any other exception stays pending (false), so the load
// fails closed.
fn jnix_l_absent(env: u64, cn: &[u8]) -> bool {
    let x = jnix_l_exception_occurred(env);
    if x == 0u64 { return false; }
    jnix_l_exception_clear(env);
    let c = jnix_l_find_class(env, cn);
    if c == 0u64 { return false; }
    if jnix_l_is_instance_of(env, x, c) == 1u8 {
        jnix_l_delete_local_ref(env, x);
        jnix_l_delete_local_ref(env, c);
        return true;
    }
    let _ = jnix_l_throw(env, x);
    return false;
}

// HotSpot's platform class loader (`ClassLoader.getPlatformClassLoader()`), or 0 where the
// method does not exist (ART). False: failed, with an exception pending.
fn jnix_l_platform(env: u64, out: &mut u64) -> bool {
    let cl = jnix_l_find_class(env, &b\"java/lang/ClassLoader\");
    if cl == 0u64 { return false; }
    let m = jnix_l_get_static_method_id(env, cl, &b\"getPlatformClassLoader\", &b\"()Ljava/lang/ClassLoader;\");
    if m == 0u64 {
        return jnix_l_absent(env, &b\"java/lang/NoSuchMethodError\");
    }
    let args = [0u64; 1];
    let p = jnix_l_call_static_object_method_a(env, cl, m, &args);
    if jnix_l_pending(env) || p == 0u64 { return false; }
    *out = p;
    return true;
}

// ART's `java.lang.BootClassLoader`, or 0 where there is none (HotSpot). False: failed.
fn jnix_l_boot_class(env: u64, out: &mut u64) -> bool {
    let c = jnix_l_find_class(env, &b\"java/lang/BootClassLoader\");
    if c == 0u64 {
        return jnix_l_absent(env, &b\"java/lang/NoClassDefFoundError\");
    }
    *out = c;
    return true;
}

// The loader of target class `c`: 0 fine, 1 failed (exception pending), 2 the boot loader,
// 3 the platform loader, 4 not the loader of the first target (RFC-0011 4.5, M6-2).
fn jnix_l_loader(env: u64, c: u64, gcl: u64, plat: u64, boot: u64, first: &mut u64) -> u32 {
    let args = [0u64; 1];
    let l = jnix_l_call_object_method_a(env, c, gcl, &args);
    if jnix_l_pending(env) { return 1; }
    if l == 0u64 { return 2; }
    if plat != 0u64 && jnix_l_is_same_object(env, l, plat) != 0u8 { return 3; }
    if boot != 0u64 && jnix_l_is_instance_of(env, l, boot) != 0u8 { return 3; }
    if *first == 0u64 {
        *first = l;
        return 0;
    }
    if jnix_l_is_same_object(env, l, *first) != 1u8 { return 4; }
    jnix_l_delete_local_ref(env, l);
    return 0;
}

// Whether method `m` of class `c` is declared by `c` itself, not inherited (`GetMethodID`
// and `RegisterNatives` also find a superclass's method): 0 yes, 1 failed (exception
// pending), 2 inherited.
fn jnix_l_declared(env: u64, c: u64, m: u64, is_static: u8, gdc: u64) -> u32 {
    let r = jnix_l_to_reflected_method(env, c, m, is_static);
    if r == 0u64 { return 1; }
    let args = [0u64; 1];
    let d = jnix_l_call_object_method_a(env, r, gdc, &args);
    if jnix_l_pending(env) { return 1; }
    var same = false;
    if d != 0u64 {
        same = jnix_l_is_same_object(env, d, c) == 1u8;
        jnix_l_delete_local_ref(env, d);
    }
    jnix_l_delete_local_ref(env, r);
    if same { return 0; }
    return 2;
}
",
    );
    s
}

/// The generated glue and `JNI_OnLoad` for `natives`.
fn program(natives: &[Native], extra: &Extra, line: usize) -> R<String> {
    let mut s = prelude();
    s.push_str(&std_source());
    // Target classes in order of first use, and the classes the glue checks against.
    let mut classes: Vec<&Target> = Vec::new();
    for n in natives {
        if !classes.iter().any(|c| c.class == n.target.class) {
            classes.push(&n.target);
        }
    }
    let mut checked: Vec<String> = Vec::new();
    for n in natives {
        for (_, t) in &n.params {
            if let JTy::Obj(h, _) = t
                && h != "JObject"
                && !checked.contains(h)
            {
                checked.push(h.clone());
            }
        }
    }
    for k in 0..checked.len() {
        let _ = writeln!(s, "global JNIX_CLS_{k}: Atomic<u64> = 0;");
    }
    // The glue of each native.
    for (k, n) in natives.iter().enumerate() {
        let full = format!("{}.{}", n.target.dotted, n.target.method);
        let ret_c = n.ret.ty.as_ref().map(JTy::c_ty);
        let zero = n.ret.ty.as_ref().map_or("", JTy::zero);
        let ret_s = ret_c.map_or(String::new(), |t| format!(" -> {t}"));
        let ret_stmt = if ret_c.is_some() {
            format!("return {zero};")
        } else {
            "return;".into()
        };
        let params: String = n
            .params
            .iter()
            .enumerate()
            .map(|(i, (_, t))| format!(", a{i}: {}", t.c_ty()))
            .collect();
        let _ = writeln!(
            s,
            "\n// `{full}{}`: the C entry `RegisterNatives` binds.\nfn jnix_glue_{k}(env: &Env, recv: u64{params}){ret_s} {{",
            n.desc
        );
        for (i, (name, t)) in n.params.iter().enumerate() {
            if let JTy::Obj(h, _) = t
                && h != "JObject"
            {
                let c = checked.iter().position(|x| x == h).unwrap();
                let msg = mlit(
                    &format!(
                        "onuri: parameter `{name}` of {full} is not a {}",
                        class_of(h).replace('/', ".")
                    ),
                    line,
                )?;
                let _ = writeln!(
                    s,
                    "    if !jnix_n_check(env, a{i}, JNIX_CLS_{c}.load(), &{msg}) {{ {ret_stmt} }}"
                );
            }
        }
        s.push_str(
            "    unsafe {\n        // Invariant: `recv` and every object argument are references the JVM passed to\n        // this call, checked above; the handles live only for the call (ADR-0031).\n",
        );
        let recv = if n.is_static { "JClass" } else { "JObject" };
        let _ = writeln!(s, "        let r = {recv} {{ raw: recv }};");
        let mut args = vec!["env".to_string(), "r".to_string()];
        for (i, (_, t)) in n.params.iter().enumerate() {
            match t {
                JTy::Obj(h, _) => {
                    let _ = writeln!(
                        s,
                        "        var p{i}: Option<&{h}> = None;\n        if a{i} != 0u64 {{ let h = {h} {{ raw: a{i} }}; p{i} = Some(h); }}"
                    );
                    args.push(format!("p{i}"));
                }
                JTy::Prim(..) => args.push(format!("a{i}")),
            }
        }
        // The native by a placeholder: [`hygiene`] puts its name back after it renames the
        // generated locals.
        let call = format!("JNIX_USER_{k}({})", args.join(", "));
        // The C result of a value `v` of the native's result type (without `Result`).
        let give = |v: &str| -> String {
            match &n.ret.ty {
                None => "return;".into(),
                Some(JTy::Prim(..)) => format!("return {v};"),
                Some(JTy::Obj(_, false)) => format!("return {v}.raw;"),
                Some(JTy::Obj(_, true)) => {
                    format!(
                        "match {v} {{ Some(h) => {{ return h.raw; }} None => {{ return 0u64; }} }}"
                    )
                }
            }
        };
        if n.ret.result {
            let ok = match &n.ret.ty {
                None => "Ok(_) => { return; }".to_string(),
                Some(_) => format!("Ok(v) => {{ {} }}", give("v")),
            };
            let _ = writeln!(
                s,
                "        match {call} {{\n            {ok}\n            Err(e) => {{ jnix_n_err(env, e); {ret_stmt} }}\n        }}"
            );
        } else {
            match &n.ret.ty {
                None => {
                    let _ = writeln!(s, "        {call};\n        return;");
                }
                Some(JTy::Prim(..)) => {
                    let _ = writeln!(s, "        return {call};");
                }
                Some(_) => {
                    let _ = writeln!(s, "        let v = {call};\n        {}", give("v"));
                }
            }
        }
        s.push_str("    }\n}\n");
    }

    // `JNI_OnLoad`.
    let nc = classes.len();
    // The references this load made and has not published yet (one slot at least: no
    // zero-length array).
    let nk = checked.len().max(1);
    let _ = write!(
        s,
        "
// The failure path of RFC-0011 4.5 (M6-1): keep the pending exception, clear it, unregister
// every class this load registered, delete the global references this load made and has not
// published in `JNIX_CLS_k` (a published one is never deleted: a native bound by this or an
// earlier load of the image may be reading it on another thread, ADR-0031 section 6), then
// throw the kept exception again, or `IllegalStateException(msg)` when none was pending.
fn jnix_l_fail(env: u64, regd: &[u64; {nc}], own: &[u64; {nk}], msg: &[u8]) -> i32 {{
    let x = jnix_l_exception_occurred(env);
    jnix_l_exception_clear(env);
    var i = 0u32;
    while i < {nc} {{
        if regd[i] != 0u64 {{
            let _ = jnix_l_unregister_natives(env, regd[i]);
        }}
        i += 1;
    }}
    i = 0;
    while i < {nk} {{
        if own[i] != 0u64 {{ jnix_l_delete_global_ref(env, own[i]); }}
        i += 1;
    }}
"
    );
    s.push_str(
        "    if x != 0u64 {
        let _ = jnix_l_throw(env, x);
    } else {
        let c = jnix_l_find_class(env, &b\"java/lang/IllegalStateException\");
        if c != 0u64 { let _ = jnix_l_throw_new(env, c, msg); }
    }
    return -1;
}
",
    );
    let _ = write!(
        s,
        "
// Every check, then the cached classes, then the registrations (RFC-0011 4.5, B5-2).
fn jnix_load(env: u64) -> i32 {{
    var regd = [0u64; {nc}];
    var own = [0u64; {nk}];
    if jnix_l_ensure_local_capacity(env, {cap}) != 0 {{
        return jnix_l_fail(env, &regd, &own, &b\"onuri: JNI_OnLoad: EnsureLocalCapacity failed\");
    }}
{vm_store}    let cc = jnix_l_find_class(env, &b\"java/lang/Class\");
    if cc == 0u64 {{ return jnix_l_fail(env, &regd, &own, &b\"onuri: JNI_OnLoad: no java.lang.Class\"); }}
    let gcl = jnix_l_get_method_id(env, cc, &b\"getClassLoader\", &b\"()Ljava/lang/ClassLoader;\");
    if gcl == 0u64 {{ return jnix_l_fail(env, &regd, &own, &b\"onuri: JNI_OnLoad: no Class.getClassLoader\"); }}
    let mc = jnix_l_find_class(env, &b\"java/lang/reflect/Method\");
    if mc == 0u64 {{ return jnix_l_fail(env, &regd, &own, &b\"onuri: JNI_OnLoad: no java.lang.reflect.Method\"); }}
    let gdc = jnix_l_get_method_id(env, mc, &b\"getDeclaringClass\", &b\"()Ljava/lang/Class;\");
    if gdc == 0u64 {{ return jnix_l_fail(env, &regd, &own, &b\"onuri: JNI_OnLoad: no Method.getDeclaringClass\"); }}
    var plat = 0u64;
    if !jnix_l_platform(env, &mut plat) {{ return jnix_l_fail(env, &regd, &own, &b\"onuri: JNI_OnLoad: no platform class loader\"); }}
    var boot = 0u64;
    if !jnix_l_boot_class(env, &mut boot) {{ return jnix_l_fail(env, &regd, &own, &b\"onuri: JNI_OnLoad: BootClassLoader lookup failed\"); }}
    var first = 0u64;
",
        cap = 16 + 2 * nc + checked.len(),
        // RFC-0011 4.8: the `Vm` cell is written before any native is registered, once. Every
        // load of the process would store the same `JavaVM*`, so a test and a store give what
        // a compare-and-swap from empty gives (v0's `Atomic` has no `compare_exchange`).
        vm_store = if extra.vm {
            "    var v = 0u64;
    if jnix_l_get_java_vm(env, &mut v) != 0 || v == 0u64 {
        return jnix_l_fail(env, &regd, &own, &b\"onuri: JNI_OnLoad: GetJavaVM failed\");
    }
    if JNIX_VM.load() == 0u64 { JNIX_VM.store(v); }
"
        } else {
            ""
        }
    );
    for (i, c) in classes.iter().enumerate() {
        let name = mlit(&c.class, line)?;
        let d = &c.dotted;
        let m = |what: &str| mlit(&format!("onuri: {d} {what}"), line);
        let _ = write!(
            s,
            "    let c{i} = jnix_l_find_class(env, &{name});
    if c{i} == 0u64 {{ return jnix_l_fail(env, &regd, &own, &{}); }}
    let l{i} = jnix_l_loader(env, c{i}, gcl, plat, boot, &mut first);
    if l{i} == 1 {{ return jnix_l_fail(env, &regd, &own, &{}); }}
    if l{i} == 2 {{ return jnix_l_fail(env, &regd, &own, &{}); }}
    if l{i} == 3 {{ return jnix_l_fail(env, &regd, &own, &{}); }}
    if l{i} == 4 {{ return jnix_l_fail(env, &regd, &own, &{}); }}
",
            m("is not found")?,
            m("has no class loader")?,
            m("is defined by the boot class loader: natives bind only to the app's classes")?,
            m("is defined by the platform class loader: natives bind only to the app's classes")?,
            m("has another class loader than the other targets: natives bind to one loader")?,
        );
    }
    for (k, n) in natives.iter().enumerate() {
        let i = classes
            .iter()
            .position(|c| c.class == n.target.class)
            .unwrap();
        let full = format!("{}.{}{}", n.target.dotted, n.target.method, n.desc);
        let kind = if n.is_static { "static" } else { "instance" };
        let lookup = if n.is_static {
            "get_static_method_id"
        } else {
            "get_method_id"
        };
        let _ = write!(
            s,
            "    let m{k} = jnix_l_{lookup}(env, c{i}, &{}, &{});
    if m{k} == 0u64 {{ return jnix_l_fail(env, &regd, &own, &{}); }}
    let q{k} = jnix_l_declared(env, c{i}, m{k}, {}u8, gdc);
    if q{k} == 1 {{ return jnix_l_fail(env, &regd, &own, &{}); }}
    if q{k} == 2 {{ return jnix_l_fail(env, &regd, &own, &{}); }}
",
            mlit(&n.target.method, line)?,
            mlit(&n.desc, line)?,
            mlit(
                &format!("onuri: no {kind} method {full}: the Java declaration differs"),
                line
            )?,
            n.is_static as u8,
            mlit(&format!("onuri: {full}: reflection failed"), line)?,
            mlit(
                &format!(
                    "onuri: {full} is inherited: the class {} itself declares a native",
                    n.target.dotted
                ),
                line
            )?,
        );
    }
    for (k, h) in checked.iter().enumerate() {
        let cname = class_of(h);
        let _ = write!(
            s,
            "    if JNIX_CLS_{k}.load() == 0u64 {{
        let k{k} = jnix_l_find_class(env, &{});
        if k{k} == 0u64 {{ return jnix_l_fail(env, &regd, &own, &{}); }}
        own[{k}] = jnix_l_new_global_ref(env, k{k});
        if own[{k}] == 0u64 {{ return jnix_l_fail(env, &regd, &own, &{}); }}
        jnix_l_delete_local_ref(env, k{k});
    }}
",
            mlit(cname, line)?,
            mlit(&format!("onuri: no {cname}"), line)?,
            mlit(&format!("onuri: NewGlobalRef of {cname} failed"), line)?,
        );
    }
    s.push_str(
        "    if !jnix_l_can_register(env) { return jnix_l_fail(env, &regd, &own, &b\"onuri: JNI_OnLoad: no RegisterNatives\"); }\n",
    );
    // Publish: from here a native may read the cached classes, so a published reference is
    // never deleted or replaced. A slot another load filled meanwhile keeps its reference and
    // this load deletes its own, which nobody has seen.
    for k in 0..checked.len() {
        let _ = writeln!(
            s,
            "    if own[{k}] != 0u64 {{
        if JNIX_CLS_{k}.load() == 0u64 {{ JNIX_CLS_{k}.store(own[{k}]); }} else {{ jnix_l_delete_global_ref(env, own[{k}]); }}
        own[{k}] = 0;
    }}"
        );
    }
    s.push_str("    var nb = [0u8; 512];\n    var db = [0u8; 512];\n");
    for (k, n) in natives.iter().enumerate() {
        let i = classes
            .iter()
            .position(|c| c.class == n.target.class)
            .unwrap();
        let mut fty = String::from("fn(&Env, u64");
        for (_, t) in &n.params {
            fty.push_str(", ");
            fty.push_str(t.c_ty());
        }
        fty.push(')');
        if let Some(t) = &n.ret.ty {
            fty.push_str(" -> ");
            fty.push_str(t.c_ty());
        }
        let _ = write!(
            s,
            "    jnix_name(&mut nb, &{});
    jnix_name(&mut db, &{});
    let w{k}: {fty} = jnix_glue_{k};
    if jnix_register(env, c{i}, nb, db, w{k}) != 0 {{ return jnix_l_fail(env, &regd, &own, &{}); }}
    regd[{i}] = c{i};
",
            mlit(&n.target.method, line)?,
            mlit(&n.desc, line)?,
            mlit(
                &format!(
                    "onuri: RegisterNatives of {}.{}{} failed",
                    n.target.dotted, n.target.method, n.desc
                ),
                line
            )?,
        );
    }
    let base = natives.len();
    if extra.on_load {
        // RFC-0011 4.8: the program's load work, after the registrations and inside a local
        // frame. An `Err`, or an exception it left pending, fails the load by the fixed path
        // of section 4.5, which unregisters first.
        let _ = write!(
            s,
            "    if jnix_l_push_local_frame(env, 16) != 0 {{
        return jnix_l_fail(env, &regd, &own, &b\"onuri: JNI_OnLoad: PushLocalFrame failed\");
    }}
    let q0: fn(&Env) -> i32 = jnix_on_load_w;
    let r = jnix_env_call(env, q0);
    let _ = jnix_l_pop_local_frame(env, 0u64);
    if r == 1 {{ return jnix_l_fail(env, &regd, &own, &b\"onuri: #[jni_on_load] returned JniError::Exception\"); }}
    if r == 2 {{ return jnix_l_fail(env, &regd, &own, &b\"onuri: #[jni_on_load] returned JniError::OutOfMemory\"); }}
    if r == 3 {{ return jnix_l_fail(env, &regd, &own, &b\"onuri: #[jni_on_load] returned JniError::Detached\"); }}
    if r != 0 {{ return jnix_l_fail(env, &regd, &own, &b\"onuri: #[jni_on_load] returned JniError::Version\"); }}
    if jnix_l_pending(env) {{ return jnix_l_fail(env, &regd, &own, &b\"onuri: #[jni_on_load] left an exception pending\"); }}
"
        );
    }
    let _ = write!(
        s,
        "    return {JNI_VERSION_1_6};
}}

// Called by the JVM when `System.loadLibrary` loads the library: usually once, but again on
// the same image when the file is loaded under a second name or by a second class loader
// (ADR-0031 section 6). A JVM that refuses
// JNI 1.6 or gives no `JNIEnv` fails the load (`JNI_ERR`); there is no `JNIEnv` to throw on.
#[export(\"JNI_OnLoad\")]
pub fn JNI_OnLoad(vm: &JniXVm, reserved: *u8) -> i32 {{
    var env = 0u64;
    unsafe {{
        // Invariant: `vm` is the `JavaVM*` the JVM passed; `GetEnv` writes `env`.
        let g = (*vm.functions).get_env;
        match g {{
            Some(f) => {{
                if f(vm, &mut env, {JNI_VERSION_1_6}) != 0 || env == 0u64 {{ return -1; }}
            }}
            None => {{ return -1; }}
        }}
    }}
    return jnix_load(env);
}}
"
    );
    if extra.on_load {
        let _ = write!(
            s,
            "
// `#[jni_on_load]` as the generated `JNI_OnLoad` calls it: 0, or the variant of its `Err`.
fn jnix_on_load_w(env: &Env) -> i32 {{
    match JNIX_USER_{base}(env) {{
        Ok(_) => {{ return 0; }}
        Err(e) => {{
            match e {{
                JniError::Exception => {{ return 1; }}
                JniError::OutOfMemory => {{ return 2; }}
                JniError::Detached => {{ return 3; }}
                JniError::Version => {{ return 4; }}
            }}
        }}
    }}
}}
"
        );
    }
    let first = base + extra.on_load as usize;
    for (k, obj) in extra.frames.iter().enumerate() {
        // RFC-0011 4.4: `PushLocalFrame`, the callee, `PopLocalFrame`. The callee's locals
        // borrow nothing that outlives it: it returns no handle, and its context holds none
        // (`frame_context_borrows`). If the push fails, neither the callee nor the pop runs.
        let _ = write!(
            s,
            "
fn jnix_frame_{k}(env: &Env, k0: i32, a0: &{obj}, a1: &mut JniXCx) -> Result<(), JniError> {{
    match jnix_s_push(env, k0) {{
        Ok(_) => {{}}
        Err(e) => {{ return Err(e); }}
    }}
    let r = JNIX_USER_{}(env, a0, a1);
    jnix_s_pop(env);
    return r;
}}
",
            first + k
        );
    }
    if !extra.frames.is_empty() {
        // The context type of each wrapper is put in after parsing (`expand`).
        s.push_str("pub struct JniXCx { raw: u64 }\n");
    }
    Ok(s)
}

/// What a program uses of `std::jni` beyond its natives.
#[derive(Default)]
struct Extra {
    /// It has a `#[jni_on_load]` function.
    on_load: bool,
    /// It reads the `Vm` cell (`jni::vm()`, a `Global<T>`), so `JNI_OnLoad` stores it.
    vm: bool,
    /// The handle type of the outer object of each `jni::with_local_frame` callee.
    frames: Vec<String>,
}

/// The first handle type inside `t`, if any: what makes a value of `t` a scoped handle or
/// something that holds one (RFC-0011 4.4). A function pointer type holds none.
fn holds_handle(t: &TyExpr) -> Option<&str> {
    match t {
        TyExpr::Named(n) => (is_handle(n) || n == "Env").then_some(n.as_str()),
        TyExpr::Generic(_, x)
        | TyExpr::Array(x, _)
        | TyExpr::ArrayN(x, _)
        | TyExpr::Slice(x)
        | TyExpr::Ref(_, x)
        | TyExpr::Ptr(_, x) => holds_handle(x),
        TyExpr::Result(a, b) => holds_handle(a).or_else(|| holds_handle(b)),
        TyExpr::Std(_, xs, _) | TyExpr::StdN(_, xs, _) => xs.iter().find_map(holds_handle),
        TyExpr::Unit | TyExpr::Fn { .. } => None,
    }
}

/// RFC-0011 4.4, "what the borrow checker then gives": a scoped handle (a JNI local
/// reference, or the `&Env` it belongs to) lives in locals, parameters and results only. It
/// is never a field, a payload of a user enum, a global, a const or part of a task's state,
/// so nothing keeps one after the native call or the local frame that made it has ended
/// (ADR-0037). An owned `Global<T>` may be a field.
fn check_handle_places(items: &[Item]) -> R<()> {
    let escapes = |h: &str, what: String, line: usize| {
        let shown = if h == "Env" {
            "&Env".to_string()
        } else {
            format!("&{h}")
        };
        Err(rule(
            "boundary_handle_escapes",
            line,
            format!(
                "{what} holds a `{shown}`: a JNI local reference ends when its native call or local frame returns, so it lives only in locals, parameters and results; keep the object with `jni::new_global_ref_…(env, r)?` and store the `Global<…>` (RFC-0011 4.4)"
            ),
        ))
    };
    for it in items {
        match it {
            Item::Struct {
                name, fields, line, ..
            }
            | Item::Resource {
                name, fields, line, ..
            }
            | Item::Class {
                name, fields, line, ..
            } => {
                for (f, t) in fields {
                    if let Some(h) = holds_handle(t) {
                        return escapes(h, format!("field `{f}` of `{name}`"), *line);
                    }
                }
            }
            Item::Enum {
                name,
                variants,
                line,
                ..
            } => {
                for (v, ts) in variants {
                    if let Some(h) = ts.iter().find_map(holds_handle) {
                        return escapes(h, format!("variant `{v}` of `{name}`"), *line);
                    }
                }
            }
            Item::Global { name, ty, line, .. } | Item::Const { name, ty, line, .. } => {
                if let Some(h) = holds_handle(ty) {
                    return escapes(h, format!("`{name}`"), *line);
                }
            }
            Item::Fn(f) if f.tasks.is_some() || f.tasks_n.is_some() => {
                let mut tys: Vec<&TyExpr> = f.params.iter().map(|p| &p.ty).collect();
                tys.push(&f.ret);
                let mut found = tys.into_iter().find_map(holds_handle).map(str::to_string);
                super::lower::each_stmt(&f.body, &mut |st| {
                    if let parse::Stmt::Let { ty: Some(t), .. } = st
                        && found.is_none()
                    {
                        found = holds_handle(t).map(str::to_string);
                    }
                });
                if let Some(h) = found {
                    return escapes(&h, format!("the task `{}`", f.name), f.line);
                }
            }
            Item::Mod { items, .. } => check_handle_places(items)?,
            Item::Fn(_) | Item::Extern { .. } => {}
        }
    }
    Ok(())
}

/// Every function of `items`, inline modules included.
fn all_fns<'a>(items: &'a [Item], out: &mut Vec<&'a FnDecl>) {
    for it in items {
        match it {
            Item::Fn(f) => out.push(f),
            Item::Mod { items, .. } => all_fns(items, out),
            _ => {}
        }
    }
}

fn all_fns_mut<'a>(items: &'a mut [Item], out: &mut Vec<&'a mut FnDecl>) {
    for it in items {
        match it {
            Item::Fn(f) => out.push(f),
            Item::Mod { items, .. } => all_fns_mut(items, out),
            _ => {}
        }
    }
}

/// The callee of `jni::with_local_frame(env, capacity, obj, &mut cx, f)`: its outer handle
/// type and its context type. It is `fn f(env: &Env, obj: &O, cx: &mut C) -> Result<(),
/// JniError>` with `O` a JNI class and `C` holding no borrow (RFC-0011 4.4).
fn frame_callee(f: &FnDecl, line: usize) -> R<(String, TyExpr)> {
    let form = |why: &str| {
        rule(
            "jni_frame_callee",
            line,
            format!(
                "`{}` cannot run in `jni::with_local_frame`: {why}; the callee is `fn {}(env: &Env, obj: &JObject, cx: &mut C) -> Result<(), JniError>`, with any JNI class for `obj` and plain data or owned values for `C` (RFC-0011 4.4)",
                f.name, f.name
            ),
        )
    };
    if f.jni.is_some() || f.jni_on_load || f.attrs.export.is_some() || f.tasks.is_some() {
        return Err(form("it is an entry or a task"));
    }
    let [env, obj, cx] = f.params.as_slice() else {
        return Err(form("it must take three parameters"));
    };
    if env.ty != TyExpr::Ref(false, Box::new(TyExpr::Named("Env".into()))) {
        return Err(form("its first parameter must be `env: &Env`"));
    }
    let TyExpr::Named(o) = &obj.ty else {
        return Err(form("its second parameter must be a JNI handle"));
    };
    if !is_handle(o) {
        return Err(form("its second parameter must be a JNI handle"));
    }
    let TyExpr::Ref(true, c) = &cx.ty else {
        return Err(form("its third parameter must be `cx: &mut C`"));
    };
    if let Some(h) = holds_handle(c) {
        let shown = if h == "Env" {
            "&Env".to_string()
        } else {
            format!("&{h}")
        };
        return Err(rule(
            "frame_context_borrows",
            line,
            format!(
                "the context of `{}` holds a `{shown}`: a local reference made inside the frame would leave it through the context and be used after `PopLocalFrame`; pass plain data or an owned `Global<…>` (RFC-0011 4.4)",
                f.name
            ),
        ));
    }
    if f.ret
        != TyExpr::Result(
            Box::new(TyExpr::Unit),
            Box::new(TyExpr::Named("JniError".into())),
        )
    {
        return Err(form("it must return `Result<(), JniError>`"));
    }
    Ok((o.clone(), (**c).clone()))
}

/// RFC-0011 4.5 for a program's items: checks every `#[export(jni = …)]` native and returns
/// the items with the generated glue, `JNI_OnLoad` and `std::jni` added, or `None` when the
/// program has no native.
pub fn expand(items: &[Item], c_library: bool) -> R<Option<Vec<Item>>> {
    let natives: Vec<(&FnDecl, &str)> = items
        .iter()
        .filter_map(|it| match it {
            Item::Fn(f) => f.jni.as_deref().map(|t| (f, t)),
            _ => None,
        })
        .collect();
    let mut every = Vec::new();
    all_fns(items, &mut every);
    let on_load: Vec<&FnDecl> = every.iter().copied().filter(|f| f.jni_on_load).collect();
    let Some((first, _)) = natives.first() else {
        if let Some(f) = on_load.first() {
            return Err(rule(
                "not_in_v0",
                f.line,
                format!(
                    "`#[jni_on_load]` on `{}`: the library has no `#[export(jni = …)]` native in its root file, so no `JNI_OnLoad` is generated (RFC-0011 4.8)",
                    f.name
                ),
            ));
        }
        return Ok(None);
    };
    if !c_library {
        return Err(rule(
            "not_in_v0",
            first.line,
            format!(
                "`{}` is a JNI native: it belongs to a C library that a JVM loads (`compile_library`, a `.so`; the interpreter runs one on `host.jni`), not to a program with an entry",
                first.name
            ),
        ));
    }
    for it in items {
        if let Some((n, line)) = item_name(it)
            && reserved(n)
        {
            return Err(rule(
                "jni_reserved",
                line,
                format!(
                    "`{n}` is reserved in a program with a JNI native: the JNI handle types, `Env`, `JniError`, the types of `std::jni` (`StrError`, `Vm`, `Global`) and the `JniX…`, `jnix_…` and `JNIX_…` items are generated (ADR-0031, ADR-0037)"
                ),
            ));
        }
    }
    let known = std_functions();
    let mut extra = Extra::default();
    for f in &every {
        // The generated helpers make raw JNI calls inside `unsafe`, and the cached classes are
        // what the glue checks against: no user code names them.
        let mut bad = None;
        let mut unknown = None;
        super::lower::each_expr(&f.body, &mut |e| match &e.kind {
            ExprKind::Var(n) | ExprKind::Call(n, _) if generated(n) => {
                bad.get_or_insert((n.clone(), e.line));
            }
            ExprKind::Call(n, _) if n.starts_with("jni.") => {
                if !known.contains(n) {
                    unknown.get_or_insert((n.clone(), e.line));
                }
                if n == "jni.vm" || n.starts_with("jni.new_global_ref_") {
                    extra.vm = true;
                }
            }
            _ => {}
        });
        if let Some((n, line)) = bad {
            return Err(rule(
                "private_item",
                line,
                format!("`{n}` is generated JNI glue (ADR-0031): user code does not name it"),
            ));
        }
        if let Some((n, line)) = unknown {
            let n = n.replacen('.', "::", 1);
            return Err(rule(
                "unknown_item",
                line,
                format!(
                    "`{n}` is not in `std::jni`: the v0 surface is strings, primitive arrays, exceptions, references and local frames (RFC-0011 4.12); calling a Java method or reading a field is raw JNI inside `unsafe` until typed member access is designed (section 11)"
                ),
            ));
        }
    }
    check_handle_places(items)?;
    if on_load.len() > 1 {
        return Err(rule(
            "jni_export_duplicate",
            on_load[1].line,
            format!(
                "`{}` and `{}` are both `#[jni_on_load]`: a library has one (RFC-0011 4.8)",
                on_load[0].name, on_load[1].name
            ),
        ));
    }
    if let Some(f) = on_load.first() {
        let env_only = matches!(f.params.as_slice(), [p] if p.ty == TyExpr::Ref(false, Box::new(TyExpr::Named("Env".into()))));
        let ret = f.ret
            == TyExpr::Result(
                Box::new(TyExpr::Unit),
                Box::new(TyExpr::Named("JniError".into())),
            );
        if !env_only || !ret || f.tasks.is_some() {
            return Err(rule(
                "jni_export_form",
                f.line,
                format!(
                    "`#[jni_on_load]` is `fn {}(env: &Env) -> Result<(), JniError>` (RFC-0011 4.8)",
                    f.name
                ),
            ));
        }
        extra.on_load = true;
    }
    let mut checked = Vec::new();
    let mut seen: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    for (f, t) in &natives {
        let n = native(f, t)?;
        let key = (
            n.target.class.clone(),
            n.target.method.clone(),
            n.desc.clone(),
        );
        if let Some(prev) = seen.insert(key, f.line) {
            return Err(rule(
                "jni_export_duplicate",
                f.line,
                format!(
                    "`{}.{}{}` is bound twice (first at line {prev}): one native per class, method and descriptor; an overload with another descriptor is another target (RFC-0011 4.5)",
                    n.target.dotted, n.target.method, n.desc
                ),
            ));
        }
        checked.push(n);
    }
    // `jni::with_local_frame(env, capacity, obj, &mut cx, f)`: one wrapper per callee `f`.
    let mut out = items.to_vec();
    let mut callees: Vec<(String, TyExpr)> = Vec::new();
    let mut frame_err = None;
    {
        let sigs: BTreeMap<String, FnDecl> = every
            .iter()
            .map(|f| {
                let mut g = (*f).clone();
                g.body = Vec::new();
                (g.name.clone(), g)
            })
            .collect();
        let mut fns = Vec::new();
        all_fns_mut(&mut out, &mut fns);
        for f in fns {
            super::lower::each_expr_mut(&mut f.body, &mut |e| {
                let line = e.line;
                let ExprKind::Call(n, args) = &mut e.kind else {
                    return;
                };
                if n != FRAME || frame_err.is_some() {
                    return;
                }
                let callee = match args.as_slice() {
                    [_, _, _, _, last] => match &last.kind {
                        ExprKind::Var(c) => sigs.get(c),
                        _ => None,
                    },
                    _ => None,
                };
                let Some(callee) = callee else {
                    frame_err = Some(rule(
                        "jni_frame_callee",
                        line,
                        "`jni::with_local_frame(env, capacity, obj, &mut cx, f)` takes five arguments, the last one the name of a function of the program (RFC-0011 4.4)",
                    ));
                    return;
                };
                match frame_callee(callee, line) {
                    Ok((obj, cx)) => {
                        let k = callees
                            .iter()
                            .position(|(c, _)| *c == callee.name)
                            .unwrap_or_else(|| {
                                callees.push((callee.name.clone(), cx));
                                extra.frames.push(obj);
                                callees.len() - 1
                            });
                        args.pop();
                        *n = format!("jnix_frame_{k}");
                    }
                    Err(d) => frame_err = Some(d),
                }
            });
        }
    }
    if let Some(d) = frame_err {
        return Err(d);
    }
    let src = program(&checked, &extra, first.line)?;
    let mut toks = lex::lex(&src).map_err(|d| internal(&src, d))?;
    let mut users: Vec<String> = checked.iter().map(|n| n.user.clone()).collect();
    users.extend(on_load.first().map(|f| f.name.clone()));
    users.extend(callees.iter().map(|(c, _)| c.clone()));
    hygiene(&mut toks, &users);
    let generated_file = parse::parse_file_jni(toks, None, true).map_err(|d| internal(&src, d))?;
    let names: BTreeSet<String> = items
        .iter()
        .filter_map(|it| item_name(it).map(|(n, _)| n.to_string()))
        .collect();
    for mut it in generated_file.items {
        if let Item::Fn(f) = &mut it {
            // `std::jni`'s functions are called as `jni::f(…)`.
            if let Some(n) = f.name.strip_prefix("jnix_p_") {
                f.name = format!("jni.{n}");
            }
            // The wrapper of a frame callee takes that callee's context type.
            if let Some(k) = f.name.strip_prefix("jnix_frame_") {
                let k: usize = k.parse().expect("a frame wrapper's index");
                f.params[3].ty = TyExpr::Ref(true, Box::new(callees[k].1.clone()));
            }
        }
        if matches!(&it, Item::Struct { name, .. } if name == "JniXCx") {
            continue;
        }
        if let Some((n, line)) = item_name(&it)
            && names.contains(n)
        {
            return Err(rule(
                "jni_reserved",
                line,
                format!("`{n}` is defined by the program and by the generated JNI glue"),
            ));
        }
        out.push(it);
    }
    Ok(Some(out))
}

/// Renames every local and parameter of the generated source into the reserved `jnix_v_`
/// space, so no program function shares its name (`fn_name_shadowed`), and puts each
/// native's name in for its placeholder `JNIX_USER_k`.
fn hygiene(toks: &mut [lex::Token], users: &[String]) {
    const LOCALS: &[&str] = &[
        "f",
        "g",
        "t",
        "e",
        "b",
        "c",
        "m",
        "k",
        "x",
        "p",
        "cl",
        "l",
        "r",
        "d",
        "h",
        "v",
        "same",
        "args",
        "i",
        "own",
        "nb",
        "db",
        "regd",
        "cc",
        "gcl",
        "mc",
        "gdc",
        "plat",
        "boot",
        "first",
        "recv",
        "env",
        "vm",
        "reserved",
        "dst",
        "src",
        "obj",
        "cls",
        "msg",
        "cn",
        "out",
        "is_static",
        "n",
        "fc",
        "tn",
    ];
    let numbered = |n: &str| {
        n.len() >= 2
            && matches!(
                n.as_bytes()[0],
                b'a' | b'p' | b'c' | b'l' | b'm' | b'q' | b'k' | b'w'
            )
            && n[1..].bytes().all(|b| b.is_ascii_digit())
    };
    for i in 0..toks.len() {
        // `#[layout(c)]` names a layout, not a local.
        let attr = i >= 2
            && matches!(&toks[i - 1].tok, Tok::Punct("("))
            && matches!(&toks[i - 2].tok, Tok::Ident(a) if a == "layout");
        if let Tok::Ident(n) = &mut toks[i].tok
            && !attr
        {
            if let Some(k) = n.strip_prefix("JNIX_USER_") {
                *n = users[k.parse::<usize>().expect("a native's index")].clone();
            } else if LOCALS.contains(&n.as_str()) || numbered(n) {
                *n = format!("jnix_v_{n}");
            }
        }
    }
}

fn internal(src: &str, d: Diag) -> Diag {
    let l = src.lines().nth(d.line.saturating_sub(1)).unwrap_or("");
    Diag::new(
        "internal",
        d.line,
        format!("generated JNI glue does not parse: {} (`{l}`)", d.msg),
    )
}

/// The registration order of a program's natives, as the generated `JNI_OnLoad` makes them:
/// (`jni =` target, descriptor), for test hosts that bind the natives by order.
pub fn registrations(items: &[Item]) -> R<Vec<(String, String)>> {
    let mut out = Vec::new();
    for it in items {
        if let Item::Fn(f) = it
            && let Some(t) = &f.jni
        {
            let n = native(f, t)?;
            out.push((format!("{}.{}", n.target.dotted, n.target.method), n.desc));
        }
    }
    Ok(out)
}

/// A native as the Java side must declare it, for test hosts that model the classes.
#[derive(Debug, Clone, PartialEq)]
pub struct NativeDecl {
    /// The class's binary name in JNI form (`dev/onuri/jni/Echo`).
    pub class: String,
    pub method: String,
    pub desc: String,
    pub is_static: bool,
}

/// The natives of a one-file program's source, in registration order.
pub fn natives_of(src: &str) -> R<Vec<NativeDecl>> {
    let toks = lex::lex(src)?;
    let jni = uses_jni(&toks);
    let mut out = Vec::new();
    for it in &parse::parse_file_jni(toks, Some(src), jni)?.items {
        if let Item::Fn(f) = it
            && let Some(t) = &f.jni
        {
            let n = native(f, t)?;
            out.push(NativeDecl {
                class: n.target.class,
                method: n.target.method,
                desc: n.desc,
                is_static: n.is_static,
            });
        }
    }
    Ok(out)
}

/// [`registrations`] of a one-file program's source.
pub fn registrations_of(src: &str) -> R<Vec<(String, String)>> {
    let toks = lex::lex(src)?;
    let jni = uses_jni(&toks);
    registrations(&parse::parse_file_jni(toks, Some(src), jni)?.items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mangling_follows_the_jni_specification() {
        // JNI specification, "Resolving Native Method Names": `_1` for `_`, `_2` for `;`,
        // `_3` for `[`, `_0xxxx` for any other character, `/` as `_`.
        assert_eq!(
            mangle("dev/onuri/jni/Echo", "echo", None),
            "Java_dev_onuri_jni_Echo_echo"
        );
        assert_eq!(mangle("p/q_r/C", "m_n", None), "Java_p_q_1r_C_m_1n");
        assert_eq!(
            mangle("p/Outer$Inner", "f", None),
            "Java_p_Outer_00024Inner_f"
        );
        assert_eq!(
            mangle("p/C", "f", Some("Ljava/lang/String;[I")),
            "Java_p_C_f__Ljava_lang_String_2_3I"
        );
        assert_eq!(mangle("p/한", "f", None), "Java_p__0d55c_f");
        assert_eq!(mangle("p/C", "𠀀", None), "Java_p_C__0d840_0dc00");
        for (t, sym) in [
            ("dev.onuri.jni.Echo.echo", "Java_dev_onuri_jni_Echo_echo"),
            ("p.q_r.C.m_n", "Java_p_q_1r_C_m_1n"),
            ("p.Outer$Inner.f", "Java_p_Outer_00024Inner_f"),
            ("p.C.f", "Java_p_C_f__Ljava_lang_String_2_3I"),
            ("p.한.f", "Java_p__0d55c_f"),
            ("p.C.𠀀", "Java_p_C__0d840_0dc00"),
            ("p._q.f", "Java_p__1q_f"),
        ] {
            assert_eq!(demangle(sym).as_deref(), Some(t), "{sym}");
            let tg = parse_target(t).unwrap();
            assert!(
                mangle(&tg.class, &tg.method, None).starts_with(sym.split("__L").next().unwrap())
            );
        }
        assert_eq!(demangle("Java_"), None);
        assert_eq!(demangle("Java_f"), None);
        assert_eq!(demangle("JNI_OnLoad"), None);
    }

    #[test]
    fn modified_utf8() {
        assert_eq!(mutf8("abc"), b"abc");
        assert_eq!(mutf8("\0"), [0xC0, 0x80]);
        assert_eq!(mutf8("한"), "한".as_bytes());
        // U+1D11E: two surrogates, three bytes each, never the 4-byte UTF-8 form.
        assert_eq!(mutf8("𝄞"), [0xED, 0xA0, 0xB4, 0xED, 0xB4, 0x9E]);
    }

    #[test]
    fn targets() {
        let t = parse_target("dev.onuri.jni.Echo.echo").unwrap();
        assert_eq!(t.class, "dev/onuri/jni/Echo");
        assert_eq!(t.method, "echo");
        assert_eq!(parse_target("Echo.echo").unwrap().class, "Echo");
        for bad in [
            "echo",
            "dev.onuri..Echo.echo",
            "dev.onuri.Echo.<init>",
            "dev.onuri.Echo.1x",
            "dev/onuri/Echo.echo",
            "dev.onuri.Echo.echo(Ljava/lang/String;)",
            "",
        ] {
            assert_eq!(parse_target(bad).unwrap_err().0, "jni_export_form", "{bad}");
        }
        for p in PLATFORM {
            let t = format!("{p}X.f");
            assert_eq!(
                parse_target(&t).unwrap_err().0,
                "jni_export_platform",
                "{t}"
            );
        }
        // Look-alikes of a platform package are app packages.
        for ok in [
            "javafoo.X.f",
            "androidx.core.X.f",
            "sunrise.X.f",
            "com.sunny.X.f",
            "java.f",
        ] {
            assert!(parse_target(ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn jni_h_indices() {
        assert_eq!(env_index("FindClass"), 6);
        assert_eq!(env_index("ToReflectedMethod"), 9);
        assert_eq!(env_index("IsInstanceOf"), 32);
        assert_eq!(env_index("CallObjectMethodA"), 36);
        assert_eq!(env_index("GetStaticMethodID"), 113);
        assert_eq!(env_index("CallStaticObjectMethodA"), 116);
        assert_eq!(env_index("RegisterNatives"), 215);
        assert_eq!(env_index("UnregisterNatives"), 216);
        assert_eq!(env_index("ExceptionCheck"), 228);
    }
}
