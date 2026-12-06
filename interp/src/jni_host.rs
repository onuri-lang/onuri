//! `host.jni`: a JVM for the interpreter (RFC-0011 section 8, core step 4; ADR-0034).
//!
//! The program is a C library with `#[export(jni = …)]` natives (`front::compile_library`).
//! The host plays the JVM that loads it: [`Machine::jni_on_load`] calls the generated
//! `JNI_OnLoad(vm, NULL)`, which finds the `JNIEnv` with `GetEnv`, checks the classes and binds
//! each native with `RegisterNatives`; [`Machine::call_native`] then calls a native through the
//! code address it registered, as a Java call of the method would.
//!
//! **Tables.** A `JNIEnv*` and the `JavaVM*` are foreign addresses ([`Jvm::env_of`], [`VM`]). Each
//! holds one word, the address of its function table ([`ENV_TABLE`], [`VM_TABLE`]), laid out as
//! jni.h's `JNINativeInterface_` and `JNIInvokeInterface_` (`front::jni::ENV_FNS`, `VM_FNS`):
//! every slot is the address of a host function ([`HOST_FNS`]), so the program reaches them the
//! way a native library does, by `(*env.functions).f` (a plain `load` at a foreign address,
//! [`Host::foreign_load`]) and `call_indirect` ([`Host::foreign_call`]). A slot the model does
//! not provide is still a function: calling it is an error that names it.
//!
//! **What the host checks.** Everything a JVM leaves undefined and CheckJNI aborts on is an
//! error here, so a program that runs clean made no such call:
//!
//! - **The `JNIEnv`.** Every call passes the `JNIEnv*` of the current thread, at the address
//!   the JVM gave. A copy (`let e = *env;`), a forged one and another thread's are errors.
//!   Each attach gives a new address, so the `JNIEnv*` of an earlier attach of the same thread
//!   is stale: a call through it and a read of its table word are errors.
//! - **Local references** live in frames. A native call and an attached thread get a frame
//!   with JNI's 16 guaranteed entries; `PushLocalFrame(n)` and `EnsureLocalCapacity(n)` give
//!   more. A local made past the capacity is an error (`local reference table overflow`); a
//!   reference used after its frame was popped, after `DeleteLocalRef`, on another thread or
//!   after its native returned is an error that says which. Reference values are never used
//!   again, so a stale one is always recognised.
//! - **Pending exceptions** are per thread. A call with one pending is an error
//!   (`jni_exception_pending`) unless JNI allows it ([`EXEMPT`]).
//! - **Threads.** A thread is a Java thread (always attached) or a native one, attached by
//!   `AttachCurrentThread` and detached by `DetachCurrentThread`; `GetEnv` on a detached
//!   thread gives `JNI_EDETACHED`, and for anything but a JNI version constant the JVM has
//!   ([`version_supported`]) `JNI_EVERSION`; both write NULL. The interpreter runs one thread
//!   at a time; the driver chooses it with [`Jvm::set_thread`].
//! - **Class lookup.** `FindClass` inside a native call or a load finds every class of the
//!   model by name (the glue checks the loader of what it gets). With no Java frame (a thread
//!   the program attached) it resolves through the system class loader: on HotSpot the
//!   application loader ([`APP`], which delegates to [`PLATFORM`] and the boot loader, so a
//!   class of another loader such as [`APP2`] is not found); on ART a loader that sees the
//!   boot classes only, so no app class is found (`NoClassDefFoundError`).
//! - **Types.** A reference passed where a class, a string, an array of one kind or a
//!   `Throwable` is needed must be one; a buffer must hold the element type the function
//!   copies (`jchar` is `u16`) and be large enough; names are strict Modified UTF-8.
//! - **Buffers.** A copy of `n` elements through a pointer (`GetStringRegion`, `NewString`,
//!   `Get<P>ArrayRegion`, `Set<P>ArrayRegion`), a C string and the records of
//!   `RegisterNatives` stay inside the buffer the pointer names (`Args::room`): at most the
//!   array length of the pointer's type (`&mut [u16; 4]`: 4), and at most what lies between
//!   the pointed element and the end of the innermost array of the allocation it is an
//!   element of ([`Memory::extent`]; one element for a pointer to a lone value or a struct
//!   field). What is **not** bounded: a pointer to element `i` of an array of `N` that the
//!   program means as a shorter range (a view `a[i..j]` passed as its data pointer) may be
//!   copied through up to the array's end, `N - i` elements; the length of a view is not part
//!   of the pointer.
//! - **Results.** As a C callee, the host leaves junk above every `jint` and `jboolean` result.
//!
//! The Java side ([`Model`]) is the one `cg-a64/tests/jni_roundtrip.rs` models for the native
//! library on `a64-sim`: classes with loaders, superclasses and declared methods, HotSpot's
//! and ART's class loaders, `RegisterNatives` as HotSpot does it.

use std::collections::{BTreeMap, HashMap};

use crate::Diag;
use crate::front::jni::{ENV_FNS, VM_FNS};
use crate::interp::{Ext, Host, Loc, Machine, Memory, Outcome, Val, code_addr, slots};
use crate::ir::Ty;

/// The first `JNIEnv` the JVM gives (thread 0's); every later one (a new thread, a new attach
/// of a native thread) is [`ENV_STRIDE`] above the one before. One word: [`ENV_TABLE`].
pub const ENV_BASE: u64 = 0x5000_0000;
pub const ENV_STRIDE: u64 = 0x1000;
/// `JNINativeInterface_`: one word per entry of `ENV_FNS`.
pub const ENV_TABLE: u64 = 0x5800_0000;
/// The `JavaVM`: one word, [`VM_TABLE`].
pub const VM: u64 = 0x5100_0000;
/// `JNIInvokeInterface_`: one word per entry of `VM_FNS`.
pub const VM_TABLE: u64 = 0x5100_0100;
/// Host function `k` (an index into `ENV_FNS`, then `VM_FNS`) is at `HOST_FNS + 16 * k`.
pub const HOST_FNS: u64 = 0x6000_0000;
/// The longest primitive array the model allocates; `New<P>Array` past it raises
/// `OutOfMemoryError`.
pub const MAX_ARRAY: usize = 1 << 20;
/// What a C callee leaves above a narrow result.
const JUNK: u64 = 0x5a5a_a5a5_0000_0000;

pub const JNI_OK: i32 = 0;
pub const JNI_ERR: i32 = -1;
pub const JNI_EDETACHED: i32 = -2;
pub const JNI_EVERSION: i32 = -3;
pub const JNI_VERSION_1_6: i32 = 0x0001_0006;
/// The JNI version constants of jni.h (1.1, 1.2, 1.4, 1.6, 1.8, 9, 10, 19, 20, 21).
pub const JNI_VERSIONS: [i32; 10] = [
    0x0001_0001,
    0x0001_0002,
    0x0001_0004,
    0x0001_0006,
    0x0001_0008,
    0x0009_0000,
    0x000a_0000,
    0x0013_0000,
    0x0014_0000,
    0x0015_0000,
];

/// Whether a JVM whose newest JNI version is `max` grants `version` in `GetEnv`: only a
/// version constant of jni.h, and none above its own. Any other value (0, 7, `0x10003`, a
/// negative number) is `JNI_EVERSION`, as in a JVM.
pub fn version_supported(version: i32, max: i32) -> bool {
    JNI_VERSIONS.contains(&version) && version <= max
}

/// Loaders: 0 is the boot loader (`null` in Java).
pub const APP: u32 = 1;
pub const APP2: u32 = 2;
pub const PLATFORM: u32 = 3;
/// ART's `java.lang.BootClassLoader` instance.
pub const ART_BOOT: u32 = 4;

/// JNI functions that may be called with an exception pending: the list of the JNI
/// specification (chapter 2, "Exception Handling"), of which RFC-0011 section 4.7 names the
/// ones `std::jni` uses. CheckJNI aborts on any other. The `Release…` functions,
/// `DeleteWeakGlobalRef` and `MonitorExit` are on the list although the model does not
/// provide them: calling one names it as not provided, with or without an exception.
pub const EXEMPT: [&str; 22] = [
    "ExceptionCheck",
    "ExceptionOccurred",
    "ExceptionClear",
    "ExceptionDescribe",
    "DeleteLocalRef",
    "DeleteGlobalRef",
    "DeleteWeakGlobalRef",
    "PushLocalFrame",
    "PopLocalFrame",
    "MonitorExit",
    "ReleaseStringChars",
    "ReleaseStringUTFChars",
    "ReleaseStringCritical",
    "ReleasePrimitiveArrayCritical",
    "ReleaseBooleanArrayElements",
    "ReleaseByteArrayElements",
    "ReleaseCharArrayElements",
    "ReleaseShortArrayElements",
    "ReleaseIntArrayElements",
    "ReleaseLongArrayElements",
    "ReleaseFloatArrayElements",
    "ReleaseDoubleArrayElements",
];

/// The primitive array kinds: descriptor letter, JNI name part, element bits, signed, float.
const KINDS: [(char, &str, u8, bool, bool); 8] = [
    ('Z', "Boolean", 8, false, false),
    ('B', "Byte", 8, true, false),
    ('C', "Char", 16, false, false),
    ('S', "Short", 16, true, false),
    ('I', "Int", 32, true, false),
    ('J', "Long", 64, true, false),
    ('F', "Float", 32, false, true),
    ('D', "Double", 64, false, true),
];

