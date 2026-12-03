//! `host.native_activity`: Android's NativeActivity as a C host (ADR-0010 criterion 1b,
//! domains/android/VALUES.md A1, A3, A4, A6; RFC-0014).
//!
//! The program is a C library (`front::compile_library`): it has no `#[entry]`. The host
//! calls its export `ANativeActivity_onCreate(activity, saved_state, saved_state_size)`,
//! which fills the callback table that `activity->callbacks` points at with the C addresses
//! of its other exports (`export_addr`). From then on the host calls only through that table,
//! as the Android framework does, and through the looper callback the program registers for
//! its input queue. The program reaches the host's C structs (`ANativeActivity`, the callback
//! table, a window's pixels) by address, as `Volatile` memory inside `unsafe` (RFC-0014): v0
//! has no `#[layout(c)]` structs or raw-pointer dereference yet (RFC-0011, blocked), and a
//! volatile access is one load or store of its width, which is exactly a C field access.
//!
//! The platform model ([`World`]) is written once and shared by every way of running the
//! program: [`NativeActivityHost`] runs it on the interpreter, and `cg-a64`'s test host runs
//! the `.so` that `cg_a64::lower::lower_so` builds on `a64-sim` with the same model behind
//! its stub `libandroid` and `liblog`. [`drive`] plays a [`Script`] through either, so the
//! two traces are comparable event by event.
//!
//! **Background threads (L2, ADR-0026).** The model also provides bionic's `pthread_create`,
//! `pthread_join`, `pipe`, `read`, `write` and `close` and the looper's `ALooper_addFd` and
//! `ALooper_removeFd`. A thread runs to completion at a [`Step::Work`] of the script, or inside
//! a `pthread_join` that waits for it ([`Reply::Run`]); the looper calls a watched pipe's
//! callback on the UI thread once the pipe holds data or its write end is closed. The window
//! and input-queue functions are UI-thread only, and after `onDestroy` no thread, descriptor
//! or looper registration may survive (A4).
//!
//! **C signatures.** The model holds the NDK's C signature of every function it provides
//! ([`SIGNATURES`]) and of every callback it calls ([`callback_sig`]). Both hosts check the
//! program's extern declarations against them before the first call ([`check_externs`]),
//! and the interpreter also checks each callback's parameter and result types. [`C::I32`]
//! is C `int`; [`C::Ptr`] is a pointer, a `size_t` or a handle (64 bits on arm64; `u64` or a
//! raw pointer in Onuri); [`C::Void`] is no result. The bits of an `int` argument or result
//! above bit 31 are unspecified in AAPCS64: [`drive`] passes junk there, and the native host
//! returns junk there.
//!
//! **Lifecycle rules (A4).** A window may be used only between its `onNativeWindowCreated`
//! and the return of its `onNativeWindowDestroyed`; when that callback returns, every
//! reference the program acquired must be released and no buffer may be locked, and the
//! window's pixel buffer is freed. The input queue must be detached when
//! `onInputQueueDestroyed` returns. After `onDestroy` nothing is left: no window reference,
//! no queue, and the activity and its callback table are freed. Any later access to freed C
//! memory fails. A breach is an error naming the rule.

use std::collections::{BTreeMap, VecDeque};

use crate::interp::{Ext, Host, Machine, Memory, Outcome, Val};
use crate::ir::{Module, Ty};

/// Slots of `ANativeActivityCallbacks` (android/native_activity.h), in order; each is a
/// 64-bit function pointer on arm64.
pub mod slot {
    pub const ON_START: u64 = 0;
    pub const ON_RESUME: u64 = 1;
    pub const ON_SAVE_INSTANCE_STATE: u64 = 2;
    pub const ON_PAUSE: u64 = 3;
    pub const ON_STOP: u64 = 4;
    pub const ON_DESTROY: u64 = 5;
    pub const ON_WINDOW_FOCUS_CHANGED: u64 = 6;
    pub const ON_NATIVE_WINDOW_CREATED: u64 = 7;
    pub const ON_NATIVE_WINDOW_RESIZED: u64 = 8;
    pub const ON_NATIVE_WINDOW_REDRAW_NEEDED: u64 = 9;
    pub const ON_NATIVE_WINDOW_DESTROYED: u64 = 10;
    pub const ON_INPUT_QUEUE_CREATED: u64 = 11;
    pub const ON_INPUT_QUEUE_DESTROYED: u64 = 12;
    pub const ON_CONTENT_RECT_CHANGED: u64 = 13;
    pub const ON_CONFIGURATION_CHANGED: u64 = 14;
    pub const ON_LOW_MEMORY: u64 = 15;
    pub const COUNT: u64 = 16;

    pub const NAMES: [&str; COUNT as usize] = [
        "onStart",
        "onResume",
        "onSaveInstanceState",
        "onPause",
        "onStop",
        "onDestroy",
        "onWindowFocusChanged",
        "onNativeWindowCreated",
        "onNativeWindowResized",
        "onNativeWindowRedrawNeeded",
        "onNativeWindowDestroyed",
        "onInputQueueCreated",
        "onInputQueueDestroyed",
        "onContentRectChanged",
        "onConfigurationChanged",
        "onLowMemory",
    ];

    pub fn name(k: u64) -> &'static str {
        NAMES.get(k as usize).copied().unwrap_or("?")
    }
}

/// Addresses of the host's C memory and handles. Handles point at nothing the program may
/// read: the program only passes them back.
pub mod addr {
    /// `ANativeActivity` (80 bytes; `callbacks` at offset 0).
    pub const ACTIVITY: u64 = 0x7100_0000;
    pub const ACTIVITY_SIZE: u64 = 80;
    /// `ANativeActivityCallbacks` (16 pointers).
    pub const CALLBACKS: u64 = 0x7100_1000;
    /// The `size_t` that `onSaveInstanceState` writes its state's size to.
    pub const SAVE_SIZE: u64 = 0x7100_2000;
    /// The pixels of window `k` (1-based): `WIDTH * HEIGHT` RGBA_8888 words, one page each.
    pub const PIXELS: u64 = 0x7200_0000;
    pub const PIXELS_STRIDE: u64 = 0x1000;
    /// Handles: `ANativeWindow*` of window `k` is `WINDOW + 0x100 * k`.
    pub const WINDOW: u64 = 0x7300_0000;
    pub const QUEUE: u64 = 0x7400_0000;
    pub const LOOPER: u64 = 0x7500_0000;
    /// `AInputEvent*` of event `k` is `EVENT + 0x100 * k`.
    pub const EVENT: u64 = 0x7600_0000;
    /// `pthread_t` of background thread `k` (1-based) is `THREAD + 0x100 * k`.
    pub const THREAD: u64 = 0x7700_0000;
}

/// A C parameter or result type of the model's functions and callbacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum C {
    /// `int` (32 bits; the upper half of its register is unspecified).
    I32,
    /// A pointer, a `size_t` or a handle: 64 bits on arm64.
    Ptr,
    /// `ssize_t` (64 bits, signed): `read` and `write` give -1 or a byte count.
    I64,
    /// `void`: no result.
    Void,
}

impl C {
    /// Whether an Onuri IR type passes or returns this C type on arm64.
    pub fn admits(self, t: &Ty) -> bool {
        match self {
            C::I32 => {
                *t == Ty::Int {
                    signed: true,
                    bits: 32,
                }
            }
            // A C function pointer (a thread's start routine) is a plain Onuri one: foreign
            // code may hand it any function, so it carries no capability (RFC-0011 4.2).
            C::Ptr => match t {
                Ty::Int {
                    signed: false,
                    bits: 64,
                }
                | Ty::Ptr { .. } => true,
                Ty::FnPtr(s) => !s.no_heap && !s.ui_thread,
                _ => false,
            },
            C::I64 => {
                *t == Ty::Int {
                    signed: true,
                    bits: 64,
                }
            }
            C::Void => *t == Ty::Unit,
        }
    }
}

