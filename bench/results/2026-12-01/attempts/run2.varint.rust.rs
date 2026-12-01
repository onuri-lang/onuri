fn decode(pos: &mut u32) -> u32 {
    let mut v: u32 = 0;
    let mut shift = 0;
    loop {
        let b = host::input(*pos);
        *pos += 1;
        v |= (b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return v;
        }
        shift += 7;
    }
}

fn main() {
    let n = host::input_len();
    let mut pos = 0;
    let mut count = 0;
    while pos < n {
        host::output(decode(&mut pos));
        count += 1;
    }
    host::output(count);
}
