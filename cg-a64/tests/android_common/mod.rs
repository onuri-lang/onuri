//! What the Android `.so` tests share (criterion 1b): building L1 and L2 as libraries, and
//! finding which IR function a code address in a library reaches.

#![allow(dead_code)]

use cg_a64::lower::{CodeKind, SoImage, SoOptions, lower_so};
use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_library};
use onuri_interp::ir::Module;
use onuri_interp::native_activity::{SIGNATURES, Script, library};

use super::so_check::{parse, u32_at};

pub const L1: &str = include_str!("../../../litmus/android/l1-activity.onu");
pub const L2: &str = include_str!("../../../litmus/android/l2-activity.onu");

/// The model functions L1 imports (the window, the input queue and the log).
pub const L1_IMPORTS: [&str; 13] = [
    "__android_log_write",
    "ANativeWindow_acquire",
    "ANativeWindow_release",
    "ANativeWindow_lock",
    "ANativeWindow_unlockAndPost",
    "ALooper_forThread",
    "AInputQueue_attachLooper",
    "AInputQueue_detachLooper",
    "AInputQueue_getEvent",
    "AInputQueue_preDispatchEvent",
    "AInputQueue_finishEvent",
    "AInputEvent_getType",
    "AMotionEvent_getAction",
];

pub fn module(src: &str) -> Module {
    let m = compile_library(src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    check(&m).unwrap();
    m
}

/// The libraries that define what `m` imports, in the NDK's order: `libandroid.so`,
/// `liblog.so`, then `libc.so` when it needs one.
pub fn needed(m: &Module) -> Vec<String> {
    let mut out: Vec<String> = vec!["libandroid.so".into(), "liblog.so".into()];
    if m.externs
        .iter()
        .any(|e| library(e.name.trim_start_matches('@')) == "libc.so")
    {
        out.push("libc.so".into());
    }
    out
}

pub fn build_as(m: &Module, soname: &str) -> SoImage {
    lower_so(
        m,
        &SoOptions {
            soname: soname.into(),
            needed: needed(m),
        },
    )
    .unwrap()
}

/// Every model function is one the stubs define.
pub fn all_model_functions() -> Vec<&'static str> {
    SIGNATURES.iter().map(|s| s.0).collect()
}

/// Maps code addresses of a loaded library to the IR functions they reach: a function's
/// first instruction, or an entry of the class table (ADR-0022), which is one `B` to its
/// function.
pub struct CodeMap {
    /// (IR name, start, end) as run-time addresses.
    funcs: Vec<(String, u64, u64)>,
    /// The class table's run-time range and the file bytes of `.text`, to decode an entry.
    table: Option<(u64, u64)>,
    text_addr: u64,
    text: Vec<u8>,
}

impl CodeMap {
    /// `base`: where the library's address 0 is mapped.
    pub fn new(so: &SoImage, base: u64) -> CodeMap {
        let p = parse(&so.file);
        let t = p.section(".text").unwrap();
        let text_addr = base + t.addr;
        let text = so.file[t.off as usize..(t.off + t.size) as usize].to_vec();
        let mut funcs = Vec::new();
        let mut table = None;
        for (name, kind, lo, hi) in &so.code {
            match kind {
                CodeKind::Func => funcs.push((name.clone(), text_addr + lo, text_addr + hi)),
                CodeKind::Runtime if name == "fnptr.table" => {
                    table = Some((text_addr + lo, text_addr + hi))
                }
                _ => {}
            }
        }
        let _ = u32_at;
        CodeMap {
            funcs,
            table,
            text_addr,
            text,
        }
    }

    /// The IR function a C caller reaches by calling `addr`.
    pub fn fn_at(&self, addr: u64) -> Option<&str> {
        let mut at = addr;
        if let Some((lo, hi)) = self.table
            && (lo..hi).contains(&addr)
        {
            let off = (addr - self.text_addr) as usize;
            let w = u32::from_le_bytes(self.text[off..off + 4].try_into().unwrap());
            if w & 0xfc00_0000 != 0x1400_0000 {
                return None;
            }
            let imm = (((w & 0x03ff_ffff) << 6) as i32 >> 6) as i64 * 4;
            at = addr.wrapping_add_signed(imm);
        }
        self.funcs.iter().find(|f| f.1 == at).map(|f| f.0.as_str())
    }
}

/// `src` with `from` replaced by `to`, which must occur in it.
pub fn variant(src: &str, from: &str, to: &str) -> String {
    assert!(src.contains(from), "the litmus no longer contains {from:?}");
    src.replacen(from, to, 1)
}