/// The C functions of the model with their NDK signatures: stub `liblog` first, then stub
/// `libandroid` (android/log.h, native_window.h, looper.h, input.h).
pub const SIGNATURES: &[(&str, &[C], C)] = &[
    ("__android_log_write", &[C::I32, C::Ptr, C::Ptr], C::I32),
    ("ANativeWindow_acquire", &[C::Ptr], C::Void),
    ("ANativeWindow_release", &[C::Ptr], C::Void),
    ("ANativeWindow_lock", &[C::Ptr, C::Ptr, C::Ptr], C::I32),
    ("ANativeWindow_unlockAndPost", &[C::Ptr], C::I32),
    ("ALooper_forThread", &[], C::Ptr),
    (
        "AInputQueue_attachLooper",
        &[C::Ptr, C::Ptr, C::I32, C::Ptr, C::Ptr],
        C::Void,
    ),
    ("AInputQueue_detachLooper", &[C::Ptr], C::Void),
    ("AInputQueue_getEvent", &[C::Ptr, C::Ptr], C::I32),
    ("AInputQueue_preDispatchEvent", &[C::Ptr, C::Ptr], C::I32),
    (
        "AInputQueue_finishEvent",
        &[C::Ptr, C::Ptr, C::I32],
        C::Void,
    ),
    ("AInputEvent_getType", &[C::Ptr], C::I32),
    ("AMotionEvent_getAction", &[C::Ptr], C::I32),
    // android/looper.h: a file descriptor the UI looper watches (L2's result pipe).
    (
        "ALooper_addFd",
        &[C::Ptr, C::I32, C::I32, C::I32, C::Ptr, C::Ptr],
        C::I32,
    ),
    ("ALooper_removeFd", &[C::Ptr, C::I32], C::I32),
    // Stub `libc` (bionic's libc.so): a background thread and a pipe (L2).
    ("pipe", &[C::Ptr], C::I32),
    ("read", &[C::I32, C::Ptr, C::Ptr], C::I64),
    ("write", &[C::I32, C::Ptr, C::Ptr], C::I64),
    ("close", &[C::I32], C::I32),
    ("pthread_create", &[C::Ptr, C::Ptr, C::Ptr, C::Ptr], C::I32),
    ("pthread_join", &[C::Ptr, C::Ptr], C::I32),
];

/// The library that provides model function `name`, as the NDK's: `liblog.so`, `libc.so`
/// (bionic) or `libandroid.so`.
pub fn library(name: &str) -> &'static str {
    match name {
        "__android_log_write" => "liblog.so",
        "pipe" | "read" | "write" | "close" | "pthread_create" | "pthread_join" => "libc.so",
        _ => "libandroid.so",
    }
}

/// Model functions any thread may call; every other `libandroid` function is UI-thread only
/// in this model (the window and the input queue belong to the UI thread; A7). On a
/// background thread `ALooper_forThread` gives null: that thread has no looper.
fn any_thread(name: &str) -> bool {
    library(name) != "libandroid.so"
        || matches!(
            name,
            "ALooper_addFd" | "ALooper_removeFd" | "ALooper_forThread"
        )
}

/// A thread's start routine: `void* (*)(void*)`.
pub const START_SIG: (&[C], C) = (&[C::Ptr], C::Ptr);

/// The function `name` of `m` (an IR name, `@work`) may be a thread's start routine: it takes
/// and gives one pointer-sized value ([`START_SIG`]). A start routine of another type reads
/// junk (a `u32` parameter) or gives it back.
pub fn check_start(m: &Module, name: &str) -> Result<(), String> {
    let f = m
        .func(name)
        .ok_or_else(|| format!("the thread start `{name}` is not a function of the library"))?;
    // A `ui_thread` function runs only on the UI thread; as a start routine it would run UI
    // code on a background thread. The types forbid it through `unsafe fn` (no `ui_thread`
    // function converts to a plain pointer); the interim `export_addr` (a `u64`, inside
    // `unsafe`) can hide it, so the platform refuses it here (review of #154, N1).
    if f.attrs.ui_thread || f.attrs.entry {
        return Err(format!(
            "the thread start `{name}` is `#[cap(ui_thread)]`: it would run UI code on a background thread (A7)"
        ));
    }
    let (ps, r) = START_SIG;
    let ok = f.params.len() == 1 && ps[0].admits(&f.params[0].1) && r.admits(&f.ret);
    if !ok {
        return Err(format!(
            "the thread start `{name}` is {:?} -> {:?}, but `pthread_create` calls it as {ps:?} -> {r:?} (a C signature mismatch)",
            f.params.iter().map(|p| &p.1).collect::<Vec<_>>(),
            f.ret
        ));
    }
    Ok(())
}

/// The model's C signature of `name`.
pub fn signature(name: &str) -> Option<(&'static [C], C)> {
    SIGNATURES
        .iter()
        .find(|s| s.0 == name)
        .map(|&(_, p, r)| (p, r))
}

/// The C signature of a callback slot (android/native_activity.h).
pub fn callback_sig(s: u64) -> (&'static [C], C) {
    match s {
        slot::ON_SAVE_INSTANCE_STATE => (&[C::Ptr, C::Ptr], C::Ptr),
        slot::ON_WINDOW_FOCUS_CHANGED => (&[C::Ptr, C::I32], C::Void),
        slot::ON_NATIVE_WINDOW_CREATED
        | slot::ON_NATIVE_WINDOW_RESIZED
        | slot::ON_NATIVE_WINDOW_REDRAW_NEEDED
        | slot::ON_NATIVE_WINDOW_DESTROYED
        | slot::ON_INPUT_QUEUE_CREATED
        | slot::ON_INPUT_QUEUE_DESTROYED
        | slot::ON_CONTENT_RECT_CHANGED => (&[C::Ptr, C::Ptr], C::Void),
        _ => (&[C::Ptr], C::Void),
    }
}

/// `ANativeActivity_onCreate(ANativeActivity*, void* savedState, size_t savedStateSize)`.
pub const ON_CREATE_SIG: (&[C], C) = (&[C::Ptr, C::Ptr, C::Ptr], C::Void);
/// `ALooper_callbackFunc`: `int (*)(int fd, int events, void* data)`.
pub const LOOPER_CALLBACK_SIG: (&[C], C) = (&[C::I32, C::I32, C::Ptr], C::I32);

/// Every extern the program declares is a model function with the same C signature. A
/// mismatch (`AInputQueue_getEvent -> i64`) is the error an NDK link or call would not catch.
pub fn check_externs(m: &Module) -> Result<(), String> {
    for e in &m.externs {
        let name = e.name.trim_start_matches('@');
        let (ps, r) = signature(name)
            .ok_or_else(|| format!("extern `{name}` is not a function of the NDK model"))?;
        let ok = ps.len() == e.params.len()
            && ps.iter().zip(&e.params).all(|(c, t)| c.admits(t))
            && r.admits(&e.ret);
        if !ok {
            return Err(format!(
                "extern `{name}` is declared as {:?} -> {:?}; its C signature is {ps:?} -> {r:?}",
                e.params, e.ret
            ));
        }
    }
    Ok(())
}

/// The host calls the export `sym` through a table or looper slot whose C signature is
/// `sig`: the export must have that signature (an `int` flag taken as a `u64` reads junk).
/// Both hosts check it before every call.
pub fn check_callee(m: &Module, sym: &str, sig: (&[C], C)) -> Result<(), String> {
    let f = m
        .func(&format!("@{sym}"))
        .ok_or_else(|| format!("`{sym}` is not a function of the library"))?;
    let (ps, r) = sig;
    let ok = f.params.len() == ps.len()
        && f.params.iter().zip(ps).all(|((_, t), c)| c.admits(t))
        && r.admits(&f.ret);
    if !ok {
        return Err(format!(
            "`{sym}` is {:?} -> {:?}, but the host calls it as {ps:?} -> {r:?} (a C signature mismatch)",
            f.params.iter().map(|p| &p.1).collect::<Vec<_>>(),
            f.ret
        ));
    }
    Ok(())
}

/// Window size in pixels (a small screen keeps the pixel check cheap on the simulator).
pub const WIDTH: u32 = 8;
pub const HEIGHT: u32 = 4;
/// `WINDOW_FORMAT_RGBA_8888`.
pub const FORMAT_RGBA_8888: i32 = 1;
/// The most windows one script may create.
pub const MAX_WINDOWS: u64 = 8;

pub const AINPUT_EVENT_TYPE_KEY: i32 = 1;
pub const AINPUT_EVENT_TYPE_MOTION: i32 = 2;
pub const AMOTION_EVENT_ACTION_DOWN: i32 = 0;
pub const AMOTION_EVENT_ACTION_UP: i32 = 1;
/// `ALOOPER_EVENT_INPUT`.
pub const ALOOPER_EVENT_INPUT: u64 = 1;
/// The file descriptor the looper reports for the input queue (distinct from `ident`).
pub const QUEUE_FD: u64 = 37;
/// Junk the host puts in the unspecified upper half of an `int` argument (AAPCS64).
pub const JUNK_HI: u64 = 0xa5a5_5a5a_0000_0000;
/// `ALOOPER_EVENT_HANGUP`: the write end of a watched pipe is closed.
pub const ALOOPER_EVENT_HANGUP: u64 = 8;
/// `EAGAIN`, which `pthread_create` gives when the model runs out of threads.
pub const EAGAIN: u64 = 11;
/// Background threads alive (created and not joined) at once.
pub const MAX_THREADS: usize = 4;
/// The most bytes one `write` to a model pipe may carry (one message).
pub const MAX_WRITE: u64 = 64;
/// The first file descriptor the model hands out. Numbers are never reused, so a stale
/// descriptor is always caught (a kernel would hand the number to the next `pipe`).
pub const FIRST_FD: i32 = 40;

