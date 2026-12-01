fn fletcher16(d: &[u8]) -> u32 {
    let mut a: u32 = 0;
    let mut b: u32 = 0;
    for &x in d {
        a = (a + x as u32) % 255;
        b = (b + a) % 255;
    }
    b * 256 + a
}

fn main() {
    let n = (host::input_len() as usize).min(40);
    let mut buf = [0u8; 40];
    for i in 0..n {
        buf[i] = host::input(i as u32) as u8;
    }
    let data = &buf[..n];
    let (first, second) = data.split_at(n / 2);
    host::output(fletcher16(data));
    host::output(fletcher16(first));
    host::output(fletcher16(second));
}
