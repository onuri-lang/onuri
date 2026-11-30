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
    let len = host::input(0) as usize;
    let mut arr = [0u32; 16];
    for i in 0..len {
        arr[i] = host::input(1 + i as u32);
    }
    let k = host::input(1 + len as u32);
    let a = &mut arr[..len];
    if !a.is_empty() {
        for _ in 0..k {
            let i = largest(a);
            a[i] += 1;
        }
    }
    for &v in a.iter() {
        host::output(v);
    }
}
