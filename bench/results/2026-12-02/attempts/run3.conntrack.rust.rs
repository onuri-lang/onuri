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
    let mut seq: u32 = 0;

    let n = host::input_len();
    let mut i: u32 = 0;
    while i + 2 < n {
        let kind = host::input(i);
        let id = host::input(i + 1);
        let arg = host::input(i + 2);
        i += 3;

        if kind == 7 {
            let mut closed = 0u32;
            for k in 0..8 {
                let c = &mut conns[k];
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
        let status: u32;
        if !valid {
            if state != CLOSED {
                conns[idx].bad += 1;
                if conns[idx].bad >= 3 {
                    close_conn(&mut conns[idx], false);
                    violations += 1;
                    status = 3;
                } else {
                    status = 1;
                }
            } else {
                status = 1;
            }
        } else {
            match kind {
                1 => {
                    let open_count = conns.iter().filter(|c| c.state != CLOSED).count();
                    let mut ok = true;
                    if open_count >= 4 {
                        let mut best: Option<usize> = None;
                        for k in 0..8 {
                            if conns[k].state == SYN_RCVD {
                                match best {
                                    None => best = Some(k),
                                    Some(b) => {
                                        if conns[k].opened_at < conns[b].opened_at {
                                            best = Some(k);
                                        }
                                    }
                                }
                            }
                        }
                        match best {
                            Some(b) => {
                                close_conn(&mut conns[b], false);
                                evicted += 1;
                            }
                            None => ok = false,
                        }
                    }
                    if ok {
                        let h = host::conn_open(id);
                        seq += 1;
                        conns[idx] = Conn {
                            state: SYN_RCVD,
                            handle: h,
                            total: 0,
                            idle: 0,
                            bad: 0,
                            opened_at: seq,
                        };
                        opened += 1;
                        status = 0;
                    } else {
                        status = 2;
                    }
                }
                2 => {
                    conns[idx].state = ESTABLISHED;
                    status = 0;
                }
                3 => {
                    host::conn_send(conns[idx].handle, arg);
                    conns[idx].total = conns[idx].total.wrapping_add(arg);
                    status = 0;
                }
                4 => {
                    conns[idx].state = CLOSE_WAIT;
                    status = 0;
                }
                5 => {
                    close_conn(&mut conns[idx], true);
                    status = 0;
                }
                _ => {
                    close_conn(&mut conns[idx], false);
                    status = 0;
                }
            }
        }
        host::output(status);
    }

    for k in 0..8 {
        if conns[k].state != CLOSED {
            let send = conns[k].state == CLOSE_WAIT;
            close_conn(&mut conns[k], send);
        }
    }
    host::output(opened);
    host::output(timed_out);
    host::output(evicted);
    host::output(violations);
}
