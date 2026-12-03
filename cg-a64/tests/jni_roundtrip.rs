//! Criterion 1c (ADR-0010), the JNI round trip, in the layers that run
//! without an arm64 machine (ADR-0024):
//!
//! - **a64-sim against a mock JVM.** `tests/jni/echo.onu`, lowered by
//!   `lower_so`, is loaded by a64-sim's dynamic loader and called through
//!   its exports as a JVM would: `JNI_OnLoad(vm, NULL)`, then
//!   `Java_dev_onuri_jni_Echo_echo(env, cls, s)`. The `JNIEnv` and
//!   `JavaVM` are real JNI tables (jni.h's layout: a pointer to a pointer
//!   to the function table) whose every slot is a host function, so a call
//!   of any entry the library does not mean to use is caught by name. The
//!   mock checks what CheckJNI checks for these calls (the `JNIEnv` passed
//!   back, live handles, bounds, no call but the exempt ones while an
//!   exception is pending) and plays a hostile AAPCS64 callee: junk above
//!   every `jint`/`jboolean` result and in every caller-saved register,
//!   and junk the library must keep in X18, X19–X28 and D8–D15.
//! - **The same library in a static host** (`jni_host.rs`), which runs
//!   on a64-sim and, with `ONURI_QEMU_AARCH64=1`, under `qemu-aarch64`.
//! - **A real JVM** (`jvm.rs`), with `ONURI_JNI_JVM=1`, on an arm64
//!   machine.
//!
//! The attack list of the PR is here as must-pass tests: malformed input
//! (lone surrogates), embedded NUL, strings at and past the buffer, a
//! length the JVM lies about, a pending exception from every JNI call the
//! library makes, an out-of-memory `NewString`, a failing `FindClass`,
//! null table entries, a null `jstring`, version negotiation in
//! `JNI_OnLoad`, the local references one call makes, and that Modified
//! UTF-8 entries are never called.

use std::collections::{BTreeSet, HashMap};

use a64_sim::{Config, HostFns, Machine, SharedLib, mem};

mod jni;
use jni::host;
use jni::*;
mod so_check;

const LIB_BASE: u64 = 0x4000_0000;
const HOST_FNS: u64 = 0x6000_0000;
/// `JNIEnv`: one word, the address of the table right behind it.
const ENV: u64 = 0x5000_0000;
const ENV_TABLE: u64 = ENV + 0x100;
/// `JavaVM`: one word, the address of the invocation table behind it.
const VM: u64 = 0x5100_0000;
const VM_TABLE: u64 = VM + 0x100;
const LIMIT: u64 = 20_000_000;
const JUNK: u64 = 0x5a5a_a5a5_0000_0000;
const CLS: u64 = 0x7600_0010;

/// What the mock does wrong on purpose.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fault {
    None,
    /// `GetStringLength` raises and returns 0.
    LengthThrows,
    /// `GetStringLength` returns this instead of the length.
    LengthIs(i32),
    /// `GetStringRegion` raises `StringIndexOutOfBoundsException`.
    RegionThrows,
    /// `NewString` returns NULL with `OutOfMemoryError` pending.
    NewStringOom,
    /// `FindClass` returns NULL with `NoClassDefFoundError` pending.
    FindClassFails,
    /// This slot of the `JNIEnv` table is NULL.
    NullEntry(&'static str),
    /// `GetEnv` returns `JNI_EVERSION`.
    GetEnvVersion,
    /// `GetEnv` returns `JNI_OK` and writes NULL.
    GetEnvNull,
    /// The `GetEnv` slot is NULL.
    GetEnvMissing,
}

/// The mock JVM's state.
struct Jvm {
    fault: Fault,
    /// Live local references to strings.
    strings: HashMap<u64, Vec<u16>>,
    /// Classes `FindClass` returned: handle -> name.
    classes: HashMap<u64, String>,
    next: u64,
    /// The pending exception: (class, message).
    pending: Option<(String, String)>,
    /// Every JNI function called, in order.
    calls: Vec<&'static str>,
    /// Local references made during the current native call.
    locals: usize,
    /// What `GetEnv` was asked for.
    asked_version: Option<i32>,
}

/// JNI functions that may be called with an exception pending (JNI
/// specification, "Exceptions"; CheckJNI aborts on any other).
const EXEMPT: [&str; 10] = [
    "ExceptionCheck",
    "ExceptionOccurred",
    "ExceptionClear",
    "ExceptionDescribe",
    "DeleteLocalRef",
    "DeleteGlobalRef",
    "PopLocalFrame",
    "ReleaseStringChars",
    "ReleaseStringUTFChars",
    "ReleaseStringCritical",
];

