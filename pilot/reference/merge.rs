fn merge(a: &[u32], b: &[u32], out: &mut [u32]) {
    let (mut i, mut j) = (0, 0);
    for o in out.iter_mut() {
        if j == b.len() || (i < a.len() && a[i] <= b[j]) {
            *o = a[i];
            i += 1;
        } else {
            *o = b[j];
            j += 1;
        }
    }
}

fn main() {
    let (mut a, mut b, mut out) = ([0u32; 30], [0u32; 30], [0u32; 60]);
    let na = host::input(0) as usize;
    for i in 0..na {
        a[i] = host::input(1 + i as u32);
    }
    let nb = host::input(1 + na as u32) as usize;
    for i in 0..nb {
        b[i] = host::input(2 + (na + i) as u32);
    }
    merge(&a[..na], &b[..nb], &mut out[..na + nb]);
    for &v in &out[..na + nb] {
        host::output(v);
    }
}
