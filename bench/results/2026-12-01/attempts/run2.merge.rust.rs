#[allow(unused_unsafe)]
fn rd(i: u32) -> u32 {
    let n = unsafe { host::input_len() };
    if i < n {
        unsafe { host::input(i) }
    } else {
        0
    }
}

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

#[allow(unused_unsafe)]
fn main() {
    let mut a = [0u32; 30];
    let mut b = [0u32; 30];
    let mut out = [0u32; 60];
    let mut p = 0u32;
    let na = (rd(p) as usize).min(30);
    p += 1;
    for x in a.iter_mut().take(na) {
        *x = rd(p);
        p += 1;
    }
    let nb = (rd(p) as usize).min(30);
    p += 1;
    for x in b.iter_mut().take(nb) {
        *x = rd(p);
        p += 1;
    }
    let n = merge(&a[..na], &b[..nb], &mut out);
    for &v in &out[..n] {
        unsafe { host::output(v) };
    }
}
