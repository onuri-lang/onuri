fn merge(a: &[u32], b: &[u32], out: &mut [u32]) -> usize {
    let (mut i, mut j, mut k) = (0, 0, 0);
    while i < a.len() || j < b.len() {
        if j >= b.len() || (i < a.len() && a[i] <= b[j]) {
            out[k] = a[i];
            i += 1;
        } else {
            out[k] = b[j];
            j += 1;
        }
        k += 1;
    }
    k
}

fn main() {
    let mut a = [0u32; 30];
    let mut b = [0u32; 30];
    let mut out = [0u32; 60];
    let mut p = 0u32;
    let na = host::input(p) as usize;
    p += 1;
    for x in a.iter_mut().take(na) {
        *x = host::input(p);
        p += 1;
    }
    let nb = host::input(p) as usize;
    p += 1;
    for x in b.iter_mut().take(nb) {
        *x = host::input(p);
        p += 1;
    }
    let n = merge(&a[..na], &b[..nb], &mut out);
    for &v in &out[..n] {
        host::output(v);
    }
}
