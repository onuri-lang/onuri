//! Simulated hosts (spec/ir-v0.md section 7). Stage 0 has `host.embedded`.

use std::collections::HashMap;

use crate::interp::{Ext, Host, Memory, Val};

#[derive(Debug, Clone, PartialEq)]
pub struct MmioEvent {
    pub t_ms: u64,
    pub write: bool,
    pub addr: u64,
    pub value: u64,
}

/// Simulated microcontroller: one periodic timer interrupt and MMIO with an access log.
///
/// Externs: `@timer_start(u32 period_ms, u32 irq) -> unit`, `@wfi() -> unit`.
/// `wfi` advances the clock to the next tick and runs the timer's handler.
/// The run halts after `max_ticks` ticks.
pub struct EmbeddedHost {
    pub now_ms: u64,
    pub max_ticks: u64,
    pub ticks: u64,
    pub mmio_log: Vec<MmioEvent>,
    timer: Option<(u64, u32)>,
    regs: HashMap<u64, u64>,
}

impl EmbeddedHost {
    pub fn new(max_ticks: u64) -> Self {
        EmbeddedHost {
            now_ms: 0,
            max_ticks,
            ticks: 0,
            mmio_log: Vec::new(),
            timer: None,
            regs: HashMap::new(),
        }
    }
}

fn u(v: &Val) -> Result<u64, String> {
    match v {
        Val::Int { v, .. } => Ok(*v),
        other => Err(format!("expected an integer argument, got {other:?}")),
    }
}

impl Host for EmbeddedHost {
    fn call(&mut self, name: &str, args: &[Val], _mem: &mut Memory) -> Result<Ext, String> {
        match (name, args) {
            ("timer_start", [period, irq]) => {
                let period = u(period)?;
                if period == 0 {
                    return Err("timer period must be > 0".into());
                }
                self.timer = Some((period, u(irq)? as u32));
                Ok(Ext::Ret(Val::Unit))
            }
            ("wfi", []) => {
                let Some((period, irq)) = self.timer else {
                    return Ok(Ext::Halt);
                };
                if self.ticks >= self.max_ticks {
                    return Ok(Ext::Halt);
                }
                self.ticks += 1;
                self.now_ms = self.ticks * period;
                Ok(Ext::Interrupts(vec![irq]))
            }
            _ => Err(format!(
                "host.embedded has no extern `{name}` taking {} argument(s)",
                args.len()
            )),
        }
    }

    fn mmio_read(&mut self, addr: u64, _bits: u8) -> u64 {
        let v = *self.regs.get(&addr).unwrap_or(&0);
        self.mmio_log.push(MmioEvent {
            t_ms: self.now_ms,
            write: false,
            addr,
            value: v,
        });
        v
    }

    fn mmio_write(&mut self, addr: u64, value: u64) {
        self.regs.insert(addr, value);
        self.mmio_log.push(MmioEvent {
            t_ms: self.now_ms,
            write: true,
            addr,
            value,
        });
    }
}

/// What `host.net` observed the program do.
#[derive(Debug, Clone, PartialEq)]
pub enum NetEvent {
    Emit { conn: i32, kind: u32, value: u32 },
    Reject { conn: i32 },
    Close { conn: i32 },
}

/// Simulated stream sockets. Each connection is a list of chunks, as the network would split them.
///
/// Externs:
/// - `@net_accept() -> i32`: next connection id, or -1 when there are no more
/// - `@net_recv(i32 conn, ptr<u8> buf, u32 cap) -> u32`: up to `cap` bytes from the current chunk; 0 at end of stream
/// - `@net_emit(i32 conn, u32 kind, u32 value) -> unit`: record a handler result
/// - `@net_reject(i32 conn) -> unit`, `@net_close(i32 conn) -> unit`
///
/// Bytes the host writes into program memory are the kernel's copy, not counted in `byte_copies`.
pub struct NetHost {
    pending: std::collections::VecDeque<Vec<Vec<u8>>>,
    open: HashMap<i32, std::collections::VecDeque<Vec<u8>>>,
    next_id: i32,
    pub log: Vec<NetEvent>,
}

