fn field(rec: &[u32], k: u32) -> &[u32] {
    rec.split(|&x| x == 0).nth(k as usize).unwrap_or(&[])
}

fn main() {
    let n = host::input_len() - 1;
    let mut rec = [0u32; 40];
    for i in 0..n {
        rec[i as usize] = host::input(i);
    }
    let f = field(&rec[..n as usize], host::input(n));
    host::output(f.len() as u32);
    host::output(f.iter().sum());
}
