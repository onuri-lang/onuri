fn add_into(dst: &mut [u32], src: &[u32]) {
    for (d, s) in dst.iter_mut().zip(src.iter()) {
        *d += *s;
    }
}

fn main() {
    let n = (host::input_len() as usize).min(32);
    let mut a = [0u32; 32];
    for i in 0..n {
        a[i] = host::input(i as u32);
    }
    let (first, second) = a[..n].split_at_mut(n / 2);
    add_into(first, second);
    for i in 0..n {
        host::output(a[i]);
    }
}