/// One step of a [`Script`]: a lifecycle callback through the table, or input. Input is
/// queued and delivered by the looper callback when the queue is attached, after any step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Create,
    Start,
    Resume,
    /// `onSaveInstanceState`: the host checks the returned state against its size.
    SaveState,
    Pause,
    Stop,
    /// `onWindowFocusChanged(activity, hasFocus)`.
    Focus(bool),
    WindowCreated,
    WindowResized,
    RedrawNeeded,
    WindowDestroyed,
    QueueCreated,
    QueueDestroyed,
    ConfigChanged,
    LowMemory,
    /// A touch: a DOWN and an UP motion event. Before the queue exists they wait for it.
    Touch,
    /// A key event that the IME consumes: `preDispatchEvent` gives nonzero, and the program
    /// must neither read nor finish it.
    ImeKey,
    Destroy,
    /// The oldest background thread that has not run yet runs to completion, on its own
    /// thread (L2). The looper then delivers what it posted, after this step as after any.
    Work,
    /// The same, but the thread finishes while the UI thread is busy: the looper delivers
    /// its result only after the next step's callback (which may be `onDestroy`).
    WorkUndelivered,
}

pub type Script = Vec<Step>;

/// The L1 script: create, show, touches (one before the input queue exists, delivered once
/// the program attaches it), a redraw, an IME key, a resize, configuration and low-memory
/// events, focus changes, background (save, window destroyed) and back, one more touch, then
/// the full teardown (ADR-0010 1b "survives pause and resume").
pub fn l1_script() -> Script {
    use Step::*;
    vec![
        Create,
        Start,
        Resume,
        WindowCreated,
        Focus(true),
        Touch,
        QueueCreated,
        RedrawNeeded,
        Touch,
        ImeKey,
        Touch,
        WindowResized,
        ConfigChanged,
        LowMemory,
        Focus(false),
        Pause,
        SaveState,
        Stop,
        WindowDestroyed,
        Start,
        Resume,
        WindowCreated,
        Touch,
        Pause,
        Stop,
        WindowDestroyed,
        QueueDestroyed,
        Destroy,
    ]
}

/// The A4 destroy variant: the activity is destroyed while it is still shown (resumed, with
/// a window and a queue). The framework tears down in its fixed order; afterwards no handle
/// may survive.
pub fn destroy_while_shown_script() -> Script {
    use Step::*;
    vec![
        Create,
        Start,
        Resume,
        WindowCreated,
        QueueCreated,
        Touch,
        Pause,
        Stop,
        WindowDestroyed,
        QueueDestroyed,
        Destroy,
    ]
}

/// The L2 script: jobs started by touches and finished by [`Step::Work`]; a touch while a
/// job is in flight; a result that arrives while paused (drawn on resume) and one that
/// arrives with no window (drawn when the next window comes); then the full teardown.
pub fn l2_script() -> Script {
    use Step::*;
    vec![
        Create,
        Start,
        Resume,
        WindowCreated,
        QueueCreated,
        Touch,
        Work,
        Touch,
        Touch,
        Work,
        Touch,
        Pause,
        Work,
        Resume,
        Touch,
        Pause,
        Stop,
        WindowDestroyed,
        Work,
        Start,
        Resume,
        WindowCreated,
        RedrawNeeded,
        Touch,
        Work,
        Pause,
        Stop,
        WindowDestroyed,
        QueueDestroyed,
        Destroy,
    ]
}

/// L2's A4 variant: the activity is destroyed while a job's thread has not run yet. The
/// thread runs inside `onDestroy`'s join; afterwards nothing survives.
pub fn l2_destroy_while_pending_script() -> Script {
    use Step::*;
    vec![
        Create,
        Start,
        Resume,
        WindowCreated,
        QueueCreated,
        Touch,
        Pause,
        Stop,
        WindowDestroyed,
        QueueDestroyed,
        Destroy,
    ]
}

/// L2's other A4 variant: the job's thread wrote its result while the UI thread was busy, and
/// the next callback is `onDestroy`: the result is never delivered to the destroyed activity.
pub fn l2_destroy_with_undelivered_result_script() -> Script {
    use Step::*;
    vec![
        Create,
        Start,
        Resume,
        WindowCreated,
        QueueCreated,
        Touch,
        Pause,
        Stop,
        WindowDestroyed,
        QueueDestroyed,
        WorkUndelivered,
        Destroy,
    ]
}

/// One entry of the trace: the event trace (callbacks the host made) and the framebuffer
/// log (each posted frame) in one sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ev {
    /// The host called this callback slot (or `onCreate`).
    Callback(&'static str),
    /// The table held no function for this slot, so the host skipped it.
    Skipped(&'static str),
    /// The looper called the input callback; it returned nonzero (keep) or 0 (unregister).
    Input {
        keep: bool,
    },
    Log(i32, String, String),
    Acquire(u32),
    Release(u32),
    /// A frame posted to window `window`, every pixel `color` (RGBA_8888 as a little-endian word).
    Post {
        window: u32,
        color: u32,
    },
    /// A frame whose pixels are not all one color: the first pixel and how many differ.
    PostMixed {
        window: u32,
        first: u32,
        differ: u32,
    },
    Finish {
        event: u32,
        handled: bool,
    },
    /// `preDispatchEvent` gave the event to the IME.
    ImeConsumed(u32),
    /// `onSaveInstanceState` returned no state (a null pointer) and wrote this size.
    Saved {
        size: u64,
    },
    AttachLooper,
    DetachLooper,
    /// `pthread_create` made background thread `k` (1-based); it has not run yet.
    ThreadCreated(u32),
    /// Background thread `k` ran: its start routine returned this value.
    ThreadRan {
        thread: u32,
        ret: u64,
    },
    /// `pthread_join` of thread `k` returned.
    Joined(u32),
    Pipe {
        read: i32,
        write: i32,
    },
    Wrote {
        fd: i32,
        n: u64,
    },
    Read {
        fd: i32,
        n: u64,
    },
    Closed(i32),
    /// `ALooper_addFd` of a pipe's read end on the UI looper.
    AddFd(i32),
    RemoveFd {
        fd: i32,
        found: bool,
    },
    /// The UI looper called the callback of a watched descriptor with `events`; it returned
    /// nonzero (keep) or 0 (unregister).
    FdCallback {
        fd: i32,
        events: u64,
        keep: bool,
    },
}

/// What a model function asks the caller's machine to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Return this C value.
    Ret(u64),
    /// `pthread_join` of a thread that has not run: run `start(arg)` to completion on that
    /// thread (the caller waits, as the join does), give its result to
    /// [`World::thread_returned`], then return `then`.
    Run { start: u64, arg: u64, then: u64 },
}

/// The host's C memory, read and written by address.
pub trait Foreign {
    fn read(&self, addr: u64, buf: &mut [u8]) -> Result<(), String>;
    fn write(&mut self, addr: u64, bytes: &[u8]) -> Result<(), String>;
}

/// The arguments of one call into the model, as the caller's machine holds them, and the
/// host's C memory.
pub trait Args: Foreign {
    /// Argument `i` as a C integer or pointer value (an `int` already narrowed).
    fn int(&self, i: usize) -> Result<u64, String>;
    /// The NUL-terminated bytes argument `i` points at.
    fn cstr(&self, i: usize) -> Result<Vec<u8>, String>;
    /// Writes `bytes` where argument `i` points (an out-parameter).
    fn write_out(&mut self, i: usize, bytes: &[u8]) -> Result<(), String>;
    /// The `n` bytes argument `i` points at (an in-parameter: `write`'s buffer).
    fn read_in(&self, i: usize, n: usize) -> Result<Vec<u8>, String>;
}

#[derive(Debug)]
struct Window {
    id: u32,
    refs: u32,
    locked: bool,
    alive: bool,
}

#[derive(Debug, Default)]
struct Queue {
    alive: bool,
    /// (looper, ident, callback, data)
    attached: Option<(u64, i32, u64, u64)>,
    /// The callback returned 0: the looper no longer calls it (Android removes the fd).
    unregistered: bool,
    pending: VecDeque<u64>,
    in_flight: Vec<u64>,
}