impl Jvm {
    fn new(fault: Fault) -> Jvm {
        Jvm {
            fault,
            strings: HashMap::new(),
            classes: HashMap::new(),
            next: 0x7700_0000,
            pending: None,
            calls: Vec::new(),
            locals: 0,
            asked_version: None,
        }
    }

    fn new_ref(&mut self) -> u64 {
        self.next += 0x10;
        self.locals += 1;
        self.next
    }

    fn string(&mut self, units: &[u16]) -> u64 {
        let h = self.new_ref();
        self.strings.insert(h, units.to_vec());
        h
    }

    fn raise(&mut self, class: &str, msg: &str) {
        assert!(self.pending.is_none(), "raise with an exception pending");
        self.pending = Some((class.into(), msg.into()));
    }

    /// One call of host function `i`: arguments in X0..X7, result in X0.
    fn host(&mut self, m: &mut Machine, i: usize) -> Result<(), String> {
        if !m.sp.is_multiple_of(16) {
            return Err(format!("JNI call with SP {:#x} not 16-byte aligned", m.sp));
        }
        let (name, r) = if i < ENV_FNS.len() {
            let name = ENV_FNS[i];
            if m.x[0] != ENV {
                return Err(format!("{name}: env {:#x} is not the JNIEnv", m.x[0]));
            }
            if self.pending.is_some() && !EXEMPT.contains(&name) {
                return Err(format!(
                    "{name} called with an exception pending ({:?})",
                    self.pending
                ));
            }
            self.calls.push(name);
            (name, self.env_fn(m, name)?)
        } else {
            let name = VM_FNS[i - ENV_FNS.len()];
            if m.x[0] != VM {
                return Err(format!("{name}: vm {:#x} is not the JavaVM", m.x[0]));
            }
            self.calls.push(name);
            (name, self.vm_fn(m, name)?)
        };
        // A C callee leaves junk above a narrow result (AAPCS64 does not
        // define those bits) and in every other caller-saved register.
        m.x[0] = match ret_kind(name) {
            Ret::Int => JUNK | (r & 0xffff_ffff),
            Ret::Bool => JUNK | 0xff00 | (r & 0xff),
            Ret::Ptr => r,
            Ret::Void => JUNK | 0xdead,
        };
        for (k, x) in m.x.iter_mut().enumerate().take(18).skip(1) {
            *x = JUNK + k as u64;
        }
        for (k, v) in m
            .vreg
            .iter_mut()
            .enumerate()
            .filter(|(k, _)| !(8..16).contains(k))
        {
            *v = JUNK | 0xf0 | k as u64;
        }
        Ok(())
    }

