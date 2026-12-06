//! Criterion 1c (ADR-0010), the JNI round trip, and RFC-0011's JNI export form
//! (`#[export(jni = …)]`, the generated `JNI_OnLoad`, ADR-0031) in the layers
//! that run without an arm64 machine (ADR-0024):
//!
//! - **a64-sim against a mock JVM.** `tests/jni/echo.onu`, lowered by
//!   `lower_so`, is loaded by a64-sim's dynamic loader and used as a JVM
//!   would: `JNI_OnLoad(vm, NULL)`, which must check the classes and bind the
//!   natives with `RegisterNatives`, then each native through the code
//!   address it registered. The `JNIEnv` and `JavaVM` are real JNI tables
//!   (jni.h's layout: a pointer to a pointer to the function table) whose
//!   every slot is a host function, so a call of any entry the library does
//!   not mean to use is caught by name. The mock models the Java side: the
//!   classes with their class loaders, superclasses and declared methods
//!   (static or not, native or not), `RegisterNatives` as HotSpot does it
//!   (the method may be found in a superclass and must be native), the boot,
//!   platform and app loaders of HotSpot, and ART's `BootClassLoader`. It
//!   checks what CheckJNI checks (the `JNIEnv` passed back, live references,
//!   no call but the exempt ones while an exception is pending) and plays a
//!   hostile AAPCS64 callee: junk above every `jint`/`jboolean` result and in
//!   every caller-saved register, and junk the library must keep in X18,
//!   X19–X28 and D8–D15.
//! - **The same library in a static host** (`jni/host.rs`), which runs on
//!   a64-sim and, with `ONURI_QEMU_AARCH64=1`, under `qemu-aarch64`.
//! - **A real JVM**, with `ONURI_JNI_JVM=1`, on an arm64 machine.
//!
//! The attack list of the PR is here as must-pass tests. Round trip:
//! malformed input (lone surrogates), embedded NUL, strings at and past the
//! buffer, a length the JVM lies about, a pending exception from every JNI
//! call the library makes, an out-of-memory `NewString`, a failing
//! `FindClass`, null table entries, a null `jstring`, an object of the wrong
//! class, the local references one call makes, and that Modified UTF-8 entries
//! are never called. Export form: version negotiation in `JNI_OnLoad`; every
//! check before the first registration; the boot, platform and ART boot
//! loaders and two loaders refused; a probe that fails with another exception
//! fails the load; a Java declaration that differs (static-ness, descriptor,
//! missing, not native) or that is inherited fails the load; a registration
//! that fails after another unregisters it; the failure path makes no call
//! with an exception pending and always leaves a cause for Java; the names
//! registered are the unmangled names in Modified UTF-8 with the generated
//! descriptors, each once; no `Java_…` symbol exists to bind a native before
//! `JNI_OnLoad`; `Err` without a pending exception throws
//! `IllegalStateException`; a `jboolean` other than 0 or 1 traps; a null
//! `JNIEnv*` traps; `JNI_OnLoad` run again on the same image (a second file
//! name or class loader), succeeding or failing at each stage, never deletes
//! or replaces a cached class a bound native reads, and a failed load deletes
//! only the references it made; `jfloat` and `jdouble` through the glue.

use std::collections::{BTreeMap, BTreeSet, HashMap};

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
const LIMIT: u64 = 40_000_000;
const JUNK: u64 = 0x5a5a_a5a5_0000_0000;

const ECHO_CLASS: &str = "dev/onuri/jni/Echo";
const ECHO_DESC: &str = "(Ljava/lang/String;)Ljava/lang/String;";