#[derive(Debug, Clone, Copy)]
struct Event {
    ty: i32,
    action: i32,
    /// Consumed by the IME at `preDispatchEvent`.
    ime: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Run {
    /// Created; it runs at a [`Step::Work`] or inside the join.
    Pending,
    Running,
    Done,
    Joined,
}

#[derive(Debug)]
struct Thread {
    start: u64,
    arg: u64,
    run: Run,
}

#[derive(Debug, Default)]
struct Pipe {
    buf: Vec<u8>,
    read_open: bool,
    write_open: bool,
}

#[derive(Debug, Clone, Copy)]
struct Fd {
    pipe: usize,
    write_end: bool,
    open: bool,
}

/// The simulated platform: the activity, its windows, its input queue, background threads
/// and their pipes, and the trace.
#[derive(Debug, Default)]
pub struct World {
    pub trace: Vec<Ev>,
    threads: Vec<Thread>,
    /// The background threads running now, innermost last; empty on the UI thread.
    running: Vec<usize>,
    pipes: Vec<Pipe>,
    fds: BTreeMap<i32, Fd>,
    /// Descriptors the UI looper watches: fd -> (callback, data).
    watched: BTreeMap<i32, (u64, u64)>,
    windows: BTreeMap<u64, Window>,
    /// The window currently shown, if any.
    shown: Option<u64>,
    /// Threads whose `pthread_join` is running them now, innermost last.
    joining: Vec<usize>,
    queue: Queue,
    /// Input that arrived before any queue existed: it waits for the next queue.
    early: VecDeque<u64>,
    events: BTreeMap<u64, Event>,
    created: bool,
    destroyed: bool,
}

impl World {
    pub fn new() -> Self {
        Self::default()
    }

    /// Regions of C memory the host provides: (address, size). Both machines map them before
    /// `onCreate`; the interpreter keeps them in a [`ForeignMem`].
    pub fn regions() -> Vec<(u64, u64)> {
        let mut r = vec![
            (addr::ACTIVITY, addr::ACTIVITY_SIZE),
            (addr::CALLBACKS, 8 * slot::COUNT),
            (addr::SAVE_SIZE, 8),
        ];
        for k in 1..=MAX_WINDOWS {
            r.push((
                addr::PIXELS + addr::PIXELS_STRIDE * k,
                4 * (WIDTH * HEIGHT) as u64,
            ));
        }
        r
    }

    /// Fills `ANativeActivity` (only `callbacks` and `sdkVersion` are set; the rest is
    /// zero: no JVM in stage 2) and zeroes the callback table.
    pub fn init_memory(mem: &mut dyn Foreign) -> Result<(), String> {
        mem.write(addr::ACTIVITY, &[0; addr::ACTIVITY_SIZE as usize])?;
        mem.write(addr::ACTIVITY, &addr::CALLBACKS.to_le_bytes())?;
        mem.write(addr::ACTIVITY + 48, &30i32.to_le_bytes())?; // sdkVersion
        mem.write(addr::CALLBACKS, &[0; 8 * slot::COUNT as usize])
    }

    fn window(&self, w: u64, what: &str) -> Result<&Window, String> {
        match self.windows.get(&w) {
            Some(win) if win.alive => Ok(win),
            Some(win) => Err(format!(
                "{what} on window {} after onNativeWindowDestroyed returned (A4)",
                win.id
            )),
            None => Err(format!("{what} on {w:#x}, which is not a window")),
        }
    }

    fn window_mut(&mut self, w: u64, what: &str) -> Result<&mut Window, String> {
        self.window(w, what)?;
        Ok(self.windows.get_mut(&w).unwrap())
    }

    fn queue(&self, q: u64, what: &str) -> Result<(), String> {
        if q != addr::QUEUE || !self.queue.alive {
            return Err(format!(
                "{what} on {q:#x}, which is not the live input queue"
            ));
        }
        Ok(())
    }

    fn event(&self, e: u64, what: &str) -> Result<Event, String> {
        if !self.queue.in_flight.contains(&e) {
            let consumed = self.events.get(&e).is_some_and(|ev| ev.ime);
            return Err(format!(
                "{what} on {e:#x}, which is {}",
                if consumed {
                    "an event preDispatchEvent gave to the IME"
                } else {
                    "not an event taken from the queue and not finished"
                }
            ));
        }
        Ok(self.events[&e])
    }

    fn new_event(&mut self, ev: Event) -> u64 {
        let e = addr::EVENT + 0x100 * (self.events.len() as u64 + 1);
        self.events.insert(e, ev);
        if self.queue.alive {
            self.queue.pending.push_back(e);
        } else {
            self.early.push_back(e);
        }
        e
    }

    /// One call of a stub `libandroid` or `liblog` function. `None`: the model has no
    /// function of that name. The result is the C return value (0 for `void`).
    pub fn call(&mut self, name: &str, a: &mut dyn Args) -> Option<Result<Reply, String>> {
        signature(name)?;
        Some(self.call_inner(name, a).map_err(|e| format!("{name}: {e}")))
    }

    /// The thread a model function was called on, for messages.
    fn on(&self) -> String {
        match self.running.last() {
            Some(k) => format!("background thread {}", k + 1),
            None => "the UI thread".into(),
        }
    }

    fn fd(&self, fd: u64, write_end: bool, what: &str) -> Result<Fd, String> {
        let n = fd as i32;
        match self.fds.get(&n) {
            Some(f) if f.open && f.write_end == write_end => Ok(*f),
            Some(f) if f.open => Err(format!(
                "{what} on fd {n}, which is the {} end of a pipe",
                if f.write_end { "write" } else { "read" }
            )),
            Some(_) => Err(format!(
                "{what} on fd {n}, which is closed (a stale descriptor)"
            )),
            None => Err(format!("{what} on fd {n}, which was never opened")),
        }
    }

    fn thread(&self, t: u64, what: &str) -> Result<usize, String> {
        let k = t
            .checked_sub(addr::THREAD)
            .filter(|d| d % 0x100 == 0 && d / 0x100 >= 1)
            .map(|d| (d / 0x100 - 1) as usize)
            .filter(|&k| k < self.threads.len())
            .ok_or_else(|| {
                format!("{what} of {t:#x}, which is not a thread pthread_create made")
            })?;
        if self.threads[k].run == Run::Joined {
            return Err(format!(
                "{what} of thread {}, which was already joined",
                k + 1
            ));
        }
        Ok(k)
    }

    /// The pending background thread that runs at the next [`Step::Work`]: the oldest.
    fn next_pending(&self) -> Option<usize> {
        self.threads.iter().position(|t| t.run == Run::Pending)
    }

    /// Thread `k` starts running now; gives its start routine and argument.
    fn begin_thread(&mut self, k: usize) -> (u64, u64) {
        self.threads[k].run = Run::Running;
        self.running.push(k);
        (self.threads[k].start, self.threads[k].arg)
    }

    /// The innermost running background thread's start routine returned `ret` (the host
    /// calls this after a [`Reply::Run`] and after a [`Step::Work`]).
    pub fn thread_returned(&mut self, ret: u64) -> Result<(), String> {
        let k = self
            .running
            .pop()
            .ok_or("a thread returned, but no background thread is running")?;
        self.trace.push(Ev::ThreadRan {
            thread: k as u32 + 1,
            ret,
        });
        let joined = self.threads[k].run == Run::Running && self.joining.last() == Some(&k);
        if joined {
            self.joining.pop();
            self.threads[k].run = Run::Joined;
            self.trace.push(Ev::Joined(k as u32 + 1));
        } else {
            self.threads[k].run = Run::Done;
        }
        Ok(())
    }

    /// Whether the code running now is on a background thread.
    pub fn on_background(&self) -> bool {
        !self.running.is_empty()
    }