/// A Java object.
#[derive(Clone, Debug, PartialEq)]
pub enum Obj {
    Class(String),
    Loader(u32),
    Str(Vec<u16>),
    /// A reflected method: its declaring class.
    Method(String),
    /// Class and message.
    Throwable(String, String),
    /// A primitive array: its kind (`'I'` for `int[]`) and elements as bits.
    Array(char, Vec<u64>),
    /// An instance of a class without behaviour here (`java/lang/Integer`).
    Other(String),
}

/// A Java class of the model.
#[derive(Clone, Debug)]
pub struct JClass {
    pub name: String,
    /// 0: the boot loader.
    pub loader: u32,
    pub sup: Option<String>,
    /// (name, descriptor, static, native).
    pub methods: Vec<(String, String, bool, bool)>,
}

/// The Java side: its classes and which VM it is.
#[derive(Clone, Debug)]
pub struct Model {
    /// ART: no `ClassLoader.getPlatformClassLoader()`, and `java.lang.BootClassLoader`.
    pub art: bool,
    pub classes: Vec<JClass>,
}

impl Model {
    /// HotSpot with the `java.lang` classes the generated glue and `std::jni` name.
    pub fn hotspot() -> Model {
        let mut classes: Vec<JClass> = [
            ("java/lang/Object", None),
            ("java/lang/Class", Some("java/lang/Object")),
            ("java/lang/String", Some("java/lang/Object")),
            ("java/lang/Integer", Some("java/lang/Object")),
            ("java/lang/ClassLoader", Some("java/lang/Object")),
            ("java/lang/reflect/Method", Some("java/lang/Object")),
            ("java/lang/Throwable", Some("java/lang/Object")),
            ("java/lang/Error", Some("java/lang/Throwable")),
            ("java/lang/Exception", Some("java/lang/Throwable")),
            ("java/lang/RuntimeException", Some("java/lang/Exception")),
            (
                "java/lang/IllegalArgumentException",
                Some("java/lang/RuntimeException"),
            ),
            (
                "java/lang/IllegalStateException",
                Some("java/lang/RuntimeException"),
            ),
            (
                "java/lang/IndexOutOfBoundsException",
                Some("java/lang/RuntimeException"),
            ),
            (
                "java/lang/StringIndexOutOfBoundsException",
                Some("java/lang/IndexOutOfBoundsException"),
            ),
            (
                "java/lang/ArrayIndexOutOfBoundsException",
                Some("java/lang/IndexOutOfBoundsException"),
            ),
            (
                "java/lang/NegativeArraySizeException",
                Some("java/lang/RuntimeException"),
            ),
            ("java/lang/NoSuchMethodError", Some("java/lang/Error")),
            ("java/lang/NoClassDefFoundError", Some("java/lang/Error")),
            ("java/lang/OutOfMemoryError", Some("java/lang/Error")),
        ]
        .iter()
        .map(|(n, s)| JClass {
            name: n.to_string(),
            loader: 0,
            sup: s.map(String::from),
            methods: vec![],
        })
        .collect();
        for (c, ..) in KINDS {
            classes.push(JClass {
                name: format!("[{c}"),
                loader: 0,
                sup: Some("java/lang/Object".into()),
                methods: vec![],
            });
        }
        Model {
            art: false,
            classes,
        }
    }

    /// ART: [`Model::hotspot`]'s classes, no platform loader, `java.lang.BootClassLoader`.
    pub fn art() -> Model {
        let mut m = Model::hotspot();
        m.art = true;
        m.classes.push(JClass {
            name: "java/lang/BootClassLoader".into(),
            loader: 0,
            sup: Some("java/lang/ClassLoader".into()),
            methods: vec![],
        });
        m
    }

    /// Adds an app class (loader [`APP`]) with `methods`: (name, descriptor, static, native).
    pub fn with_class(mut self, name: &str, methods: &[(&str, &str, bool, bool)]) -> Model {
        self.classes.push(app_class(name, methods));
        self
    }

    /// HotSpot with the app classes a library's natives need: each `jni =` target declared as
    /// a native method of its class, static or not as the receiver says.
    pub fn for_source(src: &str) -> Result<Model, Diag> {
        let mut m = Model::hotspot();
        for n in crate::front::jni::natives_of(src)? {
            let k = match m.classes.iter().position(|c| c.name == n.class) {
                Some(k) => k,
                None => {
                    m.classes.push(app_class(&n.class, &[]));
                    m.classes.len() - 1
                }
            };
            m.classes[k]
                .methods
                .push((n.method, n.desc, n.is_static, true));
        }
        Ok(m)
    }

    pub fn class(&self, n: &str) -> Option<&JClass> {
        self.classes.iter().find(|c| c.name == n)
    }

    pub fn class_mut(&mut self, n: &str) -> &mut JClass {
        self.classes
            .iter_mut()
            .find(|c| c.name == n)
            .expect("a class of the model")
    }

    pub fn is_subclass(&self, c: &str, of: &str) -> bool {
        let mut at = Some(c.to_string());
        while let Some(n) = at {
            if n == of {
                return true;
            }
            at = self.class(&n).and_then(|k| k.sup.clone());
        }
        false
    }

    /// HotSpot's `lookup_method`: the class, then its superclasses. The declaring class and
    /// whether the method is static and native.
    pub fn lookup(&self, c: &str, name: &str, desc: &str) -> Option<(String, bool, bool)> {
        let mut at = Some(c.to_string());
        while let Some(n) = at {
            let k = self.class(&n)?;
            if let Some((_, _, st, nat)) = k.methods.iter().find(|m| m.0 == name && m.1 == desc) {
                return Some((n.clone(), *st, *nat));
            }
            at = k.sup.clone();
        }
        None
    }
}

/// An app class (loader [`APP`], superclass `Object`).
pub fn app_class(name: &str, methods: &[(&str, &str, bool, bool)]) -> JClass {
    JClass {
        name: name.into(),
        loader: APP,
        sup: Some("java/lang/Object".into()),
        methods: methods
            .iter()
            .map(|(n, d, s, nat)| (n.to_string(), d.to_string(), *s, *nat))
            .collect(),
    }
}

/// What the JVM does wrong on purpose.
#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// This slot of the `JNIEnv` table is NULL.
    NullEntry(&'static str),
    /// The `nth` call (0-based) of this JNI function raises `class` and returns its failure
    /// value (0, NULL or `JNI_ERR`) without doing anything else.
    Throws {
        name: &'static str,
        nth: usize,
        class: &'static str,
    },
    /// `GetStringLength` returns this instead of the length.
    LengthIs(i32),
    /// `GetEnv` returns `JNI_OK` and writes NULL.
    GetEnvNull,
    /// The `GetEnv` slot is NULL.
    GetEnvMissing,
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    /// A local of `thread`, in the frame with this serial number.
    Local {
        thread: usize,
        frame: u64,
    },
    Global,
}

#[derive(Clone, Debug)]
struct Ref {
    obj: usize,
    kind: Kind,
    /// Why the reference is no longer valid.
    dead: Option<&'static str>,
}

#[derive(Clone, Debug)]
struct Frame {
    serial: u64,
    capacity: usize,
    live: usize,
    /// The frame of a native call or of an attach, which `PopLocalFrame` never pops.
    base: bool,
}

/// A thread of the model.
#[derive(Clone, Debug, Default)]
pub struct Thread {
    /// A Java thread is always attached and is never detached by native code.
    pub java: bool,
    pub attached: bool,
    /// Its `JNIEnv*` while it is attached (0 otherwise): a new address at every attach.
    env: u64,
    frames: Vec<Frame>,
    /// The pending exception (an object).
    pending: Option<usize>,
    /// Native calls running on it.
    depth: usize,
}

/// A method id: (declaring class, name, descriptor, static).
type Mid = (String, String, String, bool);

/// The JVM's state.
pub struct Jvm {
    pub model: Model,
    pub faults: Vec<Fault>,
    objs: Vec<Obj>,
    class_objs: HashMap<String, usize>,
    loader_objs: HashMap<u32, usize>,
    refs: HashMap<u64, Ref>,
    next_ref: u64,
    next_frame: u64,
    mids: Vec<Mid>,
    /// The thread each `JNIEnv` address was given to, in the order given: number `k` is at
    /// `ENV_BASE + ENV_STRIDE * k`. It is live while it is its thread's [`Thread::env`].
    envs: Vec<usize>,
    pub threads: Vec<Thread>,
    pub current: usize,
    /// Every JNI function called, in order.
    pub calls: Vec<&'static str>,
    /// Bound natives: (declaring class, name, descriptor) -> code address.
    pub natives: BTreeMap<(String, String, String), u64>,
    /// Each `RegisterNatives` call: (class, [(name, descriptor)]).
    pub register_calls: Vec<(String, Vec<(String, String)>)>,
    /// Each `UnregisterNatives` call's class.
    pub unregistered: Vec<String>,
    /// What `GetEnv` was asked for.
    pub asked_version: Option<i32>,
    /// The highest JNI version `GetEnv` grants.
    pub max_version: i32,
    /// The most local references live at once in one frame, over the run.
    pub max_locals: usize,
    /// Locals still live in the frame of the last native call or load when it returned (the
    /// JVM frees them; RFC-0011 section 8, core step 6: none after `#[jni_on_load]`).
    pub locals_at_return: usize,
}