/// The lifecycle and ABI attack variants of L2 (the PR's attack list, T6 and T9–T14):
/// (name, source, script, a part of the error every host must give). Each compiles; each
/// fails at run time on the interpreter, on a64-sim and natively with the same error.
pub fn l2_run_time_attacks() -> Vec<(&'static str, String, Script, &'static str)> {
    use onuri_interp::native_activity::{l2_destroy_while_pending_script, l2_script};
    let end_work = "        ALooper_removeFd(looper, RFD);\n        pthread_join(THREAD, 0u64);\n        close(RFD);\n";
    vec![
        (
            // T6: the window API on the background thread, through an extern the program did
            // not declare `ui_thread`: the types cannot see it; the model stops it.
            "T6 wrong-thread window call",
            variant(
                &variant(
                    L2,
                    "#[cap(ui_thread)] extern fn ANativeWindow_acquire(window: u64);",
                    "extern fn ANativeWindow_acquire(window: u64);",
                ),
                "        let n = write(fd, addr_of(v), 8u64);",
                "        ANativeWindow_acquire(0u64);\n        let n = write(fd, addr_of(v), 8u64);",
            ),
            l2_script(),
            "called on background thread 1: the window and input-queue functions are UI-thread only in this model (A7)",
        ),
        (
            // T9: the read end closed before the join: the thread writes into a closed pipe.
            "T9 close before join",
            variant(
                L2,
                end_work,
                "        ALooper_removeFd(looper, RFD);\n        close(RFD);\n        pthread_join(THREAD, 0u64);\n",
            ),
            l2_destroy_while_pending_script(),
            "the pipe's read end is closed (SIGPIPE on a device",
        ),
        (
            // T10: destroy without joining the pending thread.
            "T10 destroy without join",
            variant(
                L2,
                "    if BUSY { end_work(); }",
                "    if BUSY { unsafe { ALooper_removeFd(ALooper_forThread(), RFD); close(RFD); } BUSY = false; }",
            ),
            l2_destroy_while_pending_script(),
            "background thread 1 survives onDestroy: it was never joined (A4)",
        ),
        (
            // T11: a descriptor used after it was closed.
            "T11 double close",
            variant(
                L2,
                "    end_work();\n    if n == 8",
                "    let stale = RFD;\n    end_work();\n    unsafe { close(stale); }\n    if n == 8",
            ),
            l2_script(),
            "close of fd 40, which is already closed",
        ),
        (
            // T11: a thread joined twice.
            "T11 join twice",
            variant(
                L2,
                end_work,
                "        ALooper_removeFd(looper, RFD);\n        pthread_join(THREAD, 0u64);\n        pthread_join(THREAD, 0u64);\n        close(RFD);\n",
            ),
            l2_script(),
            "join of thread 1, which was already joined",
        ),
        (
            // T11: a descriptor closed while the looper still watches it.
            "T11 close while watched",
            variant(
                L2,
                end_work,
                "        pthread_join(THREAD, 0u64);\n        close(RFD);\n",
            ),
            l2_script(),
            "close of fd 40 while the UI looper still watches it",
        ),
        (
            // N1 (review of #154): a `ui_thread` export handed to `pthread_create` as a `u64`
            // through the interim `export_addr`, which the types cannot see: the platform
            // refuses to start it.
            "N1 ui_thread export as thread start",
            variant(
                &variant(
                    &variant(L2, "start: unsafe fn(u64) -> u64", "start: u64"),
                    "pthread_create(addr_of(t), 0u64, work, arg)",
                    "pthread_create(addr_of(t), 0u64, export_addr(work_ui), arg)",
                ),
                "fn set_callback(",
                "#[cap(ui_thread)] #[export(\"onuri_l2_work_ui\")]\npub fn work_ui(arg: u64) -> u64 { COLOR = 1u32; return unsafe { 0u64 }; }\n\nfn set_callback(",
            ),
            l2_script(),
            "is `#[cap(ui_thread)]`: it would run UI code on a background thread (A7)",
        ),
        (
            // T14: `ssize_t` declared as `i32`.
            "T14 read declared i32",
            variant(
                L2,
                "extern fn read(fd: i32, buf: *u64, n: u64) -> i64;",
                "extern fn read(fd: i32, buf: *u64, n: u64) -> i32;",
            ),
            l2_script(),
            "extern `read` is declared as",
        ),
        (
            // T14: a thread start that takes a `u32`.
            "T14 start routine signature",
            variant(
                &variant(
                    L2,
                    "start: unsafe fn(u64) -> u64",
                    "start: unsafe fn(u32) -> u64",
                ),
                "fn work(arg: u64) -> u64 {",
                "fn work(arg32: u32) -> u64 {\n    let arg = arg32 as u64;",
            ),
            l2_script(),
            "but `pthread_create` calls it as [Ptr] -> Ptr (a C signature mismatch)",
        ),
    ]
}

