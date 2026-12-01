struct Conn {
    h: i32,
}

impl Drop for Conn {
    fn drop(&mut self) {
        host::conn_close(self.h);
    }
}

struct Session {
    conn: Conn,
    sent: u32,
}

impl Drop for Session {
    fn drop(&mut self) {
        // The connection field is dropped (and closed) right after this.
    }
}

fn connect(id: u32) -> Conn {
    Conn { h: host::conn_open(id) }
}

fn serve(s: &mut Session, count: u32) {
    for v in 1..=count {
        host::conn_send(s.conn.h, v);
        s.sent += 1;
    }
}

fn finish(s: Session) -> u32 {
    let n = s.sent;
    drop(s);
    n
}

fn main() {
    let len = host::input_len();
    let mut i = 0;
    while i + 1 < len {
        let id = host::input(i);
        let count = host::input(i + 1);
        let conn = connect(id);
        let mut s = Session { conn, sent: 0 };
        serve(&mut s, count);
        let n = finish(s);
        host::output(n);
        i += 2;
    }
}
