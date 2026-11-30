fn max_mut(a: &mut [u32]) -> &mut u32 {
    let mut m = 0;
    for i in 1..a.len() {
        if a[i] > a[m] {
            m = i;
        }
    }
    &mut a[m]
}

fn main() {
    let mut a = [0u32; 16];
    let len = host::input(0) as usize;
    for i in 0..len {
        a[i] = host::input(1 + i as u32);
    }
    for _ in 0..host::input(1 + len as u32) {
        *max_mut(&mut a[..len]) += 1;
    }
    for &v in &a[..len] {
        host::output(v);
    }
}
