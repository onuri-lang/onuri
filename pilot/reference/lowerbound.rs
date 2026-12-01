fn lower_bound(a: &[u32], q: u32) -> usize {
    let (mut lo, mut hi) = (0, a.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        if a[mid] < q {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

fn main() {
    let n = host::input(0);
    let a: Vec<u32> = (1..=n).map(host::input).collect();
    for i in 1 + n..host::input_len() {
        let q = host::input(i);
        let first = lower_bound(&a, q);
        host::output(first as u32);
        host::output((lower_bound(&a, q + 1) - first) as u32);
    }
}