impl NetHost {
    /// One entry per connection; each connection is its byte stream already split into chunks.
    pub fn new(conns: Vec<Vec<Vec<u8>>>) -> Self {
        NetHost {
            pending: conns.into(),
            open: HashMap::new(),
            next_id: 0,
            log: Vec::new(),
        }
    }
}

fn conn_id(v: &Val) -> Result<i32, String> {
    match v {
        Val::Int {
            v,
            signed: true,
            bits: 32,
        } => Ok(*v as u32 as i32),
        other => Err(format!("expected an i32 connection id, got {other:?}")),
    }
}

fn u32v(v: u64) -> Val {
    Val::Int {
        v,
        signed: false,
        bits: 32,
    }
}

impl Host for NetHost {
    fn call(&mut self, name: &str, args: &[Val], mem: &mut Memory) -> Result<Ext, String> {
        match (name, args) {
            ("net_accept", []) => {
                let id = match self.pending.pop_front() {
                    Some(chunks) => {
                        let id = self.next_id;
                        self.next_id += 1;
                        self.open.insert(id, chunks.into());
                        id
                    }
                    None => -1,
                };
                Ok(Ext::Ret(Val::Int {
                    v: id as u32 as u64,
                    signed: true,
                    bits: 32,
                }))
            }
            ("net_recv", [c, buf, cap]) => {
                let c = conn_id(c)?;
                let cap = u(cap)? as usize;
                let chunks = self
                    .open
                    .get_mut(&c)
                    .ok_or(format!("connection {c} is not open"))?;
                let Some(front) = chunks.front_mut() else {
                    return Ok(Ext::Ret(u32v(0)));
                };
                let n = cap.min(front.len());
                for (k, b) in front.drain(..n).enumerate() {
                    let byte = Val::Int {
                        v: b as u64,
                        signed: false,
                        bits: 8,
                    };
                    mem.write(buf, k as u64, byte)?;
                }
                if front.is_empty() {
                    chunks.pop_front();
                }
                Ok(Ext::Ret(u32v(n as u64)))
            }
            ("net_emit", [c, kind, value]) => {
                self.log.push(NetEvent::Emit {
                    conn: conn_id(c)?,
                    kind: u(kind)? as u32,
                    value: u(value)? as u32,
                });
                Ok(Ext::Ret(Val::Unit))
            }
            ("net_reject", [c]) => {
                self.log.push(NetEvent::Reject { conn: conn_id(c)? });
                Ok(Ext::Ret(Val::Unit))
            }
            ("net_close", [c]) => {
                let c = conn_id(c)?;
                self.open.remove(&c);
                self.log.push(NetEvent::Close { conn: c });
                Ok(Ext::Ret(Val::Unit))
            }
            _ => Err(format!(
                "host.net has no extern `{name}` taking {} argument(s)",
                args.len()
            )),
        }
    }

    fn mmio_read(&mut self, _addr: u64, _bits: u8) -> u64 {
        0
    }

    fn mmio_write(&mut self, _addr: u64, _value: u64) {}
}

/// Lifecycle events `host.android` delivers through `@ui_next_event()`.
pub mod event {
    pub const CREATE: u32 = 0;
    pub const RESUME: u32 = 1;
    pub const TOUCH: u32 = 2;
    pub const PAUSE: u32 = 3;
    pub const DESTROY: u32 = 4;
}

/// Simulated Android app, modeled on NativeActivity's `native_app_glue`: the program runs its own
/// loop and pulls events. A surface may be held only while resumed.
///
/// Externs:
/// - `@ui_next_event() -> u32`: next lifecycle or input event (`event::*`)
/// - `@ui_acquire_surface() -> i32`: the window surface (only while resumed and not already held)
/// - `@ui_fill(i32 surface, u32 color)`: fill the surface (recorded in `fills`)
/// - `@ui_release_surface(i32 surface)`
///
/// Protocol errors are runtime errors, including fetching another event while still holding the
/// surface after `PAUSE` (A4) or after `DESTROY`.
pub struct AndroidHost {
    events: std::collections::VecDeque<u32>,
    last: Option<u32>,
    resumed: bool,
    surface: Option<i32>,
    next_id: i32,
    /// (surface, color) for every fill, in order.
    pub fills: Vec<(i32, u32)>,
    pub released: Vec<i32>,
}

