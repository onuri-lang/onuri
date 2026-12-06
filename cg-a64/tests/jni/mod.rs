//! Shared by `jni.rs` (criterion 1c): the library's source and build, the JNI
//! function-table layout of jni.h, and the A5 corpus.

#![allow(dead_code)]

pub mod host;

use cg_a64::lower::{SoImage, SoOptions, lower_so};
use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_library};
use onuri_interp::ir::Module;

pub const ECHO: &str = include_str!("echo.onu");
pub const SONAME: &str = "libonuri_jni.so";
/// The library's only dynamic symbol: the generated `JNI_OnLoad` binds every native with
/// `RegisterNatives`, so no `Java_…` symbol exists (RFC-0011 4.5).
pub const EXPORTS: [&str; 1] = ["JNI_OnLoad"];

pub fn module(src: &str) -> Module {
    let m = compile_library(src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    check(&m).unwrap_or_else(|e| panic!("{e:?}"));
    m
}

pub fn build(src: &str) -> SoImage {
    build_as(src, SONAME)
}

pub fn build_as(src: &str, soname: &str) -> SoImage {
    lower_so(
        &module(src),
        &SoOptions {
            soname: soname.into(),
            needed: vec![],
        },
    )
    .unwrap()
}

pub const JNI_VERSION_1_6: u64 = 0x0001_0006;
pub const JNI_OK: u64 = 0;
pub const JNI_ERR: i32 = -1;
pub const JNI_EVERSION: i32 = -3;
/// The buffer of `echo.onu`, in UTF-16 units.
pub const CAP: usize = 1024;

/// `struct JNIInvokeInterface_` of jni.h, in order (the frontend's copy).
pub const VM_FNS: [&str; 8] = onuri_interp::front::jni::VM_FNS;

/// Index of a `JNINativeInterface_` entry by name.
pub fn env_fn(name: &str) -> usize {
    onuri_interp::front::jni::env_index(name)
}

/// `struct JNINativeInterface_` of jni.h (JDK 17), in order: the index of
/// each name is its slot in the table `JNIEnv` points at. The frontend's
/// copy, which the generated glue uses; checked against the installed JDK's
/// jni.h by `jni_roundtrip.rs` when there is one.
pub const ENV_FNS: [&str; 234] = onuri_interp::front::jni::ENV_FNS;

/// The A5 corpus (domains/android/VALUES.md, as in `cg-wasm/tests/roundtrip.rs`):
/// precomposed Hangul, with a leading U+FEFF, conjoining jamo, non-BMP
/// characters, a combining sequence, an IME composition sequence (ㅎ, 하,
/// 한, 한ㄱ, 한그, 한글), the empty string and ASCII; then an embedded
/// NUL, which Modified UTF-8 would encode as `C0 80` and this library never
/// sees in that form.
pub const A5: [&str; 15] = [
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
    "한글",
    "",
    "plain",
    "a\u{0}b",
    "\u{0}",
];

/// Strings that are not text (S7): lone surrogates. Each must throw
/// `IllegalArgumentException` and return null.
pub const LONE: [&[u16]; 6] = [
    &[0x41, 0xD800, 0x42],
    &[0xDC00],
    &[0x61, 0xD83D],
    &[0xDC00, 0xD800],
    &[0x61, 0x62, 0xD800, 0xD800, 0xDC00],
    &[0xDBFF],
];

/// Strings at the buffer's limits: each fits and comes back identical.
pub fn at_limits() -> Vec<Vec<u16>> {
    vec![
        vec![0x61; CAP],
        "한".encode_utf16().cycle().take(CAP).collect(), // 3 UTF-8 bytes per unit
        "😀".encode_utf16().cycle().take(CAP).collect(), // 512 pairs
        "\u{FFFF}".encode_utf16().cycle().take(CAP).collect(),
    ]
}
