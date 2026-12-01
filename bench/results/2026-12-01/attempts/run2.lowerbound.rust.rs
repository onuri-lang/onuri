#![allow(unused_unsafe)]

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

fn main() {
    let len = unsafe { host::input_len() };
    if len == 0 {
        return;
    }
    let n = (unsafe { host::input(0) } as usize).min(30).min(len as usize - 1);
    let mut buf = [0u32; 30];
    for i in 0..n {
        buf[i] = unsafe { host::input(1 + i as u32) };
    }
    let a = &buf[..n];
    for i in (1 + n as u32)..len {
        let q = unsafe { host::input(i) };
        let first = lower_bound(a, q);
        let count = lower_bound(a, q + 1) - first;
        unsafe {
            host::output(first as u32);
            host::output(count as u32);
        }
    }
}
