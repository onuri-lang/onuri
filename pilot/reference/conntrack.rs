#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Closed,
    SynRcvd,
    Established,
    CloseWait,
}

#[derive(Clone, Copy)]
struct Conn {
    state: State,
    handle: i32,
    total: u32,
    idle: u32,
    bad: u32,
    born: u32,
}

impl Conn {
    fn new() -> Conn {
        Conn {
            state: State::Closed,
            handle: 0,
            total: 0,
            idle: 0,
            bad: 0,
            born: 0,
        }
    }

    fn is_open(&self) -> bool {
        self.state != State::Closed
    }

    fn idle_limit(&self) -> u32 {
        if self.state == State::SynRcvd {
            2
        } else {
            3
        }
    }
}

#[derive(Default)]
struct Counts {
    opened: u32,
    timeouts: u32,
    evicted: u32,
    violations: u32,
}

struct Tracker {
    conns: [Conn; 8],
    stamp: u32,
    counts: Counts,
}

impl Tracker {
    fn new() -> Tracker {
        Tracker {
            conns: [Conn::new(); 8],
            stamp: 0,
            counts: Counts::default(),
        }
    }

    fn open_count(&self) -> usize {
        self.conns.iter().filter(|c| c.is_open()).count()
    }

    /// Closes connection `id`; a CLOSE_WAIT connection sends its total first if `send_total`.
    fn close(&mut self, id: usize, send_total: bool) {
        let c = &mut self.conns[id];
        if send_total && c.state == State::CloseWait {
            host::conn_send(c.handle, c.total);
        }
        host::conn_close(c.handle);
        c.state = State::Closed;
    }

    fn open(&mut self, id: usize) {
        let handle = host::conn_open(id as u32);
        self.conns[id] = Conn {
            state: State::SynRcvd,
            handle,
            total: 0,
            idle: 0,
            bad: 0,
            born: self.stamp,
        };
        self.stamp += 1;
        self.counts.opened += 1;
    }

    fn tick(&mut self) -> u32 {
        let mut closed = 0;
        for id in 0..8 {
            if !self.conns[id].is_open() {
                continue;
            }
            self.conns[id].idle += 1;
            if self.conns[id].idle >= self.conns[id].idle_limit() {
                self.close(id, true);
                self.counts.timeouts += 1;
                closed += 1;
            }
        }
        closed
    }

    fn syn(&mut self, id: usize) -> u32 {
        if self.open_count() == 4 {
            let victim = (0..8)
                .filter(|&i| self.conns[i].state == State::SynRcvd)
                .min_by_key(|&i| self.conns[i].born);
            match victim {
                Some(v) => {
                    self.close(v, false);
                    self.counts.evicted += 1;
                }
                None => return 2,
            }
        }
        self.open(id);
        0
    }

    fn invalid(&mut self, id: usize) -> u32 {
        if !self.conns[id].is_open() {
            return 1;
        }
        self.conns[id].bad += 1;
        if self.conns[id].bad == 3 {
            self.close(id, false);
            self.counts.violations += 1;
            3
        } else {
            1
        }
    }

    fn event(&mut self, kind: u32, id: usize, arg: u32) -> u32 {
        let state = self.conns[id].state;
        if state != State::Closed {
            self.conns[id].idle = 0;
        }
        match (kind, state) {
            (1, State::Closed) => self.syn(id),
            (2, State::SynRcvd) => {
                self.conns[id].state = State::Established;
                0
            }
            (3, State::Established) => {
                let c = &mut self.conns[id];
                host::conn_send(c.handle, arg);
                c.total = c.total.wrapping_add(arg);
                0
            }
            (4, State::Established) => {
                self.conns[id].state = State::CloseWait;
                0
            }
            (5, State::CloseWait) => {
                self.close(id, true);
                0
            }
            (6, s) if s != State::Closed => {
                self.close(id, false);
                0
            }
            _ => self.invalid(id),
        }
    }

    fn shutdown(&mut self) {
        for id in 0..8 {
            if self.conns[id].is_open() {
                self.close(id, true);
            }
        }
    }
}

fn main() {
    let mut t = Tracker::new();
    let events = host::input_len() / 3;
    for e in 0..events {
        let kind = host::input(e * 3);
        let id = host::input(e * 3 + 1);
        let arg = host::input(e * 3 + 2);
        let status = if kind == 7 {
            t.tick()
        } else if !(1..=6).contains(&kind) || id >= 8 {
            4
        } else {
            t.event(kind, id as usize, arg)
        };
        host::output(status);
    }
    t.shutdown();
    let c = &t.counts;
    for v in [c.opened, c.timeouts, c.evicted, c.violations] {
        host::output(v);
    }
}
