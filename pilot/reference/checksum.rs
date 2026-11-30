fn fletcher(d: &[u8]) -> u32 {
    let (mut a, mut b) = (0u32, 0u32);
    for &x in d {
        a = (a + x as u32) % 255;
        b = (b + a) % 255;
    }
    b * 256 + a
}

fn main() {
    let mut buf = [0u8; 40];
    let n = host::input_len() as usize;
    for i in 0..n {
        buf[i] = host::input(i as u32) as u8;
    }
    let h = n / 2;
    host::output(fletcher(&buf[..n]));
    host::output(fletcher(&buf[..h]));
    host::output(fletcher(&buf[h..n]));
}
