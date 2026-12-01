#[allow(unused_unsafe)]
fn add_into(dst: &mut [u32], src: &[u32]) {
    for (d, s) in dst.iter_mut().zip(src.iter()) {
        *d += *s;
    }
}

#[allow(unused_unsafe)]
fn main() {
    let mut a = [0u32; 32];
    let n = unsafe { host::input_len() } as usize;
    let n = if n > 32 { 32 } else { n };
    for i in 0..n {
        a[i] = unsafe { host::input(i as u32) };
    }
    let half = n / 2;
    {
        let (first, rest) = a[..n].split_at_mut(half);
        add_into(first, &rest[..half]);
    }
    for i in 0..n {
        unsafe { host::output(a[i]) };
    }
}