    fn env_fn(&mut self, m: &mut Machine, name: &'static str) -> Result<u64, String> {
        // `jint`/`jsize` arguments: a C callee reads only the low 32 bits.
        let int = |k: usize| m.x[k] as u32 as i32;
        Ok(match name {
            "GetStringLength" => {
                let s = m.x[1];
                let n = self
                    .strings
                    .get(&s)
                    .ok_or_else(|| format!("GetStringLength of {s:#x}, not a live string"))?
                    .len();
                match self.fault {
                    Fault::LengthThrows => {
                        self.raise("java/lang/IllegalStateException", "length");
                        0
                    }
                    Fault::LengthIs(v) => v as u32 as u64,
                    _ => n as u64,
                }
            }
            "GetStringRegion" => {
                let (s, start, len, buf) = (m.x[1], int(2), int(3), m.x[4]);
                let units = self
                    .strings
                    .get(&s)
                    .ok_or_else(|| format!("GetStringRegion of {s:#x}, not a live string"))?
                    .clone();
                if self.fault == Fault::RegionThrows
                    || start < 0
                    || len < 0
                    || start as usize + len as usize > units.len()
                {
                    self.raise("java/lang/StringIndexOutOfBoundsException", "region");
                } else {
                    let part = &units[start as usize..(start + len) as usize];
                    let bytes: Vec<u8> = part.iter().flat_map(|u| u.to_le_bytes()).collect();
                    m.mem
                        .write(buf, &bytes, false)
                        .map_err(|a| format!("GetStringRegion: buffer {a:#x} not writable"))?;
                }
                0
            }
            "NewString" => {
                let (p, len) = (m.x[1], int(2));
                if len < 0 {
                    return Err(format!("NewString with length {len}"));
                }
                let mut bytes = vec![0u8; 2 * len as usize];
                m.mem
                    .read(p, &mut bytes, mem::PROT_READ)
                    .map_err(|a| format!("NewString: buffer {a:#x} not readable"))?;
                let units: Vec<u16> = bytes
                    .chunks(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                if self.fault == Fault::NewStringOom {
                    self.raise("java/lang/OutOfMemoryError", "NewString");
                    0
                } else {
                    self.string(&units)
                }
            }
            "ExceptionCheck" => self.pending.is_some() as u64,
            "FindClass" => {
                let name = cstr(m, m.x[1])?;
                if self.fault == Fault::FindClassFails {
                    self.raise("java/lang/NoClassDefFoundError", &name);
                    0
                } else {
                    let h = self.new_ref();
                    self.classes.insert(h, name);
                    h
                }
            }
            "ThrowNew" => {
                let class = self
                    .classes
                    .get(&m.x[1])
                    .ok_or_else(|| format!("ThrowNew of {:#x}, not a class", m.x[1]))?
                    .clone();
                let msg = cstr(m, m.x[2])?;
                self.raise(&class, &msg);
                0
            }
            other => return Err(format!("the library called {other}, which it never needs")),
        })
    }

    fn vm_fn(&mut self, m: &mut Machine, name: &str) -> Result<u64, String> {
        match name {
            "GetEnv" => {
                let (penv, version) = (m.x[1], m.x[2] as u32 as i32);
                self.asked_version = Some(version);
                let (code, env) = match self.fault {
                    Fault::GetEnvVersion => (JNI_EVERSION as u32 as u64, None),
                    Fault::GetEnvNull => (JNI_OK, Some(0)),
                    _ if version as u64 > JNI_VERSION_1_6 => (JNI_EVERSION as u32 as u64, None),
                    _ => (JNI_OK, Some(ENV)),
                };
                if let Some(e) = env {
                    m.mem
                        .write(penv, &e.to_le_bytes(), false)
                        .map_err(|a| format!("GetEnv: {a:#x} not writable"))?;
                }
                Ok(code)
            }
            other => Err(format!("the library called {other}, which it never needs")),
        }
    }
}

enum Ret {
    Int,
    Bool,
    Ptr,
    Void,
}

fn ret_kind(name: &str) -> Ret {
    match name {
        "GetStringLength" | "ThrowNew" | "GetEnv" => Ret::Int,
        "ExceptionCheck" => Ret::Bool,
        "NewString" | "FindClass" => Ret::Ptr,
        _ => Ret::Void,
    }
}

fn cstr(m: &Machine, mut at: u64) -> Result<String, String> {
    let mut out = Vec::new();
    loop {
        let mut c = [0u8];
        m.mem
            .read(at, &mut c, mem::PROT_READ)
            .map_err(|a| format!("C string at unmapped {a:#x}"))?;
        if c[0] == 0 {
            return String::from_utf8(out).map_err(|e| e.to_string());
        }
        out.push(c[0]);
        at += 1;
    }
}

/// a64-sim with the library loaded and the JNI tables in place.
struct Sim {
    m: Machine,
    fns: HostFns,
    lib: SharedLib,
    jvm: Jvm,
}

impl Sim {
    fn new(file: &[u8], fault: Fault, page: u64) -> Sim {
        let mut m = Machine::new(Config::default());
        m.setup_stack(&[b"jvm"], &[], None).unwrap();
        let fns = m
            .map_host_fns(HOST_FNS, ENV_FNS.len() + VM_FNS.len())
            .unwrap();
        // The library imports nothing.
        let lib = m
            .load_so(file, LIB_BASE, page, &mut |n: &str| {
                panic!("the library imports {n}")
            })
            .unwrap();
        assert!(lib.imports.is_empty() && lib.needed.is_empty());
        for (base, table, n, off) in [
            (ENV, ENV_TABLE, ENV_FNS.len(), 0),
            (VM, VM_TABLE, VM_FNS.len(), ENV_FNS.len()),
        ] {
            assert!(m.mem.map(base, 0x1000, mem::PROT_READ | mem::PROT_WRITE));
            let mut words = vec![table];
            words.resize(0x100 / 8, 0);
            for k in 0..n {
                let name = if off == 0 { ENV_FNS[k] } else { VM_FNS[k] };
                let null = match fault {
                    Fault::NullEntry(e) => e == name,
                    Fault::GetEnvMissing => name == "GetEnv",
                    _ => false,
                } || name.starts_with("reserved");
                words.push(if null { 0 } else { fns.addr(off + k) });
            }
            let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            m.mem.write(base, &bytes, false).unwrap();
            // The tables are read-only to the library, as a JVM's are, and
            // nothing past the end of a table is mapped for it to read.
            m.mem.bound_exact(base, bytes.len() as u64);
            assert!(m.mem.protect(base, 0x1000, mem::PROT_READ));
        }
        Sim {
            m,
            fns,
            lib,
            jvm: Jvm::new(fault),
        }
    }

