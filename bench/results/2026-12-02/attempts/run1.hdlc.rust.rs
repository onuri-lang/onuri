struct Station {
    connected: bool,
    expected: u32,
    bytes: u32,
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

fn process(buf: &[u8], bad_escape: bool, stations: &mut [Station; 8], delivered: &mut u32) {
    let len = buf.len();
    if bad_escape {
        host::output(2);
        return;
    }
    if len > 32 {
        host::output(4);
        return;
    }
    if len < 4 {
        host::output(1);
        return;
    }
    let body = &buf[..len - 2];
    let fcs = ((buf[len - 2] as u32) << 8) | (buf[len - 1] as u32);
    let crc = crc16(body);
    if crc != fcs {
        host::output(3);
        host::output(crc);
        return;
    }
    let addr = buf[0] as u32;
    if addr >= 8 {
        host::output(6);
        return;
    }
    let c = buf[1] as u32;
    let payload = &buf[2..len - 2];
    let st = &mut stations[addr as usize];
    if c & 1 == 0 {
        let ns = (c >> 1) & 7;
        if !st.connected {
            host::output(7);
        } else if ns != st.expected {
            host::output(5);
            host::output(st.expected);
        } else {
            let sum: u32 = payload.iter().map(|&b| b as u32).sum();
            host::output(0);
            host::output(addr);
            host::output(payload.len() as u32);
            host::output(sum);
            st.expected = (ns + 1) % 8;
            st.bytes += payload.len() as u32;
            *delivered += 1;
        }
        return;
    }
    if !payload.is_empty() {
        host::output(8);
        return;
    }
    if c & 3 == 1 {
        if !st.connected {
            host::output(7);
        } else {
            host::output(0);
            host::output(addr);
            host::output(st.expected);
        }
        return;
    }
    let u = c & 0xEF;
    if u == 0x2F {
        st.connected = true;
        st.expected = 0;
        st.bytes = 0;
        host::output(0);
        host::output(addr);
    } else if u == 0x43 {
        if !st.connected {
            host::output(7);
        } else {
            host::output(0);
            host::output(addr);
            host::output(st.bytes);
            st.connected = false;
        }
    } else {
        host::output(8);
    }
}

fn main() {
    let n = host::input_len();
    let mut stations: [Station; 8] = [
        Station { connected: false, expected: 0, bytes: 0 },
        Station { connected: false, expected: 0, bytes: 0 },
        Station { connected: false, expected: 0, bytes: 0 },
        Station { connected: false, expected: 0, bytes: 0 },
        Station { connected: false, expected: 0, bytes: 0 },
        Station { connected: false, expected: 0, bytes: 0 },
        Station { connected: false, expected: 0, bytes: 0 },
        Station { connected: false, expected: 0, bytes: 0 },
    ];
    let mut delivered: u32 = 0;
    let mut buf = [0u8; 256];
    let mut blen: usize = 0;
    let mut raw: usize = 0;
    let mut esc = false;
    let mut started = false;

    for i in 0..n {
        let b = (host::input(i) & 0xFF) as u8;
        if !started {
            if b == 0x7E {
                started = true;
                blen = 0;
                raw = 0;
                esc = false;
            }
            continue;
        }
        if b == 0x7E {
            if raw > 0 {
                process(&buf[..blen], esc, &mut stations, &mut delivered);
            }
            blen = 0;
            raw = 0;
            esc = false;
            continue;
        }
        raw += 1;
        if esc {
            if blen < buf.len() {
                buf[blen] = b ^ 0x20;
            }
            blen += 1;
            esc = false;
        } else if b == 0x7D {
            esc = true;
        } else {
            if blen < buf.len() {
                buf[blen] = b;
            }
            blen += 1;
        }
    }
    let incomplete = started && raw > 0;
    host::output(delivered);
    host::output(if incomplete { 1 } else { 0 });
    for (a, st) in stations.iter().enumerate() {
        if st.connected {
            host::output(a as u32);
            host::output(st.bytes);
        }
    }
}
