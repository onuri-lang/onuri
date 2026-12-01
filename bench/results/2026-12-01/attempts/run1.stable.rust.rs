// Stable insertion sort by key.
fn sort(pairs: &mut [(u32, u32)]) {
    for i in 1..pairs.len() {
        let mut j = i;
        while j > 0 && pairs[j - 1].0 > pairs[j].0 {
            pairs.swap(j - 1, j);
            j -= 1;
        }
    }
}

fn main() {
    let len = host::input_len();
    if len == 0 {
        host::output(0);
        return;
    }
    let mut n = host::input(0);
    if n > 20 {
        n = 20;
    }
    let avail = (len - 1) / 2;
    if n > avail {
        n = avail;
    }
    let n = n as usize;
    let mut pairs = [(0u32, 0u32); 20];
    for i in 0..n {
        let k = host::input(1 + 2 * i as u32);
        let v = host::input(2 + 2 * i as u32);
        pairs[i] = (k, v);
    }
    sort(&mut pairs[..n]);
    let mut distinct = 0u32;
    for i in 0..n {
        host::output(pairs[i].1);
        if i == 0 || pairs[i].0 != pairs[i - 1].0 {
            distinct += 1;
        }
    }
    host::output(distinct);
}