/// A Modified UTF-8 C string as text (JNI specification, "Modified UTF-8 Strings"), strictly:
/// no 4-byte form, no truncated or overlong sequence, no stray continuation byte
/// (RFC-0011 section 4.12, B5-3).
pub fn from_mutf8(b: &[u8]) -> Result<String, String> {
    let bad = || format!("not Modified UTF-8: {b:x?}");
    let cont = |k: usize| {
        b.get(k)
            .filter(|c| **c & 0xC0 == 0x80)
            .map(|c| *c as u32 & 0x3F)
    };
    let mut units = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as u32;
        let (u, w) = if c != 0 && c < 0x80 {
            (c, 1)
        } else if c & 0xE0 == 0xC0 {
            let u = ((c & 0x1F) << 6) | cont(i + 1).ok_or_else(bad)?;
            if u < 0x80 && u != 0 {
                return Err(bad());
            }
            (u, 2)
        } else if c & 0xF0 == 0xE0 {
            let u = ((c & 0x0F) << 12)
                | (cont(i + 1).ok_or_else(bad)? << 6)
                | cont(i + 2).ok_or_else(bad)?;
            if u < 0x800 {
                return Err(bad());
            }
            (u, 3)
        } else {
            return Err(bad());
        };
        units.push(u as u16);
        i += w;
    }
    String::from_utf16(&units).map_err(|_| bad())
}

/// The arguments of one host call.
struct Args<'a> {
    name: &'static str,
    v: &'a [Val],
    mem: &'a mut Memory,
}

