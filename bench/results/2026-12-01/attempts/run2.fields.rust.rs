fn field(rec: &[u32], k: u32) -> Option<&[u32]> {
    rec.split(|&x| x == 0).nth(k as usize)
}

fn main() {
    let total = host::input_len();
    if total == 0 {
        host::output(0);
        host::output(0);
        return;
    }
    let n = ((total - 1) as usize).min(40);
    let mut buf = [0u32; 40];
    for i in 0..n {
        buf[i] = host::input(i as u32);
    }
    let k = host::input(total - 1);
    match field(&buf[..n], k) {
        Some(f) => {
            host::output(f.len() as u32);
            host::output(f.iter().sum());
        }
        None => {
            host::output(0);
            host::output(0);
        }
    }
}
