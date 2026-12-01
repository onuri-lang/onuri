fn reverse(a: &mut [u32], mut lo: usize, mut hi: usize) {
    // reverses a[lo..hi]
    while lo + 1 < hi {
        hi -= 1;
        let t = a[lo];
        a[lo] = a[hi];
        a[hi] = t;
        lo += 1;
    }
}

fn main() {
    let len = host::input_len() as usize;
    if len == 0 {
        return;
    }
    let k = host::input(0) as usize;
    let n = len - 1;
    let mut a = [0u32; 40];
    for i in 0..n {
        a[i] = host::input((i + 1) as u32);
    }
    reverse(&mut a, 0, k);
    reverse(&mut a, k, n);
    reverse(&mut a, 0, n);
    for i in 0..n {
        host::output(a[i]);
    }
}