    /// Calls an export as the JVM would, with callee-saved junk to keep.
    fn call(&mut self, sym: &str, args: &[u64]) -> Result<u64, String> {
        let addr = self.lib.export(sym).ok_or(format!("no export {sym}"))?;
        let Sim { m, fns, jvm, .. } = self;
        for (k, x) in m.x.iter_mut().enumerate().take(29).skip(18) {
            *x = JUNK | (k as u64) << 8;
        }
        for (k, v) in m.vreg.iter_mut().enumerate().take(16).skip(8) {
            *v = JUNK | (k as u64) << 12;
        }
        let x18 = m.x[18];
        let d: Vec<u64> = m.vreg[8..16].to_vec();
        jvm.locals = 0;
        let r = m
            .call(fns, addr, args, LIMIT, &mut |m, i| jvm.host(m, i))
            .map_err(|e| match e {
                a64_sim::CallError::Stop(a64_sim::Stop::Signal { .. }) => {
                    format!("{e} (trap kind {:?})", trap_at(m))
                }
                e => e.to_string(),
            })?;
        if m.x[18] != x18 {
            return Err("x18 (platform register) changed".into());
        }
        if m.vreg[8..16] != d[..] {
            return Err("a callee-saved D8-D15 register changed".into());
        }
        Ok(r)
    }

    fn on_load(&mut self) -> Result<i32, String> {
        // `reserved` is NULL, as HotSpot and ART pass it.
        Ok(self.call("JNI_OnLoad", &[VM, 0])? as u32 as i32)
    }

    /// `Echo.echo(s)`: the result handle (0 for null).
    fn echo(&mut self, s: u64) -> Result<u64, String> {
        self.call("Java_dev_onuri_jni_Echo_echo", &[ENV, CLS, s])
    }
}

fn trap_at(m: &Machine) -> Option<&'static str> {
    let mut w = [0u8; 4];
    m.mem.read(m.pc, &mut w, mem::PROT_EXEC).ok()?;
    cg_a64::lower::trap_kind(u32::from_le_bytes(w))
}

fn so() -> Vec<u8> {
    build(ECHO).file
}

/// Echo of `units` on a fresh mock: (result, the mock afterwards).
fn echo_once(file: &[u8], units: &[u16], fault: Fault) -> (Result<u64, String>, Jvm) {
    let mut sim = Sim::new(file, fault, 16384);
    let s = sim.jvm.string(units);
    sim.jvm.calls.clear();
    let r = sim.echo(s);
    (r, sim.jvm)
}

fn iae(jvm: &Jvm, msg: &str) {
    assert_eq!(
        jvm.pending,
        Some((
            "java/lang/IllegalArgumentException".to_string(),
            msg.to_string()
        ))
    );
}

#[test]
fn library_has_the_1d_form() {
    let so = build(ECHO);
    if let Some(dir) = std::env::var_os("ONURI_SO_DUMP") {
        std::fs::write(std::path::Path::new(&dir).join(SONAME), &so.file).unwrap();
    }
    println!("{SONAME}: {} bytes", so.file.len());
    let p = so_check::check_so(&so.file, &EXPORTS, &[]);
    // No imports and nothing for the loader to relocate.
    assert!(p.relocs.is_empty(), "{:?}", p.relocs);
    assert!(p.syms[1..].iter().all(|s| s.shndx != 0));
}

#[test]
fn a5_round_trips_on_a64_sim() {
    let file = so();
    for page in [4096, 16384] {
        let mut sim = Sim::new(&file, Fault::None, page);
        assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
        assert_eq!(sim.jvm.asked_version, Some(JNI_VERSION_1_6 as i32));
        let mut cases: Vec<Vec<u16>> = A5.iter().map(|s| s.encode_utf16().collect()).collect();
        cases.extend(at_limits());
        for units in &cases {
            let s = sim.jvm.string(units);
            let r = sim.echo(s).unwrap();
            assert!(sim.jvm.pending.is_none(), "{:?}", sim.jvm.pending);
            assert_ne!(r, 0, "{units:x?}");
            assert_ne!(r, s, "a new string, not the argument");
            assert_eq!(&sim.jvm.strings[&r], units, "page {page}");
            // One local reference per call (the result), within JNI's 16.
            assert_eq!(sim.jvm.locals, 1);
        }
        let used: BTreeSet<&str> = sim.jvm.calls.iter().copied().collect();
        assert_eq!(
            used,
            BTreeSet::from([
                "GetEnv",
                "GetStringLength",
                "GetStringRegion",
                "ExceptionCheck",
                "NewString"
            ])
        );
    }
    println!("cg-a64 jni round trip: PASS on a64-sim");
}