impl Args<'_> {
    fn count(&self, n: usize) -> Result<(), String> {
        if self.v.len() == n {
            Ok(())
        } else {
            Err(format!(
                "{} takes {n} argument(s) in C, called with {}: the table entry's type is wrong",
                self.name,
                self.v.len()
            ))
        }
    }

    /// Argument `k` as a register: an integer, a `bool` or a foreign address.
    fn word(&self, k: usize) -> Result<u64, String> {
        match self.v.get(k) {
            Some(Val::Int { v, .. }) => Ok(*v),
            Some(Val::Bool(b)) => Ok(*b as u64),
            Some(Val::Ptr {
                loc: Loc::Mmio(a), ..
            }) => Ok(*a),
            other => Err(format!(
                "{}: argument {k} is {other:?}, not a reference, an integer or a foreign pointer",
                self.name
            )),
        }
    }

    /// A `jint` or `jsize` argument: a C callee reads the low 32 bits.
    fn int(&self, k: usize) -> Result<i32, String> {
        Ok(self.word(k)? as u32 as i32)
    }

    /// Argument `k` as a pointer into the program's memory.
    fn ptr(&self, k: usize) -> Result<&Val, String> {
        match self.v.get(k) {
            Some(
                p @ Val::Ptr {
                    loc: Loc::Obj { .. },
                    ..
                },
            ) => Ok(p),
            other => Err(format!(
                "{}: argument {k} is {other:?}, not a pointer to the program's memory",
                self.name
            )),
        }
    }

    /// Whether argument `k` is NULL (the word 0, not a pointer into the program's memory).
    fn null(&self, k: usize) -> bool {
        matches!(self.v.get(k), Some(Val::Int { v: 0, .. }))
    }

    /// The most values of `es` slots each that a copy through `p` may touch: the array length
    /// of the pointer's type and what the allocation holds from the pointed element to the
    /// end of the innermost array it is an element of ([`Memory::extent`]), whichever is
    /// less. `None`: neither is known (the memory object's end is then the only bound).
    fn room(&self, p: &Val, es: u64) -> Option<u64> {
        let by_type = match p {
            Val::Ptr { pointee, .. } => match &**pointee {
                Ty::Array(e, n) => Some(n * slots(e) / es),
                _ => None,
            },
            _ => None,
        };
        match (by_type, self.mem.extent(p, es)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// A copy of `n` elements through the buffer argument `k` stays inside the buffer.
    fn fits(&self, k: usize, n: usize, verb: &str) -> Result<(), String> {
        match self.room(self.ptr(k)?, 1) {
            Some(m) if n as u64 > m => Err(format!(
                "{}: {verb} {n} element(s) through a buffer of {m}: element {m} is outside the buffer",
                self.name
            )),
            _ => Ok(()),
        }
    }

    /// The NUL-terminated bytes `p` points at, without the NUL.
    fn cstr_at(&self, p: &Val) -> Result<Vec<u8>, String> {
        let room = self.room(p, 1);
        let mut out = Vec::new();
        loop {
            if room.is_some_and(|m| out.len() as u64 >= m) {
                return Err(format!(
                    "{}: a C string is not NUL-terminated inside its buffer ({} bytes)",
                    self.name,
                    out.len()
                ));
            }
            match self.mem.read(p, out.len() as u64) {
                Ok(Val::Int { v: 0, bits: 8, .. }) => return Ok(out),
                Ok(Val::Int { v, bits: 8, .. }) => out.push(v as u8),
                Ok(other) => {
                    return Err(format!("{}: a C string holds {other:?}", self.name));
                }
                Err(e) => {
                    return Err(format!(
                        "{}: a C string is not NUL-terminated inside its buffer ({e})",
                        self.name
                    ));
                }
            }
        }
    }

    fn cstr(&self, k: usize) -> Result<Vec<u8>, String> {
        self.cstr_at(self.ptr(k)?)
    }

    /// A name argument: strict Modified UTF-8.
    fn text(&self, k: usize) -> Result<String, String> {
        from_mutf8(&self.cstr(k)?).map_err(|e| format!("{}: {e}", self.name))
    }

    /// The element type of the buffer argument `k` must be the one the function copies.
    fn elem(&self, k: usize, bits: u8, signed: bool, float: bool) -> Result<Ty, String> {
        let Val::Ptr { pointee, .. } = self.ptr(k)? else {
            unreachable!()
        };
        let e = match &**pointee {
            Ty::Array(e, _) => (**e).clone(),
            t => t.clone(),
        };
        let ok = match &e {
            Ty::Int { signed: s, bits: b } => !float && *b == bits && (*s == signed || bits == 8),
            Ty::Float { bits: b } => float && *b == bits,
            _ => false,
        };
        if ok {
            Ok(e)
        } else {
            Err(format!(
                "{}: the buffer holds {}, not the {bits}-bit {} the function copies",
                self.name,
                crate::ir::print::ty(&e),
                if float {
                    "float"
                } else if signed {
                    "signed integer"
                } else {
                    "unsigned integer"
                }
            ))
        }
    }

    /// `n` elements of the buffer argument `k`, as bits.
    fn read_buf(&self, k: usize, n: usize) -> Result<Vec<u64>, String> {
        self.fits(k, n, "reads")?;
        let p = self.ptr(k)?;
        (0..n)
            .map(|i| match self.mem.read(p, i as u64) {
                Ok(Val::Int { v, .. }) => Ok(v),
                Ok(Val::Float { v, bits: 32 }) => Ok((v as f32).to_bits() as u64),
                Ok(Val::Float { v, .. }) => Ok(v.to_bits()),
                Ok(other) => Err(format!("{}: the buffer holds {other:?}", self.name)),
                Err(e) => Err(format!(
                    "{}: reads element {i} of {n} outside the buffer ({e})",
                    self.name
                )),
            })
            .collect()
    }

    /// Writes `vals` (bits) as elements of type `t` to the buffer argument `k`.
    fn write_buf(&mut self, k: usize, t: &Ty, vals: &[u64]) -> Result<(), String> {
        self.fits(k, vals.len(), "writes")?;
        let p = self.ptr(k)?.clone();
        for (i, v) in vals.iter().enumerate() {
            let val = match t {
                Ty::Int { signed, bits } => Val::Int {
                    v: if *bits == 64 {
                        *v
                    } else {
                        *v & ((1u64 << bits) - 1)
                    },
                    signed: *signed,
                    bits: *bits,
                },
                Ty::Float { bits: 32 } => Val::Float {
                    v: f32::from_bits(*v as u32) as f64,
                    bits: 32,
                },
                _ => Val::Float {
                    v: f64::from_bits(*v),
                    bits: 64,
                },
            };
            self.mem.write(&p, i as u64, val).map_err(|e| {
                format!(
                    "{}: writes element {i} of {} outside the buffer ({e})",
                    self.name,
                    vals.len()
                )
            })?;
        }
        Ok(())
    }

    /// Writes one pointer-sized word through the out-parameter `k` (`JNIEnv **`).
    fn write_word(&mut self, k: usize, v: u64) -> Result<(), String> {
        let t = self.elem(k, 64, false, false).map_err(|_| {
            format!(
                "{}: argument {k} does not point at a 64-bit word",
                self.name
            )
        })?;
        self.write_buf(k, &t, &[v])
    }
}

impl Jvm {
    /// A JVM with one Java thread (thread 0, current), no native bound.
    pub fn new(model: Model) -> Jvm {
        let mut j = Jvm {
            model,
            faults: Vec::new(),
            objs: Vec::new(),
            class_objs: HashMap::new(),
            loader_objs: HashMap::new(),
            refs: HashMap::new(),
            next_ref: 0x7700_0000,
            next_frame: 0,
            mids: Vec::new(),
            envs: Vec::new(),
            threads: Vec::new(),
            current: 0,
            calls: Vec::new(),
            natives: BTreeMap::new(),
            register_calls: Vec::new(),
            unregistered: Vec::new(),
            asked_version: None,
            max_version: JNI_VERSION_1_6,
            max_locals: 0,
            locals_at_return: 0,
        };
        j.new_thread(true);
        j
    }

    /// A new thread: a Java thread (attached), or a native one (detached until
    /// `AttachCurrentThread`). Its index.
    pub fn new_thread(&mut self, java: bool) -> usize {
        self.threads.push(Thread {
            java,
            attached: java,
            ..Thread::default()
        });
        let t = self.threads.len() - 1;
        if java {
            self.new_env(t).expect("a JNIEnv address for a Java thread");
        }
        t
    }

    /// Gives thread `t` a `JNIEnv` at an address no thread had before.
    fn new_env(&mut self, t: usize) -> Result<u64, String> {
        let e = ENV_BASE + ENV_STRIDE * self.envs.len() as u64;
        if e >= ENV_TABLE {
            return Err("the model has no JNIEnv address left (too many attaches)".into());
        }
        self.envs.push(t);
        self.threads[t].env = e;
        Ok(e)
    }

    /// The `JNIEnv*` of thread `t`: 0 while it is not attached.
    pub fn env_of(&self, t: usize) -> u64 {
        self.threads[t].env
    }

    /// The thread the JVM gave the `JNIEnv` address `e` to, and whether it is still that
    /// thread's `JNIEnv` (not after a detach).
    fn env_owner(&self, e: u64) -> Option<(usize, bool)> {
        if e < ENV_BASE || !(e - ENV_BASE).is_multiple_of(ENV_STRIDE) {
            return None;
        }
        let t = *self.envs.get(((e - ENV_BASE) / ENV_STRIDE) as usize)?;
        Some((t, self.threads[t].env == e))
    }

    /// Makes thread `t` the one that runs.
    pub fn set_thread(&mut self, t: usize) {
        assert!(t < self.threads.len(), "no thread {t}");
        self.current = t;
    }

    fn th(&mut self) -> &mut Thread {
        &mut self.threads[self.current]
    }

    fn push_frame(&mut self, capacity: usize, base: bool) {
        self.next_frame += 1;
        let serial = self.next_frame;
        self.th().frames.push(Frame {
            serial,
            capacity,
            live: 0,
            base,
        });
    }

    /// Pops the top frame of the current thread: its locals die. How many were live.
    fn pop_frame(&mut self, why: &'static str) -> usize {
        let t = self.current;
        let f = self.threads[t].frames.pop().expect("a frame to pop");
        for r in self.refs.values_mut() {
            if r.dead.is_none()
                && r.kind
                    == (Kind::Local {
                        thread: t,
                        frame: f.serial,
                    })
            {
                r.dead = Some(why);
            }
        }
        f.live
    }

    fn intern(&mut self, o: Obj) -> usize {
        match &o {
            Obj::Class(n) => {
                if let Some(k) = self.class_objs.get(n) {
                    return *k;
                }
                self.class_objs.insert(n.clone(), self.objs.len());
            }
            Obj::Loader(l) => {
                if let Some(k) = self.loader_objs.get(l) {
                    return *k;
                }
                self.loader_objs.insert(*l, self.objs.len());
            }
            _ => {}
        }
        self.objs.push(o);
        self.objs.len() - 1
    }

    /// A new local reference to object `obj` in the current thread's top frame.
    fn local_to(&mut self, obj: usize, what: &str) -> Result<u64, String> {
        let t = self.current;
        let Some(f) = self.threads[t].frames.last_mut() else {
            return Err(format!(
                "{what}: thread {t} has no local frame (it is not inside a native call or an attach)"
            ));
        };
        if f.live >= f.capacity {
            return Err(format!(
                "{what}: local reference table overflow: the frame holds {} references and JNI guarantees room only for the capacity it has ({}); use `PushLocalFrame` or `EnsureLocalCapacity`",
                f.live, f.capacity
            ));
        }
        f.live += 1;
        let (serial, live) = (f.serial, f.live);
        self.max_locals = self.max_locals.max(live);
        self.next_ref += 0x10;
        self.refs.insert(
            self.next_ref,
            Ref {
                obj,
                kind: Kind::Local {
                    thread: t,
                    frame: serial,
                },
                dead: None,
            },
        );
        Ok(self.next_ref)
    }

    /// A new local reference to a new (or interned) object, for the driver and the model.
    pub fn local(&mut self, o: Obj) -> Result<u64, String> {
        let k = self.intern(o);
        self.local_to(k, "the JVM")
    }

    /// A new global reference to `o`, as Java code that keeps an object would hold it.
    pub fn global(&mut self, o: Obj) -> u64 {
        let obj = self.intern(o);
        self.next_ref += 0x10;
        self.refs.insert(
            self.next_ref,
            Ref {
                obj,
                kind: Kind::Global,
                dead: None,
            },
        );
        self.next_ref
    }

    /// The object index a live reference of the current thread refers to.
    fn deref(&self, h: u64, what: &str) -> Result<usize, String> {
        if h == 0 {
            return Err(format!("{what}: a null reference"));
        }
        let Some(r) = self.refs.get(&h) else {
            return Err(format!(
                "{what}: {h:#x} is not a reference the JVM made (forged)"
            ));
        };
        if let Some(why) = r.dead {
            return Err(format!("{what}: stale reference {h:#x}: {why}"));
        }
        if let Kind::Local { thread, .. } = r.kind
            && thread != self.current
        {
            return Err(format!(
                "{what}: local reference {h:#x} of thread {thread} used on thread {}",
                self.current
            ));
        }
        Ok(r.obj)
    }

    /// The object a live reference refers to (an error names what is wrong with it).
    pub fn obj(&self, h: u64, what: &str) -> Result<Obj, String> {
        Ok(self.objs[self.deref(h, what)?].clone())
    }

    fn class_name(&self, h: u64, what: &str) -> Result<String, String> {
        match self.obj(h, what)? {
            Obj::Class(n) => Ok(n),
            o => Err(format!("{what}: {o:?} is not a class")),
        }
    }

    /// The run-time class of an object.
    pub fn class_of(o: &Obj) -> String {
        match o {
            Obj::Class(_) => "java/lang/Class".to_string(),
            Obj::Loader(k) if *k == ART_BOOT => "java/lang/BootClassLoader".into(),
            Obj::Loader(_) => "java/lang/ClassLoader".into(),
            Obj::Str(_) => "java/lang/String".into(),
            Obj::Method(_) => "java/lang/reflect/Method".into(),
            Obj::Array(k, _) => format!("[{k}"),
            Obj::Throwable(t, _) | Obj::Other(t) => t.clone(),
        }
    }

    pub fn instance_of(&self, o: &Obj, c: &str) -> bool {
        self.model.is_subclass(&Jvm::class_of(o), c)
    }

    fn raise(&mut self, class: &str, msg: &str) {
        let o = self.intern(Obj::Throwable(class.into(), msg.into()));
        self.th().pending = Some(o);
    }

    /// The current thread's pending exception: (class, message).
    pub fn pending(&self) -> Option<(String, String)> {
        match self.threads[self.current].pending.map(|k| &self.objs[k]) {
            Some(Obj::Throwable(c, m)) => Some((c.clone(), m.clone())),
            _ => None,
        }
    }

    /// Clears the current thread's pending exception, as the Java caller that catches it does.
    pub fn clear_pending(&mut self) {
        self.th().pending = None;
    }

    /// Raises an exception on the current thread, as a Java callback would leave one.
    pub fn set_pending(&mut self, class: &str, msg: &str) {
        self.raise(class, msg);
    }

    pub fn global_count(&self) -> usize {
        self.refs
            .values()
            .filter(|r| r.kind == Kind::Global && r.dead.is_none())
            .count()
    }

    /// Live local references of the current thread.
    pub fn local_count(&self) -> usize {
        self.threads[self.current]
            .frames
            .iter()
            .map(|f| f.live)
            .sum()
    }

    /// The code address bound to a native method.
    pub fn native(&self, class: &str, name: &str, desc: &str) -> Option<u64> {
        self.natives
            .get(&(class.to_string(), name.to_string(), desc.to_string()))
            .copied()
    }

    fn mid(&mut self, mid: Mid) -> u64 {
        self.mids.push(mid);
        0x6600_0000 + 0x10 * self.mids.len() as u64
    }

    fn mid_of(&self, h: u64) -> Result<Mid, String> {
        let k = (h.wrapping_sub(0x6600_0000) / 0x10) as usize;
        if h < 0x6600_0010 || !h.is_multiple_of(0x10) || k > self.mids.len() {
            return Err(format!("{h:#x} is not a method id"));
        }
        Ok(self.mids[k - 1].clone())
    }

    fn method_id(&mut self, a: &Args, st: bool) -> Result<u64, String> {
        let (c, name, desc) = (self.class_name(a.word(1)?, a.name)?, a.text(2)?, a.text(3)?);
        if st
            && c == "java/lang/ClassLoader"
            && name == "getPlatformClassLoader"
            && !self.model.art
            && desc == "()Ljava/lang/ClassLoader;"
        {
            return Ok(self.mid((c, name, desc, true)));
        }
        let known = matches!(
            (c.as_str(), name.as_str(), desc.as_str(), st),
            (
                "java/lang/Class",
                "getClassLoader",
                "()Ljava/lang/ClassLoader;",
                false
            ) | (
                "java/lang/reflect/Method",
                "getDeclaringClass",
                "()Ljava/lang/Class;",
                false
            )
        );
        if known {
            return Ok(self.mid((c, name, desc, st)));
        }
        match self.model.lookup(&c, &name, &desc) {
            Some((decl, s, _)) if s == st => Ok(self.mid((decl, name, desc, st))),
            _ => {
                self.raise("java/lang/NoSuchMethodError", &name);
                Ok(0)
            }
        }
    }

    /// An array reference of kind `kind`.
    fn array(&self, h: u64, kind: char, what: &str) -> Result<usize, String> {
        let k = self.deref(h, what)?;
        match &self.objs[k] {
            Obj::Array(c, _) if *c == kind => Ok(k),
            o => Err(format!(
                "{what}: {} is not a `{}[]`",
                Jvm::class_of(o),
                kind_name(kind).to_lowercase()
            )),
        }
    }

    /// One call of host function `i` by the current thread.
    fn host_call(&mut self, i: usize, v: &[Val], mem: &mut Memory) -> Result<u64, String> {
        let t = self.current;
        if i >= ENV_FNS.len() {
            let name = VM_FNS[i - ENV_FNS.len()];
            let a = Args { name, v, mem };
            if a.word(0).ok() != Some(VM) {
                return Err(format!("{name}: {:?} is not the JavaVM", v.first()));
            }
            self.calls.push(name);
            let r = self.vm_fn(a)?;
            return Ok(JUNK | (r as u32 as u64));
        }
        let name = ENV_FNS[i];
        let e = match v.first() {
            Some(Val::Ptr {
                loc: Loc::Mmio(e), ..
            })
            | Some(Val::Int { v: e, .. }) => *e,
            Some(Val::Ptr {
                loc: Loc::Obj { .. },
                ..
            }) => {
                return Err(format!(
                    "{name}: the JNIEnv argument points into the program's memory: a copy or a forged `Env`, not the JNIEnv the JVM gave this thread"
                ));
            }
            other => {
                return Err(format!("{name}: {other:?} is not the JNIEnv"));
            }
        };
        match self.env_owner(e) {
            Some((o, false)) => {
                return Err(format!(
                    "{name}: stale JNIEnv {e:#x}: thread {o} detached after the JVM gave it (a JNIEnv is valid from its attach to its detach)"
                ));
            }
            Some((o, true)) if o != t => {
                return Err(format!(
                    "{name}: the JNIEnv of thread {o} used on thread {t}"
                ));
            }
            Some(_) => {}
            None => {
                return Err(format!("{name}: {:?} is not the JNIEnv", v.first()));
            }
        }
        if !self.threads[t].attached {
            return Err(format!("{name}: thread {t} is not attached to the JVM"));
        }
        if self.threads[t].pending.is_some() && !EXEMPT.contains(&name) {
            return Err(format!(
                "jni_exception_pending: {name} called with an exception pending ({})",
                self.pending().map(|p| p.0).unwrap_or_default()
            ));
        }
        self.calls.push(name);
        let nth = self.calls.iter().filter(|c| **c == name).count() - 1;
        let ret = ret_kind(name);
        if let Some(class) = self.faults.iter().find_map(|f| match f {
            Fault::Throws {
                name: n,
                nth: k,
                class,
            } if *n == name && *k == nth => Some(*class),
            _ => None,
        }) {
            self.raise(class, "fault");
            return Ok(match ret {
                Ret::Int => JUNK | (JNI_ERR as u32 as u64),
                _ => 0,
            });
        }
        let r = self.env_fn(Args { name, v, mem })?;
        // A C callee leaves junk above a narrow result (AAPCS64 does not define those bits).
        Ok(match ret {
            Ret::Int => JUNK | (r & 0xffff_ffff),
            Ret::Bool => JUNK | 0xff00 | (r & 0xff),
            Ret::Ptr => r,
            Ret::Void => JUNK | 0xdead,
        })
    }

    fn env_fn(&mut self, mut a: Args) -> Result<u64, String> {
        let name = a.name;
        // The primitive-array families: `New<P>Array`, `Get<P>ArrayRegion`, `Set<P>ArrayRegion`.
        for (c, p, bits, signed, float) in KINDS {
            if name == format!("New{p}Array") {
                a.count(2)?;
                let len = a.int(1)?;
                if len < 0 {
                    return Err(format!("{name} with length {len}"));
                }
                // The model's heap: a larger array fails as an allocation does in a JVM.
                if len as usize > MAX_ARRAY {
                    self.raise("java/lang/OutOfMemoryError", "Java heap space");
                    return Ok(0);
                }
                let k = self.intern(Obj::Array(c, vec![0; len as usize]));
                return self.local_to(k, name);
            }
            let get = name == format!("Get{p}ArrayRegion");
            if get || name == format!("Set{p}ArrayRegion") {
                a.count(5)?;
                let arr = self.array(a.word(1)?, c, name)?;
                let (start, len) = (a.int(2)?, a.int(3)?);
                let Obj::Array(_, vals) = &self.objs[arr] else {
                    unreachable!()
                };
                if start < 0 || len < 0 || start as usize + len as usize > vals.len() {
                    self.raise("java/lang/ArrayIndexOutOfBoundsException", "region");
                    return Ok(0);
                }
                let (s, n) = (start as usize, len as usize);
                let t = a.elem(4, bits, signed, float)?;
                if get {
                    let part = vals[s..s + n].to_vec();
                    a.write_buf(4, &t, &part)?;
                } else {
                    let part = a.read_buf(4, n)?;
                    let Obj::Array(_, vals) = &mut self.objs[arr] else {
                        unreachable!()
                    };
                    vals[s..s + n].copy_from_slice(&part);
                }
                return Ok(0);
            }
        }
        Ok(match name {
            "GetVersion" => {
                a.count(1)?;
                self.max_version as u32 as u64
            }
            "GetStringLength" => {
                a.count(2)?;
                let Obj::Str(units) = self.obj(a.word(1)?, name)? else {
                    return Err("GetStringLength of a non-string".into());
                };
                match self.faults.iter().find_map(|f| match f {
                    Fault::LengthIs(v) => Some(*v),
                    _ => None,
                }) {
                    Some(v) => v as u32 as u64,
                    None => units.len() as u64,
                }
            }
            "GetStringRegion" => {
                a.count(5)?;
                let (start, len) = (a.int(2)?, a.int(3)?);
                let Obj::Str(units) = self.obj(a.word(1)?, name)? else {
                    return Err("GetStringRegion of a non-string".into());
                };
                if start < 0 || len < 0 || start as usize + len as usize > units.len() {
                    self.raise("java/lang/StringIndexOutOfBoundsException", "region");
                } else {
                    let t = a.elem(4, 16, false, false)?;
                    let part: Vec<u64> = units[start as usize..(start + len) as usize]
                        .iter()
                        .map(|u| *u as u64)
                        .collect();
                    a.write_buf(4, &t, &part)?;
                }
                0
            }
            "NewString" => {
                a.count(3)?;
                let len = a.int(2)?;
                if len < 0 {
                    return Err(format!("NewString with length {len}"));
                }
                // JNI: the characters may be NULL, and then the length must be 0.
                let units: Vec<u16> = if a.null(1) {
                    if len != 0 {
                        return Err(format!("NewString: a NULL buffer with length {len}"));
                    }
                    Vec::new()
                } else {
                    a.elem(1, 16, false, false)?;
                    a.read_buf(1, len as usize)?
                        .iter()
                        .map(|u| *u as u16)
                        .collect()
                };
                let k = self.intern(Obj::Str(units));
                self.local_to(k, name)?
            }
            "GetArrayLength" => {
                a.count(2)?;
                match self.obj(a.word(1)?, name)? {
                    Obj::Array(_, v) => v.len() as u64,
                    o => return Err(format!("GetArrayLength of {}", Jvm::class_of(&o))),
                }
            }
            "ExceptionCheck" => {
                a.count(1)?;
                self.th().pending.is_some() as u64
            }
            "ExceptionOccurred" => {
                a.count(1)?;
                match self.th().pending {
                    Some(o) => self.local_to(o, name)?,
                    None => 0,
                }
            }
            "ExceptionDescribe" => {
                a.count(1)?;
                0
            }
            "ExceptionClear" => {
                a.count(1)?;
                self.th().pending = None;
                0
            }
            "FatalError" => {
                a.count(2)?;
                return Err(format!(
                    "FatalError: {}",
                    String::from_utf8_lossy(&a.cstr(1)?)
                ));
            }
            "Throw" => {
                a.count(2)?;
                let k = self.deref(a.word(1)?, name)?;
                if !matches!(self.objs[k], Obj::Throwable(..)) {
                    return Err(format!("Throw of {:?}", self.objs[k]));
                }
                self.th().pending = Some(k);
                0
            }
            "FindClass" => {
                a.count(2)?;
                let n = a.text(1)?;
                // With a Java frame (a native call, a load) the model finds a class by name.
                // Without one the lookup goes through the system class loader: HotSpot's
                // application loader, which delegates to the platform and boot loaders; on
                // ART a loader that sees the boot classes only (RFC-0011 section 4.12).
                let (framed, art) = (self.threads[self.current].depth > 0, self.model.art);
                let seen = self.model.class(&n).is_some_and(|c| {
                    framed || c.loader == 0 || (!art && matches!(c.loader, APP | PLATFORM))
                });
                if !seen {
                    self.raise("java/lang/NoClassDefFoundError", &n);
                    0
                } else {
                    let k = self.intern(Obj::Class(n));
                    self.local_to(k, name)?
                }
            }
            "ThrowNew" => {
                a.count(3)?;
                let class = self.class_name(a.word(1)?, name)?;
                if !self.model.is_subclass(&class, "java/lang/Throwable") {
                    return Err(format!("ThrowNew of {class}, not a Throwable"));
                }
                // JNI: the message may be NULL (a throwable without one; "" in the model).
                let msg = if a.null(2) { String::new() } else { a.text(2)? };
                self.raise(&class, &msg);
                0
            }
            "GetSuperclass" => {
                a.count(2)?;
                let c = self.class_name(a.word(1)?, name)?;
                match self.model.class(&c).and_then(|k| k.sup.clone()) {
                    Some(s) => {
                        let k = self.intern(Obj::Class(s));
                        self.local_to(k, name)?
                    }
                    None => 0,
                }
            }
            "IsAssignableFrom" => {
                a.count(3)?;
                let (x, y) = (
                    self.class_name(a.word(1)?, name)?,
                    self.class_name(a.word(2)?, name)?,
                );
                self.model.is_subclass(&x, &y) as u64
            }
            "GetObjectClass" => {
                a.count(2)?;
                let c = Jvm::class_of(&self.obj(a.word(1)?, name)?);
                let k = self.intern(Obj::Class(c));
                self.local_to(k, name)?
            }
            "GetMethodID" => {
                a.count(4)?;
                self.method_id(&a, false)?
            }
            "GetStaticMethodID" => {
                a.count(4)?;
                self.method_id(&a, true)?
            }
            "CallObjectMethodA" => {
                a.count(4)?;
                let (o, mid) = (self.obj(a.word(1)?, name)?, self.mid_of(a.word(2)?)?);
                match (o, mid.1.as_str()) {
                    (Obj::Class(c), "getClassLoader") => {
                        match self.model.class(&c).map_or(0, |k| k.loader) {
                            0 => 0,
                            l => {
                                let k = self.intern(Obj::Loader(l));
                                self.local_to(k, name)?
                            }
                        }
                    }
                    (Obj::Method(c), "getDeclaringClass") => {
                        let k = self.intern(Obj::Class(c));
                        self.local_to(k, name)?
                    }
                    (o, f) => return Err(format!("CallObjectMethodA {f} on {o:?}")),
                }
            }
            "CallStaticObjectMethodA" => {
                a.count(4)?;
                self.class_name(a.word(1)?, name)?;
                let mid = self.mid_of(a.word(2)?)?;
                if mid.1 != "getPlatformClassLoader" || self.model.art {
                    return Err(format!("CallStaticObjectMethodA {mid:?}"));
                }
                let k = self.intern(Obj::Loader(PLATFORM));
                self.local_to(k, name)?
            }
            "ToReflectedMethod" => {
                a.count(4)?;
                self.class_name(a.word(1)?, name)?;
                let mid = self.mid_of(a.word(2)?)?;
                if (a.word(3)? & 0xff != 0) != mid.3 {
                    return Err(format!("ToReflectedMethod: isStatic is wrong for {mid:?}"));
                }
                // A new object each time, as `java.lang.reflect.Method` is.
                self.objs.push(Obj::Method(mid.0));
                self.local_to(self.objs.len() - 1, name)?
            }
            "IsSameObject" => {
                a.count(3)?;
                let one = |j: &Jvm, h: u64| -> Result<Option<usize>, String> {
                    if h == 0 {
                        Ok(None)
                    } else {
                        j.deref(h, name).map(Some)
                    }
                };
                (one(self, a.word(1)?)? == one(self, a.word(2)?)?) as u64
            }
            "IsInstanceOf" => {
                a.count(3)?;
                let c = self.class_name(a.word(2)?, name)?;
                match a.word(1)? {
                    // JNI: a NULL object can be cast to any class.
                    0 => 1,
                    h => self.instance_of(&self.obj(h, name)?, &c) as u64,
                }
            }
            "NewGlobalRef" => {
                a.count(2)?;
                match a.word(1)? {
                    0 => 0,
                    h => {
                        let obj = self.deref(h, name)?;
                        self.next_ref += 0x10;
                        self.refs.insert(
                            self.next_ref,
                            Ref {
                                obj,
                                kind: Kind::Global,
                                dead: None,
                            },
                        );
                        self.next_ref
                    }
                }
            }
            "NewLocalRef" => {
                a.count(2)?;
                match a.word(1)? {
                    0 => 0,
                    h => {
                        let obj = self.deref(h, name)?;
                        self.local_to(obj, name)?
                    }
                }
            }
            "DeleteGlobalRef" | "DeleteLocalRef" => {
                a.count(2)?;
                let h = a.word(1)?;
                if h == 0 {
                    return Ok(0);
                }
                let global = name == "DeleteGlobalRef";
                self.deref(h, name)?;
                let r = self.refs.get_mut(&h).expect("checked");
                match &r.kind {
                    Kind::Global if global => r.dead = Some("deleted by DeleteGlobalRef"),
                    Kind::Local { thread, frame } if !global => {
                        let (thread, frame) = (*thread, *frame);
                        r.dead = Some("deleted by DeleteLocalRef");
                        if let Some(f) = self.threads[thread]
                            .frames
                            .iter_mut()
                            .find(|f| f.serial == frame)
                        {
                            f.live -= 1;
                        }
                    }
                    _ => {
                        return Err(format!(
                            "{name} of {h:#x}, which is a {} reference",
                            if global { "local" } else { "global" }
                        ));
                    }
                }
                0
            }
            "GetObjectRefType" => {
                a.count(2)?;
                match self.refs.get(&a.word(1)?) {
                    Some(Ref { dead: Some(_), .. }) | None => 0,
                    Some(Ref {
                        kind: Kind::Local { .. },
                        ..
                    }) => 1,
                    Some(_) => 2,
                }
            }
            "EnsureLocalCapacity" => {
                a.count(2)?;
                let n = a.int(1)?;
                if n < 0 {
                    return Err(format!("EnsureLocalCapacity({n})"));
                }
                let Some(f) = self.th().frames.last_mut() else {
                    return Err("EnsureLocalCapacity on a thread with no local frame".into());
                };
                f.capacity = f.capacity.max(f.live + n as usize);
                0
            }
            "PushLocalFrame" => {
                a.count(2)?;
                let n = a.int(1)?;
                if n < 0 {
                    return Err(format!("PushLocalFrame({n})"));
                }
                if self.th().frames.is_empty() {
                    return Err("PushLocalFrame on a thread with no local frame".into());
                }
                self.push_frame(n as usize, false);
                0
            }
            "PopLocalFrame" => {
                a.count(2)?;
                let res = match a.word(1)? {
                    0 => None,
                    h => Some(self.deref(h, name)?),
                };
                match self.th().frames.last() {
                    Some(f) if !f.base => {}
                    _ => {
                        return Err(
                            "PopLocalFrame without a frame `PushLocalFrame` pushed: it would pop the frame of the native call".into(),
                        );
                    }
                }
                self.pop_frame("its local frame was popped (PopLocalFrame)");
                match res {
                    Some(o) => self.local_to(o, name)?,
                    None => 0,
                }
            }
            "RegisterNatives" => {
                a.count(4)?;
                let c = self.class_name(a.word(1)?, name)?;
                let n = a.int(3)?;
                if n < 1 {
                    return Err(format!("RegisterNatives with {n} methods"));
                }
                let rec = a.ptr(2)?.clone();
                if let Some(m) = a.room(&rec, 3)
                    && n as u64 > m
                {
                    return Err(format!(
                        "RegisterNatives: reads {n} record(s) through an array of {m}: record {m} is outside the buffer"
                    ));
                }
                let mut list = Vec::new();
                let mut bound = Vec::new();
                for i in 0..n as u64 {
                    let field = |j: u64| {
                        a.mem.read(&rec, 3 * i + j).map_err(|e| {
                            format!("RegisterNatives: record {i} is not readable ({e})")
                        })
                    };
                    let mname = from_mutf8(&a.cstr_at(&field(0)?)?)?;
                    let desc = from_mutf8(&a.cstr_at(&field(1)?)?)?;
                    let f = match field(2)? {
                        Val::Int { v, .. } if v != 0 => v,
                        other => {
                            return Err(format!("RegisterNatives with fnPtr {other:?}"));
                        }
                    };
                    list.push((mname.clone(), desc.clone()));
                    bound.push((mname, desc, f));
                }
                self.register_calls.push((c.clone(), list));
                for (mname, desc, f) in bound {
                    match self.model.lookup(&c, &mname, &desc) {
                        Some((decl, _, true)) => {
                            self.natives.insert((decl, mname, desc), f);
                        }
                        _ => {
                            self.raise("java/lang/NoSuchMethodError", &mname);
                            return Ok(JNI_ERR as u32 as u64);
                        }
                    }
                }
                0
            }
            "UnregisterNatives" => {
                a.count(2)?;
                let c = self.class_name(a.word(1)?, name)?;
                self.natives.retain(|(k, _, _), _| *k != c);
                self.unregistered.push(c);
                0
            }
            "GetJavaVM" => {
                a.count(2)?;
                a.write_word(1, VM)?;
                0
            }
            other => {
                return Err(format!(
                    "the program called {other}, which host.jni does not provide"
                ));
            }
        })
    }

    fn vm_fn(&mut self, mut a: Args) -> Result<i32, String> {
        let t = self.current;
        match a.name {
            "GetEnv" => {
                a.count(3)?;
                let version = a.int(2)?;
                self.asked_version = Some(version);
                if !self.threads[t].attached {
                    a.write_word(1, 0)?;
                    return Ok(JNI_EDETACHED);
                }
                // The JNI specification: NULL in `*penv` with either failure.
                if !version_supported(version, self.max_version) {
                    a.write_word(1, 0)?;
                    return Ok(JNI_EVERSION);
                }
                let e = if self.faults.contains(&Fault::GetEnvNull) {
                    0
                } else {
                    self.env_of(t)
                };
                a.write_word(1, e)?;
                Ok(JNI_OK)
            }
            "AttachCurrentThread" | "AttachCurrentThreadAsDaemon" => {
                a.count(3)?;
                if !self.threads[t].attached {
                    self.new_env(t)?;
                    self.threads[t].attached = true;
                    self.push_frame(16, true);
                }
                a.write_word(1, self.env_of(t))?;
                Ok(JNI_OK)
            }
            "DetachCurrentThread" => {
                a.count(1)?;
                let th = &self.threads[t];
                if th.java || th.depth > 0 {
                    return Err(format!(
                        "DetachCurrentThread on thread {t}, which is running Java code (a Java thread, or inside a native call)"
                    ));
                }
                if !th.attached {
                    return Ok(JNI_EDETACHED);
                }
                while !self.threads[t].frames.is_empty() {
                    self.pop_frame("its thread was detached (DetachCurrentThread)");
                }
                self.threads[t].attached = false;
                self.threads[t].env = 0;
                self.threads[t].pending = None;
                Ok(JNI_OK)
            }
            other => Err(format!(
                "the program called {other}, which host.jni does not provide"
            )),
        }
    }
}

fn kind_name(c: char) -> &'static str {
    KINDS.iter().find(|k| k.0 == c).map_or("?", |k| k.1)
}