    fn call_inner(&mut self, name: &str, a: &mut dyn Args) -> Result<Reply, String> {
        if self.destroyed {
            return Err("called after onDestroy returned".into());
        }
        if !any_thread(name) && !self.running.is_empty() {
            return Err(format!(
                "called on {}: the window and input-queue functions are UI-thread only in this model (A7)",
                self.on()
            ));
        }
        if name == "pthread_join" {
            if !self.running.is_empty() {
                return Err(format!(
                    "called on {}: this model joins threads only from the UI thread",
                    self.on()
                ));
            }
            let k = self.thread(a.int(0)?, "join")?;
            if a.int(1)? != 0 {
                return Err("the result pointer must be null in this model".into());
            }
            return Ok(match self.threads[k].run {
                Run::Pending => {
                    // The join waits for the thread, which runs to completion now.
                    self.joining.push(k);
                    let (start, arg) = self.begin_thread(k);
                    Reply::Run {
                        start,
                        arg,
                        then: 0,
                    }
                }
                Run::Done => {
                    self.threads[k].run = Run::Joined;
                    self.trace.push(Ev::Joined(k as u32 + 1));
                    Reply::Ret(0)
                }
                Run::Running => return Err(format!("thread {} joins itself", k + 1)),
                Run::Joined => unreachable!("checked by `thread`"),
            });
        }
        Ok(Reply::Ret(match name {
            "__android_log_write" => {
                let prio = a.int(0)? as i32;
                let tag = String::from_utf8_lossy(&a.cstr(1)?).into_owned();
                let text = String::from_utf8_lossy(&a.cstr(2)?).into_owned();
                self.trace.push(Ev::Log(prio, tag, text));
                1
            }
            "ANativeWindow_acquire" => {
                let w = self.window_mut(a.int(0)?, "acquire")?;
                w.refs += 1;
                let id = w.id;
                self.trace.push(Ev::Acquire(id));
                0
            }
            "ANativeWindow_release" => {
                let w = self.window_mut(a.int(0)?, "release")?;
                if w.refs == 0 {
                    return Err(format!("window {} is not acquired", w.id));
                }
                w.refs -= 1;
                let id = w.id;
                self.trace.push(Ev::Release(id));
                0
            }
            "ANativeWindow_lock" => {
                let w = self.window_mut(a.int(0)?, "lock")?;
                if w.locked {
                    return Err(format!("window {} is already locked", w.id));
                }
                w.locked = true;
                let id = w.id as u64;
                if a.int(2)? != 0 {
                    return Err("inOutDirtyBounds must be null in this model".into());
                }
                let mut b = Vec::with_capacity(48);
                for v in [WIDTH as i32, HEIGHT as i32, WIDTH as i32, FORMAT_RGBA_8888] {
                    b.extend_from_slice(&v.to_le_bytes());
                }
                b.extend_from_slice(&(addr::PIXELS + addr::PIXELS_STRIDE * id).to_le_bytes());
                b.extend_from_slice(&[0; 24]);
                a.write_out(1, &b)?;
                0
            }
            "ANativeWindow_unlockAndPost" => {
                let w = self.window_mut(a.int(0)?, "unlockAndPost")?;
                if !w.locked {
                    return Err(format!("window {} is not locked", w.id));
                }
                w.locked = false;
                let id = w.id;
                let mut px = vec![0u8; 4 * (WIDTH * HEIGHT) as usize];
                a.read(addr::PIXELS + addr::PIXELS_STRIDE * id as u64, &mut px)?;
                let words: Vec<u32> = px
                    .chunks(4)
                    .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
                    .collect();
                let differ = words.iter().filter(|&&p| p != words[0]).count() as u32;
                self.trace.push(if differ == 0 {
                    Ev::Post {
                        window: id,
                        color: words[0],
                    }
                } else {
                    Ev::PostMixed {
                        window: id,
                        first: words[0],
                        differ,
                    }
                });
                0
            }
            "ALooper_forThread" => {
                if self.running.is_empty() {
                    addr::LOOPER
                } else {
                    0 // a background thread has no looper
                }
            }
            "ALooper_addFd" => {
                if a.int(0)? != addr::LOOPER {
                    return Err("the looper is not the UI thread's (ALooper_forThread)".into());
                }
                let fd = a.int(1)? as i32;
                self.fd(fd as u64, false, "addFd")?;
                if a.int(4)? == 0 {
                    return Err("a null callback; this model needs the callback form".into());
                }
                if a.int(3)? & ALOOPER_EVENT_INPUT == 0 {
                    return Err("the events must include ALOOPER_EVENT_INPUT".into());
                }
                self.watched.insert(fd, (a.int(4)?, a.int(5)?));
                self.trace.push(Ev::AddFd(fd));
                1
            }
            "ALooper_removeFd" => {
                if a.int(0)? != addr::LOOPER {
                    return Err("the looper is not the UI thread's (ALooper_forThread)".into());
                }
                let fd = a.int(1)? as i32;
                let found = self.watched.remove(&fd).is_some();
                self.trace.push(Ev::RemoveFd { fd, found });
                found as u64
            }
            "pipe" => {
                let (r, w) = (
                    FIRST_FD + 2 * self.pipes.len() as i32,
                    FIRST_FD + 2 * self.pipes.len() as i32 + 1,
                );
                let mut b = r.to_le_bytes().to_vec();
                b.extend_from_slice(&w.to_le_bytes());
                a.write_out(0, &b)?;
                let pipe = self.pipes.len();
                self.pipes.push(Pipe {
                    buf: Vec::new(),
                    read_open: true,
                    write_open: true,
                });
                for (fd, write_end) in [(r, false), (w, true)] {
                    self.fds.insert(
                        fd,
                        Fd {
                            pipe,
                            write_end,
                            open: true,
                        },
                    );
                }
                self.trace.push(Ev::Pipe { read: r, write: w });
                0
            }
            "write" => {
                let fd = a.int(0)?;
                let f = self.fd(fd, true, "write")?;
                let n = a.int(2)?;
                if n == 0 || n > MAX_WRITE {
                    return Err(format!(
                        "a write of {n} bytes; this model carries messages of 1 to {MAX_WRITE} bytes"
                    ));
                }
                if !self.pipes[f.pipe].read_open {
                    return Err(format!(
                        "write on fd {}: the pipe's read end is closed (SIGPIPE on a device: the process dies)",
                        fd as i32
                    ));
                }
                let bytes = a.read_in(1, n as usize)?;
                self.pipes[f.pipe].buf.extend_from_slice(&bytes);
                self.trace.push(Ev::Wrote { fd: fd as i32, n });
                n
            }
            "read" => {
                let fd = a.int(0)?;
                let f = self.fd(fd, false, "read")?;
                let n = a.int(2)? as usize;
                let p = &mut self.pipes[f.pipe];
                if p.buf.is_empty() && p.write_open {
                    return Err(format!(
                        "read on fd {} would block {}: no data and the write end is open",
                        fd as i32,
                        self.on()
                    ));
                }
                if p.buf.is_empty() {
                    0 // end of file: every writer is gone
                } else {
                    if p.buf.len() < n {
                        return Err(format!(
                            "a read of {n} bytes on fd {} finds {}; this model delivers whole messages",
                            fd as i32,
                            p.buf.len()
                        ));
                    }
                    let b: Vec<u8> = p.buf.drain(..n).collect();
                    a.write_out(1, &b)?;
                    self.trace.push(Ev::Read {
                        fd: fd as i32,
                        n: n as u64,
                    });
                    n as u64
                }
            }
            "close" => {
                let fd = a.int(0)? as i32;
                let f = match self.fds.get(&fd) {
                    Some(f) if f.open => *f,
                    Some(_) => {
                        return Err(format!("close of fd {fd}, which is already closed"));
                    }
                    None => return Err(format!("close of fd {fd}, which was never opened")),
                };
                if self.watched.contains_key(&fd) {
                    return Err(format!(
                        "close of fd {fd} while the UI looper still watches it (ALooper_removeFd first)"
                    ));
                }
                self.fds.get_mut(&fd).unwrap().open = false;
                let p = &mut self.pipes[f.pipe];
                if f.write_end {
                    p.write_open = false;
                } else {
                    p.read_open = false;
                    p.buf.clear();
                }
                self.trace.push(Ev::Closed(fd));
                0
            }
            "pthread_create" => {
                if !self.running.is_empty() {
                    return Err(format!(
                        "called on {}: this model starts threads only from the UI thread",
                        self.on()
                    ));
                }
                if a.int(1)? != 0 {
                    return Err("attributes must be null in this model".into());
                }
                let start = a.int(2)?;
                if start == 0 {
                    return Err("a null start routine".into());
                }
                let live = self.threads.iter().filter(|t| t.run != Run::Joined).count();
                if live >= MAX_THREADS {
                    return Ok(Reply::Ret(EAGAIN));
                }
                let k = self.threads.len();
                a.write_out(0, &(addr::THREAD + 0x100 * (k as u64 + 1)).to_le_bytes())?;
                self.threads.push(Thread {
                    start,
                    arg: a.int(3)?,
                    run: Run::Pending,
                });
                self.trace.push(Ev::ThreadCreated(k as u32 + 1));
                0
            }
            "AInputQueue_attachLooper" => {
                self.queue(a.int(0)?, "attachLooper")?;
                if a.int(1)? != addr::LOOPER {
                    return Err("the looper is not this thread's (ALooper_forThread)".into());
                }
                if self.queue.attached.is_some() {
                    return Err("the queue is already attached".into());
                }
                if a.int(3)? == 0 {
                    return Err("a null callback; this model needs the callback form".into());
                }
                self.queue.attached = Some((a.int(1)?, a.int(2)? as i32, a.int(3)?, a.int(4)?));
                self.queue.unregistered = false;
                self.trace.push(Ev::AttachLooper);
                0
            }
            "AInputQueue_detachLooper" => {
                self.queue(a.int(0)?, "detachLooper")?;
                if self.queue.attached.take().is_none() {
                    return Err("the queue is not attached".into());
                }
                self.trace.push(Ev::DetachLooper);
                0
            }
            "AInputQueue_getEvent" => {
                self.queue(a.int(0)?, "getEvent")?;
                match self.queue.pending.pop_front() {
                    Some(e) => {
                        self.queue.in_flight.push(e);
                        a.write_out(1, &e.to_le_bytes())?;
                        0
                    }
                    None => -11i64 as u64, // -EAGAIN
                }
            }
            "AInputQueue_preDispatchEvent" => {
                self.queue(a.int(0)?, "preDispatchEvent")?;
                let e = a.int(1)?;
                if self.event(e, "preDispatchEvent")?.ime {
                    // The IME owns it now: the app must not finish it.
                    self.queue.in_flight.retain(|&x| x != e);
                    self.trace
                        .push(Ev::ImeConsumed(((e - addr::EVENT) / 0x100) as u32));
                    1
                } else {
                    0
                }
            }
            "AInputQueue_finishEvent" => {
                self.queue(a.int(0)?, "finishEvent")?;
                let e = a.int(1)?;
                self.event(e, "finishEvent")?;
                self.queue.in_flight.retain(|&x| x != e);
                self.trace.push(Ev::Finish {
                    event: ((e - addr::EVENT) / 0x100) as u32,
                    handled: a.int(2)? as i32 != 0,
                });
                0
            }
            "AInputEvent_getType" => self.event(a.int(0)?, "AInputEvent_getType")?.ty as u64,
            "AMotionEvent_getAction" => {
                let ev = self.event(a.int(0)?, "AMotionEvent_getAction")?;
                if ev.ty != AINPUT_EVENT_TYPE_MOTION {
                    return Err("not a motion event".into());
                }
                ev.action as u64
            }
            _ => unreachable!("every name in SIGNATURES has a case"),
        }))
    }

