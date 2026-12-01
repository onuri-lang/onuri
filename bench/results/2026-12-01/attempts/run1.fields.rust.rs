#![allow(unused_unsafe)]

/// Returns field `k` of `rec` as a borrowed slice (no copy), or None if absent.
fn field(rec: &[u32], k: u32) -> Option<&[u32]> {
    rec.split(|&x| x == 0).nth(k as usize)
}

fn main() {
    let len = unsafe { host::input_len() };
    if len == 0 {
        unsafe {
            host::output(0);
            host::output(0);
        }
        return;
    }
    let n = ((len - 1) as usize).min(40);
    let mut rec = [0u32; 40];
    for i in 0..n {
        rec[i] = unsafe { host::input(i as u32) };
    }
    let k = unsafe { host::input(len - 1) };
    let (l, s) = match field(&rec[..n], k) {
        Some(f) => (f.len() as u32, f.iter().sum::<u32>()),
        None => (0, 0),
    };
    unsafe {
        host::output(l);
        host::output(s);
    }
}