#[test]
fn jni_on_load_runs_and_negotiates_the_version() {
    let file = so();
    let mut sim = Sim::new(&file, Fault::None, 16384);
    let loaded = |sim: &mut Sim| sim.call("Java_dev_onuri_jni_Echo_loaded", &[ENV, CLS]);
    assert_eq!(loaded(&mut sim).unwrap() & 0xff, 0, "before JNI_OnLoad");
    assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
    assert_eq!(loaded(&mut sim).unwrap() & 0xff, 1, "after JNI_OnLoad");
    // A JVM that refuses 1.6, gives no JNIEnv, or has no GetEnv: the load
    // fails with JNI_ERR, and `loaded` stays false.
    for fault in [
        Fault::GetEnvVersion,
        Fault::GetEnvNull,
        Fault::GetEnvMissing,
    ] {
        let mut sim = Sim::new(&file, fault, 16384);
        assert_eq!(sim.on_load().unwrap(), JNI_ERR, "{fault:?}");
        assert_eq!(loaded(&mut sim).unwrap() & 0xff, 0, "{fault:?}");
    }
}

#[test]
fn null_jstring_gives_null_without_a_jni_call() {
    let file = so();
    let mut sim = Sim::new(&file, Fault::None, 16384);
    assert_eq!(sim.echo(0).unwrap(), 0);
    assert!(sim.jvm.calls.is_empty() && sim.jvm.pending.is_none());
}

#[test]
fn lone_surrogates_throw_and_make_no_string() {
    let file = so();
    for units in LONE {
        let (r, jvm) = echo_once(&file, units, Fault::None);
        assert_eq!(r.unwrap(), 0, "{units:x?}");
        iae(&jvm, "onuri: lone surrogate (not text)");
        assert!(!jvm.calls.contains(&"NewString"), "{:?}", jvm.calls);
    }
}

#[test]
fn too_long_and_lying_lengths_throw_before_any_copy() {
    let file = so();
    let long = vec![0x61u16; CAP + 1];
    let (r, jvm) = echo_once(&file, &long, Fault::None);
    assert_eq!(r.unwrap(), 0);
    iae(&jvm, "onuri: string longer than 1024 UTF-16 units");
    // A length the JVM gets wrong is not trusted as a buffer size.
    for n in [i32::MAX, i32::MIN, -1, CAP as i32 + 1, 0x10000 + 5] {
        let (r, jvm) = echo_once(&file, &[0x61; 4], Fault::LengthIs(n));
        assert_eq!(r.unwrap(), 0, "{n}");
        iae(&jvm, "onuri: string longer than 1024 UTF-16 units");
        assert!(!jvm.calls.contains(&"GetStringRegion"), "{n}");
    }
    // Shorter than the string: GetStringRegion copies that prefix.
    let (r, jvm) = echo_once(&file, &[0x61, 0x62, 0x63], Fault::LengthIs(2));
    let r = r.unwrap();
    assert_eq!(jvm.strings[&r], [0x61, 0x62]);
}

#[test]
fn a_pending_exception_is_left_for_java() {
    let file = so();
    let cases = [
        (Fault::LengthThrows, "java/lang/IllegalStateException"),
        (
            Fault::RegionThrows,
            "java/lang/StringIndexOutOfBoundsException",
        ),
        (Fault::NewStringOom, "java/lang/OutOfMemoryError"),
    ];
    for (fault, class) in cases {
        let (r, jvm) = echo_once(&file, &[0xD55C, 0xAE00], fault);
        // The mock fails the test if any call but the exempt ones follows.
        assert_eq!(r.unwrap(), 0, "{fault:?}");
        assert_eq!(jvm.pending.as_ref().unwrap().0, class, "{fault:?}");
    }
    // FindClass failing while throwing: its NoClassDefFoundError is what
    // Java sees, and ThrowNew is not called.
    let (r, jvm) = echo_once(&file, &[0xD800], Fault::FindClassFails);
    assert_eq!(r.unwrap(), 0);
    assert_eq!(
        jvm.pending.as_ref().unwrap().0,
        "java/lang/NoClassDefFoundError"
    );
    assert!(!jvm.calls.contains(&"ThrowNew"));
}

#[test]
fn null_table_entries_give_null() {
    let file = so();
    for e in [
        "GetStringLength",
        "GetStringRegion",
        "ExceptionCheck",
        "NewString",
        "FindClass",
        "ThrowNew",
    ] {
        let units: &[u16] = if e == "FindClass" || e == "ThrowNew" {
            &[0xDC00]
        } else {
            &[0x41]
        };
        let (r, jvm) = echo_once(&file, units, Fault::NullEntry(e));
        assert_eq!(r.unwrap(), 0, "{e}");
        assert!(!jvm.calls.contains(&e), "{e}");
    }
}

