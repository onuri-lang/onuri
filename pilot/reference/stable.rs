fn sort(pairs: &mut [(u32, u32)]) {
    pairs.sort_by_key(|p| p.0); // stable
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