    /// Checks before the host calls `step`'s callback; gives the slot and its arguments
    /// after the activity, or `None` for a step that calls no slot.
    fn before(&mut self, step: Step) -> Result<Option<(u64, Vec<u64>)>, String> {
        if self.destroyed {
            return Err(format!("{step:?} after onDestroy"));
        }
        let self_shown = self.shown;
        if !self.created && step != Step::Create {
            return Err(format!("{step:?} before onCreate"));
        }
        let shown = || self_shown.ok_or("no window is shown");
        Ok(Some(match step {
            Step::Create | Step::Touch | Step::ImeKey | Step::Work | Step::WorkUndelivered => {
                return Ok(None);
            }
            Step::Start => (slot::ON_START, vec![]),
            Step::Resume => (slot::ON_RESUME, vec![]),
            Step::SaveState => (slot::ON_SAVE_INSTANCE_STATE, vec![addr::SAVE_SIZE]),
            Step::Pause => (slot::ON_PAUSE, vec![]),
            Step::Stop => (slot::ON_STOP, vec![]),
            Step::Focus(f) => (slot::ON_WINDOW_FOCUS_CHANGED, vec![JUNK_HI | f as u64]),
            Step::ConfigChanged => (slot::ON_CONFIGURATION_CHANGED, vec![]),
            Step::LowMemory => (slot::ON_LOW_MEMORY, vec![]),
            Step::WindowResized => (slot::ON_NATIVE_WINDOW_RESIZED, vec![shown()?]),
            Step::RedrawNeeded => (slot::ON_NATIVE_WINDOW_REDRAW_NEEDED, vec![shown()?]),
            Step::WindowDestroyed => (slot::ON_NATIVE_WINDOW_DESTROYED, vec![shown()?]),
            Step::Destroy => (slot::ON_DESTROY, vec![]),
            Step::WindowCreated => {
                if self.shown.is_some() {
                    return Err("a second window while one is shown".into());
                }
                let id = self.windows.len() as u32 + 1;
                if id as u64 > MAX_WINDOWS {
                    return Err("too many windows for this model".into());
                }
                let w = addr::WINDOW + 0x100 * id as u64;
                self.windows.insert(
                    w,
                    Window {
                        id,
                        refs: 0,
                        locked: false,
                        alive: true,
                    },
                );
                self.shown = Some(w);
                (slot::ON_NATIVE_WINDOW_CREATED, vec![w])
            }
            Step::QueueCreated => {
                if self.queue.alive {
                    return Err("a second input queue".into());
                }
                self.queue = Queue {
                    alive: true,
                    pending: std::mem::take(&mut self.early),
                    ..Queue::default()
                };
                (slot::ON_INPUT_QUEUE_CREATED, vec![addr::QUEUE])
            }
            Step::QueueDestroyed => {
                if !self.queue.alive {
                    return Err("no input queue".into());
                }
                (slot::ON_INPUT_QUEUE_DESTROYED, vec![addr::QUEUE])
            }
        }))
    }

    /// Checks after `step`'s callback returned (A4); gives the C memory the host frees now.
    fn after(&mut self, step: Step) -> Result<Vec<(u64, u64)>, String> {
        let mut freed = Vec::new();
        match step {
            Step::Create => self.created = true,
            Step::WindowDestroyed => {
                let w = self.shown.take().unwrap();
                let win = self.windows.get_mut(&w).unwrap();
                if win.locked {
                    return Err(format!(
                        "window {} is still locked after onNativeWindowDestroyed returned (A4)",
                        win.id
                    ));
                }
                if win.refs != 0 {
                    return Err(format!(
                        "window {} still has {} reference(s) after onNativeWindowDestroyed returned (A4)",
                        win.id, win.refs
                    ));
                }
                win.alive = false;
                // The window's buffer goes with it: a pointer the program kept is stale.
                freed.push((
                    addr::PIXELS + addr::PIXELS_STRIDE * win.id as u64,
                    4 * (WIDTH * HEIGHT) as u64,
                ));
            }
            Step::QueueDestroyed => {
                if self.queue.attached.is_some() {
                    return Err(
                        "the input queue is still attached after onInputQueueDestroyed returned (A4)"
                            .into(),
                    );
                }
                if !self.queue.in_flight.is_empty() {
                    return Err("an input event was never finished".into());
                }
                // Undelivered input goes with the queue.
                self.queue = Queue::default();
            }
            Step::Destroy => {
                self.destroyed = true;
                self.finish()?;
                freed.push((addr::ACTIVITY, addr::ACTIVITY_SIZE));
                freed.push((addr::CALLBACKS, 8 * slot::COUNT));
                freed.push((addr::SAVE_SIZE, 8));
            }
            _ => {}
        }
        Ok(freed)
    }

    /// No handle survives: no window reference or lock, no queue (A4). [`drive`] calls it
    /// after `onDestroy`.
    pub fn finish(&self) -> Result<(), String> {
        for w in self.windows.values() {
            if w.refs != 0 || w.locked {
                return Err(format!("window {} survives onDestroy (A4)", w.id));
            }
        }
        if self.shown.is_some() {
            return Err("a window is still shown at onDestroy".into());
        }
        if self.queue.alive || self.queue.attached.is_some() {
            return Err("the input queue survives onDestroy (A4)".into());
        }
        if let Some(k) = self.threads.iter().position(|t| t.run != Run::Joined) {
            return Err(format!(
                "background thread {} survives onDestroy: it was never joined (A4)",
                k + 1
            ));
        }
        if let Some(fd) = self.fds.iter().find(|f| f.1.open).map(|f| *f.0) {
            return Err(format!(
                "fd {fd} survives onDestroy: it was never closed (A4)"
            ));
        }
        if let Some(fd) = self.watched.keys().next() {
            return Err(format!(
                "the UI looper still watches fd {fd} after onDestroy (A4)"
            ));
        }
        Ok(())
    }

    /// The watched descriptor the UI looper dispatches now, if any: (fd, callback, data,
    /// events). A pipe's read end is ready when it holds data or its write end is closed.
    fn ready_fd(&self) -> Option<(i32, u64, u64, u64)> {
        self.watched.iter().find_map(|(&fd, &(cb, data))| {
            let p = &self.pipes[self.fds[&fd].pipe];
            let events = if p.buf.is_empty() {
                0
            } else {
                ALOOPER_EVENT_INPUT
            } | if p.write_open {
                0
            } else {
                ALOOPER_EVENT_HANGUP
            };
            (events != 0).then_some((fd, cb, data, events))
        })
    }

