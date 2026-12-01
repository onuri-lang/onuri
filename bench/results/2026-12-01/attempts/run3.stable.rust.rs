// Stable insertion sort by key.
fn sort(keys: &mut [u32], vals: &mut [u32]) {
    let n = keys.len();
    let mut i = 1;
    while i < n {
        let k = keys[i];
        let v = vals[i];
        let mut j = i;
        while j > 0 && keys[j - 1] > k {
            keys[j] = keys[j - 1];
            vals[j] = vals[j - 1];
            j -= 1;
        }
        keys[j] = k;
        vals[j] = v;
        i += 1;
    }
}

#[allow(unused_unsafe)]
fn main() {
    let len = unsafe { host::input_len() };
    let mut n: usize = if len > 0 { unsafe { host::input(0) } as usize } else { 0 };
    if n > 20 {
        n = 20;
    }
    let avail = if len > 0 { ((len - 1) / 2) as usize } else { 0 };
    if n > avail {
        n = avail;
    }
    let mut keys = [0u32; 20];
    let mut vals = [0u32; 20];
    for i in 0..n {
        keys[i] = unsafe { host::input(1 + 2 * i as u32) };
        vals[i] = unsafe { host::input(2 + 2 * i as u32) };
    }
    sort(&mut keys[..n], &mut vals[..n]);
    let mut distinct = 0u32;
    for i in 0..n {
        unsafe { host::output(vals[i]) };
        if i == 0 || keys[i] != keys[i - 1] {
            distinct += 1;
        }
    }
    unsafe { host::output(distinct) };
}
