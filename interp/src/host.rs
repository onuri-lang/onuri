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