impl AndroidHost {
    /// `events` must be a real lifecycle: CREATE first, RESUME/PAUSE alternating, DESTROY last
    /// (possibly while resumed). Touches may arrive at any time between CREATE and DESTROY.
    /// An invalid script is a bug in the test, so it panics.
    pub fn new(events: Vec<u32>) -> Self {
        assert_eq!(
            events.first(),
            Some(&event::CREATE),
            "the script must start with CREATE"
        );
        assert_eq!(
            events.last(),
            Some(&event::DESTROY),
            "the script must end with DESTROY"
        );
        let mut resumed = false;
        for (i, e) in events.iter().enumerate().skip(1) {
            match *e {
                event::RESUME if !resumed => resumed = true,
                event::PAUSE if resumed => resumed = false,
                event::TOUCH => {}
                event::DESTROY if i == events.len() - 1 => {}
                other => panic!("invalid lifecycle script: event {other} at position {i}"),
            }
        }
        AndroidHost {
            events: events.into(),
            last: None,
            resumed: false,
            surface: None,
            next_id: 1,
            fills: Vec::new(),
            released: Vec::new(),
        }
    }
}

impl AndroidHost {
    /// Call after the program returns: every event was consumed and no surface is still held (A4).
    pub fn finish(&self) -> Result<(), String> {
        if !self.events.is_empty() {
            return Err(format!(
                "the program returned with {} event(s) not handled",
                self.events.len()
            ));
        }
        if self.surface.is_some() {
            return Err("the surface is still held at DESTROY (A4)".into());
        }
        Ok(())
    }
}

impl Host for AndroidHost {
    fn call(&mut self, name: &str, args: &[Val], _mem: &mut Memory) -> Result<Ext, String> {
        let i32v = |v: i32| Val::Int {
            v: v as u32 as u64,
            signed: true,
            bits: 32,
        };
        match (name, args) {
            ("ui_next_event", []) => {
                if self.surface.is_some()
                    && matches!(self.last, Some(event::PAUSE | event::DESTROY))
                {
                    return Err("the surface is still held after PAUSE/DESTROY (A4)".into());
                }
                if self.last == Some(event::DESTROY) {
                    return Err("no events after DESTROY".into());
                }
                let e = self.events.pop_front().ok_or("the event script ran out")?;
                match e {
                    event::RESUME => self.resumed = true,
                    event::PAUSE | event::DESTROY => self.resumed = false,
                    _ => {}
                }
                self.last = Some(e);
                Ok(Ext::Ret(u32v(e as u64)))
            }
            ("ui_acquire_surface", []) => {
                if !self.resumed || self.surface.is_some() {
                    return Err("ui_acquire_surface needs a resumed app and no surface held".into());
                }
                let id = self.next_id;
                self.next_id += 1;
                self.surface = Some(id);
                Ok(Ext::Ret(i32v(id)))
            }
            ("ui_fill", [s, color]) => {
                let s = conn_id(s)?;
                if self.surface != Some(s) || !self.resumed {
                    return Err(format!(
                        "ui_fill on surface {s}, which is not held while resumed"
                    ));
                }
                self.fills.push((s, u(color)? as u32));
                Ok(Ext::Ret(Val::Unit))
            }
            ("ui_release_surface", [s]) => {
                let s = conn_id(s)?;
                if self.surface != Some(s) {
                    return Err(format!(
                        "ui_release_surface on surface {s}, which is not held"
                    ));
                }
                self.surface = None;
                self.released.push(s);
                Ok(Ext::Ret(Val::Unit))
            }
            _ => Err(format!(
                "host.android has no extern `{name}` taking {} argument(s)",
                args.len()
            )),
        }
    }

    fn mmio_read(&mut self, _addr: u64, _bits: u8) -> u64 {
        0
    }

    fn mmio_write(&mut self, _addr: u64, _value: u64) {}
}

