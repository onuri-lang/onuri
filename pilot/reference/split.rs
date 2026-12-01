fn add_into(dst: &mut [u32], src: &[u32]) {
    for (d, s) in dst.iter_mut().zip(src) {
        *d += s;
    }
}

fn main() {
    let n = host::input_len() as usize;
    let mut a = [0u32; 32];
    for i in 0..n {
        a[i] = host::input(i as u32);
    }
    let (first, second) = a[..n].split_at_mut(n / 2);
    add_into(first, second);
    for x in &a[..n] {
        host::output(*x);
    }
}
