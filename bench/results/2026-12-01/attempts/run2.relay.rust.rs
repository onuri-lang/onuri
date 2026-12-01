#![allow(unused_unsafe)]

struct Conn {
    h: i32,
}

impl Drop for Conn {
    fn drop(&mut self) {
        unsafe { host::conn_close(self.h) }
    }
}

struct Session {
    conn: Conn,
    sent: u32,
}

impl Drop for Session {
    fn drop(&mut self) {
        // conn field is dropped (and closed) right after this.
    }
}

fn connect(id: u32) -> Conn {
    Conn { h: unsafe { host::conn_open(id) } }
}

fn serve(s: &mut Session, count: u32) {
    for v in 1..=count {
        unsafe { host::conn_send(s.conn.h, v) }
        s.sent += 1;
    }
}

fn finish(s: Session) -> u32 {
    s.sent
    // s dropped here: connection closed exactly once
}

fn main() {
    let n = unsafe { host::input_len() };
    let mut i = 0;
    while i + 1 < n {
        let id = unsafe { host::input(i) };
        let count = unsafe { host::input(i + 1) };
        let mut s = Session { conn: connect(id), sent: 0 };
        serve(&mut s, count);
        let r = finish(s);
        unsafe { host::output(r) }
        i += 2;
    }
}
