fn reverse(a: &mut [u32], mut i: usize, mut j: usize) {
    // reverses a[i..j] in place
    while i + 1 < j {
        j -= 1;
        let t = a[i];
        a[i] = a[j];
        a[j] = t;
        i += 1;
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
    let mut i = 0;
    while i < n && i < 40 {
        a[i] = host::input((i + 1) as u32);
        i += 1;
    }
    let n = i;
    let k = if n > 0 { k % n } else { 0 };
    reverse(&mut a, 0, k);
    reverse(&mut a, k, n);
    reverse(&mut a, 0, n);
    let mut i = 0;
    while i < n {
        host::output(a[i]);
        i += 1;
    }
}