/// Loaders: 0 is the boot loader (`null` in Java).
const APP: u32 = 1;
const APP2: u32 = 2;
const PLATFORM: u32 = 3;
/// ART's `java.lang.BootClassLoader` instance.
const ART_BOOT: u32 = 4;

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
    /// `FindClass` of this class returns NULL with `NoClassDefFoundError`.
    NoClass(&'static str),
    /// This slot of the `JNIEnv` table is NULL.
    NullEntry(&'static str),
    /// `GetEnv` returns `JNI_EVERSION`.
    GetEnvVersion,
    /// `GetEnv` returns `JNI_OK` and writes NULL.
    GetEnvNull,
    /// The `GetEnv` slot is NULL.
    GetEnvMissing,
    /// `GetStaticMethodID(ClassLoader, "getPlatformClassLoader")` raises
    /// `OutOfMemoryError` instead of finding it or `NoSuchMethodError`.
    ProbeOom,
    /// The `k`-th `RegisterNatives` call raises `NoSuchMethodError`.
    RegisterFailsAt(usize),
    /// The `k`-th `NewGlobalRef` call returns NULL with `OutOfMemoryError`.
    GlobalRefOomAt(usize),
}

/// A Java object a reference refers to.
#[derive(Clone, Debug, PartialEq)]
enum Obj {
    Class(String),
    Loader(u32),
    Str(Vec<u16>),
    /// A reflected method: its declaring class.
    Method(String),
    Throwable(String, String),
    /// An instance of a class without behaviour here (`java/lang/Integer`).
    Other(String),
    /// A primitive array of this family (`"Int"`): its elements are in `Jvm::arrays`, by the
    /// object's identity, so every reference to it sees the same elements.
    Array(&'static str),
}

/// The primitive array families of JNI: (name in the function names, element size in bytes).
const FAMILIES: [(&str, usize); 7] = [
    ("Byte", 1),
    ("Char", 2),
    ("Short", 2),
    ("Int", 4),
    ("Long", 8),
    ("Float", 4),
    ("Double", 8),
];

/// `New<P>Array`, `Get<P>ArrayRegion` or `Set<P>ArrayRegion`: (what, family, element size).
fn array_fn(name: &str) -> Option<(&'static str, &'static str, usize)> {
    for (what, tail) in [
        ("New", "Array"),
        ("Get", "ArrayRegion"),
        ("Set", "ArrayRegion"),
    ] {
        if let Some(p) = name.strip_prefix(what).and_then(|r| r.strip_suffix(tail))
            && let Some((f, size)) = FAMILIES.iter().find(|(f, _)| *f == p)
        {
            return Some((what, f, *size));
        }
    }
    None
}

/// A Java class of the model.
#[derive(Clone, Debug)]
struct JClass {
    name: String,
    /// 0: the boot loader.
    loader: u32,
    sup: Option<String>,
    /// (name, descriptor, static, native).
    methods: Vec<(String, String, bool, bool)>,
}

/// The Java side: its classes and which VM it is.
#[derive(Clone, Debug)]
struct Model {
    /// ART: no `ClassLoader.getPlatformClassLoader()`, and `java.lang.BootClassLoader`.
    art: bool,
    classes: Vec<JClass>,
}

impl Model {
    fn hotspot() -> Model {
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
                "java/lang/StringIndexOutOfBoundsException",
                Some("java/lang/RuntimeException"),
            ),
            ("java/lang/NoSuchMethodError", Some("java/lang/Error")),
            ("java/lang/NoClassDefFoundError", Some("java/lang/Error")),
            ("java/lang/OutOfMemoryError", Some("java/lang/Error")),
            (
                "java/lang/IndexOutOfBoundsException",
                Some("java/lang/RuntimeException"),
            ),
            (
                "java/lang/ArrayIndexOutOfBoundsException",
                Some("java/lang/IndexOutOfBoundsException"),
            ),
            (
                "java/lang/NegativeArraySizeException",
                Some("java/lang/RuntimeException"),
            ),
        ]
        .iter()
        .map(|(n, s)| JClass {
            name: n.to_string(),
            loader: 0,
            sup: s.map(String::from),
            methods: vec![],
        })
        .collect();
        classes.push(app_class(
            ECHO_CLASS,
            &[
                ("loaded", "()Z", true, true),
                ("echo", ECHO_DESC, true, true),
                ("main", "([Ljava/lang/String;)V", true, false),
            ],
        ));
        Model {
            art: false,
            classes,
        }
    }

    fn art() -> Model {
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

    fn class(&self, n: &str) -> Option<&JClass> {
        self.classes.iter().find(|c| c.name == n)
    }

    fn class_mut(&mut self, n: &str) -> &mut JClass {
        self.classes.iter_mut().find(|c| c.name == n).unwrap()
    }

    fn is_subclass(&self, c: &str, of: &str) -> bool {
        let mut at = Some(c.to_string());
        while let Some(n) = at {
            if n == of {
                return true;
            }
            at = self.class(&n).and_then(|k| k.sup.clone());
        }
        false
    }

    /// HotSpot's `lookup_method`: the class, then its superclasses. The
    /// declaring class and whether the method is static and native.
    fn lookup(&self, c: &str, name: &str, desc: &str) -> Option<(String, bool, bool)> {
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

fn app_class(name: &str, methods: &[(&str, &str, bool, bool)]) -> JClass {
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

/// A method id of the mock: (declaring class, name, descriptor, static).
type Mid = (String, String, String, bool);

/// The mock JVM's state.
struct Jvm {
    fault: Fault,
    model: Model,
    /// Live references: handle -> (object, global).
    refs: HashMap<u64, (Obj, bool)>,
    next: u64,
    mids: Vec<Mid>,
    /// The pending exception.
    pending: Option<Obj>,
    /// Every JNI function called, in order.
    calls: Vec<&'static str>,
    /// Local references made during the current call.
    locals: usize,
    /// `EnsureLocalCapacity` asked for.
    capacity: Option<i32>,
    /// Local references live in the frame of the current (or next) native call: those the
    /// test made for its arguments and those the call made, less the deleted ones.
    live: usize,
    /// What that frame holds: JNI's 16, or more after `EnsureLocalCapacity` (as `host.jni`,
    /// ADR-0034 decision 3).
    frame_cap: usize,
    /// The object each reference refers to (`IsSameObject` is identity): one per class and
    /// per loader, a new one for every other object made.
    ids: HashMap<u64, u64>,
    canon: HashMap<String, u64>,
    next_id: u64,
    /// The identity of the pending exception.
    pending_id: u64,
    /// Bound natives: (declaring class, name, descriptor) -> code address.
    natives: BTreeMap<(String, String, String), u64>,
    /// Each `RegisterNatives` call: (class, [(name, descriptor)]).
    register_calls: Vec<(String, Vec<(String, String)>)>,
    /// Each `UnregisterNatives` call's class.
    unregistered: Vec<String>,
    /// What `GetEnv` was asked for.
    asked_version: Option<i32>,
    /// The frames `PushLocalFrame` pushed and `PopLocalFrame` has not popped: the `live` and
    /// `frame_cap` of the frame below each.
    frames: Vec<(usize, usize)>,
    /// The frame each live local reference was made in: 0 is the native call's own frame.
    depth: HashMap<u64, usize>,
    /// The elements of each primitive array, little-endian, by the object's identity.
    arrays: HashMap<u64, Vec<u8>>,
    /// The most local references live at once in one frame, since the test cleared it.
    max_live: usize,
    /// Every local reference made in a pushed frame that `PopLocalFrame` freed.
    popped: usize,
}

/// JNI functions that may be called with an exception pending (JNI
/// specification, "Exception Handling"; CheckJNI aborts on any other).
const EXEMPT: [&str; 11] = [
    "PushLocalFrame",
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

/// A Modified UTF-8 C string as text (surrogate pairs joined), strictly: the decoder of
/// `host.jni`, so the mock refuses what that host refuses (a stray or missing continuation
/// byte, an overlong form, a 4-byte form; issue #185).
fn from_mutf8(b: &[u8]) -> Result<String, String> {
    onuri_interp::jni_host::from_mutf8(b)
}

impl Jvm {
    fn new(fault: Fault, model: Model) -> Jvm {
        Jvm {
            fault,
            model,
            refs: HashMap::new(),
            next: 0x7700_0000,
            mids: Vec::new(),
            pending: None,
            calls: Vec::new(),
            locals: 0,
            capacity: None,
            live: 0,
            frame_cap: 16,
            ids: HashMap::new(),
            canon: HashMap::new(),
            next_id: 0,
            pending_id: 0,
            natives: BTreeMap::new(),
            register_calls: Vec::new(),
            unregistered: Vec::new(),
            asked_version: None,
            frames: Vec::new(),
            depth: HashMap::new(),
            arrays: HashMap::new(),
            max_live: 0,
            popped: 0,
        }
    }

    fn local(&mut self, o: Obj) -> u64 {
        let id = self.identity(&o);
        self.local_of(o, id)
    }

    /// A new local reference to the object with identity `id`.
    fn local_of(&mut self, o: Obj, id: u64) -> u64 {
        self.next += 0x10;
        self.locals += 1;
        self.live += 1;
        self.max_live = self.max_live.max(self.live);
        self.refs.insert(self.next, (o, false));
        self.ids.insert(self.next, id);
        self.depth.insert(self.next, self.frames.len());
        self.next
    }

    /// A new primitive array of `len` zero elements, as a local reference.
    fn array(&mut self, family: &'static str, len: usize) -> u64 {
        let size = FAMILIES.iter().find(|(f, _)| *f == family).unwrap().1;
        let h = self.local(Obj::Array(family));
        self.arrays.insert(self.ids[&h], vec![0; len * size]);
        h
    }

    /// The elements of the array `h` refers to, which must be of `family`.
    fn elements(&mut self, h: u64, family: &str, what: &str) -> Result<&mut Vec<u8>, String> {
        match self.obj(h, what)? {
            Obj::Array(f) if f == family => Ok(self.arrays.get_mut(&self.ids[&h]).unwrap()),
            o => Err(format!("{what}: {o:?} is not a {family} array")),
        }
    }

    /// The identity of `o` when a reference to it is made: a class and a loader are one
    /// object each; anything else is a new object.
    fn identity(&mut self, o: &Obj) -> u64 {
        self.next_id += 1;
        let fresh = self.next_id;
        match o {
            Obj::Class(_) | Obj::Loader(_) => *self.canon.entry(format!("{o:?}")).or_insert(fresh),
            _ => fresh,
        }
    }

    fn string(&mut self, units: &[u16]) -> u64 {
        self.local(Obj::Str(units.to_vec()))
    }

    fn obj(&self, h: u64, what: &str) -> Result<Obj, String> {
        self.refs
            .get(&h)
            .map(|(o, _)| o.clone())
            .ok_or_else(|| format!("{what}: {h:#x} is not a live reference"))
    }

    fn class_name(&self, h: u64, what: &str) -> Result<String, String> {
        match self.obj(h, what)? {
            Obj::Class(n) => Ok(n),
            o => Err(format!("{what}: {o:?} is not a class")),
        }
    }

    fn raise(&mut self, class: &str, msg: &str) {
        assert!(self.pending.is_none(), "raise with an exception pending");
        self.next_id += 1;
        self.pending_id = self.next_id;
        self.pending = Some(Obj::Throwable(class.into(), msg.into()));
    }

    fn instance_of(&self, o: &Obj, c: &str) -> bool {
        let rt = match o {
            Obj::Class(_) => "java/lang/Class".to_string(),
            Obj::Loader(k) if *k == ART_BOOT => "java/lang/BootClassLoader".into(),
            Obj::Loader(_) => "java/lang/ClassLoader".into(),
            Obj::Str(_) => "java/lang/String".into(),
            Obj::Method(_) => "java/lang/reflect/Method".into(),
            Obj::Throwable(t, _) | Obj::Other(t) => t.clone(),
            Obj::Array(f) => format!("[{}", &f[..1]),
        };
        self.model.is_subclass(&rt, c)
    }

    fn global_count(&self) -> usize {
        self.refs.values().filter(|(_, g)| *g).count()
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
            let r = self.env_fn(m, name)?;
            if self.live > self.frame_cap {
                return Err(format!(
                    "{name}: local reference table overflow: the frame holds {} references, more than its capacity ({})",
                    self.live, self.frame_cap
                ));
            }
            (name, r)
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

    fn method_id(&mut self, m: &Machine, st: bool) -> Result<u64, String> {
        let (c, name, desc) = (
            self.class_name(m.x[1], "GetMethodID")?,
            cstr(m, m.x[2])?,
            cstr(m, m.x[3])?,
        );
        if st && c == "java/lang/ClassLoader" && name == "getPlatformClassLoader" {
            if self.fault == Fault::ProbeOom {
                self.raise("java/lang/OutOfMemoryError", "probe");
                return Ok(0);
            }
            if !self.model.art && desc == "()Ljava/lang/ClassLoader;" {
                return Ok(self.mid((c, name, desc, true)));
            }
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

    fn env_fn(&mut self, m: &mut Machine, name: &'static str) -> Result<u64, String> {
        // `jint`/`jsize` arguments: a C callee reads only the low 32 bits.
        let int = |k: usize| m.x[k] as u32 as i32;
        Ok(match name {
            "GetStringLength" => {
                let Obj::Str(units) = self.obj(m.x[1], name)? else {
                    return Err("GetStringLength of a non-string".into());
                };
                match self.fault {
                    Fault::LengthThrows => {
                        self.raise("java/lang/IllegalStateException", "length");
                        0
                    }
                    Fault::LengthIs(v) => v as u32 as u64,
                    _ => units.len() as u64,
                }
            }
            "GetStringRegion" => {
                let (s, start, len, buf) = (m.x[1], int(2), int(3), m.x[4]);
                let Obj::Str(units) = self.obj(s, name)? else {
                    return Err("GetStringRegion of a non-string".into());
                };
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
                // JNI: the characters may be NULL, and then the length must be 0.
                if p == 0 && len != 0 {
                    return Err(format!("NewString: a NULL buffer with length {len}"));
                }
                let mut bytes = vec![0u8; 2 * len as usize];
                if p != 0 {
                    m.mem
                        .read(p, &mut bytes, mem::PROT_READ)
                        .map_err(|a| format!("NewString: buffer {a:#x} not readable"))?;
                }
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
            "ExceptionOccurred" => match self.pending.clone() {
                Some(o) => self.local_of(o, self.pending_id),
                None => 0,
            },
            "ExceptionClear" => {
                self.pending = None;
                0
            }
            "Throw" => {
                let o = self.obj(m.x[1], name)?;
                if !matches!(o, Obj::Throwable(..)) {
                    return Err(format!("Throw of {o:?}"));
                }
                self.pending_id = self.ids[&m.x[1]];
                self.pending = Some(o);
                0
            }
            "FindClass" => {
                let n = from_mutf8(&cstr_bytes(m, m.x[1])?)?;
                if matches!(self.fault, Fault::NoClass(c) if c == n)
                    || self.model.class(&n).is_none()
                {
                    self.raise("java/lang/NoClassDefFoundError", &n);
                    0
                } else {
                    self.local(Obj::Class(n))
                }
            }
            "ThrowNew" => {
                let class = self.class_name(m.x[1], name)?;
                if !self.model.is_subclass(&class, "java/lang/Throwable") {
                    return Err(format!("ThrowNew of {class}, not a Throwable"));
                }
                // JNI: the message may be NULL (a throwable without one; "" here).
                let msg = if m.x[2] == 0 {
                    String::new()
                } else {
                    from_mutf8(&cstr_bytes(m, m.x[2])?)?
                };
                self.raise(&class, &msg);
                0
            }
            "GetMethodID" => self.method_id(m, false)?,
            "GetStaticMethodID" => self.method_id(m, true)?,
            "CallObjectMethodA" => {
                let (o, mid) = (self.obj(m.x[1], name)?, self.mid_of(m.x[2])?);
                match (o, mid.1.as_str()) {
                    (Obj::Class(c), "getClassLoader") => {
                        let l = self.model.class(&c).map_or(0, |k| k.loader);
                        if l == 0 {
                            0
                        } else {
                            self.local(Obj::Loader(l))
                        }
                    }
                    (Obj::Method(c), "getDeclaringClass") => self.local(Obj::Class(c)),
                    (o, f) => return Err(format!("CallObjectMethodA {f} on {o:?}")),
                }
            }
            "CallStaticObjectMethodA" => {
                let mid = self.mid_of(m.x[2])?;
                if mid.1 != "getPlatformClassLoader" || self.model.art {
                    return Err(format!("CallStaticObjectMethodA {mid:?}"));
                }
                self.local(Obj::Loader(PLATFORM))
            }
            "ToReflectedMethod" => {
                self.class_name(m.x[1], name)?;
                let mid = self.mid_of(m.x[2])?;
                if (m.x[3] & 0xff != 0) != mid.3 {
                    return Err(format!(
                        "ToReflectedMethod: isStatic {} for {mid:?}",
                        m.x[3]
                    ));
                }
                self.local(Obj::Method(mid.0))
            }
            "IsSameObject" => {
                // Identity, not equality: two strings of one text are two objects.
                let id = |h: u64| -> Result<Option<u64>, String> {
                    if h == 0 {
                        return Ok(None);
                    }
                    self.obj(h, name)?;
                    Ok(Some(self.ids[&h]))
                };
                (id(m.x[1])? == id(m.x[2])?) as u64
            }
            "IsInstanceOf" => {
                let c = self.class_name(m.x[2], name)?;
                // JNI: a NULL object can be cast to any class.
                if m.x[1] == 0 {
                    1
                } else {
                    let o = self.obj(m.x[1], name)?;
                    self.instance_of(&o, &c) as u64
                }
            }
            "IsAssignableFrom" => {
                let (sub, sup) = (
                    self.class_name(m.x[1], name)?,
                    self.class_name(m.x[2], name)?,
                );
                self.model.is_subclass(&sub, &sup) as u64
            }
            "NewGlobalRef" => {
                // JNI: NULL for NULL.
                if m.x[1] == 0 {
                    return Ok(0);
                }
                let o = self.obj(m.x[1], name)?;
                let k = self.calls.iter().filter(|c| **c == name).count() - 1;
                if self.fault == Fault::GlobalRefOomAt(k) {
                    self.raise("java/lang/OutOfMemoryError", "fault");
                    return Ok(0);
                }
                let id = self.ids[&m.x[1]];
                self.next += 0x10;
                self.refs.insert(self.next, (o, true));
                self.ids.insert(self.next, id);
                self.next
            }
            "DeleteGlobalRef" | "DeleteLocalRef" => {
                // JNI: NULL is ignored.
                if m.x[1] == 0 {
                    return Ok(0);
                }
                let global = name == "DeleteGlobalRef";
                match self.refs.get(&m.x[1]) {
                    Some((_, g)) if *g == global => {
                        self.refs.remove(&m.x[1]);
                        if !global {
                            // The entry is free again in the frame the reference was made in.
                            match self.depth.remove(&m.x[1]) {
                                Some(d) if d < self.frames.len() => {
                                    self.frames[d].0 = self.frames[d].0.saturating_sub(1)
                                }
                                _ => self.live = self.live.saturating_sub(1),
                            }
                        }
                    }
                    _ => return Err(format!("{name} of {:#x}", m.x[1])),
                }
                0
            }
            "NewLocalRef" => {
                // JNI: NULL for NULL.
                if m.x[1] == 0 {
                    return Ok(0);
                }
                let o = self.obj(m.x[1], name)?;
                let id = self.ids[&m.x[1]];
                self.local_of(o, id)
            }
            "PushLocalFrame" => {
                if int(1) < 0 {
                    return Err(format!("PushLocalFrame({})", int(1)));
                }
                self.frames.push((self.live, self.frame_cap));
                (self.live, self.frame_cap) = (0, int(1) as usize);
                0
            }
            "PopLocalFrame" => {
                let Some((live, cap)) = self.frames.pop() else {
                    return Err("PopLocalFrame without a PushLocalFrame in this call".into());
                };
                if m.x[1] != 0 {
                    return Err("PopLocalFrame with a result: std::jni passes NULL".into());
                }
                // Every local reference of the popped frame is dead.
                let d = self.frames.len() + 1;
                let dead: Vec<u64> = self
                    .depth
                    .iter()
                    .filter(|(_, k)| **k >= d)
                    .map(|(h, _)| *h)
                    .collect();
                for h in dead {
                    self.depth.remove(&h);
                    self.refs.remove(&h);
                    self.popped += 1;
                }
                (self.live, self.frame_cap) = (live, cap);
                0
            }
            "GetArrayLength" => match self.obj(m.x[1], name)? {
                Obj::Array(f) => {
                    let size = FAMILIES.iter().find(|(g, _)| *g == f).unwrap().1;
                    (self.arrays[&self.ids[&m.x[1]]].len() / size) as u64
                }
                o => return Err(format!("GetArrayLength of {o:?}")),
            },
            _ if array_fn(name).is_some() => {
                let (what, family, size) = array_fn(name).unwrap();
                if what == "New" {
                    if int(1) < 0 {
                        return Err(format!("{name}({})", int(1)));
                    }
                    return Ok(self.array(family, int(1) as usize));
                }
                let (a, start, len, buf) = (m.x[1], int(2), int(3), m.x[4]);
                let data = self.elements(a, family, name)?;
                let n = data.len() / size;
                if start < 0 || len < 0 || start as usize + len as usize > n {
                    self.raise("java/lang/ArrayIndexOutOfBoundsException", "region");
                    return Ok(0);
                }
                // The JVM copies exactly `len` elements: a buffer shorter than that is a
                // copy past it, which the simulator's memory map sees only at a page's end.
                let (from, to) = (start as usize * size, (start + len) as usize * size);
                if what == "Get" {
                    let part = data[from..to].to_vec();
                    m.mem
                        .write(buf, &part, false)
                        .map_err(|a| format!("{name}: buffer {a:#x} not writable"))?;
                } else {
                    let mut part = vec![0u8; to - from];
                    m.mem
                        .read(buf, &mut part, mem::PROT_READ)
                        .map_err(|a| format!("{name}: buffer {a:#x} not readable"))?;
                    self.elements(a, family, name)?[from..to].copy_from_slice(&part);
                }
                0
            }
            "EnsureLocalCapacity" => {
                self.capacity = Some(int(1));
                if int(1) < 0 {
                    return Err(format!("EnsureLocalCapacity({})", int(1)));
                }
                self.frame_cap = self.frame_cap.max(self.live + int(1) as usize);
                0
            }
            "GetJavaVM" => {
                m.mem
                    .write(m.x[1], &VM.to_le_bytes(), false)
                    .map_err(|a| format!("GetJavaVM: {a:#x} not writable"))?;
                0
            }
            "RegisterNatives" => {
                let c = self.class_name(m.x[1], name)?;
                let (at, n) = (m.x[2], int(3));
                if n < 1 {
                    return Err(format!("RegisterNatives with {n} methods"));
                }
                let k = self.register_calls.len();
                let mut list = Vec::new();
                let mut bound = Vec::new();
                for i in 0..n as u64 {
                    let mut w = [0u8; 24];
                    m.mem
                        .read(at + 24 * i, &mut w, mem::PROT_READ)
                        .map_err(|a| format!("RegisterNatives: {a:#x} not readable"))?;
                    let word =
                        |j: usize| u64::from_le_bytes(w[8 * j..8 * j + 8].try_into().unwrap());
                    let mname = from_mutf8(&cstr_bytes(m, word(0))?)?;
                    let desc = from_mutf8(&cstr_bytes(m, word(1))?)?;
                    if word(2) == 0 {
                        return Err("RegisterNatives with a null fnPtr".into());
                    }
                    list.push((mname.clone(), desc.clone()));
                    bound.push((mname, desc, word(2)));
                }
                self.register_calls.push((c.clone(), list));
                if self.fault == Fault::RegisterFailsAt(k) {
                    self.raise("java/lang/NoSuchMethodError", "fault");
                    return Ok(JNI_ERR as u32 as u64);
                }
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
                let c = self.class_name(m.x[1], name)?;
                self.natives.retain(|(k, _, _), _| *k != c);
                self.unregistered.push(c);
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
                // A JVM of JNI 1.6 grants the version constants up to its own and nothing else
                // (0, 7, 0x10003, a negative number). The JNI specification: `*penv` is NULL
                // when the version is refused.
                let known = [0x10001, 0x10002, 0x10004, 0x10006].contains(&version);
                let (code, env) = match self.fault {
                    Fault::GetEnvVersion => (JNI_EVERSION as u32 as u64, 0),
                    Fault::GetEnvNull => (JNI_OK, 0),
                    _ if !known => (JNI_EVERSION as u32 as u64, 0),
                    _ => (JNI_OK, ENV),
                };
                m.mem
                    .write(penv, &env.to_le_bytes(), false)
                    .map_err(|a| format!("GetEnv: {a:#x} not writable"))?;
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
        "GetStringLength"
        | "ThrowNew"
        | "Throw"
        | "GetEnv"
        | "EnsureLocalCapacity"
        | "GetJavaVM"
        | "RegisterNatives"
        | "UnregisterNatives"
        | "PushLocalFrame"
        | "GetArrayLength" => Ret::Int,
        "ExceptionCheck" | "IsSameObject" | "IsInstanceOf" | "IsAssignableFrom" => Ret::Bool,
        "NewString"
        | "FindClass"
        | "GetMethodID"
        | "GetStaticMethodID"
        | "CallObjectMethodA"
        | "CallStaticObjectMethodA"
        | "ToReflectedMethod"
        | "NewGlobalRef"
        | "NewLocalRef"
        | "PopLocalFrame"
        | "ExceptionOccurred" => Ret::Ptr,
        _ if matches!(array_fn(name), Some(("New", _, _))) => Ret::Ptr,
        _ => Ret::Void,
    }
}

fn cstr_bytes(m: &Machine, mut at: u64) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let mut c = [0u8];
        m.mem
            .read(at, &mut c, mem::PROT_READ)
            .map_err(|a| format!("C string at unmapped {a:#x}"))?;
        if c[0] == 0 {
            return Ok(out);
        }
        out.push(c[0]);
        at += 1;
    }
}

fn cstr(m: &Machine, at: u64) -> Result<String, String> {
    from_mutf8(&cstr_bytes(m, at)?)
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
        Sim::with(file, fault, Model::hotspot(), page)
    }

    fn with(file: &[u8], fault: Fault, model: Model, page: u64) -> Sim {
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
            jvm: Jvm::new(fault, model),
        }
    }

    /// Calls code at `addr` as the JVM would, with callee-saved junk to keep.
    fn call_at(&mut self, addr: u64, args: &[u64]) -> Result<u64, String> {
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
        let r = m.call(fns, addr, args, LIMIT, &mut |m, i| jvm.host(m, i));
        // A frame pushed and not popped when the native returns is what CheckJNI aborts on.
        let unpaired = jvm.frames.len();
        // The call's frame ends with it: the next call starts with 16 entries again. What
        // it returned is still a live reference for the test to read (as a JVM hands it to
        // the Java caller), and so are the references the test made.
        jvm.frames.clear();
        jvm.depth.clear();
        (jvm.live, jvm.frame_cap) = (0, 16);
        if r.is_ok() && unpaired != 0 {
            return Err(format!(
                "the native returned with {unpaired} local frame(s) pushed and not popped"
            ));
        }
        let r = r.map_err(|e| match e {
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
        let addr = self.lib.export("JNI_OnLoad").ok_or("no JNI_OnLoad")?;
        // `reserved` is NULL, as HotSpot and ART pass it.
        Ok(self.call_at(addr, &[VM, 0])? as u32 as i32)
    }

    /// The code address bound to `class.name desc`.
    fn native(&self, class: &str, name: &str, desc: &str) -> Option<u64> {
        self.jvm
            .natives
            .get(&(class.to_string(), name.to_string(), desc.to_string()))
            .copied()
    }

    /// A static native of `class`, called with the class as receiver.
    fn call_static(
        &mut self,
        class: &str,
        name: &str,
        desc: &str,
        args: &[u64],
    ) -> Result<u64, String> {
        let f = self
            .native(class, name, desc)
            .ok_or(format!("{class}.{name}{desc} is not bound"))?;
        let c = self.jvm.local(Obj::Class(class.into()));
        let mut a = vec![ENV, c];
        a.extend_from_slice(args);
        self.jvm.calls.clear();
        self.call_at(f, &a)
    }

    /// `Echo.echo(s)`: the result handle (0 for null).
    fn echo(&mut self, s: u64) -> Result<u64, String> {
        self.call_static(ECHO_CLASS, "echo", ECHO_DESC, &[s])
    }

    fn loaded_echo(file: &[u8], fault: Fault) -> Sim {
        let mut sim = Sim::new(file, fault, 16384);
        assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
        sim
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

/// Echo of `units` on a fresh, loaded mock: (result, the mock afterwards).
fn echo_once(file: &[u8], units: &[u16], fault: Fault) -> (Result<u64, String>, Jvm) {
    let mut sim = Sim::loaded_echo(file, fault);
    let s = sim.jvm.string(units);
    let r = sim.echo(s);
    (r, sim.jvm)
}

fn pending(jvm: &Jvm) -> Option<(String, String)> {
    match &jvm.pending {
        Some(Obj::Throwable(c, m)) => Some((c.clone(), m.clone())),
        None => None,
        o => panic!("{o:?} pending"),
    }
}

fn iae(jvm: &Jvm, msg: &str) {
    assert_eq!(
        pending(jvm),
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
    // `JNI_OnLoad` is the only dynamic symbol: no `Java_…` name exists for a
    // JVM to bind before `RegisterNatives` runs (attack: natives called
    // before `JNI_OnLoad`; name mangling against registration).
    let p = so_check::check_so(&so.file, &EXPORTS, &[]);
    // No imports and nothing for the loader to relocate.
    assert!(p.relocs.is_empty(), "{:?}", p.relocs);
    assert!(p.syms[1..].iter().all(|s| s.shndx != 0));
    let bytes = String::from_utf8_lossy(&so.file);
    assert!(!bytes.contains("Java_"), "a Java_ name in the library");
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
        let mut used = BTreeSet::new();
        for units in &cases {
            let s = sim.jvm.string(units);
            let r = sim.echo(s).unwrap();
            used.extend(sim.jvm.calls.iter().copied());
            assert!(sim.jvm.pending.is_none(), "{:?}", sim.jvm.pending);
            assert_ne!(r, 0, "{units:x?}");
            assert_ne!(r, s, "a new string, not the argument");
            assert_eq!(
                sim.jvm.obj(r, "result").unwrap(),
                Obj::Str(units.clone()),
                "page {page}"
            );
            // One local reference per call (the result), within JNI's 16.
            assert_eq!(sim.jvm.locals, 1);
        }
        assert_eq!(
            used,
            BTreeSet::from([
                "IsInstanceOf",
                "GetStringLength",
                "GetStringRegion",
                "ExceptionCheck",
                "NewString"
            ])
        );
    }
    println!("cg-a64 jni round trip: PASS on a64-sim");
}

/// RFC-0011 core step 4 (ADR-0034): the interpreter's JVM (`host.jni`) runs the same library
/// from the same IR. It is the oracle: the native library on `a64-sim` must make the same JNI
/// calls in the same order, return the same strings and leave the same exceptions, at load
/// and for every input, the refused ones included.
#[test]
fn the_interpreter_on_host_jni_agrees_with_a64_sim() {
    use onuri_interp::jni_host as ij;
    let m = module(ECHO);
    let mut sim = Sim::new(&so(), Fault::None, 4096);
    assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
    let mut cases: Vec<Option<Vec<u16>>> = A5
        .iter()
        .map(|s| Some(s.encode_utf16().collect()))
        .collect();
    cases.extend(at_limits().into_iter().map(Some));
    cases.extend([
        None,
        Some(vec![0xD800]),
        Some(vec![0x41, 0xDC00, 0x42]),
        Some(vec![0xDBFF, 0xDBFF, 0xDFFF]),
        Some(vec![0x61; CAP + 1]),
        Some(vec![0; 3]),
    ]);
    onuri_interp::interp::with_stack(|| {
        let model = ij::Model::for_source(ECHO).unwrap();
        let mut vm = onuri_interp::interp::Machine::new(&m, ij::JniHost::new(model)).unwrap();
        assert_eq!(vm.jni_on_load().unwrap() as u64, JNI_VERSION_1_6);
        assert_eq!(vm.host.jvm.calls, sim.jvm.calls, "the calls of JNI_OnLoad");
        assert_eq!(vm.host.jvm.register_calls, sim.jvm.register_calls);
        assert_eq!(vm.host.jvm.global_count(), sim.jvm.global_count());
        for units in &cases {
            let s = units.as_ref().map_or(0, |u| sim.jvm.string(u));
            let r = sim.echo(s).unwrap();
            let native = (
                (r != 0).then(|| match sim.jvm.obj(r, "result").unwrap() {
                    Obj::Str(u) => u,
                    o => panic!("{o:?}"),
                }),
                pending(&sim.jvm),
                sim.jvm.calls.clone(),
            );
            sim.jvm.pending = None;
            let before = vm.host.jvm.calls.len();
            let arg = ij::JVal::L(units.clone().map(ij::Obj::Str));
            let out = vm
                .call_native(ECHO_CLASS, "echo", ECHO_DESC, None, &[arg])
                .unwrap_or_else(|d| panic!("{units:x?}: {}", d.to_json()));
            let interp = (
                match out {
                    ij::JVal::L(Some(ij::Obj::Str(u))) => Some(u),
                    ij::JVal::L(None) => None,
                    o => panic!("{o:?}"),
                },
                vm.host.jvm.pending(),
                vm.host.jvm.calls[before..].to_vec(),
            );
            vm.host.jvm.clear_pending();
            assert_eq!(native, interp, "{units:x?}");
        }
    });
    println!(
        "cg-a64 jni round trip: a64-sim agrees with the interpreter on host.jni ({} cases)",
        cases.len()
    );
}

/// `std::jni` on `host.jni`, safe code only (ADR-0037): strings, arrays, frames, global
/// references, the `Vm` cell, `throw_new`, `#[jni_on_load]`.
const STD: &str = include_str!("../../tests/adversarial/jni_host/std_jni.onu");
/// The error paths of `std::jni` (ADR-0041): run-time messages, frames of no capacity.
const STD_ERRORS: &str = include_str!("../../tests/adversarial/jni_host/std_errors.onu");

/// The `// jni: method args…` lines of a corpus program (docs/process/adversarial-corpus.md);
/// `@thread` is kept as a method name.
fn jni_lines(src: &str) -> Vec<(String, Vec<String>)> {
    src.lines()
        .filter_map(|l| l.strip_prefix("// jni: "))
        .map(|l| {
            let mut it = l.split_whitespace().map(String::from);
            (it.next().unwrap(), it.collect())
        })
        .collect()
}

/// A mock with the app classes the natives of `src` need, each declared as `host.jni`
/// declares it (`Model::for_source`).
fn std_sim(src: &str, file: &[u8], fault: Fault) -> Sim {
    let mut model = Model::hotspot();
    for n in onuri_interp::front::jni::natives_of(src).unwrap() {
        if model.class(&n.class).is_none() {
            model.classes.push(app_class(&n.class, &[]));
        }
        model
            .class_mut(&n.class)
            .methods
            .push((n.method, n.desc, n.is_static, true));
    }
    Sim::with(file, fault, model, 4096)
}

/// What one call left, on either side: the result (a string's units, an integer or null) or
/// how it was stopped, the pending exception, and the JNI calls in order.
#[derive(Debug, PartialEq)]
struct Seen {
    result: Result<String, &'static str>,
    pending: Option<(String, String)>,
    calls: Vec<&'static str>,
}

/// RFC-0011 core step 5 as machine code (issue #185 item 4): every `// jni:` call of a
/// `std::jni` corpus program on the interpreter's `host.jni` and, lowered to AArch64, on
/// `a64-sim` against the mock. Both must make the same JNI calls in the same order, give the
/// same result and leave the same exception, at load (`#[jni_on_load]` through
/// `jnix_env_call`, the `Vm` cell) and for every call; a call the interpreter stops with a
/// `std::jni` trap must stop at a trap instruction, and one `host.jni` refuses (more locals
/// than the frame holds) must be refused by the mock too. Returns the JNI functions the
/// native code called.
fn std_agrees(src: &str) -> BTreeSet<&'static str> {
    use onuri_interp::jni_host as ij;
    let m = module(src);
    let file = build_as(src, "libonuri_t.so").file;
    let natives = onuri_interp::front::jni::natives_of(src).unwrap();
    let fresh = || {
        let mut sim = std_sim(src, &file, Fault::None);
        assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
        sim
    };
    let mut sim = fresh();
    let mut used: BTreeSet<&'static str> = sim.jvm.calls.iter().copied().collect();
    let mut stops = (0, 0);
    let lines = jni_lines(src);
    onuri_interp::interp::with_stack(|| {
        let model = ij::Model::for_source(src).unwrap();
        let mut vm = onuri_interp::interp::Machine::new(&m, ij::JniHost::new(model)).unwrap();
        assert_eq!(vm.jni_on_load().unwrap() as u64, JNI_VERSION_1_6);
        assert_eq!(vm.host.jvm.calls, sim.jvm.calls, "the calls of JNI_OnLoad");
        assert_eq!(vm.host.jvm.global_count(), sim.jvm.global_count());
        assert_eq!(vm.host.jvm.local_count(), 0);
        for (name, args) in &lines {
            if name == "@thread" {
                // The mock has one thread; the interpreter goes on on a second Java thread,
                // which must change nothing the native code can see.
                let t = vm.host.jvm.new_thread(true);
                vm.host.jvm.set_thread(t);
                continue;
            }
            let what = format!("{name} {}", args.join(" "));
            let n = natives.iter().find(|n| n.method == *name).unwrap();
            let rets_string = n.desc.ends_with("Ljava/lang/String;");
            // The arguments, for each side.
            let mut ia = Vec::new();
            let mut sa = Vec::new();
            for a in args {
                let units: Option<Vec<u16>> = match a.strip_prefix("s:") {
                    Some(t) => Some(t.encode_utf16().collect()),
                    None => a.strip_prefix("u:").map(|t| {
                        t.split(',')
                            .map(|x| u16::from_str_radix(x, 16).unwrap())
                            .collect()
                    }),
                };
                match (units, a.as_str()) {
                    (Some(u), _) => {
                        sa.push(sim.jvm.string(&u));
                        ia.push(ij::JVal::L(Some(ij::Obj::Str(u))));
                    }
                    (None, "null") => {
                        sa.push(0);
                        ia.push(ij::JVal::L(None));
                    }
                    (None, k) => {
                        let k: i32 = k.parse().unwrap();
                        // A `jint` in a register: junk above the low 32 bits.
                        sa.push(JUNK | k as u32 as u64);
                        ia.push(ij::JVal::I(k));
                    }
                }
            }
            let before = vm.host.jvm.calls.len();
            let out = vm.call_native(&n.class, name, &n.desc, None, &ia);
            let interp = Seen {
                result: match out {
                    Ok(ij::JVal::I(v)) => Ok(v.to_string()),
                    Ok(ij::JVal::L(Some(ij::Obj::Str(u)))) => Ok(format!("{u:x?}")),
                    Ok(ij::JVal::L(None)) => Ok("null".into()),
                    Ok(o) => panic!("{what}: {o:?}"),
                    Err(d) if d.kind == "trap" => Err("trap"),
                    Err(d) => {
                        assert!(
                            d.msg.contains("local reference table overflow"),
                            "{what}: {}",
                            d.to_json()
                        );
                        Err("overflow")
                    }
                },
                pending: vm.host.jvm.pending(),
                calls: vm.host.jvm.calls[before..].to_vec(),
            };
            vm.host.jvm.clear_pending();
            let r = sim.call_static(&n.class, name, &n.desc, &sa);
            let native = Seen {
                result: match &r {
                    Ok(0) if rets_string => Ok("null".into()),
                    Ok(h) if rets_string => match sim.jvm.obj(*h, "result").unwrap() {
                        Obj::Str(u) => Ok(format!("{u:x?}")),
                        o => panic!("{what}: {o:?}"),
                    },
                    Ok(v) => Ok((*v as u32 as i32).to_string()),
                    Err(e) if e.contains("trap kind Some(\"trap\")") => Err("trap"),
                    Err(e) if e.contains("local reference table overflow") => Err("overflow"),
                    Err(e) => panic!("{what}: a64-sim: {e}"),
                },
                pending: pending(&sim.jvm),
                calls: sim.jvm.calls.clone(),
            };
            used.extend(sim.jvm.calls.iter().copied());
            assert_eq!(native, interp, "{what}");
            match native.result {
                Ok(_) => sim.jvm.pending = None,
                // The process is gone after a trap or an abort: a new one for the next call.
                Err(e) => {
                    if e == "trap" {
                        stops.0 += 1;
                    } else {
                        stops.1 += 1;
                    }
                    sim = fresh();
                }
            }
        }
    });
    println!(
        "cg-a64 std::jni: a64-sim agrees with the interpreter on host.jni ({} calls, {} traps, {} overflows)",
        lines.iter().filter(|l| l.0 != "@thread").count(),
        stops.0,
        stops.1
    );
    used
}

#[test]
fn std_jni_runs_as_aarch64_code_and_agrees_with_the_interpreter() {
    let used = std_agrees(STD);
    // What was only lowered before (issue #185 item 4) is called here as machine code.
    for f in [
        "PushLocalFrame",
        "PopLocalFrame",
        "NewGlobalRef",
        "DeleteGlobalRef",
        "NewLocalRef",
        "GetJavaVM",
        "GetEnv",
        "ThrowNew",
        "IsAssignableFrom",
        "ExceptionOccurred",
        "ExceptionClear",
        "GetArrayLength",
        "EnsureLocalCapacity",
    ] {
        assert!(used.contains(f), "{f} was never called: {used:?}");
    }
    for (p, _) in FAMILIES {
        for f in [
            format!("New{p}Array"),
            format!("Get{p}ArrayRegion"),
            format!("Set{p}ArrayRegion"),
        ] {
            assert!(used.contains(f.as_str()), "{f} was never called");
        }
    }
}

#[test]
fn std_jni_error_paths_run_as_aarch64_code_and_agree_with_the_interpreter() {
    let used = std_agrees(STD_ERRORS);
    assert!(used.contains("EnsureLocalCapacity") && used.contains("ThrowNew"));
}

/// ADR-0041 decision 5 (issue #185 item 5): `lower_so` takes the `inttoptr` `Env` pointer of
/// `#[jni_on_load]` as a call argument in exactly the shape `jnix_env_call` generates, and
/// in no looser one. Each case edits the IR of a library that lowers, in one way, into IR
/// the verifier still accepts; `lower_so` must then refuse the pointer as foreign memory.
#[test]
fn the_load_time_env_pointer_is_accepted_in_one_shape_only() {
    use cg_a64::lower::{SoOptions, lower_so};
    use onuri_interp::ir::{Block, Func, Inst, Lit, Module, Op, Space, Term, Ty};
    let src = "#[export(jni = \"dev.x.L.f\")]\npub fn f(env: &Env, cls: &JClass) -> Result<i32, JniError> { return Ok(1); }\n#[jni_on_load]\nfn load(env: &Env) -> Result<(), JniError> { return Ok(()); }\n";
    let good = module(src);
    let lower = |m: &Module| {
        lower_so(
            m,
            &SoOptions {
                soname: "libonuri_t.so".into(),
                needed: vec![],
            },
        )
        .map(|_| ())
    };
    lower(&good).unwrap();
    // Where the generated call is: (function, block, index of the `inttoptr`).
    let at = |m: &Module| {
        let f = m.fns.iter().position(|f| f.name == "@jnix_load").unwrap();
        let (b, k) = m.fns[f]
            .blocks
            .iter()
            .enumerate()
            .find_map(|(b, bl)| {
                bl.insts
                    .iter()
                    .position(|i| {
                        matches!(&i.op, Op::IntToPtr(_, Ty::Ptr { pointee, .. })
                            if matches!(&**pointee, Ty::Struct(n, _) if n == "Env"))
                    })
                    .map(|k| (b, k))
            })
            .unwrap();
        (f, b, k)
    };
    let (f, b, k) = at(&good);
    // The shape, as generated.
    {
        let i = &good.fns[f].blocks[b].insts;
        assert!(matches!(&i[k - 1].op, Op::FuncAddr(g) if g == "@jnix_on_load_w"));
        assert!(matches!(&i[k].op, Op::IntToPtr(a, _) if *a == good.fns[f].params[0].0));
        assert!(matches!(&i[k + 1].op, Op::CallIndirect(..)));
    }
    let u64t = Ty::Int {
        signed: false,
        bits: 64,
    };
    let konst = |dest: &str, v: i128| Inst {
        dest: Some(dest.into()),
        op: Op::Const(u64t.clone(), Lit::Int(v)),
        line: 0,
    };
    type Edit<'a> = Box<dyn Fn(&mut Module) + 'a>;
    let cases: Vec<(&str, Edit)> = vec![
        (
            "in a function that is not the generated load",
            Box::new(|m| {
                m.fns[f].name = "@other_load".into();
                for g in m.fns.iter_mut() {
                    for i in g.blocks.iter_mut().flat_map(|b| b.insts.iter_mut()) {
                        if let Op::Call(n, _) = &mut i.op
                            && n == "@jnix_load"
                        {
                            *n = "@other_load".into();
                        }
                    }
                }
            }),
        ),
        (
            "to a callee that is not the generated wrapper",
            Box::new(|m| {
                let mut w = m.func("@jnix_on_load_w").unwrap().clone();
                w.name = "@user_w".into();
                m.fns.push(w);
                m.fns[f].blocks[b].insts[k - 1].op = Op::FuncAddr("@user_w".into());
            }),
        ),
        (
            "through a second call_indirect",
            Box::new(|m| {
                let mut again = m.fns[f].blocks[b].insts[k + 1].clone();
                again.dest = Some("%again".into());
                m.fns[f].blocks[b].insts.insert(k + 2, again);
            }),
        ),
        (
            "from an address that is not the load's `JNIEnv*`",
            Box::new(|m| {
                m.fns[f].blocks[b]
                    .insts
                    .insert(k - 1, konst("%forged", 4096));
                if let Op::IntToPtr(a, _) = &mut m.fns[f].blocks[b].insts[k + 1].op {
                    *a = "%forged".into();
                }
            }),
        ),
        (
            "with another instruction before the call",
            Box::new(|m| m.fns[f].blocks[b].insts.insert(k + 1, konst("%between", 0))),
        ),
        (
            "with a second `Env` pointer in the function",
            Box::new(|m| {
                let mut again = m.fns[f].blocks[b].insts[k].clone();
                again.dest = Some("%again".into());
                m.fns[f].blocks[b].insts.insert(k + 2, again);
            }),
        ),
        (
            "with a second caller of the generated load",
            Box::new(|m| {
                let mut g = m.fns[f].clone();
                g.name = "@user_caller".into();
                // An export, so that it is kept: code no root reaches is pruned before the check.
                g.attrs.export = Some("user_caller".into());
                g.blocks = vec![Block {
                    label: "entry".into(),
                    params: vec![],
                    insts: vec![Inst {
                        dest: Some("%r".into()),
                        op: Op::Call("@jnix_load".into(), vec![g.params[0].0.clone()]),
                        line: 0,
                    }],
                    term: Term::Ret(Some("%r".into())),
                    term_line: 0,
                }];
                m.fns.push(g);
            }),
        ),
        (
            "with the address of the generated load taken",
            Box::new(|m| {
                let mut g = m.fns[f].clone();
                g.name = "@user_taker".into();
                // An export, so that it is kept: code no root reaches is pruned before the check.
                g.attrs.export = Some("user_taker".into());
                g.blocks = vec![Block {
                    label: "entry".into(),
                    params: vec![],
                    insts: vec![
                        Inst {
                            dest: Some("%fp".into()),
                            op: Op::FuncAddr("@jnix_load".into()),
                            line: 0,
                        },
                        Inst {
                            dest: Some("%r".into()),
                            op: Op::CallIndirect("%fp".into(), vec![g.params[0].0.clone()]),
                            line: 0,
                        },
                    ],
                    term: Term::Ret(Some("%r".into())),
                    term_line: 0,
                }];
                m.fns.push(g);
            }),
        ),
        (
            "with the generated load exported",
            Box::new(|m| {
                m.fns[f].name = "@jnix_load2".into();
                m.fns[f].attrs.export = Some("jnix_load2".into());
                for g in m.fns.iter_mut() {
                    for i in g.blocks.iter_mut().flat_map(|b| b.insts.iter_mut()) {
                        if let Op::Call(n, _) = &mut i.op
                            && n == "@jnix_load"
                        {
                            *n = "@jnix_load2".into();
                        }
                    }
                }
            }),
        ),
    ];
    let mut refused = 0;
    for (what, edit) in &cases {
        let mut m = good.clone();
        edit(&mut m);
        let verified = onuri_interp::check::verify(&m);
        let e = lower(&m).expect_err(what);
        if verified.is_ok() {
            // Well-formed IR: it is this check that refuses it.
            assert!(
                e.contains("points into foreign C memory") && e.contains("a call argument"),
                "{what}: {e}"
            );
            refused += 1;
        }
        println!("{what}: {}", &e[..e.len().min(160)]);
    }
    // Every case is IR the verifier accepts, so it is this check that refuses each: among
    // them the shapes the old check took (another function, another callee, a second call,
    // a forged address).
    assert_eq!(refused, cases.len());

    // The pointer's type. A change of it in the whole library is not IR the verifier accepts
    // (natives take the same `Env`), so these are the three functions alone: an export that
    // calls the load, the load with the generated call, and a wrapper that returns 0.
    let i32t = Ty::Int {
        signed: true,
        bits: 32,
    };
    let small = |t: Ty| {
        let inst = |dest: &str, op: Op| Inst {
            dest: Some(dest.into()),
            op,
            line: 0,
        };
        let func = |name: &str, pt: Ty, export: Option<&str>, insts: Vec<Inst>, ret: &str| Func {
            name: name.into(),
            params: vec![("%a".into(), pt)],
            ret: i32t.clone(),
            attrs: onuri_interp::ir::Attrs {
                export: export.map(String::from),
                ..Default::default()
            },
            blocks: vec![Block {
                label: "entry".into(),
                params: vec![],
                insts,
                term: Term::Ret(Some(ret.into())),
                term_line: 0,
            }],
            line: 0,
        };
        let mut m = good.clone();
        m.fns = vec![
            func(
                "@JNI_OnLoad",
                u64t.clone(),
                Some("JNI_OnLoad"),
                vec![inst("%r", Op::Call("@jnix_load".into(), vec!["%a".into()]))],
                "%r",
            ),
            func(
                "@jnix_load",
                u64t.clone(),
                None,
                vec![
                    inst("%fp", Op::FuncAddr("@jnix_on_load_w".into())),
                    inst("%p", Op::IntToPtr("%a".into(), t.clone())),
                    inst("%r", Op::CallIndirect("%fp".into(), vec!["%p".into()])),
                ],
                "%r",
            ),
            func(
                "@jnix_on_load_w",
                t,
                None,
                vec![inst("%z", Op::Const(i32t.clone(), Lit::Int(0)))],
                "%z",
            ),
        ];
        m
    };
    let env = |fields: usize, volatile: bool, space: Space| Ty::Ptr {
        volatile,
        pointee: Box::new(Ty::Struct("Env".into(), vec![u64t.clone(); fields])),
        space,
    };
    let m = small(env(1, false, Space::Private));
    onuri_interp::check::verify(&m).unwrap_or_else(|e| panic!("{e:?}"));
    lower(&m).unwrap();
    for (what, t) in [
        ("a volatile pointer", env(1, true, Space::Private)),
        (
            "a pointer of another address space",
            env(1, false, Space::Shared),
        ),
        (
            "a struct named `Env` of another layout",
            env(2, false, Space::Private),
        ),
        (
            "a struct of the layout with another name",
            Ty::Ptr {
                volatile: false,
                pointee: Box::new(Ty::Struct("Env2".into(), vec![u64t.clone()])),
                space: Space::Private,
            },
        ),
    ] {
        let m = small(t);
        // A volatile pointer to a struct is a `verify` error since review round 2 of #194
        // (ADR-0038 decision 10), before `lower` sees the shape.
        if what == "a volatile pointer" {
            let e = onuri_interp::check::verify(&m).expect_err(what);
            assert!(
                e.iter().any(|d| d.msg.contains("ADR-0038 decision 10")),
                "{e:?}"
            );
            continue;
        }
        onuri_interp::check::verify(&m).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        let e = lower(&m).expect_err(what);
        println!("{what}: {}", &e[..e.len().min(160)]);
    }
}

/// `tests/adversarial/jni_host/spec_edges.onu`: raw JNI at the edges of the specification
/// (review of #180, N1, N4 and N5).
const EDGES: &str = include_str!("../../tests/adversarial/jni_host/spec_edges.onu");

#[test]
fn the_two_java_models_agree_at_the_edges_of_the_specification() {
    use onuri_interp::jni_host as ij;
    const EDGE: &str = "dev/x/Edge";
    const EDGE_DESC: &str = "(ILjava/lang/String;)I";
    let m = module(EDGES);
    let mut sim = lib(
        EDGES,
        vec![app_class(
            EDGE,
            &[("edge", EDGE_DESC, true, true), ("ver", "(I)I", true, true)],
        )],
    );
    assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
    // What both runs are compared by: the result (an error by the part of its text that names
    // it), the exception left pending and the JNI calls made, in order.
    type Seen = (
        Result<i32, &'static str>,
        Option<(String, String)>,
        Vec<&'static str>,
    );
    let named = |e: &str| -> &'static str {
        for part in [
            "local reference table overflow",
            "NewString: a NULL buffer with length 3",
        ] {
            if e.contains(part) {
                return part;
            }
        }
        panic!("an error neither model should give: {e}")
    };
    onuri_interp::interp::with_stack(|| {
        let model = ij::Model::for_source(EDGES).unwrap();
        let mut vm = onuri_interp::interp::Machine::new(&m, ij::JniHost::new(model)).unwrap();
        assert_eq!(vm.jni_on_load().unwrap() as u64, JNI_VERSION_1_6);
        assert_eq!(vm.host.jvm.calls, sim.jvm.calls, "the calls of JNI_OnLoad");
        let mut both = |name: &str, desc: &str, k: i32, with_string: bool| -> Seen {
            let mut args = vec![k as u32 as u64];
            let mut jargs = vec![ij::JVal::I(k)];
            if with_string {
                args.push(sim.jvm.string(&[0x61, 0x62, 0x63, 0x64]));
                jargs.push(ij::JVal::L(Some(ij::Obj::Str(vec![
                    0x61, 0x62, 0x63, 0x64,
                ]))));
            }
            let native: Seen = (
                sim.call_static(EDGE, name, desc, &args)
                    .map(|r| r as u32 as i32)
                    .map_err(|e| named(&e)),
                pending(&sim.jvm),
                sim.jvm.calls.clone(),
            );
            sim.jvm.pending = None;
            let before = vm.host.jvm.calls.len();
            let interp: Seen = (
                vm.call_native(EDGE, name, desc, None, &jargs)
                    .map(|v| match v {
                        ij::JVal::I(v) => v,
                        o => panic!("{o:?}"),
                    })
                    .map_err(|d| named(&d.msg)),
                vm.host.jvm.pending(),
                vm.host.jvm.calls[before..].to_vec(),
            );
            vm.host.jvm.clear_pending();
            assert_eq!(native, interp, "{name}({k})");
            native
        };
        // `edge(1)` needs `PushLocalFrame`, which the mock does not have.
        let mut seen = Vec::new();
        for k in 2..=10 {
            seen.push((k, both("edge", EDGE_DESC, k, true)));
        }
        let result = |k: i32| seen.iter().find(|s| s.0 == k).unwrap().1.clone();
        // The calls are made, and both models answer as the JNI specification says:
        // `ThrowNew(cls, NULL)`, `NewString(NULL, 0)` and `(NULL, 3)`, `IsSameObject`
        // (identity), `IsInstanceOf(NULL, cls)`, the three NULL references, 17 locals.
        assert_eq!(result(2).0, Ok(0));
        assert_eq!(
            result(2).1,
            Some(("java/lang/IllegalStateException".into(), String::new()))
        );
        assert_eq!(result(3).0, Ok(0));
        assert_eq!(result(4).0, Err("NewString: a NULL buffer with length 3"));
        assert_eq!(result(5).0, Ok(1010));
        assert_eq!(
            result(5).2.iter().filter(|c| **c == "IsSameObject").count(),
            4
        );
        assert_eq!(result(6).0, Ok(11));
        // (After the glue's own `IsInstanceOf` of the string argument.)
        assert_eq!(
            result(7).2,
            [
                "IsInstanceOf",
                "DeleteLocalRef",
                "DeleteGlobalRef",
                "NewGlobalRef"
            ]
        );
        assert_eq!(result(7).0, Ok(0));
        assert_eq!(result(8).0, Err("local reference table overflow"));
        assert_eq!(result(9).0, Ok(17));
        assert_eq!(result(10).0, Ok(1));
        // `GetEnv`: the version constants up to 1.6 and nothing else; `*penv` is NULL when
        // refused (`ver` adds 1000 to the error when it is not).
        for v in [
            0x10006,
            0x10004,
            0x10002,
            0x10001,
            0,
            7,
            0x10003,
            0x10005,
            0x10008,
            i32::MIN,
            -1,
        ] {
            let want = if matches!(v, 0x10001 | 0x10002 | 0x10004 | 0x10006) {
                0
            } else {
                JNI_EVERSION
            };
            assert_eq!(both("ver", "(I)I", v, false).0, Ok(want), "GetEnv({v:#x})");
        }
    });
    println!("cg-a64 jni round trip: the mock JVM and host.jni agree at the edges of JNI");
}

#[test]
fn jni_on_load_registers_exactly_the_natives() {
    let mut sim = Sim::new(&so(), Fault::None, 16384);
    assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
    // Each native once, by its unmangled name and the descriptor generated
    // from the Onuri signature, one `RegisterNatives` call per method.
    assert_eq!(
        sim.jvm.register_calls,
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
    assert_eq!(sim.jvm.natives.len(), 2);
    assert!(sim.jvm.pending.is_none());
    // One global reference: `java.lang.String`, which `echo`'s glue checks
    // its argument against.
    assert_eq!(sim.jvm.global_count(), 1);
    // The local references `JNI_OnLoad` leaves fit what it asked for.
    let cap = sim.jvm.capacity.unwrap() as usize;
    let live = sim.jvm.refs.values().filter(|(_, g)| !g).count();
    assert!(live <= cap, "{live} locals, capacity {cap}");
    // Every check comes before the first registration (RFC-0011 4.5, B5-2).
    let first_reg = sim
        .jvm
        .calls
        .iter()
        .position(|c| *c == "RegisterNatives")
        .unwrap();
    let last_check = sim
        .jvm
        .calls
        .iter()
        .rposition(|c| {
            matches!(
                *c,
                "GetMethodID"
                    | "GetStaticMethodID"
                    | "CallObjectMethodA"
                    | "ToReflectedMethod"
                    | "NewGlobalRef"
            )
        })
        .unwrap();
    assert!(last_check < first_reg, "{:?}", sim.jvm.calls);
    // `loaded()` is true once it is bound.
    let r = sim.call_static(ECHO_CLASS, "loaded", "()Z", &[]).unwrap();
    assert_eq!(r & 0xff, 1);
}

#[test]
fn jni_on_load_negotiates_the_version() {
    let file = so();
    // A JVM that refuses 1.6, gives no JNIEnv, or has no GetEnv: the load
    // fails with JNI_ERR before any other call, and nothing is bound.
    for fault in [
        Fault::GetEnvVersion,
        Fault::GetEnvNull,
        Fault::GetEnvMissing,
    ] {
        let mut sim = Sim::new(&file, fault, 16384);
        assert_eq!(sim.on_load().unwrap(), JNI_ERR, "{fault:?}");
        assert!(sim.jvm.natives.is_empty());
        assert!(
            sim.jvm.calls.iter().all(|c| *c == "GetEnv"),
            "{:?}",
            sim.jvm.calls
        );
    }
}

/// A load that must fail: `JNI_ERR`, a pending exception for
/// `System.loadLibrary` to throw, and (`bound_before`) whether a class was
/// registered before the failure.
fn load_fails(sim: &mut Sim, bound_before: bool) -> (String, String) {
    assert_eq!(sim.on_load().unwrap(), JNI_ERR);
    // Nothing stays bound, the failure path unregistered what it bound, and
    // a load that failed before it published its cached classes deleted them
    // (ADR-0031 section 6).
    assert!(sim.jvm.natives.is_empty(), "{:?}", sim.jvm.natives);
    if bound_before {
        assert!(!sim.jvm.unregistered.is_empty());
    } else {
        assert!(sim.jvm.unregistered.is_empty());
        assert_eq!(sim.jvm.global_count(), 0);
    }
    pending(&sim.jvm).expect("a cause is pending for Java")
}

#[test]
fn class_loaders_that_are_not_the_apps_fail_the_load() {
    let file = so();
    // The boot loader (`getClassLoader()` is null), HotSpot's platform
    // loader, and ART's `BootClassLoader` (attack: class-loader confusion).
    for (loader, art, what) in [
        (0, false, "boot class loader"),
        (PLATFORM, false, "platform class loader"),
        (ART_BOOT, true, "platform class loader"),
    ] {
        let mut model = if art { Model::art() } else { Model::hotspot() };
        model.class_mut(ECHO_CLASS).loader = loader;
        let mut sim = Sim::with(&file, Fault::None, model, 16384);
        let (c, msg) = load_fails(&mut sim, false);
        assert_eq!(c, "java/lang/IllegalStateException");
        assert!(
            msg.contains(what) && msg.contains("dev.onuri.jni.Echo"),
            "{msg}"
        );
        assert!(!sim.jvm.calls.contains(&"RegisterNatives"));
    }
    // ART with the app's loader: no `getPlatformClassLoader`, whose
    // `NoSuchMethodError` the probe clears; the load succeeds.
    let mut sim = Sim::with(&file, Fault::None, Model::art(), 16384);
    assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
    assert_eq!(sim.jvm.natives.len(), 2);
    // A probe that fails with anything else fails the load (fail closed):
    // the `OutOfMemoryError` is what Java sees.
    let mut sim = Sim::new(&file, Fault::ProbeOom, 16384);
    let (c, _) = load_fails(&mut sim, false);
    assert_eq!(c, "java/lang/OutOfMemoryError");
}

#[test]
fn a_java_declaration_that_differs_fails_the_load() {
    let file = so();
    type Change = Box<dyn Fn(&mut JClass)>;
    let cases: Vec<(&str, Change)> = vec![
        (
            "an instance method",
            Box::new(|c: &mut JClass| c.methods[1].2 = false),
        ),
        (
            "another descriptor",
            Box::new(|c: &mut JClass| {
                c.methods[1].1 = "(Ljava/lang/Object;)Ljava/lang/String;".into()
            }),
        ),
        (
            "no such method",
            Box::new(|c: &mut JClass| {
                c.methods.remove(1);
            }),
        ),
    ];
    for (what, change) in cases {
        let mut model = Model::hotspot();
        change(model.class_mut(ECHO_CLASS));
        let mut sim = Sim::with(&file, Fault::None, model, 16384);
        // `GetStaticMethodID` finds nothing: its `NoSuchMethodError` is what
        // `System.loadLibrary` throws, before any registration.
        let (c, _) = load_fails(&mut sim, false);
        assert_eq!(c, "java/lang/NoSuchMethodError", "{what}");
        assert!(!sim.jvm.calls.contains(&"RegisterNatives"), "{what}");
    }
}

#[test]
fn an_inherited_native_fails_the_load() {
    // `echo` is a native of a superclass: `GetStaticMethodID` and HotSpot's
    // `RegisterNatives` both find it through `Echo`, which would bind a
    // method of a class the checks never looked at. The target class itself
    // must declare it.
    let mut model = Model::hotspot();
    let mut sup = app_class("dev/onuri/jni/Base", &[("echo", ECHO_DESC, true, true)]);
    sup.loader = 0;
    model.classes.push(sup);
    let echo = model.class_mut(ECHO_CLASS);
    echo.methods.remove(1);
    echo.sup = Some("dev/onuri/jni/Base".into());
    let mut sim = Sim::with(&so(), Fault::None, model, 16384);
    let (c, msg) = load_fails(&mut sim, false);
    assert_eq!(c, "java/lang/IllegalStateException");
    assert!(msg.contains("inherited"), "{msg}");
    assert!(!sim.jvm.calls.contains(&"RegisterNatives"));
}

#[test]
fn a_failed_registration_unregisters_what_was_bound() {
    let file = so();
    // `echo` is not `native` in Java: `loaded` is bound first, then
    // `RegisterNatives` of `echo` fails. The failure path unregisters
    // `Echo`, makes no call with the exception pending (the mock refuses
    // one), and throws the `NoSuchMethodError` again.
    let mut model = Model::hotspot();
    model.class_mut(ECHO_CLASS).methods[1].3 = false;
    let mut sim = Sim::with(&file, Fault::None, model, 16384);
    let (c, _) = load_fails(&mut sim, true);
    assert_eq!(c, "java/lang/NoSuchMethodError");
    assert_eq!(sim.jvm.unregistered, [ECHO_CLASS]);
    // The cached `String` class stays: `loaded` was bound and may run.
    assert_eq!(sim.jvm.global_count(), 1);
    // A failure of the first registration keeps it too: the class was
    // published before the registrations, and a published reference is
    // never deleted (a native that an earlier or a concurrent load of the
    // image bound may be reading it). The next load uses it again.
    let mut sim = Sim::new(&file, Fault::RegisterFailsAt(0), 16384);
    assert_eq!(sim.on_load().unwrap(), JNI_ERR);
    assert_eq!(pending(&sim.jvm).unwrap().0, "java/lang/NoSuchMethodError");
    assert!(sim.jvm.natives.is_empty() && sim.jvm.unregistered.is_empty());
    assert_eq!(sim.jvm.global_count(), 1);
    sim.jvm.pending = None;
    sim.jvm.fault = Fault::None;
    assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
    assert_eq!(sim.jvm.global_count(), 1);
    // `UnregisterNatives` unbinds every native of the class, also one that
    // another library bound (RFC-0011 Android step 3 note): stated here.
    let mut model = Model::hotspot();
    model
        .class_mut(ECHO_CLASS)
        .methods
        .push(("other".into(), "()V".into(), true, true));
    model.class_mut(ECHO_CLASS).methods[1].3 = false;
    let mut sim = Sim::with(&file, Fault::None, model, 16384);
    sim.jvm
        .natives
        .insert((ECHO_CLASS.into(), "other".into(), "()V".into()), 0x1234);
    load_fails(&mut sim, true);
    assert!(sim.jvm.natives.is_empty());
}

#[test]
fn every_failing_jni_call_in_jni_on_load_fails_the_load() {
    let file = so();
    // Every class lookup, and every entry the load uses being NULL: the load
    // fails, with a cause pending, and never calls with one pending.
    for c in [
        "java/lang/Class",
        "java/lang/reflect/Method",
        "java/lang/ClassLoader",
        ECHO_CLASS,
        "java/lang/String",
    ] {
        let mut sim = Sim::new(&file, Fault::NoClass(c), 16384);
        let (k, _) = load_fails(&mut sim, false);
        assert_eq!(k, "java/lang/NoClassDefFoundError", "{c}");
    }
    for e in [
        "FindClass",
        "GetMethodID",
        "GetStaticMethodID",
        "CallObjectMethodA",
        "ToReflectedMethod",
        "IsSameObject",
        "IsInstanceOf",
        "ExceptionCheck",
        "ExceptionOccurred",
        "NewGlobalRef",
        "EnsureLocalCapacity",
        "RegisterNatives",
    ] {
        let mut sim = Sim::new(&file, Fault::NullEntry(e), 16384);
        assert_eq!(sim.on_load().unwrap(), JNI_ERR, "{e}");
        assert!(sim.jvm.natives.is_empty(), "{e}");
        assert!(!sim.jvm.calls.contains(&e), "{e}");
    }
}

#[test]
fn null_jstring_gives_null_without_a_jni_call() {
    let mut sim = Sim::loaded_echo(&so(), Fault::None);
    assert_eq!(sim.echo(0).unwrap(), 0);
    assert!(sim.jvm.calls.is_empty() && sim.jvm.pending.is_none());
}

#[test]
fn an_object_of_another_class_is_refused_before_onuri_runs() {
    // Java declares `echo(String)`, but raw JNI or reflection can pass any
    // object: the glue checks it with `IsInstanceOf` (RFC-0011 4.5, U5-1).
    let mut sim = Sim::loaded_echo(&so(), Fault::None);
    let o = sim.jvm.local(Obj::Other("java/lang/Integer".into()));
    assert_eq!(sim.echo(o).unwrap(), 0);
    iae(
        &sim.jvm,
        "onuri: parameter `s` of dev.onuri.jni.Echo.echo is not a java.lang.String",
    );
    // The glue asks for room for the class reference it makes (ADR-0041 decision 2).
    assert_eq!(
        sim.jvm.calls,
        [
            "IsInstanceOf",
            "EnsureLocalCapacity",
            "FindClass",
            "ThrowNew"
        ]
    );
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
        if n < 0 {
            // No string has a negative length: `jni::read_str` gives
            // `Err(JniError::Version)` and the glue throws (RFC-0011 4.7).
            assert_eq!(
                pending(&jvm),
                Some((
                    "java/lang/IllegalStateException".to_string(),
                    "onuri: JniError::Version".to_string()
                ))
            );
        } else {
            iae(&jvm, "onuri: string longer than 1024 UTF-16 units");
        }
        assert!(!jvm.calls.contains(&"GetStringRegion"), "{n}");
    }
    // Shorter than the string: GetStringRegion copies that prefix.
    let (r, jvm) = echo_once(&file, &[0x61, 0x62, 0x63], Fault::LengthIs(2));
    let r = r.unwrap();
    assert_eq!(jvm.obj(r, "result").unwrap(), Obj::Str(vec![0x61, 0x62]));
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
        // The mock fails the test if any call but the exempt ones follows:
        // `Err(JniError::Exception)` with one pending adds only the glue's
        // `ExceptionCheck`.
        assert_eq!(r.unwrap(), 0, "{fault:?}");
        assert_eq!(pending(&jvm).unwrap().0, class, "{fault:?}");
        assert_eq!(jvm.calls.last(), Some(&"ExceptionCheck"), "{fault:?}");
    }
}

#[test]
fn a_null_table_entry_stops_the_program_before_the_call() {
    let file = so();
    // (A NULL entry that `JNI_OnLoad` needs fails the load first: below.)
    // `std::jni` never calls through a NULL slot and never goes on without the
    // function: it traps (`jni_no_function`, ADR-0037). A JVM's table has every entry;
    // this is what a broken one gets instead of a jump to address 0.
    for e in [
        "GetStringLength",
        "GetStringRegion",
        "NewString",
        "IsAssignableFrom",
        "ThrowNew",
    ] {
        let units: &[u16] = if matches!(e, "ThrowNew" | "IsAssignableFrom") {
            &[0xDC00]
        } else {
            &[0x41]
        };
        let (r, jvm) = echo_once(&file, units, Fault::NullEntry(e));
        let err = r.unwrap_err();
        assert!(err.contains("trap"), "{e}: {err}");
        assert!(!jvm.calls.contains(&e), "{e}");
    }
}

#[test]
fn echo_is_safe_code_on_std_jni() {
    // RFC-0011 core step 5: the 1c library has no `unsafe`, declares no part of the
    // `JNIEnv` table and reads no handle's reference. The slots `std::jni` calls come from
    // the frontend's table (`ENV_FNS`, compared with jni.h below), and the mock dispatches
    // by slot, so a wrong index is a call of another function.
    let code: String = ECHO
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    for banned in ["unsafe", "layout(c)", ".raw", "functions", "jnix_", "JniX"] {
        assert!(!code.contains(banned), "echo.onu has `{banned}`");
    }
    for used in ["jni::read_str(", "jni::new_str(", "jni::throw_new("] {
        assert!(code.contains(used), "echo.onu calls `{used}`");
    }
    // What one echo of text calls, in order: each `std::jni` function starts with the check
    // of RFC-0011 4.7; the copy is checked before the bytes are decoded.
    let (r, jvm) = echo_once(&so(), &[0xD55C, 0xAE00], Fault::None);
    assert_ne!(r.unwrap(), 0);
    assert_eq!(
        jvm.calls,
        [
            "IsInstanceOf",
            "ExceptionCheck",
            "GetStringLength",
            "GetStringRegion",
            "ExceptionCheck",
            "ExceptionCheck",
            "NewString"
        ]
    );
    // And one refusal: room for the two class references is asked for (ADR-0041), the class
    // is looked up, checked to be a `Throwable`, thrown, and the two references are deleted.
    let (r, jvm) = echo_once(&so(), &[0xDC00], Fault::None);
    assert_eq!(r.unwrap(), 0);
    assert_eq!(
        jvm.calls,
        [
            "IsInstanceOf",
            "ExceptionCheck",
            "GetStringLength",
            "GetStringRegion",
            "ExceptionCheck",
            "ExceptionCheck",
            "EnsureLocalCapacity",
            "FindClass",
            "FindClass",
            "IsAssignableFrom",
            "ThrowNew",
            "DeleteLocalRef",
            "DeleteLocalRef",
            "ExceptionCheck"
        ]
    );
}

#[test]
fn jni_table_layout_matches_the_jdk() {
    // The indices the frontend's generated glue, this file and echo.onu use
    // are jni.h's. Where a JDK is installed, read its jni.h and compare every
    // entry.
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
// The export form beyond `echo`: small libraries, each loaded on the mock.

/// Builds `src` and loads it with `classes` added to the HotSpot model.
fn lib(src: &str, classes: Vec<JClass>) -> Sim {
    let file = build_as(src, "libonuri_t.so").file;
    let mut model = Model::hotspot();
    model.classes.extend(classes);
    Sim::with(&file, Fault::None, model, 16384)
}

#[test]
fn err_without_a_pending_exception_throws_illegal_state() {
    // RFC-0011 4.7: Java never gets a silent 0 or null.
    let src = r#"
#[export(jni = "dev.onuri.jni.E.f")]
pub fn f(env: &Env, cls: &JClass, k: i32) -> Result<i32, JniError> {
    if k == 0 { return Err(JniError::Version); }
    if k == 1 { return Err(JniError::Exception); }
    return Ok(k + 1);
}
"#;
    let mut sim = lib(
        src,
        vec![app_class("dev/onuri/jni/E", &[("f", "(I)I", true, true)])],
    );
    assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
    let r = sim
        .call_static("dev/onuri/jni/E", "f", "(I)I", &[JUNK | 41])
        .unwrap();
    assert_eq!(
        r as u32, 42,
        "the `jint` argument is extended from its low 32 bits"
    );
    for (k, variant) in [(0, "Version"), (1, "Exception")] {
        let r = sim
            .call_static("dev/onuri/jni/E", "f", "(I)I", &[k])
            .unwrap();
        assert_eq!(r as u32, 0);
        assert_eq!(
            pending(&sim.jvm),
            Some((
                "java/lang/IllegalStateException".into(),
                format!("onuri: JniError::{variant}")
            ))
        );
        sim.jvm.pending = None;
    }
}

#[test]
fn a_jboolean_other_than_0_or_1_traps() {
    let src = r#"
#[export(jni = "dev.onuri.jni.B.f")]
pub fn f(env: &Env, cls: &JClass, b: bool) -> bool {
    return !b;
}
"#;
    let mut sim = lib(
        src,
        vec![app_class("dev/onuri/jni/B", &[("f", "(Z)Z", true, true)])],
    );
    assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
    assert_eq!(
        sim.call_static("dev/onuri/jni/B", "f", "(Z)Z", &[1])
            .unwrap()
            & 0xff,
        0
    );
    // Junk above the byte is not part of a `jboolean`.
    assert_eq!(
        sim.call_static("dev/onuri/jni/B", "f", "(Z)Z", &[JUNK])
            .unwrap()
            & 0xff,
        1
    );
    let e = sim
        .call_static("dev/onuri/jni/B", "f", "(Z)Z", &[2])
        .unwrap_err();
    assert!(e.contains("boundary_bool"), "{e}");
}

#[test]
fn a_null_jnienv_traps() {
    let mut sim = Sim::loaded_echo(&so(), Fault::None);
    let f = sim.native(ECHO_CLASS, "loaded", "()Z").unwrap();
    let e = sim.call_at(f, &[0, 0]).unwrap_err();
    assert!(e.contains("boundary_null"), "{e}");
}

#[test]
fn instance_natives_overloads_and_modified_utf8_names() {
    // An instance native (`GetMethodID`), two overloads of one name (two
    // targets, RFC-0011 4.5), a method name outside the BMP (registered in
    // Modified UTF-8: two 3-byte surrogates), every primitive type, and
    // `JObject` parameters, which are not checked.
    let src = r#"
#[export(jni = "dev.onuri.jni.U.g")]
pub fn g1(env: &Env, this: &JObject, x: i32) -> i32 { return x + 1; }
#[export(jni = "dev.onuri.jni.U.g")]
pub fn g2(env: &Env, this: &JObject, x: i64) -> i64 { return x + 2; }
#[export(jni = "dev.onuri.jni.U.f𠀀")]
pub fn h(env: &Env, cls: &JClass, a: i8, b: i16, c: u16, d: bool, o: Option<&JObject>, s: Option<&JString>) -> Option<&JObject> {
    return o;
}
"#;
    let hdesc = "(BSCZLjava/lang/Object;Ljava/lang/String;)Ljava/lang/Object;";
    let mut sim = lib(
        src,
        vec![app_class(
            "dev/onuri/jni/U",
            &[
                ("g", "(I)I", false, true),
                ("g", "(J)J", false, true),
                ("f𠀀", hdesc, true, true),
            ],
        )],
    );
    assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
    let names: Vec<(String, String)> = sim
        .jvm
        .register_calls
        .iter()
        .flat_map(|(_, l)| l.clone())
        .collect();
    assert_eq!(
        names,
        [
            ("g".to_string(), "(I)I".to_string()),
            ("g".into(), "(J)J".into()),
            ("f𠀀".into(), hdesc.into())
        ]
    );
    let u = "dev/onuri/jni/U";
    let this = sim.jvm.local(Obj::Other(u.into()));
    let f = sim.native(u, "g", "(J)J").unwrap();
    assert_eq!(sim.call_at(f, &[ENV, this, 40]).unwrap(), 42);
    let o = sim.jvm.local(Obj::Other("java/lang/Integer".into()));
    let s = sim.jvm.string(&[0x61]);
    let r = sim
        .call_static(u, "f𠀀", hdesc, &[1, 2, 3, 1, o, s])
        .unwrap();
    assert_eq!(r, o);
    assert!(sim.jvm.pending.is_none());
    // The `JString` parameter is checked, the `JObject` one is not.
    assert_eq!(sim.jvm.calls, ["IsInstanceOf"]);
}

#[test]
fn natives_of_two_classes_share_one_loader() {
    let src = r#"
#[export(jni = "dev.onuri.jni.A.f")]
pub fn fa(env: &Env, cls: &JClass) -> i32 { return 1; }
#[export(jni = "dev.onuri.jni.B.f")]
pub fn fb(env: &Env, cls: &JClass) -> i32 { return 2; }
"#;
    let classes = || {
        vec![
            app_class("dev/onuri/jni/A", &[("f", "()I", true, true)]),
            app_class("dev/onuri/jni/B", &[("f", "()I", true, true)]),
        ]
    };
    let mut sim = lib(src, classes());
    assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
    assert_eq!(sim.jvm.natives.len(), 2);
    // B in another app loader: the load fails before any registration.
    let mut cs = classes();
    cs[1].loader = APP2;
    let mut sim = lib(src, cs);
    let (c, msg) = load_fails(&mut sim, false);
    assert_eq!(c, "java/lang/IllegalStateException");
    assert!(msg.contains("another class loader"), "{msg}");
}

/// The global references of the mock, sorted.
fn globals(jvm: &Jvm) -> Vec<u64> {
    let mut g: Vec<u64> = jvm
        .refs
        .iter()
        .filter(|(_, v)| v.1)
        .map(|(k, _)| *k)
        .collect();
    g.sort();
    g
}

#[test]
fn a_second_load_that_fails_keeps_the_classes_of_the_first() {
    // Review of #171 (B1). HotSpot calls `JNI_OnLoad` again on the same image
    // when the file is loaded under a second name (a hard link) or by a
    // second class loader. That load failed before any registration and
    // deleted the cached `String` class, which the natives the first load
    // bound still read: `echo` then refused a valid `String` through a dead
    // global reference.
    let mut sim = Sim::new(&so(), Fault::None, 16384);
    assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
    let before = globals(&sim.jvm);
    assert_eq!(before.len(), 1);
    type Fail = Box<dyn Fn(&mut Jvm)>;
    let failures: Vec<Fail> = vec![
        // Before the class checks are done.
        Box::new(|j| j.model.class_mut(ECHO_CLASS).loader = PLATFORM),
        Box::new(|j| j.fault = Fault::NoClass("java/lang/reflect/Method")),
        // At the first registration, and at the second.
        Box::new(|j| j.fault = Fault::RegisterFailsAt(j.register_calls.len())),
        Box::new(|j| j.fault = Fault::RegisterFailsAt(j.register_calls.len() + 1)),
    ];
    for (k, fail) in failures.iter().enumerate() {
        let model = sim.jvm.model.clone();
        fail(&mut sim.jvm);
        sim.jvm.calls.clear();
        assert_eq!(sim.on_load().unwrap(), JNI_ERR, "{k}");
        assert!(pending(&sim.jvm).is_some(), "{k}");
        sim.jvm.pending = None;
        sim.jvm.fault = Fault::None;
        sim.jvm.model = model;
        // The reference the first load published is the one still live: not
        // deleted, not replaced.
        assert_eq!(globals(&sim.jvm), before, "{k}");
        assert!(!sim.jvm.calls.contains(&"DeleteGlobalRef"), "{k}");
        assert!(!sim.jvm.calls.contains(&"NewGlobalRef"), "{k}");
        // A failed registration unregistered the class (the natives are
        // unbound: Java gets `UnsatisfiedLinkError`, nothing dangles). The
        // glue of a thread already inside a native still has its class.
        let f = match sim.native(ECHO_CLASS, "echo", ECHO_DESC) {
            Some(f) => f,
            None => {
                assert!(k >= 2, "{k}");
                assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
                sim.native(ECHO_CLASS, "echo", ECHO_DESC).unwrap()
            }
        };
        let s = sim.jvm.string(&[0x61]);
        let c = sim.jvm.local(Obj::Class(ECHO_CLASS.into()));
        sim.jvm.calls.clear();
        let r = sim.call_at(f, &[ENV, c, s]).unwrap();
        assert!(sim.jvm.pending.is_none(), "{k}: {:?}", sim.jvm.pending);
        assert_eq!(sim.jvm.obj(r, "echo").unwrap(), Obj::Str(vec![0x61]), "{k}");
        // And an object of another class is still refused.
        let o = sim.jvm.local(Obj::Other("java/lang/Integer".into()));
        assert_eq!(sim.echo(o).unwrap(), 0, "{k}");
        iae(
            &sim.jvm,
            "onuri: parameter `s` of dev.onuri.jni.Echo.echo is not a java.lang.String",
        );
        sim.jvm.pending = None;
    }
    assert_eq!(globals(&sim.jvm), before);
}

#[test]
fn a_second_load_uses_the_cached_classes_again() {
    // Review of #171 (N4): every further load made new global references
    // and dropped the old ones without deleting them (1, 2, 3, … per class).
    let mut sim = Sim::new(&so(), Fault::None, 16384);
    assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
    let before = globals(&sim.jvm);
    for _ in 0..3 {
        sim.jvm.calls.clear();
        assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
        assert_eq!(globals(&sim.jvm), before);
        assert!(!sim.jvm.calls.contains(&"NewGlobalRef"));
        assert!(!sim.jvm.calls.contains(&"DeleteGlobalRef"));
        // The natives are registered again, to the same code: a second class
        // loader's `Echo` is another class that needs its own binding.
        assert_eq!(sim.jvm.natives.len(), 2);
        let s = sim.jvm.string(&[0x62]);
        let r = sim.echo(s).unwrap();
        assert_eq!(sim.jvm.obj(r, "echo").unwrap(), Obj::Str(vec![0x62]));
    }
}

#[test]
fn a_failed_load_deletes_only_the_references_it_made() {
    // Two cached classes (`String`, `Throwable`). The second `NewGlobalRef`
    // fails: the first reference was made by this load and never published,
    // so this load deletes it; the next load starts clean.
    let src = r#"
#[export(jni = "dev.onuri.jni.T.f")]
pub fn f(env: &Env, cls: &JClass, s: Option<&JString>, t: Option<&JThrowable>) -> i32 {
    return 7;
}
"#;
    let d = "(Ljava/lang/String;Ljava/lang/Throwable;)I";
    let class = || vec![app_class("dev/onuri/jni/T", &[("f", d, true, true)])];
    let mut sim = lib(src, class());
    sim.jvm.fault = Fault::GlobalRefOomAt(1);
    let (c, _) = load_fails(&mut sim, false);
    assert_eq!(c, "java/lang/OutOfMemoryError");
    assert_eq!(
        sim.jvm
            .calls
            .iter()
            .filter(|c| **c == "DeleteGlobalRef")
            .count(),
        1
    );
    sim.jvm.pending = None;
    sim.jvm.fault = Fault::None;
    assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
    let two = globals(&sim.jvm);
    assert_eq!(two.len(), 2);
    // A later load that fails the same way makes no reference at all (both
    // are published) and deletes none.
    sim.jvm.fault = Fault::GlobalRefOomAt(0);
    assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
    assert_eq!(globals(&sim.jvm), two);
    sim.jvm.fault = Fault::None;
    let s = sim.jvm.string(&[0x61]);
    let t = sim
        .jvm
        .local(Obj::Throwable("java/lang/Error".into(), "x".into()));
    assert_eq!(
        sim.call_static("dev/onuri/jni/T", "f", d, &[s, t]).unwrap() as u32,
        7
    );
    assert_eq!(sim.jvm.calls, ["IsInstanceOf", "IsInstanceOf"]);
    // Wrong way round: refused against the right cached class each.
    assert_eq!(
        sim.call_static("dev/onuri/jni/T", "f", d, &[t, s]).unwrap() as u32,
        0
    );
    iae(
        &sim.jvm,
        "onuri: parameter `s` of dev.onuri.jni.T.f is not a java.lang.String",
    );
}

#[test]
fn float_and_double_natives_round_trip() {
    // Review of #171 (N1): `f32`/`f64` natives did not compile (the glue's
    // hygiene renamed the type names), so "every primitive type" had no
    // float or double behind it. AAPCS64: `jfloat`/`jdouble` arguments in
    // V0.., integers and references in X2.., the result in V0. The mock
    // overwrites V0-V7 and V16-V31 in every JNI call, so a float that the
    // glue keeps across `IsInstanceOf` or `ThrowNew` must be saved.
    let src = r#"
#[export(jni = "dev.onuri.jni.F.f")]
pub fn f(env: &Env, cls: &JClass, x: f32, k: i32, y: f64) -> f64 {
    return (x as f64) + y + (k as f64);
}
#[export(jni = "dev.onuri.jni.F.g")]
pub fn g(env: &Env, cls: &JClass, x: f32, s: Option<&JString>) -> f32 {
    return x + 1.0f32;
}
#[export(jni = "dev.onuri.jni.F.h")]
pub fn h(env: &Env, this: &JObject, x: f64) -> Result<f64, JniError> {
    if x < 0.0f64 { return Err(JniError::Version); }
    return Ok(x * 2.0f64);
}
"#;
    let c = "dev/onuri/jni/F";
    let gd = "(FLjava/lang/String;)F";
    let mut sim = lib(
        src,
        vec![app_class(
            c,
            &[
                ("f", "(FID)D", true, true),
                ("g", gd, true, true),
                ("h", "(D)D", false, true),
            ],
        )],
    );
    assert_eq!(sim.on_load().unwrap() as u64, JNI_VERSION_1_6);
    let regs: Vec<(String, String)> = sim
        .jvm
        .register_calls
        .iter()
        .flat_map(|(_, l)| l.clone())
        .collect();
    assert_eq!(
        regs,
        [
            ("f".to_string(), "(FID)D".to_string()),
            ("g".into(), gd.into()),
            ("h".into(), "(D)D".into())
        ]
    );
    // Junk above the 32 bits of a `jfloat` and of a `jint`.
    sim.m.vreg[0] = (1.5f32).to_bits() as u64 | JUNK;
    sim.m.vreg[1] = (2.25f64).to_bits();
    sim.call_static(c, "f", "(FID)D", &[JUNK | 7]).unwrap();
    assert_eq!(f64::from_bits(sim.m.vreg[0]), 10.75);
    // A float kept across the glue's `IsInstanceOf`.
    let s = sim.jvm.string(&[0x61]);
    sim.m.vreg[0] = (1.5f32).to_bits() as u64;
    sim.call_static(c, "g", gd, &[s]).unwrap();
    assert_eq!(sim.jvm.calls, ["IsInstanceOf"]);
    assert_eq!(f32::from_bits(sim.m.vreg[0] as u32), 2.5);
    // A refused object: 0.0 and `IllegalArgumentException`.
    let o = sim.jvm.local(Obj::Other("java/lang/Integer".into()));
    sim.m.vreg[0] = (1.5f32).to_bits() as u64;
    sim.call_static(c, "g", gd, &[o]).unwrap();
    assert_eq!(f32::from_bits(sim.m.vreg[0] as u32), 0.0);
    iae(
        &sim.jvm,
        "onuri: parameter `s` of dev.onuri.jni.F.g is not a java.lang.String",
    );
    sim.jvm.pending = None;
    // An instance native with `Result`: `Ok`, then `Err` (0.0 and
    // `IllegalStateException`), NaN and -0.0 bit for bit.
    let h = sim.native(c, "h", "(D)D").unwrap();
    let this = sim.jvm.local(Obj::Other(c.into()));
    for (x, want) in [
        (4.0f64, 8.0f64),
        (-0.0, -0.0),
        (f64::INFINITY, f64::INFINITY),
    ] {
        sim.m.vreg[0] = x.to_bits();
        sim.call_at(h, &[ENV, this]).unwrap();
        assert_eq!(sim.m.vreg[0], want.to_bits(), "{x}");
        assert!(sim.jvm.pending.is_none());
    }
    sim.m.vreg[0] = f64::NAN.to_bits();
    sim.call_at(h, &[ENV, this]).unwrap();
    assert!(f64::from_bits(sim.m.vreg[0]).is_nan());
    sim.m.vreg[0] = (-4.0f64).to_bits();
    sim.call_at(h, &[ENV, this]).unwrap();
    assert_eq!(sim.m.vreg[0], 0);
    assert_eq!(
        pending(&sim.jvm),
        Some((
            "java/lang/IllegalStateException".to_string(),
            "onuri: JniError::Version".to_string()
        ))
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
    // The natives in registration order, as the generated `JNI_OnLoad` binds
    // them: the host calls them by that order.
    let order: Vec<(String, String)> = onuri_interp::front::jni::registrations_of(ECHO).unwrap();
    assert_eq!(
        order,
        [
            ("dev.onuri.jni.Echo.loaded".to_string(), "()Z".to_string()),
            ("dev.onuri.jni.Echo.echo".into(), ECHO_DESC.into())
        ]
    );
    let elf = host::build(&so, &cases, |n| exports[n] - base + host::SO_BASE);
    (elf, cases.len())
}

/// What the host must print: `JNI_OnLoad`, two registrations, `loaded()`,
/// then one byte per case.
fn host_pass(n: usize) -> String {
    format!("{}\n", "P".repeat(3 + n))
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
// `JNI_OnLoad`, the corpus through `echo` under -Xcheck:jni, a library whose
// Java declaration differs (the load must fail, RFC-0011 Android step 3), and
// a library reloaded after its class loader was collected (B6-1). It needs an
// arm64 JVM, so it runs only with `ONURI_JNI_JVM=1` (the `a64-native` job on
// an arm64 runner). `ONURI_JNI_JAVA` and `ONURI_JNI_JAVAC` name the commands
// (default `java` and `javac`; `java` may be a wrapper that runs an arm64
// JDK under qemu-user).

/// A library whose `Bad.echo` returns `int` where Java declares `String`.
const BAD: &str = r#"
#[export(jni = "dev.onuri.jni.Bad.echo")]
pub fn echo(env: &Env, cls: &JClass, s: Option<&JString>) -> i32 { return 0; }
"#;

/// A library for the class-loader test: `Reload.ping()` is 7.
const RELOAD: &str = r#"
#[export(jni = "dev.onuri.jni.Reload.ping")]
pub fn ping(env: &Env, cls: &JClass) -> i32 { return 7; }
"#;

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
    std::fs::write(
        dir.join("lib").join("libonuri_jni_bad.so"),
        build_as(BAD, "libonuri_jni_bad.so").file,
    )
    .unwrap();
    std::fs::write(
        dir.join("lib").join("libonuri_jni_reload.so"),
        build_as(RELOAD, "libonuri_jni_reload.so").file,
    )
    .unwrap();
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
    let srcs = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/jni/java/dev/onuri/jni/");
    let classes = dir.join("classes");
    let st = std::process::Command::new(&javac)
        .args(["-d", classes.to_str().unwrap()])
        .args(["Echo.java", "Bad.java", "Reload.java"].map(|f| format!("{srcs}{f}")))
        .status()
        .expect("javac");
    assert!(st.success(), "javac failed");
    // `Reload` is loaded only by its own class loader, from its own
    // directory: move it out of the application class path.
    std::fs::create_dir_all(dir.join("reload/dev/onuri/jni")).unwrap();
    std::fs::rename(
        classes.join("dev/onuri/jni/Reload.class"),
        dir.join("reload/dev/onuri/jni/Reload.class"),
    )
    .unwrap();
    let out = std::process::Command::new(&java)
        .arg("-Xcheck:jni")
        .arg(format!("-Djava.library.path={}", dir.join("lib").display()))
        .args(["-cp", classes.to_str().unwrap(), "dev.onuri.jni.Echo"])
        .arg(dir.join("corpus.txt"))
        .arg(dir.join("reload"))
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
