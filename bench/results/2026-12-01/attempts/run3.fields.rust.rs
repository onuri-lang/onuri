fn field(rec: &[u32], k: u32) -> Option<&[u32]> {
    rec.split(|&x| x == 0).nth(k as usize)
}

fn main() {
    let len = host::input_len();
    if len == 0 {
        host::output(0);
        host::output(0);
        return;
    }
    let n = ((len - 1) as usize).min(40);
    let mut rec = [0u32; 40];
    for i in 0..n {
        rec[i] = host::input(i as u32);
    }
    let k = host::input(len - 1);
    match field(&rec[..n], k) {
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