#[test]
fn echo_tables_use_the_jni_h_slots() {
    // echo.onu's tables put each entry at that slot: counted from the
    // declarations (every field is one 8-byte word or an array of them, so
    // the C layout has no padding), and named by each line's comment.
    let slots = |tag: &str| -> HashMap<String, usize> {
        let body = ECHO
            .split(&format!("pub struct {tag} {{"))
            .nth(1)
            .unwrap()
            .split("\n}")
            .next()
            .unwrap();
        let mut at = 0;
        let mut out = HashMap::new();
        for line in body.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let (name, ty) = line.split_once(':').unwrap();
            if let Some(n) = ty.trim().strip_prefix("[u64; ") {
                at += n[..n.find(']').unwrap()].parse::<usize>().unwrap();
                continue;
            }
            assert!(line.ends_with(&format!("// {at}")), "{line}");
            out.insert(name.to_string(), at);
            at += 1;
        }
        out
    };
    let env = slots("JNINativeInterface");
    for (name, k) in [
        ("find_class", "FindClass"),
        ("throw_new", "ThrowNew"),
        ("new_string", "NewString"),
        ("get_string_length", "GetStringLength"),
        ("get_string_region", "GetStringRegion"),
        ("exception_check", "ExceptionCheck"),
    ] {
        assert_eq!(env[name], env_fn(k), "{name}");
    }
    assert_eq!(env.len(), 6);
    let vm = slots("JNIInvokeInterface");
    assert_eq!(
        vm["get_env"],
        VM_FNS.iter().position(|n| *n == "GetEnv").unwrap()
    );
}

#[test]
fn jni_table_layout_matches_the_jdk() {
    // The indices this file and echo.onu use are jni.h's. Where a JDK is
    // installed, read its jni.h and compare every entry.
    let mut dirs: Vec<std::path::PathBuf> = std::env::var_os("JAVA_HOME")
        .map(|h| vec![h.into()])
        .unwrap_or_default();
    if let Ok(rd) = std::fs::read_dir("/usr/lib/jvm") {
        dirs.extend(rd.flatten().map(|e| e.path()));
    }
    let Some(h) = dirs
        .iter()
        .map(|d| d.join("include/jni.h"))
        .find(|p| p.exists())
    else {
        eprintln!("skipped: no jni.h (set JAVA_HOME)");
        return;
    };
    let src = std::fs::read_to_string(&h).unwrap();
    let members = |tag: &str| -> Vec<String> {
        let i = src.find(&format!("struct {tag} {{")).unwrap();
        let body = &src[i..i + src[i..].find("};").unwrap()];
        let mut out = Vec::new();
        for line in body.lines() {
            let l = line.trim();
            if let Some(r) = l.strip_prefix("void *reserved") {
                out.push(format!("reserved{}", &r[..1]));
            } else if let Some(k) = l.find("(JNICALL *") {
                let r = &l[k + 10..];
                out.push(r[..r.find(')').unwrap()].to_string());
            }
        }
        out
    };
    let env = members("JNINativeInterface_");
    assert!(env.len() >= ENV_FNS.len(), "{}", h.display());
    assert_eq!(
        env[..ENV_FNS.len()],
        ENV_FNS.map(String::from),
        "{}",
        h.display()
    );
    assert_eq!(
        members("JNIInvokeInterface_")[..8],
        VM_FNS.map(String::from)
    );
}

// ---------------------------------------------------------------------------
// The static host (`jni/host.rs`): the same library and corpus as one
// AArch64 process, on a64-sim and under qemu-aarch64.

fn host_cases() -> Vec<(Vec<u16>, host::Expect)> {
    let mut cases: Vec<(Vec<u16>, host::Expect)> = A5
        .iter()
        .map(|s| (s.encode_utf16().collect(), host::Expect::Same))
        .collect();
    cases.extend(at_limits().into_iter().map(|u| (u, host::Expect::Same)));
    cases.extend(LONE.iter().map(|u| (u.to_vec(), host::Expect::Throws)));
    cases.push((vec![0x61; CAP + 1], host::Expect::Throws));
    cases
}

fn host_elf() -> (Vec<u8>, usize) {
    let so = so();
    let mut sim = Sim::new(&so, Fault::None, 16384);
    let exports = std::mem::take(&mut sim.lib.exports);
    let base = sim.lib.base;
    let cases = host_cases();
    let elf = host::build(&so, &cases, |n| exports[n] - base + host::SO_BASE);
    (elf, cases.len())
}