    /// The looper callback to run now (callback, data), if the queue is attached, the
    /// callback is registered and input is pending.
    fn ready(&self) -> Option<(u64, u64)> {
        let (_, _, cb, data) = self.queue.attached?;
        (!self.queue.unregistered && !self.queue.pending.is_empty()).then_some((cb, data))
    }
}

/// A machine that runs the program: the interpreter or a simulated CPU.
pub trait Platform {
    fn world(&mut self) -> &mut World;
    /// Checks the program's extern declarations against the model ([`check_externs`]).
    fn check_imports(&mut self) -> Result<(), String>;
    /// Reads the host's C memory.
    fn read_u64(&mut self, addr: u64) -> Result<u64, String>;
    /// Writes the host's C memory.
    fn write_u64(&mut self, addr: u64, v: u64) -> Result<(), String>;
    /// The C address of export `sym`, as `dlsym` gives it.
    fn dlsym(&mut self, sym: &str) -> Result<u64, String>;
    /// The host frees this C memory (a destroyed window's buffer, the activity after
    /// `onDestroy`): a later access by the program must fail (A4).
    fn free(&mut self, addr: u64, len: u64);
    /// Calls the C function at `addr` with the C signature `sig` (an `int` argument may hold
    /// junk above bit 31); gives the result as C sees it: an `int` sign-extended from 32
    /// bits, a pointer as is, 0 for `void`.
    fn call(&mut self, addr: u64, args: &[u64], sig: (&[C], C)) -> Result<u64, String>;
    /// Runs a background thread: its start routine `start(arg)` ([`START_SIG`], checked with
    /// [`check_start`]) to completion, on a thread of its own where the machine has threads
    /// (natively a real one; a64-sim gives it a stack of its own). [`World`] already counts
    /// it as running. A model function it calls that answers [`Reply::Run`] is handled the
    /// same way.
    fn run_thread(&mut self, start: u64, arg: u64) -> Result<u64, String>;
}

/// Runs the looper: while the attached queue has input and its callback is registered,
/// calls it as `ALooper_callbackFunc(fd, events, data)`. A nonzero result keeps it, 0
/// unregisters it (Android removes the fd); input then waits.
fn pump(p: &mut dyn Platform) -> Result<(), String> {
    for _ in 0..16 {
        let Some((cb, data)) = p.world().ready() else {
            // The UI looper's other descriptors (L2's result pipe): `ALooper_callbackFunc`.
            let Some((fd, cb, data, events)) = p.world().ready_fd() else {
                return Ok(());
            };
            let r = p.call(
                cb,
                &[JUNK_HI | fd as u32 as u64, JUNK_HI | events, data],
                LOOPER_CALLBACK_SIG,
            )?;
            let keep = r as i32 != 0;
            let w = p.world();
            w.trace.push(Ev::FdCallback { fd, events, keep });
            if !keep {
                w.watched.remove(&fd);
            }
            continue;
        };
        let r = p.call(
            cb,
            &[JUNK_HI | QUEUE_FD, JUNK_HI | ALOOPER_EVENT_INPUT, data],
            LOOPER_CALLBACK_SIG,
        )?;
        let keep = r as i32 != 0;
        p.world().trace.push(Ev::Input { keep });
        if !keep {
            p.world().queue.unregistered = true;
        }
    }
    Err("a looper callback keeps returning with its input pending (it never drains it)".into())
}

/// Plays `script` through `p`: `onCreate` by its symbol, every other callback through the
/// table, input through the looper callback. Ends with [`World::finish`].
pub fn drive(p: &mut dyn Platform, script: &[Step]) -> Result<(), String> {
    p.check_imports()?;
    for (k, &step) in script.iter().enumerate() {
        let r = (|| -> Result<(), String> {
            let call = p.world().before(step)?;
            match (step, call) {
                (Step::Create, _) => {
                    let f = p.dlsym("ANativeActivity_onCreate")?;
                    p.world().trace.push(Ev::Callback("onCreate"));
                    p.call(f, &[addr::ACTIVITY, 0, 0], ON_CREATE_SIG)?;
                }
                (Step::Touch, _) => {
                    let w = p.world();
                    for action in [AMOTION_EVENT_ACTION_DOWN, AMOTION_EVENT_ACTION_UP] {
                        w.new_event(Event {
                            ty: AINPUT_EVENT_TYPE_MOTION,
                            action,
                            ime: false,
                        });
                    }
                }
                (Step::Work | Step::WorkUndelivered, _) => {
                    let k = p
                        .world()
                        .next_pending()
                        .ok_or("no background thread is waiting to run")?;
                    let (start, arg) = p.world().begin_thread(k);
                    let ret = p.run_thread(start, arg)?;
                    p.world().thread_returned(ret)?;
                }
                (Step::ImeKey, _) => {
                    p.world().new_event(Event {
                        ty: AINPUT_EVENT_TYPE_KEY,
                        action: 0,
                        ime: true,
                    });
                }
                (_, Some((s, extra))) => {
                    let f = p.read_u64(addr::CALLBACKS + 8 * s)?;
                    if f == 0 {
                        p.world().trace.push(Ev::Skipped(slot::name(s)));
                    } else {
                        p.world().trace.push(Ev::Callback(slot::name(s)));
                        if s == slot::ON_SAVE_INSTANCE_STATE {
                            p.write_u64(addr::SAVE_SIZE, 0xdead_beef)?;
                        }
                        let mut args = vec![addr::ACTIVITY];
                        args.extend(extra);
                        let r = p.call(f, &args, callback_sig(s))?;
                        if s == slot::ON_SAVE_INSTANCE_STATE {
                            // A state is malloc'd by the app and freed by the framework;
                            // the model has no malloc, so only "no state" is accepted.
                            if r != 0 {
                                return Err(format!(
                                    "onSaveInstanceState returned {r:#x}; this model accepts only a null state"
                                ));
                            }
                            let size = p.read_u64(addr::SAVE_SIZE)?;
                            p.world().trace.push(Ev::Saved { size });
                        }
                    }
                }
                (_, None) => unreachable!("every other step calls a slot"),
            }
            for (a, n) in p.world().after(step)? {
                p.free(a, n);
            }
            if step == Step::WorkUndelivered {
                return Ok(());
            }
            pump(p)
        })();
        r.map_err(|e| format!("step {k} ({step:?}): {e}"))?;
    }
    p.world().finish()
}

/// The host's C memory for the interpreter: the regions of [`World::regions`].
#[derive(Debug)]
pub struct ForeignMem {
    regions: Vec<(u64, Vec<u8>)>,
    freed: Vec<(u64, u64)>,
}

impl Default for ForeignMem {
    fn default() -> Self {
        ForeignMem {
            regions: World::regions()
                .into_iter()
                .map(|(a, n)| (a, vec![0; n as usize]))
                .collect(),
            freed: Vec::new(),
        }
    }
}

impl ForeignMem {
    /// Frees the region that starts at `addr`.
    pub fn free(&mut self, addr: u64, len: u64) {
        self.regions.retain(|r| r.0 != addr);
        self.freed.push((addr, len));
    }

    fn find(&self, addr: u64, n: usize) -> Result<(usize, usize), String> {
        for (k, (a, b)) in self.regions.iter().enumerate() {
            if addr >= *a && addr + n as u64 <= a + b.len() as u64 {
                return Ok((k, (addr - a) as usize));
            }
        }
        if self
            .freed
            .iter()
            .any(|&(a, l)| addr < a + l && addr + n as u64 > a)
        {
            return Err(format!(
                "access of {n} byte(s) at {addr:#x}, in host C memory already freed (A4)"
            ));
        }
        Err(format!(
            "access of {n} byte(s) at {addr:#x}, outside the host's C memory"
        ))
    }
}

impl Foreign for ForeignMem {
    fn read(&self, addr: u64, buf: &mut [u8]) -> Result<(), String> {
        let (k, off) = self.find(addr, buf.len())?;
        buf.copy_from_slice(&self.regions[k].1[off..off + buf.len()]);
        Ok(())
    }
    fn write(&mut self, addr: u64, bytes: &[u8]) -> Result<(), String> {
        let (k, off) = self.find(addr, bytes.len())?;
        self.regions[k].1[off..off + bytes.len()].copy_from_slice(bytes);
        Ok(())
    }
}

/// [`World`] as an interpreter host. Externs are the model's functions; `volatile` accesses
/// reach [`ForeignMem`]. A fault there cannot stop the instruction (the `Host` interface has
/// no error for it), so it is kept and reported by the next extern call and when the
/// callback returns.
#[derive(Debug, Default)]
pub struct NativeActivityHost {
    pub world: World,
    pub mem: ForeignMem,
    fault: Option<String>,
    /// The functions foreign code may call by address, with [`check_start`]'s verdict:
    /// (code address, IR name, verdict). Filled by `check_imports`.
    starts: Vec<(u64, String, Result<(), String>)>,
}

impl NativeActivityHost {
    pub fn new() -> Self {
        let mut h = Self::default();
        World::init_memory(&mut h.mem).expect("the regions hold the activity");
        h
    }

    fn take_fault(&mut self) -> Result<(), String> {
        match self.fault.take() {
            Some(f) => Err(f),
            None => Ok(()),
        }
    }
}

/// The scalar leaves of `t` in memory order.
fn leaves<'t>(t: &'t Ty, out: &mut Vec<&'t Ty>) {
    match t {
        Ty::Array(e, n) => (0..*n).for_each(|_| leaves(e, out)),
        Ty::Struct(_, fs) => fs.iter().for_each(|f| leaves(f, out)),
        _ => out.push(t),
    }
}

/// Interpreter arguments: integers as they are, pointers into program memory.
struct InterpArgs<'a> {
    args: &'a [Val],
    mem: &'a mut Memory,
    foreign: &'a mut ForeignMem,
}

impl Foreign for InterpArgs<'_> {
    fn read(&self, addr: u64, buf: &mut [u8]) -> Result<(), String> {
        self.foreign.read(addr, buf)
    }
    fn write(&mut self, addr: u64, bytes: &[u8]) -> Result<(), String> {
        self.foreign.write(addr, bytes)
    }
}

