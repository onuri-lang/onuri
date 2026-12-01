// Insertion sort by key; equal keys keep their order.
fn sort(pairs: &mut [(u32, u32)]) {
    for i in 1..pairs.len() {
        let p = pairs[i];
        let mut j = i;
        while j > 0 && pairs[j - 1].0 > p.0 {
            pairs[j] = pairs[j - 1];
            j -= 1;
        }
        pairs[j] = p;
    }
}

fn main() {
    let n = host::input(0);
    let mut pairs: Vec<(u32, u32)> = (0..n)
        .map(|i| (host::input(1 + 2 * i), host::input(2 + 2 * i)))
        .collect();
    sort(&mut pairs);
    for p in &pairs {
        host::output(p.1);
    }
    let mut keys: Vec<u32> = pairs.iter().map(|p| p.0).collect();
    keys.dedup();
    host::output(keys.len() as u32);
}