enum Ret {
    Int,
    Bool,
    Ptr,
    Void,
}

fn ret_kind(name: &str) -> Ret {
    match name {
        "GetVersion"
        | "GetStringLength"
        | "GetArrayLength"
        | "ThrowNew"
        | "Throw"
        | "EnsureLocalCapacity"
        | "PushLocalFrame"
        | "RegisterNatives"
        | "UnregisterNatives"
        | "GetJavaVM"
        | "GetObjectRefType" => Ret::Int,
        "ExceptionCheck" | "IsSameObject" | "IsInstanceOf" | "IsAssignableFrom" => Ret::Bool,
        "NewString"
        | "FindClass"
        | "GetSuperclass"
        | "GetObjectClass"
        | "GetMethodID"
        | "GetStaticMethodID"
        | "CallObjectMethodA"
        | "CallStaticObjectMethodA"
        | "ToReflectedMethod"
        | "NewGlobalRef"
        | "NewLocalRef"
        | "PopLocalFrame"
        | "ExceptionOccurred" => Ret::Ptr,
        n if n.starts_with("New") && n.ends_with("Array") => Ret::Ptr,
        _ => Ret::Void,
    }
}

/// The interpreter host of a JNI library: the JVM, and nothing else (a JNI library's C
/// imports come with `#[import(…)]`, RFC-0011 core step 3's other half).
pub struct JniHost {
    pub jvm: Jvm,
}

