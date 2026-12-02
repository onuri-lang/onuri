#![allow(unused_unsafe)]

const CLOSED: u8 = 0;
const SYN_RCVD: u8 = 1;
const ESTABLISHED: u8 = 2;
const CLOSE_WAIT: u8 = 3;

#[derive(Clone, Copy)]
struct Conn {
    state: u8,
    h: i32,
    total: u32,
    idle: u32,
    bad: u32,
    opened: u32,
}

fn out(v: u32) {
    unsafe { host::output(v) }
}

fn close_conn(c: &mut Conn, send_total: bool) {
    if send_total {
        unsafe { host::conn_send(c.h, c.total) }
    }
    unsafe { host::conn_close(c.h) }
    c.state = CLOSED;
    c.h = 0;
    c.total = 0;
    c.idle = 0;
    c.bad = 0;
}

fn main() {
    let empty = Conn { state: CLOSED, h: 0, total: 0, idle: 0, bad: 0, opened: 0 };
    let mut conns = [empty; 8];
    let mut seq: u32 = 0;
    let mut n_opened: u32 = 0;
    let mut n_timeout: u32 = 0;
    let mut n_evicted: u32 = 0;
    let mut n_violation: u32 = 0;

    let len = unsafe { host::input_len() };
    let mut i: u32 = 0;
    while i + 3 <= len {
        let kind = unsafe { host::input(i) };
        let id = unsafe { host::input(i + 1) };
        let arg = unsafe { host::input(i + 2) };
        i += 3;

        if kind == 7 {
            let mut closed = 0u32;
            for c in conns.iter_mut() {
                if c.state != CLOSED {
                    c.idle += 1;
                    let limit = if c.state == SYN_RCVD { 2 } else { 3 };
                    if c.idle >= limit {
                        let send = c.state == CLOSE_WAIT;
                        close_conn(c, send);
                        closed += 1;
                        n_timeout += 1;
                    }
                }
            }
            out(closed);
            continue;
        }
        if kind < 1 || kind > 7 || id >= 8 {
            out(4);
            continue;
        }
        let idx = id as usize;
        if conns[idx].state != CLOSED {
            conns[idx].idle = 0;
        }
        let st = conns[idx].state;
        let valid = match kind {
            1 => st == CLOSED,
            2 => st == SYN_RCVD,
            3 => st == ESTABLISHED,
            4 => st == ESTABLISHED,
            5 => st == CLOSE_WAIT,
            6 => st != CLOSED,
            _ => false,
        };
        if !valid {
            if st != CLOSED {
                conns[idx].bad += 1;
                if conns[idx].bad >= 3 {
                    close_conn(&mut conns[idx], false);
                    n_violation += 1;
                    out(3);
                } else {
                    out(1);
                }
            } else {
                out(1);
            }
            continue;
        }
        match kind {
            1 => {
                let open_count = conns.iter().filter(|c| c.state != CLOSED).count();
                if open_count >= 4 {
                    let mut best: Option<usize> = None;
                    for (j, c) in conns.iter().enumerate() {
                        if c.state == SYN_RCVD {
                            match best {
                                None => best = Some(j),
                                Some(b) => {
                                    if c.opened < conns[b].opened {
                                        best = Some(j);
                                    }
                                }
                            }
                        }
                    }
                    match best {
                        None => {
                            out(2);
                            continue;
                        }
                        Some(b) => {
                            close_conn(&mut conns[b], false);
                            n_evicted += 1;
                        }
                    }
                }
                let h = unsafe { host::conn_open(id) };
                seq += 1;
                n_opened += 1;
                let c = &mut conns[idx];
                c.state = SYN_RCVD;
                c.h = h;
                c.total = 0;
                c.idle = 0;
                c.bad = 0;
                c.opened = seq;
                out(0);
            }
            2 => {
                conns[idx].state = ESTABLISHED;
                out(0);
            }
            3 => {
                let h = conns[idx].h;
                unsafe { host::conn_send(h, arg) }
                conns[idx].total = conns[idx].total.wrapping_add(arg);
                out(0);
            }
            4 => {
                conns[idx].state = CLOSE_WAIT;
                out(0);
            }
            5 => {
                close_conn(&mut conns[idx], true);
                out(0);
            }
            6 => {
                close_conn(&mut conns[idx], false);
                out(0);
            }
            _ => {
                out(4);
            }
        }
    }

    for c in conns.iter_mut() {
        if c.state != CLOSED {
            let send = c.state == CLOSE_WAIT;
            close_conn(c, send);
        }
    }
    out(n_opened);
    out(n_timeout);
    out(n_evicted);
    out(n_violation);
}
