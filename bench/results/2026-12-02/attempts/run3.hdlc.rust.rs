struct Station {
    connected: bool,
    expected: u32,
    bytes: u32,
}

struct State {
    stations: [Station; 8],
    delivered: u32,
}

fn crc16(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF;
    for &b in data {
        crc ^= (b as u32) << 8;
        for _ in 0..8 {
            if crc & 0x8000 != 0 {
                crc = ((crc << 1) ^ 0x1021) & 0xFFFF;
            } else {
                crc = (crc << 1) & 0xFFFF;
            }
        }
    }
    crc
}

fn process(st: &mut State, content: &[u8], bad: bool) {
    let n = content.len();
    if bad {
        host::output(2);
        return;
    }
    if n > 32 {
        host::output(4);
        return;
    }
    if n < 4 {
        host::output(1);
        return;
    }
    let body = &content[..n - 2];
    let fcs = ((content[n - 2] as u32) << 8) | (content[n - 1] as u32);
    let crc = crc16(body);
    if crc != fcs {
        host::output(3);
        host::output(crc);
        return;
    }
    let addr = content[0] as usize;
    if addr >= 8 {
        host::output(6);
        return;
    }
    let c = content[1] as u32;
    let payload = &content[2..n - 2];
    let s = &mut st.stations[addr];
    if c & 1 == 0 {
        let ns = (c >> 1) & 7;
        if !s.connected {
            host::output(7);
        } else if ns != s.expected {
            host::output(5);
            host::output(s.expected);
        } else {
            let mut sum: u32 = 0;
            for &b in payload {
                sum += b as u32;
            }
            host::output(0);
            host::output(addr as u32);
            host::output(payload.len() as u32);
            host::output(sum);
            s.expected = (ns + 1) % 8;
            s.bytes += payload.len() as u32;
            st.delivered += 1;
        }
        return;
    }
    if !payload.is_empty() {
        host::output(8);
        return;
    }
    if c & 3 == 1 {
        if !s.connected {
            host::output(7);
        } else {
            host::output(0);
            host::output(addr as u32);
            host::output(s.expected);
        }
        return;
    }
    let u = c & 0xEF;
    if u == 0x2F {
        s.connected = true;
        s.expected = 0;
        s.bytes = 0;
        host::output(0);
        host::output(addr as u32);
    } else if u == 0x43 {
        if !s.connected {
            host::output(7);
        } else {
            host::output(0);
            host::output(addr as u32);
            host::output(s.bytes);
            s.connected = false;
        }
    } else {
        host::output(8);
    }
}

fn main() {
    let mut st = State {
        stations: [
            Station { connected: false, expected: 0, bytes: 0 },
            Station { connected: false, expected: 0, bytes: 0 },
            Station { connected: false, expected: 0, bytes: 0 },
            Station { connected: false, expected: 0, bytes: 0 },
            Station { connected: false, expected: 0, bytes: 0 },
            Station { connected: false, expected: 0, bytes: 0 },
            Station { connected: false, expected: 0, bytes: 0 },
            Station { connected: false, expected: 0, bytes: 0 },
        ],
        delivered: 0,
    };
    let len = host::input_len();
    let mut buf = [0u8; 512];
    let mut blen: usize = 0;
    let mut raw: usize = 0;
    let mut esc = false;
    let mut in_frame = false;
    let mut i: u32 = 0;
    while i < len {
        let b = (host::input(i) & 0xFF) as u8;
        i += 1;
        if b == 0x7E {
            if in_frame && raw > 0 {
                let bad = esc;
                process(&mut st, &buf[..blen], bad);
            }
            in_frame = true;
            blen = 0;
            raw = 0;
            esc = false;
            continue;
        }
        if !in_frame {
            continue;
        }
        raw += 1;
        if esc {
            if blen < buf.len() {
                buf[blen] = b ^ 0x20;
                blen += 1;
            }
            esc = false;
        } else if b == 0x7D {
            esc = true;
        } else {
            if blen < buf.len() {
                buf[blen] = b;
                blen += 1;
            }
        }
    }
    let incomplete = in_frame && raw > 0;
    host::output(st.delivered);
    host::output(if incomplete { 1 } else { 0 });
    for a in 0..8 {
        if st.stations[a].connected {
            host::output(a as u32);
            host::output(st.stations[a].bytes);
        }
    }
}
