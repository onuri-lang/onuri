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
    s.sent
}

fn main() {
    let mut i = 0;
    while i + 1 < host::input_len() {
        let mut s = Session { conn: connect(host::input(i)), sent: 0 };
        serve(&mut s, host::input(i + 1));
        host::output(finish(s));
        i += 2;
    }
}
