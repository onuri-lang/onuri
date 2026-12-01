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
    let n = host::input_len();
    if n == 0 {
        return;
    }
    let len = (host::input(0) as usize).min(16);
    let mut arr = [0u32; 16];
    for i in 0..len {
        let idx = 1 + i as u32;
        arr[i] = if idx < n { host::input(idx) } else { 0 };
    }
    let kidx = 1 + len as u32;
    let k = if kidx < n { host::input(kidx) } else { 0 };
    if len > 0 {
        for _ in 0..k {
            let b = largest(&arr[..len]);
            arr[b] = arr[b].wrapping_add(1);
        }
    }
    for i in 0..len {
        host::output(arr[i]);
    }
}