impl JniHost {
    pub fn new(model: Model) -> JniHost {
        JniHost {
            jvm: Jvm::new(model),
        }
    }
}

fn word(v: u64) -> Val {
    Val::Int {
        v,
        signed: false,
        bits: 64,
    }
}

impl Host for JniHost {
    fn call(&mut self, name: &str, _args: &[Val], _mem: &mut Memory) -> Result<Ext, String> {
        Err(format!(
            "unknown extern `{name}`: host.jni provides JNI only"
        ))
    }
    fn mmio_read(&mut self, _addr: u64, _bits: u8) -> u64 {
        0
    }
    fn mmio_write(&mut self, _addr: u64, _value: u64) {}

    fn foreign_load(&mut self, addr: u64, ty: &Ty) -> Option<Result<Val, String>> {
        let j = &self.jvm;
        let v = if addr == VM {
            VM_TABLE
        } else if let Some((t, live)) = j.env_owner(addr) {
            if !live {
                return Some(Err(format!(
                    "read at {addr:#x}: a stale JNIEnv: thread {t} detached after the JVM gave it (a JNIEnv is valid from its attach to its detach)"
                )));
            }
            ENV_TABLE
        } else if (ENV_TABLE..ENV_TABLE + 8 * ENV_FNS.len() as u64).contains(&addr)
            && addr.is_multiple_of(8)
        {
            let k = ((addr - ENV_TABLE) / 8) as usize;
            if j.faults.contains(&Fault::NullEntry(ENV_FNS[k])) {
                0
            } else {
                HOST_FNS + 16 * k as u64
            }
        } else if (VM_TABLE..VM_TABLE + 8 * VM_FNS.len() as u64).contains(&addr)
            && addr.is_multiple_of(8)
        {
            let k = ((addr - VM_TABLE) / 8) as usize;
            if VM_FNS[k] == "GetEnv" && j.faults.contains(&Fault::GetEnvMissing) {
                0
            } else {
                HOST_FNS + 16 * (ENV_FNS.len() + k) as u64
            }
        } else {
            return Some(Err(format!(
                "read at {addr:#x}, which is no JNIEnv, JavaVM or JNI table entry (a null or forged pointer)"
            )));
        };
        Some(match ty {
            Ty::FnPtr(_)
            | Ty::Int {
                signed: false,
                bits: 64,
            } => Ok(word(v)),
            t => Err(format!(
                "read of a {} at {addr:#x}: a JNI table holds pointer-sized words",
                crate::ir::print::ty(t)
            )),
        })
    }

