//! `host.native_activity`: Android's NativeActivity as a C host (ADR-0010 criterion 1b,
//! domains/android/VALUES.md A1, A3, A4, A6).
//!
//! The program is a library: it has no `#[entry]`. The host calls its export
//! `ANativeActivity_onCreate(activity, saved_state, saved_state_size)`, which fills the
//! callback table that `activity->callbacks` points at with the C addresses of its other
//! exports (`export_addr`). From then on the host calls only through that table, as the
//! Android framework does, and through the looper callback the program registers for its
//! input queue. The program reaches the host's C structs (`ANativeActivity`, the callback
//! table, a window's pixels) by address, as `Volatile` memory: v0 has no `#[layout(c)]`
//! structs or raw-pointer dereference yet (RFC-0011, blocked), and a volatile access is one
//! load or store of its width, which is exactly a C struct field access.
//!
//! The platform model ([`World`]) is written once and shared by every way of running the
//! program: [`NativeActivityHost`] runs it on the interpreter, and `cg-a64`'s test host runs
//! the `.so` that `cg_a64::lower::lower_so` builds on `a64-sim` with the same model behind
//! its stub `libandroid` and `liblog`. [`drive`] plays a [`Script`] through either, so the
//! two traces are comparable event by event.
//!
//! Functions of the model (the NDK's names and C signatures; handles are `u64`):
//! - `__android_log_write(prio, tag, text)`: recorded as [`Ev::Log`];
//! - `ANativeWindow_acquire(w)`, `ANativeWindow_release(w)`: a reference count, recorded;
//! - `ANativeWindow_lock(w, out, dirty)`: writes an `ANativeWindow_Buffer` (48 bytes:
//!   `width, height, stride, format: i32`, `bits: *u32`, `reserved: [u32; 6]`) to `out`;
//!   `ANativeWindow_unlockAndPost(w)` reads the pixels back and records [`Ev::Post`];
//! - `ALooper_forThread()`, `AInputQueue_attachLooper(q, looper, ident, callback, data)`,
//!   `AInputQueue_detachLooper(q)`;
//! - `AInputQueue_getEvent(q, out)`, `AInputQueue_preDispatchEvent(q, e)`,
//!   `AInputQueue_finishEvent(q, e, handled)`, `AInputEvent_getType(e)`,
//!   `AMotionEvent_getAction(e)`.
//!
//! **Lifecycle rules (A4).** A window may be used only between its `onNativeWindowCreated`
//! and the return of its `onNativeWindowDestroyed`; when that callback returns, every
//! reference the program acquired must be released and no buffer may be locked. The input
//! queue must be detached when `onInputQueueDestroyed` returns. After `onDestroy` nothing is
//! left: no window reference, no queue. A breach is an error naming the rule.

use std::collections::{BTreeMap, VecDeque};

use crate::interp::{Ext, Host, Machine, Memory, Outcome, Val};
use crate::ir::Ty;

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

    pub fn name(k: u64) -> &'static str {
        [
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
        ]
        .get(k as usize)
        .copied()
        .unwrap_or("?")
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
    /// The pixels of window `k` (1-based): `WIDTH * HEIGHT` RGBA_8888 words.
    pub const PIXELS: u64 = 0x7200_0000;
    pub const PIXELS_STRIDE: u64 = 0x1000;
    /// Handles: `ANativeWindow*` of window `k` is `WINDOW + 0x100 * k`.
    pub const WINDOW: u64 = 0x7300_0000;
    pub const QUEUE: u64 = 0x7400_0000;
    pub const LOOPER: u64 = 0x7500_0000;
    /// `AInputEvent*` of event `k` is `EVENT + 0x100 * k`.
    pub const EVENT: u64 = 0x7600_0000;
}

/// The C functions of the model: stub `liblog` first, then stub `libandroid`.
pub const FUNCTIONS: &[&str] = &[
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

/// Window size in pixels (a small screen keeps the pixel check cheap on the simulator).
pub const WIDTH: u32 = 8;
pub const HEIGHT: u32 = 4;
/// `WINDOW_FORMAT_RGBA_8888`.
pub const FORMAT_RGBA_8888: i32 = 1;
/// The most windows one script may create.
pub const MAX_WINDOWS: u64 = 8;

pub const AINPUT_EVENT_TYPE_MOTION: i32 = 2;
pub const AMOTION_EVENT_ACTION_DOWN: i32 = 0;
pub const AMOTION_EVENT_ACTION_UP: i32 = 1;
/// `ALOOPER_EVENT_INPUT`.
pub const ALOOPER_EVENT_INPUT: u64 = 1;

/// One step of a [`Script`]: a lifecycle callback through the table, or a touch (a DOWN and
/// an UP motion event queued, then the looper callback, as the main thread's looper would).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Create,
    Start,
    Resume,
    Pause,
    Stop,
    WindowCreated,
    WindowDestroyed,
    QueueCreated,
    QueueDestroyed,
    Touch,
    Destroy,
}