/// What the host must print: `JNI_OnLoad`, `loaded()`, then one byte per case.
fn host_pass(n: usize) -> String {
    format!("{}\n", "P".repeat(2 + n))
}

#[test]
fn static_host_on_a64_sim() {
    let (elf, n) = host_elf();
    let mut m = Machine::spawn(Config::default(), &elf, &[b"jni-host"], &[]).unwrap();
    let stop = m.run(LIMIT);
    let out = String::from_utf8_lossy(&m.stdout).to_string();
    assert_eq!(stop, a64_sim::Stop::Exit(0), "{out:?}");
    assert_eq!(out, host_pass(n));
    println!("cg-a64 jni static host: PASS on a64-sim");
}

/// The same host under qemu-aarch64 (ADR-0010 decision 7's fallback), when
/// asked for with `ONURI_QEMU_AARCH64=1`.
#[cfg(unix)]
#[test]
fn static_host_on_qemu() {
    use std::os::unix::fs::PermissionsExt;
    if std::env::var("ONURI_QEMU_AARCH64").as_deref() != Ok("1") {
        eprintln!("skipped: set ONURI_QEMU_AARCH64=1 to run the JNI host under qemu-aarch64");
        return;
    }
    let (elf, n) = host_elf();
    let path = std::env::temp_dir().join(format!("cg-a64-jni-host-{}", std::process::id()));
    std::fs::write(&path, &elf).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let out = std::process::Command::new("qemu-aarch64")
        .arg(&path)
        .output()
        .expect("qemu-aarch64 on PATH");
    let _ = std::fs::remove_file(&path);
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success(), "{:?} {text:?}", out.status);
    assert_eq!(text, host_pass(n));
    println!("cg-a64 jni round trip: PASS on qemu-aarch64");
}

// ---------------------------------------------------------------------------
// A real JVM (`jni/java/dev/onuri/jni/Echo.java`): `System.loadLibrary`,
// `JNI_OnLoad`, the corpus through `echo` under -Xcheck:jni. It needs an
// arm64 JVM, so it runs only with `ONURI_JNI_JVM=1` (the `a64-native` job on
// an arm64 runner). `ONURI_JNI_JAVA` and `ONURI_JNI_JAVAC` name the
// commands (default `java` and `javac`; `java` may be a wrapper that runs an
// arm64 JDK under qemu-user).

