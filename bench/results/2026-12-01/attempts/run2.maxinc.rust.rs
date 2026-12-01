fn largest_index(a: &[u32]) -> usize {
    let mut best = 0;
    for i in 1..a.len() {
        if a[i] > a[best] {
            best = i;
        }
    }
    best
}

fn main() {
    let len = (host::input(0) as usize).min(16);
    let mut a = [0u32; 16];
    for i in 0..len {
        a[i] = host::input(1 + i as u32);
    }
    let k = host::input(1 + len as u32);
    if len > 0 {
        for _ in 0..k {
            let j = largest_index(&a[..len]);
            a[j] = a[j].wrapping_add(1);
        }
    }
    for i in 0..len {
        host::output(a[i]);
    }
}