    fn foreign_call(
        &mut self,
        addr: u64,
        args: &[Val],
        mem: &mut Memory,
    ) -> Option<Result<u64, String>> {
        let n = (ENV_FNS.len() + VM_FNS.len()) as u64;
        if !(HOST_FNS..HOST_FNS + 16 * n).contains(&addr) || !addr.is_multiple_of(16) {
            return None;
        }
        Some(
            self.jvm
                .host_call(((addr - HOST_FNS) / 16) as usize, args, mem),
        )
    }
}

/// A Java value passed to or returned by a native.
#[derive(Clone, Debug, PartialEq)]
pub enum JVal {
    /// `void` (a result only).
    V,
    /// A `jboolean` as the byte the caller passes: 0 or 1 from Java, anything from an attack.
    Z(u8),
    B(i8),
    C(u16),
    S(i16),
    I(i32),
    J(i64),
    F(f32),
    D(f64),
    /// An object, or `null`. As an argument the JVM makes the local reference.
    L(Option<Obj>),
    /// A reference value passed as it is (an attack: stale, forged, of another thread).
    Ref(u64),
}

fn trap(code: &'static str, msg: String) -> Diag {
    Diag::new("trap", 0, format!("{code}: {msg}")).with("trap", code)
}

fn host_err(msg: String) -> Diag {
    Diag::new("runtime", 0, msg)
}

/// A trap of `std::jni` (IR `trap N`, `front::jni::TRAPS`) by its rule name, as the hosts'
/// own traps are named (`boundary_bool`).
fn named_trap(d: Diag) -> Diag {
    let code = d
        .extra
        .iter()
        .find(|(k, _)| *k == "code")
        .and_then(|(_, v)| v.parse::<u32>().ok());
    match code.and_then(crate::front::jni::trap_name) {
        Some(name) if d.kind == "trap" => {
            let line = d.line;
            let mut n = Diag::new(
                "trap",
                line,
                format!("{name}: std::jni stopped the program"),
            )
            .with("trap", name);
            n.extra.extend(d.extra);
            n
        }
        _ => d,
    }
}

/// The Java types of a method descriptor's parameters and its result, one string each.
fn split_desc(desc: &str) -> Option<(Vec<String>, String)> {
    let (args, ret) = desc.strip_prefix('(')?.split_once(')')?;
    let mut out = Vec::new();
    let b: Vec<char> = args.chars().collect();
    let mut i = 0;
    while i < b.len() {
        let s = i;
        while b[i] == '[' {
            i += 1;
        }
        if b[i] == 'L' {
            while b[i] != ';' {
                i += 1;
            }
        }
        i += 1;
        out.push(b[s..i].iter().collect());
    }
    Some((out, ret.to_string()))
}

/// The class a descriptor type names (`Ljava/lang/String;` or `[I`).
fn desc_class(d: &str) -> &str {
    d.strip_prefix('L')
        .and_then(|x| x.strip_suffix(';'))
        .unwrap_or(d)
}

