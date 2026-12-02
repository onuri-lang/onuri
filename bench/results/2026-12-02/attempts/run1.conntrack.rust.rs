const CLOSED: u8 = 0;
const SYN_RCVD: u8 = 1;
const ESTABLISHED: u8 = 2;
const CLOSE_WAIT: u8 = 3;

#[derive(Clone, Copy)]
struct Conn {
    state: u8,
    handle: i32,
    total: u32,
    idle: u32,
    bad: u32,
    opened_at: u32,
}

const EMPTY: Conn = Conn {
    state: CLOSED,
    handle: 0,
    total: 0,
    idle: 0,
    bad: 0,
    opened_at: 0,
};

fn close_conn(c: &mut Conn, send_total: bool) {
    if send_total {
        host::conn_send(c.handle, c.total);
    }
    host::conn_close(c.handle);
    *c = EMPTY;
}

fn main() {
    let mut conns: [Conn; 8] = [EMPTY; 8];
    let mut opened: u32 = 0;
    let mut timed_out: u32 = 0;
    let mut evicted: u32 = 0;
    let mut violations: u32 = 0;
    let mut open_seq: u32 = 0;

    let n = host::input_len();
    let mut i: u32 = 0;
    while i + 2 < n {
        let kind = host::input(i);
        let id = host::input(i + 1);
        let arg = host::input(i + 2);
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
                        timed_out += 1;
                    }
                }
            }
            host::output(closed);
            continue;
        }

        if kind < 1 || kind > 7 || id >= 8 {
            host::output(4);
            continue;
        }

        let idx = id as usize;
        if conns[idx].state != CLOSED {
            conns[idx].idle = 0;
        }
        let state = conns[idx].state;

        let valid = match kind {
            1 => state == CLOSED,
            2 => state == SYN_RCVD,
            3 => state == ESTABLISHED,
            4 => state == ESTABLISHED,
            5 => state == CLOSE_WAIT,
            6 => state != CLOSED,
            _ => false,
        };

        if !valid {
            if state != CLOSED {
                conns[idx].bad += 1;
                if conns[idx].bad >= 3 {
                    close_conn(&mut conns[idx], false);
                    violations += 1;
                    host::output(3);
                } else {
                    host::output(1);
                }
            } else {
                host::output(1);
            }
            continue;
        }

        let mut status = 0u32;
        match kind {
            1 => {
                let open_count = conns.iter().filter(|c| c.state != CLOSED).count();
                let mut can_open = true;
                if open_count >= 4 {
                    let mut victim: Option<usize> = None;
                    for (j, c) in conns.iter().enumerate() {
                        if c.state == SYN_RCVD {
                            match victim {
                                None => victim = Some(j),
                                Some(v) => {
                                    if c.opened_at < conns[v].opened_at {
                                        victim = Some(j);
                                    }
                                }
                            }
                        }
                    }
                    match victim {
                        Some(v) => {
                            close_conn(&mut conns[v], false);
                            evicted += 1;
                        }
                        None => {
                            can_open = false;
                            status = 2;
                        }
                    }
                }
                if can_open {
                    let h = host::conn_open(id);
                    open_seq += 1;
                    opened += 1;
                    conns[idx] = Conn {
                        state: SYN_RCVD,
                        handle: h,
                        total: 0,
                        idle: 0,
                        bad: 0,
                        opened_at: open_seq,
                    };
                }
            }
            2 => {
                conns[idx].state = ESTABLISHED;
            }
            3 => {
                host::conn_send(conns[idx].handle, arg);
                conns[idx].total = conns[idx].total.wrapping_add(arg);
            }
            4 => {
                conns[idx].state = CLOSE_WAIT;
            }
            5 => {
                close_conn(&mut conns[idx], true);
            }
            6 => {
                close_conn(&mut conns[idx], false);
            }
            _ => {}
        }
        host::output(status);
    }

    for c in conns.iter_mut() {
        if c.state != CLOSED {
            let send = c.state == CLOSE_WAIT;
            close_conn(c, send);
        }
    }

    host::output(opened);
    host::output(timed_out);
    host::output(evicted);
    host::output(violations);
}