impl Args for InterpArgs<'_> {
    fn int(&self, i: usize) -> Result<u64, String> {
        match self.args.get(i) {
            Some(Val::Int { v, .. }) => Ok(*v),
            Some(Val::Bool(b)) => Ok(*b as u64),
            other => Err(format!("argument {i} is not an integer: {other:?}")),
        }
    }
    fn cstr(&self, i: usize) -> Result<Vec<u8>, String> {
        let p = &self.args[i];
        let mut out = Vec::new();
        for k in 0.. {
            match self.mem.read(p, k)? {
                Val::Int { v: 0, .. } => return Ok(out),
                Val::Int { v, bits: 8, .. } => out.push(v as u8),
                v => return Err(format!("argument {i} is not a byte string: {v:?}")),
            }
        }
        unreachable!()
    }
    fn write_out(&mut self, i: usize, bytes: &[u8]) -> Result<(), String> {
        let p = self.args[i].clone();
        let Val::Ptr { pointee, .. } = &p else {
            return Err(format!("argument {i} is not a pointer"));
        };
        let mut ts = Vec::new();
        leaves(pointee, &mut ts);
        let mut at = 0;
        for (k, t) in ts.into_iter().enumerate() {
            let Ty::Int { signed, bits } = *t else {
                return Err(format!("out-parameter {i} has a non-integer field {t:?}"));
            };
            let n = bits as usize / 8;
            let chunk = bytes
                .get(at..at + n)
                .ok_or_else(|| format!("out-parameter {i} is larger than the C struct"))?;
            let mut w = [0u8; 8];
            w[..n].copy_from_slice(chunk);
            self.mem.write(
                &p,
                k as u64,
                Val::Int {
                    v: u64::from_le_bytes(w),
                    signed,
                    bits,
                },
            )?;
            at += n;
        }
        if at != bytes.len() {
            return Err(format!(
                "out-parameter {i} holds {at} bytes, the C struct {}",
                bytes.len()
            ));
        }
        Ok(())
    }
    fn read_in(&self, i: usize, n: usize) -> Result<Vec<u8>, String> {
        let p = &self.args[i];
        let Val::Ptr { pointee, .. } = p else {
            return Err(format!("argument {i} is not a pointer"));
        };
        let mut ts = Vec::new();
        leaves(pointee, &mut ts);
        let mut out = Vec::new();
        for (k, t) in ts.into_iter().enumerate() {
            let Ty::Int { bits, .. } = *t else {
                return Err(format!("in-parameter {i} has a non-integer field {t:?}"));
            };
            let Val::Int { v, .. } = self.mem.read(p, k as u64)? else {
                return Err(format!("in-parameter {i} holds a non-integer"));
            };
            out.extend_from_slice(&v.to_le_bytes()[..bits as usize / 8]);
        }
        if out.len() != n {
            return Err(format!(
                "in-parameter {i} holds {} bytes, the call passes {n}",
                out.len()
            ));
        }
        Ok(out)
    }
}

impl Host for NativeActivityHost {
    fn call(&mut self, name: &str, args: &[Val], mem: &mut Memory) -> Result<Ext, String> {
        self.take_fault()?;
        let (_, ret_ty) = signature(name)
            .ok_or_else(|| format!("host.native_activity has no extern `{name}`"))?;
        let reply = self
            .world
            .call(
                name,
                &mut InterpArgs {
                    args,
                    mem,
                    foreign: &mut self.mem,
                },
            )
            .expect("a model function")?;
        let ret = match reply {
            Reply::Ret(v) => v,
            Reply::Run { start, arg, then } => {
                let f = self.starts.iter().find(|s| s.0 == start).ok_or_else(|| {
                    format!("{name}: {start:#x} is not a function the program gave C")
                })?;
                f.2.clone()?;
                return Ok(Ext::Call {
                    addr: start,
                    args: vec![Val::Int {
                        v: arg,
                        signed: false,
                        bits: 64,
                    }],
                    ret: c_val(ret_ty, then),
                });
            }
        };
        Ok(Ext::Ret(c_val(ret_ty, ret)))
    }

    fn reentered(&mut self, ret: &Val) -> Result<(), String> {
        let Val::Int { v, .. } = ret else {
            return Err(format!("a thread's start routine returned {ret:?}"));
        };
        self.world.thread_returned(*v)
    }

    fn mmio_read(&mut self, addr: u64, bits: u8) -> u64 {
        let mut b = [0u8; 8];
        let n = bits as usize / 8;
        if let Err(e) = self.mem.read(addr, &mut b[..n]) {
            self.fault.get_or_insert(e);
        }
        u64::from_le_bytes(b)
    }

    fn mmio_write(&mut self, addr: u64, value: u64) {
        self.mmio_store(addr, 64, value)
    }

    fn mmio_store(&mut self, addr: u64, bits: u8, value: u64) {
        let n = bits as usize / 8;
        if let Err(e) = self.mem.write(addr, &value.to_le_bytes()[..n]) {
            self.fault.get_or_insert(e);
        }
    }
}

/// A model result `v` at its C type `t`, as an interpreter value.
fn c_val(t: C, v: u64) -> Val {
    match t {
        C::Ptr => Val::Int {
            v,
            signed: false,
            bits: 64,
        },
        C::I64 => Val::Int {
            v,
            signed: true,
            bits: 64,
        },
        C::Void => Val::Unit,
        C::I32 => Val::Int {
            v: v & 0xffff_ffff,
            signed: true,
            bits: 32,
        },
    }
}

impl Platform for Machine<'_, NativeActivityHost> {
    fn world(&mut self) -> &mut World {
        &mut self.host.world
    }
    fn check_imports(&mut self) -> Result<(), String> {
        let m = self.module();
        self.host.starts = (0..m.fns.len())
            .filter_map(|k| {
                let f = self.fn_at(crate::interp::code_addr(k))?;
                Some((
                    crate::interp::code_addr(k),
                    f.name.clone(),
                    check_start(m, &f.name),
                ))
            })
            .collect();
        check_externs(m)
    }
    fn run_thread(&mut self, start: u64, arg: u64) -> Result<u64, String> {
        let f = self
            .fn_at(start)
            .ok_or_else(|| format!("{start:#x} is not a function the program gave C"))?;
        check_start(self.module(), &f.name)?;
        let out = self
            .call_at(
                start,
                vec![Val::Int {
                    v: arg,
                    signed: false,
                    bits: 64,
                }],
            )
            .map_err(|d| d.to_json())?;
        self.host.take_fault()?;
        match out {
            Outcome::Returned(Val::Int { v, .. }) => Ok(v),
            other => Err(format!("a thread's start routine ended with {other:?}")),
        }
    }
    fn read_u64(&mut self, addr: u64) -> Result<u64, String> {
        let mut b = [0u8; 8];
        self.host.mem.read(addr, &mut b)?;
        Ok(u64::from_le_bytes(b))
    }
    fn write_u64(&mut self, addr: u64, v: u64) -> Result<(), String> {
        self.host.mem.write(addr, &v.to_le_bytes())
    }
    fn free(&mut self, addr: u64, len: u64) {
        self.host.mem.free(addr, len)
    }
    fn dlsym(&mut self, sym: &str) -> Result<u64, String> {
        let k = self
            .module()
            .fns
            .iter()
            .position(|f| f.attrs.export.as_deref() == Some(sym))
            .ok_or_else(|| format!("no export `{sym}`"))?;
        Ok(crate::interp::code_addr(k))
    }
    fn call(&mut self, addr: u64, args: &[u64], sig: (&[C], C)) -> Result<u64, String> {
        let sym = self
            .export_at(addr)
            .ok_or_else(|| format!("{addr:#x} is not the address of an export"))?;
        check_callee(self.module(), sym, sig)?;
        let f = self.module().func(&format!("@{sym}")).unwrap();
        let r = sig.1;
        // The C caller passes registers; the callee sees them at its parameter types (an
        // `int` takes the low 32 bits).
        let vals = f
            .params
            .iter()
            .zip(args)
            .map(|((_, t), &v)| match t {
                Ty::Int { signed, bits } => Val::Int {
                    v: if *bits == 64 {
                        v
                    } else {
                        v & ((1u64 << bits) - 1)
                    },
                    signed: *signed,
                    bits: *bits,
                },
                _ => unreachable!("C::admits allows integers and pointers only"),
            })
            .collect();
        let out = self.call_export(sym, vals).map_err(|d| d.to_json())?;
        self.host.take_fault()?;
        match (out, r) {
            (Outcome::Returned(Val::Int { v, .. }), C::I32) => Ok(v as u32 as i32 as i64 as u64),
            (Outcome::Returned(Val::Int { v, .. }), C::Ptr | C::I64) => Ok(v),
            (Outcome::Returned(_), _) => Ok(0),
            (Outcome::Halted, _) => Err(format!("`{sym}` halted")),
        }
    }
}