impl Machine<'_, JniHost> {
    /// The foreign address `at` as the pointer parameter `k` of the function at `addr`.
    fn foreign_ptr(&self, addr: u64, sym: &str, k: usize, at: u64) -> Result<Val, Diag> {
        let f = self.fn_at(addr).ok_or_else(|| {
            host_err(format!("{sym}: {addr:#x} is not a function of the library"))
        })?;
        match f.params.get(k).map(|p| &p.1) {
            Some(Ty::Ptr { pointee, .. }) => Ok(Val::Ptr {
                loc: Loc::Mmio(at),
                volatile: false,
                pointee: std::sync::Arc::new((**pointee).clone()),
                tag: 0,
            }),
            other => Err(host_err(format!(
                "{sym}: parameter {k} is {other:?}, not a pointer"
            ))),
        }
    }

    /// `System.loadLibrary` on the current thread: calls the library's `JNI_OnLoad(vm, NULL)`
    /// inside a local frame and returns its result. A pending exception stays for the caller
    /// ([`Jvm::pending`]).
    pub fn jni_on_load(&mut self) -> Result<i32, Diag> {
        let m = self.module();
        let k = m
            .fns
            .iter()
            .position(|f| f.attrs.export.as_deref() == Some("JNI_OnLoad"))
            .ok_or_else(|| host_err("the library exports no `JNI_OnLoad`".into()))?;
        let addr = code_addr(k);
        let vm = self.foreign_ptr(addr, "JNI_OnLoad", 0, VM)?;
        let r = self.in_native(|m| m.call_at(addr, vec![vm, word(0)]))?;
        match r {
            Outcome::Returned(Val::Int { v, .. }) => Ok(v as u32 as i32),
            other => Err(host_err(format!("JNI_OnLoad ended with {other:?}"))),
        }
    }

    /// Calls the C export `sym` on the current thread with these registers, as the process's
    /// own C code would (the start routine of a thread it made): no native frame is pushed, so
    /// the thread has local references only once it is attached. A pointer parameter gets the
    /// register as a foreign address.
    pub fn call_c(&mut self, sym: &str, raw: &[u64]) -> Result<u64, Diag> {
        let m = self.module();
        let k = m
            .fns
            .iter()
            .position(|f| f.attrs.export.as_deref() == Some(sym))
            .ok_or_else(|| host_err(format!("the library exports no `{sym}`")))?;
        let f = &m.fns[k];
        if f.params.len() != raw.len() {
            return Err(host_err(format!(
                "`{sym}` takes {} argument(s), got {}",
                f.params.len(),
                raw.len()
            )));
        }
        let mut vals = Vec::new();
        for ((_, t), r) in f.params.iter().zip(raw) {
            vals.push(match t {
                Ty::Int { signed, bits } => Val::Int {
                    v: if *bits == 64 {
                        *r
                    } else {
                        *r & ((1u64 << bits) - 1)
                    },
                    signed: *signed,
                    bits: *bits,
                },
                Ty::Ptr { pointee, .. } => Val::Ptr {
                    loc: Loc::Mmio(*r),
                    volatile: false,
                    pointee: std::sync::Arc::new((**pointee).clone()),
                    tag: 0,
                },
                t => return Err(host_err(format!("`{sym}`: a parameter of type {t:?}"))),
            });
        }
        match self.call_at(code_addr(k), vals).map_err(named_trap)? {
            Outcome::Returned(Val::Int { v, .. }) => Ok(v),
            Outcome::Returned(_) => Ok(0),
            Outcome::Halted => Err(host_err(format!("`{sym}` halted"))),
        }
    }

    /// Runs `f` as a native call on the current thread: a local frame with JNI's 16 entries
    /// around it, which must be the top frame again when `f` returns.
    fn in_native<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, Diag>) -> Result<T, Diag> {
        let t = self.host.jvm.current;
        if !self.host.jvm.threads[t].java {
            return Err(host_err(format!(
                "thread {t} is not a Java thread: only Java code calls a native or loads a library"
            )));
        }
        self.host.jvm.push_frame(16, true);
        self.host.jvm.threads[t].depth += 1;
        let depth = self.host.jvm.threads[t].frames.len();
        let r = f(self);
        let j = &mut self.host.jvm;
        j.current = t;
        let extra = j.threads[t].frames.len().saturating_sub(depth);
        while j.threads[t].frames.len() > depth {
            j.pop_frame("its native call returned");
        }
        j.locals_at_return = j.pop_frame("its native call returned");
        j.threads[t].depth -= 1;
        let r = r.map_err(named_trap)?;
        if extra > 0 {
            return Err(host_err(format!(
                "the native returned with {extra} local frame(s) pushed and not popped"
            )));
        }
        Ok(r)
    }

    /// A Java call of the native method `class.name` with descriptor `desc` on the current
    /// thread: `recv` is `this` (`None` for a static method, whose receiver is the class).
    /// The result is checked as CheckJNI checks it: an object must be a live reference of
    /// this thread and of the descriptor's class. A pending exception stays for the caller
    /// ([`Jvm::pending`]); Java then ignores the result.
    pub fn call_native(
        &mut self,
        class: &str,
        name: &str,
        desc: &str,
        recv: Option<Obj>,
        args: &[JVal],
    ) -> Result<JVal, Diag> {
        let Some(addr) = self.host.jvm.native(class, name, desc) else {
            return Err(host_err(format!(
                "UnsatisfiedLinkError: {class}.{name}{desc} is not bound"
            )));
        };
        let (ptys, rty) = split_desc(desc)
            .ok_or_else(|| host_err(format!("`{desc}` is not a method descriptor")))?;
        let f = self.fn_at(addr).ok_or_else(|| {
            host_err(format!(
                "{name}: {addr:#x} is not a function of the library"
            ))
        })?;
        if f.params.len() != 2 + args.len() || ptys.len() != args.len() {
            return Err(host_err(format!(
                "{name}{desc}: called with {} argument(s); the bound function takes {}",
                args.len(),
                f.params.len().saturating_sub(2)
            )));
        }
        let params: Vec<Ty> = f.params.iter().map(|p| p.1.clone()).collect();
        let env = self.foreign_ptr(addr, name, 0, self.host.jvm.env_of(self.host.jvm.current))?;
        let class = class.to_string();
        let args = args.to_vec();
        let name_s = name.to_string();
        self.in_native(move |m| {
            let j = &mut m.host.jvm;
            let recv = match recv {
                Some(o) => o,
                None => Obj::Class(class),
            };
            let mut vals = vec![env, word(j.local(recv).map_err(host_err)?)];
            for (k, a) in args.iter().enumerate() {
                let raw: u64 = match a {
                    JVal::V => return Err(host_err("`void` is not an argument".into())),
                    JVal::Z(b) => *b as u64,
                    JVal::B(x) => *x as u8 as u64,
                    JVal::C(x) => *x as u64,
                    JVal::S(x) => *x as u16 as u64,
                    JVal::I(x) => *x as u32 as u64,
                    JVal::J(x) => *x as u64,
                    JVal::F(x) => x.to_bits() as u64,
                    JVal::D(x) => x.to_bits(),
                    JVal::L(None) => 0,
                    JVal::L(Some(o)) => j.local(o.clone()).map_err(host_err)?,
                    JVal::Ref(h) => *h,
                };
                // The callee sees a register at its parameter type, checked as a backend
                // checks a foreign entry's arguments (RFC-0011 section 10.7, I3).
                vals.push(match &params[2 + k] {
                    Ty::Bool if raw & 0xff > 1 => {
                        return Err(trap(
                            "boundary_bool",
                            format!("argument {k} of {name_s} is {} as a `bool`", raw & 0xff),
                        ));
                    }
                    Ty::Bool => Val::Bool(raw & 0xff == 1),
                    Ty::Int { signed, bits } => Val::Int {
                        v: if *bits == 64 {
                            raw
                        } else {
                            raw & ((1u64 << bits) - 1)
                        },
                        signed: *signed,
                        bits: *bits,
                    },
                    Ty::Float { bits: 32 } => Val::Float {
                        v: f32::from_bits(raw as u32) as f64,
                        bits: 32,
                    },
                    Ty::Float { bits } => Val::Float {
                        v: f64::from_bits(raw),
                        bits: *bits,
                    },
                    t => {
                        return Err(host_err(format!(
                            "{name_s}: parameter {k} of the bound function is {t:?}"
                        )));
                    }
                });
            }
            let out = match m.call_at(addr, vals)? {
                Outcome::Returned(v) => v,
                Outcome::Halted => return Err(host_err(format!("{name_s} halted"))),
            };
            let j = &m.host.jvm;
            Ok(match (rty.as_str(), out) {
                ("V", _) => JVal::V,
                ("Z", Val::Bool(b)) => JVal::Z(b as u8),
                ("B", Val::Int { v, .. }) => JVal::B(v as u8 as i8),
                ("C", Val::Int { v, .. }) => JVal::C(v as u16),
                ("S", Val::Int { v, .. }) => JVal::S(v as u16 as i16),
                ("I", Val::Int { v, .. }) => JVal::I(v as u32 as i32),
                ("J", Val::Int { v, .. }) => JVal::J(v as i64),
                ("F", Val::Float { v, .. }) => JVal::F(v as f32),
                ("D", Val::Float { v, .. }) => JVal::D(v),
                (d, Val::Int { v: 0, .. }) if d.starts_with(['L', '[']) => JVal::L(None),
                (d, Val::Int { v, .. }) if d.starts_with(['L', '[']) => {
                    let what = format!("the result of {name_s}");
                    let o = j.obj(v, &what).map_err(host_err)?;
                    if !j.instance_of(&o, desc_class(d)) {
                        return Err(host_err(format!(
                            "{what} is a {}, not the {} of its descriptor",
                            Jvm::class_of(&o),
                            desc_class(d)
                        )));
                    }
                    JVal::L(Some(o))
                }
                (d, v) => {
                    return Err(host_err(format!(
                        "{name_s} returned {v:?} for the Java type `{d}`"
                    )));
                }
            })
        })
    }
}