pub type Script = Vec<Step>;

/// The L1 script: create, show, three touches, background (window destroyed) and back, one
/// more touch, then the full teardown (ADR-0010 1b "survives pause and resume").
pub fn l1_script() -> Script {
    use Step::*;
    vec![
        Create,
        Start,
        Resume,
        WindowCreated,
        QueueCreated,
        Touch,
        Touch,
        Touch,
        Pause,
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

/// One entry of the trace: the event trace (callbacks the host made) and the framebuffer
/// log (each posted frame) in one sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ev {
    /// The host called this callback slot (or `onCreate`, as [`slot::COUNT`]).
    Callback(&'static str),
    /// The table held no function for this slot, so the host skipped it.
    Skipped(&'static str),
    /// The looper called the input callback.
    Input,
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
    AttachLooper,
    DetachLooper,
}

/// The host's C memory, read and written by address.
pub trait Foreign {
    fn read(&self, addr: u64, buf: &mut [u8]) -> Result<(), String>;
    fn write(&mut self, addr: u64, bytes: &[u8]) -> Result<(), String>;
}

/// The arguments of one call into the model, as the caller's machine holds them, and the
/// host's C memory.
pub trait Args: Foreign {
    /// Argument `i` as a C integer or pointer value.
    fn int(&self, i: usize) -> Result<u64, String>;
    /// The NUL-terminated bytes argument `i` points at.
    fn cstr(&self, i: usize) -> Result<Vec<u8>, String>;
    /// Writes `bytes` where argument `i` points (an out-parameter).
    fn write_out(&mut self, i: usize, bytes: &[u8]) -> Result<(), String>;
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
    pending: VecDeque<u64>,
    in_flight: Vec<u64>,
}

/// The simulated platform: the activity, its windows, its input queue and the trace.
#[derive(Debug, Default)]
pub struct World {
    pub trace: Vec<Ev>,
    windows: BTreeMap<u64, Window>,
    /// The window currently shown, if any.
    shown: Option<u64>,
    queue: Queue,
    /// Motion events by handle: action.
    events: BTreeMap<u64, i32>,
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

    fn event(&self, e: u64, what: &str) -> Result<i32, String> {
        if !self.queue.in_flight.contains(&e) {
            return Err(format!(
                "{what} on {e:#x}, which is not an event taken from the queue and not finished"
            ));
        }
        Ok(self.events[&e])
    }

    /// One call of a stub `libandroid` or `liblog` function. `None`: the model has no
    /// function of that name. The result is the C return value (0 for `void`).
    pub fn call(&mut self, name: &str, a: &mut dyn Args) -> Option<Result<u64, String>> {
        Some(
            self.call_inner(name, a)?
                .map_err(|e| format!("{name}: {e}")),
        )
    }

    fn call_inner(&mut self, name: &str, a: &mut dyn Args) -> Option<Result<u64, String>> {
        if !FUNCTIONS.contains(&name) {
            return None;
        }
        let r = (|| -> Result<u64, String> {
            if self.destroyed {
                return Err("called after onDestroy returned".into());
            }
            Ok(match name {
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
                "ALooper_forThread" => addr::LOOPER,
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
                    self.event(a.int(1)?, "preDispatchEvent")?;
                    0 // no IME: the app handles every event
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
                "AInputEvent_getType" => {
                    self.event(a.int(0)?, "AInputEvent_getType")?;
                    AINPUT_EVENT_TYPE_MOTION as u64
                }
                "AMotionEvent_getAction" => self.event(a.int(0)?, "AMotionEvent_getAction")? as u64,
                _ => unreachable!("every name in FUNCTIONS has a case"),
            })
        })();
        Some(r)
    }

    /// Checks before the host calls `step`'s callback; gives the extra argument it takes.
    fn before(&mut self, step: Step) -> Result<Option<u64>, String> {
        if self.destroyed {
            return Err(format!("{step:?} after onDestroy"));
        }
        if !self.created && step != Step::Create {
            return Err(format!("{step:?} before onCreate"));
        }
        Ok(match step {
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
                Some(w)
            }
            Step::WindowDestroyed => Some(self.shown.ok_or("no window is shown")?),
            Step::QueueCreated => {
                if self.queue.alive {
                    return Err("a second input queue".into());
                }
                self.queue = Queue {
                    alive: true,
                    ..Queue::default()
                };
                Some(addr::QUEUE)
            }
            Step::QueueDestroyed => {
                if !self.queue.alive {
                    return Err("no input queue".into());
                }
                Some(addr::QUEUE)
            }
            _ => None,
        })
    }

    /// Checks after `step`'s callback returned (A4).
    fn after(&mut self, step: Step) -> Result<(), String> {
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
                self.queue.alive = false;
            }
            Step::Destroy => {
                self.destroyed = true;
                self.finish()?;
            }
            _ => {}
        }
        Ok(())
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
        Ok(())
    }

    /// Queues one touch: a DOWN and an UP motion event. Gives the looper callback to run
    /// (callback, fd, events, data), or `None` when no queue is attached (the events wait).
    fn touch(&mut self) -> Result<Option<(u64, u64, u64, u64)>, String> {
        if !self.queue.alive {
            return Err("a touch with no input queue".into());
        }
        for action in [AMOTION_EVENT_ACTION_DOWN, AMOTION_EVENT_ACTION_UP] {
            let e = addr::EVENT + 0x100 * (self.events.len() as u64 + 1);
            self.events.insert(e, action);
            self.queue.pending.push_back(e);
        }
        Ok(self
            .queue
            .attached
            .map(|(_, ident, cb, data)| (cb, ident as u64, ALOOPER_EVENT_INPUT, data)))
    }
}

