fn lower_bound(a: &[u32], q: u32) -> usize {
    let (mut lo, mut hi) = (0usize, a.len());
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if a[mid] < q {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

#[allow(unused_unsafe)]
fn main() {
    let len = unsafe { host::input_len() };
    if len == 0 {
        return;
    }
    let n = (unsafe { host::input(0) } as usize).min(30).min(len as usize - 1);
    let mut a = [0u32; 30];
    for i in 0..n {
        a[i] = unsafe { host::input(i as u32 + 1) };
    }
    let a = &a[..n];
    for i in (n as u32 + 1)..len {
        let q = unsafe { host::input(i) };
        let lb = lower_bound(a, q);
        let ub = lower_bound(a, q + 1);
        unsafe {
            host::output(lb as u32);
            host::output((ub - lb) as u32);
        }
    }
}
