fn largest(a: &[u32]) -> usize {
    let mut best = 0;
    for i in 1..a.len() {
        if a[i] > a[best] {
            best = i;
        }
    }
    best
}

fn main() {
    let n = (host::input(0) as usize).min(16);
    let mut a = [0u32; 16];
    for i in 0..n {
        a[i] = host::input(1 + i as u32);
    }
    let k = host::input(1 + n as u32);
    if n > 0 {
        for _ in 0..k {
            let i = largest(&a[..n]);
            a[i] = a[i].wrapping_add(1);
        }
    }
    for i in 0..n {
        host::output(a[i]);
    }
}
