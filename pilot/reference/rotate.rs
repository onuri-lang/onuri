fn reverse(v: &mut [u32]) {
    let n = v.len();
    for i in 0..n / 2 {
        v.swap(i, n - 1 - i);
    }
}

fn main() {
    let k = host::input(0) as usize;
    let n = host::input_len() as usize - 1;
    let mut a = [0u32; 40];
    for i in 0..n {
        a[i] = host::input(1 + i as u32);
    }
    reverse(&mut a[..k]);
    reverse(&mut a[k..n]);
    reverse(&mut a[..n]);
    for &x in &a[..n] {
        host::output(x);
    }
}