/// A machine that runs the program: the interpreter or a simulated CPU.
pub trait Platform {
    fn world(&mut self) -> &mut World;
    /// Reads the host's C memory.
    fn read_u64(&mut self, addr: u64) -> Result<u64, String>;
    /// The C address of export `sym`, as `dlsym` gives it.
    fn dlsym(&mut self, sym: &str) -> Result<u64, String>;
    /// Calls the C function at `addr` with integer arguments; gives X0 (or 0 for `void`).
    fn call(&mut self, addr: u64, args: &[u64]) -> Result<u64, String>;
}

/// Plays `script` through `p`: `onCreate` by its symbol, every other callback through the
/// table, touches through the looper callback. Ends with [`World::finish`].
pub fn drive(p: &mut dyn Platform, script: &[Step]) -> Result<(), String> {
    for (k, &step) in script.iter().enumerate() {
        let r = (|| -> Result<(), String> {
            let extra = p.world().before(step)?;
            if step == Step::Create {
                let f = p.dlsym("ANativeActivity_onCreate")?;
                p.world().trace.push(Ev::Callback("onCreate"));
                p.call(f, &[addr::ACTIVITY, 0, 0])?;
                return p.world().after(step);
            }
            if step == Step::Touch {
                if let Some((cb, fd, events, data)) = p.world().touch()? {
                    p.world().trace.push(Ev::Input);
                    // Android removes the callback when it returns 0; the model keeps it, so
                    // a 0 is recorded as an error instead.
                    if p.call(cb, &[fd, events, data])? as i32 != 1 {
                        return Err("the input callback did not return 1".into());
                    }
                }
                return Ok(());
            }
            let s = match step {
                Step::Start => slot::ON_START,
                Step::Resume => slot::ON_RESUME,
                Step::Pause => slot::ON_PAUSE,
                Step::Stop => slot::ON_STOP,
                Step::WindowCreated => slot::ON_NATIVE_WINDOW_CREATED,
                Step::WindowDestroyed => slot::ON_NATIVE_WINDOW_DESTROYED,
                Step::QueueCreated => slot::ON_INPUT_QUEUE_CREATED,
                Step::QueueDestroyed => slot::ON_INPUT_QUEUE_DESTROYED,
                Step::Destroy => slot::ON_DESTROY,
                Step::Create | Step::Touch => unreachable!(),
            };
            let f = p.read_u64(addr::CALLBACKS + 8 * s)?;
            if f == 0 {
                p.world().trace.push(Ev::Skipped(slot::name(s)));
            } else {
                p.world().trace.push(Ev::Callback(slot::name(s)));
                let mut args = vec![addr::ACTIVITY];
                args.extend(extra);
                p.call(f, &args)?;
            }
            p.world().after(step)
        })();
        r.map_err(|e| format!("step {k} ({step:?}): {e}"))?;
    }
    p.world().finish()
}

