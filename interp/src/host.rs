//! Simulated hosts (spec/ir-v0.md section 7).

use std::collections::{HashMap, VecDeque};

use crate::interp::{Ext, Host, Memory, Val};
use crate::ir::Ty;

#[derive(Debug, Clone, PartialEq)]
pub struct MmioEvent {
    pub t_ms: u64,
    pub write: bool,
    pub addr: u64,
    pub value: u64,
}

/// UART data register: a read takes the next received byte (0 if none), a write transmits.
pub const UART_DR: u64 = 0x4001_1004;

/// Simulated microcontroller: one periodic timer interrupt, a UART receiver, and MMIO with an
/// access log.
///
/// Externs: `@timer_start(u32 period_ms, u32 irq) -> unit`, `@uart_start(u32 irq) -> unit`,
/// `@wfi() -> unit`.
/// - Timer only: `wfi` advances the clock to the next tick and runs the timer's handler.
///   The run halts after `max_ticks` ticks.
/// - After `uart_start`: each byte in `rx` raises one receive interrupt. `wfi` takes up to
///   `rx_burst` of them back to back. Outside handlers and `critical`, an interrupt is also
///   taken before a main-context instruction with probability 1/`rx_every` (0: only in `wfi`).
///   `wfi` halts once `rx` is empty and no interrupt came since the previous `wfi`.
pub struct EmbeddedHost {
    pub now_ms: u64,
    pub max_ticks: u64,
    pub ticks: u64,
    pub mmio_log: Vec<MmioEvent>,
    timer: Option<(u64, u32)>,
    regs: HashMap<u64, u64>,
    pub rx: VecDeque<u8>,
    pub rx_every: u64,
    pub rx_burst: usize,
    /// Receive interrupts taken at a random point (not in `wfi`).
    pub random_irqs: u64,
    uart: Option<u32>,
    irq_since_wfi: bool,
    rng: u64,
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
            rx: VecDeque::new(),
            rx_every: 0,
            rx_burst: 1,
            random_irqs: 0,
            uart: None,
            irq_since_wfi: false,
            rng: 0,
        }
    }

    /// A UART that will receive `rx`; interrupt timing as described on the type, from `seed`.
    pub fn uart(rx: Vec<u8>, rx_every: u64, rx_burst: usize, seed: u64) -> Self {
        EmbeddedHost {
            rx: rx.into(),
            rx_every,
            rx_burst: rx_burst.max(1),
            rng: seed | 1,
            ..EmbeddedHost::new(0)
        }
    }

    /// Bytes written to the UART data register, in order.
    pub fn uart_tx(&self) -> Vec<u8> {
        self.mmio_log
            .iter()
            .filter(|e| e.write && e.addr == UART_DR)
            .map(|e| e.value as u8)
            .collect()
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
            ("uart_start", [irq]) => {
                self.uart = Some(u(irq)? as u32);
                Ok(Ext::Ret(Val::Unit))
            }
            ("wfi", []) if self.uart.is_some() => {
                let irq = self.uart.unwrap();
                let took = std::mem::replace(&mut self.irq_since_wfi, false);
                if !self.rx.is_empty() {
                    let n = self.rx_burst.min(self.rx.len());
                    Ok(Ext::Interrupts(vec![irq; n]))
                } else if took {
                    // The main loop may not have seen the last byte yet: let it run once more.
                    Ok(Ext::Ret(Val::Unit))
                } else {
                    Ok(Ext::Halt)
                }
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

    fn poll_irq(&mut self) -> Option<u32> {
        let irq = self.uart?;
        if self.rx.is_empty() || self.rx_every == 0 {
            return None;
        }
        // xorshift64: deterministic for a seed.
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        if !self.rng.is_multiple_of(self.rx_every) {
            return None;
        }
        self.random_irqs += 1;
        self.irq_since_wfi = true;
        Some(irq)
    }

    fn mmio_read(&mut self, addr: u64, _bits: u8) -> u64 {
        let v = if addr == UART_DR && self.uart.is_some() {
            self.rx.pop_front().map_or(0, u64::from)
        } else {
            *self.regs.get(&addr).unwrap_or(&0)
        };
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

/// One connection of an async `host.net` scenario (RFC-0003 section 6).
#[derive(Debug, Clone, PartialEq)]
pub struct ConnScript {
    /// When the connection is pending at the listener, in ms of the virtual clock.
    pub arrive_ms: u64,
    /// `(ms after accept, bytes)`, in time order. The peer never ends its stream.
    pub chunks: Vec<(u64, Vec<u8>)>,
}

/// Input of `AsyncNetHost`: connections in arrival order (`arrive_ms` never decreases), the shutdown time, and the read
/// timeout the program is expected to use (only `check` reads it).
#[derive(Debug, Clone, PartialEq)]
pub struct Scenario {
    pub conns: Vec<ConnScript>,
    pub shutdown_ms: u64,
    pub timeout_ms: u64,
}

impl Scenario {
    /// The server L2 scenario of RFC-0003 section 6, seeded. Two waves of `per_wave`
    /// connections (the RFC: 10,000), evenly spaced over 0-500 ms and 2600-3100 ms. Even ids
    /// send a line of 1-200 bytes ending in `\n` in 1-4 chunks, the last 0-1500 ms after accept;
    /// odd ids send 0-3 chunks without `\n`, then stall. Shutdown at 4000 ms, timeout 2000 ms.
    /// Every time is divided by `div` (1: the RFC's exact timing; more for fast real-time runs).
    pub fn l2(seed: u64, per_wave: usize, div: u64) -> Self {
        let mut rng = seed | 1;
        let mut r = move |n: u64| {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng % n
        };
        let mut conns = Vec::with_capacity(2 * per_wave);
        for id in 0..2 * per_wave {
            let (wave, k) = (id / per_wave, id % per_wave);
            let arrive = wave as u64 * 2600 + k as u64 * 500 / per_wave as u64;
            let mut chunks = Vec::new();
            if id % 2 == 0 {
                let len = 1 + r(200) as usize;
                let mut line: Vec<u8> = (1..len).map(|_| b'a' + r(26) as u8).collect();
                line.push(b'\n');
                let parts = 1 + r(4.min(len as u64)) as usize;
                let mut cuts: Vec<usize> =
                    (1..parts).map(|_| 1 + r(len as u64 - 1) as usize).collect();
                cuts.extend([0, len]);
                cuts.sort();
                cuts.dedup();
                let last = r(1501);
                let mut times: Vec<u64> = (2..cuts.len()).map(|_| r(last + 1)).collect();
                times.sort();
                times.push(last);
                for (w, t) in cuts.windows(2).zip(times) {
                    chunks.push((t, line[w[0]..w[1]].to_vec()));
                }
            } else {
                let mut times: Vec<u64> = (0..r(4)).map(|_| r(1501)).collect();
                times.sort();
                for t in times {
                    let n = 1 + r(50) as usize;
                    chunks.push((t, (0..n).map(|_| b'a' + r(26) as u8).collect()));
                }
            }
            for c in &mut chunks {
                c.0 /= div;
            }
            conns.push(ConnScript {
                arrive_ms: arrive / div,
                chunks,
            });
        }
        Scenario {
            conns,
            shutdown_ms: 4000 / div,
            timeout_ms: 2000 / div,
        }
    }

    /// For connection `i` accepted at `accept_ms`: `Some((line, t))` when its line (through the
    /// first `\n`) is complete at `t`, strictly before both its deadline and shutdown, so it
    /// must be echoed (tie rule: a line that completes at the deadline or shutdown instant is
    /// cancelled, because a program expires deadlines before it reads); `None` when it must be closed with no bytes at `close_at(accept_ms)`.
    pub fn echo(&self, i: usize, accept_ms: u64) -> Option<(Vec<u8>, u64)> {
        let mut line = Vec::new();
        for (t, bytes) in &self.conns[i].chunks {
            let at = accept_ms + t;
            if at >= self.close_at(accept_ms) {
                return None;
            }
            if let Some(p) = bytes.iter().position(|&b| b == b'\n') {
                line.extend_from_slice(&bytes[..=p]);
                return Some((line, at));
            }
            line.extend_from_slice(bytes);
        }
        None
    }

    /// When a connection that does not complete its line must be closed.
    pub fn close_at(&self, accept_ms: u64) -> u64 {
        (accept_ms + self.timeout_ms).min(self.shutdown_ms)
    }
}

/// What `AsyncNetHost` saw of one scenario connection.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConnTrace {
    pub accept_ms: Option<u64>,
    /// Bytes the program took with `net_try_recv`.
    pub received: Vec<u8>,
    pub sent: Vec<u8>,
    pub close_ms: Option<u64>,
}

struct OpenConn {
    idx: usize,
    data: Vec<u8>,
    /// Bytes that have arrived, and bytes the program took.
    arrived: usize,
    taken: usize,
}

/// `host.net` with time, readiness and shutdown (RFC-0003 section 6), on a virtual clock that
/// moves only inside `net_wait`, so every timing is exact and reproducible.
///
/// Externs:
/// - `@clock_now_ms() -> u64`
/// - `@net_wait(ptr<i32> ready, u32 cap, u64 until_ms) -> u32`: if nothing is ready, moves the
///   clock to the earlier of `until_ms` and the next host event. Then writes up to `cap` ready
///   ids, in this order: `-2` (shutdown reached; stays ready), `-1` (connections arrived since
///   `-1` was last reported: accept until `-1`), readable handles ascending (level-triggered); returns their count (0: `until_ms` reached).
/// - `@net_accept() -> i32`: a handle (lowest free number, like an fd), `-1` when none is
///   pending now, `-2` when none ever will be (always so from shutdown on)
/// - `@net_try_recv(i32, ptr<u8>, u32 cap) -> i32`: bytes taken, or `-1` (would block); `cap`
///   must be > 0
/// - `@net_send(i32, ptr<u8>, u32 len) -> u32`: always sends all `len` bytes
/// - `@net_close(i32)`, `@net_emit(i32, u32 kind, u32 value)` (counters use conn `-1`)
///
/// Any use of a handle that is not open (including a second close) is a protocol error.
pub struct AsyncNetHost {
    pub sc: Scenario,
    pub now_ms: u64,
    pub trace: Vec<ConnTrace>,
    pub log: Vec<NetEvent>,
    /// Most handles open at once, as the host saw it (criterion 4).
    pub peak_open: usize,
    /// `net_wait` calls allowed in a row while the clock does not move. A correct loop takes
    /// an event on every such call; one that keeps waiting after shutdown (`-2` stays ready)
    /// would spin forever, so it fails here instead.
    pub stall_limit: u32,
    stalls: u32,
    /// Connections accepted, connections that have arrived, and arrived when `-1` was last
    /// reported.
    next: usize,
    arrived: usize,
    reported: usize,
    open: HashMap<i32, OpenConn>,
    free: std::collections::BinaryHeap<std::cmp::Reverse<i32>>,
    next_handle: i32,
    /// Data arrivals: (time, handle, connection, bytes arrived by then).
    arrivals: std::collections::BinaryHeap<std::cmp::Reverse<(u64, i32, usize, usize)>>,
    /// Readable handles, kept up to date by `advance`.
    readable: std::collections::BTreeSet<i32>,
}

impl AsyncNetHost {
    pub fn new(sc: Scenario) -> Self {
        AsyncNetHost {
            trace: vec![ConnTrace::default(); sc.conns.len()],
            sc,
            now_ms: 0,
            log: Vec::new(),
            peak_open: 0,
            stall_limit: 100_000,
            stalls: 0,
            next: 0,
            arrived: 0,
            reported: 0,
            open: HashMap::new(),
            free: Default::default(),
            next_handle: 0,
            arrivals: Default::default(),
            readable: Default::default(),
        }
    }

    /// Delivers every connection and data arrival due by `now_ms`.
    fn advance(&mut self) {
        while self
            .sc
            .conns
            .get(self.arrived)
            .is_some_and(|c| c.arrive_ms <= self.now_ms)
        {
            self.arrived += 1;
        }
        while let Some(&std::cmp::Reverse((t, h, idx, upto))) = self.arrivals.peek() {
            if t > self.now_ms {
                break;
            }
            self.arrivals.pop();
            // A stale arrival of a closed connection whose handle was reused is ignored.
            if let Some(c) = self.open.get_mut(&h).filter(|c| c.idx == idx) {
                c.arrived = c.arrived.max(upto);
                if c.taken < c.arrived {
                    self.readable.insert(h);
                }
            }
        }
    }

    fn shut(&self) -> bool {
        self.now_ms >= self.sc.shutdown_ms
    }

    fn pending(&self) -> bool {
        !self.shut() && self.next < self.arrived
    }

    /// `-1` is edge-triggered: reported once per batch of new arrivals, so a program at its task
    /// limit is not woken again and again by connections it cannot take yet.
    fn ready(&self) -> Vec<i32> {
        let mut r = Vec::new();
        if self.shut() {
            r.push(-2);
        }
        if self.pending() && self.arrived > self.reported {
            r.push(-1);
        }
        r.extend(self.readable.iter().copied());
        r
    }

    /// The next time something can become ready, while nothing is (so before shutdown).
    fn next_event(&self) -> u64 {
        let arrive = self.sc.conns.get(self.arrived).map(|c| c.arrive_ms);
        let data = self.arrivals.peek().map(|a| a.0.0);
        [arrive, data, Some(self.sc.shutdown_ms)]
            .into_iter()
            .flatten()
            .min()
            .unwrap()
    }

    fn conn(&mut self, v: &Val, what: &str) -> Result<(i32, &mut OpenConn), String> {
        let h = conn_id(v)?;
        match self.open.get_mut(&h) {
            Some(c) => Ok((h, c)),
            None => Err(format!("{what} on handle {h}, which is not open")),
        }
    }

    /// Handles still open (0 after a correct run).
    pub fn open_handles(&self) -> usize {
        self.open.len()
    }

    /// Server L2 pass criteria 1-4 (RFC-0003 section 6) from what the host saw, exactly:
    /// every connection was accepted at its arrival and closed once; it received its line if
    /// the line was complete strictly before its deadline and shutdown (a line completing at
    /// the deadline instant is cancelled), and otherwise no bytes and a close at exactly
    /// min(accept + timeout, shutdown); no handle is left open; and the peak of open handles,
    /// measured by the host, is in `peak` (full scale: 9,000..=10,000).
    ///
    /// Not the whole L2 gate: criterion 5 (stale wakes: wakers are program values the host
    /// cannot see), bytes per suspended task and 0 tasks live at the end are reported by the
    /// program and checked in interp/tests/server_l2_async.rs. The interpreter runs one OS
    /// thread by construction.
    pub fn check_criteria_1_to_4(
        &self,
        peak: std::ops::RangeInclusive<usize>,
    ) -> Result<(), String> {
        if !peak.contains(&self.peak_open) {
            return Err(format!(
                "criterion 4: peak of open handles {} is outside {peak:?}",
                self.peak_open
            ));
        }
        if !self.open.is_empty() {
            return Err(format!("{} handle(s) left open", self.open.len()));
        }
        for (i, t) in self.trace.iter().enumerate() {
            let (Some(acc), Some(close)) = (t.accept_ms, t.close_ms) else {
                return Err(format!("connection {i} was not accepted and closed: {t:?}"));
            };
            if acc != self.sc.conns[i].arrive_ms {
                return Err(format!(
                    "connection {i} accepted at {acc} ms, not at its arrival"
                ));
            }
            match self.sc.echo(i, acc) {
                Some((line, done)) if t.sent != line || close != done => {
                    return Err(format!(
                        "connection {i}: line complete at {done} ms, got {} byte(s) sent, close at {close} ms",
                        t.sent.len()
                    ));
                }
                None if !t.sent.is_empty() || close != self.sc.close_at(acc) => {
                    return Err(format!(
                        "connection {i}: must be closed at {} ms with no bytes; {} byte(s) sent, close at {close} ms",
                        self.sc.close_at(acc),
                        t.sent.len()
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn typed(v: &Val, signed: bool, bits: u8, what: &str) -> Result<u64, String> {
    match v {
        Val::Int {
            v,
            signed: s,
            bits: b,
        } if *s == signed && *b == bits => Ok(*v),
        other => Err(format!(
            "{what}: expected an {}{bits} argument, got {other:?}",
            if signed { 'i' } else { 'u' }
        )),
    }
}

fn byte_ptr(v: &Val, elem: &Ty, what: &str) -> Result<(), String> {
    match v {
        Val::Ptr { pointee, .. } if **pointee == *elem => Ok(()),
        other => Err(format!(
            "{what}: expected a ptr<{elem:?}> argument, got {other:?}"
        )),
    }
}

impl Host for AsyncNetHost {
    fn call(&mut self, name: &str, args: &[Val], mem: &mut Memory) -> Result<Ext, String> {
        let i32v = |v: i32| Val::Int {
            v: v as u32 as u64,
            signed: true,
            bits: 32,
        };
        let u8t = Ty::Int {
            signed: false,
            bits: 8,
        };
        let ok = |v| Ok(Ext::Ret(v));
        match (name, args) {
            ("clock_now_ms", []) => ok(Val::Int {
                v: self.now_ms,
                signed: false,
                bits: 64,
            }),
            ("net_wait", [buf, cap, until]) => {
                let i32t = Ty::Int {
                    signed: true,
                    bits: 32,
                };
                byte_ptr(buf, &i32t, name)?;
                let cap = typed(cap, false, 32, name)? as usize;
                let until = typed(until, false, 64, name)?;
                if cap == 0 {
                    return Err("net_wait with cap 0".into());
                }
                self.advance();
                let before = self.now_ms;
                if self.ready().is_empty() && until > self.now_ms {
                    // Shutdown is always a next event, so this never waits forever.
                    self.now_ms = self.next_event().min(until);
                    self.advance();
                }
                self.stalls = if self.now_ms == before {
                    self.stalls + 1
                } else {
                    0
                };
                if self.stalls > self.stall_limit {
                    return Err(format!(
                        "net_wait called {} times at {} ms without the clock moving: the program \
                         is not taking its events (after shutdown, cancel every task and return)",
                        self.stalls, self.now_ms
                    ));
                }
                let ready = self.ready();
                if ready.contains(&-1) {
                    self.reported = self.arrived;
                }
                let n = ready.len().min(cap);
                for (k, id) in ready.into_iter().take(n).enumerate() {
                    mem.write(buf, k as u64, i32v(id))?;
                }
                ok(u32v(n as u64))
            }
            ("net_accept", []) => {
                if self.shut() || self.next == self.sc.conns.len() {
                    return ok(i32v(-2));
                }
                if !self.pending() {
                    return ok(i32v(-1));
                }
                let idx = self.next;
                self.next += 1;
                let h = match self.free.pop() {
                    Some(std::cmp::Reverse(h)) => h,
                    None => {
                        self.next_handle += 1;
                        self.next_handle - 1
                    }
                };
                let mut data = Vec::new();
                for (t, bytes) in &self.sc.conns[idx].chunks {
                    data.extend_from_slice(bytes);
                    self.arrivals
                        .push(std::cmp::Reverse((self.now_ms + t, h, idx, data.len())));
                }
                self.open.insert(
                    h,
                    OpenConn {
                        idx,
                        data,
                        arrived: 0,
                        taken: 0,
                    },
                );
                self.trace[idx].accept_ms = Some(self.now_ms);
                self.peak_open = self.peak_open.max(self.open.len());
                self.advance();
                ok(i32v(h))
            }
            ("net_try_recv", [c, buf, cap]) => {
                byte_ptr(buf, &u8t, name)?;
                let cap = typed(cap, false, 32, name)? as usize;
                if cap == 0 {
                    return Err("net_try_recv with cap 0 (0 would read as end of stream)".into());
                }
                let (h, conn) = self.conn(c, name)?;
                if conn.taken == conn.arrived {
                    return ok(i32v(-1));
                }
                let n = cap.min(conn.arrived - conn.taken);
                let bytes = conn.data[conn.taken..conn.taken + n].to_vec();
                conn.taken += n;
                let (idx, drained) = (conn.idx, conn.taken == conn.arrived);
                if drained {
                    self.readable.remove(&h);
                }
                for (k, &b) in bytes.iter().enumerate() {
                    let byte = Val::Int {
                        v: b as u64,
                        signed: false,
                        bits: 8,
                    };
                    mem.write(buf, k as u64, byte)?;
                }
                self.trace[idx].received.extend_from_slice(&bytes);
                ok(i32v(n as i32))
            }
            ("net_send", [c, buf, len]) => {
                byte_ptr(buf, &u8t, name)?;
                let len = typed(len, false, 32, name)?;
                let idx = self.conn(c, name)?.1.idx;
                for k in 0..len {
                    let b = u(&mem.read(buf, k)?)? as u8;
                    self.trace[idx].sent.push(b);
                }
                ok(u32v(len))
            }
            ("net_close", [c]) => {
                let (h, conn) = self.conn(c, name)?;
                let idx = conn.idx;
                self.open.remove(&h);
                self.readable.remove(&h);
                self.free.push(std::cmp::Reverse(h));
                self.trace[idx].close_ms = Some(self.now_ms);
                ok(Val::Unit)
            }
            ("net_emit", [c, kind, value]) => {
                self.log.push(NetEvent::Emit {
                    conn: conn_id(c)?,
                    kind: typed(kind, false, 32, name)? as u32,
                    value: typed(value, false, 32, name)? as u32,
                });
                ok(Val::Unit)
            }
            _ => Err(format!(
                "host.net (async) has no extern `{name}` taking {} argument(s)",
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