/// The A7 compile errors of L2 (attack list T1–T5): the background routine `work` calls UI
/// code or touches UI state. (name, source, part of the error).
pub fn l2_a7_attacks() -> Vec<(&'static str, String, &'static str)> {
    let call = |what: &str| {
        variant(
            L2,
            "        let n = write(fd, addr_of(v), 8u64);",
            &format!("        {what}\n        let n = write(fd, addr_of(v), 8u64);"),
        )
    };
    vec![
        (
            "T1 the background routine re-enters a UI callback",
            call("on_resume(0u64);"),
            "calls `onuri_l2_resume`, which is `#[cap(ui_thread)]`",
        ),
        (
            "T2 the background routine draws",
            call("draw();"),
            "calls `draw`, which is `#[cap(ui_thread)]`",
        ),
        (
            "T3 the background routine calls a UI-only extern",
            call("ANativeWindow_unlockAndPost(0u64);"),
            "calls `ANativeWindow_unlockAndPost`, which is `#[cap(ui_thread)]`",
        ),
        (
            "T4 a ui_thread function as the thread start",
            variant(
                &variant(
                    L2,
                    "pthread_create(addr_of(t), 0u64, work, arg)",
                    "pthread_create(addr_of(t), 0u64, ui_work, arg)",
                ),
                "fn set_callback(",
                "#[cap(ui_thread)]\nfn ui_work(arg: u64) -> u64 { draw(); return 0u64; }\n\nfn set_callback(",
            ),
            "ui_thread",
        ),
        (
            "T5 the background routine writes a UI global",
            variant(
                L2,
                "    return 0u64;\n}\n\nfn set_callback(",
                "    COLOR = 1u32;\n    return 0u64;\n}\n\nfn set_callback(",
            ),
            "thread_shared_global",
        ),
    ]
}

/// Compiles and lowers `src` as a library: the first error of the frontend, the checker or
/// `lower_so`.
pub fn compile_and_lower(src: &str) -> Result<SoImage, String> {
    let m = compile_library(src, Candidate::A).map_err(|d| d.to_json())?;
    check(&m).map_err(|ds| {
        ds.iter()
            .map(|d| d.to_json())
            .collect::<Vec<_>>()
            .join("\n")
    })?;
    lower_so(
        &m,
        &SoOptions {
            soname: "libonuri_l2.so".into(),
            needed: needed(&m),
        },
    )
}

/// A program that only declares the log function (for hand-made libraries, whose externs the
/// host checks against the model).
pub const LOG_ONLY: &str = "extern fn __android_log_write(prio: i32, tag: *u8, msg: *u8) -> i32;
#[cap(ui_thread)] #[export(\"ANativeActivity_onCreate\")]
pub fn on_create(activity: u64, saved_state: u64, size: u64) {
    var t = b\"t\\x00\";
    unsafe { __android_log_write(4, addr_of(t[0]), addr_of(t[0])); }
}
";

fn hand_made(code: &[u32], imports: &[&str], branches: &[(usize, usize)]) -> SoImage {
    use cg_a64::elf_so::{
        Export, Import, Loc, Reloc, RelocKind, SharedObject, SymKind, Target, write_so,
    };
    let text: Vec<u8> = code.iter().flat_map(|w| w.to_le_bytes()).collect();
    let file = write_so(&SharedObject {
        soname: "libonuri_bad.so".into(),
        needed: vec!["libandroid.so".into(), "liblog.so".into()],
        text,
        exports: vec![Export {
            name: "ANativeActivity_onCreate".into(),
            at: Loc::text(0),
            kind: SymKind::Func,
            size: 4 * code.len() as u64,
        }],
        imports: imports
            .iter()
            .map(|n| Import {
                name: n.to_string(),
                kind: SymKind::Func,
            })
            .collect(),
        relocs: branches
            .iter()
            .map(|&(at, i)| Reloc {
                at: Loc::text(4 * at as u64),
                kind: RelocKind::Branch26,
                target: Target::Import(i),
                addend: 0,
            })
            .collect(),
        ..SharedObject::default()
    })
    .unwrap();
    SoImage {
        file,
        code: Vec::new(),
    }
}

/// T12: `ANativeActivity_onCreate` moves SP by 8 and calls `__android_log_write`.
pub fn misaligned_so() -> SoImage {
    hand_made(
        &[
            0xd100_23ff, // sub sp, sp, #8
            0x9400_0000, // bl __android_log_write
            0x9100_23ff, // add sp, sp, #8
            0xd65f_03c0, // ret
        ],
        &["__android_log_write"],
        &[(1, 0)],
    )
}

/// T13: `ANativeActivity_onCreate` changes a register the caller must get back: (what,
/// library).
pub fn clobbering_sos() -> Vec<(&'static str, SoImage)> {
    vec![
        ("x19", hand_made(&[0xd280_0013, 0xd65f_03c0], &[], &[])), // mov x19, #0
        ("x28", hand_made(&[0xd280_001c, 0xd65f_03c0], &[], &[])), // mov x28, #0
        ("d8", hand_made(&[0x9e67_03e8, 0xd65f_03c0], &[], &[])),  // fmov d8, xzr
        ("x18", hand_made(&[0xd280_0012, 0xd65f_03c0], &[], &[])), // mov x18, #0
        ("sp", hand_made(&[0xd100_43ff, 0xd65f_03c0], &[], &[])),  // sub sp, sp, #16
    ]
}

/// The step an error names (`step 6 (Work)`): every host stops at the same one.
pub fn step_of(e: &str) -> &str {
    let end = e.find("):").map(|k| k + 1).unwrap_or(e.len());
    &e[..end]
}
