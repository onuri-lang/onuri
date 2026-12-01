fn decode(pos: &mut u32) -> u32 {
    let mut value: u32 = 0;
    let mut shift: u32 = 0;
    loop {
        let b = host::input(*pos);
        *pos += 1;
        if shift < 32 {
            value |= (b & 0x7f).wrapping_shl(shift);
        }
        if b & 0x80 == 0 {
            return value;
        }
        shift += 7;
    }
}

fn main() {
    let len = host::input_len();
    let mut pos: u32 = 0;
    let mut count: u32 = 0;
    while pos < len {
        host::output(decode(&mut pos));
        count += 1;
    }
    host::output(count);
}