#[test]
fn jvm_round_trip() {
    if std::env::var("ONURI_JNI_JVM").as_deref() != Ok("1") {
        eprintln!("skipped: set ONURI_JNI_JVM=1 to run the JNI round trip on a real arm64 JVM");
        return;
    }
    let java = std::env::var("ONURI_JNI_JAVA").unwrap_or_else(|_| "java".into());
    let javac = std::env::var("ONURI_JNI_JAVAC").unwrap_or_else(|_| "javac".into());
    let dir = std::env::temp_dir().join(format!("cg-a64-jni-jvm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::write(dir.join("lib").join(SONAME), so()).unwrap();
    let corpus: String = host_cases()
        .iter()
        .map(|(u, e)| {
            let tag = match e {
                host::Expect::Same => "S",
                host::Expect::Throws => "T",
            };
            let hex: Vec<String> = u.iter().map(|c| format!("{c:04x}")).collect();
            format!("{tag} {}\n", hex.join(" "))
        })
        .collect();
    std::fs::write(dir.join("corpus.txt"), &corpus).unwrap();
    let src = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/jni/java/dev/onuri/jni/Echo.java"
    );
    let st = std::process::Command::new(&javac)
        .args(["-d", dir.join("classes").to_str().unwrap(), src])
        .status()
        .expect("javac");
    assert!(st.success(), "javac failed");
    let out = std::process::Command::new(&java)
        .arg("-Xcheck:jni")
        .arg(format!("-Djava.library.path={}", dir.join("lib").display()))
        .args([
            "-cp",
            dir.join("classes").to_str().unwrap(),
            "dev.onuri.jni.Echo",
        ])
        .arg(dir.join("corpus.txt"))
        .output()
        .expect("java");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
    println!("{text}");
    assert!(out.status.success(), "{:?}\n{text}", out.status);
    let n = host_cases().len();
    assert!(
        text.contains(&format!("onuri jni round trip: PASS {n} cases on ")),
        "{text}"
    );
    // CheckJNI found nothing to warn about.
    assert!(!text.contains("WARNING in native method"), "{text}");
    println!("cg-a64 jni round trip: PASS on a real JVM");
}

// ---------------------------------------------------------------------------
// ADR-0024 decision 1 at the IR level (review of #151, F2): a pointer from
// `inttoptr` to a struct, and every `field.addr`/`elem.addr` from it, is
// only stepped through and read. Hand-made IR that stores through it, hands
// it on or frees it is refused by `lower_so`.

#[test]
fn lower_so_only_reads_foreign_structs() {
    use onuri_interp::ir::{Block, Func, Inst, Lit, Op, Term, Ty};
    let src = "
#[layout(c)] pub struct Env { functions: *Table }
#[layout(c)] pub struct Table { r0: [u64; 2], n: u32 }
#[export(\"g\")] pub fn g(e: &Env) -> u32 { return unsafe { (*e.functions).n }; }
";
    let m = onuri_interp::front::compile_library(src, onuri_interp::front::Candidate::A).unwrap();
    let opts = cg_a64::lower::SoOptions {
        soname: "libx.so".into(),
        needed: vec![],
    };
    cg_a64::lower::lower_so(&m, &opts).unwrap();
    let g = m.fns.iter().position(|f| f.name == "@g").unwrap();
    let find = |want: fn(&Op) -> bool| -> String {
        m.fns[g]
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .find(|i| want(&i.op))
            .and_then(|i| i.dest.clone())
            .unwrap()
    };
    let p = find(|o| matches!(o, Op::IntToPtr(..)));
    let insts: Vec<&Inst> = m.fns[g].blocks.iter().flat_map(|b| &b.insts).collect();
    let q = insts
        .iter()
        .find(|i| matches!(&i.op, Op::FieldAddr(b, _) if *b == p))
        .and_then(|i| i.dest.clone())
        .unwrap();
    let v = insts
        .iter()
        .find(|i| matches!(&i.op, Op::Load(b) if *b == q))
        .and_then(|i| i.dest.clone())
        .unwrap();
    let inst = |dest: Option<&str>, op: Op| Inst {
        dest: dest.map(String::from),
        op,
        line: 99,
    };
    let four = inst(
        Some("%k4"),
        Op::Const(
            Ty::Int {
                signed: false,
                bits: 32,
            },
            Lit::Int(4),
        ),
    );
    // A function that takes the pointer, for the call case.
    let ptr_ty = |m: &onuri_interp::ir::Module| -> Ty {
        m.fns[g]
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .find_map(|i| match &i.op {
                Op::IntToPtr(_, t) => Some(t.clone()),
                _ => None,
            })
            .unwrap()
    };
    let cases: Vec<(&str, Vec<Inst>, Option<Term>)> = vec![
        (
            "store",
            vec![inst(None, Op::Store(q.clone(), v.clone()))],
            None,
        ),
        (
            "atomic.load",
            vec![inst(Some("%a"), Op::AtomicLoad(q.clone()))],
            None,
        ),
        (
            "copy.bytes",
            vec![
                four.clone(),
                inst(None, Op::CopyBytes(q.clone(), q.clone(), "%k4".into())),
            ],
            None,
        ),
        ("heap.free", vec![inst(None, Op::HeapFree(p.clone()))], None),
        (
            "a call argument",
            vec![inst(None, Op::Call("@sink".into(), vec![p.clone()]))],
            None,
        ),
        (
            "a return or a block argument",
            vec![],
            Some(Term::Ret(Some(q.clone()))),
        ),
    ];
    for (what, extra, term) in cases {
        let mut bad = m.clone();
        let pt = ptr_ty(&bad);
        bad.fns.push(Func {
            name: "@sink".into(),
            params: vec![("%x".into(), pt)],
            ret: Ty::Unit,
            attrs: Default::default(),
            blocks: vec![Block {
                label: "entry".into(),
                params: vec![("%x".into(), ptr_ty(&m))],
                insts: vec![],
                term: Term::Ret(None),
                term_line: 1,
            }],
            line: 1,
        });
        let f = &mut bad.fns[g];
        // UI-thread only, so the thread rule (which refuses `heap.free` in any-thread
        // code first) does not answer for this check.
        f.attrs.ui_thread = true;
        // At the end of the block that loads the field, where every value is defined.
        let bi = f
            .blocks
            .iter()
            .position(|b| {
                b.insts
                    .iter()
                    .any(|i| i.dest.as_deref() == Some(v.as_str()))
            })
            .unwrap();
        f.blocks[bi].insts.extend(extra);
        if let Some(t) = term {
            f.blocks[bi].term = t;
        }
        let e = cg_a64::lower::lower_so(&bad, &opts).unwrap_err();
        assert!(
            e.contains("foreign C memory") && e.contains(what),
            "{what}: {e}"
        );
    }
}