/// The host's C memory for the interpreter: the regions of [`World::regions`].
#[derive(Debug)]
pub struct ForeignMem {
    regions: Vec<(u64, Vec<u8>)>,
}

impl Default for ForeignMem {
    fn default() -> Self {
        ForeignMem {
            regions: World::regions()
                .into_iter()
                .map(|(a, n)| (a, vec![0; n as usize]))
                .collect(),
        }
    }
}

impl ForeignMem {
    fn find(&self, addr: u64, n: usize) -> Result<(usize, usize), String> {
        for (k, (a, b)) in self.regions.iter().enumerate() {
            if addr >= *a && addr + n as u64 <= a + b.len() as u64 {
                return Ok((k, (addr - a) as usize));
            }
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
/// no error for it), so it is kept and reported by the next extern call and by [`drive`].
#[derive(Debug, Default)]
pub struct NativeActivityHost {
    pub world: World,
    pub mem: ForeignMem,
    fault: Option<String>,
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
}

impl Host for NativeActivityHost {
    fn call(&mut self, name: &str, args: &[Val], mem: &mut Memory) -> Result<Ext, String> {
        self.take_fault()?;
        let ret = self
            .world
            .call(
                name,
                &mut InterpArgs {
                    args,
                    mem,
                    foreign: &mut self.mem,
                },
            )
            .unwrap_or_else(|| Err(format!("host.native_activity has no extern `{name}`")))?;
        // The C return types of the NDK functions; a program declares its externs with them.
        Ok(Ext::Ret(match name {
            "ALooper_forThread" => Val::Int {
                v: ret,
                signed: false,
                bits: 64,
            },
            "ANativeWindow_acquire"
            | "ANativeWindow_release"
            | "AInputQueue_attachLooper"
            | "AInputQueue_detachLooper"
            | "AInputQueue_finishEvent" => Val::Unit,
            _ => Val::Int {
                v: ret & 0xffff_ffff,
                signed: true,
                bits: 32,
            },
        }))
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

impl Platform for Machine<'_, NativeActivityHost> {
    fn world(&mut self) -> &mut World {
        &mut self.host.world
    }
    fn read_u64(&mut self, addr: u64) -> Result<u64, String> {
        let mut b = [0u8; 8];
        self.host.mem.read(addr, &mut b)?;
        Ok(u64::from_le_bytes(b))
    }
    fn dlsym(&mut self, sym: &str) -> Result<u64, String> {
        let k = self
            .module()
            .fns
            .iter()
            .position(|f| f.attrs.export.as_deref() == Some(sym))
            .ok_or_else(|| format!("no export `{sym}`"))?;
        Ok(crate::interp::CODE_BASE + 16 * k as u64)
    }
    fn call(&mut self, addr: u64, args: &[u64]) -> Result<u64, String> {
        let sym = self
            .export_at(addr)
            .ok_or_else(|| format!("{addr:#x} is not the address of an export"))?;
        let f = self.module().func(&format!("@{sym}")).unwrap();
        if f.params.len() != args.len() {
            return Err(format!(
                "`{sym}` takes {} argument(s); the host passes {} (a C signature mismatch)",
                f.params.len(),
                args.len()
            ));
        }
        // The C caller passes registers; the callee sees them at its parameter types.
        let vals = f
            .params
            .iter()
            .zip(args)
            .map(|((_, t), &v)| match t {
                Ty::Int { signed, bits } => Ok(Val::Int {
                    v: if *bits == 64 {
                        v
                    } else {
                        v & ((1u64 << bits) - 1)
                    },
                    signed: *signed,
                    bits: *bits,
                }),
                t => Err(format!("`{sym}` takes a {t:?}; the host passes integers")),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let out = self.call_export(sym, vals).map_err(|d| d.to_json())?;
        self.host.take_fault()?;
        match out {
            Outcome::Returned(Val::Int { v, .. }) => Ok(v),
            Outcome::Returned(_) => Ok(0),
            Outcome::Halted => Err(format!("`{sym}` halted")),
        }
    }
}
