const FLAG: u32 = 0x7E;
const ESC: u32 = 0x7D;
const MAX_CONTENT: usize = 32;

fn crc16(data: &[u32]) -> u32 {
    let mut crc: u32 = 0xFFFF;
    for &b in data {
        crc ^= b << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                ((crc << 1) ^ 0x1021) & 0xFFFF
            } else {
                (crc << 1) & 0xFFFF
            };
        }
    }
    crc
}

/// Why a frame was rejected.
enum Reject {
    TooShort,
    BadEscape,
    BadFcs(u32),
    TooLong,
    OutOfSequence(u32),
    UnknownStation,
    NotConnected,
    BadCommand,
}

impl Reject {
    fn output(&self) {
        match *self {
            Reject::TooShort => host::output(1),
            Reject::BadEscape => host::output(2),
            Reject::BadFcs(crc) => {
                host::output(3);
                host::output(crc);
            }
            Reject::TooLong => host::output(4),
            Reject::OutOfSequence(expected) => {
                host::output(5);
                host::output(expected);
            }
            Reject::UnknownStation => host::output(6),
            Reject::NotConnected => host::output(7),
            Reject::BadCommand => host::output(8),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Station {
    connected: bool,
    expected: u32,
    bytes: u32,
}

/// The content of one frame, collected between two flags.
struct Collector {
    buf: [u32; MAX_CONTENT],
    len: usize,
    escaped: bool,
}

impl Collector {
    fn new() -> Self {
        Collector {
            buf: [0; MAX_CONTENT],
            len: 0,
            escaped: false,
        }
    }

    fn push(&mut self, b: u32) {
        if self.len < MAX_CONTENT {
            self.buf[self.len] = b;
        }
        self.len += 1;
    }

    fn is_empty(&self) -> bool {
        self.len == 0 && !self.escaped
    }

    fn reset(&mut self) {
        self.len = 0;
        self.escaped = false;
    }
}

struct Decoder {
    stations: [Station; 8],
    delivered: u32,
}

impl Decoder {
    fn frame(&mut self, f: &Collector) -> Result<Vec<u32>, Reject> {
        if f.escaped {
            return Err(Reject::BadEscape);
        }
        if f.len > MAX_CONTENT {
            return Err(Reject::TooLong);
        }
        if f.len < 4 {
            return Err(Reject::TooShort);
        }
        let content = &f.buf[..f.len];
        let (body, fcs) = content.split_at(f.len - 2);
        let crc = crc16(body);
        if crc != (fcs[0] << 8 | fcs[1]) {
            return Err(Reject::BadFcs(crc));
        }
        let (addr, ctrl, payload) = (body[0], body[1], &body[2..]);
        if addr >= 8 {
            return Err(Reject::UnknownStation);
        }
        let st = &mut self.stations[addr as usize];
        if ctrl & 1 == 0 {
            if !st.connected {
                return Err(Reject::NotConnected);
            }
            let ns = (ctrl >> 1) & 7;
            if ns != st.expected {
                return Err(Reject::OutOfSequence(st.expected));
            }
            st.expected = (ns + 1) % 8;
            st.bytes += payload.len() as u32;
            self.delivered += 1;
            let sum: u32 = payload.iter().sum();
            return Ok(vec![addr, payload.len() as u32, sum]);
        }
        if !payload.is_empty() {
            return Err(Reject::BadCommand);
        }
        if ctrl & 3 == 1 {
            if !st.connected {
                return Err(Reject::NotConnected);
            }
            return Ok(vec![addr, st.expected]);
        }
        match ctrl & 0xEF {
            0x2F => {
                *st = Station {
                    connected: true,
                    expected: 0,
                    bytes: 0,
                };
                Ok(vec![addr])
            }
            0x43 => {
                if !st.connected {
                    return Err(Reject::NotConnected);
                }
                st.connected = false;
                Ok(vec![addr, st.bytes])
            }
            _ => Err(Reject::BadCommand),
        }
    }
}

fn main() {
    let n = host::input_len();
    let mut dec = Decoder {
        stations: [Station::default(); 8],
        delivered: 0,
    };
    let mut cur = Collector::new();
    let mut started = false;
    for i in 0..n {
        let b = host::input(i);
        if !started {
            started = b == FLAG;
        } else if b == FLAG {
            if !cur.is_empty() {
                match dec.frame(&cur) {
                    Ok(values) => {
                        host::output(0);
                        for v in values {
                            host::output(v);
                        }
                    }
                    Err(r) => r.output(),
                }
            }
            cur.reset();
        } else if cur.escaped {
            cur.push(b ^ 0x20);
            cur.escaped = false;
        } else if b == ESC {
            cur.escaped = true;
        } else {
            cur.push(b);
        }
    }
    host::output(dec.delivered);
    host::output(if cur.is_empty() { 0 } else { 1 });
    for (addr, st) in dec.stations.iter().enumerate() {
        if st.connected {
            host::output(addr as u32);
            host::output(st.bytes);
        }
    }
}
