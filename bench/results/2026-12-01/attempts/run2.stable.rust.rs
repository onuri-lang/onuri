// Stable insertion sort by key (in place).
fn sort(pairs: &mut [(u32, u32)]) {
    for i in 1..pairs.len() {
        let cur = pairs[i];
        let mut j = i;
        while j > 0 && pairs[j - 1].0 > cur.0 {
            pairs[j] = pairs[j - 1];
            j -= 1;
        }
        pairs[j] = cur;
    }
}

fn main() {
    let len = host::input_len();
    let mut n = if len > 0 { host::input(0) as usize } else { 0 };
    if n > 20 {
        n = 20;
    }
    let mut pairs = [(0u32, 0u32); 20];
    let mut count = 0usize;
    for i in 0..n {
        let ki = 1 + 2 * i as u32;
        if ki + 1 >= len {
            break;
        }
        pairs[i] = (host::input(ki), host::input(ki + 1));
        count += 1;
    }
    let p = &mut pairs[..count];
    sort(p);
    let mut distinct = 0u32;
    for i in 0..p.len() {
        host::output(p[i].1);
        if i == 0 || p[i].0 != p[i - 1].0 {
            distinct += 1;
        }
    }
    host::output(distinct);
}
