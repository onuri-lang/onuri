fn decode(msg: &[u32], pos: &mut usize) -> u32 {
    let (mut v, mut shift) = (0u32, 0);
    loop {
        let b = msg[*pos];
        *pos += 1;
        v |= (b & 127) << shift;
        if b < 128 {
            return v;
        }
        shift += 7;
    }
}

fn main() {
    let msg: Vec<u32> = (0..host::input_len()).map(host::input).collect();
    let (mut pos, mut count) = (0, 0);
    while pos < msg.len() {
        host::output(decode(&msg, &mut pos));
        count += 1;
    }
    host::output(count);
}