/// Host for the AI pilot tasks (pilot/README.md): numbers in, numbers out, and simulated files.
///
/// Externs:
/// - `@input_len() -> u32`, `@input(u32 i) -> u32` (out of range is an error), `@output(u32 v)`
/// - `@file_open(u32 id) -> i32`, `@file_read(i32 h) -> u32` (value `id * 3 + 1`), `@file_close(i32 h)`
/// - `@conn_open(u32 id) -> i32`, `@conn_send(i32 h, u32 v)`, `@conn_close(i32 h)` (pilot 2 `relay`)
///
/// `finish` reports files left open; closing twice or using a closed handle is an error.
pub struct TaskHost {
    pub input: Vec<u32>,
    pub output: Vec<u32>,
    open: HashMap<i32, u32>,
    next: i32,
    pub opened: u32,
    /// Outputs, opens, sends and closes in order: ("out", value), ("close", file or connection
    /// id), ("open", connection id), ("send", value). Files and connections share one handle table.
    pub trace: Vec<(&'static str, u32)>,
}

impl TaskHost {
    pub fn new(input: Vec<u32>) -> Self {
        TaskHost {
            input,
            output: Vec::new(),
            open: HashMap::new(),
            next: 1,
            opened: 0,
            trace: Vec::new(),
        }
    }

    pub fn finish(&self) -> Result<(), String> {
        if self.open.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "{} file(s) or connection(s) were never closed",
                self.open.len()
            ))
        }
    }
}

impl Host for TaskHost {
    fn call(&mut self, name: &str, args: &[Val], _mem: &mut Memory) -> Result<Ext, String> {
        match (name, args) {
            ("input_len", []) => Ok(Ext::Ret(u32v(self.input.len() as u64))),
            ("input", [i]) => {
                let i = u(i)? as usize;
                let v = *self.input.get(i).ok_or(format!(
                    "input({i}) is out of range (len {})",
                    self.input.len()
                ))?;
                Ok(Ext::Ret(u32v(v as u64)))
            }
            ("output", [v]) => {
                let v = u(v)? as u32;
                self.output.push(v);
                self.trace.push(("out", v));
                Ok(Ext::Ret(Val::Unit))
            }
            ("conn_open", [id]) => {
                let id = u(id)? as u32;
                self.trace.push(("open", id));
                let h = self.next;
                self.next += 1;
                self.opened += 1;
                self.open.insert(h, id);
                Ok(Ext::Ret(Val::Int {
                    v: h as u32 as u64,
                    signed: true,
                    bits: 32,
                }))
            }
            ("conn_send", [h, v]) => {
                let h = conn_id(h)?;
                if !self.open.contains_key(&h) {
                    return Err(format!("conn_send on handle {h}, which is not open"));
                }
                self.trace.push(("send", u(v)? as u32));
                Ok(Ext::Ret(Val::Unit))
            }
            ("file_close" | "conn_close", [h]) => {
                let h = conn_id(h)?;
                let id = self
                    .open
                    .remove(&h)
                    .ok_or(format!("{name} on handle {h}, which is not open"))?;
                self.trace.push(("close", id));
                Ok(Ext::Ret(Val::Unit))
            }
            ("file_open", [id]) => {
                let h = self.next;
                self.next += 1;
                self.opened += 1;
                self.open.insert(h, u(id)? as u32);
                Ok(Ext::Ret(Val::Int {
                    v: h as u32 as u64,
                    signed: true,
                    bits: 32,
                }))
            }
            ("file_read", [h]) => {
                let h = conn_id(h)?;
                let id = self
                    .open
                    .get(&h)
                    .ok_or(format!("file_read on handle {h}, which is not open"))?;
                Ok(Ext::Ret(u32v(id.wrapping_mul(3).wrapping_add(1) as u64)))
            }
            _ => Err(format!(
                "the pilot host has no extern `{name}` taking {} argument(s)",
                args.len()
            )),
        }
    }

    fn mmio_read(&mut self, _addr: u64, _bits: u8) -> u64 {
        0
    }

    fn mmio_write(&mut self, _addr: u64, _value: u64) {}
}
